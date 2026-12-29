//! `npcs/points.ron` and one `npcs/<name>.ron` per NPC. Every problem of every file is reported at once.

use std::path::Path;

use glam::Vec3;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{MAX_NPCS, MAX_POINTS, MAX_STOPS};
use crate::core::error::{self, AngineError, ErrorInfo};

/// One animation character the game has loaded: its name and `(action, seconds)` for each action.
/// Fill the list from `anim::Character::actions()`.
#[derive(Clone, Copy, Debug)]
pub struct CharacterNames<'a> {
    pub name: &'a str,
    pub actions: &'a [(&'a str, f32)],
}

/// Every outside name an NPC file may use. `Noise` indexes `noises`.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    pub characters: &'a [CharacterNames<'a>],
    pub noises: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub enum RouteMode {
    #[default]
    Loop,
    PingPong,
    Once,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Stop {
    pub point: u8,
    /// Steps.
    pub wait: u32,
    pub face: Option<f32>,
}

/// Half angle in radians, distance in metres.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Cone {
    pub distance: f32,
    pub angle: f32,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AttackDef {
    pub range: f32,
    /// Seconds between two uses.
    pub every: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trigger {
    Noise(u16),
    Seen,
    Hurt,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Response {
    /// Index into `Def::actions`.
    React(u16),
    Flee,
    Follow,
    Attack,
}

/// Indexes into `Def::actions` of the five built-in roles.
pub(super) const IDLE: u16 = 0;
pub(super) const WALK: u16 = 1;
pub(super) const RUN: u16 = 2;
pub(super) const TALK: u16 = 3;
pub(super) const TURN: u16 = 4;

pub(super) struct Def {
    pub name: String,
    pub character: usize,
    pub start: u8,
    pub face: f32,
    pub walk_speed: f32,
    pub run_speed: f32,
    /// Ground speed the walk and run clips were made for.
    pub walk_clip_speed: f32,
    pub run_clip_speed: f32,
    pub radius: f32,
    pub height: f32,
    pub mode: RouteMode,
    pub stops: Vec<Stop>,
    /// (name, seconds): the five roles first, then every other action of the character.
    pub actions: Vec<(String, f32)>,
    pub look: Option<Cone>,
    pub sight: Option<Cone>,
    pub health: Option<f32>,
    pub attack: Option<AttackDef>,
    pub follow_distance: f32,
    pub reactions: Vec<(Trigger, Response)>,
}

/// The immutable, validated content of an `npcs` folder.
pub struct NpcSet {
    pub(super) points: Vec<(String, Vec3)>,
    /// One bit per linked point.
    pub(super) links: Vec<u128>,
    pub(super) defs: Vec<Def>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPoint {
    name: String,
    /// Without it, the level spawn of the same name gives the position.
    at: Option<(f32, f32, f32)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPoints {
    points: Vec<RawPoint>,
    #[serde(default)]
    links: Vec<(String, String)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStop {
    point: String,
    #[serde(default)]
    wait: f32,
    face: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRoute {
    #[serde(default)]
    mode: RouteMode,
    stops: Vec<RawStop>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct RawActions {
    idle: Option<String>,
    walk: Option<String>,
    run: Option<String>,
    talk: Option<String>,
    turn: Option<String>,
}

#[derive(Deserialize)]
enum RawTrigger {
    Noise(String),
    Seen,
    Hurt,
}

#[derive(Deserialize)]
enum RawResponse {
    React(String),
    Flee,
    Follow,
    Attack,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawReaction {
    on: RawTrigger,
    r#do: RawResponse,
}

fn walk_default() -> f32 {
    1.4
}
fn run_default() -> f32 {
    3.5
}
fn radius_default() -> f32 {
    0.35
}
fn height_default() -> f32 {
    1.8
}
fn follow_default() -> f32 {
    2.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNpc {
    character: String,
    start: String,
    #[serde(default)]
    face: f32,
    #[serde(default = "walk_default")]
    walk_speed: f32,
    #[serde(default = "run_default")]
    run_speed: f32,
    walk_clip_speed: Option<f32>,
    run_clip_speed: Option<f32>,
    #[serde(default = "radius_default")]
    radius: f32,
    #[serde(default = "height_default")]
    height: f32,
    route: Option<RawRoute>,
    #[serde(default)]
    actions: RawActions,
    look: Option<Cone>,
    sight: Option<Cone>,
    health: Option<f32>,
    attack: Option<AttackDef>,
    #[serde(default = "follow_default")]
    follow_distance: f32,
    #[serde(default)]
    reactions: Vec<RawReaction>,
}

/// Edit distance over characters, for "did you mean".
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for x in a.chars() {
        let mut prev = row[0];
        row[0] += 1;
        for (i, y) in b.chars().enumerate() {
            let cost = (prev + usize::from(x != y)).min(row[i] + 1).min(row[i + 1] + 1);
            prev = row[i + 1];
            row[i + 1] = cost;
        }
    }
    row.last().copied().unwrap_or(0)
}

pub(super) fn closest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> String {
    known.min_by_key(|k| distance(name, k)).map_or_else(|| "a declared name".into(), |k| format!("did you mean `{k}`?"))
}

struct Check<'a> {
    file: &'a str,
    errors: &'a mut Vec<AngineError>,
}

impl Check<'_> {
    fn push(&mut self, info: &'static ErrorInfo, field: &str, measured: impl Into<String>, limit: impl Into<String>) {
        self.errors.push(AngineError::new(info, format!("{} {field}", self.file), measured, limit));
    }
    /// Index of `name` in `known`, or 0 and an error.
    fn name<'n>(&mut self, field: &str, name: &str, known: impl Iterator<Item = &'n str> + Clone) -> usize {
        known.clone().position(|k| k == name).unwrap_or_else(|| {
            let hint = closest(name, known);
            self.push(error::NPC_UNKNOWN_NAME, field, name, hint);
            0
        })
    }
    fn number(&mut self, field: &str, v: f32, min: f32, max: f32) -> f32 {
        if (min..=max).contains(&v) {
            return v;
        }
        self.push(error::NPC_VALUE, field, v.to_string(), format!("{min}..={max}"));
        min
    }
    fn parse<T: DeserializeOwned>(&mut self, text: &str) -> Option<T> {
        match crate::core::data_ron().from_str(text) {
            Ok(v) => Some(v),
            Err(e) => {
                self.push(error::NPC_PARSE, "", e.to_string(), "docs/ai/npc.md");
                None
            }
        }
    }
}

impl NpcSet {
    /// Reads `points.ron` and every other `*.ron` of the folder, in name order.
    pub fn load_dir(dir: impl AsRef<Path>, names: &Names) -> Result<Self, Vec<AngineError>> {
        Self::load_dir_with(dir, names, &[])
    }

    /// `load_dir` where a point without `at` stands at the level spawn of its name.
    pub fn load_dir_with(
        dir: impl AsRef<Path>,
        names: &Names,
        spawns: &[(&str, Vec3)],
    ) -> Result<Self, Vec<AngineError>> {
        let dir = dir.as_ref();
        let fail = |path: &Path, e: std::io::Error| {
            vec![AngineError::new(error::NPC_FILE, path.display().to_string(), e.to_string(), "readable file")]
        };
        let mut files = Vec::new();
        for entry in std::fs::read_dir(dir).map_err(|e| fail(dir, e))? {
            let path = entry.map_err(|e| fail(dir, e))?.path();
            if path.extension().is_some_and(|x| x == "ron") {
                let text = std::fs::read_to_string(&path).map_err(|e| fail(&path, e))?;
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                files.push((name, text));
            }
        }
        files.sort();
        let Some(at) = files.iter().position(|f| f.0 == "points") else {
            return Err(fail(&dir.join("points.ron"), std::io::ErrorKind::NotFound.into()));
        };
        let points = files.remove(at).1;
        let files: Vec<(&str, &str)> = files.iter().map(|f| (f.0.as_str(), f.1.as_str())).collect();
        Self::parse_with(&points, &files, names, spawns)
    }

    /// `files` are `(npc name, text)`.
    pub fn parse(points: &str, files: &[(&str, &str)], names: &Names) -> Result<Self, Vec<AngineError>> {
        Self::parse_with(points, files, names, &[])
    }

    /// `parse` with the level spawns that points without `at` name.
    pub fn parse_with(
        points: &str,
        files: &[(&str, &str)],
        names: &Names,
        spawns: &[(&str, Vec3)],
    ) -> Result<Self, Vec<AngineError>> {
        let mut errors = Vec::new();
        let mut set = Self { points: Vec::new(), links: Vec::new(), defs: Vec::new() };
        let mut c = Check { file: "points.ron", errors: &mut errors };
        // Without points every point name would be reported as unknown too.
        let Some(raw) = c.parse::<RawPoints>(points) else { return Err(errors) };
        if raw.points.len() > MAX_POINTS {
            c.push(error::NPC_LIMIT, "points", raw.points.len().to_string(), format!("<= {MAX_POINTS}"));
            return Err(errors);
        }
        for p in raw.points {
            let at = p.at.map_or_else(
                || {
                    let found = spawns.iter().find(|s| s.0 == p.name).map(|s| s.1);
                    found.unwrap_or_else(|| {
                        let hint = closest(&p.name, spawns.iter().map(|s| s.0));
                        c.push(error::NPC_UNKNOWN_NAME, "points", p.name.as_str(), hint);
                        Vec3::ZERO
                    })
                },
                Vec3::from,
            );
            if !at.is_finite() || set.points.iter().any(|q| q.0 == p.name) {
                c.push(error::NPC_VALUE, "points", p.name.as_str(), "a unique name and a finite position");
            }
            set.points.push((p.name, at));
        }
        set.links = vec![0; set.points.len()];
        for (a, b) in &raw.links {
            let known = || set.points.iter().map(|p| p.0.as_str());
            let (before, i, j) = (c.errors.len(), c.name("links", a, known()), c.name("links", b, known()));
            if c.errors.len() == before {
                set.links[i] |= 1 << j;
                set.links[j] |= 1 << i;
            }
        }
        if files.len() > MAX_NPCS {
            c.push(error::NPC_LIMIT, "npcs", files.len().to_string(), format!("<= {MAX_NPCS}"));
        }
        for (i, &(name, text)) in files.iter().enumerate() {
            let file = format!("{name}.ron");
            let mut c = Check { file: &file, errors: &mut errors };
            if files[..i].iter().any(|f| f.0 == name) {
                c.push(error::NPC_VALUE, "name", name, "a unique npc name");
            }
            if let Some(raw) = c.parse::<RawNpc>(text) {
                let def = convert(name, raw, &set.points, names, &mut c);
                set.defs.push(def);
            }
        }
        if errors.is_empty() { Ok(set) } else { Err(errors) }
    }

    /// NPC names in index order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.defs.iter().map(|d| d.name.as_str())
    }
}

fn convert(name: &str, raw: RawNpc, points: &[(String, Vec3)], names: &Names, c: &mut Check) -> Def {
    let point_names = || points.iter().map(|p| p.0.as_str());
    let character = c.name("character", &raw.character, names.characters.iter().map(|k| k.name));
    let known = names.characters.get(character).map_or(&[][..], |k| k.actions);
    let start = c.name("start", &raw.start, point_names()) as u8;

    let roles = [
        ("idle", raw.actions.idle),
        ("walk", raw.actions.walk),
        ("run", raw.actions.run),
        ("talk", raw.actions.talk),
        ("turn", raw.actions.turn),
    ];
    let mut actions: Vec<(String, f32)> = roles
        .into_iter()
        .map(|(role, given)| {
            let wanted = given.unwrap_or_else(|| role.into());
            let i = c.name(&format!("actions.{role}"), &wanted, known.iter().map(|a| a.0));
            (wanted, known.get(i).map_or(0.0, |a| a.1))
        })
        .collect();
    for &(action, seconds) in known {
        if !actions.iter().any(|a| a.0 == action) {
            actions.push((action.into(), seconds));
        }
    }

    let walk_speed = c.number("walk_speed", raw.walk_speed, 0.1, 10.0);
    let run_speed = c.number("run_speed", raw.run_speed, walk_speed, 12.0);
    let walk_clip_speed = c.number("walk_clip_speed", raw.walk_clip_speed.unwrap_or(walk_speed), 0.1, 12.0);
    let run_clip_speed = c.number("run_clip_speed", raw.run_clip_speed.unwrap_or(run_speed), 0.1, 12.0);
    let radius = c.number("radius", raw.radius, 0.1, 1.0);
    let height = c.number("height", raw.height, (2.0 * radius).max(0.8), 3.0);
    let face = c.number("face", raw.face, -7.0, 7.0);
    // Closer than this the two capsules would have to overlap.
    let near = radius + 0.45;
    let follow_distance = c.number("follow_distance", raw.follow_distance, near, 30.0);
    let health = raw.health.map(|h| c.number("health", h, 1.0, 1e6));
    let attack = raw.attack.map(|a| AttackDef {
        range: c.number("attack.range", a.range, near, 30.0),
        every: c.number("attack.every", a.every, 0.1, 60.0),
    });
    for (field, cone) in [("look", raw.look), ("sight", raw.sight)] {
        if let Some(k) = cone {
            c.number(&format!("{field}.distance"), k.distance, 0.1, 200.0);
            c.number(&format!("{field}.angle"), k.angle, 0.05, std::f32::consts::PI);
        }
    }

    let (mut mode, mut stops) = (RouteMode::Loop, Vec::new());
    if let Some(route) = raw.route {
        mode = route.mode;
        if route.stops.is_empty() {
            c.push(error::NPC_VALUE, "route.stops", "0", "at least 1");
        }
        if route.stops.len() > MAX_STOPS {
            let limit = format!("<= {MAX_STOPS}");
            c.push(error::NPC_LIMIT, "route.stops", route.stops.len().to_string(), limit);
        }
        for s in route.stops {
            let point = c.name("route.stops", &s.point, point_names()) as u8;
            let wait = (c.number("route.stops.wait", s.wait, 0.0, 3600.0) * 60.0).round() as u32;
            let face = s.face.map(|f| c.number("route.stops.face", f, -7.0, 7.0));
            stops.push(Stop { point, wait, face });
        }
    }

    let reactions = raw
        .reactions
        .into_iter()
        .map(|r| {
            let on = match r.on {
                RawTrigger::Noise(n) => Trigger::Noise(c.name("reactions.on", &n, names.noises.iter().copied()) as u16),
                RawTrigger::Seen => Trigger::Seen,
                RawTrigger::Hurt => Trigger::Hurt,
            };
            if on == Trigger::Seen && raw.sight.is_none() {
                c.push(error::NPC_VALUE, "reactions.on", "Seen without sight", "add sight: (distance, angle)");
            }
            if on == Trigger::Hurt && raw.health.is_none() {
                c.push(error::NPC_VALUE, "reactions.on", "Hurt without health", "add health");
            }
            let response = match r.r#do {
                RawResponse::React(a) => {
                    Response::React(c.name("reactions.do", &a, actions.iter().map(|x| x.0.as_str())) as u16)
                }
                RawResponse::Flee => Response::Flee,
                RawResponse::Follow => Response::Follow,
                RawResponse::Attack => {
                    if attack.is_none() {
                        c.push(error::NPC_VALUE, "reactions.do", "Attack without attack", "add attack: (range, every)");
                    }
                    Response::Attack
                }
            };
            (on, response)
        })
        .collect();

    Def {
        name: name.into(),
        character,
        start,
        face,
        walk_speed,
        run_speed,
        walk_clip_speed,
        run_clip_speed,
        radius,
        height,
        mode,
        stops,
        actions,
        look: raw.look,
        sight: raw.sight,
        health,
        attack,
        follow_distance,
        reactions,
    }
}
