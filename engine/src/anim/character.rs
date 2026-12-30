use super::*;
use crate::combat::{ClipInfo, Marker, Markers};
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMarker {
    time: f64,
    event: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    clip: String,
    #[serde(default)]
    fade: f32,
    #[serde(default = "one")]
    speed: f64,
    #[serde(default, rename = "loop")]
    looping: bool,
    #[serde(default)]
    events: Vec<RawMarker>,
}
fn one() -> f64 {
    1.0
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    actions: Vec<Entry>,
}

/// A clone shares the clip, the name and the markers; `Player` keeps its own.
#[derive(Clone)]
pub struct Action {
    name: Arc<str>,
    pub(super) clip: Clip,
    pub(super) fade: f32,
    pub(super) speed: f64,
    pub(super) looping: bool,
    pub(super) events: Arc<[(i64, usize)]>,
}
pub struct Character(Vec<Action>);

impl Action {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub(super) fn shared_name(&self) -> Arc<str> {
        self.name.clone()
    }
    /// Playing time of one pass at the action's speed, in seconds. Infinite when the speed is 0.
    pub fn seconds(&self) -> f32 {
        (self.clip.duration as f64 / HZ as f64 / self.speed.abs()) as f32
    }
    /// (seconds after the start, event id) of every marker, in playing time.
    pub fn markers(&self) -> impl Iterator<Item = (f32, usize)> + '_ {
        self.events.iter().map(move |&(t, event)| {
            let t = if self.speed < 0.0 { self.clip.duration - t } else { t };
            ((t as f64 / HZ as f64 / self.speed.abs()) as f32, event)
        })
    }
}

fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<_> = (0..=b.chars().count()).collect();
    for x in a.chars() {
        let mut prev = row[0];
        row[0] += 1;
        for (i, y) in b.chars().enumerate() {
            let cost = (prev + usize::from(x != y)).min(row[i] + 1).min(row[i + 1] + 1);
            prev = row[i + 1];
            row[i + 1] = cost;
        }
    }
    *row.last().unwrap()
}
fn unknown<'a>(path: &str, name: &str, names: impl Iterator<Item = &'a str>) -> EngineError {
    let hint = names.min_by_key(|n| distance(name, n)).unwrap_or("no names registered");
    EngineError::new(ANIM_NAME, path, name, hint)
}
impl Character {
    pub fn action(&self, name: &str) -> Option<&Action> {
        self.0.iter().find(|a| *a.name == *name)
    }
    pub fn actions(&self) -> &[Action] {
        &self.0
    }
    /// What `combat` needs to know about an action. `events` is the list given to `load`; names that
    /// are not combat markers (footsteps) are left out.
    pub fn clip_info<'n>(&self, action: &'n str, events: &[&str]) -> Option<ClipInfo<'n>> {
        let found = self.action(action)?;
        let mut markers = Markers::NONE;
        for (_, event) in found.markers() {
            if let Some(m) = events.get(event).and_then(|n| Marker::from_name(n)) {
                markers.insert(m);
            }
        }
        Some(ClipInfo { name: action, seconds: found.seconds(), markers })
    }
    pub fn load(path: impl AsRef<Path>, clips: &[(&str, &Clip)], events: &[&str]) -> Result<Self, Errors> {
        let path = path.as_ref();
        let label = path.display().to_string();
        let text = std::fs::read_to_string(path)
            .map_err(|e| vec![EngineError::new(ANIM_FILE, &label, e.to_string(), "readable RON")])?;
        Self::parse(&label, &text, clips, events)
    }
    pub fn parse(path: &str, text: &str, clips: &[(&str, &Clip)], events: &[&str]) -> Result<Self, Errors> {
        let file: File = crate::core::data_ron()
            .from_str(text)
            .map_err(|e| vec![EngineError::new(ANIM_FILE, path, e.to_string(), "character RON")])?;
        let mut errors = Vec::new();
        let mut actions = Vec::<Action>::new();
        for (i, a) in file.actions.iter().enumerate() {
            let label = format!("{path} actions[{i}] {}", a.name);
            let bad = |value: &str| EngineError::new(ANIM_ACTION, &label, value, ANIM_ACTION.fix);
            if a.name.trim().is_empty() || file.actions[..i].iter().any(|b| b.name == a.name) {
                errors.push(bad("empty or duplicate name"))
            }
            if !a.fade.is_finite() || a.fade < 0.0 {
                errors.push(bad("fade"))
            }
            if !a.speed.is_finite() {
                errors.push(bad("speed"))
            }
            let clip = clips.iter().find(|c| c.0 == a.clip).map(|c| c.1);
            if clip.is_none() {
                errors.push(unknown(&label, &a.clip, clips.iter().map(|c| c.0)))
            }
            let mut markers = Vec::new();
            for e in &a.events {
                let t = ticks(e.time);
                if !e.time.is_finite() || e.time < 0.0 || clip.is_some_and(|c| t > c.duration) {
                    errors.push(bad(&format!("{} at {}", e.event, e.time)));
                }
                let Some(id) = events.iter().position(|n| *n == e.event) else {
                    errors.push(unknown(&label, &e.event, events.iter().copied()));
                    continue;
                };
                let time = if a.looping && clip.is_some_and(|c| t == c.duration) { 0 } else { t };
                if markers.contains(&(time, id)) {
                    errors.push(bad(&format!("duplicate {}", e.event)))
                }
                markers.push((time, id));
            }
            markers.sort_by_key(|m| m.0);
            if let Some(clip) = clip {
                if actions.first().is_some_and(|b| !b.clip.rig.same(&clip.rig)) {
                    errors.push(bad("different skeleton"))
                }
                actions.push(Action {
                    name: a.name.as_str().into(),
                    clip: clip.clone(),
                    fade: a.fade,
                    speed: a.speed,
                    looping: a.looping,
                    events: markers.into(),
                });
            }
        }
        if file.actions.is_empty() {
            errors.push(EngineError::new(ANIM_ACTION, path, "0", "at least one action"))
        }
        if errors.is_empty() { Ok(Self(actions)) } else { Err(errors.into()) }
    }
}
