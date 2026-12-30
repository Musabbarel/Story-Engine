//! Input: action map, per-fixed-step sampling, recording and replay.
//!
//! Flow: window/gamepad events -> `RawEvent` (edge conversion, the only code that touches winit/gilrs
//! types) -> `InputSampler::apply` -> once per fixed step `InputSampler::sample` -> `StepInput`.
//! The simulation reads only `StepInput`, so it can be driven by a recording instead of devices.
//!
//! Semantics, per action, per step:
//! * `held`: some bound source is down at the sample, or went down since the last sample.
//! * `pressed` / `released`: `held` changed since the previous step.
//! * A press and release between two samples is not lost: that step reports pressed + held, the next
//!   step reports released. At most one press edge per action per step: release and re-press inside one
//!   step interval while the action was already held shows as a plain hold.
//! * With several steps in one frame, events are consumed by the first step; later steps see no new
//!   events (mouse motion is 0, edges are false).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::error::{self, EngineError};

pub const MAX_ACTIONS: usize = 64;
pub const MAX_AXES: usize = 8;
const DEFAULT_DEADZONE: f32 = 0.15;

// ------------------------------------------------------------------ names

macro_rules! names {
    ($(#[$m:meta])* $name:ident { $($v:ident),* $(,)? } count $count:ident) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $($v),* }
        pub const $count: usize = [$($name::$v),*].len();
    };
}

names!(
    /// Physical key position; names match winit's `KeyCode`.
    Key {
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM,
        KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
        Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
        ArrowUp, ArrowDown, ArrowLeft, ArrowRight,
        Space, Enter, Escape, Tab, Backspace,
        ShiftLeft, ShiftRight, ControlLeft, ControlRight, AltLeft, AltRight,
        F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
    } count KEY_COUNT
);
names!(MouseButton { Left, Right, Middle, Back, Forward } count MOUSE_BUTTON_COUNT);
names!(
    /// Gamepad button; names match gilrs `Button`.
    PadButton {
        South, East, North, West, LeftTrigger, LeftTrigger2, RightTrigger, RightTrigger2,
        Select, Start, Mode, LeftThumb, RightThumb, DPadUp, DPadDown, DPadLeft, DPadRight,
    } count PAD_BUTTON_COUNT
);
names!(
    /// Gamepad axis; names match gilrs `Axis`.
    PadAxis { LeftStickX, LeftStickY, RightStickX, RightStickY, LeftZ, RightZ, DPadX, DPadY }
    count PAD_AXIS_COUNT
);

names!(
    /// One notch of the mouse wheel.
    Wheel { Up, Down } count WHEEL_COUNT
);

/// A button-like source usable for an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Key(Key),
    Mouse(MouseButton),
    Pad(PadButton),
    Wheel(Wheel),
}

const SRC_MOUSE: usize = KEY_COUNT;
const SRC_PAD: usize = SRC_MOUSE + MOUSE_BUTTON_COUNT;
const SRC_WHEEL: usize = SRC_PAD + PAD_BUTTON_COUNT;
const SRC_COUNT: usize = SRC_WHEEL + WHEEL_COUNT;

impl Button {
    fn source(self) -> usize {
        match self {
            Button::Key(k) => k as usize,
            Button::Mouse(m) => SRC_MOUSE + m as usize,
            Button::Pad(p) => SRC_PAD + p as usize,
            Button::Wheel(w) => SRC_WHEEL + w as usize,
        }
    }
}

fn default_deadzone() -> f32 {
    DEFAULT_DEADZONE
}
fn one() -> f32 {
    1.0
}

/// One contribution to an axis.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum AxisBinding {
    /// -1 while `neg` is held, +1 while `pos` is held.
    Keys { neg: Key, pos: Key },
    /// Stick or trigger axis with a deadzone (rescaled so the output starts at 0 past the deadzone).
    Pad {
        axis: PadAxis,
        #[serde(default = "default_deadzone")]
        deadzone: f32,
    },
    /// Mouse motion summed over the step, times `scale`. Not clamped.
    MouseX {
        #[serde(default = "one")]
        scale: f32,
    },
    MouseY {
        #[serde(default = "one")]
        scale: f32,
    },
}

/// The RON file schema.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputConfig {
    #[serde(default)]
    pub actions: BTreeMap<String, Vec<Button>>,
    #[serde(default)]
    pub axes: BTreeMap<String, Vec<AxisBinding>>,
}

// -------------------------------------------------------------- action map

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ActionId(u16);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AxisId(u16);

#[derive(Clone, Copy, Debug)]
enum AxisSrc {
    Keys(usize, usize),
    Pad(usize, f32),
    MouseX(f32),
    MouseY(f32),
}

/// Validated, compiled bindings. Ids follow the sorted order of the names.
#[derive(Clone, Debug)]
pub struct ActionMap {
    action_names: Vec<String>,
    axis_names: Vec<String>,
    actions: Vec<Vec<usize>>,
    axes: Vec<Vec<AxisSrc>>,
    config: InputConfig,
}

fn bad(info: &'static error::ErrorInfo, subject: String, measured: String, limit: &str) -> EngineError {
    EngineError::new(info, subject, measured, limit)
}

