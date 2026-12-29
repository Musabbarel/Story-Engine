//! Low-poly people, hands and a car, built in code for the night street and for tests.

use std::f32::consts::TAU;
use std::sync::OnceLock;

use glam::{Mat4, Quat, Vec2, Vec3};

use crate::anim::{Bone, Character, Clip, Skeleton, Socket, Tracks, Transform};
use crate::render::{SkinVertex, Vertex};

/// Cross-section of a loft: `center + a * sin + b * cos`.
#[derive(Clone, Copy)]
struct Ring {
    center: Vec3,
    a: Vec3,
    b: Vec3,
    /// Two bones, and the weight of the second.
    bones: (u8, u8, f32),
}

/// Upright ring: half width in x, half depth in z.
fn flat(x: f32, y: f32, z: f32, rx: f32, rz: f32, bones: (u8, u8, f32)) -> Ring {
    Ring { center: Vec3::new(x, y, z), a: Vec3::X * rx, b: Vec3::Z * rz, bones }
}

/// Texture area in texels of a 128 x 128 layer: left, top, right, bottom.
type Area = [f32; 4];

#[derive(Default, Clone)]
pub struct Model {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub skin: Vec<SkinVertex>,
}

impl Model {
    /// Tube through `rings` with closed ends. `square` 1 = round, towards 0 = boxy.
    fn loft(&mut self, sides: u32, square: f32, area: Area, rings: &[Ring]) {
        let length: Vec<f32> = rings
            .iter()
            .scan((rings[0].center, 0.0), |(last, sum), r| {
                *sum += r.center.distance(*last);
                *last = r.center;
                Some(*sum)
            })
            .collect();
        let whole = length[rings.len() - 1].max(1e-6);
        let point = |ring: usize, i: u32| {
            let r = &rings[ring];
            let bulge = |v: f32| v.signum() * v.abs().powf(square);
            let (sin, cos) = (i as f32 / sides as f32 * TAU).sin_cos();
            r.center + r.a * bulge(sin) + r.b * bulge(cos)
        };
        // Which way round the ring goes decides the winding.
        let axis = rings[rings.len() - 1].center - rings[0].center;
        let outwards = rings[0].b.cross(rings[0].a).dot(axis) > 0.0;
        let first = self.vertices.len() as u32;
        for (j, r) in rings.iter().enumerate() {
            for i in 0..=sides {
                let around = point(j, (i + 1) % sides) - point(j, (i + sides - 1) % sides);
                let along = point((j + 1).min(rings.len() - 1), i) - point(j.saturating_sub(1), i);
                let n = around.cross(along).normalize_or(Vec3::Y);
                let n = if outwards { n } else { -n };
                let at = Vec2::new(i as f32 / sides as f32, length[j] / whole);
                self.vertex(point(j, i), n, at, area, r.bones);
            }
        }
        let quad = |a: u32, b: u32, c: u32, d: u32| if outwards { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] };
        for j in 0..rings.len() as u32 - 1 {
            for i in 0..sides {
                let a = first + j * (sides + 1) + i;
                self.indices.extend(quad(a, a + 1, a + sides + 2, a + sides + 1));
            }
        }
        for (ring, last) in [(0, false), (rings.len() - 1, true)] {
            let n = if last { axis } else { -axis }.normalize_or(Vec3::Y);
            let middle = self.vertices.len() as u32;
            let v = length[ring] / whole;
            self.vertex(rings[ring].center, n, Vec2::new(0.5, v), area, rings[ring].bones);
            for i in 0..sides {
                self.vertex(point(ring, i), n, Vec2::new(i as f32 / sides as f32, v), area, rings[ring].bones);
            }
            for i in 0..sides {
                let (a, b) = (middle + 1 + i, middle + 1 + (i + 1) % sides);
                self.indices.extend(if outwards == last { [middle, a, b] } else { [middle, b, a] });
            }
        }
    }

    fn vertex(&mut self, p: Vec3, n: Vec3, at: Vec2, area: Area, (first, second, blend): (u8, u8, f32)) {
        let [left, top, right, bottom] = area;
        // Half a texel inside, so that nearest filtering stays in the area.
        let uv = Vec2::new(left + 0.5 + (right - left - 1.0) * at.x, top + 0.5 + (bottom - top - 1.0) * at.y);
        self.vertices.push(Vertex::new(p, n, uv / 128.0, at));
        let w = (blend * 255.0).round() as u8;
        self.skin.push(SkinVertex { joints: [first, second, 0, 0], weights: [255 - w, w, 0, 0] });
    }

    pub fn triangles(&self) -> u32 {
        self.indices.len() as u32 / 3
    }
}

// -------------------------------------------------------------- person

