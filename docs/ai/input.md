# Input

`engine/src/core/input.rs`. Bindings come from a RON file. The simulation reads one `StepInput` per
fixed step, sampled from device events. A recording of those `StepInput`s replays the same game input.

```
winit / gilrs events -> RawEvent -> InputSampler::apply ... InputSampler::sample (once per step) -> StepInput
                                                                    |-> Recorder::record  /  Replayer::next_step -> StepInput
```

## Bindings file (RON)

```ron
(
    actions: {                       // buttons: held / pressed / released
        "jump": [Key(Space), Pad(South)],
        "fire": [Mouse(Left)],
    },
    axes: {                          // values per step
        "move_x": [Keys(neg: KeyA, pos: KeyD), Pad(axis: LeftStickX, deadzone: 0.15)],
        "look_x": [MouseX(scale: 0.5)],
        "look_y": [MouseY()],        // scale defaults to 1.0
    },
)
```

Both maps are optional. Unknown fields are errors. Ids follow the sorted order of names.

Valid names:
- `Key(...)`: KeyA..KeyZ, Digit0..Digit9, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, Space, Enter, Escape,
  Tab, Backspace, ShiftLeft, ShiftRight, ControlLeft, ControlRight, AltLeft, AltRight, F1..F12.
  These are physical positions (winit `KeyCode`), so WASD stays WASD on any layout.
- `Mouse(...)`: Left, Right, Middle, Back, Forward.
- `Wheel(Up)` (away from the player), `Wheel(Down)`: one notch is one press.
- `Pad(...)`: South, East, North, West, LeftTrigger, LeftTrigger2, RightTrigger, RightTrigger2, Select,
  Start, Mode, LeftThumb, RightThumb, DPadUp, DPadDown, DPadLeft, DPadRight.
- Axis bindings: `Keys(neg, pos)`, `Pad(axis, deadzone)` with axis one of LeftStickX, LeftStickY,
  RightStickX, RightStickY, LeftZ, RightZ, DPadX, DPadY (deadzone default 0.15), `MouseX(scale)`, `MouseY(scale)`.
- Limits: 64 actions, 8 axes.

Rebinding = load another file and call `sampler.set_map(map)` (held state is reset).

## API

```rust
ActionMap::from_ron_str(text, origin) -> Result<ActionMap, EngineError>
ActionMap::load(path) -> Result<ActionMap, EngineError>
map.action("jump") -> Option<ActionId>;  map.axis("move_x") -> Option<AxisId>   // resolve once at setup

sampler.set_toggle(action, true);  sampler.release_toggles();   // press on, press off
InputSampler::new(map);  sampler.apply(RawEvent);  sampler.sample() -> StepInput;  sampler.set_map(map)
step_input.held(a) / .pressed(a) / .released(a) -> bool;  step_input.axis(id) -> f32

pub enum RawEvent {
    Key { key: Key, down: bool },
    Mouse { button: MouseButton, down: bool },
    MouseMotion { dx: f32, dy: f32 },      // relative, device units
    Wheel { notches: f32 },                // parts of a notch add up; winit pixels: 40 per notch
    Pad { button: PadButton, down: bool },
    PadAxis { axis: PadAxis, value: f32 }, // -1.0..1.0; clamped
}   // Clone, Copy, Debug, PartialEq

winit_edge::from_window_event(&WindowEvent) -> Option<RawEvent>        // keyboard (repeats ignored), mouse buttons
winit_edge::from_device_event(&DeviceEvent) -> Option<RawEvent>        // raw mouse motion
GamepadPoller::new() -> Result<GamepadPoller, EngineError>;  poller.poll(&mut sampler)   // gilrs

impl Recorder {
    pub fn new(capacity_steps: usize) -> Recorder;                      // allocates once
    pub fn record(&mut self, s: StepInput) -> bool;                    // false + lost += 1 when full; no allocation
    pub fn len(&self) -> usize;       pub fn is_empty(&self) -> bool;
    pub fn lost(&self) -> u64;        pub fn steps(&self) -> &[StepInput];
    pub fn to_text(&self, map: &ActionMap) -> String;                  // allocates; not for use inside a frame
    pub fn save(&self, path: &Path, map: &ActionMap) -> Result<(), EngineError>;   // E0209
}
impl Replayer {
    pub fn load(path: &Path, map: &ActionMap) -> Result<Replayer, EngineError>;    // E0209, E0208
    pub fn from_text(text: &str, map: &ActionMap, origin: &str) -> Result<Replayer, EngineError>;   // E0208
    pub fn next_step(&mut self) -> Option<StepInput>;                  // copies one record; does not allocate
    pub fn remaining(&self) -> usize; pub fn rewind(&mut self);
}
```

Traits: `StepInput`: Clone, Copy, Debug, Default, PartialEq (not Eq: it holds floats; not Hash).
`ActionId` and `AxisId`: Clone, Copy, Debug, PartialEq, Eq, Hash. `RawEvent`: Clone, Copy, Debug, PartialEq.
`Replayer::load` and `from_text` allocate (setup time). Only `next_step` is meant for the frame.

## Semantics

