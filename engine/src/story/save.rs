//! Versioned save state. Everything is stored by name, so changed story data is detected.
//! Writing it to disk is not done here.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::load::Space;
use super::run::{Phase, Running, Story, StoryEvent, Track, Wait};
use super::subtitle::Entry;
use crate::core::error::{self, EngineError, Errors};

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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedTrigger {
    id: Arc<str>,
    enabled: bool,
    used: bool,
    inside: bool,
    cooldown: u64,
    timer: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedLine {
    token: u32,
    actor: Option<Arc<str>>,
    line: Arc<str>,
    voice: Option<Arc<str>>,
    priority: u8,
    steps: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedDialogue {
    dialogue: Arc<str>,
    node: Arc<str>,
    /// Content of the node; an edited node is refused.
    content: u64,
    phase: Phase,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedSequence {
    id: Arc<str>,
    /// Content of the timeline; an edited sequence is refused.
    content: u64,
    tracks: Vec<(u32, Wait)>,
    skipping: bool,
}

/// Snapshot of one session. Serialize it with any serde format.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SaveState {
    pub version: u32,
    now: u64,
    flags: Vec<(Arc<str>, i32)>,
    items: Vec<(Arc<str>, bool)>,
    texts: Vec<(Arc<str>, String)>,
    used_nodes: Vec<(Arc<str>, Arc<str>)>,
    used_choices: Vec<(Arc<str>, Arc<str>, Arc<str>)>,
    triggers: Vec<SavedTrigger>,
    interactables: Vec<(Arc<str>, bool, bool)>,
    dialogues: Vec<SavedDialogue>,
    sequence: Option<SavedSequence>,
    /// The memory of its tracks while no sequence runs, always empty.
    #[serde(skip)]
    no_tracks: Vec<(u32, Wait)>,
    pending: Vec<Arc<str>>,
    subtitle: Option<SavedLine>,
    queued: Vec<SavedLine>,
    /// (page, steps left, steps spent, gap, next token)
    subtitle_clock: (u32, u32, u32, u32, u32),
    speaker: Option<Arc<str>>,
    events_waited: Vec<(u32, Arc<str>)>,
    waited_dialogues: Vec<(u32, Arc<str>)>,
    camera: Option<Arc<str>>,
    faded: bool,
    locked: bool,
}

fn make_room<T>(list: &mut Vec<T>, room: usize) {
    list.reserve(room.saturating_sub(list.len()));
}

/// Overwrites `out` with one entry per item, keeping the entries (and their buffers) it already has.
fn fill<T: Default, I>(out: &mut Vec<T>, items: impl Iterator<Item = I>, mut write: impl FnMut(&mut T, I)) {
    let mut n = 0;
    for item in items {
        if n == out.len() {
            out.push(T::default());
        }
        write(&mut out[n], item);
        n += 1;
    }
    out.truncate(n);
}

impl Story {
    /// The name, shared: a save copies no text.
    fn key(&self, space: Space, id: u16) -> Arc<str> {
        self.p.names[space as usize].get(usize::from(id)).cloned().unwrap_or_default()
    }

    fn node_key(&self, node: u32) -> (Arc<str>, Arc<str>) {
        let d = self.p.dialogues.iter().position(|d| d.nodes.contains(&node)).unwrap_or(0);
        (self.key(Space::Dialogue, d as u16), self.p.node_names[node as usize].clone())
    }

    fn save_line(&self, to: &mut SavedLine, e: Entry) {
        to.token = e.token;
        to.actor = e.actor.map(|a| self.key(Space::Actor, a));
        to.line = self.key(Space::Line, e.line);
        to.voice = e.voice.map(|v| self.key(Space::Sound, v));
        to.priority = e.priority;
        to.steps = e.steps;
    }

    /// Snapshot between two steps. Allocates; on the frame thread use `save_into`.
    pub fn save(&self) -> SaveState {
        let mut out = SaveState::default();
        self.save_into(&mut out);
        out
    }

    /// `save` into an existing snapshot. The first one makes room for all there can be, so another into the same
    /// allocates nothing.
    pub fn save_into(&self, out: &mut SaveState) {
        let own = |to: &mut Arc<str>, s: Space, i: usize| *to = self.key(s, i as u16);
        out.version = SAVE_VERSION;
        out.now = self.now;
        let tracks = self.tracks.capacity();
        make_room(&mut out.used_nodes, self.used_nodes.len());
        make_room(&mut out.used_choices, self.used_choices.len());
        make_room(&mut out.dialogues, self.dialogues.capacity());
        make_room(&mut out.pending, self.pending.capacity());
        make_room(&mut out.queued, self.subs.waiting.capacity());
        make_room(&mut out.events_waited, tracks);
        make_room(&mut out.waited_dialogues, tracks);
        let mut kept =
            out.sequence.as_mut().map_or(std::mem::take(&mut out.no_tracks), |s| std::mem::take(&mut s.tracks));
        kept.clear();
        make_room(&mut kept, tracks);
        fill(&mut out.flags, self.flags.iter().enumerate(), |to, (i, v)| {
            own(&mut to.0, Space::Flag, i);
            to.1 = *v;
        });
        fill(&mut out.items, self.items.iter().enumerate(), |to, (i, v)| {
            own(&mut to.0, Space::Item, i);
            to.1 = *v;
        });
        fill(&mut out.texts, self.texts.iter().enumerate(), |to, (i, v)| {
            own(&mut to.0, Space::Text, i);
            to.1.clone_from(v);
        });
        let used = (0..self.used_nodes.len()).filter(|&i| self.used_nodes[i]);
        fill(&mut out.used_nodes, used, |to, i| {
            let (d, n) = self.node_key(i as u32);
            to.0 = d;
            to.1 = n;
        });
        let used = (0..self.used_choices.len()).filter(|&i| self.used_choices[i]);
        fill(&mut out.used_choices, used, |to, c| {
            let node = self.p.nodes.iter().position(|n| n.choices.contains(&(c as u32))).unwrap_or(0);
            let (d, n) = self.node_key(node as u32);
            to.0 = d;
            to.1 = n;
            to.2 = self.key(Space::Line, self.p.choices[c].line);
        });
        fill(&mut out.triggers, self.trig.iter().enumerate(), |to, (i, t)| {
            own(&mut to.id, Space::Trigger, i);
            (to.enabled, to.used, to.inside) = (t.enabled, t.used, t.inside);
            to.cooldown = t.ready_at.saturating_sub(self.now);
            to.timer = (t.due != u64::MAX).then(|| t.due.saturating_sub(self.now));
        });
        fill(&mut out.interactables, self.inter.iter().enumerate(), |to, (i, s)| {
            own(&mut to.0, Space::Interactable, i);
            (to.1, to.2) = (s.enabled, s.used);
        });
        fill(&mut out.dialogues, self.dialogues.iter(), |to, r| {
            let (d, n) = self.node_key(r.node);
            to.dialogue = d;
            to.node = n;
            to.content = fingerprint(&self.p.nodes[r.node as usize].src);
            to.phase = r.phase;
        });
        match self.sequence {
            Some(s) => {
                let to = out.sequence.get_or_insert_default();
                to.id = self.key(Space::Sequence, s);
                to.content = fingerprint(&self.p.sequences[usize::from(s)].src);
                kept.extend(self.tracks.iter().map(|t| (t.pc, t.wait)));
                to.tracks = kept;
                to.skipping = self.skipping;
            }
            None => (out.sequence, out.no_tracks) = (None, kept),
        }
        fill(&mut out.pending, self.pending.iter(), |to, &s| *to = self.key(Space::Sequence, s));
        match self.subs.current {
            Some(e) => self.save_line(out.subtitle.get_or_insert_default(), e),
            None => out.subtitle = None,
        }
        fill(&mut out.queued, self.subs.waiting.iter(), |to, &e| self.save_line(to, e));
        out.subtitle_clock = (self.subs.page, self.subs.left, self.subs.spent, self.gap, self.subs.next_token);
        out.speaker = self.speaker.map(|a| self.key(Space::Actor, a));
        let waits = self.tracks.iter().enumerate().filter_map(|(i, t)| match t.wait {
            Wait::Event(e) => Some((i, e)),
            _ => None,
        });
        fill(&mut out.events_waited, waits, |to, (i, e)| {
            to.0 = i as u32;
            to.1 = self.key(Space::Event, e);
        });
        let waits = self.tracks.iter().enumerate().filter_map(|(i, t)| match t.wait {
            Wait::Dialogue(d) => Some((i, d)),
            _ => None,
        });
        fill(&mut out.waited_dialogues, waits, |to, (i, d)| {
            to.0 = i as u32;
            to.1 = self.key(Space::Dialogue, d);
        });
        out.camera = self.camera.map(|c| self.key(Space::Camera, c));
        out.faded = self.faded;
        out.locked = self.locked;
    }

    /// Restores a snapshot, then emits what the screen should show. Unknown names are errors and
    /// leave the story unchanged, unless the data lists them in `renamed` or `removed`. Names new
    /// in the data keep their defaults.
    pub fn restore(&mut self, s: &SaveState) -> Result<(), Errors> {
        if s.version != SAVE_VERSION {
            return Err(Errors(vec![EngineError::new(
                error::STORY_SAVE_VERSION,
                "save",
                format!("version {}", s.version),
                format!("version {SAVE_VERSION}"),
            )]));
        }
        if s.now > i64::MAX as u64
            || s.triggers.iter().any(|t| t.cooldown > i64::MAX as u64 || t.timer.is_some_and(|d| d > i64::MAX as u64))
        {
            return Err(Errors(vec![EngineError::new(
                error::STORY_SAVE_MISMATCH,
                "save",
                "now, cooldown, timer",
                "valid step counters",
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

    fn apply(&mut self, s: &SaveState) -> Result<(), Errors> {
        let p = self.p.clone();
        let mut bad: Vec<EngineError> = Vec::new();
        let miss = |bad: &mut Vec<EngineError>, what: String| {
            bad.push(EngineError::new(
                error::STORY_SAVE_MISMATCH,
                "save",
                what,
                "names in the story, `renamed` or `removed`",
            ));
        };
        // None when the name was removed on purpose or is an error.
        let find = |bad: &mut Vec<EngineError>, space: Space, name: &str| -> Option<u16> {
            let name = p.renamed.iter().find(|r| r.0 == name).map_or(name, |r| r.1.as_str());
            let id = p.find(space, name);
            if id.is_none() && !p.removed.iter().any(|r| r == name) {
                miss(bad, format!("unknown {space:?} `{name}`"));
            }
            id
        };
        let node_of = |bad: &mut Vec<EngineError>, d: u16, node: &str| -> Option<u32> {
            let found = p.dialogues[usize::from(d)].nodes.clone().find(|&i| *p.node_names[i as usize] == *node);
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
        let line = |bad: &mut Vec<EngineError>, l: &SavedLine| -> Option<Entry> {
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
        if bad.is_empty() { Ok(()) } else { Err(Errors(bad)) }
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