const HIPS: u8 = 0;
const SPINE: u8 = 1;
const CHEST: u8 = 2;
const NECK: u8 = 3;
const HEAD: u8 = 4;
/// Upper arm, forearm, hand; left (-x), then right.
const ARMS: [u8; 2] = [5, 8];
/// Thigh, shin, foot; left, then right.
const LEGS: [u8; 2] = [11, 14];

// Areas of the person texture, see `person_texel`.
const COAT: Area = [0.0, 0.0, 64.0, 64.0];
const SLEEVE: Area = [64.0, 0.0, 96.0, 32.0];
const TROUSERS: Area = [96.0, 0.0, 128.0, 32.0];
const SHOE: Area = [64.0, 32.0, 96.0, 64.0];
const SKIN: Area = [96.0, 32.0, 128.0, 64.0];
const FACE: Area = [0.0, 64.0, 64.0, 128.0];
const HAT: Area = [64.0, 64.0, 128.0, 96.0];
const SCARF: Area = [64.0, 96.0, 128.0, 128.0];

/// Standing person of 1.78 m in a winter coat, facing -z, feet at y = 0. One texture layer, `person_texel`.
pub fn person() -> Model {
    let mut m = Model::default();
    let one = |bone| (bone, bone, 0.0);
    m.loft(
        12,
        0.85,
        COAT,
        &[
            flat(0.0, 0.60, 0.010, 0.215, 0.165, one(HIPS)),
            flat(0.0, 0.80, 0.005, 0.200, 0.150, one(HIPS)),
            flat(0.0, 0.98, 0.000, 0.180, 0.130, (HIPS, SPINE, 0.3)),
            flat(0.0, 1.10, 0.000, 0.172, 0.122, (SPINE, CHEST, 0.2)),
            flat(0.0, 1.27, -0.008, 0.198, 0.138, (SPINE, CHEST, 0.8)),
            flat(0.0, 1.40, 0.000, 0.205, 0.125, one(CHEST)),
            flat(0.0, 1.46, 0.006, 0.150, 0.100, one(CHEST)),
            flat(0.0, 1.50, 0.008, 0.085, 0.082, (CHEST, NECK, 0.5)),
        ],
    );
    m.loft(
        10,
        1.0,
        SCARF,
        &[
            flat(0.0, 1.455, -0.004, 0.105, 0.100, one(CHEST)),
            flat(0.0, 1.495, -0.012, 0.112, 0.108, (CHEST, NECK, 0.5)),
            flat(0.0, 1.535, -0.004, 0.080, 0.082, one(NECK)),
        ],
    );
    m.loft(
        12,
        0.92,
        FACE,
        &[
            flat(0.0, 1.500, 0.005, 0.050, 0.055, one(NECK)),
            flat(0.0, 1.535, -0.022, 0.050, 0.072, one(HEAD)),
            flat(0.0, 1.565, -0.018, 0.066, 0.088, one(HEAD)),
            flat(0.0, 1.610, -0.010, 0.075, 0.095, one(HEAD)),
            flat(0.0, 1.660, -0.006, 0.079, 0.098, one(HEAD)),
            flat(0.0, 1.710, -0.004, 0.077, 0.095, one(HEAD)),
            flat(0.0, 1.750, 0.000, 0.055, 0.070, one(HEAD)),
        ],
    );
    // Nose and ears.
    let nose = |y: f32, z: f32, r: f32| flat(0.0, y, z, r, r, one(HEAD));
    m.loft(4, 1.0, SKIN, &[nose(1.598, -0.112, 0.014), nose(1.612, -0.114, 0.012), nose(1.648, -0.098, 0.006)]);
    for side in [-1.0, 1.0] {
        let ear = |y: f32, r: f32| flat(side * 0.080, y, 0.004, r * 0.5, r, one(HEAD));
        m.loft(5, 1.0, SKIN, &[ear(1.590, 0.010), ear(1.620, 0.019), ear(1.640, 0.012)]);
    }
    m.loft(
        12,
        0.95,
        HAT,
        &[
            flat(0.0, 1.668, 0.002, 0.087, 0.105, one(HEAD)),
            flat(0.0, 1.700, 0.002, 0.089, 0.106, one(HEAD)),
            flat(0.0, 1.745, 0.004, 0.078, 0.092, one(HEAD)),
            flat(0.0, 1.780, 0.006, 0.045, 0.052, one(HEAD)),
            flat(0.0, 1.790, 0.006, 0.012, 0.014, one(HEAD)),
        ],
    );
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let (upper, fore, hand) = (ARMS[i], ARMS[i] + 1, ARMS[i] + 2);
        let at = |x: f32, y: f32, z: f32, rx: f32, rz: f32, bones| flat(side * x, y, z, rx, rz, bones);
        m.loft(
            8,
            1.0,
            SLEEVE,
            &[
                at(0.165, 1.445, 0.0, 0.030, 0.045, (CHEST, upper, 0.5)),
                at(0.200, 1.420, 0.0, 0.058, 0.068, (CHEST, upper, 0.7)),
                at(0.225, 1.340, 0.0, 0.058, 0.066, one(upper)),
                at(0.243, 1.210, 0.0, 0.052, 0.058, (upper, fore, 0.15)),
                at(0.252, 1.150, 0.0, 0.050, 0.056, (upper, fore, 0.5)),
                at(0.260, 1.090, 0.0, 0.048, 0.054, (upper, fore, 0.85)),
                at(0.278, 0.910, 0.0, 0.043, 0.050, one(fore)),
            ],
        );
        m.loft(
            6,
            0.9,
            SKIN,
            &[
                at(0.278, 0.930, 0.000, 0.022, 0.030, one(fore)),
                at(0.283, 0.880, -0.002, 0.018, 0.038, one(hand)),
                at(0.287, 0.820, -0.006, 0.018, 0.042, one(hand)),
                at(0.284, 0.755, -0.010, 0.015, 0.034, one(hand)),
                at(0.278, 0.725, -0.012, 0.009, 0.020, one(hand)),
            ],
        );
        let (thigh, shin, foot) = (LEGS[i], LEGS[i] + 1, LEGS[i] + 2);
        m.loft(
            8,
            0.95,
            TROUSERS,
            &[
                at(0.092, 0.880, 0.0, 0.088, 0.100, one(thigh)),
                at(0.096, 0.700, 0.0, 0.080, 0.092, one(thigh)),
                at(0.099, 0.560, 0.0, 0.068, 0.080, (thigh, shin, 0.15)),
                at(0.100, 0.500, -0.004, 0.064, 0.076, (thigh, shin, 0.5)),
                at(0.101, 0.440, 0.002, 0.062, 0.074, (thigh, shin, 0.85)),
                at(0.104, 0.250, 0.010, 0.060, 0.072, one(shin)),
                at(0.106, 0.090, 0.006, 0.058, 0.070, one(shin)),
            ],
        );
        // Shoe from heel to toe.
        let sole = |z: f32, half: f32, height: f32| Ring {
            center: Vec3::new(side * 0.106, height, z),
            a: Vec3::X * half,
            b: Vec3::Y * height,
            bones: one(foot),
        };
        m.loft(
            8,
            0.6,
            SHOE,
            &[
                sole(0.085, 0.036, 0.045),
                sole(0.050, 0.044, 0.066),
                sole(-0.030, 0.046, 0.060),
                sole(-0.110, 0.051, 0.036),
                sole(-0.165, 0.040, 0.026),
            ],
        );
    }
    m
}

