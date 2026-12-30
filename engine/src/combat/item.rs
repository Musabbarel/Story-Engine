//! `items/*.ron`: one item per file, the file name is the item name. All problems of all files are
//! reported at once.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;

use crate::core::error::{self, AngineError, ErrorInfo};

/// Fixed 60 Hz steps for a time in seconds, at least one.
pub(super) fn steps(seconds: f32) -> u32 {
    ((seconds * 60.0).round() as u32).max(1)
}

/// Animation marker the state machine reacts to. The names in clips are the lower-case spellings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    HitStart,
    HitEnd,
    Eject,
    ReloadDone,
}

impl Marker {
    pub const NAMES: [&str; 4] = ["hit_start", "hit_end", "eject", "reload_done"];

    pub fn from_name(name: &str) -> Option<Self> {
        let i = Self::NAMES.iter().position(|n| *n == name)?;
        Some([Self::HitStart, Self::HitEnd, Self::Eject, Self::ReloadDone][i])
    }
}

/// The set of markers a clip has, or the ones that arrived this step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Markers(u8);

impl Markers {
    pub const NONE: Self = Self(0);

    pub fn of(list: &[Marker]) -> Self {
        list.iter().fold(Self::NONE, |mut set, &m| {
            set.insert(m);
            set
        })
    }

    pub fn insert(&mut self, m: Marker) {
        self.0 |= 1 << m as u8;
    }

    pub fn has(self, m: Marker) -> bool {
        self.0 & (1 << m as u8) != 0
    }
}

/// What the game knows about a clip it can play.
#[derive(Clone, Copy, Debug)]
pub struct ClipInfo<'a> {
    pub name: &'a str,
    pub seconds: f32,
    pub markers: Markers,
}

/// Every name an item file may use. Indexes into these lists are what `Item` stores.
#[derive(Clone, Copy, Debug)]
pub struct Names<'a> {
    pub models: &'a [&'a str],
    pub sockets: &'a [&'a str],
    pub sounds: &'a [&'a str],
    pub clips: &'a [ClipInfo<'a>],
    /// Damage kinds such as `bullet` or `blade`.
    pub kinds: &'a [&'a str],
    /// Game events an `Event` action may raise.
    pub events: &'a [&'a str],
}

/// Keys of `clips`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipName {
    Draw,
    Idle,
    Use,
    Reload,
    Holster,
}

const CLIP_KEYS: [&str; 5] = ["draw", "idle", "use", "reload", "holster"];

/// Keys of `sounds`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundName {
    Draw,
    Use,
    Reload,
    Holster,
    /// Use pressed with an empty magazine.
    Dry,
}

