//! Headless playthrough for agents: run a story from a small script and get a text transcript.

use std::fmt::Write as _;

use serde::Deserialize;

use super::load::{Space, StoryErrors};
use super::run::{Input, Story, StoryEvent};
use crate::core::error::{self, AngineError};

#[derive(Debug, Deserialize)]
pub enum Command {
    Lang(String),
    /// Move the player (metres).
    At([f32; 3]),
    /// Look at an interactable from a distance in metres.
    Look(String, f32),
    LookAway,
    /// Tap the interact button.
    Press,
    /// Hold it for this many seconds, then release.
    Hold(f32),
    Wait(f32),
    /// Run until nothing is running or choices are open.
    Settle,
    /// Pick the open choice with this line key.
    Choose(String),
    Skip,
    Raise(String),
}

/// Longest `Settle`, in steps.
const SETTLE_STEPS: u32 = 36_000;

struct Player<'a> {
    story: &'a mut Story,
    input: Input,
    out: String,
    steps: u64,
}

impl Player<'_> {
    fn step(&mut self) {
        self.story.step(&self.input);
        self.input.choose = None;
        self.input.skip = false;
        self.steps += 1;
        self.log();
    }

    fn log(&mut self) {
        // Collected first: dropping a `Drain` drops what it did not yield.
        let events: Vec<StoryEvent> = self.story.events.drain().collect();
        for e in events {
            let s = &*self.story;
            let n = |space, id| s.name(space, id);
            let text = match e {
                StoryEvent::Subtitle { actor, show_name, .. } => {
                    let lines = s.subtitle().map(|(_, l)| l.collect::<Vec<_>>().join(" / ")).unwrap_or_default();
                    match actor.filter(|_| show_name) {
                        Some(a) => format!("{}: {lines}", s.actor_name(a)),
                        None => format!("  {lines}"),
                    }
                }
                StoryEvent::SubtitleHide | StoryEvent::ChoicesClosed => continue,
                StoryEvent::ChoicesOpen => {
                    let list: Vec<String> = s
                        .choices()
                        .iter()
                        .map(|c| match c.disabled {
                            Some(why) => format!("[x] {} ({})", s.text(c.line), s.text(why)),
                            None => format!("[ ] {}", s.text(c.line)),
                        })
                        .collect();
                    format!("choices: {}", list.join("  "))
                }
                StoryEvent::Voice(v) => format!("voice {}", n(Space::Sound, v)),
                StoryEvent::Sound(v) => format!("sound {}", n(Space::Sound, v)),
                StoryEvent::DialogueStart(d) => format!("dialogue {} start", n(Space::Dialogue, d)),
                StoryEvent::DialogueEnd(d) => format!("dialogue {} end", n(Space::Dialogue, d)),
                StoryEvent::SequenceStart(q) => format!("sequence {} start", n(Space::Sequence, q)),
                StoryEvent::SequenceEnd { sequence, skipped } => {
                    format!("sequence {} {}", n(Space::Sequence, sequence), if skipped { "skipped" } else { "end" })
                }
                StoryEvent::Camera(c) => format!("camera {}", n(Space::Camera, c)),
                StoryEvent::Anim { actor, anim } => format!("anim {} {}", n(Space::Actor, actor), n(Space::Anim, anim)),
                StoryEvent::Move { actor, point, seconds } => {
                    format!("move {} to {} in {seconds:.1}s", n(Space::Actor, actor), n(Space::Point, point))
                }
                StoryEvent::Fade { out, seconds } => format!("fade {} {seconds:.1}s", if out { "out" } else { "in" }),
                StoryEvent::Control { locked } => format!("control {}", if locked { "locked" } else { "free" }),
                StoryEvent::Prompt { line, disabled: None, .. } => format!("prompt: {}", s.text(line)),
                StoryEvent::Prompt { line, disabled: Some(why), .. } => {
                    format!("prompt: {} (disabled: {})", s.text(line), s.text(why))
                }
                StoryEvent::PromptHidden => continue,
                StoryEvent::HoldCancelled(i) => format!("hold cancelled {}", n(Space::Interactable, i)),
                StoryEvent::Interacted(i) => format!("used {}", n(Space::Interactable, i)),
                StoryEvent::InspectOpen(l) => format!("inspect: {}", s.text(l)),
                StoryEvent::InspectClose => "inspect closed".into(),
                StoryEvent::ItemGiven(i) => format!("item + {}", n(Space::Item, i)),
                StoryEvent::ItemTaken(i) => format!("item - {}", n(Space::Item, i)),
                StoryEvent::Game(g) => format!("event {}", n(Space::Event, g)),
                StoryEvent::Checkpoint(c) => format!("checkpoint {}", n(Space::Checkpoint, c)),
                StoryEvent::Error(code) => format!("error {code}"),
            };
            let _ = writeln!(self.out, "[{:7.2}] {text}", self.steps as f64 / 60.0);
        }
    }

    fn run(&mut self, c: &Command) -> Result<(), (String, String)> {
        let id = |s: &Story, space: Space, name: &str| {
            s.id(space, name).ok_or((format!("unknown {space:?} `{name}`"), "a declared name".to_owned()))
        };
        let count = |seconds: f32| (seconds.clamp(0.0, 600.0) * 60.0).round() as u32;
        match c {
            Command::Lang(l) => {
                if !self.story.set_language(l) {
                    return Err((format!("no language `{l}`"), "a lang/<code>.ron".into()));
                }
            }
            Command::At(p) => {
                self.input.player = *p;
                self.step();
            }
            Command::Look(name, distance) => {
                self.input.look = Some((id(self.story, Space::Interactable, name)?, *distance));
                self.step();
            }
            Command::LookAway => {
                self.input.look = None;
                self.step();
            }
            Command::Press => {
                self.input.use_held = true;
                self.step();
                self.input.use_held = false;
                self.step();
            }
            Command::Hold(t) => {
                self.input.use_held = true;
                (0..count(*t)).for_each(|_| self.step());
                self.input.use_held = false;
                self.step();
            }
            Command::Wait(t) => (0..count(*t)).for_each(|_| self.step()),
            Command::Settle => {
                let mut n = 0;
                self.step();
                while !self.story.idle() && self.story.choices().is_empty() {
                    n += 1;
                    if n > SETTLE_STEPS {
                        return Err(("still running after 600 s".into(), "a story that waits for nothing".into()));
                    }
                    self.step();
                }
            }
            Command::Choose(key) => {
                let found = self
                    .story
                    .choices()
                    .iter()
                    .position(|c| c.disabled.is_none() && self.story.name(Space::Line, c.line) == key);
                let Some(i) = found else {
                    let open: Vec<&str> =
                        self.story.choices().iter().map(|c| self.story.name(Space::Line, c.line)).collect();
                    return Err((format!("choice `{key}` is not selectable"), format!("open: {open:?}")));
                };
                self.input.choose = Some(i);
                self.step();
            }
            Command::Skip => {
                self.input.skip = true;
                self.step();
            }
            Command::Raise(name) => {
                let e = id(self.story, Space::Event, name)?;
                self.story.raise(e);
                self.step();
            }
        }
        Ok(())
    }
}