/// Colors of a person: coat, trousers, hat, scarf.
const CLOTHES: [[[f32; 3]; 4]; 3] = [
    [[0.30, 0.27, 0.22], [0.14, 0.15, 0.20], [0.42, 0.12, 0.10], [0.62, 0.56, 0.44]],
    [[0.38, 0.13, 0.12], [0.17, 0.16, 0.15], [0.16, 0.18, 0.24], [0.20, 0.26, 0.36]],
    [[0.16, 0.22, 0.32], [0.22, 0.20, 0.17], [0.50, 0.44, 0.34], [0.44, 0.16, 0.14]],
];
const SKIN_COLOR: [f32; 3] = [0.80, 0.57, 0.46];

/// Texture of `person`, 128 x 128 texels, sRGB.
pub fn person_texel(kind: usize, x: u32, y: u32) -> [f32; 4] {
    let [coat, trousers, hat, scarf] = CLOTHES[kind % CLOTHES.len()];
    let inside = |a: Area| x as f32 >= a[0] && (x as f32) < a[2] && y as f32 >= a[1] && (y as f32) < a[3];
    let weave = |c: [f32; 3], v: f32| c.map(|c| c * v);
    let thread = if (x + y) % 4 < 2 { 1.0 } else { 0.9 };
    let c = if inside(COAT) {
        // Hem (y = 0) to collar; the front is in the middle.
        let front = (x as i32 - 32).abs();
        match () {
            () if front < 1 => weave(coat, 0.45),
            () if front == 4 && y % 9 == 5 && y > 12 => [0.62, 0.56, 0.40],
            () if (26..30).contains(&y) => weave(coat, if front < 3 { 1.5 } else { 0.55 }),
            () if (15..17).contains(&y) && (8..18).contains(&front) => weave(coat, 0.6),
            () => weave(coat, thread * (0.85 + y as f32 / 64.0 * 0.25)),
        }
    } else if inside(SLEEVE) {
        weave(coat, if y >= 29 { 0.55 } else { thread })
    } else if inside(TROUSERS) {
        weave(trousers, if x == 104 || x == 120 { 1.3 } else { thread })
    } else if inside(SHOE) {
        if !(72..=88).contains(&x) { [0.05, 0.045, 0.04] } else { [0.13, 0.09, 0.07] }
    } else if inside(SKIN) {
        SKIN_COLOR
    } else if inside(FACE) {
        face_texel(x as i32 - 32, y as i32 - 64)
    } else if inside(HAT) {
        weave(hat, if y < 72 { 0.7 } else { 1.0 } * if x % 4 < 2 { 1.0 } else { 0.8 })
    } else {
        weave(scarf, if x % 8 < 2 { 0.6 } else { thread })
    };
    [c[0], c[1], c[2], 1.0]
}

