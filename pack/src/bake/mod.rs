//! Deterministic CPU light baking. See docs/ai/baking.md.
mod atlas;
mod format;
mod trace;
use crate::package::lighting::{valid, words};
use crate::{
    Package, Report,
    package::{NONE, ZoneRec},
    source::Model,
};
use angine_engine::core::error;
pub use format::*;
use glam::{Mat4, Vec2, Vec3};
use std::{
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};
use trace::{Face, World};

#[derive(Debug, Clone, Copy)]
pub enum Kind {
    Point,
    Directional,
    Spot { inner: f32, outer: f32 },
}
#[derive(Debug, Clone, Copy)]
pub struct Light {
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub range: f32,
    pub kind: Kind,
}
pub(crate) fn read_light(doc: &gltf::Document, i: usize, world: Mat4, m: &mut Model, r: &mut Report, name: &str) {
    use gltf::json::{extensions::scene::khr_lights_punctual::Type, validation::Checked::Valid};
    let root = doc.as_json();
    let Some(id) = root.nodes[i].extensions.as_ref().and_then(|e| e.khr_lights_punctual.as_ref()) else { return };
    let light = root
        .extensions
        .as_ref()
        .and_then(|e| e.khr_lights_punctual.as_ref())
        .and_then(|e| e.lights.get(id.light.value()));
    let invalid = |r: &mut Report| {
        r.error(error::BAKE_INVALID, name, "KHR_lights_punctual", "valid light reference, cone and intensity")
    };
    let Some(l) = light else { return invalid(r) };
    let kind = match (&l.type_, &l.spot) {
        (Valid(Type::Point), _) => Kind::Point,
        (Valid(Type::Directional), _) => Kind::Directional,
        (Valid(Type::Spot), Some(s))
            if s.inner_cone_angle >= 0.
                && s.inner_cone_angle < s.outer_cone_angle
                && s.outer_cone_angle <= std::f32::consts::FRAC_PI_2 =>
        {
            Kind::Spot { inner: s.inner_cone_angle, outer: s.outer_cone_angle }
        }
        _ => return invalid(r),
    };
    let color = Vec3::from(l.color) * l.intensity;
    if !color.is_finite() || color.min_element() < 0. || l.range.is_some_and(|v| v <= 0.) {
        return invalid(r);
    }
    m.lights.push((
        m.nodes.len(),
        Light {
            position: world.transform_point3(Vec3::ZERO),
            direction: world.transform_vector3(Vec3::NEG_Z).normalize_or_zero(),
            color,
            range: l.range.unwrap_or(f32::INFINITY),
            kind,
        },
    ));
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub threads: usize,
    pub texels_per_metre: f32,
    pub probe_spacing: f32,
    pub sky: Vec3,
    pub samples: usize,
    pub bounces: usize,
}
impl Settings {
    pub fn preview() -> Self {
        Self {
            threads: std::thread::available_parallelism().map_or(1, usize::from).min(32),
            texels_per_metre: 2.,
            probe_spacing: 3.,
            sky: Vec3::new(0.026, 0.054, 0.14),
            samples: 2,
            bounces: 1,
        }
    }
    pub fn final_quality() -> Self {
        Self { samples: 16, bounces: 3, ..Self::preview() }
    }
}
#[derive(Default)]
struct Zone {
    faces: Vec<Face>,
    lights: Vec<(Light, f32, usize)>,
    names: Vec<String>,
    targets: Vec<(usize, usize)>,
}
impl Zone {
    fn layer(&mut self, name: Option<&str>) -> usize {
        let Some(n) = name else { return 0 };
        if let Some(i) = self.names.iter().position(|s| s == n) {
            return i + 1;
        }
        self.names.push(n.into());
        self.names.len()
    }
}
/// Supply a previous validated package to reuse unchanged zones.
pub fn build(input: &Path, s: Settings, cache: Option<&Package>) -> (Option<Package>, Report) {
    let mut r = Report { file: input.display().to_string(), ..Default::default() };
    let Some(m) = crate::source::read(input, &mut r) else { return (None, r) };
    bake(m, s, cache, r)
}
pub fn bake(mut m: Model, s: Settings, cache: Option<&Package>, mut r: Report) -> (Option<Package>, Report) {
    crate::dress::apply(&mut m, &mut r);
    crate::checks::run(&m, &mut r);
    if !(1..=128).contains(&s.threads)
        || !(1..=4096).contains(&s.samples)
        || s.bounces > 16
        || !(0.01..=256.).contains(&s.texels_per_metre)
        || !(0.05..=1000.).contains(&s.probe_spacing)
        || !s.sky.is_finite()
        || s.sky.min_element() < 0.
    {
        r.error(error::BAKE_INVALID, "settings", format!("{s:?}"), "see docs/ai/baking.md")
    }
    if !r.ok() {
        return (None, r);
    }
    let mut p = Package::default();
    crate::tex::build(&m, &mut p, &mut r);
    if !r.ok() {
        return (None, r);
    }
    let images: Vec<_> = m.images.iter().map(|im| crate::tex::decode(&im.data).ok()).collect();
    let mut zones = BTreeMap::<String, Zone>::new();
    let mut moving = vec![false; m.nodes.len()];
    for c in m.clips.iter().flat_map(|c| &c.channels) {
        moving[c.node] = true
    }
    let props = crate::checks::props(&m.nodes);
    for (i, (n, pr)) in m.nodes.iter_mut().zip(props).enumerate() {
        moving[i] |= n.parent.is_some_and(|j| moving[j]);
        if moving[i] || n.skin.is_some() || pr.breakable || pr.trigger.is_some() {
            continue;
        }
        let name = pr.zone.unwrap_or_else(|| "main".into());
        if name.is_empty() {
            r.error(error::BAKE_INVALID, &n.name, "empty zone", "nonempty zone name");
            continue;
        }
        let z = zones.entry(name).or_default();
        let num = |k: &str, d: f32| n.extras.get(k).and_then(|v| v.as_f64()).map_or(d, |v| v as f32);
        let layer = n.extras.get("light_layer").and_then(|v| v.as_str());
        for &(_, l) in m.lights.iter().filter(|(j, _)| *j == i) {
            let k = z.layer(layer);
            z.lights.push((l, num("light_size", 0.), k))
        }
        let Some(id) = n.mesh.filter(|_| pr.light_static) else { continue };
        let mut mesh = m.meshes[id].clone();
        for (j, prim) in mesh.prims.iter_mut().enumerate() {
            if prim.uv1.iter().flatten().any(|t| !(0.0..=1.0).contains(t)) {
                r.error(error::GEOMETRY_INVALID, &n.name, "invalid lightmap UV", "0..1");
                continue;
            }
            let mat = prim.material.map(|k| &m.materials[k]);
            let k = z.layer(layer.or_else(|| mat.and_then(|a| a.extras.get("light_layer")?.as_str())));
            if prim.normals.is_empty() {
                prim.normals = crate::geom::smooth_normals(prim)
            }
            for tri in prim.indices.as_chunks::<3>().0 {
                let pts = tri.map(|a| n.world.transform_point3(prim.positions[a as usize].into()));
                let normal = (pts[1] - pts[0]).cross(pts[2] - pts[0]).normalize_or_zero();
                if normal == Vec3::ZERO || !normal.is_finite() {
                    r.error(error::BAKE_INVALID, &n.name, "degenerate triangle", "finite nonzero area");
                    continue;
                }
                let uv = tri.map(|a| Vec2::from(prim.uv0.get(a as usize).copied().unwrap_or_default()));
                let supplied = tri.map(|a| Vec2::from(prim.uv1.get(a as usize).copied().unwrap_or_default()));
                z.faces.push(Face {
                    pts,
                    normal,
                    uv,
                    supplied,
                    material: prim.material,
                    layer: k,
                    density: num("texels_per_metre", s.texels_per_metre),
                });
                z.targets.push((m.meshes.len(), j))
            }
        }
        n.mesh = Some(m.meshes.len());
        m.meshes.push(mesh);
    }
    if !r.ok() {
        return (None, r);
    }
    for (name, z) in zones.into_iter().filter(|(_, z)| !z.faces.is_empty()) {
        if z.names.len() > 2 {
            r.error(error::BAKE_INVALID, &name, z.names.join(", "), "at most two light layers");
            continue;
        }
        let Some(layout) = atlas::layout(&z, &mut m) else {
            r.error(error::BAKE_INVALID, &name, "atlas overflow", "4096 per side");
            continue;
        };
        let mut hash = DefaultHasher::new();
        format!("bake7 {:?} {:?} {:?}", Settings { threads: 0, ..s }, z.lights, z.names).hash(&mut hash);
        for c in &layout.charts {
            c.start.hash(&mut hash);
        }
        for f in &z.faces {
            format!("{f:?}").hash(&mut hash);
        }
        let ids: std::collections::BTreeSet<_> = z.faces.iter().filter_map(|f| f.material).collect();
        for i in ids {
            let a = &m.materials[i];
            format!("{:?}{:?}{}{}", a.base_color, a.emissive, a.alpha_cutoff, a.blend).hash(&mut hash);
            for id in [a.base_image, a.emissive_image] {
                id.is_some().hash(&mut hash);
                if let Some(id) = id {
                    m.images[id].data.hash(&mut hash)
                }
            }
        }
        let h = hash.finish();
        let key = [h as u32, (h >> 32) as u32];
        let zone = p.intern(&name);
        let switches = std::array::from_fn(|i| z.names.get(i).map_or(NONE, |s| p.intern(s)));
        let offset = p.light_data.len() as u32;
        if let Some(old) = cache.filter(|c| valid(c))
            && let Some(b) =
                old.lighting.iter().find(|b| old.name(b.zone) == name && b.key == key && b.side == layout.side)
        {
            eprintln!("bake {name} cache hit");
            p.light_data.extend_from_slice(&old.light_data[b.offset as usize..b.offset as usize + words(b)]);
            p.lighting.push(ZoneRec { zone, switches, offset, ..*b });
            continue;
        }
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for v in z.faces.iter().flat_map(|f| f.pts) {
            lo = lo.min(v);
            hi = hi.max(v)
        }
        let spacing = s.probe_spacing;
        let counts = ((hi - lo) / spacing).ceil().max(Vec3::ONE).as_uvec3();
        let origin = (lo + hi - spacing * (counts.as_vec3() - 1.)) * 0.5;
        let b = ZoneRec {
            zone,
            switches,
            side: layout.side,
            origin: origin.to_array(),
            spacing,
            counts: counts.to_array(),
            offset,
            key,
        };
        if counts.max_element() > 65536
            || counts.as_dvec3().element_product() > 65536.
            || !origin.is_finite()
            || words(&b) + p.light_data.len() > crate::package::MAX_FILE / 4
        {
            r.error(error::BAKE_INVALID, &name, "zone overflow", "65536 probes, 512 MiB");
            continue;
        }
        eprintln!("bake {name} {}x{}, {} probes, {} samples", b.side, b.side, counts.element_product(), s.samples);
        let world = World::new(&z, &m, &images, s);
        format::render(&world, &layout, &b, &mut p.light_data);
        p.lighting.push(b);
    }
    crate::geom::build(&m, &mut p, &mut r);
    if r.ok() && !p.breakables.is_empty() {
        crate::fracture::build(&m, &mut p, &mut r)
    }
    (r.ok().then_some(p), r)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn face(pts: [Vec3; 3]) -> Face {
        let [a, b, c] = pts;
        Face {
            pts,
            normal: (b - a).cross(c - a).normalize(),
            material: None,
            layer: 0,
            density: 2.,
            uv: [Vec2::ZERO; 3],
            supplied: [Vec2::ZERO; 3],
        }
    }
    fn wall() -> Zone {
        let [a, b, c, d] =
            [Vec3::new(0., -2., -2.), Vec3::new(0., 2., -2.), Vec3::new(0., 2., 2.), Vec3::new(0., -2., 2.)];
        Zone { faces: vec![face([a, b, c]), face([a, c, d])], ..Default::default() }
    }
    fn lamp(p: Vec3) -> (Light, f32, usize) {
        (
            Light {
                position: p,
                color: Vec3::splat(std::f32::consts::PI),
                direction: -Vec3::Y,
                range: f32::INFINITY,
                kind: Kind::Point,
            },
            0.,
            0,
        )
    }
    #[test]
    fn falloff_shadow_boundary_and_probe_wall() {
        let model = Model::default();
        let s = Settings { sky: Vec3::ZERO, bounces: 0, ..Settings::preview() };
        let mut z = wall();
        z.lights.push(lamp(Vec3::X));
        let w = World::new(&z, &model, &[], s);
        for dist in [1., 2., 4.] {
            let c = w.shade(Vec3::X * (1. + dist), -Vec3::X, 17)[0].color;
            assert!((c.x - dist.recip().powi(2)).abs() < 1e-5)
        }
        for y in [0., 3.99, 4.01] {
            let p = Vec3::new(-1., y, 0.);
            assert_eq!(w.shade(p, Vec3::X, 9)[0].color.x > 0., y > 4.)
        }
        let b = ZoneRec {
            origin: [-1.5, 0., 0.],
            spacing: 1.,
            counts: [4, 1, 1],
            side: 8,
            switches: [NONE; 2],
            ..Default::default()
        };
        let mut p = Package { lighting: vec![b], names: vec!["zone".into()], ..Default::default() };
        format::render(&w, &atlas::Layout { side: 8, charts: vec![] }, &b, &mut p.light_data);
        let g = lighting(&p, 0, 0).unwrap().grid;
        assert_eq!(g.sample(-Vec3::X * 0.01), [0; 6]);
        assert_ne!(g.probes[3], [0; 6]);
    }
    #[test]
    fn transparent_mask_and_spot_cone() {
        let mut model = Model::default();
        model.materials.push(crate::source::Material {
            name: "leaf".into(),
            base_image: Some(0),
            emissive_image: None,
            normal_image: None,
            base_color: [1.; 4],
            emissive: [0.; 3],
            metallic: 0.,
            roughness: 1.,
            alpha_cutoff: 0.5,
            blend: false,
            double_sided: true,
            unlit: false,
            extras: Default::default(),
        });
        let mut z = wall();
        for f in &mut z.faces {
            f.material = Some(0)
        }
        let mut l = lamp(Vec3::X);
        l.0.direction = -Vec3::X;
        l.0.kind = Kind::Spot { inner: 0.1, outer: 0.3 };
        z.lights.push(l);
        let s = Settings { sky: Vec3::ZERO, bounces: 0, ..Settings::preview() };
        for alpha in [0, 255] {
            let images = [Some(crate::tex::Pixels { width: 1, height: 1, rgba: vec![255, 255, 255, alpha] })];
            let w = World::new(&z, &model, &images, s);
            assert_eq!(w.shade(-Vec3::X, Vec3::X, 3)[0].color.x > 0., alpha == 0);
            assert_eq!(w.shade(-Vec3::X + Vec3::Y, Vec3::X, 3)[0].color, Vec3::ZERO);
        }
        (model.materials[0].alpha_cutoff, model.materials[0].blend) = (0., true);
        let w = World::new(&z, &model, &[None], s);
        assert!(w.shade(-Vec3::X, Vec3::X, 3)[0].color.x > 0., "glass lets light through");
    }
    #[test]
    fn white_furnace_with_one_diffuse_bounce() {
        let m = Model::default();
        let z = wall();
        let w = World::new(&z, &m, &[], Settings { sky: Vec3::ONE, samples: 128, bounces: 1, ..Settings::preview() });
        let v = w.shade(Vec3::X, -Vec3::X, 42)[0].color;
        assert!((v - Vec3::ONE).abs().max_element() < 1e-5)
    }
    #[test]
    fn road_lamp_and_window_wall_falloff() {
        for road in [true, false] {
            let mut model = Model::default();
            model.materials.push(crate::source::Material {
                name: "emitter".into(),
                base_image: None,
                normal_image: None,
                emissive_image: None,
                base_color: [1.; 4],
                emissive: [6., 2.5, 0.45],
                metallic: 0.,
                roughness: 1.,
                alpha_cutoff: 0.,
                blend: false,
                double_sided: false,
                unlit: false,
                extras: Default::default(),
            });
            let n = if road { Vec3::Y } else { Vec3::Z };
            let up = n.cross(Vec3::X);
            let quad =
                |center: Vec3, x: Vec3, y: Vec3| [center - x - y, center + x - y, center + x + y, center - x + y];
            let [a, b, c, d] = quad(Vec3::ZERO, Vec3::X * 6., up * 0.5);
            let (size, height) = if road { (0.25, 4.165) } else { (0.75, 3.) };
            let [e, f, g, h] = quad(n * height, Vec3::X * size, -up * size);
            let mut z = Zone {
                faces: vec![face([a, b, c]), face([a, c, d]), face([e, f, g]), face([e, g, h])],
                ..Default::default()
            };
            z.faces[2].material = Some(0);
            z.faces[3].material = Some(0);
            if road {
                let mut l = lamp(n * 4.);
                l.0.color = Vec3::new(63., 22., 3.);
                l.1 = 0.22;
                z.lights.push(l);
            }
            let s = Settings { sky: Vec3::ZERO, threads: 2, bounces: 1, ..Settings::final_quality() };
            let w = World::new(&z, &model, &[], s);
            let [a, b, c, d] = [[2., 2.], [50., 2.], [50., 6.], [2., 6.]].map(Vec2::from);
            let chart = atlas::Chart { start: 0, xy: [0; 2], size: [53, 9], uv: vec![[a, b, c], [a, c, d]] };
            let b = ZoneRec {
                side: 64,
                counts: [1; 3],
                spacing: 1.,
                switches: [NONE; 2],
                origin: n.to_array(),
                ..Default::default()
            };
            let mut p = Package { names: vec!["main".into()], lighting: vec![b], ..Default::default() };
            format::render(&w, &atlas::Layout { side: 64, charts: vec![chart] }, &b, &mut p.light_data);
            let map = lighting(&p, 0, 0).unwrap().map;
            let red = |x: usize| decode(map.color[4 * 64 + x]).x;
            let peak = red(26);
            assert!(peak > 0.1 && red(2) < peak * 0.35);
            for sign in [-1isize, 1] {
                let mut low = peak;
                for i in 1..=24 {
                    let value = red((26 + sign * i) as usize);
                    // Maximum excursion from the running minimum, including RGB9E5 quantisation.
                    assert!(value <= low + 0.01 * peak, "road={road} step={i} {value} > {low}, peak {peak}");
                    low = low.min(value);
                }
            }
        }
    }
}