impl ActionMap {
    /// Compiles a config. `origin` (usually the file name) is used in error messages.
    pub fn from_config(cfg: &InputConfig, origin: &str) -> Result<Self, EngineError> {
        if cfg.actions.len() > MAX_ACTIONS {
            return Err(bad(
                error::INPUT_TOO_MANY,
                origin.into(),
                format!("{} actions", cfg.actions.len()),
                "at most 64 actions",
            ));
        }
        if cfg.axes.len() > MAX_AXES {
            return Err(bad(
                error::INPUT_TOO_MANY,
                origin.into(),
                format!("{} axes", cfg.axes.len()),
                "at most 8 axes",
            ));
        }
        let mut owner: BTreeMap<usize, &str> = BTreeMap::new();
        let mut actions = Vec::new();
        for (name, list) in &cfg.actions {
            let at = format!("{origin}: action \"{name}\"");
            if name.is_empty() || list.is_empty() {
                return Err(bad(
                    error::INPUT_BINDING_EMPTY,
                    at,
                    "0 bindings or empty name".into(),
                    "at least 1 binding",
                ));
            }
            let mut srcs = Vec::new();
            for b in list {
                let s = b.source();
                if srcs.contains(&s) {
                    return Err(bad(error::INPUT_BINDING_DUPLICATE, at, format!("{b:?} twice"), "each binding once"));
                }
                if let Some(other) = owner.insert(s, name) {
                    return Err(bad(
                        error::INPUT_BINDING_CONFLICT,
                        at,
                        format!("{b:?} also bound to \"{other}\""),
                        "one action per binding",
                    ));
                }
                srcs.push(s);
            }
            actions.push(srcs);
        }
        let mut axes = Vec::new();
        for (name, list) in &cfg.axes {
            let at = format!("{origin}: axis \"{name}\"");
            if name.is_empty() || list.is_empty() {
                return Err(bad(
                    error::INPUT_BINDING_EMPTY,
                    at,
                    "0 bindings or empty name".into(),
                    "at least 1 binding",
                ));
            }
            let mut srcs = Vec::new();
            for (i, b) in list.iter().enumerate() {
                if list[..i].contains(b) {
                    return Err(bad(error::INPUT_BINDING_DUPLICATE, at, format!("{b:?} twice"), "each binding once"));
                }
                srcs.push(match *b {
                    AxisBinding::Keys { neg, pos } if neg == pos => {
                        return Err(bad(
                            error::INPUT_VALUE_OUT_OF_RANGE,
                            at,
                            format!("neg = pos = {neg:?}"),
                            "two different keys",
                        ));
                    }
                    AxisBinding::Keys { neg, pos } => AxisSrc::Keys(neg as usize, pos as usize),
                    AxisBinding::Pad { axis, deadzone } => {
                        if !(0.0..1.0).contains(&deadzone) {
                            return Err(bad(
                                error::INPUT_VALUE_OUT_OF_RANGE,
                                at,
                                format!("deadzone {deadzone}"),
                                "0.0 <= deadzone < 1.0",
                            ));
                        }
                        AxisSrc::Pad(axis as usize, deadzone)
                    }
                    AxisBinding::MouseX { scale } | AxisBinding::MouseY { scale } if !scale.is_finite() => {
                        return Err(bad(
                            error::INPUT_VALUE_OUT_OF_RANGE,
                            at,
                            format!("scale {scale}"),
                            "finite number",
                        ));
                    }
                    AxisBinding::MouseX { scale } => AxisSrc::MouseX(scale),
                    AxisBinding::MouseY { scale } => AxisSrc::MouseY(scale),
                });
            }
            axes.push(srcs);
        }
        Ok(Self {
            action_names: cfg.actions.keys().cloned().collect(),
            axis_names: cfg.axes.keys().cloned().collect(),
            actions,
            axes,
            config: cfg.clone(),
        })
    }

    /// Parses RON text. Syntax and schema errors report line and column.
    pub fn from_ron_str(text: &str, origin: &str) -> Result<Self, EngineError> {
        let cfg: InputConfig = crate::core::data_ron().from_str(text).map_err(|e| {
            bad(error::INPUT_FILE_INVALID, origin.into(), e.to_string(), "valid RON, see docs/ai/input.md")
        })?;
        Self::from_config(&cfg, origin)
    }

    pub fn load(path: &Path) -> Result<Self, EngineError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            bad(error::INPUT_FILE_UNREADABLE, path.display().to_string(), e.to_string(), "readable file")
        })?;
        Self::from_ron_str(&text, &path.display().to_string())
    }

    /// What it was made from, for `SaveStore::load_settings`.
    pub fn config(&self) -> &InputConfig {
        &self.config
    }

    /// Looks up an action id. Do this once at setup, not every step.
    pub fn action(&self, name: &str) -> Option<ActionId> {
        self.action_names.iter().position(|n| n == name).map(|i| ActionId(i as u16))
    }

    pub fn axis(&self, name: &str) -> Option<AxisId> {
        self.axis_names.iter().position(|n| n == name).map(|i| AxisId(i as u16))
    }

    pub fn action_names(&self) -> &[String] {
        &self.action_names
    }

    pub fn axis_names(&self) -> &[String] {
        &self.axis_names
    }
}

// ------------------------------------------------------------ step input

/// Maps NaN to 0 and infinities to +-`f32::MAX`. The single place that keeps `StepInput` finite
/// (a non-finite value would be written as JSON `null` and break replay).
fn finite_f32(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(-f32::MAX, f32::MAX) }
}

/// Input of one fixed step. Plain data: `Copy`, no heap, comparable.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepInput {
    pub held: u64,
    pub pressed: u64,
    pub released: u64,
    pub axes: [f32; MAX_AXES],
}