/// `x` = texels beside the middle of the face, `y` = 0 at the neck to 63 at the top of the head.
fn face_texel(x: i32, y: i32) -> [f32; 3] {
    let shade = |v: f32| SKIN_COLOR.map(|c| c * v);
    let side = x.abs();
    if y >= 38 && side >= 15 || y >= 48 {
        return [0.16, 0.11, 0.08];
    }
    match (side, y) {
        (4..=7, 36..=37) => [0.22, 0.15, 0.11],
        (5..=6, 33..=34) => [0.07, 0.06, 0.07],
        (4..=7, 33..=34) => [0.86, 0.84, 0.80],
        (3..=8, 31..=35) => shade(0.82),
        (0..=3, 20..=21) => [0.52, 0.27, 0.24],
        (0..=4, 17..=19) => shade(0.88),
        (_, 0..=9) => shade(0.72),
        (9..=14, 22..=28) => shade(0.92),
        _ => shade(1.0),
    }
}

/// Bones of `person`: name, parent, joint position.
const BONES: [(&str, Option<usize>, [f32; 3]); 17] = [
    ("hips", None, [0.0, 0.95, 0.0]),
    ("spine", Some(0), [0.0, 1.08, 0.0]),
    ("chest", Some(1), [0.0, 1.25, 0.0]),
    ("neck", Some(2), [0.0, 1.49, 0.005]),
    ("head", Some(3), [0.0, 1.55, 0.0]),
    ("upper_arm_l", Some(2), [-0.195, 1.42, 0.0]),
    ("forearm_l", Some(5), [-0.252, 1.15, 0.0]),
    ("hand_l", Some(6), [-0.278, 0.91, 0.0]),
    ("upper_arm_r", Some(2), [0.195, 1.42, 0.0]),
    ("forearm_r", Some(8), [0.252, 1.15, 0.0]),
    ("hand_r", Some(9), [0.278, 0.91, 0.0]),
    ("thigh_l", Some(0), [-0.092, 0.90, 0.0]),
    ("shin_l", Some(11), [-0.100, 0.50, 0.0]),
    ("foot_l", Some(12), [-0.106, 0.09, 0.0]),
    ("thigh_r", Some(0), [0.092, 0.90, 0.0]),
    ("shin_r", Some(14), [0.100, 0.50, 0.0]),
    ("foot_r", Some(15), [0.106, 0.09, 0.0]),
];

/// Actions `idle` and `walk` (see `walk_speed`) of `person`. Built once, lives forever.
pub fn person_actions() -> &'static Character {
    static CHARACTER: OnceLock<Character> = OnceLock::new();
    static CLIPS: OnceLock<[Clip; 2]> = OnceLock::new();
    CHARACTER.get_or_init(|| {
        let clips = CLIPS.get_or_init(|| [clip(4.0, idle), clip(1.1, walk)]);
        let text = r#"(actions: [
            (name: "idle", clip: "idle", fade: 0.25, loop: true),
            (name: "walk", clip: "walk", fade: 0.25, loop: true),
        ])"#;
        let clips = [("idle", &clips[0]), ("walk", &clips[1])];
        Character::parse("person", text, &clips, &[]).unwrap_or_else(|e| panic!("built-in actions: {e:?}"))
    })
}

pub fn person_skeleton() -> &'static Skeleton {
    static SKELETON: OnceLock<Skeleton> = OnceLock::new();
    SKELETON.get_or_init(|| {
        let bone = |&(name, parent, at): &(&str, Option<usize>, [f32; 3])| {
            let at = Vec3::from(at);
            let from = parent.map_or(Vec3::ZERO, |p| Vec3::from(BONES[p].2));
            Bone {
                name: name.into(),
                parent,
                rest: Transform { translation: at - from, ..Transform::IDENTITY },
                inverse_bind: Mat4::from_translation(-at),
            }
        };
        let offset = Mat4::from_translation(Vec3::new(0.0, -0.08, -0.03));
        let hand = |name: &str, bone| Socket { name: name.into(), bone, offset };
        Skeleton::new(BONES.iter().map(bone).collect(), vec![hand("hand_l", 7), hand("hand_r", 10)])
            .expect("the built-in skeleton is valid")
    })
}

