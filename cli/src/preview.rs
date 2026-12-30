//! `story-engine preview`: one contact sheet of a model or of an animation, and its numbers as JSON.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

use glam::{Mat4, Vec2, Vec3};
use serde_json::{Value, json};
use story_engine::anim::{Character, Clip, Palette, Player, Socket, Tracks};
use story_engine::core::error::{self, EngineError, Errors};
use story_engine::core::measure::Scopes;
use story_engine::package::{NONE, PackageSkin};
use story_engine::render::{
    Camera, DrawItem, DrawList, Environment, Layers, MaterialDesc, RenderConfig, Renderer, Shadow, Sun, Texture,
    TextureArrayDesc, TextureData, Vertex, validation_messages,
};
use story_engine::ui::{Align, DEFAULT_FONT, Font, Image, Rect, Size, Ui};
use story_engine_pack::Package;

use super::check::{distance, fail, unknown_flag};
use super::{Command, arg_err, parse_num, parse_size, value};

const SHEET: (u32, u32) = (1600, 900);
const FRAMES: u32 = 8;
const MAX_FRAMES: u32 = 64;
/// Smallest picture in the sheet, in pixels per side.
const MIN_CELL: u32 = 96;
const FOV: f32 = 0.5;
/// Share of the picture that the model may fill.
const FILL: f32 = 0.9;
/// Pixels between the pictures.
const GAP: u32 = 4;
const BACKGROUND: [u8; 4] = [24, 26, 30, 255];
const WHITE: [u8; 4] = [255; 4];
/// Name, direction from the model to the camera as degrees around Y (0 = front, -Z; 90 = right, +X), and height.
const VIEWS: [(&str, f32, f32); 4] = [
    ("front (-Z)", 0.0, 8.0),
    ("right (+X)", 90.0, 8.0),
    ("back (+Z)", 180.0, 8.0),
    ("above, front right", 40.0, 35.0),
];
/// A foot this close to its lowest point in the clip stands on the ground. More would count the start of its swing.
const PLANTED: f32 = 0.005;

#[derive(Debug, PartialEq)]
pub struct Options {
    input: PathBuf,
    out: PathBuf,
    clip: Option<String>,
    node: Option<String>,
    frames: u32,
    size: (u32, u32),
}

pub(super) fn parse(it: &mut std::slice::Iter<'_, String>) -> Result<Command, EngineError> {
    let (mut input, mut out, mut clip, mut node) = (None, None, None, None);
    let (mut frames, mut size) = (None, SHEET);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value(a, it, "a .png path")?)),
            "--clip" => clip = Some(value(a, it, "a clip name")?.to_owned()),
            "--node" => node = Some(value(a, it, "a node name")?.to_owned()),
            "--frames" => frames = Some(parse_num(a, it, 1)?),
            "--size" => size = parse_size(a, it)?,
            "--json" => {}
            _ if input.is_none() && !a.starts_with('-') => input = Some(PathBuf::from(a)),
            _ => {
                let usage = "FILE.glb --out OUT.png [--clip NAME] [--node NAME] [--frames N] [--size WxH] [--json]";
                let flags = ["--out", "--clip", "--node", "--frames", "--size", "--json"];
                return Err(unknown_flag(a, &flags, usage));
            }
        }
    }
    let input = input.ok_or_else(|| arg_err(error::MISSING_VALUE, "preview", "no file", "FILE.glb"))?;
    let out = out.ok_or_else(|| arg_err(error::MISSING_VALUE, "--out", "absent", "required, a .png path"))?;
    // Also keeps the picture from replacing the model.
    if !out.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")) {
        return Err(arg_err(error::BAD_VALUE, "--out", out.display().to_string(), "a path that ends in .png"));
    }
    if frames.is_some() && clip.is_none() {
        return Err(arg_err(error::MISSING_VALUE, "--clip", "absent", "required with --frames"));
    }
    let frames = frames.unwrap_or(FRAMES);
    if frames > MAX_FRAMES {
        return Err(arg_err(error::BAD_VALUE, "--frames", frames.to_string(), format!("1 to {MAX_FRAMES}")));
    }
    Ok(Command::Preview(Options { input, out, clip, node, frames, size }))
}

fn unknown_name<'a>(what: &str, name: &str, why: &str, names: impl Iterator<Item = &'a str>) -> EngineError {
    let names: BTreeSet<&str> = names.collect();
    let limit = match names.iter().min_by_key(|n| distance(name, n)) {
        Some(near) if names.len() > 20 => format!("closest: `{near}` ({} names)", names.len()),
        Some(near) => format!("closest: `{near}`; all: {}", names.iter().copied().collect::<Vec<_>>().join(", ")),
        None => format!("nothing: this file has no {}", what.trim_start_matches('-')),
    };
    arg_err(error::PREVIEW_NAME, what, format!("`{name}` {why}"), limit)
}

