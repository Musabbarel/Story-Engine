//! Parse, resolve names to ids and validate. Every problem is collected, not only the first.

use std::fmt;
use std::fs;
use std::path::Path;

use super::data::*;
use crate::core::error::{self, AngineError, ErrorInfo};

/// Name spaces. Ids are dense indexes inside one space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Flag,
    Text,
    Item,
    Actor,
    Sound,
    Camera,
    Anim,
    Point,
    Event,
    Dialogue,
    Trigger,
    Interactable,
    Sequence,
    Line,
    Checkpoint,
}
const SPACES: usize = 15;

/// All problems found by one load (or save restore).
pub struct StoryErrors(pub Vec<AngineError>);

impl fmt::Display for StoryErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for e in &self.0 {
            writeln!(f, "{e}")?;
        }
        write!(f, "{} story error(s)", self.0.len())
    }
}
impl fmt::Debug for StoryErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl std::error::Error for StoryErrors {}

/// Range into `Program::actions`.
pub(crate) type Acts = (u32, u32);

pub(crate) struct Node {
    /// Source content by name, for the save fingerprint.
    pub src: String,
    pub speaker: Option<u16>,
    pub line: Option<u16>,
    pub voice: Option<u16>,
    pub duration: f32,
    pub once: bool,
    pub acts: Acts,
    pub branches: Vec<(Cond, u32)>,
    pub next: Option<u32>,
    pub choices: std::ops::Range<u32>,
    /// (seconds, choice index)
    pub timeout: Option<(f32, u32)>,
}

pub(crate) struct Choice {
    pub line: u16,
    pub when: Option<Cond>,
    pub disabled: Option<u16>,
    pub once: bool,
    pub acts: Acts,
    pub next: Option<u32>,
}

pub(crate) struct Dialogue {
    pub on_interrupt: OnInterrupt,
    pub priority: u8,
    /// Global node index range; the first node is the entry.
    pub nodes: std::ops::Range<u32>,
}

#[derive(Clone, Copy)]
pub(crate) enum TrigOn {
    Enter(Shape),
    Exit(Shape),
    Flag(u16),
    Timer(u64),
    Event(u16),
}

pub(crate) struct Trigger {
    pub on: TrigOn,
    pub when: Option<Cond>,
    pub acts: Acts,
    pub repeat: Option<u64>,
    pub enabled: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum UseKind {
    Press,
    Hold(u32),
    Inspect(u16),
}

pub(crate) struct Interactable {
    pub prompt: u16,
    pub distance: f32,
    pub kind: UseKind,
    pub when: Option<Cond>,
    pub disabled: Option<u16>,
    pub acts: Acts,
    pub once: bool,
    pub enabled: bool,
}

pub(crate) struct Sequence {
    pub src: String,
    pub skippable: bool,
    pub tracks: Vec<Vec<Step>>,
}

/// Immutable compiled story.
#[derive(Default)]
pub(crate) struct Program {
    pub config: StoryConfig,
    pub names: [Vec<String>; SPACES],
    /// (is_int, default)
    pub flags: Vec<(bool, i32)>,
    pub items: Vec<(u16, bool)>,
    pub actor_names: Vec<u16>,
    pub sounds: Vec<f32>,
    pub actions: Vec<Action>,
    pub dialogues: Vec<Dialogue>,
    pub nodes: Vec<Node>,
    pub node_names: Vec<String>,
    pub choices: Vec<Choice>,
    pub triggers: Vec<Trigger>,
    pub interactables: Vec<Interactable>,
    pub sequences: Vec<Sequence>,
    pub renamed: Vec<(String, String)>,
    pub removed: Vec<String>,
    /// (code, text per line id)
    pub langs: Vec<(String, Vec<Option<String>>)>,
    pub fallback: usize,
}

impl Program {
    pub fn find(&self, s: Space, name: &str) -> Option<u16> {
        self.names[s as usize].iter().position(|n| n == name).map(|i| i as u16)
    }
}

/// Edit distance over characters, for "did you mean".
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = (diag + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[b.len()]
}

fn suggest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> String {
    let limit = (name.chars().count() / 3).max(2);
    match known.map(|k| (distance(name, k), k)).min() {
        Some((d, k)) if d <= limit => format!("did you mean `{k}`?"),
        _ => "a declared name".into(),
    }
}

pub(crate) fn steps(seconds: f32) -> u32 {
    (seconds * crate::core::step::STEP_HZ as f32).round().max(0.0) as u32
}

struct Loader {
    p: Program,
    errors: Vec<AngineError>,
    /// "file: entry" of what is being compiled.
    at: String,
    /// Where each line key was first used.
    line_use: Vec<String>,
}

impl Loader {
    fn err(&mut self, info: &'static ErrorInfo, measured: impl Into<String>, limit: impl Into<String>) {
        self.errors.push(AngineError::new(info, self.at.clone(), measured, limit));
    }