- Sample once per fixed step, never per rendered frame. `apply` between steps only latches state.
- `held`: a bound source is down at the sample, or went down since the previous sample.
  `pressed` / `released`: `held` changed since the previous step.
- A press and release between two steps is not lost: that step reports `pressed` and `held`, the next
  reports `released`.
- Limit: one press edge per action per step. Release and re-press inside one step while the action was
  already held reads as a plain hold.
- Several steps in one frame: the first step consumes the events; later steps see none (mouse motion 0, no edges).
- Axes: key and pad contributions sum and clamp to -1..1; mouse motion is summed over the step, scaled,
  and not clamped. `StepInput` only ever holds finite numbers: NaN becomes 0 and overflow saturates at
  +-`f32::MAX` (one shared function), so a recording always loads. Non-finite pad or mouse input is treated as 0.
  A non-finite `scale` or out-of-range `deadzone` in the RON file is E0207. All connected pads share one state.
- `apply`, `sample` and `Recorder::record` do not allocate (tested). `GamepadPoller::poll` may, because
  gilrs allocates on hot-plug.

## Recording and replay

- `Recorder` has a fixed capacity. When full it keeps the earliest steps, drops later ones, `record`
  returns false and `lost()` counts them. `save` writes `"truncated":true` in the header then.
- File is text: a JSON header line (`format`, `version`, `actions`, `axes`, `steps`, `lost_steps`,
  `truncated`), then one JSON array per step: `[held, pressed, released, [8 axes]]`.
  Floats round-trip exactly, so replay yields the identical `StepInput` sequence.
- `set_toggle` is applied while sampling, so recorded steps do not depend on the player's hold/toggle choice.
  Notches of one wheel direction within one step count once.
- `Replayer` checks format, version and step count, and places actions and axes by name: a recording made
  before an action or axis was added still plays. A recorded name the bindings do not have is E0208.
  So is any other mismatch. That includes a header whose `actions`/`axes` are not arrays of strings, a missing
  or mistyped `lost_steps`/`truncated`, and step lines that set bits or axes the bindings do not define. Replay ends with `None`; the game decides what happens then.

## Errors

| Code | Name | Meaning |
|---|---|---|
| E0201 | input_file_unreadable | bindings file cannot be read |
| E0202 | input_file_invalid | RON syntax or schema error; message has line:column and valid variants |
| E0203 | input_binding_empty | empty name or empty binding list |
| E0204 | input_binding_duplicate | same binding twice in one action or axis |
| E0205 | input_binding_conflict | one key/button bound to two actions |
| E0206 | input_too_many | over 64 actions or 8 axes |
| E0207 | input_value_out_of_range | deadzone outside 0..1, non-finite scale, neg == pos |
| E0208 | recording_invalid | recording malformed or made for other bindings |
| E0209 | recording_file_failed | recording cannot be read or written |
| E0210 | gamepad_unavailable | gilrs could not start; keyboard and mouse still work |

`story-engine explain E0202` prints cause and fix.

## Example (compiled, no window: `cargo run -p story-engine --example input`)

```rust
//! Input example without a window: bindings from RON, a tap between two steps, record and replay.
//! Run: cargo run -p story-engine --example input
use story_engine::core::input::{ActionMap, InputSampler, Key, RawEvent, Recorder, Replayer};

const BINDINGS: &str = r#"(
    actions: { "jump": [Key(Space), Pad(South)], "fire": [Mouse(Left)] },
    axes: { "move_x": [Keys(neg: KeyA, pos: KeyD), Pad(axis: LeftStickX)] },
)"#;

fn main() {
    let map = ActionMap::from_ron_str(BINDINGS, "inline").expect("valid bindings");
    // Resolve names once at setup; use the ids every step.
    let (jump, move_x) = (map.action("jump").unwrap(), map.axis("move_x").unwrap());
    let mut sampler = InputSampler::new(map.clone());
    let mut recorder = Recorder::new(600); // fixed: 10 s at 60 Hz

    // Window events arrive between steps. Space is pressed AND released before the next step.
    sampler.apply(RawEvent::Key { key: Key::Space, down: true });
    sampler.apply(RawEvent::Key { key: Key::Space, down: false });
    sampler.apply(RawEvent::Key { key: Key::KeyD, down: true });

    for n in 0..3 {
        let input = sampler.sample(); // once per fixed step
        recorder.record(input);
        println!(
            "step {n}: jump pressed={} held={} released={} move_x={}",
            input.pressed(jump),
            input.held(jump),
            input.released(jump),
            input.axis(move_x)
        );
    }

    // Save text, load it back: the same per-step sequence comes out.
    let text = recorder.to_text(&map);
    let mut replay = Replayer::from_text(&text, &map, "memory").expect("matches bindings");
    let replayed: Vec<_> = std::iter::from_fn(|| replay.next_step()).collect();
    assert_eq!(replayed, recorder.steps());
    println!("replayed {} steps, identical", replayed.len());

    // A bad file gives the fixed error format.
    if let Err(e) = ActionMap::from_ron_str("(actions: { \"jump\": [Key(Banana)] })", "bad.ron") {
        println!("{e}");
    }
}
```