const SOUND_KEYS: [&str; 5] = ["draw", "use", "reload", "holster", "dry"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clip {
    pub id: u16,
    pub steps: u32,
    pub markers: Markers,
}

/// Numbers of one bullet. Metres, seconds, radians.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ShotDef {
    pub damage: f32,
    pub impulse: f32,
    pub kind: u16,
    /// Metres per second. 0 is hitscan: the whole range in the step of the shot.
    pub speed: f32,
    /// Downward acceleration.
    pub gravity: f32,
    /// Fraction of speed lost per second.
    pub drag: f32,
    pub range: f32,
    /// Flight steps before the bullet vanishes.
    pub lifetime: u32,
    /// Bounces off surfaces hit at a smaller angle than this. 0 is off.
    pub ricochet: f32,
    /// Objects it passes through.
    pub penetration: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeleeDef {
    pub damage: f32,
    pub impulse: f32,
    pub kind: u16,
    /// Blade ends in the space of the hold socket.
    pub base: [f32; 3],
    pub tip: [f32; 3],
    pub radius: f32,
    /// Hit window in steps of the use clip, for a clip without `hit_start` and `hit_end`.
    pub(super) window: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ActionDef {
    Shoot {
        shot: ShotDef,
        pellets: u8,
        /// Half angle of the cone, radians.
        spread: f32,
        automatic: bool,
        /// Steps between two shots.
        interval: u32,
        magazine: u16,
        reserve: u16,
        /// Camera kick per shot, radians: up, and a random side share.
        recoil: [f32; 2],
    },
    Melee(MeleeDef),
    Consume {
        amount: f32,
        uses: u16,
    },
    Inspect,
    /// Index into `Names::events`.
    Event(u16),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub model: u16,
    pub socket: u16,
    pub action: ActionDef,
    /// Steps a use press waits for the item to become ready.
    pub(super) buffer: u32,
    pub(super) clips: [Option<Clip>; 5],
    sounds: [Option<u16>; 5],
}

impl Item {
    /// Index into `Names::clips`.
    pub fn clip(&self, name: ClipName) -> Option<u16> {
        self.clips[name as usize].map(|c| c.id)
    }

    /// Index into `Names::sounds`.
    pub fn sound(&self, name: SoundName) -> Option<u16> {
        self.sounds[name as usize]
    }
}

fn one_u8() -> u8 {
    1
}
fn default_buffer() -> f32 {
    0.25
}
fn default_radius() -> f32 {
    0.05
}
fn default_lifetime() -> f32 {
    5.0
}
fn default_range() -> f32 {
    100.0
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    model: String,
    socket: String,
    clips: BTreeMap<String, String>,
    #[serde(default)]
    sounds: BTreeMap<String, String>,
    #[serde(default = "default_buffer")]
    buffer: f32,
    #[serde(rename = "use")]
    action: RawAction,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
enum RawAction {
    Shoot {
        damage: f32,
        kind: String,
        #[serde(default)]
        impulse: f32,
        #[serde(default)]
        speed: f32,
        #[serde(default)]
        gravity: f32,
        #[serde(default)]
        drag: f32,
        #[serde(default = "default_range")]
        range: f32,
        #[serde(default = "default_lifetime")]
        lifetime: f32,
        #[serde(default)]
        ricochet: f32,
        #[serde(default)]
        penetration: u8,
        #[serde(default = "one_u8")]
        pellets: u8,
        #[serde(default)]
        spread: f32,
        #[serde(default)]
        automatic: bool,
        interval: f32,
        magazine: u16,
        #[serde(default)]
        reserve: u16,
        #[serde(default)]
        recoil: (f32, f32),
    },
    Melee {
        damage: f32,
        kind: String,
        #[serde(default)]
        impulse: f32,
        base: (f32, f32, f32),
        tip: (f32, f32, f32),
        #[serde(default = "default_radius")]
        radius: f32,
        #[serde(default)]
        window: (f32, f32),
    },
    Consume {
        amount: f32,
        uses: u16,
    },
    Inspect,
    Event(String),
}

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

/// Collects the problems of one file.
pub(super) struct Check<'a> {
    pub file: &'a str,
    pub errors: Vec<AngineError>,
    /// For a name that is not registered.
    pub unknown: &'static ErrorInfo,
    /// For a number out of range.
    pub invalid: &'static ErrorInfo,
}

impl Check<'_> {
    pub fn push(
        &mut self,
        info: &'static ErrorInfo,
        field: &str,
        measured: impl Into<String>,
        limit: impl Into<String>,
    ) {
        self.errors.push(AngineError::new(info, format!("{} {field}", self.file), measured, limit));
    }

    pub fn name<'n>(&mut self, field: &str, value: &str, known: impl Iterator<Item = &'n str> + Clone) -> u16 {
        match known.clone().position(|n| n == value) {
            Some(i) => i as u16,
            None => {
                let hint = known.min_by_key(|n| distance(value, n)).map_or("no names registered".into(), str::to_owned);
                self.push(self.unknown, field, value, hint);
                0
            }
        }
    }

    pub fn number(&mut self, field: &str, v: f32, min: f32, max: f32) -> f32 {
        if !(v >= min && v <= max) {
            self.push(self.invalid, field, v.to_string(), format!("{min} to {max}"));
            return min;
        }
        v
    }
}