/// Samples a pose function, rotation per bone and lift of the hips over 0..1, into a looping clip.
fn clip(seconds: f32, pose: fn(f32) -> ([Quat; 17], f32)) -> Clip {
    const KEYS: u32 = 16;
    let skeleton = person_skeleton();
    let mut tracks = vec![Tracks::default(); BONES.len()];
    for k in 0..=KEYS {
        let t = k as f32 / KEYS as f32;
        let (turns, lift) = pose(t % 1.0);
        for (track, turn) in tracks.iter_mut().zip(turns) {
            track.rotation.push((t * seconds, turn));
        }
        let hips = skeleton.bones()[0].rest.translation;
        tracks[0].translation.push((t * seconds, hips + Vec3::Y * lift));
    }
    Clip::new(skeleton, f64::from(seconds), &tracks).expect("the built-in clip is valid")
}

fn idle(t: f32) -> ([Quat; 17], f32) {
    let mut q = [Quat::IDENTITY; 17];
    let (breath, sway) = ((t * TAU * 2.0).sin(), (t * TAU).sin());
    q[CHEST as usize] = Quat::from_rotation_x(breath * 0.015);
    q[SPINE as usize] = Quat::from_rotation_z(sway * 0.012);
    q[HEAD as usize] = Quat::from_rotation_y(sway * 0.35) * Quat::from_rotation_x(-0.05);
    for (i, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        q[usize::from(ARMS[i])] = Quat::from_rotation_z(side * (0.03 + breath * 0.008));
        q[usize::from(ARMS[i]) + 1] = Quat::from_rotation_x(0.22);
    }
    (q, 0.0)
}

fn walk(t: f32) -> ([Quat; 17], f32) {
    let mut q = [Quat::IDENTITY; 17];
    let swing = (t * TAU).cos();
    q[HIPS as usize] = Quat::from_rotation_y(swing * 0.08);
    q[SPINE as usize] = Quat::from_rotation_x(-0.05);
    q[CHEST as usize] = Quat::from_rotation_y(-swing * 0.16);
    q[HEAD as usize] = Quat::from_rotation_y(swing * 0.08);
    for (i, shift) in [0.0, 0.5].into_iter().enumerate() {
        // 0 = this leg is farthest ahead, 0.5 = farthest behind, then it swings forwards with a bent knee.
        let phase = (t + shift) % 1.0;
        let ahead = (phase * TAU).cos();
        let knee = 0.10 + 0.95 * (-((phase - 0.72) / 0.13).powi(2)).exp();
        let leg = usize::from(LEGS[i]);
        q[leg] = Quat::from_rotation_x(0.06 + ahead * 0.44);
        q[leg + 1] = Quat::from_rotation_x(-knee);
        // Flat while it carries, toes down when it pushes off.
        let level = if phase < 0.45 { knee - 0.06 - ahead * 0.44 } else { -0.25 };
        q[leg + 2] = Quat::from_rotation_x(level * 0.8);
        let (arm, side) = (usize::from(ARMS[i]), if i == 0 { -1.0 } else { 1.0 });
        q[arm] = Quat::from_rotation_x(-ahead * 0.42) * Quat::from_rotation_z(side * 0.04);
        q[arm + 1] = Quat::from_rotation_x(0.35 - ahead * 0.15);
    }
    (q, (t * 2.0 * TAU).cos() * -0.018 - 0.012)
}

// ---------------------------------------------------------------- hand

