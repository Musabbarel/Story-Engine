//! All renderer-facing conversions and the packed zone layout.
use super::*;
use crate::package::lighting::valid;
pub use crate::package::lighting::{CUBE, SKY_HEIGHT, SKY_WIDTH};
use crate::package::lighting::{ENV, SKY, layers, probes, words};
use angine_engine::render::{LightmapDesc, ProbeGrid, light_direction, rgb9e5};
use glam::UVec3;
use trace::Sample;
pub fn decode(x: u32) -> Vec3 {
    Vec3::new((x & 511) as f32, ((x >> 9) & 511) as f32, ((x >> 18) & 511) as f32) * ((x >> 27) as f32 - 24.).exp2()
}
pub struct Lighting<'a> {
    pub map: LightmapDesc<'a>,
    pub grid: ProbeGrid<'a>,
    pub sky: &'a [u32],
    pub cube: &'a [u32],
}
/// Layer zero is always on. One and two correspond to ZoneRec.switches.
pub fn lighting(p: &Package, index: usize, layer: usize) -> Option<Lighting<'_>> {
    let b = p.lighting.get(index)?;
    if layer >= layers(b) || !valid(p) {
        return None;
    }
    let d = &p.light_data[b.offset as usize..];
    let n = (b.side * b.side) as usize;
    let start = ENV + 2 * n * layers(b) + layer * 6 * probes(b);
    Some(Lighting {
        map: map_range(b, d, layer, 1),
        grid: ProbeGrid {
            origin: b.origin.into(),
            spacing: Vec3::splat(b.spacing),
            counts: b.counts.into(),
            probes: d[start..start + 6 * probes(b)].as_chunks().0,
        },
        sky: &d[..SKY],
        cube: &d[SKY..ENV],
    })
}
fn map_range<'a>(b: &ZoneRec, d: &'a [u32], first: usize, count: usize) -> LightmapDesc<'a> {
    let n = (b.side * b.side) as usize;
    let a = ENV + n * first;
    let dir = a + n * layers(b);
    LightmapDesc {
        width: b.side,
        height: b.side,
        pages: 1,
        layers: count as u32,
        color: &d[a..a + n * count],
        direction: Some(&d[dir..dir + n * count]),
    }
}
/// Upload fixed + switch 1 (first=0), or both switch contributions (first=1).
pub fn layer_pair(p: &Package, index: usize, first: usize) -> Option<LightmapDesc<'_>> {
    let b = p.lighting.get(index)?;
    if !valid(p) || first.checked_add(2)? > layers(b) {
        return None;
    }
    Some(map_range(b, &p.light_data[b.offset as usize..], first, 2))
}
fn parallel<T: Send>(items: &mut [T], threads: usize, f: impl Fn(usize, &mut T) + Sync) {
    let step = items.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, chunk) in items.chunks_mut(step).enumerate() {
            let f = &f;
            scope.spawn(move || {
                for (j, v) in chunk.iter_mut().enumerate() {
                    f(i * step + j, v)
                }
            });
        }
    });
}
fn cube_dir(i: usize) -> Vec3 {
    let coord = |x: usize| (x as f32 + 0.5) * 2. / CUBE as f32 - 1.;
    let (u, v) = (coord(i % CUBE), coord(i / CUBE % CUBE));
    Vec3::from([[1., -v, -u], [-1., -v, u], [u, 1., v], [u, -1., -v], [u, -v, 1.], [-u, -v, -1.]][i / CUBE / CUBE])
        .normalize()
}
fn pack(a: Sample) -> (u32, u32) {
    (rgb9e5(a.color), light_direction(a.vector, a.vector.length() / a.color.element_sum().max(1e-9)))
}
pub(super) fn render(w: &World, layout: &atlas::Layout, b: &ZoneRec, out: &mut Vec<u32>) {
    let start = out.len();
    out.resize(start + words(b), 0);
    let data = &mut out[start..];
    let n = (b.side * b.side) as usize;
    let plane = n * layers(b);
    let counts = UVec3::from(b.counts);
    let pos = |i: usize| {
        let j = i as u32;
        Vec3::from(b.origin)
            + UVec3::new(j % counts.x, j / counts.x % counts.y, j / counts.x / counts.y).as_vec3() * b.spacing
    };
    let center = Vec3::from(b.origin) + (counts.as_vec3() - 1.) * b.spacing * 0.5;
    parallel(&mut data[..ENV], w.s.threads, |i, x| {
        *x = rgb9e5(if i < SKY {
            let phi = ((i % SKY_WIDTH) as f32 + 0.5) * std::f32::consts::TAU / SKY_WIDTH as f32 - std::f32::consts::PI;
            let t = ((i / SKY_WIDTH) as f32 + 0.5) * std::f32::consts::PI / SKY_HEIGHT as f32;
            trace::sky(Vec3::new(t.sin() * phi.sin(), t.cos(), -t.sin() * phi.cos()), w.s.sky, i as u32)
        } else {
            w.reflection(center, cube_dir(i - SKY), i as u32)
        })
    });
    let mut grid = vec![[[0u32; 6]; 3]; probes(b)];
    parallel(&mut grid, w.s.threads, |i, g| {
        for (a, d) in [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z].into_iter().enumerate() {
            for (v, s) in g.iter_mut().zip(w.shade(pos(i), d, (i * 6 + a) as u32)) {
                v[a] = rgb9e5(s.color)
            }
        }
    });
    // Conservative guard band. Never let the brighter endpoint of a blocked grid edge
    // contribute its full value across the wall during runtime trilinear filtering.
    for i in 0..grid.len() {
        let mut guard = grid[i];
        for step in [1, counts.x, counts.x * counts.y] {
            for sign in [-1isize, 1] {
                let Some(j) = i.checked_add_signed(step as isize * sign).filter(|&j| j < grid.len()) else { continue };
                if pos(i).distance(pos(j)) < b.spacing * 1.01 && !w.clear(pos(i), pos(j)) {
                    for (g, h) in guard.iter_mut().zip(grid[j]) {
                        for (x, y) in g.iter_mut().zip(h) {
                            *x = rgb9e5(decode(*x).min(decode(y)))
                        }
                    }
                }
            }
        }
        for (l, g) in guard.iter().take(layers(b)).enumerate() {
            let a = ENV + 2 * plane + l * 6 * probes(b) + i * 6;
            data[a..a + 6].copy_from_slice(g)
        }
    }
    eprintln!("bake atlas {} charts", layout.charts.len());
    for c in &layout.charts {
        let [width, height] = c.size;
        let len = (width * height) as usize;
        let mut samples = vec![[Sample::default(); 3]; len];
        let index = |i: usize| ((c.xy[1] + i as u32 / width) * b.side + c.xy[0] + i as u32 % width) as usize;
        let shade = |i: usize, v: &mut [Sample; 3]| {
            if i as u32 % width < 2
                || i as u32 % width >= width - 2
                || i as u32 / width < 2
                || i as u32 / width >= height - 2
            {
                return;
            }
            let (j, bc, d) = c.sample(i as u32 % width, i as u32 / width);
            if d <= 2.01 {
                let f = &w.z.faces[j];
                *v = w.shade(f.at(bc) + f.normal * 0.001, f.normal, index(i) as u32)
            }
        };
        if len > 256 {
            parallel(&mut samples, w.s.threads, shade)
        } else {
            for (i, v) in samples.iter_mut().enumerate() {
                shade(i, v)
            }
        }
        // Copy perimeter texels through the rectangular gutter. Keep the same
        // random sample on each side of the UV boundary under bilinear filtering.
        for y in 0..height {
            for x in 0..width {
                let u = x.clamp(2, width - 3);
                let v = y.clamp(2, height - 3);
                if x != u || y != v {
                    samples[(x + y * width) as usize] = samples[(u + v * width) as usize];
                }
            }
        }
        for (i, s) in samples.iter().enumerate() {
            for (l, &a) in s.iter().take(layers(b)).enumerate() {
                let mut avg = a;
                let mut count = 1.;
                for delta in [-1, 1, -(width as isize), width as isize] {
                    if let Some(j) = i
                        .checked_add_signed(delta)
                        .filter(|&j| j < len && (j % width as usize).abs_diff(i % width as usize) <= 1)
                    {
                        let v = samples[j][l];
                        if (v.color - a.color).length_squared() < 0.1 * a.color.length_squared() {
                            avg.color += v.color;
                            avg.vector += v.vector;
                            count += 1.
                        }
                    }
                }
                avg.color /= count;
                avg.vector /= count;
                let k = ENV + l * n + index(i);
                (data[k], data[k + plane]) = pack(avg)
            }
        }
    }
}

