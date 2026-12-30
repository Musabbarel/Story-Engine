//! Runtime: action executor, triggers, interaction, dialogue, sequences, subtitles. One 60 Hz
//! step at a time, no heap allocation after load.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::sync::Arc;

use glam::Vec3;
use serde::{Deserialize, Serialize};

use super::data::{Action, Cond, OnInterrupt, Step};
use super::load::{Acts, Program, Space, TrigOn, UseKind, steps};
use super::subtitle::{Entry, Subs, wrap};
use crate::core::error;
use crate::core::event::EventQueue;
use crate::core::pool::WhenFull;
use crate::core::system::{Rate, SystemSpec};

/// What the story tells the rest of the game. Ids are indexes; `Story::name` gives the text id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StoryEvent {
    /// Read the text with `Story::subtitle`. `show_name` is true when the speaker changed.
    Subtitle {
        actor: Option<u16>,
        line: u16,
        page: u16,
        show_name: bool,
    },
    SubtitleHide,
    Voice(u16),
    Sound(u16),
    /// Read them with `Story::choices`.
    ChoicesOpen,
    ChoicesClosed,
    DialogueStart(u16),
    DialogueEnd(u16),
    SequenceStart(u16),
    SequenceEnd {
        sequence: u16,
        skipped: bool,
    },
    Camera(u16),
    Anim {
        actor: u16,
        anim: u16,
    },
    Move {
        actor: u16,
        point: u16,
        seconds: f32,
    },
    Fade {
        out: bool,
        seconds: f32,
    },
    Control {
        locked: bool,
    },
    /// Focus prompt. `disabled` is the reason line when the object cannot be used.
    Prompt {
        id: u16,
        line: u16,
        disabled: Option<u16>,
    },
    PromptHidden,
    HoldCancelled(u16),
    Interacted(u16),
    InspectOpen(u16),
    InspectClose,
    ItemGiven(u16),
    ItemTaken(u16),
    /// A named game event from `Emit`.
    Game(u16),
    Checkpoint(u16),
    Error(&'static str),
}

/// Everything the story reads from the game in one step.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    /// Player position in metres, for trigger volumes.
    pub player: Vec3,
    /// Interactable the player looks at, and its distance in metres.
    pub look: Option<(u16, f32)>,
    /// Is the interact button down.
    pub use_held: bool,
    /// Index into `Story::choices`, on the step the player picks.
    pub choose: Option<usize>,
    /// True on the step the player asks to skip the running sequence.
    pub skip: bool,
}

/// One row of the open choice list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChoiceView {
    pub line: u16,
    /// Reason line when it cannot be picked.
    pub disabled: Option<u16>,
    pub(crate) choice: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum Phase {
    #[default]
    Enter,
    /// Show the line again without running the node's actions.
    Replay,
    Line(u32),
    /// Steps left before the timeout choice; `None` waits forever.
    Choosing(Option<u32>),
}

#[derive(Clone, Copy)]
pub(crate) struct Running {
    pub dialogue: u16,
    pub node: u32,
    pub phase: Phase,
}

#[derive(Clone, Copy, Default, PartialEq, Serialize, Deserialize, Debug)]
pub(crate) enum Wait {
    #[default]
    None,
    Steps(u32),
    Line(u32),
    Event(u16),
    Dialogue(u16),
    /// The `WaitFor` step before `pc`.
    Cond,
}