/// Left (-1) or right (1) hand: wrist at the origin, fingers along +y, palm towards -z. `bend` = radians per joint
/// of index, middle, ring and little finger. `pinch` moves the thumb from beside the hand (0) onto the tip of the
/// index finger (1). Also returns the point between the two tips.
pub fn hand(side: f32, bend: [f32; 4], pinch: f32) -> (Model, Vec3) {
    let mut m = Model::default();
    let whole = [0.0, 0.0, 128.0, 128.0];
    let slab = |y: f32, x: f32, half: f32, z: f32, depth: f32| flat(side * x, y, z, half, depth, (0, 0, 0.0));
    m.loft(
        8,
        0.8,
        whole,
        &[
            slab(-0.030, 0.000, 0.026, 0.000, 0.020),
            slab(0.004, 0.000, 0.028, 0.000, 0.018),
            slab(0.036, -0.002, 0.038, 0.000, 0.017),
            slab(0.074, 0.000, 0.041, 0.002, 0.014),
            slab(0.096, 0.000, 0.038, 0.002, 0.010),
        ],
    );
    let mirror = Vec3::new(side, 1.0, 1.0);
    // Points along a finger with the radius there.
    let mut finger = |points: [(Vec3, f32); 5]| {
        let rings: Vec<Ring> = (0..5)
            .map(|i| {
                let along = points[(i + 1).min(4)].0 - points[i.max(1) - 1].0;
                let wide = along.cross(Vec3::Z).normalize_or(Vec3::X);
                let deep = wide.cross(along).normalize();
                let (center, r) = points[i];
                Ring { center: center * mirror, a: wide * mirror * r, b: deep * mirror * r, bones: (0, 0, 0.0) }
            })
            .collect();
        m.loft(6, 1.0, whole, &rings);
    };
    // The thumb is at -x, which is the left of a right hand seen from its back.
    let fingers = [
        (Vec3::new(-0.029, 0.080, 0.0), 0.080, 0.0095),
        (Vec3::new(-0.010, 0.084, 0.0), 0.088, 0.0098),
        (Vec3::new(0.010, 0.082, 0.0), 0.082, 0.0095),
        (Vec3::new(0.028, 0.076, 0.0), 0.066, 0.0085),
    ];
    let mut index = Vec3::ZERO;
    for (i, (root, length, radius)) in fingers.into_iter().enumerate() {
        let mut points = [(root, radius); 5];
        for j in 1..5 {
            // Bending turns +y towards -z.
            let direction = Quat::from_rotation_x(-bend[i] * (j - 1) as f32) * Vec3::Y;
            points[j].0 = points[j - 1].0 + direction * length * [0.26, 0.36, 0.24, 0.14][j - 1];
            points[j].1 = radius * [1.06, 1.0, 0.92, 0.5][j - 1];
        }
        if i == 0 {
            index = points[4].0;
        }
        finger(points);
    }
    let root = Vec3::new(-0.026, 0.018, -0.004);
    let tip = Vec3::new(-0.066, 0.092, -0.022).lerp(index + Vec3::new(-0.004, -0.010, 0.003), pinch);
    let middle = Vec3::new(-0.066, 0.050, -0.030);
    let point = |t: f32| root.lerp(middle, t).lerp(middle.lerp(tip, t), t);
    finger([0.0, 0.3, 0.6, 0.88, 1.0].map(|t| (point(t), 0.0125 - 0.003 * t - if t == 1.0 { 0.004 } else { 0.0 })));
    (m, (index + tip) * 0.5 * mirror)
}

/// Forearm in a sleeve behind `hand`.
pub fn sleeve() -> Model {
    let mut m = Model::default();
    let ring = |y: f32, r: f32| flat(0.0, y, 0.0, r, r * 0.88, (0, 0, 0.0));
    let rings = [ring(-0.42, 0.064), ring(-0.20, 0.052), ring(-0.05, 0.042), ring(-0.022, 0.045), ring(-0.012, 0.038)];
    m.loft(10, 1.0, [0.0, 0.0, 128.0, 128.0], &rings);
    m
}

// ----------------------------------------------------------------- car

/// Parts of a small sedan, 4.1 m long, front towards +z, wheels on y = 0.
pub struct Car {
    pub paint: Model,
    pub glass: Model,
    pub rubber: Model,
    /// Bumpers, grille, hub caps.
    pub metal: Model,
    pub head_lamps: Model,
    pub tail_lamps: Model,
}

const AXLES: [f32; 2] = [-1.22, 1.27];
const WHEEL: f32 = 0.31;