    fn declare(&mut self, s: Space, name: &str) -> u16 {
        if self.p.find(s, name).is_some() {
            self.err(error::STORY_DUPLICATE_ID, format!("{s:?} `{name}` again"), "each id once");
        }
        let list = &mut self.p.names[s as usize];
        list.push(name.to_owned());
        (list.len() - 1) as u16
    }

    fn intern(&mut self, s: Space, name: &str) -> u16 {
        if let Some(i) = self.p.find(s, name) {
            return i;
        }
        if s == Space::Line {
            self.line_use.push(self.at.clone());
        }
        self.p.names[s as usize].push(name.to_owned());
        (self.p.names[s as usize].len() - 1) as u16
    }

    fn get(&mut self, s: Space, name: Name) -> u16 {
        if let Some(i) = self.p.find(s, name.0) {
            return i;
        }
        let hint = suggest(name.0, self.p.names[s as usize].iter().map(String::as_str));
        let code = if s == Space::Flag { error::STORY_UNKNOWN_FLAG } else { error::STORY_UNKNOWN_NAME };
        self.err(code, format!("unknown {s:?} `{}`", name.0), hint);
        0
    }

    fn line(&mut self, name: Name) -> u16 {
        self.intern(Space::Line, name.0)
    }

    fn flag(&mut self, name: Name, int: bool) -> u16 {
        let i = self.get(Space::Flag, name);
        if self.p.flags.get(i as usize).is_some_and(|f| f.0 != int) && self.p.find(Space::Flag, name.0).is_some() {
            let (got, want) = if int { ("a Bool", "an Int flag") } else { ("an Int", "a Bool flag") };
            self.err(error::STORY_FLAG_TYPE, format!("`{}` is {got} flag", name.0), format!("{want} here"));
        }
        i
    }

    fn seconds(&mut self, v: f32, what: &str) -> f32 {
        if !(v.is_finite() && (0.0..=86_400.0).contains(&v)) {
            self.err(error::STORY_BAD_VALUE, format!("{what} {v}"), "seconds in 0..=86400");
            return 0.0;
        }
        v
    }

    fn cond(&mut self, c: &Cond<Name>) -> Cond {
        match c {
            Cond::Flag(n) => Cond::Flag(self.flag(*n, false)),
            Cond::Is(n, op, v) => Cond::Is(self.flag(*n, true), *op, *v),
            Cond::HasItem(n) => Cond::HasItem(self.get(Space::Item, *n)),
            Cond::Not(c) => Cond::Not(Box::new(self.cond(c))),
            Cond::All(l) => Cond::All(l.iter().map(|c| self.cond(c)).collect()),
            Cond::Any(l) => Cond::Any(l.iter().map(|c| self.cond(c)).collect()),
        }
    }