impl StepInput {
    pub fn held(&self, a: ActionId) -> bool {
        self.held >> a.0 & 1 == 1
    }
    pub fn pressed(&self, a: ActionId) -> bool {
        self.pressed >> a.0 & 1 == 1
    }
    pub fn released(&self, a: ActionId) -> bool {
        self.released >> a.0 & 1 == 1
    }
    pub fn axis(&self, a: AxisId) -> f32 {
        self.axes[a.0 as usize]
    }
}

/// Device-independent event. Build these at the edge from winit or gilrs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RawEvent {
    Key {
        key: Key,
        down: bool,
    },
    Mouse {
        button: MouseButton,
        down: bool,
    },
    /// Relative motion in device units.
    MouseMotion {
        dx: f32,
        dy: f32,
    },
    Pad {
        button: PadButton,
        down: bool,
    },
    PadAxis {
        axis: PadAxis,
        value: f32,
    },
    /// Wheel turn in notches, positive away from the player. Parts of a notch add up.
    Wheel {
        notches: f32,
    },
}

pub struct InputSampler {
    map: ActionMap,
    down: [bool; SRC_COUNT],
    /// Went down since the last sample (survives a release before the sample).
    went_down: [bool; SRC_COUNT],
    pad_axes: [f32; PAD_AXIS_COUNT],
    mouse: [f32; 2],
    /// Wheel turn short of a whole notch.
    wheel: f32,
    prev_held: u64,
    /// Actions that switch on and off with each press, and which of them are on.
    toggles: u64,
    latched: u64,
}

impl InputSampler {
    pub fn new(map: ActionMap) -> Self {
        Self {
            map,
            down: [false; SRC_COUNT],
            went_down: [false; SRC_COUNT],
            pad_axes: [0.0; PAD_AXIS_COUNT],
            mouse: [0.0; 2],
            wheel: 0.0,
            prev_held: 0,
            toggles: 0,
            latched: 0,
        }
    }

    pub fn map(&self) -> &ActionMap {
        &self.map
    }

    /// Swaps in new bindings (rebinding). Held state is reset so nothing sticks. Toggles stay with their
    /// bit, so set them again if the action names change.
    pub fn set_map(&mut self, map: ActionMap) {
        let (toggles, latched) = (self.toggles, self.latched);
        *self = Self { toggles, latched, ..Self::new(map) };
    }

    /// Makes a press of `action` switch it on and the next one off, instead of on only while held. The
    /// sampled and recorded steps carry the result, so a replay does not depend on this setting.
    pub fn set_toggle(&mut self, action: ActionId, toggle: bool) {
        let bit = 1 << action.0;
        self.toggles = if toggle { self.toggles | bit } else { self.toggles & !bit };
        self.latched &= self.toggles;
    }

    /// Switches every toggle off, for a new or loaded game.
    pub fn release_toggles(&mut self) {
        self.latched = 0;
    }

    fn set(&mut self, src: usize, down: bool) {
        if down && !self.down[src] {
            self.went_down[src] = true;
        }
        self.down[src] = down;
    }

    /// Feeds one event. Never allocates.
    pub fn apply(&mut self, ev: RawEvent) {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        match ev {
            RawEvent::Key { key, down } => self.set(key as usize, down),
            RawEvent::Mouse { button, down } => self.set(SRC_MOUSE + button as usize, down),
            RawEvent::Pad { button, down } => self.set(SRC_PAD + button as usize, down),
            RawEvent::MouseMotion { dx, dy } => {
                // Saturate instead of overflowing to infinity.
                self.mouse[0] = (self.mouse[0] + finite(dx)).clamp(-f32::MAX, f32::MAX);
                self.mouse[1] = (self.mouse[1] + finite(dy)).clamp(-f32::MAX, f32::MAX);
            }
            RawEvent::PadAxis { axis, value } => self.pad_axes[axis as usize] = finite(value).clamp(-1.0, 1.0),
            RawEvent::Wheel { notches } => {
                // Turning back drops what was left of the other direction.
                let kept = if self.wheel * notches < 0.0 { 0.0 } else { self.wheel };
                self.wheel = kept + finite(notches).clamp(-100.0, 100.0);
                if self.wheel.abs() >= 1.0 {
                    let way = if self.wheel > 0.0 { Wheel::Up } else { Wheel::Down };
                    self.went_down[SRC_WHEEL + way as usize] = true;
                    self.wheel = self.wheel.fract();
                }
            }
        }
    }