pub fn car() -> Car {
    let new = Model::default;
    let mut car = Car { paint: new(), glass: new(), rubber: new(), metal: new(), head_lamps: new(), tail_lamps: new() };
    let whole = [0.0, 0.0, 128.0, 128.0];
    car_body(&mut car.paint);

    let still = (0, 0, 0.0);
    // Cabin: glass all around, roof and pillars in paint.
    let level = |y: f32, half: f32, back: f32, front: f32| Ring {
        center: Vec3::new(0.0, y, (back + front) * 0.5),
        a: Vec3::X * half,
        b: Vec3::Z * (front - back) * 0.5,
        bones: still,
    };
    let (sill, roof) = ((0.90, 0.68, -1.32, 0.78), (1.33, 0.53, -0.86, 0.20));
    car.glass.loft(4 * 3, 0.35, whole, &[level(sill.0, sill.1, sill.2, sill.3), level(roof.0, roof.1, roof.2, roof.3)]);
    car.paint.loft(
        12,
        0.35,
        whole,
        &[level(1.32, 0.545, -0.89, 0.23), level(1.355, 0.545, -0.89, 0.23), level(1.385, 0.47, -0.76, 0.10)],
    );
    let bar = |low: Vec3, high: Vec3, r: f32| {
        [low, high].map(|center| Ring { center, a: Vec3::X * r, b: Vec3::Z * r * 1.3, bones: still })
    };
    for side in [-1.0f32, 1.0] {
        for (low, high) in [(-1.30, -0.86), (-0.36, -0.34), (0.76, 0.20)] {
            let low = Vec3::new(side * 0.672, 0.88, low);
            let high = Vec3::new(side * 0.528, 1.34, high);
            car.paint.loft(4, 1.0, whole, &bar(low, high, 0.034));
        }
        for z in AXLES {
            let disk = |x: f32, r: f32| Ring {
                center: Vec3::new(side * x, WHEEL, z),
                a: Vec3::Y * r,
                b: Vec3::Z * r,
                bones: still,
            };
            let tire = [disk(0.60, WHEEL - 0.03), disk(0.62, WHEEL), disk(0.76, WHEEL), disk(0.785, WHEEL - 0.035)];
            car.rubber.loft(14, 1.0, whole, &tire);
            car.metal.loft(10, 1.0, whole, &[disk(0.77, 0.185), disk(0.792, 0.17), disk(0.80, 0.06)]);
        }
        let lamp = |x: f32, y: f32, z: f32, wide: f32, high: f32| Ring {
            center: Vec3::new(side * x, y, z),
            a: Vec3::X * wide,
            b: Vec3::Y * high,
            bones: still,
        };
        car.metal.loft(12, 1.0, whole, &[lamp(0.58, 0.67, 2.00, 0.125, 0.115), lamp(0.58, 0.67, 2.085, 0.120, 0.110)]);
        car.head_lamps.loft(
            12,
            1.0,
            whole,
            &[lamp(0.58, 0.67, 2.05, 0.10, 0.09), lamp(0.58, 0.67, 2.10, 0.085, 0.075)],
        );
        let tail = [lamp(0.60, 0.70, -2.03, 0.10, 0.07), lamp(0.60, 0.70, -2.075, 0.095, 0.065)];
        car.tail_lamps.loft(8, 0.4, whole, &tail);
        let mirror = [lamp(0.76, 0.96, 0.60, 0.07, 0.045), lamp(0.76, 0.96, 0.68, 0.045, 0.03)];
        car.paint.loft(6, 0.7, whole, &mirror);
    }
    let across = |z: f32, y: f32, half: f32, high: f32| Ring {
        center: Vec3::new(0.0, y, z),
        a: Vec3::X * half,
        b: Vec3::Y * high,
        bones: still,
    };
    for end in [-1.0, 1.0] {
        let bumper = [
            across(end * 1.98, 0.42, 0.80, 0.065),
            across(end * 2.13, 0.42, 0.79, 0.06),
            across(end * 2.16, 0.42, 0.74, 0.035),
        ];
        car.metal.loft(8, 0.4, whole, &bumper);
    }
    // Grille.
    for i in 0..4 {
        let y = 0.60 + i as f32 * 0.045;
        car.metal.loft(4, 0.4, whole, &[across(2.02, y, 0.42, 0.014), across(2.075, y, 0.42, 0.010)]);
    }
    car
}

