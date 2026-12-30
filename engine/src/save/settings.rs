//! Player settings: a RON map in `settings.ron`, read value by value.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

use ron::value::RawValue;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::fail;
use crate::core::error::{self, AngineError};
use crate::core::input::{ActionMap, AxisBinding, Button, InputConfig};

pub(super) const FILE: &str = "settings.ron";
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SubtitleSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// Linear gain per audio bus, 0..=4 (`audio.set_bus_volume`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volumes {
    pub master: f32,
    pub music: f32,
    pub voice: f32,
    pub effects: f32,
    pub ambience: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub volumes: Volumes,
    /// Multiplier on the look axes, 0.05..=10.
    pub mouse_sensitivity: f32,
    pub invert_x: bool,
    pub invert_y: bool,
    pub language: String,
    pub subtitle_size: SubtitleSize,
    pub subtitle_background: bool,
    /// Actions that need holding a button.
    pub hold_to_press: bool,
    pub dither: bool,
    pub window_size: (u32, u32),
    pub fullscreen: bool,
    /// Frames per second; 0 means uncapped.
    pub frame_cap: u32,
    /// One press of crouch ducks and the next stands up, instead of holding the key.
    pub crouch_toggle: bool,
    /// The camera sinks a little on landing.
    pub camera_dip: bool,
    pub bindings: InputConfig,
    /// Keys this version does not know, written back unchanged (a newer game may own them).
    unknown: BTreeMap<String, String>,
}

impl Settings {
    pub fn new(bindings: InputConfig) -> Self {
        Self {
            volumes: Volumes { master: 1.0, music: 1.0, voice: 1.0, effects: 1.0, ambience: 1.0 },
            mouse_sensitivity: 1.0,
            invert_x: false,
            invert_y: false,
            language: "en".into(),
            subtitle_size: SubtitleSize::Medium,
            subtitle_background: true,
            hold_to_press: true,
            dither: true,
            window_size: (1280, 720),
            fullscreen: false,
            frame_cap: 60,
            crouch_toggle: false,
            camera_dip: true,
            bindings,
            unknown: BTreeMap::new(),
        }
    }

    /// The file content.
    pub(super) fn to_text(&self) -> Result<String, AngineError> {
        let mut out = String::from("{\n");
        let mut put = |key: &str, value: Result<String, ron::Error>| {
            let value = value.map_err(|e| fail(error::SETTINGS_VALUE, key, e.to_string(), "a RON value"))?;
            let _ = writeln!(out, "    {key:?}: {value},");
            Ok::<_, AngineError>(())
        };
        let v = &self.volumes;
        put("version", ron::to_string(&VERSION))?;
        put("volume_master", ron::to_string(&v.master))?;
        put("volume_music", ron::to_string(&v.music))?;
        put("volume_voice", ron::to_string(&v.voice))?;
        put("volume_effects", ron::to_string(&v.effects))?;
        put("volume_ambience", ron::to_string(&v.ambience))?;
        put("mouse_sensitivity", ron::to_string(&self.mouse_sensitivity))?;
        put("invert_x", ron::to_string(&self.invert_x))?;
        put("invert_y", ron::to_string(&self.invert_y))?;
        put("language", ron::to_string(&self.language))?;
        put("subtitle_size", ron::to_string(&self.subtitle_size))?;
        put("subtitle_background", ron::to_string(&self.subtitle_background))?;
        put("hold_to_press", ron::to_string(&self.hold_to_press))?;
        put("dither", ron::to_string(&self.dither))?;
        put("window_size", ron::to_string(&self.window_size))?;
        put("fullscreen", ron::to_string(&self.fullscreen))?;
        put("frame_cap", ron::to_string(&self.frame_cap))?;
        put("crouch_toggle", ron::to_string(&self.crouch_toggle))?;
        put("camera_dip", ron::to_string(&self.camera_dip))?;
        put("bindings", ron::to_string(&self.bindings))?;
        for (key, raw) in &self.unknown {
            put(key, Ok(raw.clone()))?;
        }
        out.push_str("}\n");
        Ok(out)
    }
}

type Raw = BTreeMap<String, Box<RawValue>>;

pub(super) fn is_map(text: &str) -> bool {
    ron::from_str::<Raw>(text).is_ok()
}

struct Reader {
    raw: Raw,
    problems: Vec<AngineError>,
}

impl Reader {
    /// Takes `key` out of the file into `slot`, if it is there and passes `ok`.
    fn take<T: DeserializeOwned>(&mut self, key: &str, slot: &mut T, ok: impl Fn(&T) -> bool, limit: &str) {
        let Some(raw) = self.raw.remove(key) else { return };
        match ron::from_str::<T>(raw.get_ron()) {
            Ok(v) if ok(&v) => *slot = v,
            _ => {
                let found: String = raw.get_ron().trim().chars().take(80).collect();
                self.problems.push(fail(error::SETTINGS_VALUE, key, found, limit));
            }
        }
    }
}