fn convert(name: &str, raw: File, names: &Names, c: &mut Check) -> Item {
    let model = c.name("model", &raw.model, names.models.iter().copied());
    let socket = c.name("socket", &raw.socket, names.sockets.iter().copied());
    let mut clips = [None; 5];
    for (key, value) in &raw.clips {
        let slot = usize::from(c.name("clips", key, CLIP_KEYS.iter().copied()));
        let id = c.name("clips", value, names.clips.iter().map(|k| k.name));
        if let Some(info) = names.clips.get(usize::from(id)) {
            let seconds = c.number(&format!("clips {value} seconds"), info.seconds, 1.0 / 60.0, 60.0);
            clips[slot] = Some(Clip { id, steps: steps(seconds), markers: info.markers });
        }
    }
    let mut sounds = [None; 5];
    for (key, value) in &raw.sounds {
        let slot = usize::from(c.name("sounds", key, SOUND_KEYS.iter().copied()));
        sounds[slot] = Some(c.name("sounds", value, names.sounds.iter().copied()));
    }
    let buffer = steps(c.number("buffer", raw.buffer, 0.0, 2.0));
    let use_steps = clips[ClipName::Use as usize].map_or(1, |u| u.steps);
    let action = match raw.action {
        RawAction::Shoot {
            damage,
            kind,
            impulse,
            speed,
            gravity,
            drag,
            range,
            lifetime,
            ricochet,
            penetration,
            pellets,
            spread,
            automatic,
            interval,
            magazine,
            reserve,
            recoil,
        } => {
            if pellets == 0 || pellets > 32 {
                c.push(error::ITEM_VALUE_INVALID, "pellets", pellets.to_string(), "1 to 32");
            }
            if magazine == 0 {
                c.push(error::ITEM_VALUE_INVALID, "magazine", "0", "at least 1");
            }
            ActionDef::Shoot {
                shot: ShotDef {
                    damage: c.number("damage", damage, 0.0, 1e6),
                    impulse: c.number("impulse", impulse, 0.0, 1e6),
                    kind: c.name("kind", &kind, names.kinds.iter().copied()),
                    speed: c.number("speed", speed, 0.0, 10_000.0),
                    gravity: c.number("gravity", gravity, 0.0, 1000.0),
                    drag: c.number("drag", drag, 0.0, 60.0),
                    range: c.number("range", range, 0.01, 10_000.0),
                    lifetime: steps(c.number("lifetime", lifetime, 1.0 / 60.0, 60.0)),
                    ricochet: c.number("ricochet", ricochet, 0.0, std::f32::consts::FRAC_PI_2),
                    penetration,
                },
                pellets,
                spread: c.number("spread", spread, 0.0, std::f32::consts::FRAC_PI_2),
                automatic,
                interval: steps(c.number("interval", interval, 1.0 / 60.0, 60.0)),
                magazine,
                reserve,
                recoil: [c.number("recoil pitch", recoil.0, 0.0, 1.0), c.number("recoil yaw", recoil.1, 0.0, 1.0)],
            }
        }
        RawAction::Melee { damage, kind, impulse, base, tip, radius, window } => {
            let (base, tip) = (<[f32; 3]>::from(base), <[f32; 3]>::from(tip));
            for v in base.iter().chain(&tip) {
                c.number("base/tip", *v, -10.0, 10.0);
            }
            let length = glam::Vec3::from(base).distance(glam::Vec3::from(tip));
            c.number("blade length", length, 0.01, 10.0);
            let clip_seconds = use_steps as f32 / 60.0;
            let (from, to) = if window == (0.0, 0.0) { (clip_seconds * 0.3, clip_seconds * 0.6) } else { window };
            if !(from >= 0.0 && to >= from && to <= clip_seconds + 1e-3) {
                let limit = format!("(start, end) with 0 <= start <= end <= {clip_seconds}");
                c.push(error::ITEM_VALUE_INVALID, "window", format!("({from}, {to})"), limit);
            }
            ActionDef::Melee(MeleeDef {
                damage: c.number("damage", damage, 0.0, 1e6),
                impulse: c.number("impulse", impulse, 0.0, 1e6),
                kind: c.name("kind", &kind, names.kinds.iter().copied()),
                base,
                tip,
                radius: c.number("radius", radius, 0.01, 1.0),
                window: (steps(from).min(use_steps), steps(to).min(use_steps)),
            })
        }
        RawAction::Consume { amount, uses } => {
            if uses == 0 {
                c.push(error::ITEM_VALUE_INVALID, "uses", "0", "at least 1");
            }
            ActionDef::Consume { amount: c.number("amount", amount, 0.0, 1e6), uses }
        }
        RawAction::Inspect => ActionDef::Inspect,
        RawAction::Event(event) => ActionDef::Event(c.name("use", &event, names.events.iter().copied())),
    };
    let reload = matches!(action, ActionDef::Shoot { .. }).then_some(ClipName::Reload);
    // Without `draw` or `holster` the item is in the hand, or gone, after one step.
    let needed = [ClipName::Idle, ClipName::Use];
    for key in needed.into_iter().chain(reload) {
        let key = CLIP_KEYS[key as usize];
        if !raw.clips.contains_key(key) {
            c.push(error::ITEM_CLIP_MISSING, "clips", format!("no `{key}`"), "a clip for this action");
        }
    }
    Item { name: name.to_owned(), model, socket, action, buffer, clips, sounds }
}

