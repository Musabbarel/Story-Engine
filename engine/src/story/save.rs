//! Versioned save state. Everything is stored by name, so changed story data is detected.
//! Writing it to disk is not done here.

use serde::{Deserialize, Serialize};

use super::load::{Space, StoryErrors};
use super::run::{Phase, Running, Story, StoryEvent, Track, Wait};
use super::subtitle::Entry;
use crate::core::error::{self, AngineError};

pub const SAVE_VERSION: u32 = 2;

/// FNV-1a: unlike std hashers it is the same in every build.
fn fingerprint(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// Was `saved` made from this content? Names listed in `renamed` may differ.
// shortcut: hashes derived `Debug` text, so a new schema field needs a SAVE_VERSION bump.
fn same_content(src: &str, saved: u64, renamed: &[(String, String)]) -> bool {
    let mut text = src.to_owned();
    fingerprint(&text) == saved
        || renamed.iter().rev().any(|(old, new)| {
            text = text.replace(&format!("Name({new:?})"), &format!("Name({old:?})"));
            fingerprint(&text) == saved
        })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTrigger {
    id: String,
    enabled: bool,
    used: bool,
    inside: bool,
    cooldown: u64,
    timer: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedLine {
    token: u32,
    actor: Option<String>,
    line: String,
    voice: Option<String>,
    priority: u8,
    steps: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedDialogue {
    dialogue: String,
    node: String,
    /// Content of the node; an edited node is refused.
    content: u64,
    phase: Phase,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedSequence {
    id: String,
    /// Content of the timeline; an edited sequence is refused.
    content: u64,
    tracks: Vec<(u32, Wait)>,
    skipping: bool,
}

/// Snapshot of one session. Serialize it with any serde format.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SaveState {
    pub version: u32,
    now: u64,
    flags: Vec<(String, i32)>,
    items: Vec<(String, bool)>,
    texts: Vec<(String, String)>,
    used_nodes: Vec<(String, String)>,
    used_choices: Vec<(String, String, String)>,
    triggers: Vec<SavedTrigger>,
    interactables: Vec<(String, bool, bool)>,
    dialogues: Vec<SavedDialogue>,
    sequence: Option<SavedSequence>,
    pending: Vec<String>,
    subtitle: Option<SavedLine>,
    queued: Vec<SavedLine>,
    /// (page, steps left, steps spent, gap, next token)
    subtitle_clock: (u32, u32, u32, u32, u32),
    speaker: Option<String>,
    events_waited: Vec<(u32, String)>,
    waited_dialogues: Vec<(u32, String)>,
    camera: Option<String>,
    faded: bool,
    locked: bool,
}

impl Story {
    fn node_key(&self, node: u32) -> (String, String) {
        let d = self.p.dialogues.iter().position(|d| d.nodes.contains(&node)).unwrap_or(0);
        (self.name(Space::Dialogue, d as u16).into(), self.p.node_names[node as usize].clone())
    }

    fn save_line(&self, e: Entry) -> SavedLine {
        SavedLine {
            token: e.token,
            actor: e.actor.map(|a| self.name(Space::Actor, a).into()),
            line: self.name(Space::Line, e.line).into(),
            voice: e.voice.map(|v| self.name(Space::Sound, v).into()),
            priority: e.priority,
            steps: e.steps,
        }
    }

    /// Snapshot between two steps.
    pub fn save(&self) -> SaveState {
        let own = |s: Space, i: usize| self.name(s, i as u16).to_owned();
        let choice_key = |c: usize| {
            let node = self.p.nodes.iter().position(|n| n.choices.contains(&(c as u32))).unwrap_or(0);
            let (d, n) = self.node_key(node as u32);
            (d, n, self.name(Space::Line, self.p.choices[c].line).to_owned())
        };
        SaveState {
            version: SAVE_VERSION,
            now: self.now,
            flags: self.flags.iter().enumerate().map(|(i, v)| (own(Space::Flag, i), *v)).collect(),
            items: self.items.iter().enumerate().map(|(i, v)| (own(Space::Item, i), *v)).collect(),
            texts: self.texts.iter().enumerate().map(|(i, v)| (own(Space::Text, i), v.clone())).collect(),
            used_nodes: (0..self.used_nodes.len())
                .filter(|&i| self.used_nodes[i])
                .map(|i| self.node_key(i as u32))
                .collect(),
            used_choices: (0..self.used_choices.len()).filter(|&i| self.used_choices[i]).map(choice_key).collect(),
            triggers: self
                .trig
                .iter()
                .enumerate()
                .map(|(i, t)| SavedTrigger {
                    id: own(Space::Trigger, i),
                    enabled: t.enabled,
                    used: t.used,
                    inside: t.inside,
                    cooldown: t.ready_at.saturating_sub(self.now),
                    timer: (t.due != u64::MAX).then(|| t.due.saturating_sub(self.now)),
                })
                .collect(),
            interactables: self
                .inter
                .iter()
                .enumerate()
                .map(|(i, s)| (own(Space::Interactable, i), s.enabled, s.used))
                .collect(),
            dialogues: self
                .dialogues
                .iter()
                .map(|r| {
                    let (dialogue, node) = self.node_key(r.node);
                    let content = fingerprint(&self.p.nodes[r.node as usize].src);
                    SavedDialogue { dialogue, node, content, phase: r.phase }
                })
                .collect(),
            sequence: self.sequence.map(|s| SavedSequence {
                id: self.name(Space::Sequence, s).into(),
                content: fingerprint(&self.p.sequences[usize::from(s)].src),
                tracks: self.tracks.iter().map(|t| (t.pc, t.wait)).collect(),
                skipping: self.skipping,
            }),
            pending: self.pending.iter().map(|&s| self.name(Space::Sequence, s).into()).collect(),
            subtitle: self.subs.current.map(|e| self.save_line(e)),
            queued: self.subs.waiting.iter().map(|&e| self.save_line(e)).collect(),
            subtitle_clock: (self.subs.page, self.subs.left, self.subs.spent, self.gap, self.subs.next_token),
            speaker: self.speaker.map(|a| self.name(Space::Actor, a).into()),
            events_waited: self
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(i, t)| match t.wait {
                    Wait::Event(e) => Some((i as u32, self.name(Space::Event, e).into())),
                    _ => None,
                })
                .collect(),
            waited_dialogues: self
                .tracks
                .iter()
                .enumerate()
                .filter_map(|(i, t)| match t.wait {
                    Wait::Dialogue(d) => Some((i as u32, self.name(Space::Dialogue, d).into())),
                    _ => None,
                })
                .collect(),
            camera: self.camera.map(|c| self.name(Space::Camera, c).into()),
            faded: self.faded,
            locked: self.locked,
        }
    }

    /// Restores a snapshot, then emits what the screen should show. Unknown names are errors and
    /// leave the story unchanged, unless the data lists them in `renamed` or `removed`. Names new
    /// in the data keep their defaults.
    pub fn load(&mut self, s: &SaveState) -> Result<(), StoryErrors> {
        if s.version != SAVE_VERSION {
            return Err(StoryErrors(vec![AngineError::new(
                error::STORY_SAVE_VERSION,
                "save",
                format!("version {}", s.version),
                format!("version {SAVE_VERSION}"),
            )]));
        }
        let mut next = Story::new(self.p.clone(), self.warnings.clone());
        next.lang = self.lang;
        next.apply(s)?;
        // Keep the caller's queue: subscribers stay valid.
        std::mem::swap(&mut next.events, &mut self.events);
        *self = next;
        self.restore_screen();
        Ok(())
    }

    fn apply(&mut self, s: &SaveState) -> Result<(), StoryErrors> {
        let p = self.p.clone();
        let mut bad: Vec<AngineError> = Vec::new();
        let miss = |bad: &mut Vec<AngineError>, what: String| {
            bad.push(AngineError::new(
                error::STORY_SAVE_MISMATCH,
                "save",
                what,
                "names in the story, `renamed` or `removed`",
            ));
        };
        // None when the name was removed on purpose or is an error.
        let find = |bad: &mut Vec<AngineError>, space: Space, name: &str| -> Option<u16> {
            let name = p.renamed.iter().find(|r| r.0 == name).map_or(name, |r| r.1.as_str());
            let id = p.find(space, name);
            if id.is_none() && !p.removed.iter().any(|r| r == name) {
                miss(bad, format!("unknown {space:?} `{name}`"));
            }
            id
        };
        let node_of = |bad: &mut Vec<AngineError>, d: u16, node: &str| -> Option<u32> {
            let found = p.dialogues[usize::from(d)].nodes.clone().find(|&i| p.node_names[i as usize] == node);
            if found.is_none() && !p.removed.iter().any(|r| r == node) {
                miss(bad, format!("unknown node `{node}`"));
            }
            found
        };
        self.now = s.now;
        for (n, v) in &s.flags {
            if let Some(i) = find(&mut bad, Space::Flag, n) {
                self.flags[usize::from(i)] = *v;
            }
        }
        for (n, v) in &s.items {
            if let Some(i) = find(&mut bad, Space::Item, n) {
                self.items[usize::from(i)] = *v;
            }
        }
        for (n, v) in &s.texts {
            if let Some(i) = find(&mut bad, Space::Text, n) {
                self.set_text(i, v);
            }
        }
        for (d, n) in &s.used_nodes {
            if let Some(d) = find(&mut bad, Space::Dialogue, d)
                && let Some(i) = node_of(&mut bad, d, n)
            {
                self.used_nodes[i as usize] = true;
            }
        }
        for (d, n, c) in &s.used_choices {
            if let Some(d) = find(&mut bad, Space::Dialogue, d)
                && let Some(i) = node_of(&mut bad, d, n)
                && let Some(line) = find(&mut bad, Space::Line, c)
            {
                match p.nodes[i as usize].choices.clone().find(|&k| p.choices[k as usize].line == line) {
                    Some(k) => self.used_choices[k as usize] = true,
                    None => miss(&mut bad, format!("choice `{c}` not in node `{n}`")),
                }
            }
        }
        for t in &s.triggers {
            if let Some(i) = find(&mut bad, Space::Trigger, &t.id) {
                self.trig[usize::from(i)] = super::run::TrigState {
                    enabled: t.enabled,
                    used: t.used,
                    inside: t.inside,
                    ready_at: s.now + t.cooldown,
                    due: t.timer.map_or(u64::MAX, |d| s.now + d),
                };
            }
        }
        for (n, enabled, used) in &s.interactables {
            if let Some(i) = find(&mut bad, Space::Interactable, n) {
                self.inter[usize::from(i)] = super::run::InterState { enabled: *enabled, used: *used };
            }
        }
        for r in &s.dialogues {
            if let Some(d) = find(&mut bad, Space::Dialogue, &r.dialogue)
                && let Some(node) = node_of(&mut bad, d, &r.node)
            {
                if !same_content(&p.nodes[node as usize].src, r.content, &p.renamed) {
                    miss(&mut bad, format!("dialogue `{}` node `{}` was edited", r.dialogue, r.node));
                }
                self.dialogues.push(Running { dialogue: d, node, phase: r.phase });
            }
        }
        if let Some(q) = &s.sequence
            && let Some(id) = find(&mut bad, Space::Sequence, &q.id)
        {
            let seq = &p.sequences[usize::from(id)];
            // The bounds check guards against a corrupt save.
            if !same_content(&seq.src, q.content, &p.renamed)
                || q.tracks.len() != seq.tracks.len()
                || q.tracks.iter().zip(&seq.tracks).any(|(t, steps)| t.0 as usize > steps.len())
            {
                miss(&mut bad, format!("sequence `{}` was edited", q.id));
            } else {
                self.sequence = Some(id);
                self.skipping = q.skipping;
                self.tracks.extend(q.tracks.iter().map(|&(pc, wait)| Track { pc, wait }));
                // Ids inside waits are re-resolved by name.
                for (t, n) in &s.events_waited {
                    if let (Some(e), Some(track)) = (find(&mut bad, Space::Event, n), self.tracks.get_mut(*t as usize))
                    {
                        track.wait = Wait::Event(e);
                    }
                }
                for (t, n) in &s.waited_dialogues {
                    if let (Some(d), Some(track)) =
                        (find(&mut bad, Space::Dialogue, n), self.tracks.get_mut(*t as usize))
                    {
                        track.wait = Wait::Dialogue(d);
                    }
                }
            }
        }
        for n in &s.pending {
            if let Some(i) = find(&mut bad, Space::Sequence, n) {
                self.pending.push_back(i);
            }
        }
        let line = |bad: &mut Vec<AngineError>, l: &SavedLine| -> Option<Entry> {
            Some(Entry {
                token: l.token,
                actor: l.actor.as_ref().and_then(|a| find(bad, Space::Actor, a)),
                line: find(bad, Space::Line, &l.line)?,
                voice: l.voice.as_ref().and_then(|v| find(bad, Space::Sound, v)),
                priority: l.priority,
                steps: l.steps,
            })
        };
        let current = s.subtitle.as_ref().and_then(|l| line(&mut bad, l));
        let queued: Vec<Entry> = s.queued.iter().filter_map(|l| line(&mut bad, l)).collect();
        self.subs.waiting.extend(queued.into_iter().take(p.config.subtitle_queue as usize));
        let (page, left, spent, gap, token) = s.subtitle_clock;
        (self.subs.next_token, self.gap) = (token, gap);
        (self.subs.page, self.subs.left, self.subs.spent) = (page, left, spent);
        if let Some(e) = current {
            self.layout(e.line);
            self.subs.current = Some(e);
        }
        self.speaker = s.speaker.as_ref().and_then(|a| find(&mut bad, Space::Actor, a));
        self.camera = s.camera.as_ref().and_then(|c| find(&mut bad, Space::Camera, c));
        (self.faded, self.locked) = (s.faded, s.locked);
        self.prime = true;
        self.latch = true;
        self.refresh_timers();
        if bad.is_empty() { Ok(()) } else { Err(StoryErrors(bad)) }
    }

    fn restore_screen(&mut self) {
        if let Some(c) = self.camera {
            self.events.push(StoryEvent::Camera(c));
        }
        if self.faded {
            self.events.push(StoryEvent::Fade { out: true, seconds: 0.0 });
        }
        if self.locked {
            self.events.push(StoryEvent::Control { locked: true });
        }
        if let Some(e) = self.subs.current.filter(|_| self.subs.left > 0) {
            let page = self.subs.page as u16;
            self.events.push(StoryEvent::Subtitle { actor: e.actor, line: e.line, page, show_name: e.actor.is_some() });
        }
        if self.dialogues.last().is_some_and(|r| matches!(r.phase, Phase::Choosing(_))) {
            self.open_choices();
        }
    }
}
