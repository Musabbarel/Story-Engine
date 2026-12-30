//! `explosives/*.ron`: one kind of explosive per file, the file name is its name. All problems of all
//! files are reported at once.

use std::path::Path;

use serde::Deserialize;

use super::item::{Check, read_folder, steps};
use crate::core::error::{self, AngineError};

/// How the effect shrinks between the inner and the outer radius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Falloff {
    #[default]
    Linear,
    Squared,
}

/// Light of the blast, for the game to add for `seconds`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Flash {
    /// Linear RGB, 0..1.
    pub color: (f32, f32, f32),
    pub intensity: f32,
    pub seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shake {
    pub strength: f32,
    pub seconds: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    inner: f32,
    outer: f32,
    damage: f32,
    kind: String,
    impulse: f32,
    #[serde(default)]
    falloff: Falloff,
    triggers: Vec<RawTrigger>,
    effect: String,
    sound: String,
    flash: Flash,
    shake: Shake,
}

#[derive(Deserialize)]
enum RawTrigger {
    Fuse(f32),
    Impact(f32),
    Damage,
    Event(String),
}

/// The names an explosive file may use. `Explosive` stores indexes into these lists.
#[derive(Clone, Copy, Debug)]
pub struct ExplosiveNames<'a> {
    /// The same list as `Names::kinds` of the items.
    pub kinds: &'a [&'a str],
    pub effects: &'a [&'a str],
    pub sounds: &'a [&'a str],
    pub events: &'a [&'a str],
}

/// One loaded kind of explosive.
#[derive(Clone, Debug, PartialEq)]
pub struct Explosive {
    pub name: String,
    /// Full effect up to this distance, metres.
    pub inner: f32,
    /// No effect from this distance on, metres.
    pub outer: f32,
    pub damage: f32,
    pub kind: u16,
    /// Newton seconds on each body at full effect.
    pub impulse: f32,
    pub falloff: Falloff,
    /// Steps from `Explosives::arm` to the blast.
    pub fuse: Option<u32>,
    /// Goes off when it hits something faster than this, m/s.
    pub on_impact: Option<f32>,
    pub on_damage: bool,
    pub on_event: Option<u16>,
    pub effect: u16,
    pub sound: u16,
    pub flash: Flash,
    pub shake: Shake,
}

impl Explosive {
    /// Share of the full effect at `distance` metres, 0..1.
    pub fn falloff_at(&self, distance: f32) -> f32 {
        if distance <= self.inner {
            return 1.0;
        }
        // `inner` equal to `outer` never divides: a distance above both ends at 0.
        if distance >= self.outer {
            return 0.0;
        }
        let share = (self.outer - distance) / (self.outer - self.inner);
        match self.falloff {
            Falloff::Linear => share,
            Falloff::Squared => share * share,
        }
    }
}

fn convert(name: &str, raw: File, names: &ExplosiveNames, c: &mut Check) -> Explosive {
    let outer = c.number("outer", raw.outer, 0.1, 100.0);
    let (r, g, b) = raw.flash.color;
    for v in [r, g, b] {
        c.number("flash.color", v, 0.0, 1.0);
    }
    c.number("flash.intensity", raw.flash.intensity, 0.0, 1e6);
    c.number("flash.seconds", raw.flash.seconds, 0.0, 60.0);
    c.number("shake.strength", raw.shake.strength, 0.0, 1e3);
    c.number("shake.seconds", raw.shake.seconds, 0.0, 60.0);
    let mut out = Explosive {
        name: name.to_owned(),
        inner: c.number("inner", raw.inner, 0.0, outer),
        outer,
        damage: c.number("damage", raw.damage, 0.0, 1e6),
        kind: c.name("kind", &raw.kind, names.kinds.iter().copied()),
        impulse: c.number("impulse", raw.impulse, 0.0, 1e6),
        falloff: raw.falloff,
        fuse: None,
        on_impact: None,
        on_damage: false,
        on_event: None,
        effect: c.name("effect", &raw.effect, names.effects.iter().copied()),
        sound: c.name("sound", &raw.sound, names.sounds.iter().copied()),
        flash: raw.flash,
        shake: raw.shake,
    };
    if raw.triggers.is_empty() {
        c.push(c.invalid, "triggers", "empty", "at least one of Fuse, Impact, Damage, Event");
    }
    for trigger in raw.triggers {
        let twice = match trigger {
            RawTrigger::Fuse(s) => out.fuse.replace(steps(c.number("triggers.Fuse", s, 1.0 / 60.0, 600.0))).is_some(),
            RawTrigger::Impact(v) => out.on_impact.replace(c.number("triggers.Impact", v, 0.5, 1e3)).is_some(),
            RawTrigger::Damage => std::mem::replace(&mut out.on_damage, true),
            RawTrigger::Event(e) => {
                out.on_event.replace(c.name("triggers.Event", &e, names.events.iter().copied())).is_some()
            }
        };
        if twice {
            c.push(c.invalid, "triggers", "the same trigger twice", "each trigger once");
        }
    }
    out
}

/// The loaded kinds, sorted by name. The index in `all()` is the `kind` that `Explosives` uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExplosiveSet(Vec<Explosive>);

impl ExplosiveSet {
    /// From `(name, file label, text)`. Returns every problem of every file.
    pub fn parse(files: &[(&str, &str, &str)], names: &ExplosiveNames) -> Result<Self, Vec<AngineError>> {
        let (mut all, mut errors) = (Vec::new(), Vec::new());
        for &(name, file, text) in files {
            match crate::core::data_ron().from_str::<File>(text) {
                Ok(raw) => {
                    let (unknown, invalid) = (error::EXPLOSIVE_UNKNOWN_NAME, error::EXPLOSIVE_VALUE_INVALID);
                    let mut check = Check { file, errors: Vec::new(), unknown, invalid };
                    all.push(convert(name, raw, names, &mut check));
                    errors.append(&mut check.errors);
                }
                Err(e) => errors.push(AngineError::new(error::EXPLOSIVE_PARSE, file, e.to_string(), "explosive RON")),
            }
        }
        all.sort_by(|a, b| a.name.cmp(&b.name));
        if errors.is_empty() { Ok(Self(all)) } else { Err(errors) }
    }

    /// Every `*.ron` in `dir`.
    pub fn load_dir(dir: impl AsRef<Path>, names: &ExplosiveNames) -> Result<Self, Vec<AngineError>> {
        let (files, mut errors) = read_folder(dir.as_ref(), error::EXPLOSIVE_FILE_UNREADABLE);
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

    /// The index of a kind, for `Explosives::hold` and `place`.
    pub fn id(&self, name: &str) -> Option<u16> {
        self.0.binary_search_by(|e| e.name.as_str().cmp(name)).ok().map(|i| i as u16)
    }

    pub fn all(&self) -> &[Explosive] {
        &self.0
    }
}