    /// Call once per fixed step. Consumes the events applied since the previous call. Never allocates.
    pub fn sample(&mut self) -> StepInput {
        let active = |s: &Self, i: usize| s.down[i] || s.went_down[i];
        let mut out = StepInput::default();
        // A notch is a whole press, also right after the one in the step before.
        let mut notched = 0u64;
        for (i, srcs) in self.map.actions.iter().enumerate() {
            let bit = 1 << i;
            if self.toggles & bit != 0 {
                if srcs.iter().any(|&s| self.went_down[s]) {
                    self.latched ^= bit;
                }
                out.held |= self.latched & bit;
                continue;
            }
            if srcs.iter().any(|&s| active(self, s)) {
                out.held |= bit;
            }
            if srcs.iter().any(|&s| s >= SRC_WHEEL && self.went_down[s]) {
                notched |= bit;
            }
        }
        out.pressed = out.held & !self.prev_held | notched;
        out.released = self.prev_held & !out.held;
        self.prev_held = out.held;
        for (i, srcs) in self.map.axes.iter().enumerate() {
            let (mut digital, mut mouse) = (0.0f32, 0.0f32);
            for src in srcs {
                match *src {
                    AxisSrc::Keys(n, p) => digital += f32::from(active(self, p)) - f32::from(active(self, n)),
                    AxisSrc::Pad(a, dz) => {
                        let v = self.pad_axes[a];
                        if v.abs() > dz {
                            digital += v.signum() * (v.abs() - dz) / (1.0 - dz);
                        }
                    }
                    AxisSrc::MouseX(k) => mouse += self.mouse[0] * k,
                    AxisSrc::MouseY(k) => mouse += self.mouse[1] * k,
                }
            }
            out.axes[i] = finite_f32(digital.clamp(-1.0, 1.0) + mouse);
        }
        self.went_down = [false; SRC_COUNT];
        self.mouse = [0.0; 2];
        out
    }
}

// ------------------------------------------------------ recording / replay

const FORMAT: &str = "story-engine-input";
const VERSION: u32 = 1;

/// Fixed-capacity recorder. When full it keeps the earliest steps, drops later ones and counts them
/// (`lost`); `save` marks the file as truncated. It never allocates after `new`.
pub struct Recorder {
    steps: Vec<StepInput>,
    cap: usize,
    lost: u64,
}

impl Recorder {
    pub fn new(capacity_steps: usize) -> Self {
        Self { steps: Vec::with_capacity(capacity_steps), cap: capacity_steps, lost: 0 }
    }

    /// Returns false (and counts a lost step) when the buffer is full.
    pub fn record(&mut self, mut s: StepInput) -> bool {
        if self.steps.len() < self.cap {
            s.axes = s.axes.map(finite_f32); // the public fields could hold NaN; the file must stay loadable
            self.steps.push(s);
            true
        } else {
            self.lost += 1;
            false
        }
    }

    pub fn len(&self) -> usize {
        self.steps.len()
    }
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
    pub fn lost(&self) -> u64 {
        self.lost
    }
    pub fn steps(&self) -> &[StepInput] {
        &self.steps
    }

    /// Text format: a JSON header line, then one JSON array per step: `[held,pressed,released,[axes]]`.
    pub fn to_text(&self, map: &ActionMap) -> String {
        let header = serde_json::json!({
            "format": FORMAT, "version": VERSION,
            "actions": map.action_names, "axes": map.axis_names,
            "steps": self.steps.len(), "lost_steps": self.lost, "truncated": self.lost > 0,
        });
        let mut out = header.to_string();
        for s in &self.steps {
            out.push('\n');
            out.push_str(&serde_json::json!([s.held, s.pressed, s.released, s.axes]).to_string());
        }
        out.push('\n');
        out
    }

    pub fn save(&self, path: &Path, map: &ActionMap) -> Result<(), EngineError> {
        std::fs::write(path, self.to_text(map))
            .map_err(|e| bad(error::RECORDING_FILE_FAILED, path.display().to_string(), e.to_string(), "writable file"))
    }
}

/// Plays a recording back, one `StepInput` per fixed step.
pub struct Replayer {
    steps: Vec<StepInput>,
    pos: usize,
}

impl Replayer {
    pub fn load(path: &Path, map: &ActionMap) -> Result<Self, EngineError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            bad(error::RECORDING_FILE_FAILED, path.display().to_string(), e.to_string(), "readable file")
        })?;
        Self::from_text(&text, map, &path.display().to_string())
    }

    /// Validates the header against `map`: same action and axis names, same step count.
    pub fn from_text(text: &str, map: &ActionMap, origin: &str) -> Result<Self, EngineError> {
        let inv = |m: String, l: &str| bad(error::RECORDING_INVALID, origin.into(), m, l);
        let mut lines = text.lines();
        let header: serde_json::Value = lines
            .next()
            .and_then(|l| serde_json::from_str(l).ok())
            .ok_or_else(|| inv("missing or unparsable header line".into(), "JSON header on line 1"))?;
        if header["format"] != FORMAT || header["version"] != VERSION {
            return Err(inv(
                format!("format {} version {}", header["format"], header["version"]),
                "story-engine-input version 1",
            ));
        }
        // Every header field must be present with the right type; nothing is silently skipped.
        let names = |key: &str| -> Result<Vec<String>, EngineError> {
            header[key]
                .as_array()
                .and_then(|a| a.iter().map(|v| v.as_str().map(String::from)).collect())
                .ok_or_else(|| inv(format!("`{key}` is {}", header[key]), "array of strings"))
        };
        let (actions, axes) = (names("actions")?, names("axes")?);
        let lost = header["lost_steps"]
            .as_u64()
            .ok_or_else(|| inv(format!("`lost_steps` is {}", header["lost_steps"]), "non-negative integer"))?;
        if header["truncated"].as_bool() != Some(lost > 0) {
            return Err(inv(
                format!("`truncated` is {} with lost_steps {lost}", header["truncated"]),
                "boolean, true exactly when lost_steps > 0",
            ));
        }
        // By name, so a recording made before an action or axis was added still plays: the new ones stay idle.
        let places = |recorded: &[String], known: &[String]| -> Option<Vec<usize>> {
            recorded.iter().map(|n| known.iter().position(|k| k == n)).collect()
        };
        let (Some(action_at), Some(axis_at)) = (places(&actions, &map.action_names), places(&axes, &map.axis_names))
        else {
            return Err(inv(
                format!("actions {actions:?} axes {axes:?}"),
                &format!("actions {:?} axes {:?}", map.action_names, map.axis_names),
            ));
        };
        let mut steps = Vec::new();
        for (n, line) in lines.enumerate() {
            let (held, pressed, released, axes): (u64, u64, u64, [f32; MAX_AXES]) = serde_json::from_str(line)
                .map_err(|e| inv(format!("step line {}: {e}", n + 2), "[held,pressed,released,[8 axes]]"))?;
            // Bits or axes beyond what the bindings define can only come from a corrupt or foreign file.
            let used_bits = if actions.len() >= 64 { u64::MAX } else { (1u64 << actions.len()) - 1 };
            if (held | pressed | released) & !used_bits != 0 || axes[axis_at.len()..].iter().any(|&v| v != 0.0) {
                return Err(inv(
                    format!("step line {} uses undefined actions or axes", n + 2),
                    "only defined actions and axes",
                ));
            }
            let moved =
                |bits: u64| action_at.iter().enumerate().fold(0, |out, (from, &to)| out | (bits >> from & 1) << to);
            let mut placed = [0.0; MAX_AXES];
            for (from, &to) in axis_at.iter().enumerate() {
                placed[to] = axes[from];
            }
            steps.push(StepInput {
                held: moved(held),
                pressed: moved(pressed),
                released: moved(released),
                axes: placed,
            });
        }
        let declared = header["steps"].as_u64().unwrap_or(u64::MAX);
        if declared != steps.len() as u64 {
            return Err(inv(format!("{} step lines", steps.len()), &format!("{declared} as declared in the header")));
        }
        Ok(Self { steps, pos: 0 })
    }

    /// The next recorded step, or `None` at the end.
    pub fn next_step(&mut self) -> Option<StepInput> {
        let s = self.steps.get(self.pos).copied();
        self.pos += usize::from(s.is_some());
        s
    }

    pub fn remaining(&self) -> usize {
        self.steps.len() - self.pos
    }
    pub fn rewind(&mut self) {
        self.pos = 0;
    }
}