    fn action(&mut self, a: Action<Name>) -> Action {
        use Action as A;
        match a {
            A::Set(n, v) => A::Set(self.flag(n, false), v),
            A::SetInt(n, v) => A::SetInt(self.flag(n, true), v),
            A::Add(n, v) => A::Add(self.flag(n, true), v),
            A::StartDialogue(n) => A::StartDialogue(self.get(Space::Dialogue, n)),
            A::StartSequence(n) => A::StartSequence(self.get(Space::Sequence, n)),
            A::StopSequence(n) => A::StopSequence(self.get(Space::Sequence, n)),
            A::PlaySound(n) => A::PlaySound(self.get(Space::Sound, n)),
            A::Bark(who, l) => A::Bark(self.get(Space::Actor, who), self.line(l)),
            A::GiveItem(n) => A::GiveItem(self.get(Space::Item, n)),
            A::TakeItem(n) => A::TakeItem(self.get(Space::Item, n)),
            A::Enable(n) => A::Enable(self.target(n)),
            A::Disable(n) => A::Disable(self.target(n)),
            A::Emit(n) => A::Emit(self.get(Space::Event, n)),
            A::Checkpoint(n) => A::Checkpoint(self.intern(Space::Checkpoint, n.0)),
        }
    }

    /// Enable/Disable targets: trigger ids first, then interactables offset by the trigger count.
    fn target(&mut self, n: Name) -> u16 {
        if let Some(i) = self.p.find(Space::Trigger, n.0) {
            return i;
        }
        if let Some(i) = self.p.find(Space::Interactable, n.0) {
            return self.p.names[Space::Trigger as usize].len() as u16 + i;
        }
        let all = self.p.names[Space::Trigger as usize].iter().chain(&self.p.names[Space::Interactable as usize]);
        let hint = suggest(n.0, all.map(String::as_str));
        self.err(error::STORY_UNKNOWN_NAME, format!("unknown trigger or interactable `{}`", n.0), hint);
        0
    }

    fn actions(&mut self, list: &[Action<Name>]) -> Acts {
        let start = self.p.actions.len() as u32;
        for a in list {
            let a = self.action(*a);
            self.p.actions.push(a);
        }
        (start, self.p.actions.len() as u32)
    }

    fn step(&mut self, s: &Step<Name>) -> Step {
        use Step as S;
        match s {
            S::Wait(t) => S::Wait(self.seconds(*t, "Wait")),
            S::Say(who, l) => S::Say(self.get(Space::Actor, *who), self.line(*l)),
            S::Camera(n) => S::Camera(self.get(Space::Camera, *n)),
            S::Anim(who, a) => S::Anim(self.get(Space::Actor, *who), self.get(Space::Anim, *a)),
            S::Move(who, to, t) => {
                S::Move(self.get(Space::Actor, *who), self.get(Space::Point, *to), self.seconds(*t, "Move"))
            }
            S::Sound(n) => S::Sound(self.get(Space::Sound, *n)),
            S::FadeOut(t) => S::FadeOut(self.seconds(*t, "FadeOut")),
            S::FadeIn(t) => S::FadeIn(self.seconds(*t, "FadeIn")),
            S::WaitFor(c) => S::WaitFor(self.cond(c)),
            S::WaitEvent(n) => S::WaitEvent(self.get(Space::Event, *n)),
            S::WaitDialogue(n) => S::WaitDialogue(self.get(Space::Dialogue, *n)),
            S::Lock => S::Lock,
            S::Unlock => S::Unlock,
            S::Do(l) => S::Do(l.iter().map(|a| self.action(*a)).collect()),
        }
    }