/// `(name, path, text)` of every `*.ron` in `dir`, sorted, and what could not be read.
pub(super) fn read_folder(dir: &Path, info: &'static ErrorInfo) -> (Vec<(String, String, String)>, Vec<AngineError>) {
    let unreadable = |path: &Path, e: std::io::Error| {
        let limit = "a readable folder of .ron files";
        AngineError::new(info, path.display().to_string(), e.to_string(), limit)
    };
    let (mut files, mut errors) = (Vec::new(), Vec::new());
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return (files, vec![unreadable(dir, e)]),
    };
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                errors.push(unreadable(dir, e));
                continue;
            }
        };
        if path.extension().is_none_or(|x| x != "ron") {
            continue;
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                files.push((name, path.display().to_string(), text));
            }
            Err(e) => errors.push(unreadable(&path, e)),
        }
    }
    files.sort();
    (files, errors)
}

/// The loaded items, sorted by name.
#[derive(Debug, Default)]
pub struct ItemSet(Vec<Item>);

impl ItemSet {
    /// From `(item name, file label, text)`. Returns every problem of every file.
    pub fn parse(files: &[(&str, &str, &str)], names: &Names) -> Result<Self, Vec<AngineError>> {
        let mut items = Vec::new();
        let mut errors = Vec::new();
        for &(name, label, text) in files {
            match crate::core::data_ron().from_str::<File>(text) {
                Ok(raw) => {
                    let (unknown, invalid) = (error::ITEM_UNKNOWN_NAME, error::ITEM_VALUE_INVALID);
                    let mut check = Check { file: label, errors: Vec::new(), unknown, invalid };
                    items.push(convert(name, raw, names, &mut check));
                    errors.append(&mut check.errors);
                }
                Err(e) => errors.push(AngineError::new(error::ITEM_PARSE, label, e.to_string(), "item RON")),
            }
        }
        items.sort_by(|a, b| a.name.cmp(&b.name));
        if errors.is_empty() { Ok(Self(items)) } else { Err(errors) }
    }

    /// Every `*.ron` in `dir`.
    pub fn load_dir(dir: impl AsRef<Path>, names: &Names) -> Result<Self, Vec<AngineError>> {
        let (files, mut errors) = read_folder(dir.as_ref(), error::ITEM_FILE_UNREADABLE);
        let borrowed: Vec<_> = files.iter().map(|f| (f.0.as_str(), f.1.as_str(), f.2.as_str())).collect();
        match Self::parse(&borrowed, names) {
            Ok(set) if errors.is_empty() => Ok(set),
            Ok(_) => Err(errors),
            Err(more) => {
                errors.extend(more);
                Err(errors)
            }
        }
    }

    pub fn get(&self, name: &str) -> Option<&Item> {
        self.0.binary_search_by(|i| i.name.as_str().cmp(name)).ok().map(|i| &self.0[i])
    }

    pub fn all(&self) -> &[Item] {
        &self.0
    }
}