/// Runs `script` (a RON list of `Command`) on the story. The same script gives the same text.
pub fn play(story: &mut Story, script: &str) -> Result<String, StoryErrors> {
    let fail = |at: String, measured: String, limit: String| {
        StoryErrors(vec![AngineError::new(error::STORY_SCRIPT, at, measured, limit)])
    };
    let commands: Vec<Command> = ron::from_str(script)
        .map_err(|e| fail(format!("script:{}", e.span), e.code.to_string(), "a list of commands".into()))?;
    let mut p = Player { story, input: Input::default(), out: String::new(), steps: 0 };
    for (i, c) in commands.iter().enumerate() {
        if let Err((measured, limit)) = p.run(c) {
            return Err(fail(format!("script command {} {c:?}\n{}", i + 1, p.out), measured, limit));
        }
    }
    let story = &*p.story;
    p.out.push_str("flags:");
    for i in 0..story.flags.len() as u16 {
        let _ = write!(p.out, " {}={}", story.name(Space::Flag, i), story.flag(i));
    }
    p.out.push_str("\nitems:");
    for i in (0..story.items.len() as u16).filter(|&i| story.has_item(i)) {
        let _ = write!(p.out, " {}", story.name(Space::Item, i));
    }
    p.out.push('\n');
    Ok(p.out)
}