/// Never fails: every problem leaves that value at its default.
pub(super) fn load(path: &Path, defaults: &InputConfig) -> (Settings, Vec<AngineError>) {
    let mut s = Settings::new(defaults.clone());
    let file =
        |measured: String| fail(error::SETTINGS_FILE, path.display().to_string(), measured, "a RON map of settings");
    let raw: Raw = match fs::read_to_string(path) {
        Ok(text) => match ron::from_str(&text) {
            Ok(raw) => raw,
            Err(e) => return (s, vec![file(e.to_string())]),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (s, Vec::new()),
        Err(e) => return (s, vec![file(e.to_string())]),
    };
    let mut r = Reader { raw, problems: Vec::new() };
    let volume = |v: &f32| (0.0..=4.0).contains(v);
    let any = |_: &bool| true;
    r.take("version", &mut { VERSION }, |_| true, "a whole number");
    let v = &mut s.volumes;
    r.take("volume_master", &mut v.master, volume, "0.0..=4.0");
    r.take("volume_music", &mut v.music, volume, "0.0..=4.0");
    r.take("volume_voice", &mut v.voice, volume, "0.0..=4.0");
    r.take("volume_effects", &mut v.effects, volume, "0.0..=4.0");
    r.take("volume_ambience", &mut v.ambience, volume, "0.0..=4.0");
    r.take("mouse_sensitivity", &mut s.mouse_sensitivity, |v| (0.05..=10.0).contains(v), "0.05..=10.0");
    r.take("invert_x", &mut s.invert_x, any, "true or false");
    r.take("invert_y", &mut s.invert_y, any, "true or false");
    let language =
        |l: &String| (2..=8).contains(&l.len()) && l.bytes().all(|c| c.is_ascii_alphabetic() || c == b'-' || c == b'_');
    r.take("language", &mut s.language, language, "a language code like \"en\"");
    r.take("subtitle_size", &mut s.subtitle_size, |_| true, "Small, Medium or Large");
    r.take("subtitle_background", &mut s.subtitle_background, any, "true or false");
    r.take("hold_to_press", &mut s.hold_to_press, any, "true or false");
    r.take("dither", &mut s.dither, any, "true or false");
    let size = |&(w, h): &(u32, u32)| (320..=16384).contains(&w) && (240..=16384).contains(&h);
    r.take("window_size", &mut s.window_size, size, "(320..=16384, 240..=16384)");
    r.take("fullscreen", &mut s.fullscreen, any, "true or false");
    r.take("frame_cap", &mut s.frame_cap, |&c| c == 0 || (30..=1000).contains(&c), "0 or 30..=1000");
    r.take("crouch_toggle", &mut s.crouch_toggle, any, "true or false");
    r.take("camera_dip", &mut s.camera_dip, any, "true or false");
    let mut user = InputConfig::default();
    r.take("bindings", &mut user, |_| true, "the input bindings format, see docs/ai/input.md");
    s.bindings = merge(defaults, user, &mut r.problems);
    for (key, raw) in r.raw {
        r.problems.push(fail(error::SETTINGS_VALUE, key.as_str(), "unknown setting, ignored", "a known setting"));
        s.unknown.insert(key, raw.get_ron().trim().to_owned());
    }
    (s, r.problems)
}

/// Defaults overlaid with the player's entries, so actions added by a game update get their default
/// keys and the player's choices stay. A player entry that cannot be honoured falls back alone.
fn merge(defaults: &InputConfig, mut user: InputConfig, problems: &mut Vec<AngineError>) -> InputConfig {
    let mut report = |name: &str, why: String| {
        problems.push(fail(error::SETTINGS_VALUE, format!("bindings \"{name}\""), why, "a valid binding"));
    };
    user.actions.retain(|name, list| {
        let known = defaults.actions.contains_key(name);
        if !known || list.is_empty() {
            report(name, if known { "empty list".into() } else { "unknown action".into() });
        }
        known && !list.is_empty()
    });
    user.axes.retain(|name, list: &mut Vec<AxisBinding>| {
        let one = InputConfig { actions: BTreeMap::new(), axes: [(name.clone(), list.clone())].into() };
        let problem = if !defaults.axes.contains_key(name) {
            Some("unknown axis".to_owned())
        } else {
            ActionMap::from_config(&one, FILE).err().map(|e| e.measured)
        };
        problem.map(|why| report(name, why)).is_none()
    });
    loop {
        let mut out = defaults.clone();
        out.axes.extend(user.axes.clone());
        out.actions.extend(user.actions.clone());
        // A key the player moved elsewhere leaves the default entries that still list it.
        let taken: Vec<Button> = user.actions.values().flatten().copied().collect();
        let mut emptied = Vec::new();
        for (name, list) in out.actions.iter_mut().filter(|(n, _)| !user.actions.contains_key(*n)) {
            list.retain(|b| !taken.contains(b));
            if list.is_empty() {
                emptied.extend(defaults.actions[name].iter().copied());
            }
        }
        let bad: Vec<String> = if !emptied.is_empty() {
            let holds = |l: &Vec<Button>| l.iter().any(|b| emptied.contains(b));
            user.actions.iter().filter(|(_, l)| holds(l)).map(|(n, _)| n.clone()).collect()
        } else {
            match ActionMap::from_config(&out, FILE) {
                Ok(_) => return out,
                Err(e) => {
                    user.actions.keys().filter(|n| e.subject.ends_with(&format!("action \"{n}\""))).cloned().collect()
                }
            }
        };
        if bad.is_empty() {
            // Only invalid defaults get here.
            return defaults.clone();
        }
        for name in bad {
            report(&name, "clashes with another action".into());
            user.actions.remove(&name);
        }
    }
}