/// Shell from back to front. Every station is half an outline from below to the middle of the top, mirrored.
fn car_body(m: &mut Model) {
    // z, half width, top at the side, top in the middle.
    const STATIONS: [(f32, f32, f32, f32); 11] = [
        (-2.05, 0.70, 0.78, 0.80),
        (-1.98, 0.75, 0.87, 0.90),
        (-1.62, 0.79, 0.89, 0.93),
        (-1.22, 0.80, 0.90, 0.93),
        (-0.82, 0.80, 0.90, 0.93),
        (0.10, 0.80, 0.90, 0.93),
        (0.87, 0.79, 0.88, 0.92),
        (1.27, 0.79, 0.86, 0.90),
        (1.67, 0.77, 0.83, 0.87),
        (1.97, 0.74, 0.78, 0.82),
        (2.05, 0.69, 0.72, 0.75),
    ];
    // More stations around the wheels, for round arches.
    let mut zs: Vec<f32> = STATIONS.iter().map(|s| s.0).collect();
    for axle in AXLES {
        zs.extend([-0.375, -0.33, -0.2, 0.2, 0.33, 0.375].map(|d| axle + d));
    }
    zs.sort_by(f32::total_cmp);
    zs.dedup_by(|a, b| (*a - *b).abs() < 0.02);
    let outline = |z: f32| -> Vec<Vec3> {
        let i = STATIONS.iter().rposition(|s| s.0 <= z).unwrap_or(0).min(STATIONS.len() - 2);
        let (a, b) = (STATIONS[i], STATIONS[i + 1]);
        let t = ((z - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let (half, side, middle) = (mix(a.1, b.1), mix(a.2, b.2), mix(a.3, b.3));
        let arch = AXLES.iter().map(|axle| 0.37f32.powi(2) - (z - axle).powi(2)).fold(0.0, f32::max).sqrt();
        let below = (WHEEL + arch - 0.02).max(0.27);
        let right = [
            (0.0, below),
            (half * 0.93, below),
            (half, (below + 0.05).max(0.45)),
            (half * 1.01, 0.74),
            (half * 0.97, side - 0.03),
            (half * 0.88, side),
            (0.0, middle),
        ];
        let left = right[1..6].iter().rev().map(|&(x, y)| Vec3::new(-x, y, z));
        right.iter().map(|&(x, y)| Vec3::new(x, y, z)).chain(left).collect()
    };
    let rings: Vec<Vec<Vec3>> = zs.iter().map(|&z| outline(z)).collect();
    let n = rings[0].len();
    let whole = [0.0, 0.0, 128.0, 128.0];
    // Flat shaded: every face has its own corners.
    let mut face = |p: [Vec3; 4], outwards: Vec3| {
        let normal = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or_zero();
        let flip = normal.dot(outwards) < 0.0;
        let first = m.vertices.len() as u32;
        for (q, at) in p.into_iter().zip([Vec2::ZERO, Vec2::X, Vec2::ONE, Vec2::Y]) {
            m.vertex(q, if flip { -normal } else { normal }, at, whole, (0, 0, 0.0));
        }
        let order = if flip { [0, 2, 1, 0, 3, 2] } else { [0, 1, 2, 0, 2, 3] };
        m.indices.extend(order.map(|i| first + i));
    };
    for (a, b) in rings.iter().zip(&rings[1..]) {
        for i in 0..n {
            let j = (i + 1) % n;
            let p = [a[i], a[j], b[j], b[i]];
            let middle = (p[0] + p[1] + p[2] + p[3]) * 0.25;
            face(p, Vec3::new(middle.x, middle.y - 0.62, 0.0));
        }
    }
    for (ring, out) in [(&rings[0], Vec3::NEG_Z), (&rings[rings.len() - 1], Vec3::Z)] {
        // The outline is mirrored, so strips from side to side close it.
        for i in 0..n / 2 {
            face([ring[i], ring[i + 1], ring[(n - i - 1) % n], ring[(n - i) % n]], out);
        }
    }
}

/// Playback speed of the walk that fits a pace.
pub fn walk_speed(meters_per_second: f32) -> f64 {
    f64::from(meters_per_second / 1.35)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signed volume by the divergence theorem: positive when faces are counter-clockwise from outside.
    fn volume(m: &Model) -> f32 {
        let p = |i: u32| Vec3::from_array(m.vertices[i as usize].pos);
        m.indices.as_chunks::<3>().0.iter().map(|t| p(t[0]).dot(p(t[1]).cross(p(t[2]))) / 6.0).sum()
    }

    #[test]
    fn models_are_closed_face_outwards_and_stay_in_budget() {
        let person = person();
        assert!(person.triangles() <= 3000 && (0.05..0.14).contains(&volume(&person)), "{}", volume(&person));
        for side in [-1.0, 1.0] {
            let (hand, grip) = hand(side, [0.4; 4], 1.0);
            assert!(volume(&hand) > 1e-4, "{}", volume(&hand));
            assert!(grip.y > 0.1 && grip.z < 0.0 && grip.x * side < 0.0);
        }
        let car = car();
        let parts = [&car.paint, &car.glass, &car.rubber, &car.metal, &car.head_lamps, &car.tail_lamps];
        assert!(parts.iter().map(|m| m.triangles()).sum::<u32>() <= 5000);
        parts.iter().for_each(|m| assert!(volume(m) > 0.0));
        assert!(volume(&car.paint) > 2.0);
        for m in parts.into_iter().chain([&person]) {
            // Vertex normals agree with the side their triangles face.
            let bad = m.indices.as_chunks::<3>().0.iter().filter(|t| {
                let [a, b, c] = t.map(|i| Vec3::from_array(m.vertices[i as usize].pos));
                let n = m.vertices[t[0] as usize].normal;
                let face = (b - a).cross(c - a);
                face.length() > 1e-6 && face.normalize().dot(Vec3::new(n[0] as f32, n[1] as f32, n[2] as f32)) < -20.0
            });
            let bad: Vec<_> =
                bad.map(|t| t.map(|i| (m.vertices[i as usize].pos, m.vertices[i as usize].normal))).collect();
            assert!(bad.is_empty(), "{bad:?}");
        }
        assert!(person_actions().action("walk").is_some() && person_actions().action("idle").is_some());
    }
}