/// CPU composition at zone load or on a switch event. Keep this alive through upload.
pub struct Combined {
    pub color: Vec<u32>,
    pub direction: Vec<u32>,
    pub probes: Vec<[u32; 6]>,
    side: u32,
    zone: ZoneRec,
}
impl Combined {
    pub fn map(&self) -> LightmapDesc<'_> {
        LightmapDesc {
            width: self.side,
            height: self.side,
            pages: 1,
            layers: 1,
            color: &self.color,
            direction: Some(&self.direction),
        }
    }
    pub fn grid(&self) -> ProbeGrid<'_> {
        ProbeGrid {
            origin: self.zone.origin.into(),
            spacing: Vec3::splat(self.zone.spacing),
            counts: self.zone.counts.into(),
            probes: &self.probes,
        }
    }
}
pub fn combine(p: &Package, index: usize, on: [bool; 2]) -> Option<Combined> {
    let base = lighting(p, index, 0)?;
    let zone = p.lighting[index];
    let mut result = Combined {
        side: zone.side,
        zone,
        color: base.map.color.to_vec(),
        direction: base.map.direction?.to_vec(),
        probes: base.grid.probes.to_vec(),
    };
    let moment = |bits: u32, c: Vec3| {
        let [x, y, z, w] = bits.to_le_bytes();
        (Vec3::new(x as f32, y as f32, z as f32) / 127.5 - 1.).normalize_or_zero() * (w as f32 / 255.) * c.element_sum()
    };
    for (i, &enabled) in on.iter().enumerate() {
        if !enabled || zone.switches[i] == NONE {
            continue;
        }
        let add = lighting(p, index, i + 1)?;
        let dirs = add.map.direction?;
        for (j, (&c, &d)) in add.map.color.iter().zip(dirs).enumerate() {
            if c == 0 {
                continue;
            }
            let a = decode(result.color[j]);
            let b = decode(c);
            (result.color[j], result.direction[j]) =
                pack(Sample { color: a + b, vector: moment(result.direction[j], a) + moment(d, b) });
        }
        for (a, b) in result.probes.iter_mut().zip(add.grid.probes) {
            for (x, &y) in a.iter_mut().zip(b) {
                *x = rgb9e5(decode(*x) + decode(y))
            }
        }
    }
    Some(result)
}
