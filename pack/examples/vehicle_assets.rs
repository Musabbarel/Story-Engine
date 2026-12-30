//! Regenerate the four vehicle-world GLBs from the workspace root.
#[path = "../tests/common/mod.rs"]
mod common;
use common::Glb;
use glam::{Quat, Vec3, vec3};
use serde_json::json;
use std::{f32::consts::TAU, fs};
type P = [f32; 3];
// One texel patch per enamel, upholstery or masonry colour.
const COLORS: [u32; 24] = [
    0x121825, 0x283245, 0x485268, 0x8b9cad, 0xd3dedb, 0xffedc2, 0xb73229, 0xf86039, 0x10505a, 0x22898a, 0x72ccc0,
    0xd29a60, 0x714638, 0x462c32, 0xffba48, 0xf63328, 0x343644, 0x786678, 0x53475b, 0x263e48, 0x396658, 0x86aabe,
    0xabb8ad, 0xeee8da,
];
#[derive(Default)]
struct Geo {
    p: Vec<P>,
    uv: Vec<[f32; 2]>,
    i: Vec<u32>,
}
impl Geo {
    fn face(&mut self, c: usize, v: [Vec3; 4]) {
        let n = self.p.len() as u32;
        self.p.extend(v.map(P::from));
        self.uv.extend([[(c % 8) as f32 / 8. + 1. / 16., (c / 8) as f32 / 4. + 1. / 8.]; 4]);
        self.i.extend([0, 1, 2, 0, 2, 3].map(|i| n + i));
    }
    fn block(&mut self, c: usize, p: P, size: P) {
        self.rot(c, p, size, Quat::IDENTITY)
    }
    fn rot(&mut self, c: usize, p: P, size: P, q: Quat) {
        for k in 0..3 {
            for s in [-1., 1.] {
                self.face(
                    c,
                    [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)].map(|(u, v)| {
                        let mut d = Vec3::ZERO;
                        d[k] = s;
                        d[(k + 1) % 3] = u * s;
                        d[(k + 2) % 3] = v;
                        Vec3::from(p) + q * (d * Vec3::from(size) * 0.5)
                    }),
                );
            }
        }
    }
    fn bar(&mut self, c: usize, a: P, b: P, w: f32) {
        let (a, b) = (Vec3::from(a), Vec3::from(b));
        self.rot(
            c,
            ((a + b) * 0.5).into(),
            [w, w, a.distance(b)],
            Quat::from_rotation_arc(Vec3::Z, (b - a).normalize()),
        );
    }
    // Annulus facing +Z, or +X for tyres.
    fn ring(&mut self, c: usize, p: P, r: [f32; 2], depth: f32, axle: bool) {
        let segments = if axle { 16 } else { 24 };
        let at = |i: usize, j: usize, s: f32| {
            let (y, x) = (TAU * i as f32 / segments as f32).sin_cos();
            let v = vec3(r[j] * x, r[j] * y, depth * s * 0.5);
            Vec3::from(p) + if axle { vec3(v.z, v.y, -v.x) } else { v }
        };
        for i in 0..segments {
            for (j, s) in [(0, -1.), (1, 1.)] {
                let mut side = [at(i, j, -1.), at(i + 1, j, -1.), at(i + 1, j, 1.), at(i, j, 1.)];
                let mut cap = [at(i, 0, s), at(i, 1, s), at(i + 1, 1, s), at(i + 1, 0, s)];
                if j == 0 {
                    side.reverse();
                    cap.reverse()
                }
                self.face(c, side);
                self.face(c, cap);
            }
        }
    }
}
struct Model {
    g: Glb,
    bounds: Vec<(P, P)>,
}
impl Model {
    fn new(vehicle: bool) -> Self {
        let mut g = Glb::default();
        let mut rgba = vec![];
        for y in 0..128 {
            for x in 0..128 {
                let c = COLORS[(y / 32 * 8 + x / 16) % 24];
                let [_, r, g, b] = c.to_be_bytes();
                rgba.extend([r, g, b, 255]);
            }
        }
        let t = g.png("enamels", 128, 128, &rgba);
        g.material("paint", Some(t));
        let m = g.material("bulbs", Some(t));
        g.materials[m]["emissiveTexture"] = json!({"index":t});
        g.materials[m]["emissiveFactor"] = json!([1, 1, 1]);
        if vehicle {
            g.materials.push(json!({"name":"glass","alphaMode":"BLEND","doubleSided":true,"pbrMetallicRoughness":{"metallicFactor":0,"baseColorFactor":[0.22,0.55,0.7,0.13]}}));
        }
        Self { g, bounds: vec![] }
    }
    fn point(&mut self, name: &str, p: P) -> usize {
        self.g.node(json!({"name":name,"translation":p,"extras":{"spawn":name}}))
    }
    fn child(&mut self, parent: usize, id: usize) {
        assert_eq!(self.g.roots.pop(), Some(id));
        let ch = &mut self.g.nodes[parent]["children"];
        if ch.is_null() {
            *ch = json!([])
        }
        ch.as_array_mut().unwrap().push(json!(id));
    }
    fn add(&mut self, name: &str, p: P, a: Geo, m: usize) -> usize {
        let mut lo = Vec3::MAX;
        let mut hi = Vec3::MIN;
        for v in &a.p {
            lo = lo.min((*v).into());
            hi = hi.max((*v).into())
        }
        self.bounds.push((lo.into(), hi.into()));
        let prim = self.g.prim(&a.p, &a.uv, &a.i, Some(m));
        let mesh = self.g.mesh(name, vec![prim]);
        let id = self.g.node(json!({"name":name,"translation":p,"mesh":mesh,"extras":{"kind":"vehicle"}}));
        if matches!(name, "steering_wheel" | "rpm_needle" | "speed_needle") {
            self.g.nodes[id]["extras"]["spawn"] = json!(name);
        }
        id
    }
    fn save(self, name: &str) {
        let mut doc = self.g.json();
        if name == "road" {
            doc["extensionsUsed"] = json!(["KHR_lights_punctual"]);
            doc["extensions"] = json!({"KHR_lights_punctual":{"lights":[{"type":"point","color":[1.0,0.59,0.22],"intensity":65,"range":9.0}]}});
        }
        for (a, (lo, hi)) in doc["accessors"].as_array_mut().unwrap().iter_mut().step_by(3).zip(self.bounds) {
            a["min"] = json!(lo);
            a["max"] = json!(hi);
        }
        let bytes = self.g.bytes_of(&doc);
        assert!(bytes.len() < 1_000_000);
        println!("{name} {}", bytes.len());
        fs::write(format!("game/assets/{name}.glb"), bytes).unwrap();
    }
}
fn cockpit(m: &mut Model, boat: bool) {
    let [x, y, z] = if boat { [0., 0.25, 0.35] } else { [-0.35, 0.30, -0.10] };
    m.point("driver_seat", [x, y, z]);
    let mut a = Geo::default();
    for sx in [x, -x].into_iter().take(if boat { 1 } else { 2 }) {
        a.block(1, [sx, y - 0.21, z], [0.48, 0.28, 0.47]);
        a.block(12, [sx, y - 0.065, z], [0.53, 0.13, 0.5]);
        a.rot(12, [sx, y + 0.23, z + 0.24], [0.53, 0.60, 0.13], Quat::from_rotation_x(0.12));
        a.block(11, [sx, y + 0.61, z + 0.28], [0.33, 0.16, 0.12]);
        for i in -2..=2 {
            a.block(11, [sx + i as f32 * 0.084, y + 0.24, z + 0.168], [0.076, 0.43, 0.046]);
        }
    }
    let h = if boat { 0.74 } else { 0.56 };
    let d = z - 0.68;
    let width = if boat { 0.86 } else { 1.67 };
    a.block(1, [0., h - 0.19, d - 0.13], [width, 0.32, 0.26]);
    a.block(2, [0., h - 0.035, d - 0.12], [width + 0.02, 0.07, 0.315]);
    a.block(12, [0., h - 0.10, d + 0.005], [width, 0.068, 0.018]);
    a.block(0, [x, h - 0.026, d + 0.023], [0.41, 0.211, 0.084]);
    for i in 0..2 {
        let u = x + (i as f32 - 0.5) * 0.193;
        a.ring(3, [u, h - 0.025, d + 0.068], [0.082, 0.089], 0.016, false);
        for k in 0..25 {
            let angle = (k as f32 - 12.) * TAU / 36.;
            let (s, c) = angle.sin_cos();
            let axis = vec3(s, c, 0.);
            let center = vec3(u, h - 0.025, d + 0.070) + axis * 0.069;
            let along = axis * if k % 3 == 0 { 0.0095 } else { 0.0045 };
            let across = vec3(c, -s, 0.) * 0.0015;
            a.face(
                if k > 20 { 7 } else { 5 },
                [center - across - along, center + across - along, center + across + along, center - across + along],
            );
        }
        // A row of indicator lamps below each scale.
        for j in -1..=1 {
            a.block([9, 14, 6][(j + 1) as usize], [u + j as f32 * 0.018, h - 0.075, d + 0.069], [0.012, 0.006, 0.004]);
        }
        let mut n = Geo::default();
        n.bar(7, [0.; 3], [-0.052, -0.030, 0.], 0.006);
        n.block(4, [0.; 3], [0.016, 0.016, 0.012]);
        m.add(["speed_needle", "rpm_needle"][i], [u, h - 0.025, d + 0.081], n, 0);
    }
    for k in 0..5 {
        a.block(0, [x + 0.30, h - 0.03 - k as f32 * 0.014, d + 0.02], [0.14, 0.009, 0.025]);
    }
    a.block(0, [x, h - 0.14, d + 0.14], [0.085, 0.08, 0.28]);
    let mut w = Geo::default();
    w.ring(0, [0.; 3], [0.157, 0.18], 0.033, false);
    w.ring(12, [0.; 3], [0.158, 0.177], 0.036, false);
    for s in [-1., 1.] {
        w.bar(2, [0.; 3], [s * 0.163, 0.036, 0.], 0.034)
    }
    w.block(2, [0., -0.09, 0.], [0.035, 0.15, 0.023]);
    w.block(0, [0.; 3], [0.136, 0.075, 0.055]);
    w.block(14, [0., 0., 0.03], [0.048, 0.011, 0.006]);
    m.add("steering_wheel", [x, h - 0.14, d + 0.28], w, 0);
    let id = m.add("cockpit", [0.; 3], a, 0);
    m.g.nodes[id]["extras"]["kind"] = json!("vehicle_interior");
}
fn lights(m: &mut Model, boat: bool) {
    let mut a = Geo::default();
    for (s, side) in [(-1., "l"), (1., "r")] {
        for (f, name, c) in [(-1., "head", 5), (1., "tail", 15)] {
            let p =
                if boat { [s * 0.56, 0.39, if f < 0. { -1.88 } else { 1.75 }] } else { [s * 0.62, 0.19, f * 2.046] };
            m.point(&format!("{name}_light_{side}"), p);
            a.block(c, p, [if boat { 0.13 } else { 0.36 }, 0.117, 0.034]);
        }
    }
    m.add("lamps", [0.; 3], a, 1);
}
fn car() {
    let mut m = Model::new(true);
    cockpit(&mut m, false);
    lights(&mut m, false);
    let mut a = Geo::default();
    let mut glass = Geo::default();
    a.block(1, [0., -0.235, 0.], [1.36, 0.26, 3.97]);
    a.block(8, [0., 0.185, -1.48], [1.8, 0.33, 1.11]);
    a.block(9, [0., 0.36, -1.5], [1.74, 0.04, 1.04]);
    a.block(1, [0., 0.185, 1.655], [1.55, 0.025, 0.69]);
    a.block(8, [0., 0.10, 1.66], [1.8, 0.155, 0.75]);
    a.block(8, [0., 0.13, 2.], [1.8, 0.33, 0.07]);
    a.block(12, [0., 0.18, 0.72], [1.46, 0.22, 0.52]);
    a.block(12, [0., 0.45, 1.01], [1.48, 0.52, 0.14]);
    a.block(9, [0., 1.105, 0.16], [1.68, 0.078, 1.47]);
    a.block(0, [0., 0.984, -0.535], [0.32, 0.095, 0.04]);
    a.block(21, [0., 0.984, -0.512], [0.29, 0.071, 0.008]);
    a.block(0, [0., 1.045, -0.54], [0.04, 0.06, 0.03]);
    for f in [-1., 1.] {
        a.block(0, [0., -0.09, 2. * f], [1.8, 0.18, 0.1]);
        a.block(3, [0., -0.049, 2.053 * f], [1.78, 0.024, 0.012]);
        a.block(4, [0., 0.044, 2.048 * f], [0.35, 0.085, 0.018]);
        for k in -3..=3 {
            a.block(1, [k as f32 * 0.04, 0.044, 2.06 * f], [0.018, 0.047, 0.01]);
        }
    }
    a.block(0, [0., 0.217, -2.04], [0.84, 0.20, 0.02]);
    for k in 0..4 {
        a.block(3, [0., 0.15 + k as f32 * 0.044, -2.054], [0.79, 0.012, 0.012]);
    }
    a.block(14, [0., 0.22, -2.064], [0.084, 0.072, 0.014]);
    for (s, side) in [(-1., "l"), (1., "r")] {
        for (z, end) in [(-1.32, "f"), (1.28, "r")] {
            let mut w = Geo::default();
            w.block(1, [-s * 0.04, 0., 0.], [0.25, 0.08, 0.08]);
            w.ring(0, [0.; 3], [0.19, 0.33], 0.198, true);
            w.ring(3, [s * 0.086, 0., 0.], [0.158, 0.204], 0.03, true);
            w.ring(1, [s * 0.065, 0., 0.], [0.02, 0.166], 0.022, true);
            for k in 0..4 {
                w.rot(4, [s * 0.09, 0., 0.], [0.024, 0.34, 0.038], Quat::from_rotation_x(k as f32 * TAU / 8.));
            }
            w.block(2, [s * 0.104, 0., 0.], [0.018, 0.094, 0.094]);
            m.add(&format!("wheel_{end}{side}"), [s * 0.8, -0.38, z], w, 0);
            for k in 0..8 {
                let pt = |j: f32| {
                    let (u, v) = (j * TAU / 16.).sin_cos();
                    [s * 0.892, -0.35 + 0.405 * u, z + 0.405 * v]
                };
                a.bar(1, pt(k as f32), pt(k as f32 + 1.), 0.054);
            }
        }
        a.block(8, [s * 0.805, -0.22, -0.02], [0.19, 0.235, 1.79]);
        for z in [-1.88, 1.86] {
            a.block(8, [s * 0.8, -0.14, z], [0.2, 0.365, 0.31]);
        }
        a.block(8, [s * 0.836, 0.18, 0.74], [0.124, 0.50, 1.05]);
        a.block(8, [s * 0.833, 0.28, 1.64], [0.134, 0.21, 0.76]);
        a.block(0, [s * 0.86, 0.751, 0.235], [0.064, 0.68, 0.067]);
        a.bar(8, [s * 0.86, 0.39, -0.95], [s * 0.801, 1.09, -0.54], 0.074);
        a.bar(8, [s * 0.86, 0.39, 1.32], [s * 0.801, 1.09, 0.86], 0.13);
        a.block(3, [s * 0.901, 0.35, 0.74], [0.012, 0.023, 1.045]);
        a.block(0, [s * 0.905, 0.26, 0.98], [0.03, 0.049, 0.185]);
        glass.face(
            0,
            [[s * 0.85, 0.41, 0.24], [s * 0.85, 0.41, 1.31], [s * 0.8, 1.08, 0.86], [s * 0.8, 1.08, 0.24]]
                .map(Vec3::from),
        );
        let mut door = Geo::default();
        door.block(8, [0., 0., 0.562], [0.103, 0.55, 1.12]);
        door.block(1, [-s * 0.061, 0., 0.562], [0.028, 0.51, 1.095]);
        door.block(12, [-s * 0.10, 0.02, 0.59], [0.08, 0.065, 0.56]);
        door.block(3, [s * 0.054, 0.195, 0.562], [0.012, 0.023, 1.12]);
        door.block(0, [s * 0.06, 0.105, 0.94], [0.03, 0.049, 0.185]);
        door.block(1, [s * 0.12, 0.343, 0.162], [0.22, 0.045, 0.052]);
        door.block(8, [s * 0.2, 0.41, 0.162], [0.205, 0.134, 0.10]);
        door.block(21, [s * 0.2, 0.41, 0.217], [0.18, 0.11, 0.015]);
        let id = m.add(&format!("door_{side}"), [s * 0.843, 0.155, -0.92], door, 0);
        let mut pane = Geo::default();
        pane.face(
            0,
            [[0., 0.265, 0.], [0., 0.265, 1.14], [-s * 0.04, 0.925, 1.14], [-s * 0.04, 0.925, 0.377]].map(Vec3::from),
        );
        let child = m.add(&format!("glass_{side}"), [0.; 3], pane, 2);
        m.child(id, child);
    }
    for (b, t) in [(-0.96, -0.54), (1.33, 0.86)] {
        glass.face(0, [[-0.86, 0.37, b], [0.86, 0.37, b], [0.8, 1.09, t], [-0.8, 1.09, t]].map(Vec3::from));
    }
    let mut boot = Geo::default();
    boot.block(1, [0., -0.044, 0.36], [1.32, 0.016, 0.49]);
    boot.block(9, [0., 0., 0.36], [1.55, 0.075, 0.72]);
    boot.block(3, [0., 0., 0.723], [1.52, 0.025, 0.016]);
    m.add("boot", [0., 0.374, 1.31], boot, 0);
    a.block(2, [-0.58, -0.209, 1.97], [0.10, 0.085, 0.24]);
    m.point("exhaust", [-0.58, -0.209, 2.09]);
    m.add("body", [0.; 3], a, 0);
    m.add("windows", [0.; 3], glass, 2);
    m.save("car");
}
fn boat() {
    let mut m = Model::new(true);
    cockpit(&mut m, true);
    lights(&mut m, true);
    let mut a = Geo::default();
    // Keel, chine, rubbing strip and gunwale along successive hull stations.
    let stations = [(-2.25, 0.045), (-1.75, 0.85), (-0.8, 0.95), (1.8, 0.95)];
    let outer =
        [(-0.35, -0.08, 0., 0.93, 8), (-0.08, 0.14, 0.93, 1., 23), (0.14, 0.22, 1., 1., 7), (0.22, 0.35, 1., 1., 23)];
    let (stern, width) = stations[stations.len() - 1];
    for s in [-1., 1.] {
        for w in stations.windows(2) {
            let pt = |(z, x): (f32, f32), y: f32, r: f32| vec3(s * x * r, y, z);
            for (y, h, r, t, c) in outer.into_iter().chain([(0.35, 0.35, 1., 0.88, 11), (0.35, 0.04, 0.88, 0.87, 4)]) {
                let mut v = [pt(w[0], y, r), pt(w[0], h, t), pt(w[1], h, t), pt(w[1], y, r)];
                if s < 0. {
                    v.reverse()
                }
                a.face(c, v);
            }
            a.bar(1, pt(w[0], 0.31, 1.).into(), pt(w[1], 0.31, 1.).into(), 0.042);
            if w[0].0 < -0.8 {
                let mut deck = [pt(w[0], 0.344, 0.), pt(w[0], 0.344, 0.91), pt(w[1], 0.344, 0.91), pt(w[1], 0.344, 0.)];
                if s > 0. {
                    deck.reverse()
                }
                a.face(23, deck);
            }
        }
        a.bar(3, [s * 0.75, 0.35, -0.79], [s * 0.73, 0.94, -0.57], 0.035);
        a.bar(3, [s * 0.74, 0.94, -0.57], [s * 0.88, 0.36, 0.19], 0.035);
        a.block(1, [s * 0.56, 0.36, -1.88], [0.15, 0.08, 0.12]);
    }
    // Split the V at the centreline so both triangles have area.
    let pt = |x: f32, y| vec3(x * width, y, stern);
    for (y, h, r, t, c) in outer {
        let v = if r == 0. {
            [pt(0., y), pt(t, h), pt(0., h), pt(-t, h)]
        } else {
            [pt(-r, y), pt(r, y), pt(t, h), pt(-t, h)]
        };
        a.face(c, v);
    }
    a.block(4, [0., 0.195, stern - 0.055], [width * 1.76, 0.31, 0.10]);
    a.block(4, [0., 0.01, -2.245], [0.09, 0.68, 0.012]);
    for i in -6..=6 {
        a.block(11, [i as f32 * 0.127, 0.03, 0.44], [0.124, 0.04, 2.52]);
    }
    a.block(23, [0., 0.31, -0.655], [1.49, 0.55, 0.32]);
    a.block(8, [0., 0.18, 1.39], [1.58, 0.25, 0.41]);
    a.block(23, [0., 0.32, 1.39], [1.58, 0.056, 0.41]);
    a.block(3, [0., 0.94, -0.57], [1.49, 0.035, 0.035]);
    let mut glass = Geo::default();
    glass.face(
        0,
        [[-0.75, 0.35, -0.79], [0.75, 0.35, -0.79], [0.73, 0.94, -0.57], [-0.73, 0.94, -0.57]].map(Vec3::from),
    );
    m.add("windscreen", [0.; 3], glass, 2);
    m.add("hull", [0.; 3], a, 0);
    let mut motor = Geo::default();
    motor.block(2, [0., 0.17, -0.121], [0.16, 0.119, 0.30]);
    motor.block(1, [0., 0.48, 0.], [0.41, 0.47, 0.47]);
    motor.block(7, [0., 0.47, 0.], [0.42, 0.078, 0.48]);
    motor.block(2, [0., 0.05, 0.], [0.127, 0.46, 0.17]);
    let id = m.add("outboard", [0., 0., 2.], motor, 0);
    let mut prop = Geo::default();
    for i in 0..3 {
        let r = Quat::from_rotation_z(TAU * i as f32 / 3.);
        prop.rot(3, (r * vec3(0., 0.091, 0.)).into(), [0.077, 0.178, 0.023], r * Quat::from_rotation_y(0.41));
    }
    prop.block(1, [0.; 3], [0.07, 0.07, 0.12]);
    let child = m.add("propeller", [0., -0.20, 0.], prop, 0);
    m.child(id, child);
    m.point("exhaust", [0., 0.23, 2.16]);
    m.save("boat");
}
fn scenery(m: &mut Model, name: &str, a: Geo, mat: usize) {
    let id = m.add(name, [0.; 3], a, mat);
    m.g.nodes[id]["extras"] = json!({"kind":"building","zone":name.split('_').next().unwrap(),"light_static":true});
}
fn tree(a: &mut Geo, x: f32, z: f32) {
    a.block(13, [x, 1.67, z], [0.32, 3.34, 0.32]);
    for s in [-1., 1.] {
        a.bar(13, [x, 1.65, z], [x + s * 1.1, 3.6, z], 0.18);
        a.rot(19, [x + s * 0.74, 3.88, z], [1.82, 2.36, 2.14], Quat::from_rotation_z(s * 0.39));
    }
    a.rot(20, [x, 5., z], [1.94, 2.38, 1.98], Quat::from_rotation_y(0.64));
}
fn road() {
    let mut m = Model::new(false);
    let mut end_profile = None;
    for name in ["highway", "bridge", "checkpoint", "junction"] {
        let mut a = Geo::default();
        let mut lit = Geo::default();
        let bridge = name == "bridge";
        let stop = name == "checkpoint";
        a.block(16, [0., -0.13, 0.], [12., 0.26, 25.]);
        for i in -2..=2 {
            a.block(5, [0., 0.006, i as f32 * 5.], [0.107, 0.012, 2.35]);
        }
        for s in [-1., 1.] {
            // Shared end cross-section. The approach tapers along the last two metres.
            let section = |z: f32| {
                let t = ((12.5 - z.abs()) * 0.5).min(1.);
                if bridge {
                    (4.5 + 0.5 * (1. - t), 1. - 0.2 * t, 0.14 + 0.02 * t, 0.9 + 0.4 * t)
                } else {
                    (5., 1., 0.14, if stop { 0.9 + 0.5 * t } else { 0.9 })
                }
            };
            for [l, r] in [[-12.5, -10.5], [-10.5, 10.5], [10.5, 12.5]] {
                let profile = |z: f32| {
                    let (x, w, h, b) = section(z);
                    [(x, 0.), (x, h), (x + w - 0.12, h), (x + w - 0.12, b), (x + w, b), (x + w, 0.)]
                        .map(|(u, y)| vec3(s * u, y, z))
                };
                let (p, q) = (profile(l), profile(r));
                for (k, c) in [22, 3, 2, 4, 2].into_iter().enumerate() {
                    let mut v = [p[k], q[k], q[k + 1], p[k + 1]];
                    if s < 0. {
                        v.reverse()
                    }
                    a.face(c, v);
                }
            }
            a.block(4, [s * 4.28, 0.007, 0.], [0.088, 0.014, 25.]);
            for i in -2..=2 {
                let z = i as f32 * 5.;
                let (x, w, _, h) = section(z);
                lit.block(14, [s * (x + w - 0.13), h - 0.17, z], [0.046, 0.094, 0.188]);
            }
            for z in [-6.25, 6.25] {
                a.block(0, [s * 5.17, 2.76, z], [0.12, 5.24, 0.12]);
                a.bar(0, [s * 5.17, 5.32, z], [s * 3.84, 5.67, z], 0.11);
                a.block(1, [s * 3.88, 5.62, z], [0.83, 0.18, 0.40]);
                m.g.node(json!({"name":format!("{name}_lamp_{s}_{z}"),"translation":[s*3.88,5.34,z],
                "extras":{"zone":name},"extensions":{"KHR_lights_punctual":{"light":0}}}));
                lit.block(14, [s * 3.88, 5.50, z], [0.73, 0.092, 0.32]);
            }
            if bridge {
                // Abutments continue the pavement beyond the join.
                for z in [-11.5, 11.5] {
                    a.block(2, [s * 11., 0.01, z], [10., 0.18, 2.]);
                }
                for z in [-8., 8.] {
                    a.block(2, [s * 5.72, 3.57, z], [0.59, 7.14, 0.68]);
                }
                for i in -4..=4 {
                    let z = i as f32 * 2.;
                    let y = 2. + z * z * 0.077;
                    a.bar(3, [s * 5.4, 1.26, z], [s * 5.7, y, z], 0.06);
                    if i < 4 {
                        a.bar(3, [s * 5.7, y, z], [s * 5.7, 2. + (z + 2.).powi(2) * 0.077, z + 2.], 0.154);
                    }
                }
                continue;
            }
            a.block(2, [s * 11., 0.01, 0.], [10., 0.18, 25.]);
            if name == "junction" && s > 0. {
                a.block(16, [11., 0.11, 0.], [10., 0.02, 7.]);
                for i in 0..6 {
                    a.block(4, [7.4, 0.13, i as f32 - 2.5], [1.64, 0.02, 0.42]);
                }
            }
            for j in -1..=1 {
                let z = j as f32 * 8.;
                if j == 0 && s > 0. && name == "junction" {
                    continue;
                }
                let h = if j == 0 { 11. } else { 8. };
                a.block(if j == 0 { 18 } else { 17 }, [s * 12.5, h * 0.5, z], [6., h, 7.86]);
                a.block(1, [s * 12.5, h, z], [6.45, 0.34, 8.]);
                a.block(13, [s * 9.42, 1.29, z], [0.21, 2.56, 1.55]);
                for k in 0..3 {
                    for f in [-1., 1.] {
                        let p = [s * 9.44, 1.75 + k as f32 * 2.65, z + f * 2.18];
                        if (j + k) % 3 == 0 {
                            lit.block(14, p, [0.16, 1.45, 1.54]);
                        } else {
                            a.block(0, p, [0.16, 1.45, 1.54]);
                        }
                        a.block(1, [s * 9.33, p[1], p[2]], [0.09, 1.49, 0.076]);
                    }
                }
                if j != 0 || s < 0. {
                    tree(&mut a, s * 7.76, z + 1.);
                }
            }
        }
        if stop {
            a.block(9, [7.65, 3.16, 0.], [2.94, 0.26, 6.]);
            lit.block(5, [7.65, 3., 0.], [2.3, 0.069, 5.51]);
            for z in [-2.68, 2.68] {
                a.block(1, [8.6, 1.5, z], [0.16, 3., 0.16]);
            }
            a.block(11, [7.91, 0.56, 0.], [0.59, 0.16, 4.8]);
            for z in [-2., 2.] {
                a.block(0, [7.91, 0.31, z], [0.45, 0.55, 0.16]);
            }
            a.block(9, [6.32, 1.91, 3.37], [0.11, 3.82, 0.11]);
            a.block(10, [6.32, 3.66, 3.37], [0.98, 0.94, 0.13]);
            lit.block(5, [6.32, 3.66, 3.45], [0.65, 0.41, 0.044]);
        }
        // Every tile can follow every other tile, in either order.
        for end in [-12.5, 12.5] {
            let mut profile: Vec<_> =
                a.p.iter()
                    .zip(&a.uv)
                    .filter(|(p, _)| p[2] == end)
                    .map(|(p, uv)| [p[0], p[1], uv[0], uv[1]].map(f32::to_bits))
                    .collect();
            profile.sort_unstable();
            profile.dedup();
            assert!(!profile.is_empty());
            assert_eq!(end_profile.get_or_insert_with(|| profile.clone()), &profile);
        }
        scenery(&mut m, name, a, 0);
        scenery(&mut m, &format!("{name}_lights"), lit, 1);
    }
    m.save("road");
}
fn pool() {
    let mut m = Model::new(false);
    let mut a = Geo::default();
    a.block(19, [0., -3.1, 0.], [60., 0.2, 60.]);
    for s in [-1., 1.] {
        a.block(3, [s * 29., -1.22, 0.], [2., 3.56, 60.]);
        a.block(3, [0., -1.22, s * 29.], [56., 3.56, 2.]);
        for i in -4..=4 {
            let u = i as f32 * 6.;
            tree(&mut a, s * 29., u);
            if i != 0 {
                tree(&mut a, u, s * 29.);
            }
        }
    }
    scenery(&mut m, "pool", a, 0);
    let mut a = Geo::default();
    for s in [-1., 1.] {
        a.block(12, [s * 1., 0.32, 21.], [0.18, 0.26, 14.]);
        for i in 0..4 {
            let z = 14.3 + i as f32 * 4.4;
            a.block(12, [s * 1.34, -1., z], [0.25, 4.19, 0.25]);
            a.block(5, [s * 1.34, 0.94, z], [0.26, 0.12, 0.26]);
        }
    }
    for i in 0..40 {
        a.block(if i % 3 == 0 { 12 } else { 11 }, [0., 0.5, 14.175 + i as f32 * 0.35], [2.55, 0.12, 0.343]);
    }
    scenery(&mut m, "pool_jetty", a, 0);
    m.save("pool");
}
fn main() {
    car();
    boat();
    road();
    pool();
}