// ---------------------------------------------------------------- edges

macro_rules! convert {
    ($fn_name:ident, $from:ty, $to:ident, [$($v:ident),* $(,)?]) => {
        fn $fn_name(v: $from) -> Option<$to> {
            match v { $(<$from>::$v => Some($to::$v),)* _ => None }
        }
    };
}

convert!(
    key_from_winit,
    winit::keyboard::KeyCode,
    Key,
    [
        KeyA,
        KeyB,
        KeyC,
        KeyD,
        KeyE,
        KeyF,
        KeyG,
        KeyH,
        KeyI,
        KeyJ,
        KeyK,
        KeyL,
        KeyM,
        KeyN,
        KeyO,
        KeyP,
        KeyQ,
        KeyR,
        KeyS,
        KeyT,
        KeyU,
        KeyV,
        KeyW,
        KeyX,
        KeyY,
        KeyZ,
        Digit0,
        Digit1,
        Digit2,
        Digit3,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        ArrowUp,
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        Space,
        Enter,
        Escape,
        Tab,
        Backspace,
        ShiftLeft,
        ShiftRight,
        ControlLeft,
        ControlRight,
        AltLeft,
        AltRight,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
    ]
);
convert!(
    button_from_gilrs,
    gilrs::Button,
    PadButton,
    [
        South,
        East,
        North,
        West,
        LeftTrigger,
        LeftTrigger2,
        RightTrigger,
        RightTrigger2,
        Select,
        Start,
        Mode,
        LeftThumb,
        RightThumb,
        DPadUp,
        DPadDown,
        DPadLeft,
        DPadRight,
    ]
);
convert!(
    axis_from_gilrs,
    gilrs::Axis,
    PadAxis,
    [LeftStickX, LeftStickY, RightStickX, RightStickY, LeftZ, RightZ, DPadX, DPadY,]
);

const PIXELS_PER_NOTCH: f32 = 40.0;

/// winit edge: converts window and device events. Call from `window_event` / `device_event`.
pub mod winit_edge {
    use super::*;
    use winit::event::{DeviceEvent, ElementState, MouseScrollDelta, WindowEvent};
    use winit::keyboard::PhysicalKey;

    pub fn from_window_event(e: &WindowEvent) -> Option<RawEvent> {
        match e {
            WindowEvent::KeyboardInput { event, .. } if !event.repeat => {
                let PhysicalKey::Code(code) = event.physical_key else { return None };
                Some(RawEvent::Key { key: key_from_winit(code)?, down: event.state == ElementState::Pressed })
            }
            WindowEvent::MouseInput { state, button, .. } => {
                use winit::event::MouseButton as W;
                let button = match button {
                    W::Left => MouseButton::Left,
                    W::Right => MouseButton::Right,
                    W::Middle => MouseButton::Middle,
                    W::Back => MouseButton::Back,
                    W::Forward => MouseButton::Forward,
                    W::Other(_) => return None,
                };
                Some(RawEvent::Mouse { button, down: *state == ElementState::Pressed })
            }
            WindowEvent::MouseWheel { delta, .. } => Some(RawEvent::Wheel {
                notches: match delta {
                    MouseScrollDelta::LineDelta(_, y) => *y,
                    // Touchpads report pixels.
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / PIXELS_PER_NOTCH,
                },
            }),
            _ => None,
        }
    }

