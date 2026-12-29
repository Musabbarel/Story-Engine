//! RON schema. `Cond`, `Action` and `Step` are generic over the name type: `String` in files,
//! `u16` after load.

use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, MapAccess, Visitor};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    pub(crate) fn test(self, a: i32, b: i32) -> bool {
        match self {
            Op::Eq => a == b,
            Op::Ne => a != b,
            Op::Lt => a < b,
            Op::Le => a <= b,
            Op::Gt => a > b,
            Op::Ge => a >= b,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub enum Cond<N = u16> {
    Flag(N),
    Is(N, Op, i32),
    HasItem(N),
    Not(Box<Cond<N>>),
    All(Vec<Cond<N>>),
    Any(Vec<Cond<N>>),
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub enum Action<N: Copy = u16> {
    Set(N, bool),
    SetInt(N, i32),
    Add(N, i32),
    StartDialogue(N),
    StartSequence(N),
    StopSequence(N),
    PlaySound(N),
    Bark(N, N),
    GiveItem(N),
    TakeItem(N),
    Enable(N),
    Disable(N),
    Emit(N),
    Checkpoint(N),
}

#[derive(Clone, Debug, Deserialize)]
pub enum Step<N: Copy = u16> {
    Wait(f32),
    Say(N, N),
    Camera(N),
    Anim(N, N),
    Move(N, N, f32),
    Sound(N),
    FadeOut(f32),
    FadeIn(f32),
    WaitFor(Cond<N>),
    WaitEvent(N),
    WaitDialogue(N),
    Lock,
    Unlock,
    Do(Vec<Action<N>>),
}

/// A name read from a file. Leaked once per load so the generic types stay `Copy`.
#[derive(Clone, Copy, Debug)]
pub struct Name(pub(crate) &'static str);

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // shortcut: leaks a few bytes per name per load; intern in an arena if hot reload matters.
        String::deserialize(d).map(|s| Name(s.leak()))
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub enum FlagDecl {
    Bool(Name, bool),
    Int(Name, i32),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemDecl {
    pub id: Name,
    pub name: Name,
    #[serde(default)]
    pub start: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActorDecl {
    pub id: Name,
    pub name: Name,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundDecl {
    pub id: Name,
    #[serde(default)]
    pub seconds: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum OnInterrupt {
    #[default]
    Resume,
    Restart,
    Drop,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueDecl {
    pub id: Name,
    #[serde(default)]
    pub on_interrupt: OnInterrupt,
    #[serde(default = "one")]
    pub priority: u8,
    pub nodes: Vec<NodeDecl>,
}

fn one() -> u8 {
    1
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDecl {
    pub id: Name,
    #[serde(default)]
    pub speaker: Option<Name>,
    #[serde(default)]
    pub line: Option<Name>,
    #[serde(default)]
    pub voice: Option<Name>,
    #[serde(default)]
    pub duration: Option<f32>,
    #[serde(default)]
    pub once: bool,
    #[serde(default)]
    pub r#do: Vec<Action<Name>>,
    #[serde(default)]
    pub branches: Vec<BranchDecl>,
    #[serde(default)]
    pub next: Option<Name>,
    #[serde(default)]
    pub choices: Vec<ChoiceDecl>,
    #[serde(default)]
    pub timeout: Option<TimeoutDecl>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchDecl {
    pub when: Cond<Name>,
    pub next: Name,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceDecl {
    pub line: Name,
    #[serde(default)]
    pub when: Option<Cond<Name>>,
    /// Reason shown when `when` is false. Without it the choice is hidden.
    #[serde(default)]
    pub disabled: Option<Name>,
    #[serde(default)]
    pub once: bool,
    #[serde(default)]
    pub r#do: Vec<Action<Name>>,
    #[serde(default)]
    pub next: Option<Name>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeoutDecl {
    pub seconds: f32,
    pub choice: Name,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Shape {
    Box { min: [f32; 3], max: [f32; 3] },
    Sphere { center: [f32; 3], radius: f32 },
}

impl Shape {
    pub(crate) fn contains(&self, p: [f32; 3]) -> bool {
        match *self {
            Shape::Box { min, max } => (0..3).all(|i| p[i] >= min[i] && p[i] <= max[i]),
            Shape::Sphere { center, radius } => {
                let d: [f32; 3] = std::array::from_fn(|i| p[i] - center[i]);
                // Box reject first: most volumes are far away.
                d.iter().all(|v| v.abs() <= radius) && d.iter().map(|v| v * v).sum::<f32>() <= radius * radius
            }
        }
    }

    pub(crate) fn valid(&self) -> bool {
        match *self {
            Shape::Box { min, max } => (0..3).all(|i| min[i].is_finite() && max[i].is_finite() && min[i] < max[i]),
            Shape::Sphere { center, radius } => center.iter().all(|v| v.is_finite()) && radius > 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub enum On {
    Enter(Shape),
    Exit(Shape),
    Flag(Name),
    Timer(f32),
    Event(Name),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerDecl {
    pub id: Name,
    pub on: On,
    #[serde(default)]
    pub when: Option<Cond<Name>>,
    pub r#do: Vec<Action<Name>>,
    /// Absent: fires once. Present: repeats after this many seconds of cooldown.
    #[serde(default)]
    pub repeat: Option<f32>,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Deserialize)]
pub enum Kind {
    Press,
    Hold(f32),
    Inspect(Name),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractDecl {
    pub id: Name,
    pub prompt: Name,
    pub distance: f32,
    pub kind: Kind,
    #[serde(default)]
    pub when: Option<Cond<Name>>,
    #[serde(default)]
    pub disabled: Option<Name>,
    #[serde(default)]
    pub r#do: Vec<Action<Name>>,
    #[serde(default)]
    pub once: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SequenceDecl {
    pub id: Name,
    #[serde(default = "yes")]
    pub skippable: bool,
    pub tracks: Vec<Vec<Step<Name>>>,
}

/// All tunable limits. Defaults live only here.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StoryConfig {
    pub fallback: String,
    /// 40 x 2: Game Accessibility Guidelines.
    pub chars_per_line: u32,
    pub lines_per_page: u32,
    /// Reading speed, characters per second (Netflix children's limit; adults 20).
    pub reading_cps: f32,
    /// Netflix: one subtitle stays between 5/6 s and 7 s.
    pub min_seconds: f32,
    pub max_seconds: f32,
    /// Blank time between two subtitles. Our choice, no source.
    pub gap_seconds: f32,
    /// Extra time after the reading time. Our choice, no source.
    pub hold_seconds: f32,
    /// For the UI layer, not used here: smallest font height at 1080p.
    pub min_font_px_1080p: u32,
    /// For the UI layer, not used here: opacity of the box behind the text (0..=1).
    pub box_alpha: f32,
    /// Accessibility: every `Hold` interaction acts as `Press`.
    pub hold_as_press: bool,
    pub subtitle_queue: u32,
    pub dialogue_stack: u32,
    /// Actions, dialogue nodes and sequence steps allowed in one step before E0614.
    pub max_actions_per_step: u32,
    pub event_capacity: u32,
}

impl Default for StoryConfig {
    fn default() -> Self {
        Self {
            fallback: "en".into(),
            chars_per_line: 40,
            lines_per_page: 2,
            reading_cps: 17.0,
            min_seconds: 5.0 / 6.0,
            max_seconds: 7.0,
            gap_seconds: 0.1,
            hold_seconds: 0.5,
            min_font_px_1080p: 46,
            box_alpha: 0.6,
            hold_as_press: false,
            subtitle_queue: 8,
            dialogue_stack: 4,
            max_actions_per_step: 256,
            event_capacity: 256,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StoryFile {
    pub config: Option<StoryConfig>,
    pub flags: Vec<FlagDecl>,
    /// Names of player-visible strings the game sets at run time, usable as `{name}` in texts.
    pub texts: Vec<Name>,
    pub items: Vec<ItemDecl>,
    pub actors: Vec<ActorDecl>,
    pub sounds: Vec<SoundDecl>,
    pub cameras: Vec<Name>,
    pub animations: Vec<Name>,
    pub points: Vec<Name>,
    pub events: Vec<Name>,
    pub dialogues: Vec<DialogueDecl>,
    pub triggers: Vec<TriggerDecl>,
    pub interactables: Vec<InteractDecl>,
    pub sequences: Vec<SequenceDecl>,
    /// Save migration: (old name, new name).
    pub renamed: Vec<(Name, Name)>,
    /// Save migration: names that may be dropped from old saves.
    pub removed: Vec<Name>,
}

/// A language table. A list of pairs so duplicate keys are seen instead of overwritten.
pub(crate) struct Table(pub Vec<(String, String)>);

impl<'de> Deserialize<'de> for Table {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Table;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of text key to text")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut m: A) -> Result<Table, A::Error> {
                let mut out = Vec::new();
                while let Some(e) = m.next_entry()? {
                    out.push(e);
                }
                Ok(Table(out))
            }
        }
        d.deserialize_map(V)
    }
}