/// One drawn mesh with its vertices on the CPU, for bounds.
struct Part {
    /// Number of the instance in the package.
    instance: usize,
    skin: Option<usize>,
    world: Mat4,
    points: Vec<Vec3>,
    /// Bones and weights by point; empty for a rigid mesh.
    weights: Vec<[u8; 8]>,
}

impl Part {
    fn new(package: &Package, skins: &[PackageSkin], instance: usize) -> Self {
        let i = &package.instances[instance];
        let mesh = &package.meshes[i.mesh as usize];
        let points = package.mesh_vertices(mesh).iter().map(|v| Vec3::from(v.pos)).collect();
        let (mut skin, mut world, mut weights) = (None, Mat4::from_cols_array(&i.transform), Vec::new());
        if mesh.skin != NONE {
            let s = &skins[mesh.skin as usize];
            (skin, world) = (Some(mesh.skin as usize), s.root);
            let bytes = &package.skin_vertices[mesh.first_skin as usize * 8..][..mesh.vertex_count as usize * 8];
            weights.extend_from_slice(bytes.as_chunks::<8>().0);
            weights.iter_mut().flat_map(|w| &mut w[..4]).for_each(|j| *j = s.remap[usize::from(*j)]);
        }
        Self { instance, skin, world, points, weights }
    }

    fn posed(&self, palettes: &[Palette], out: &mut Vec<Vec3>) {
        let Some(skin) = self.skin else {
            out.extend(self.points.iter().map(|&p| self.world.transform_point3(p)));
            return;
        };
        let rows = palettes[skin].rows();
        out.extend(self.points.iter().zip(&self.weights).map(|(p, w)| {
            let mut at = Vec3::ZERO;
            for k in 0..4 {
                let bone = rows[usize::from(w[k])].map(|r| Vec3::from_slice(&r).dot(*p) + r[3]);
                at += Vec3::from(bone) * (f32::from(w[4 + k]) / 255.0);
            }
            self.world.transform_point3(at)
        }));
    }
}

fn bounds(points: &[Vec3]) -> (Vec3, Vec3) {
    points.iter().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(a, b), &p| (a.min(p), b.max(p)))
}

/// Plays one clip once. The names in the RON are fixed, so odd clip names cannot break it.
fn player(clip: &Clip) -> Result<Player, Errors> {
    let character = Character::parse("preview", r#"(actions: [(name: "a", clip: "a")])"#, &[("a", clip)], &[]);
    Ok(Player::new(0, character?.action("a").expect("the only action")))
}

fn pose_at(players: &mut [Player], seconds: f64) -> Vec<Palette> {
    let pose = |p: &mut Player| {
        p.seek(seconds);
        let mut palette = Palette::default();
        p.render(1.0, &mut palette);
        palette
    };
    players.iter_mut().map(pose).collect()
}

/// World matrices of all bones.
fn bones(skin: &PackageSkin, palette: &Palette) -> Vec<Mat4> {
    let at = |bone| Socket { name: String::new(), bone, offset: Mat4::IDENTITY };
    (0..skin.skeleton.bones().len()).map(|i| palette.socket_world(skin.root, &at(i))).collect()
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 1000.0).round() / 1000.0
}

fn vector(v: Vec3) -> Value {
    json!(v.to_array().map(round))
}

/// Largest difference between the first and the last pose.
fn seam(names: &[&str], first: &[Mat4], last: &[Mat4]) -> Value {
    let moved: Vec<f32> = first.iter().zip(last).map(|(a, b)| a.w_axis.distance(b.w_axis) * 1000.0).collect();
    let turned = |(a, b): (&Mat4, &Mat4)| {
        let (a, b) = (a.to_scale_rotation_translation().1, b.to_scale_rotation_translation().1);
        // Exact near zero, unlike `angle_between`.
        let turn = a.inverse() * b;
        2.0 * turn.xyz().length().atan2(turn.w.abs()).to_degrees()
    };
    let turned: Vec<f32> = first.iter().zip(last).map(turned).collect();
    let worst = |v: &[f32]| (0..v.len()).max_by(|&a, &b| v[a].total_cmp(&v[b])).expect("a skeleton has bones");
    let (m, t) = (worst(&moved), worst(&turned));
    json!({"distance_mm": round(moved[m]), "distance_bone": names[m],
        "angle_deg": round(turned[t]), "angle_bone": names[t]})
}