    fn dialogue(&mut self, file: &str, d: &DialogueDecl) {
        let base = self.p.nodes.len() as u32;
        let ids: Vec<&str> = d.nodes.iter().map(|n| n.id.0).collect();
        let dlg = format!("{file}: dialogue `{}`", d.id.0);
        self.at.clone_from(&dlg);
        if d.nodes.is_empty() {
            self.err(error::STORY_NO_EXIT, "no nodes", "at least one node");
        }
        let mut succ: Vec<Vec<Option<usize>>> = Vec::new();
        for (i, n) in d.nodes.iter().enumerate() {
            self.at = format!("{dlg} node `{}`", n.id.0);
            if ids[..i].contains(&n.id.0) {
                self.err(error::STORY_DUPLICATE_ID, format!("node `{}` again", n.id.0), "each id once");
            }
            let mut out = Vec::new();
            let mut link = |l: &mut Self, to: Name| -> u32 {
                match ids.iter().position(|x| *x == to.0) {
                    Some(k) => {
                        out.push(Some(k));
                        base + k as u32
                    }
                    None => {
                        let hint = suggest(to.0, ids.iter().copied());
                        l.err(error::STORY_UNKNOWN_NODE, format!("unknown node `{}`", to.0), hint);
                        // Treat as an exit so one typo does not also report no_exit.
                        out.push(None);
                        base
                    }
                }
            };
            let branches: Vec<(Cond, u32)> =
                n.branches.iter().map(|b| (self.cond(&b.when), link(self, b.next))).collect();
            let next = n.next.map(|t| link(self, t));
            let first_choice = self.p.choices.len() as u32;
            let mut ends = n.choices.is_empty() && n.next.is_none();
            for c in &n.choices {
                let acts = self.actions(&c.r#do);
                let choice = Choice {
                    line: self.line(c.line),
                    when: c.when.as_ref().map(|c| self.cond(c)),
                    disabled: c.disabled.map(|l| self.line(l)),
                    once: c.once,
                    acts,
                    next: c.next.map(|t| link(self, t)),
                };
                ends |= c.next.is_none();
                self.p.choices.push(choice);
            }
            if ends {
                out.push(None);
            }
            succ.push(out);

            if !n.choices.is_empty() {
                if n.next.is_some() || !n.branches.is_empty() || n.once {
                    self.err(error::STORY_BAD_VALUE, "choices with next, branches or once", "choices only");
                }
                if n.choices.iter().all(|c| c.when.is_some() || c.once) {
                    self.err(
                        error::STORY_CHOICES_MAY_BE_EMPTY,
                        "every choice has `when` or `once`",
                        "one choice without both",
                    );
                }
            }
            let timeout = n.timeout.as_ref().and_then(|t| {
                let secs = self.seconds(t.seconds, "timeout");
                let k = n.choices.iter().position(|c| c.line.0 == t.choice.0);
                match k {
                    Some(k) if n.choices[k].when.is_none() && !n.choices[k].once => {
                        Some((secs, first_choice + k as u32))
                    }
                    _ => {
                        let hint = suggest(t.choice.0, n.choices.iter().map(|c| c.line.0));
                        let limit = if k.is_some() { "a choice without `when` and `once`".into() } else { hint };
                        self.err(error::STORY_BAD_VALUE, format!("timeout choice `{}`", t.choice.0), limit);
                        None
                    }
                }
            });
            if n.line.is_none() && (n.speaker.is_some() || n.voice.is_some() || n.duration.is_some()) {
                self.err(error::STORY_BAD_VALUE, "speaker, voice or duration without line", "add `line`");
            }
            let node = Node {
                src: format!("{n:?}"),
                speaker: n.speaker.map(|s| self.get(Space::Actor, s)),
                line: n.line.map(|l| self.line(l)),
                voice: n.voice.map(|s| self.get(Space::Sound, s)),
                duration: self.seconds(n.duration.unwrap_or(0.0), "duration"),
                once: n.once,
                acts: self.actions(&n.r#do),
                branches,
                next,
                choices: first_choice..self.p.choices.len() as u32,
                timeout,
            };
            self.p.nodes.push(node);
            self.p.node_names.push(n.id.0.to_owned());
        }
        self.graph(&dlg, &ids, &succ);
        self.p.dialogues.push(Dialogue {
            on_interrupt: d.on_interrupt,
            priority: d.priority,
            nodes: base..self.p.nodes.len() as u32,
        });
    }

    fn graph(&mut self, dlg: &str, ids: &[&str], succ: &[Vec<Option<usize>>]) {
        if ids.is_empty() {
            return;
        }
        let mut reach = vec![false; ids.len()];
        let mut todo = vec![0];
        while let Some(i) = todo.pop() {
            if !std::mem::replace(&mut reach[i], true) {
                todo.extend(succ[i].iter().flatten().copied());
            }
        }
        let mut exits = vec![false; ids.len()];
        loop {
            let mut changed = false;
            for i in 0..ids.len() {
                if !exits[i] && succ[i].iter().any(|s| s.is_none_or(|k| exits[k])) {
                    exits[i] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for i in 0..ids.len() {
            self.at = format!("{dlg} node `{}`", ids[i]);
            if !reach[i] {
                self.err(error::STORY_UNREACHABLE_NODE, "no path from the first node", "link to it or delete it");
            } else if !exits[i] {
                self.err(error::STORY_NO_EXIT, "every path loops forever", "a path to a node without `next`");
            }
        }
    }

    fn compile(&mut self, files: &[(String, StoryFile)]) {
        // Pass 1: declare every id so files may refer to each other in any order.
        let mut config_seen = false;
        for (file, f) in files {
            self.at.clone_from(file);
            if let Some(c) = &f.config {
                if config_seen {
                    self.err(error::STORY_DUPLICATE_ID, "second `config`", "one config in all files");
                }
                config_seen = true;
                self.p.config = c.clone();
            }
            for d in &f.flags {
                let (n, flag) = match *d {
                    FlagDecl::Bool(n, v) => (n, (false, i32::from(v))),
                    FlagDecl::Int(n, v) => (n, (true, v)),
                };
                self.declare(Space::Flag, n.0);
                self.p.flags.push(flag);
            }
            for n in &f.texts {
                self.declare(Space::Text, n.0);
            }
            for d in &f.items {
                self.declare(Space::Item, d.id.0);
                let line = self.line(d.name);
                self.p.items.push((line, d.start));
            }
            for d in &f.actors {
                self.declare(Space::Actor, d.id.0);
                let line = self.line(d.name);
                self.p.actor_names.push(line);
            }
            for d in &f.sounds {
                self.declare(Space::Sound, d.id.0);
                let s = self.seconds(d.seconds, "sound seconds");
                self.p.sounds.push(s);
            }
            for (space, list) in [
                (Space::Camera, &f.cameras),
                (Space::Anim, &f.animations),
                (Space::Point, &f.points),
                (Space::Event, &f.events),
            ] {
                for n in list {
                    self.declare(space, n.0);
                }
            }
            for d in &f.dialogues {
                self.declare(Space::Dialogue, d.id.0);
            }
            for d in &f.sequences {
                self.declare(Space::Sequence, d.id.0);
            }
            let ids = f.triggers.iter().map(|t| (Space::Trigger, t.id));
            for (space, id) in ids.chain(f.interactables.iter().map(|i| (Space::Interactable, i.id))) {
                let other = if space == Space::Trigger { Space::Interactable } else { Space::Trigger };
                if self.p.find(other, id.0).is_some() {
                    self.err(
                        error::STORY_DUPLICATE_ID,
                        format!("`{}` again", id.0),
                        "trigger and interactable ids differ",
                    );
                }
                self.declare(space, id.0);
            }
            self.p.renamed.extend(f.renamed.iter().map(|(a, b)| (a.0.to_owned(), b.0.to_owned())));
            self.p.removed.extend(f.removed.iter().map(|a| a.0.to_owned()));
        }
        // Pass 2: compile bodies in the same order as declared, so ids match indexes.
        for (file, f) in files {
            for d in &f.dialogues {
                self.dialogue(file, d);
            }
            for t in &f.triggers {
                self.at = format!("{file}: trigger `{}`", t.id.0);
                let shape_check = |l: &mut Self, s: Shape| {
                    if !s.valid() {
                        l.err(error::STORY_BAD_VALUE, format!("{s:?}"), "min < max, radius > 0, finite");
                    }
                    s
                };
                let on = match t.on {
                    On::Enter(s) => TrigOn::Enter(shape_check(self, s)),
                    On::Exit(s) => TrigOn::Exit(shape_check(self, s)),
                    On::Flag(n) => TrigOn::Flag(self.get(Space::Flag, n)),
                    On::Timer(s) => TrigOn::Timer(u64::from(steps(self.seconds(s, "Timer")))),
                    On::Event(n) => TrigOn::Event(self.get(Space::Event, n)),
                };
                let trigger = Trigger {
                    on,
                    when: t.when.as_ref().map(|c| self.cond(c)),
                    acts: self.actions(&t.r#do),
                    repeat: t.repeat.map(|s| u64::from(steps(self.seconds(s, "repeat")))),
                    enabled: t.enabled,
                };
                self.p.triggers.push(trigger);
            }
            for i in &f.interactables {
                self.at = format!("{file}: interactable `{}`", i.id.0);
                if i.distance.is_nan() || i.distance <= 0.0 {
                    self.err(error::STORY_BAD_VALUE, format!("distance {}", i.distance), "metres > 0");
                }
                let kind = match i.kind {
                    Kind::Press => UseKind::Press,
                    Kind::Hold(_) if self.p.config.hold_as_press => UseKind::Press,
                    Kind::Hold(s) => UseKind::Hold(steps(self.seconds(s, "Hold")).max(1)),
                    Kind::Inspect(l) => UseKind::Inspect(self.line(l)),
                };
                let item = Interactable {
                    prompt: self.line(i.prompt),
                    distance: i.distance,
                    kind,
                    when: i.when.as_ref().map(|c| self.cond(c)),
                    disabled: i.disabled.map(|l| self.line(l)),
                    acts: self.actions(&i.r#do),
                    once: i.once,
                    enabled: i.enabled,
                };
                self.p.interactables.push(item);
            }
            for s in &f.sequences {
                let mut tracks = Vec::new();
                for (t, track) in s.tracks.iter().enumerate() {
                    self.at = format!("{file}: sequence `{}` track {t}", s.id.0);
                    tracks.push(track.iter().map(|st| self.step(st)).collect());
                }
                self.p.sequences.push(Sequence { src: format!("{:?}", s.tracks), skippable: s.skippable, tracks });
            }
        }
        let c = &self.p.config;
        if c.chars_per_line == 0
            || c.lines_per_page == 0
            || !(c.reading_cps > 0.0 && c.min_seconds > 0.0 && c.max_seconds >= c.min_seconds)
            || !(c.gap_seconds >= 0.0 && c.hold_seconds >= 0.0 && (0.0..=1.0).contains(&c.box_alpha))
            || c.subtitle_queue == 0
            || c.dialogue_stack == 0
            || c.max_actions_per_step == 0
            || c.event_capacity == 0
        {
            self.at = "config".into();
            self.err(error::STORY_BAD_VALUE, "a zero or negative limit", "every limit > 0");
        }
    }

    /// Fills the language tables. Returns warnings (missing translations).
    fn languages(&mut self, tables: Vec<(String, Table)>) -> Vec<AngineError> {
        // Keys no story file uses are kept too, so the game's own text comes from the same table.
        // They are not required: a missing one is a warning, in the fallback language as well.
        let count = self.p.names[Space::Line as usize].len();
        for (code, table) in &tables {
            self.at = format!("lang/{code}.ron");
            for (key, _) in &table.0 {
                self.intern(Space::Line, key);
            }
        }
        let all = self.p.names[Space::Line as usize].len();
        for (code, table) in &tables {
            let mut texts: Vec<Option<String>> = vec![None; all];
            let mut seen: Vec<&str> = Vec::new();
            for (key, text) in &table.0 {
                self.at = format!("lang/{code}.ron: `{key}`");
                if seen.contains(&key.as_str()) {
                    self.err(error::STORY_DUPLICATE_ID, format!("key `{key}` again"), "each key once");
                }
                seen.push(key);
                let mut rest = text.as_str();
                while let Some(a) = rest.find('{') {
                    rest = &rest[a + 1..];
                    let name = rest.find('}').map(|b| &rest[..b]);
                    let ok = name.is_some_and(|n| {
                        self.p.find(Space::Text, n).is_some()
                            || self.p.find(Space::Flag, n).is_some_and(|i| self.p.flags[i as usize].0)
                    });
                    if !ok {
                        let shown = name.unwrap_or("unclosed {");
                        self.err(error::STORY_PLACEHOLDER, format!("{{{shown}}}"), "a `texts` name or Int flag");
                    }
                }
                if let Some(i) = self.p.find(Space::Line, key) {
                    texts[i as usize] = Some(text.clone());
                }
            }
            self.p.langs.push((code.clone(), texts));
        }
        let fallback = self.p.config.fallback.clone();
        let Some(f) = self.p.langs.iter().position(|l| l.0 == fallback) else {
            self.at = format!("lang/{fallback}.ron");
            self.err(error::STORY_MISSING_TEXT, "fallback language file absent", "lang/<config.fallback>.ron");
            return Vec::new();
        };
        self.p.fallback = f;
        let mut warnings = Vec::new();
        for i in 0..all {
            let key = &self.p.names[Space::Line as usize][i];
            for (l, (code, texts)) in self.p.langs.iter().enumerate() {
                if texts[i].is_some() {
                    continue;
                }
                let known = tables[l].1.0.iter().map(|e| e.0.as_str());
                let required = l == f && i < count;
                let info = if required { error::STORY_MISSING_TEXT } else { error::STORY_MISSING_TRANSLATION };
                let e = AngineError::new(
                    info,
                    format!("{} (lang/{code}.ron)", self.line_use[i]),
                    format!("no text for `{key}`"),
                    suggest(key, known),
                );
                if required { self.errors.push(e) } else { warnings.push(e) }
            }
        }
        warnings
    }
}

fn parse<T: serde::de::DeserializeOwned>(name: &str, text: &str, errors: &mut Vec<AngineError>) -> Option<T> {
    match crate::core::data_ron().from_str(text) {
        Ok(v) => Some(v),
        Err(e) => {
            errors.push(AngineError::new(
                error::STORY_PARSE,
                format!("{name}:{}", e.span),
                e.code.to_string(),
                "valid story RON",
            ));
            None
        }
    }
}

/// Compiles `(file name, content)` pairs. Names `lang/<code>.ron` are language tables.
pub(crate) fn compile(sources: &[(&str, &str)]) -> Result<(Program, Vec<AngineError>), StoryErrors> {
    let mut l = Loader { p: Program::default(), errors: Vec::new(), at: String::new(), line_use: Vec::new() };
    let mut files = Vec::new();
    let mut tables = Vec::new();
    for (name, text) in sources {
        match name.strip_prefix("lang/").and_then(|n| n.strip_suffix(".ron")) {
            Some(code) => tables.extend(parse::<Table>(name, text, &mut l.errors).map(|t| (code.to_owned(), t))),
            None => files.extend(parse::<StoryFile>(name, text, &mut l.errors).map(|f| (name.to_string(), f))),
        }
    }
    // A file that did not parse would cause a flood of "unknown name" noise.
    if !l.errors.is_empty() {
        return Err(StoryErrors(l.errors));
    }
    l.compile(&files);
    let warnings = l.languages(tables);
    if l.p.names.iter().any(|n| n.len() > usize::from(u16::MAX)) {
        l.at = "story".into();
        l.err(error::STORY_LIMIT, "too many names", "65535 per kind");
    }
    if l.errors.is_empty() { Ok((l.p, warnings)) } else { Err(StoryErrors(l.errors)) }
}

/// Reads `dir/*.ron` and `dir/lang/*.ron`, sorted by name.
pub(crate) fn read_dir(dir: &Path) -> Result<Vec<(String, String)>, StoryErrors> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for (sub, prefix) in [("", ""), ("lang", "lang/")] {
        let path = dir.join(sub);
        let fail = |p: &Path, e: std::io::Error| {
            AngineError::new(error::STORY_FILE_UNREADABLE, p.display().to_string(), e.to_string(), "a readable story")
        };
        let entries = match fs::read_dir(&path) {
            Ok(e) => e,
            Err(e) => {
                errors.push(fail(&path, e));
                continue;
            }
        };
        let mut paths: Vec<_> =
            entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "ron")).collect();
        paths.sort();
        for p in paths {
            let name = format!("{prefix}{}", p.file_name().unwrap_or_default().to_string_lossy());
            match fs::read_to_string(&p) {
                Ok(t) => out.push((name, t)),
                Err(e) => errors.push(fail(&p, e)),
            }
        }
    }
    if errors.is_empty() { Ok(out) } else { Err(StoryErrors(errors)) }
}