#[derive(Clone, Copy)]
pub(crate) struct Track {
    pub pc: u32,
    pub wait: Wait,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TrigState {
    pub enabled: bool,
    pub used: bool,
    pub inside: bool,
    pub ready_at: u64,
    /// Next timer firing; `u64::MAX` when not running.
    pub due: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct InterState {
    pub enabled: bool,
    pub used: bool,
}

/// Story state for one game session. Build with `Story::load_dir` or `Story::from_sources`.
pub struct Story {
    pub(crate) p: Arc<Program>,
    pub(crate) lang: usize,
    pub(crate) warnings: Arc<Vec<crate::core::error::EngineError>>,
    /// Output. Drain it after every `step`, or subscribe.
    pub events: EventQueue<StoryEvent>,
    pub(crate) now: u64,
    pub(crate) flags: Vec<i32>,
    pub(crate) items: Vec<bool>,
    pub(crate) texts: Vec<String>,
    /// Voice clip lengths in seconds.
    sounds: Vec<f32>,
    pub(crate) used_nodes: Vec<bool>,
    pub(crate) used_choices: Vec<bool>,
    pub(crate) trig: Vec<TrigState>,
    pub(crate) inter: Vec<InterState>,
    queue: VecDeque<Acts>,
    budget: u32,
    pub(crate) dialogues: Vec<Running>,
    pub(crate) choices: Vec<ChoiceView>,
    pub(crate) sequence: Option<u16>,
    pub(crate) tracks: Vec<Track>,
    pub(crate) pending: VecDeque<u16>,
    pub(crate) skipping: bool,
    pub(crate) locked: bool,
    mute: bool,
    pub(crate) subs: Subs,
    pub(crate) gap: u32,
    pub(crate) speaker: Option<u16>,
    scratch: String,
    pub(crate) camera: Option<u16>,
    pub(crate) faded: bool,
    player: Vec3,
    /// Re-test volumes even if the player did not move.
    dirty: bool,
    /// First volume test after a load records who is inside without firing.
    pub(crate) prime: bool,
    next_timer: u64,
    volumes: Vec<u16>,
    timers: Vec<u16>,
    on_flag: Vec<Vec<u16>>,
    on_event: Vec<Vec<u16>>,
    focus: Option<(u16, Option<u16>)>,
    hold: u32,
    /// `Hold` interactions are held; false: one press does it. A setting of the player, not saved.
    pub hold_to_press: bool,
    /// The button must be released before it can do anything again.
    pub(crate) latch: bool,
    was_held: bool,
    inspecting: bool,
}

const PENDING_SEQUENCES: usize = 4;
const TEXT_CHARS: usize = 32;
/// Upper bound for one skip: 10 minutes of story.
const SKIP_STEPS: u32 = 36_000;

impl Story {
    /// Metadata for registering the story step as a system in `core::system::Scheduler`.
    pub const SPEC: SystemSpec = SystemSpec { name: "story", budget_us: 200, rate: Rate::EveryStep };

    pub(crate) fn new(p: Arc<Program>, warnings: Arc<Vec<crate::core::error::EngineError>>) -> Self {
        let mut on_flag = vec![Vec::new(); p.flags.len()];
        let mut on_event = vec![Vec::new(); p.names[Space::Event as usize].len()];
        let (mut volumes, mut timers) = (Vec::new(), Vec::new());
        for (i, t) in p.triggers.iter().enumerate() {
            let i = i as u16;
            match t.on {
                TrigOn::Enter(_) | TrigOn::Exit(_) => volumes.push(i),
                TrigOn::Timer(_) => timers.push(i),
                TrigOn::Flag(f) => on_flag[usize::from(f)].push(i),
                TrigOn::Event(e) => on_event[usize::from(e)].push(i),
            }
        }
        // Longest possible subtitle: the longest text plus every placeholder at its widest.
        let longest = p
            .langs
            .iter()
            .flat_map(|l| l.1.iter().flatten())
            .map(|t| t.len() + t.matches('{').count() * TEXT_CHARS * 4);
        let cap = longest.max().unwrap_or(0).max(64);
        let subs = Subs {
            waiting: Vec::with_capacity(p.config.subtitle_queue as usize + 1),
            text: String::with_capacity(cap),
            lines: Vec::with_capacity(cap + 1),
            ..Subs::default()
        };
        let max_tracks = p.sequences.iter().map(|s| s.tracks.len()).max().unwrap_or(0);
        let max_choices = p.nodes.iter().map(|n| n.choices.len()).max().unwrap_or(0);
        let max_queue = (p.config.max_actions_per_step as usize + p.triggers.len()).max(64);
        let mut s = Story {
            lang: p.fallback,
            warnings,
            events: EventQueue::new(p.config.event_capacity as usize, WhenFull::Reject),
            now: 0,
            flags: p.flags.iter().map(|f| f.1).collect(),
            items: p.items.iter().map(|i| i.1).collect(),
            texts: p.names[Space::Text as usize].iter().map(|_| String::with_capacity(TEXT_CHARS * 4)).collect(),
            sounds: p.sounds.clone(),
            used_nodes: vec![false; p.nodes.len()],
            used_choices: vec![false; p.choices.len()],
            trig: p
                .triggers
                .iter()
                .map(|t| TrigState { enabled: t.enabled, due: u64::MAX, ..Default::default() })
                .collect(),
            inter: p.interactables.iter().map(|i| InterState { enabled: i.enabled, used: false }).collect(),
            queue: VecDeque::with_capacity(max_queue),
            budget: 0,
            dialogues: Vec::with_capacity(p.config.dialogue_stack as usize),
            choices: Vec::with_capacity(max_choices),
            sequence: None,
            tracks: Vec::with_capacity(max_tracks),
            pending: VecDeque::with_capacity(PENDING_SEQUENCES),
            skipping: false,
            locked: false,
            mute: false,
            subs,
            gap: 0,
            speaker: None,
            scratch: String::with_capacity(TEXT_CHARS * 4),
            camera: None,
            faded: false,
            player: Vec3::ZERO,
            dirty: true,
            prime: false,
            next_timer: u64::MAX,
            volumes,
            timers,
            on_flag,
            on_event,
            focus: None,
            hold: 0,
            hold_to_press: true,
            latch: false,
            was_held: false,
            inspecting: false,
            p,
        };
        for i in 0..s.trig.len() {
            s.arm(i);
        }
        s
    }

    // ------------------------------------------------------------ queries

    /// Id of a declared name. Resolve once at setup, compare ids during play.
    pub fn id(&self, space: Space, name: &str) -> Option<u16> {
        self.p.find(space, name)
    }

    /// All names of a space; the index is the id.
    pub fn names(&self, space: Space) -> &[Arc<str>] {
        &self.p.names[space as usize]
    }

    pub fn name(&self, space: Space, id: u16) -> &str {
        self.p.names[space as usize].get(usize::from(id)).map_or("?", |n| n)
    }

    /// Text of a line in the active language, else in the fallback. Placeholders not expanded.
    pub fn text(&self, line: u16) -> &str {
        let i = usize::from(line);
        let get = |l: usize| self.p.langs[l].1.get(i).and_then(Option::as_deref);
        get(self.lang).or_else(|| get(self.p.fallback)).unwrap_or("?")
    }

    pub fn actor_name(&self, actor: u16) -> &str {
        self.text(self.p.actor_names[usize::from(actor)])
    }

    /// Visible subtitle: speaker and the lines of the current page.
    pub fn subtitle(&self) -> Option<(Option<u16>, impl Iterator<Item = &str>)> {
        let e = self.subs.current.filter(|_| self.visible())?;
        Some((e.actor, self.subs.page_lines(self.p.config.lines_per_page as usize)))
    }

    pub fn choices(&self) -> &[ChoiceView] {
        &self.choices
    }

    pub fn flag(&self, id: u16) -> i32 {
        self.flags.get(usize::from(id)).copied().unwrap_or(0)
    }

    pub fn has_item(&self, id: u16) -> bool {
        self.items.get(usize::from(id)).copied().unwrap_or(false)
    }

    pub fn control_locked(&self) -> bool {
        self.locked
    }

    /// 0..1 while a Hold interaction is being held.
    pub fn hold_progress(&self) -> f32 {
        match self.focus {
            Some((id, _)) => match self.p.interactables[usize::from(id)].kind {
                UseKind::Hold(n) => self.hold as f32 / n as f32,
                _ => 0.0,
            },
            None => 0.0,
        }
    }

    /// Nothing is running: no dialogue, sequence or subtitle.
    pub fn idle(&self) -> bool {
        self.dialogues.is_empty()
            && self.sequence.is_none()
            && self.subs.current.is_none()
            && self.subs.waiting.is_empty()
    }

    pub fn warnings(&self) -> &[crate::core::error::EngineError] {
        &self.warnings
    }

    // ------------------------------------------------------------ commands

    /// Picks the language. False if there is no `lang/<code>.ron`.
    pub fn set_language(&mut self, code: &str) -> bool {
        let found = self.p.langs.iter().position(|l| l.0 == code);
        self.lang = found.unwrap_or(self.lang);
        found.is_some()
    }

    /// Voice clip length from the audio system, at load. Overrides `seconds` in the data.
    pub fn set_sound_seconds(&mut self, sound: u16, seconds: f32) {
        if let Some(s) = self.sounds.get_mut(usize::from(sound)) {
            *s = seconds;
        }
    }

    /// Value of a `texts` name, at most 32 characters.
    pub fn set_text(&mut self, id: u16, value: &str) {
        if let Some(t) = self.texts.get_mut(usize::from(id)) {
            t.clear();
            t.extend(value.chars().take(TEXT_CHARS));
        }
    }

    /// Sets a flag from game code. Flag triggers run at once. Bool flags are 0 or 1.
    pub fn set_flag(&mut self, id: u16, value: i32) {
        self.budget = self.p.config.max_actions_per_step;
        self.write_flag(id, value);
        self.drain_actions();
    }

    /// Raises a named game event from game code.
    pub fn raise(&mut self, event: u16) {
        self.budget = self.p.config.max_actions_per_step;
        self.event(event);
        self.drain_actions();
    }

    /// Advances one fixed 60 Hz step.
    pub fn step(&mut self, input: &Input) {
        if input.skip && self.sequence.is_some_and(|s| self.p.sequences[usize::from(s)].skippable) {
            self.skipping = true;
            self.mute_current();
        }
        self.tick(input);
        if self.skipping {
            self.fast_forward(input);
        }
    }

    // ------------------------------------------------------------ core

    fn push(&mut self, e: StoryEvent) {
        self.events.push(e);
    }

    fn visible(&self) -> bool {
        self.subs.current.is_some() && self.subs.left > 0
    }

    fn mute_current(&mut self) {
        if self.visible() {
            self.push(StoryEvent::SubtitleHide);
        }
    }

    /// Runs the same `tick` as watching, so skipped and watched end in the same state.
    fn fast_forward(&mut self, input: &Input) {
        let quiet = Input { player: input.player, use_held: input.use_held, ..Input::default() };
        self.mute = true;
        for _ in 0..SKIP_STEPS {
            if !self.skipping || self.blocked() {
                break;
            }
            self.tick(&quiet);
        }
        self.mute = false;
        // Waiting on something only the game or the player can do: give control back.
        if self.skipping && self.blocked() && self.locked && self.choices.is_empty() {
            self.lock(false);
        }
    }

    fn blocked(&self) -> bool {
        if !self.choices.is_empty() {
            return true;
        }
        let timed = self.subs.current.is_some()
            || !self.subs.waiting.is_empty()
            || !self.queue.is_empty()
            || self.tracks.iter().any(|t| matches!(t.wait, Wait::Steps(_) | Wait::None));
        !timed
    }

    fn tick(&mut self, input: &Input) {
        self.now += 1;
        self.budget = self.p.config.max_actions_per_step;
        self.choose(input.choose);
        self.interact(input);
        self.volumes(input.player);
        self.timers();
        self.drain_actions();
        self.advance_subtitles();
        self.run_dialogue();
        self.run_sequence();
    }

    /// Counts work; on overflow stops whatever loops and reports E0614.
    fn spend(&mut self) -> bool {
        if self.budget > 0 {
            self.budget -= 1;
            return true;
        }
        self.queue.clear();
        self.dialogues.clear();
        self.choices.clear();
        self.end_sequence(false);
        self.pending.clear();
        self.push(StoryEvent::Error(error::STORY_ACTION_LOOP.code));
        false
    }

    fn eval(&self, c: &Cond) -> bool {
        match c {
            Cond::Flag(f) => self.flag(*f) != 0,
            Cond::Is(f, op, v) => op.test(self.flag(*f), *v),
            Cond::HasItem(i) => self.has_item(*i),
            Cond::Not(c) => !self.eval(c),
            Cond::All(l) => l.iter().all(|c| self.eval(c)),
            Cond::Any(l) => l.iter().any(|c| self.eval(c)),
        }
    }

    fn holds(&self, c: &Option<Cond>) -> bool {
        c.as_ref().is_none_or(|c| self.eval(c))
    }

    fn enqueue(&mut self, acts: Acts) {
        if acts.0 == acts.1 {
            return;
        }
        if self.queue.len() == self.queue.capacity() {
            self.push(StoryEvent::Error(error::STORY_LIMIT.code));
            return;
        }
        self.queue.push_back(acts);
    }

    /// FIFO over action lists: a list runs in order, what it causes runs after it.
    fn drain_actions(&mut self) {
        while let Some((i, end)) = self.queue.front().copied() {
            if i + 1 >= end {
                self.queue.pop_front();
            } else {
                self.queue[0].0 = i + 1;
            }
            if !self.spend() {
                return;
            }
            let a = self.p.actions[i as usize];
            self.act(a);
        }
    }

    fn write_flag(&mut self, f: u16, value: i32) {
        let i = usize::from(f);
        let Some(&(int, _)) = self.p.flags.get(i) else { return };
        let value = if int { value } else { i32::from(value != 0) };
        if self.flags[i] == value {
            return;
        }
        self.flags[i] = value;
        for k in 0..self.on_flag[i].len() {
            self.fire(usize::from(self.on_flag[i][k]));
        }
    }

    fn event(&mut self, e: u16) {
        for t in &mut self.tracks {
            if t.wait == Wait::Event(e) {
                t.wait = Wait::None;
            }
        }
        for k in 0..self.on_event.get(usize::from(e)).map_or(0, Vec::len) {
            self.fire(usize::from(self.on_event[usize::from(e)][k]));
        }
    }

    fn fire(&mut self, i: usize) {
        let p = Arc::clone(&self.p);
        let t = &p.triggers[i];
        let s = self.trig[i];
        if !s.enabled || (s.used && t.repeat.is_none()) || self.now < s.ready_at || !self.holds(&t.when) {
            return;
        }
        self.trig[i].used = true;
        self.trig[i].ready_at = self.now + t.repeat.unwrap_or(0);
        self.enqueue(t.acts);
    }

    /// Starts or stops the timer of trigger `i` according to its state.
    fn arm(&mut self, i: usize) {
        let TrigOn::Timer(period) = self.p.triggers[i].on else { return };
        let s = &mut self.trig[i];
        let live = s.enabled && (!s.used || self.p.triggers[i].repeat.is_some());
        s.due = if live {
            self.now + (period + self.p.triggers[i].repeat.unwrap_or(0) * u64::from(s.used)).max(1)
        } else {
            u64::MAX
        };
        self.next_timer = self.next_timer.min(s.due);
    }

    pub(crate) fn refresh_timers(&mut self) {
        self.next_timer = self.timers.iter().map(|&i| self.trig[usize::from(i)].due).min().unwrap_or(u64::MAX);
        self.dirty = true;
    }

    fn timers(&mut self) {
        if self.now < self.next_timer {
            return;
        }
        let mut next = u64::MAX;
        for k in 0..self.timers.len() {
            let i = usize::from(self.timers[k]);
            if self.trig[i].due <= self.now {
                self.trig[i].due = u64::MAX;
                self.fire(i);
                self.arm(i);
            }
            next = next.min(self.trig[i].due);
        }
        self.next_timer = next;
    }

    fn volumes(&mut self, player: Vec3) {
        if player == self.player && !self.dirty {
            return;
        }
        self.player = player;
        self.dirty = false;
        let prime = std::mem::take(&mut self.prime);
        for k in 0..self.volumes.len() {
            let i = usize::from(self.volumes[k]);
            if !self.trig[i].enabled {
                continue;
            }
            let (shape, enter) = match self.p.triggers[i].on {
                TrigOn::Enter(s) => (s, true),
                TrigOn::Exit(s) => (s, false),
                _ => continue,
            };
            let inside = shape.contains(player.to_array());
            if inside != self.trig[i].inside {
                self.trig[i].inside = inside;
                if inside == enter && !prime {
                    self.fire(i);
                }
            }
        }
    }

    fn enable(&mut self, target: u16, on: bool) {
        let t = usize::from(target);
        if t < self.trig.len() {
            if self.trig[t].enabled != on {
                self.trig[t].enabled = on;
                self.trig[t].inside = false;
                self.dirty = true;
                self.arm(t);
            }
        } else if let Some(s) = self.inter.get_mut(t - self.trig.len()) {
            s.enabled = on;
        }
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Set(f, v) => self.write_flag(f, i32::from(v)),
            Action::SetInt(f, v) => self.write_flag(f, v),
            Action::Add(f, v) => self.write_flag(f, self.flag(f).saturating_add(v)),
            Action::StartDialogue(d) => self.start_dialogue(d),
            Action::StartSequence(s) => self.start_sequence(s),
            Action::StopSequence(s) => {
                self.pending.retain(|&x| x != s);
                if self.sequence == Some(s) {
                    self.end_sequence(false);
                }
            }
            Action::PlaySound(s) => {
                if !self.mute {
                    self.push(StoryEvent::Sound(s));
                }
            }
            Action::Bark(actor, line) => {
                self.say(Some(actor), line, None, 0, 0);
            }
            Action::GiveItem(i) | Action::TakeItem(i) => {
                let give = matches!(a, Action::GiveItem(_));
                if self.items[usize::from(i)] != give {
                    self.items[usize::from(i)] = give;
                    self.push(if give { StoryEvent::ItemGiven(i) } else { StoryEvent::ItemTaken(i) });
                }
            }
            Action::Enable(t) => self.enable(t, true),
            Action::Disable(t) => self.enable(t, false),
            Action::Emit(e) => {
                self.push(StoryEvent::Game(e));
                self.event(e);
            }
            Action::Checkpoint(c) => self.push(StoryEvent::Checkpoint(c)),
        }
    }

    // ------------------------------------------------------------ subtitles

    fn say(&mut self, actor: Option<u16>, line: u16, voice: Option<u16>, priority: u8, min_steps: u32) -> u32 {
        self.subs.next_token += 1;
        let token = self.subs.next_token;
        let e = Entry { token, actor, line, voice, priority, steps: min_steps };
        let capacity = self.p.config.subtitle_queue as usize;
        match self.subs.current {
            None if self.gap == 0 => self.show(e),
            Some(c) if priority > c.priority => {
                if c.priority > 0 {
                    self.subs.enqueue(c, capacity, true);
                }
                self.show(e);
            }
            _ => self.subs.enqueue(e, capacity, false),
        }
        token
    }

    /// Replaces `{name}` with a text variable or an int flag, into the reserved buffer.
    fn expand(&mut self, line: u16) {
        let p = Arc::clone(&self.p);
        let i = usize::from(line);
        let get = |l: usize| p.langs[l].1.get(i).and_then(Option::as_deref);
        let mut rest = get(self.lang).or_else(|| get(p.fallback)).unwrap_or("?");
        self.subs.text.clear();
        while let Some((before, after)) = rest.split_once('{') {
            self.subs.text.push_str(before);
            let Some((name, after)) = after.split_once('}') else { break };
            self.scratch.clear();
            if let Some(t) = p.find(Space::Text, name) {
                self.scratch.push_str(&self.texts[usize::from(t)]);
            } else if let Some(f) = p.find(Space::Flag, name) {
                let _ = write!(self.scratch, "{}", self.flag(f));
            }
            self.subs.text.push_str(&self.scratch);
            rest = after;
        }
        self.subs.text.push_str(rest);
    }

    pub(crate) fn layout(&mut self, line: u16) {
        self.expand(line);
        wrap(&self.subs.text, self.p.config.chars_per_line as usize, &mut self.subs.lines);
    }

    fn show(&mut self, e: Entry) {
        self.layout(e.line);
        self.subs.current = Some(e);
        self.subs.page = 0;
        self.subs.spent = 0;
        if let Some(v) = e.voice.filter(|_| !self.mute) {
            self.push(StoryEvent::Voice(v));
        }
        self.show_page();
    }

    fn show_page(&mut self) {
        let Some(e) = self.subs.current else { return };
        let c = &self.p.config;
        let per = c.lines_per_page as usize;
        let seconds =
            (self.subs.page_chars(per) as f32 / c.reading_cps + c.hold_seconds).clamp(c.min_seconds, c.max_seconds);
        self.subs.left = steps(seconds).max(1);
        let show_name = e.actor.is_some() && self.speaker != e.actor;
        self.speaker = e.actor;
        if !self.mute {
            let page = self.subs.page as u16;
            self.push(StoryEvent::Subtitle { actor: e.actor, line: e.line, page, show_name });
        }
    }

    fn advance_subtitles(&mut self) {
        let Some(e) = self.subs.current else {
            self.gap = self.gap.saturating_sub(1);
            if self.gap == 0 && !self.subs.waiting.is_empty() {
                let next = self.subs.waiting.remove(0);
                self.show(next);
            }
            return;
        };
        self.subs.spent += 1;
        if self.subs.left > 0 {
            self.subs.left -= 1;
            if self.subs.left > 0 {
                return;
            }
            if self.subs.page + 1 < self.subs.page_count(self.p.config.lines_per_page as usize) {
                self.subs.page += 1;
                self.show_page();
                return;
            }
            if !self.mute {
                self.push(StoryEvent::SubtitleHide);
            }
        }
        // A long voice clip or explicit duration keeps the line alive after the text left.
        if self.subs.spent >= e.steps {
            self.subs.current = None;
            self.gap = steps(self.p.config.gap_seconds);
        }
    }

    fn cancel_line(&mut self, token: u32) {
        self.subs.waiting.retain(|e| e.token != token);
        if self.subs.current.is_some_and(|e| e.token == token) {
            if self.visible() {
                self.push(StoryEvent::SubtitleHide);
            }
            self.subs.current = None;
        }
    }

    // ------------------------------------------------------------ dialogue

    fn start_dialogue(&mut self, d: u16) {
        if self.dialogues.last().is_some_and(|r| r.dialogue == d) {
            return;
        }
        self.dialogues.retain(|r| r.dialogue != d);
        if let Some(top) = self.dialogues.pop() {
            let old = &self.p.dialogues[usize::from(top.dialogue)];
            let (rule, first) = (old.on_interrupt, old.nodes.start);
            if let Phase::Line(token) = top.phase {
                self.cancel_line(token);
            }
            if !self.choices.is_empty() {
                self.close_choices();
            }
            match rule {
                OnInterrupt::Resume => self.dialogues.push(Running { phase: Phase::Replay, ..top }),
                OnInterrupt::Restart => self.dialogues.push(Running { node: first, phase: Phase::Enter, ..top }),
                OnInterrupt::Drop => self.push(StoryEvent::DialogueEnd(top.dialogue)),
            }
        }
        if self.dialogues.len() == self.p.config.dialogue_stack as usize {
            let lost = self.dialogues.remove(0);
            self.push(StoryEvent::DialogueEnd(lost.dialogue));
        }
        let node = self.p.dialogues[usize::from(d)].nodes.start;
        self.dialogues.push(Running { dialogue: d, node, phase: Phase::Enter });
        self.push(StoryEvent::DialogueStart(d));
    }

    fn close_choices(&mut self) {
        self.choices.clear();
        self.push(StoryEvent::ChoicesClosed);
    }

    /// Moves the top dialogue to `next`, or ends it.
    fn goto(&mut self, next: Option<u32>) {
        let Some(top) = self.dialogues.last_mut() else { return };
        match next {
            Some(n) => {
                top.node = n;
                top.phase = Phase::Enter;
            }
            None => {
                let d = top.dialogue;
                self.dialogues.pop();
                self.push(StoryEvent::DialogueEnd(d));
                self.event_dialogue_done(d);
            }
        }
    }

    fn event_dialogue_done(&mut self, d: u16) {
        for t in &mut self.tracks {
            if t.wait == Wait::Dialogue(d) {
                t.wait = Wait::None;
            }
        }
    }

    fn after_node(&self, node: u32) -> Option<u32> {
        let n = &self.p.nodes[node as usize];
        n.branches.iter().find(|b| self.eval(&b.0)).map(|b| b.1).or(n.next)
    }

    fn pick(&mut self, choice: u32) {
        let (acts, next) = {
            let c = &self.p.choices[choice as usize];
            (c.acts, c.next)
        };
        self.used_choices[choice as usize] = true;
        self.close_choices();
        self.goto(next);
        self.enqueue(acts);
    }

    fn choose(&mut self, index: Option<usize>) {
        if let Some(v) = index.and_then(|i| self.choices.get(i).copied())
            && v.disabled.is_none()
        {
            self.pick(v.choice);
            self.drain_actions();
        }
    }

    pub(crate) fn open_choices(&mut self) {
        self.choices.clear();
        let Some(top) = self.dialogues.last() else { return };
        for i in self.p.nodes[top.node as usize].choices.clone() {
            let c = &self.p.choices[i as usize];
            if c.once && self.used_choices[i as usize] {
                continue;
            }
            let ok = self.holds(&c.when);
            if ok || c.disabled.is_some() {
                self.choices.push(ChoiceView { line: c.line, disabled: c.disabled.filter(|_| !ok), choice: i });
            }
        }
        self.push(StoryEvent::ChoicesOpen);
    }

    fn run_dialogue(&mut self) {
        loop {
            let Some(&top) = self.dialogues.last() else { return };
            let p = Arc::clone(&self.p);
            let n = &p.nodes[top.node as usize];
            let priority = p.dialogues[usize::from(top.dialogue)].priority;
            match top.phase {
                Phase::Enter | Phase::Replay => {
                    if !self.spend() {
                        return;
                    }
                    let fresh = top.phase == Phase::Enter;
                    if fresh && n.once && self.used_nodes[top.node as usize] {
                        let next = self.after_node(top.node);
                        self.goto(next);
                        continue;
                    }
                    self.used_nodes[top.node as usize] = true;
                    let phase = match n.line {
                        Some(line) => {
                            let voice = n.voice.map_or(0.0, |v| self.sounds[usize::from(v)]);
                            let min = steps(n.duration.max(voice));
                            Some(Phase::Line(self.say(n.speaker, line, n.voice, priority, min)))
                        }
                        None => None,
                    };
                    if let (Some(phase), Some(r)) = (phase, self.dialogues.last_mut()) {
                        r.phase = phase;
                    }
                    if fresh {
                        self.enqueue(n.acts);
                        self.drain_actions();
                        // An action may have switched dialogues.
                        if self.dialogues.last().is_none_or(|r| r.dialogue != top.dialogue || r.node != top.node) {
                            continue;
                        }
                    }
                    if phase.is_none() {
                        self.finish_line(top.node);
                    }
                }
                Phase::Line(token) => {
                    if self.subs.contains(token) {
                        return;
                    }
                    self.finish_line(top.node);
                }
                Phase::Choosing(Some(left)) => {
                    if self.choices.is_empty() {
                        self.open_choices();
                    }
                    let left = left.saturating_sub(1);
                    if let Some(r) = self.dialogues.last_mut() {
                        r.phase = Phase::Choosing(Some(left));
                    }
                    if left == 0
                        && let Some((_, c)) = n.timeout
                    {
                        self.pick(c);
                        self.drain_actions();
                        continue;
                    }
                    return;
                }
                Phase::Choosing(None) => {
                    if self.choices.is_empty() {
                        self.open_choices();
                    }
                    return;
                }
            }
        }
    }

    /// The line of `node` is over: open its choices or move on.
    fn finish_line(&mut self, node: u32) {
        let n = &self.p.nodes[node as usize];
        if n.choices.is_empty() {
            let next = self.after_node(node);
            self.goto(next);
        } else {
            let timeout = n.timeout.map(|t| steps(t.0) + 1);
            if let Some(r) = self.dialogues.last_mut() {
                r.phase = Phase::Choosing(timeout);
            }
            self.open_choices();
        }
    }

    // ------------------------------------------------------------ sequences

    fn start_sequence(&mut self, s: u16) {
        if self.sequence == Some(s) || self.pending.contains(&s) {
            return;
        }
        if self.sequence.is_some() {
            if self.pending.len() == PENDING_SEQUENCES {
                self.push(StoryEvent::Error(error::STORY_LIMIT.code));
            } else {
                self.pending.push_back(s);
            }
            return;
        }
        self.sequence = Some(s);
        self.tracks.clear();
        let n = self.p.sequences[usize::from(s)].tracks.len();
        self.tracks.extend((0..n).map(|_| Track { pc: 0, wait: Wait::None }));
        self.latch |= self.was_held;
        self.push(StoryEvent::SequenceStart(s));
    }

    fn lock(&mut self, locked: bool) {
        if self.locked != locked {
            self.locked = locked;
            self.push(StoryEvent::Control { locked });
        }
    }

    fn end_sequence(&mut self, start_next: bool) {
        let Some(s) = self.sequence.take() else { return };
        self.tracks.clear();
        let skipped = std::mem::take(&mut self.skipping);
        self.latch |= self.was_held;
        self.lock(false);
        self.push(StoryEvent::SequenceEnd { sequence: s, skipped });
        // Show what the skip left queued or on screen.
        if skipped && self.visible() {
            self.mute = false;
            self.show_page();
        }
        if start_next && let Some(next) = self.pending.pop_front() {
            self.start_sequence(next);
        }
    }

    fn run_sequence(&mut self) {
        let Some(s) = self.sequence else { return };
        let p = Arc::clone(&self.p);
        let seq = &p.sequences[usize::from(s)];
        let mut done = true;
        for t in 0..self.tracks.len() {
            loop {
                if self.sequence != Some(s) {
                    return;
                }
                let Track { pc, wait } = self.tracks[t];
                let still = match wait {
                    Wait::None => false,
                    Wait::Steps(n) => {
                        let n = n - 1;
                        self.tracks[t].wait = Wait::Steps(n);
                        n > 0
                    }
                    Wait::Line(token) => self.subs.contains(token),
                    Wait::Event(_) => true,
                    Wait::Dialogue(d) => self.dialogues.iter().any(|r| r.dialogue == d),
                    Wait::Cond => match &seq.tracks[t][pc as usize - 1] {
                        Step::WaitFor(c) => !self.eval(c),
                        _ => false,
                    },
                };
                if still {
                    done = false;
                    break;
                }
                self.tracks[t].wait = Wait::None;
                let Some(step) = seq.tracks[t].get(pc as usize) else { break };
                if !self.spend() {
                    return;
                }
                self.tracks[t].pc = pc + 1;
                let wait = self.sequence_step(step);
                if self.sequence == Some(s) {
                    self.tracks[t].wait = wait;
                }
            }
        }
        if done {
            self.end_sequence(true);
        }
    }

    fn sequence_step(&mut self, step: &Step) -> Wait {
        let timed = |seconds: f32| match steps(seconds) {
            0 => Wait::None,
            n => Wait::Steps(n),
        };
        // While skipping, moves and fades are instant.
        let shown = |t: f32, mute: bool| if mute { 0.0 } else { t };
        match step {
            Step::Wait(t) => return timed(*t),
            Step::Say(actor, line) => return Wait::Line(self.say(Some(*actor), *line, None, 2, 0)),
            Step::Camera(c) => {
                self.camera = Some(*c);
                self.push(StoryEvent::Camera(*c));
            }
            Step::Anim(actor, anim) => self.push(StoryEvent::Anim { actor: *actor, anim: *anim }),
            Step::Move(actor, point, t) => {
                let seconds = shown(*t, self.mute);
                self.push(StoryEvent::Move { actor: *actor, point: *point, seconds });
                return timed(*t);
            }
            Step::Sound(x) => {
                if !self.mute {
                    self.push(StoryEvent::Sound(*x));
                }
            }
            Step::FadeOut(t) | Step::FadeIn(t) => {
                let out = matches!(step, Step::FadeOut(_));
                self.faded = out;
                let seconds = shown(*t, self.mute);
                self.push(StoryEvent::Fade { out, seconds });
                return timed(*t);
            }
            Step::WaitFor(c) => {
                if !self.eval(c) {
                    return Wait::Cond;
                }
            }
            Step::WaitEvent(e) => return Wait::Event(*e),
            Step::WaitDialogue(d) => return Wait::Dialogue(*d),
            Step::Lock => self.lock(true),
            Step::Unlock => self.lock(false),
            Step::Do(list) => {
                for a in list {
                    self.act(*a);
                }
                self.drain_actions();
            }
        }
        Wait::None
    }

    // ------------------------------------------------------------ interaction

    fn interact(&mut self, input: &Input) {
        let edge = input.use_held && !self.was_held;
        self.was_held = input.use_held;
        if !input.use_held {
            self.latch = false;
        }
        // A sequence that has not run its first step yet may be about to lock control.
        let starting = self.sequence.is_some() && self.tracks.iter().all(|t| t.pc == 0);
        let usable_now = !self.locked && !starting && self.choices.is_empty();
        if !usable_now {
            self.latch |= input.use_held;
        }
        if self.inspecting {
            if edge && !self.latch {
                self.inspecting = false;
                self.latch = true;
                self.push(StoryEvent::InspectClose);
            }
            return;
        }
        let p = Arc::clone(&self.p);
        let focus = input.look.filter(|_| usable_now).and_then(|(id, distance)| {
            let i = p.interactables.get(usize::from(id))?;
            let s = self.inter[usize::from(id)];
            if !s.enabled || (s.used && i.once) || distance.is_nan() || distance > i.distance {
                return None;
            }
            let ok = self.holds(&i.when);
            (ok || i.disabled.is_some()).then_some((id, i.disabled.filter(|_| !ok)))
        });
        if focus != self.focus {
            self.cancel_hold();
            // A button already down must not act on something that just came into view.
            self.latch |= input.use_held && !edge;
            self.focus = focus;
            match focus {
                Some((id, disabled)) => {
                    let line = p.interactables[usize::from(id)].prompt;
                    self.push(StoryEvent::Prompt { id, line, disabled });
                }
                None => self.push(StoryEvent::PromptHidden),
            }
        }
        let Some((id, None)) = self.focus else { return };
        if !input.use_held || self.latch {
            self.cancel_hold();
            return;
        }
        let kind = p.interactables[usize::from(id)].kind;
        let fire = match kind {
            UseKind::Press | UseKind::Inspect(_) => edge,
            UseKind::Hold(_) if !self.hold_to_press => edge,
            UseKind::Hold(n) => {
                if edge || self.hold > 0 {
                    self.hold += 1;
                }
                self.hold >= n
            }
        };
        if fire {
            self.hold = 0;
            self.latch = true;
            self.inter[usize::from(id)].used = true;
            self.push(StoryEvent::Interacted(id));
            if let UseKind::Inspect(line) = kind {
                self.inspecting = true;
                self.push(StoryEvent::InspectOpen(line));
            }
            self.enqueue(p.interactables[usize::from(id)].acts);
        }
    }

    fn cancel_hold(&mut self) {
        if self.hold > 0
            && let Some((id, _)) = self.focus
        {
            self.push(StoryEvent::HoldCancelled(id));
        }
        self.hold = 0;
    }
}

/// Interaction and volume history for uninterrupted simulation, in addition to SaveState.
#[derive(Serialize, Deserialize)]
pub struct InteractionSave {
    player: [f32; 3],
    dirty: bool,
    prime: bool,
    focus: Option<(u16, Option<u16>)>,
    hold: u32,
    latch: bool,
    was_held: bool,
    inspecting: bool,
}
impl Story {
    pub fn interaction_save(&self) -> InteractionSave {
        InteractionSave {
            player: self.player.to_array(),
            dirty: self.dirty,
            prime: self.prime,
            focus: self.focus,
            hold: self.hold,
            latch: self.latch,
            was_held: self.was_held,
            inspecting: self.inspecting,
        }
    }
    /// After load, continue with the same input device and player location.
    pub fn resume_interaction(&mut self, s: &InteractionSave) -> bool {
        if !s.player.iter().all(|x| x.is_finite())
            || s.hold >= i32::MAX as u32
            || s.focus.is_some_and(|(i, line)| {
                self.p.interactables.get(i as usize).is_none_or(|d| line.is_some() && d.disabled != line)
            })
        {
            return false;
        }
        self.player = s.player.into();
        self.dirty = s.dirty;
        self.prime = s.prime;
        self.focus = s.focus;
        self.hold = s.hold;
        self.latch = s.latch;
        self.was_held = s.was_held;
        self.inspecting = s.inspecting;
        self.events.clear();
        true
    }
}