/// Bones that are not finite, scaled to nothing, or pulled into their parent.
fn bad_bones(skin: &PackageSkin, rest: &[Mat4], samples: &[Vec<Mat4>], step: f32) -> Vec<Value> {
    let mut out = Vec::new();
    for (i, bone) in skin.skeleton.bones().iter().enumerate() {
        let axis = |m: &Mat4| m.x_axis.length().min(m.y_axis.length()).min(m.z_axis.length());
        let reach = |s: &[Mat4]| bone.parent.map_or(0.0, |p| s[i].w_axis.distance(s[p].w_axis));
        let problem = |s: &[Mat4]| {
            if !s[i].is_finite() {
                Some("not finite")
            } else if axis(&s[i]) < 0.01 * axis(&rest[i]) || axis(&s[i]) == 0.0 {
                Some("scaled to nothing")
            } else if reach(rest) > 0.01 && reach(s) < 0.1 * reach(rest) {
                Some("pulled into its parent")
            } else {
                None
            }
        };
        let found: Vec<_> = samples.iter().enumerate().filter_map(|(k, s)| Some((k, problem(s)?))).collect();
        if let Some(&(k, what)) = found.first() {
            out.push(json!({"bone": bone.name, "problem": what, "from_seconds": round(k as f32 * step),
                "samples": found.len()}));
        }
    }
    out
}