    /// Raw relative mouse motion (needs the cursor grabbed to be useful in a first-person game).
    pub fn from_device_event(e: &DeviceEvent) -> Option<RawEvent> {
        match e {
            DeviceEvent::MouseMotion { delta } => {
                Some(RawEvent::MouseMotion { dx: delta.0 as f32, dy: delta.1 as f32 })
            }
            _ => None,
        }
    }

    pub fn key(code: winit::keyboard::KeyCode) -> Option<Key> {
        key_from_winit(code)
    }
}

/// gilrs edge. All connected pads feed the same state. gilrs may allocate internally on hot-plug,
/// so `poll` is not covered by the zero-allocation guarantee of `apply`/`sample`.
pub struct GamepadPoller {
    gilrs: gilrs::Gilrs,
}

impl GamepadPoller {
    pub fn new() -> Result<Self, EngineError> {
        let gilrs = gilrs::Gilrs::new()
            .map_err(|e| bad(error::GAMEPAD_UNAVAILABLE, "gilrs".into(), e.to_string(), "backend starts"))?;
        Ok(Self { gilrs })
    }

    pub fn poll(&mut self, sampler: &mut InputSampler) {
        use gilrs::EventType as E;
        while let Some(gilrs::Event { event, .. }) = self.gilrs.next_event() {
            let raw = match event {
                E::ButtonPressed(b, _) => button_from_gilrs(b).map(|button| RawEvent::Pad { button, down: true }),
                E::ButtonReleased(b, _) => button_from_gilrs(b).map(|button| RawEvent::Pad { button, down: false }),
                E::AxisChanged(a, value, _) => axis_from_gilrs(a).map(|axis| RawEvent::PadAxis { axis, value }),
                _ => None,
            };
            if let Some(raw) = raw {
                sampler.apply(raw);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::measure::{section_begin, section_end};

    const RON: &str = r#"(
        actions: { "jump": [Key(Space), Pad(South)], "fire": [Mouse(Left)] },
        axes: {
            "move_x": [Keys(neg: KeyA, pos: KeyD), Pad(axis: LeftStickX)],
            "look_x": [MouseX(scale: 0.5)],
        },
    )"#;

    fn map() -> ActionMap {
        ActionMap::from_ron_str(RON, "test.ron").unwrap()
    }

    fn code(r: Result<ActionMap, EngineError>) -> &'static str {
        r.unwrap_err().info.code
    }

    #[test]
    fn parses_and_resolves_names() {
        let m = map();
        assert_eq!(m.action_names(), ["fire", "jump"]);
        assert!(m.action("jump").is_some() && m.action("nope").is_none());
        assert!(m.axis("move_x").is_some());
    }

    #[test]
    fn validation_errors_have_codes() {
        let c = |s: &str| code(ActionMap::from_ron_str(s, "t.ron"));
        assert_eq!(c("(actions: { \"a\": [Key(Banana)] })"), "E0202");
        assert_eq!(c("(actions: { \"a\": [Key(Space)], oops: 1 })"), "E0202");
        assert_eq!(c("(actions: { \"a\": [] })"), "E0203");
        assert_eq!(c("(actions: { \"a\": [Key(Space), Key(Space)] })"), "E0204");
        assert_eq!(c("(actions: { \"a\": [Key(Space)], \"b\": [Key(Space)] })"), "E0205");
        assert_eq!(c("(axes: { \"x\": [Pad(axis: LeftStickX, deadzone: 1.0)] })"), "E0207");
        assert_eq!(c("(axes: { \"x\": [Keys(neg: KeyA, pos: KeyA)] })"), "E0207");
        assert_eq!(c("(axes: { \"x\": [MouseX(scale: inf)] })"), "E0207");
        let many: String = (0..65).map(|i| format!("\"a{i}\": [],")).collect();
        assert_eq!(c(&format!("(actions: {{ {many} }})")), "E0206");
        let e = ActionMap::from_ron_str("(actions: { \"a\": [Key(Banana)] })", "t.ron").unwrap_err();
        assert!(e.measured.contains("Banana") && e.measured.contains(':'), "{}", e.measured);
        assert_eq!(code(ActionMap::load(Path::new("/nonexistent/x.ron"))), "E0201");
    }

    #[test]
    fn tap_between_steps_is_not_lost() {
        let mut s = InputSampler::new(map());
        let jump = s.map().action("jump").unwrap();
        s.apply(RawEvent::Key { key: Key::Space, down: true });
        s.apply(RawEvent::Key { key: Key::Space, down: false });
        let a = s.sample();
        assert!(a.pressed(jump) && a.held(jump) && !a.released(jump));
        let b = s.sample();
        assert!(b.released(jump) && !b.held(jump) && !b.pressed(jump));
        assert_eq!(s.sample().held, 0);
    }

    #[test]
    fn hold_gives_one_press_then_held_then_one_release() {
        let mut s = InputSampler::new(map());
        let fire = s.map().action("fire").unwrap();
        s.apply(RawEvent::Mouse { button: MouseButton::Left, down: true });
        let a = s.sample();
        let b = s.sample();
        s.apply(RawEvent::Mouse { button: MouseButton::Left, down: false });
        let c = s.sample();
        assert!(a.pressed(fire) && !b.pressed(fire) && b.held(fire) && c.released(fire) && !c.held(fire));
    }

    #[test]
    fn wheel_notches_are_presses_and_toggles_latch() {
        let text = r#"(actions: { "next": [Wheel(Down)], "prev": [Wheel(Up)], "crouch": [Key(KeyC)] })"#;
        let map = ActionMap::from_ron_str(text, "t.ron").unwrap();
        let [next, prev, crouch] = ["next", "prev", "crouch"].map(|n| map.action(n).unwrap());
        let mut s = InputSampler::new(map);
        // A notch in each of two steps is two presses.
        for _ in 0..2 {
            s.apply(RawEvent::Wheel { notches: -1.0 });
            let step = s.sample();
            assert!(step.pressed(next) && !step.pressed(prev));
        }
        assert!(!s.sample().held(next));
        // A touchpad's parts add up to a notch.
        s.apply(RawEvent::Wheel { notches: 0.6 });
        assert!(!s.sample().pressed(prev));
        s.apply(RawEvent::Wheel { notches: 0.6 });
        assert!(s.sample().pressed(prev));

        s.set_toggle(crouch, true);
        let tap = |s: &mut InputSampler| {
            s.apply(RawEvent::Key { key: Key::KeyC, down: true });
            let step = s.sample();
            s.apply(RawEvent::Key { key: Key::KeyC, down: false });
            step
        };
        assert!(tap(&mut s).held(crouch) && s.sample().held(crouch));
        assert!(!tap(&mut s).held(crouch) && !s.sample().held(crouch));
        tap(&mut s);
        s.release_toggles();
        assert!(!s.sample().held(crouch));
    }

    #[test]
    fn a_recording_from_before_new_actions_still_plays() {
        let old = ActionMap::from_ron_str(r#"(actions: { "jump": [Key(Space)] })"#, "old.ron").unwrap();
        let new = ActionMap::from_ron_str(r#"(actions: { "crouch": [Key(KeyC)], "jump": [Key(Space)] })"#, "new.ron")
            .unwrap();
        let mut recorder = Recorder::new(1);
        let mut s = InputSampler::new(old.clone());
        s.apply(RawEvent::Key { key: Key::Space, down: true });
        recorder.record(s.sample());
        let step = Replayer::from_text(&recorder.to_text(&old), &new, "old.rec").unwrap().next_step().unwrap();
        assert!(step.pressed(new.action("jump").unwrap()) && !step.held(new.action("crouch").unwrap()));
        // An action that is gone is still an error.
        let text = recorder.to_text(&old).replace("\"jump\"", "\"fly\"");
        assert_eq!(code(Replayer::from_text(&text, &new, "x").map(|_| new.clone())), "E0208");
    }

    #[test]
    fn two_sources_one_action_stays_held() {
        let mut s = InputSampler::new(map());
        let jump = s.map().action("jump").unwrap();
        s.apply(RawEvent::Key { key: Key::Space, down: true });
        s.apply(RawEvent::Pad { button: PadButton::South, down: true });
        s.sample();
        s.apply(RawEvent::Key { key: Key::Space, down: false });
        assert!(s.sample().held(jump));
    }

    #[test]
    fn axes_keys_pad_and_mouse() {
        let mut s = InputSampler::new(map());
        let (mx, lx) = (s.map().axis("move_x").unwrap(), s.map().axis("look_x").unwrap());
        s.apply(RawEvent::Key { key: Key::KeyD, down: true });
        s.apply(RawEvent::MouseMotion { dx: 4.0, dy: 0.0 });
        s.apply(RawEvent::MouseMotion { dx: 2.0, dy: 9.0 });
        let a = s.sample();
        assert_eq!((a.axis(mx), a.axis(lx)), (1.0, 3.0));
        let b = s.sample(); // motion was consumed by the first step
        assert_eq!(b.axis(lx), 0.0);
        s.apply(RawEvent::Key { key: Key::KeyD, down: false });
        s.apply(RawEvent::PadAxis { axis: PadAxis::LeftStickX, value: -0.1 });
        assert_eq!(s.sample().axis(mx), 0.0, "inside deadzone");
        s.apply(RawEvent::PadAxis { axis: PadAxis::LeftStickX, value: -1.0 });
        assert_eq!(s.sample().axis(mx), -1.0);
        s.apply(RawEvent::PadAxis { axis: PadAxis::LeftStickX, value: f32::NAN });
        assert_eq!(s.sample().axis(mx), 0.0);
    }

    fn scripted(frames: &[&[RawEvent]]) -> Vec<StepInput> {
        let mut s = InputSampler::new(map());
        frames
            .iter()
            .map(|evs| {
                evs.iter().for_each(|e| s.apply(*e));
                s.sample()
            })
            .collect()
    }

    #[test]
    fn same_events_same_steps_and_recording_roundtrips() {
        let k = |key, down| RawEvent::Key { key, down };
        let script: [&[RawEvent]; 4] = [
            &[k(Key::Space, true), k(Key::Space, false)],
            &[RawEvent::MouseMotion { dx: 1.5, dy: -0.25 }, k(Key::KeyA, true)],
            &[],
            &[RawEvent::PadAxis { axis: PadAxis::LeftStickX, value: 0.7 }],
        ];
        let (a, b) = (scripted(&script), scripted(&script));
        assert_eq!(a, b);

        let m = map();
        let mut rec = Recorder::new(16);
        a.iter().for_each(|s| assert!(rec.record(*s)));
        let text = rec.to_text(&m);
        let mut rp = Replayer::from_text(&text, &m, "mem").unwrap();
        let replayed: Vec<_> = std::iter::from_fn(|| rp.next_step()).collect();
        assert_eq!(replayed, a);
        assert_eq!(rp.remaining(), 0);
        rp.rewind();
        assert_eq!(rp.next_step(), Some(a[0]));
    }

    #[test]
    fn recording_file_roundtrip_and_validation() {
        let m = map();
        let mut rec = Recorder::new(2);
        let step = StepInput { held: 3, pressed: 1, released: 0, axes: [0.1, 1e-7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] };
        assert!(rec.record(step) && rec.record(step) && !rec.record(step));
        assert_eq!((rec.len(), rec.lost()), (2, 1));
        let path = std::env::temp_dir().join(format!("story-engine-rec-{}.txt", std::process::id()));
        rec.save(&path, &m).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.lines().next().unwrap().contains("\"truncated\":true"));
        let mut rp = Replayer::load(&path, &m).unwrap();
        assert_eq!(rp.next_step(), Some(step));
        std::fs::remove_file(&path).unwrap();

        let other = ActionMap::from_ron_str("(actions: { \"zzz\": [KeyZ] })", "o").unwrap_err();
        assert_eq!(other.info.code, "E0202"); // bare KeyZ is not a Button
        let other = ActionMap::from_ron_str("(actions: { \"zzz\": [Key(KeyZ)] })", "o").unwrap();
        for bad_text in
            ["", "{\"format\":\"x\"}", &text.replace("\"steps\":2", "\"steps\":3"), &text.replace("0.1", "oops")]
        {
            let e = Replayer::from_text(bad_text, &m, "mem").err().unwrap();
            assert_eq!(e.info.code, "E0208", "{bad_text}");
        }
        assert_eq!(Replayer::from_text(&text, &other, "mem").err().unwrap().info.code, "E0208");
        assert_eq!(Replayer::load(Path::new("/nonexistent/r.txt"), &m).err().unwrap().info.code, "E0209");
    }

    #[test]
    fn documented_example_file_parses() {
        let doc = include_str!("../../../docs/ai/input.md");
        let ron = doc.split("```ron\n").nth(1).unwrap().split("```").next().unwrap();
        let m = ActionMap::from_ron_str(ron, "docs/ai/input.md").unwrap();
        assert!(m.axis("look_y").is_some() && m.action("fire").is_some());
    }

    #[test]
    fn step_input_stays_finite_and_header_is_strict() {
        let map = ActionMap::from_ron_str(r#"(axes: { "x": [MouseX(scale: 1e30)] })"#, "t").unwrap();
        let mut s = InputSampler::new(map.clone());
        s.apply(RawEvent::MouseMotion { dx: 1e30, dy: 0.0 });
        assert!(s.sample().axes.iter().all(|v| v.is_finite()));
        let mut rec = Recorder::new(1);
        rec.record(StepInput { axes: [f32::INFINITY, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0], ..Default::default() });
        let text = rec.to_text(&map);
        assert!(Replayer::from_text(&text, &map, "m").is_ok());
        for (from, to) in [
            ("\"axes\":[\"x\"]", "\"axes\":\"x\""),
            ("\"lost_steps\":0", "\"lost_steps\":-1"),
            ("\"truncated\":false", "\"truncated\":true"),
        ] {
            let e = Replayer::from_text(&text.replace(from, to), &map, "m").err().unwrap();
            assert_eq!(e.info.code, "E0208", "{to}");
        }
        let mut rp = Replayer::from_text(&text, &map, "m").unwrap();
        section_begin();
        let _ = rp.next_step();
        assert_eq!(section_end(), 0, "next_step must not allocate");
    }

    #[test]
    fn rebinding_swaps_map_and_clears_state() {
        let mut s = InputSampler::new(map());
        s.apply(RawEvent::Key { key: Key::Space, down: true });
        let new = ActionMap::from_ron_str("(actions: { \"jump\": [Key(KeyJ)] })", "r").unwrap();
        s.set_map(new);
        let jump = s.map().action("jump").unwrap();
        assert!(!s.sample().held(jump));
        s.apply(RawEvent::Key { key: Key::KeyJ, down: true });
        assert!(s.sample().pressed(jump));
    }

    #[test]
    fn sampling_and_recording_do_not_allocate() {
        let mut s = InputSampler::new(map());
        let mut rec = Recorder::new(8);
        section_begin();
        for i in 0..20 {
            s.apply(RawEvent::Key { key: Key::Space, down: i % 2 == 0 });
            s.apply(RawEvent::MouseMotion { dx: 1.0, dy: 2.0 });
            s.apply(RawEvent::PadAxis { axis: PadAxis::LeftStickX, value: 0.5 });
            let step = s.sample();
            rec.record(step); // also exercises the full-buffer path
        }
        assert_eq!(section_end(), 0);
        assert_eq!((rec.len(), rec.lost()), (8, 12));
    }

    #[test]
    fn winit_edge_converts() {
        use winit::event::DeviceEvent;
        assert_eq!(
            winit_edge::from_device_event(&DeviceEvent::MouseMotion { delta: (1.0, -2.0) }),
            Some(RawEvent::MouseMotion { dx: 1.0, dy: -2.0 })
        );
        assert_eq!(winit_edge::key(winit::keyboard::KeyCode::KeyW), Some(Key::KeyW));
        assert_eq!(winit_edge::key(winit::keyboard::KeyCode::F20), None);
    }
}