/// How far standing feet leave the common ground speed. In a clip in place the ground moves below the feet:
/// its speed is the median speed of the feet that stand.
fn feet(skin: &PackageSkin, samples: &[Vec<Mat4>], step: f32) -> Value {
    let feet: Vec<_> = ["foot_l", "foot_r"].iter().filter_map(|n| Some((*n, skin.skeleton.bone(n)?))).collect();
    let at = |bone: usize, k: usize| samples[k][bone].w_axis.truncate();
    // Runs of samples in which one foot stands.
    let mut contacts: Vec<(&str, Vec<(usize, Vec3)>)> = Vec::new();
    for &(name, bone) in &feet {
        let low = (0..samples.len()).map(|k| at(bone, k).y).fold(f32::INFINITY, f32::min);
        let mut standing = false;
        for k in 0..samples.len() {
            let p = at(bone, k);
            let stands = p.y <= low + PLANTED;
            if stands && !standing {
                contacts.push((name, Vec::new()));
            }
            if stands {
                contacts.last_mut().expect("pushed above").1.push((k, p.with_y(0.0)));
            }
            standing = stands;
        }
    }
    contacts.retain(|c| c.1.len() > 1);
    let moves: Vec<Vec3> = contacts.iter().flat_map(|c| c.1.windows(2).map(|w| w[1].1 - w[0].1)).collect();
    if moves.is_empty() {
        return Value::Null;
    }
    let median = |axis: fn(&Vec3) -> f32| {
        let mut v: Vec<f32> = moves.iter().map(axis).collect();
        v.sort_unstable_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let ground = Vec3::new(median(|m| m.x), 0.0, median(|m| m.z));
    let mut slide = (0.0f32, "", 0);
    for (name, c) in &contacts {
        for &(k, p) in c {
            let off = (p - c[0].1 - ground * (k - c[0].0) as f32).length();
            if off >= slide.0 {
                slide = (off, name, k);
            }
        }
    }
    json!({"ground_speed_m_s": vector(ground / step), "largest_slide_mm": round(slide.0 * 1000.0), "foot": slide.1,
        "at_seconds": round(slide.2 as f32 * step), "contacts": contacts.len()})
}

/// Everything to draw one cell.
struct Shot {
    label: String,
    /// From the model to the camera, unit length.
    direction: Vec3,
    palettes: Vec<Palette>,
}

fn direction(turn: f32, height: f32) -> Vec3 {
    let (t, h) = (turn.to_radians(), height.to_radians());
    Vec3::new(t.sin() * h.cos(), h.sin(), -t.cos() * h.cos())
}

/// Right and up of a camera that looks along `-direction`.
fn screen_axes(direction: Vec3) -> (Vec3, Vec3) {
    let right = Vec3::Y.cross(direction).normalize();
    (right, direction.cross(right))
}

/// Distance from `center` at which a camera sees all points.
fn fit(points: &[Vec3], center: Vec3, direction: Vec3, aspect: f32) -> f32 {
    let (right, up) = screen_axes(direction);
    let tan = (FOV * 0.5).tan() * FILL;
    let need = |p: &Vec3| {
        let p = *p - center;
        p.dot(direction) + (p.dot(right).abs() / (tan * aspect)).max(p.dot(up).abs() / tan)
    };
    points.iter().map(need).fold(0.0, f32::max)
}

/// Columns, rows and size of a picture without its label, so that the model comes out as large as possible.
fn grid(n: u32, area: (u32, u32), label: u32, shape: f32) -> (u32, u32, (u32, u32)) {
    let cell = |cols: u32| {
        let rows = n.div_ceil(cols);
        let w = (area.0 / cols).saturating_sub(GAP);
        (cols, rows, (w, (area.1 / rows).saturating_sub(GAP + label)))
    };
    let scale = |c: &(u32, u32, (u32, u32))| {
        let large = c.2.0.min(c.2.1) >= MIN_CELL;
        // Any layout with large enough pictures beats one without.
        (c.2.0 as f32 / shape).min(c.2.1 as f32) * if large { 1.0 } else { 1e-6 }
    };
    // Of equals the last one wins: fewer columns, wider pictures.
    (1..=n).rev().map(cell).max_by(|a, b| scale(a).total_cmp(&scale(b))).expect("n >= 1")
}

/// Largest of 1, 2, 5, 10, ... (also below 1) that is at most a third of `extent`.
fn square_size(extent: f32) -> f32 {
    let limit = f64::from(extent.max(1e-3)) / 3.0;
    let ten = 10f64.powf(limit.log10().floor());
    [5.0, 2.0, 1.0].into_iter().map(|k| k * ten).find(|&s| s <= limit).unwrap_or(ten) as f32
}

/// A floor of light and dark squares, `half` metres to each side.
fn floor(r: &mut Renderer, half: f32, square: f32) -> Result<DrawItem, EngineError> {
    let side = 64u32;
    let light = |i: u32| if ((i % side) / (side / 2) + i / side / (side / 2)).is_multiple_of(2) { 120 } else { 88 };
    let pixels: Vec<u8> = (0..side * side).flat_map(|i| [light(i), light(i), light(i), 255]).collect();
    let array = r.create_texture_array(&TextureArrayDesc {
        width: side,
        height: side,
        srgb: true,
        data: TextureData::Rgba8 { layers: 1, pixels: &pixels, generate_mips: true },
    })?;
    let texture = Some(Texture { array, layer: 0 });
    let material = r.create_material(&MaterialDesc { texture, ..MaterialDesc::default() })?;
    // One texture is two squares, and (0, 0) is a corner of four.
    let corner = |x: f32, z: f32| {
        let at = Vec3::new(x, 0.0, z) * half;
        Vertex::new(at, Vec3::Y, Vec2::new(at.x, at.z) / (2.0 * square), Vec2::ZERO)
    };
    let corners = [corner(-1.0, -1.0), corner(-1.0, 1.0), corner(1.0, 1.0), corner(1.0, -1.0)];
    let mesh = r.create_mesh(&corners, &[0, 1, 2, 0, 2, 3])?;
    Ok(DrawItem::new(mesh, material, Mat4::IDENTITY))
}

pub(super) fn run(o: &Options, say: &mut impl FnMut(&str)) -> Result<(), Errors> {
    let start = Instant::now();
    let (package, report) = story_engine_pack::build_separate(&o.input);
    let Some(package) = package else { return fail(report.errors) };
    let skins = (0..package.skin_count()).map(|i| package.skin(i)).collect::<Result<Vec<_>, _>>()?;
    let node_name = |n: u32| package.name(package.nodes[n as usize].name);
    // Also true for the node itself.
    let below = |mut n: u32, top: u32| {
        while n != top && n != NONE {
            n = package.nodes[n as usize].parent;
        }
        n == top
    };

    // ---- what to show
    let draws = |top: u32| package.instances.iter().any(|i| i.flags & 2 == 0 && below(i.node, top));
    let drawable: Vec<u32> = (0..package.nodes.len() as u32).filter(|&n| draws(n)).collect();
    let mut matches = 0;
    let top = match &o.node {
        None => None,
        Some(name) => {
            let found: Vec<u32> = drawable.iter().copied().filter(|&n| node_name(n) == name).collect();
            matches = found.len();
            let there = (0..package.nodes.len() as u32).any(|n| node_name(n) == name);
            let why = if there { "has no mesh to show" } else { "is no node" };
            let names = drawable.iter().map(|&n| node_name(n));
            Some(*found.first().ok_or_else(|| unknown_name("--node", name, why, names))?)
        }
    };
    let chosen = |i: &usize| {
        let i = &package.instances[*i];
        top.is_none_or(|t| i.flags & 2 == 0 && below(i.node, t))
    };
    let parts: Vec<Part> =
        (0..package.instances.len()).filter(chosen).map(|i| Part::new(&package, &skins, i)).collect();
    if parts.is_empty() {
        let limit = "a file with at least one visible mesh";
        return Err(arg_err(error::PREVIEW_NAME, &o.input.display().to_string(), "nothing to show", limit).into());
    }
    let used: BTreeSet<usize> = parts.iter().filter_map(|p| p.skin).collect();

    // ---- poses
    let rest = |s: &PackageSkin| {
        Clip::new(&s.skeleton, 1.0, &vec![Tracks::default(); s.nodes.len()])
            .map_err(Errors::from)
            .and_then(|c| player(&c))
    };
    let mut resting = skins.iter().map(rest).collect::<Result<Vec<_>, _>>()?;
    let rest_pose = pose_at(&mut resting, 0.0);
    let mut points = Vec::new();
    parts.iter().for_each(|p| p.posed(&rest_pose, &mut points));
    let rest_bounds = bounds(&points);
    let rest_size = rest_bounds.1 - rest_bounds.0;

    let clip_names: Vec<&str> = package.clip_names().collect();
    let seconds = |clip: usize| {
        let ends = package.channels.iter().filter(|c| c.clip as usize == clip);
        // As `Package::clip` does it.
        ends.map(|c| package.anim[(c.first_time + c.count - 1) as usize]).fold(1.0 / 60.0, f32::max)
    };
    let mut shots = Vec::new();
    let mut clip_report = Value::Null;
    if let Some(name) = &o.clip {
        let number = clip_names.iter().position(|n| n == name);
        let number = number.ok_or_else(|| unknown_name("--clip", name, "is no clip", clip_names.iter().copied()))?;
        let bone = |node: u32| used.iter().any(|&s| skins[s].nodes.contains(&node));
        let channels = || package.channels.iter().filter(|c| c.clip as usize == number);
        if !channels().any(|c| bone(c.node)) {
            let limit = "a clip that moves bones of the shown mesh: the engine plays clips on skins only";
            return Err(arg_err(error::PREVIEW_NAME, "--clip", format!("`{name}` moves no bone shown"), limit).into());
        }
        let ignored: BTreeSet<&str> = channels().filter(|c| !bone(c.node)).map(|c| node_name(c.node)).collect();
        let players = skins.iter().map(|s| package.clip(number, s).map_err(Errors::from).and_then(|c| player(&c)));
        let mut players = players.collect::<Result<Vec<_>, _>>()?;
        let length = seconds(number);

        // The numbers look at every simulation step, the camera at no more than about 100 of them.
        let steps = (length * 60.0).ceil().max(1.0) as usize;
        let step = length / steps as f32;
        let mut samples: Vec<Vec<Vec<Mat4>>> = vec![Vec::new(); skins.len()];
        points.clear();
        let mut lowest = (f32::INFINITY, 0.0);
        for k in 0..=steps {
            let palettes = pose_at(&mut players, f64::from(k as f32 * step));
            used.iter().for_each(|&s| samples[s].push(bones(&skins[s], &palettes[s])));
            if k % steps.div_ceil(100) == 0 {
                let from = points.len();
                parts.iter().for_each(|p| p.posed(&palettes, &mut points));
                let y = bounds(&points[from..]).0.y;
                if y < lowest.0 {
                    lowest = (y, k as f32 * step);
                }
            }
        }
        for i in 0..o.frames {
            let t = length * i as f32 / (o.frames - 1).max(1) as f32;
            let palettes = pose_at(&mut players, f64::from(t));
            parts.iter().for_each(|p| p.posed(&palettes, &mut points));
            shots.push(Shot { label: format!("{t:.2} s"), direction: direction(VIEWS[3].1, 15.0), palettes });
        }
        let (min, max) = bounds(&points);
        let of_skin = |&s: &usize| {
            let names: Vec<&str> = skins[s].skeleton.bones().iter().map(|b| b.name.as_str()).collect();
            json!({"loop_seam": seam(&names, &samples[s][0], &samples[s][steps]),
                "bad_bones": bad_bones(&skins[s], &bones(&skins[s], &rest_pose[s]), &samples[s], step),
                "feet": feet(&skins[s], &samples[s], step)})
        };
        clip_report = json!({"name": name, "seconds": round(length), "frames": o.frames, "samples": steps + 1,
            "motion_min": vector(min), "motion_max": vector(max),
            "lowest_point": {"y": round(lowest.0), "at_seconds": round(lowest.1)}, "not_played": ignored,
            "skins": used.iter().map(of_skin).collect::<Vec<_>>()});
    } else {
        for (label, turn, height) in VIEWS {
            let palettes = pose_at(&mut resting, 0.0);
            shots.push(Shot { label: label.into(), direction: direction(turn, height), palettes });
        }
    }

    // ---- layout, in pixels
    let (min, max) = bounds(&points);
    let (center, extent) = ((min + max) * 0.5, (max - min).max_element().max(1e-3));
    // Characters stand at y = 0 at rest; showing feet above or below it later is the point of the floor.
    let ground = if !used.is_empty() && rest_bounds.0.y.abs() < 0.1 * rest_size.max_element() { 0.0 } else { min.y };
    let square = square_size(extent);
    let font = Font::load(DEFAULT_FONT, o.size.1, false)?;
    let scale = o.size.1 as f32 / 1080.0;
    let text = [Size::Small, Size::Body, Size::Subtitle].into_iter().find(|s| s.px() * scale >= 14.0);
    let text = text.unwrap_or(Size::Large);
    let line = (text.line_height() * scale).ceil() as u32 + 2;
    let shape = shots.iter().fold((0.0f32, 0.0f32), |(w, h), s| {
        let (right, up) = screen_axes(s.direction);
        let half = |axis: Vec3| points.iter().map(|&p| (p - center).dot(axis).abs()).fold(1e-4, f32::max);
        (w.max(half(right)), h.max(half(up)))
    });
    let area = (o.size.0, o.size.1.saturating_sub(line));
    let (cols, rows, cell) = grid(shots.len() as u32, area, line, shape.0 / shape.1);
    if cell.0.min(cell.1) < MIN_CELL {
        let limit = format!("pictures of at least {MIN_CELL}x{MIN_CELL}: a larger --size or fewer --frames");
        return Err(arg_err(error::BAD_VALUE, "--size", format!("pictures of {}x{}", cell.0, cell.1), limit).into());
    }

    // ---- draw
    let config = RenderConfig {
        internal_size: cell,
        shadow_size: 2048,
        upload_bytes_per_frame: 32 << 20,
        ..RenderConfig::default()
    };
    let mut r = Renderer::headless(cell, &config)?;
    r.lod_pixels = 0.0;
    (r.post.color_levels, r.post.dither) = (256, 0.0);
    let mut scopes = Scopes::default();
    let mut list = DrawList::with_capacity(package.instances.len() + 1);
    let write_error = |e: std::io::Error| {
        arg_err(error::SCREENSHOT_FAILED, &o.out.display().to_string(), e.to_string(), "writable .png path")
    };
    if let Some(dir) = o.out.parent() {
        std::fs::create_dir_all(dir).map_err(write_error)?;
    }
    // The renderer loads packages from files only.
    let file = o.out.with_extension(format!("{}.pak", std::process::id()));
    package.save(&file)?;
    let aspect = r.aspect();
    let view = |direction: Vec3, distance: f32| {
        let far = distance + extent * 8.0;
        let near = (distance - extent * 2.0).max(distance * 0.02);
        Camera::perspective(center + direction * distance, center, Vec3::Y, FOV, aspect, near, far)
    };
    let empty = view(shots[0].direction, extent * 4.0);
    let loaded = r.load_level(&file).and_then(|()| {
        loop {
            r.draw(cell, &empty, &Environment::default(), &list, &Layers::default(), &mut scopes)?;
            if let Some(level) = r.take_level() {
                return level;
            }
        }
    });
    let _ = std::fs::remove_file(&file);
    let level = loaded?;
    let mut ground_item = floor(&mut r, square * (extent * 1.5 / square).ceil(), square)?;
    // In whole textures, so that the corners of the squares count from the origin of the file.
    let whole = |v: f32| (v / (2.0 * square)).round() * 2.0 * square;
    ground_item.transform = Mat4::from_translation(Vec3::new(whole(center.x), ground, whole(center.z)));

    // One distance for all pictures, so sizes compare.
    let distance = shots.iter().map(|s| fit(&points, center, s.direction, aspect)).fold(extent * 0.1, f32::max);
    let mut pictures = Vec::with_capacity(shots.len());
    for shot in &shots {
        list.clear();
        list.push(ground_item)?;
        let mut poses = vec![None; skins.len()];
        for &s in &used {
            poses[s] = Some(list.push_pose(&shot.palettes[s])?);
        }
        for p in &parts {
            let pose = p.skin.and_then(|s| poses[s]);
            list.push(DrawItem { pose, casts_shadow: true, ..level.items[p.instance] })?;
        }
        let (right, _) = screen_axes(shot.direction);
        let env = Environment {
            background: Vec3::splat(0.05),
            sun: Some(Sun { direction: shot.direction + Vec3::Y * 1.2 - right * 0.7, color: Vec3::splat(0.6) }),
            ambient_sky: Vec3::splat(0.6),
            // The shadow ball lies around 0.8 radius in front of the camera.
            shadow: Some(Shadow::Sun { radius: distance / 0.8, strength: 0.6 }),
            ..Environment::default()
        };
        r.draw(cell, &view(shot.direction, distance), &env, &list, &Layers::default(), &mut scopes)?;
        pictures.push(r.read_pixels()?);
    }
    let triangles: u64 = parts
        .iter()
        .map(|p| u64::from(package.meshes[package.instances[p.instance].mesh as usize].index_count / 3))
        .sum();

    // ---- sheet
    let mut ui = Ui::new(font, o.size.0, 8192);
    let rect = |x: u32, y: u32, w: u32, h: u32| Rect(x as f32, y as f32, w as f32, h as f32);
    let to_ui = |r: Rect| Rect(r.0 / scale, r.1 / scale, r.2 / scale, r.3 / scale);
    let file_name = o.input.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let mut title = file_name;
    if let Some(n) = &o.node {
        title += &format!("  node {n}");
    }
    if let Some(n) = &o.clip {
        title += &format!("  clip {n}  {:.2} s", clip_report["seconds"].as_f64().unwrap_or(0.0));
    }
    let [x, y, z] = rest_size.to_array();
    title += &format!("    {x:.3} x {y:.3} x {z:.3} m    {triangles} triangles    squares {square} m");
    ui.text(to_ui(rect(GAP, 0, o.size.0 - 2 * GAP, line)), &title, text, Align::Left, WHITE);
    for (i, shot) in shots.iter().enumerate() {
        let (col, row) = (i as u32 % cols, i as u32 / cols);
        let (x, y) = (col * (area.0 / cols) + GAP / 2, line + row * (area.1 / rows));
        ui.nine_slice(i as u32 + 1, to_ui(rect(x, y, cell.0, cell.1)), 0.0, 0.0, WHITE);
        ui.text(to_ui(rect(x, y + cell.1, cell.0, line)), &shot.label, text, Align::Center, WHITE);
    }
    let image = |p| Image { rgba: p, width: cell.0 as usize, height: cell.1 as usize };
    let images: Vec<Image<'_>> = pictures.iter().map(|p: &Vec<u8>| image(p)).collect();
    ui.save_png(&o.out, BACKGROUND, &images)?;

    // ---- report
    let unique = |names: &mut dyn Iterator<Item = u32>| {
        let mut out: Vec<&str> = Vec::new();
        names.map(node_name).for_each(|n| {
            if !out.contains(&n) {
                out.push(n);
            }
        });
        out
    };
    let is_bone = |n: u32| skins.iter().any(|s| s.nodes.contains(&n));
    let is_socket = |n: u32| {
        let parent = package.nodes[n as usize].parent;
        node_name(n).starts_with("socket_") && parent != NONE && is_bone(parent)
    };
    let mut plain = (0..package.nodes.len() as u32).filter(|n| !drawable.contains(n) && !is_bone(*n) && !is_socket(*n));
    let materials: BTreeSet<&str> = parts
        .iter()
        .filter_map(|p| {
            let m = package.meshes[package.instances[p.instance].mesh as usize].material;
            package.materials.get(m as usize).map(|m| package.name(m.name))
        })
        .collect();
    let skeletons = skins.iter().map(|s| {
        let bones: Vec<&str> = s.skeleton.bones().iter().map(|b| b.name.as_str()).collect();
        let sockets: Vec<Value> =
            s.skeleton.sockets().iter().map(|k| json!({"name": k.name, "bone": bones[k.bone]})).collect();
        json!({"bones": bones, "sockets": sockets})
    });
    let clips = clip_names.iter().enumerate().map(|(i, n)| json!({"name": n, "seconds": round(seconds(i))}));
    let shown = o.node.as_ref().map(|n| json!({"name": n, "nodes_with_this_name": matches}));
    let v = json!({
        "file": o.input.display().to_string(), "output": o.out.display().to_string(), "node": shown,
        "size_m": vector(rest_size), "min": vector(rest_bounds.0), "max": vector(rest_bounds.1),
        "triangles": triangles, "materials": materials,
        "nodes": unique(&mut drawable.iter().copied()), "nodes_without_mesh": unique(&mut plain),
        "skins": skeletons.collect::<Vec<_>>(), "clips": clips.collect::<Vec<_>>(), "clip": clip_report,
        "floor": {"y": round(ground), "square_m": round(square)},
        "sheet": {"size": [o.size.0, o.size.1], "columns": cols, "rows": rows, "picture": [cell.0, cell.1],
            "labels": shots.iter().map(|s| s.label.as_str()).collect::<Vec<_>>()},
        "warnings": report.to_json()["warnings"], "validation": r.validation(), "validation_messages": validation_messages(),
        "seconds": start.elapsed().as_secs_f64(),
    });
    say(&serde_json::to_string_pretty(&v).expect("json"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use story_engine::anim::{Bone, Skeleton, Transform};

    /// `hips` with `foot_l` and `foot_r` below it.
    fn legs() -> PackageSkin {
        let bone = |name: &str, parent| Bone {
            name: name.into(),
            parent,
            rest: Transform::IDENTITY,
            inverse_bind: Mat4::IDENTITY,
        };
        let bones = vec![bone("hips", None), bone("foot_l", Some(0)), bone("foot_r", Some(0))];
        let skeleton = Skeleton::new(bones, Vec::new()).unwrap();
        PackageSkin { skeleton, nodes: vec![0, 1, 2], remap: vec![0, 1, 2], root: Mat4::IDENTITY }
    }

    /// 60 steps of a walk in place at 1.2 m/s; `slip` is how far the left foot jumps at step 20.
    fn walk(slip: f32) -> Vec<Vec<Mat4>> {
        let foot = |k: usize| {
            let k = (k % 60) as f32;
            if k <= 30.0 { (0.0, k * 0.02 - 0.3) } else { (0.05, 0.3 - (k - 30.0) * 0.02) }
        };
        let at = |x: f32, (y, z): (f32, f32)| Mat4::from_translation(Vec3::new(x, y, z));
        let left = |k: usize| at(-0.1, foot(k)) * Mat4::from_translation(Vec3::Z * if k >= 20 { slip } else { 0.0 });
        (0..=60).map(|k| vec![at(0.0, (0.9, 0.0)), left(k), at(0.1, foot(k + 30))]).collect()
    }

    #[test]
    fn standing_feet_give_ground_speed_and_slide() {
        let good = feet(&legs(), &walk(0.0), 1.0 / 60.0);
        assert_eq!(good["ground_speed_m_s"], json!([0.0, 0.0, 1.2]));
        assert!(good["largest_slide_mm"].as_f64().unwrap() < 0.01, "{good}");
        let bad = feet(&legs(), &walk(0.03), 1.0 / 60.0);
        assert_eq!((&bad["foot"], &bad["ground_speed_m_s"]), (&json!("foot_l"), &good["ground_speed_m_s"]));
        assert!((bad["largest_slide_mm"].as_f64().unwrap() - 30.0).abs() < 0.01, "{bad}");
    }

    #[test]
    fn broken_bones_and_the_seam_are_named() {
        let mut samples = walk(0.0);
        let rest = samples[0].clone();
        assert_eq!(bad_bones(&legs(), &rest, &samples, 0.1), Vec::<Value>::new());
        samples[5][1] = Mat4::from_scale(Vec3::ZERO);
        samples[6][1] = Mat4::NAN;
        samples[60][2] = samples[60][0];
        let found = bad_bones(&legs(), &rest, &samples, 0.1);
        assert_eq!(
            found[0],
            json!({"bone": "foot_l", "problem": "scaled to nothing", "from_seconds": 0.5, "samples": 2})
        );
        assert_eq!(found[1]["problem"], "pulled into its parent");
        let turned = [rest[0], rest[1] * Mat4::from_rotation_y(0.5), rest[2] * Mat4::from_translation(Vec3::X)];
        let s = seam(&["hips", "foot_l", "foot_r"], &rest, &turned);
        assert_eq!((&s["distance_bone"], &s["angle_bone"]), (&json!("foot_r"), &json!("foot_l")));
        assert_eq!((s["distance_mm"].as_f64(), s["angle_deg"].as_f64()), (Some(1000.0), Some(28.648)));
    }

    #[test]
    fn arguments_are_checked() {
        let code = |line: &str| {
            let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
            parse(&mut args.iter()).map(|_| ()).map_err(|e| e.info.code)
        };
        assert_eq!(code("a.glb --out a.png --clip walk --frames 4 --size 640x360 --json"), Ok(()));
        assert_eq!(code("a.glb"), Err("E0003"));
        assert_eq!(code("--out a.png"), Err("E0003"));
        assert_eq!(code("a.glb --out a.glb"), Err("E0004"));
        assert_eq!(code("a.glb --out a.png --frames 4"), Err("E0003"));
        assert_eq!(code("a.glb --out a.png --clip walk --frames 65"), Err("E0004"));
        assert_eq!(code("a.glb --out a.png --nod x"), Err("E0002"));
    }

    #[test]
    fn squares_are_round_numbers() {
        for (extent, square) in [(1.75, 0.5), (0.24, 0.05), (4.2, 1.0), (40.0, 10.0), (3.0, 1.0), (0.3, 0.1)] {
            assert!((square_size(extent) - square).abs() < 1e-6 * square, "{extent}: {}", square_size(extent));
        }
    }

    #[test]
    fn the_camera_sees_every_point_and_the_grid_suits_the_shape() {
        let points = [Vec3::new(-1.0, 0.0, 3.0), Vec3::new(2.0, 5.0, -1.0), Vec3::ZERO];
        let (min, max) = bounds(&points);
        let center = (min + max) * 0.5;
        for (_, turn, height) in VIEWS {
            let d = direction(turn, height);
            let distance = fit(&points, center, d, 0.5);
            let (right, up) = screen_axes(d);
            let on_screen = |p: &Vec3| {
                let (p, tan) = (*p - center, (FOV * 0.5).tan());
                let edge = (distance - p.dot(d)) * tan;
                (p.dot(right) / (edge * 0.5)).abs().max((p.dot(up) / edge).abs())
            };
            let widest = points.iter().map(on_screen).fold(0.0, f32::max);
            assert!((widest - FILL).abs() < 1e-3, "{widest}");
        }
        assert_eq!(direction(90.0, 0.0).x, 1.0);
        assert_eq!(grid(4, (1600, 870), 20, 0.4).0, 4);
        assert_eq!(grid(4, (1600, 870), 20, 2.0).0, 2);
    }
}
