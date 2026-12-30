# First-person games: `story_engine::fps`

Read this first to write a game. You give a folder of data files, a folder of models and one Rust type with the rules
of your game. The kit does the rest: `Stage` runs the level, `Game<R>` adds your `Rules`, saves and drawing, `run` adds
window, pause menu, settings and headless replay.

`story-engine new game NAME DIR` writes a small whole game to start from: data, models, one rule, a test that plays it
to the end.

A complete game with one rule, about 80 lines, is printed [below](#the-whole-example). The large use is the test world, `game/`.

## What you get without a line of code

- Walking, running, jumping, crouching, steps and slopes; keyboard, mouse and gamepad.
- Things to carry, push, roll and open; what breaks breaks, with sound and dust.
- Items in the hands: guns, blades, food that heals, grenades. Barrels and mines that go off.
- NPCs that walk, talk, look, attack. Health of the player; death goes back to the last checkpoint, or to the start.
- The story: triggers, prompts, dialogue with choices, cutscene cameras, fades, inspecting, sounds, subtitles.
- Checkpoints on disk, written without an allocation in the frame; load and reset.
- A Credits screen in the pause menu and, with `end_event`, an end screen, both with "Made with Story Engine" (the
  licence asks for it).
- HUD, pause and settings menu, and `--headless`, `--record`, `--input`, `--screenshot`, `--bench`.

## What you write

    mygame/data/stage.ron          what the level's things are; every field has a default, and so has the file
    mygame/data/input.ron          keys, see input.md
    mygame/data/story/             story files, and lang/*.ron with every text; see story.md
    mygame/data/sounds.ron         generated sounds          mygame/data/sounds/*.wav, *.ogg   recorded ones
    mygame/data/effects/*.ron      particles.md              mygame/data/tables/materials.ron  what breaking shows
    mygame/data/characters/*.ron   animation.md              mygame/data/npcs/                 npc.md
    mygame/data/items/*.ron        items.md                  mygame/data/explosives/*.ron      explosives.md
    mygame/assets/*.glb            the level, hands.glb, one model per file in characters/

Only `input.ron` and `story/` must exist. Start with `game/data/input.ron` and the story [below](#the-whole-example). `Stage::load` reads
everything and prints every problem of the run at once, a wrong name with the closest right one. `story-engine check
mygame` reads the same files without starting the game (`assets.md`).

Models: `story_engine_pack::cached_dir(assets, paks, Some(("level", bake::Settings::preview())))` packs what changed
and bakes the light of the level. Things in the level are nodes with the custom property `spawn` (`assets.md`); the
player starts at the spawn `player`, looking along its -Z. A node `barrier` with a box collider stops people and things
but not shots.

### `stage.ron`

| Field | Default | Meaning |
|---|---|---|
| `level` | `"level"` | model of the level |
| `models` | `[]` | more models, for `Rules::draw`: `view.models` has them in `more`, in this order |
| `walk_speed`, `run_speed` | 3.3, 5.5 | m/s |
| `health` | 100 | of the player; 0: nothing hurts them |
| `reach` | 2.6 | m, for using things; the story's `distance` can only shorten it |
| `slots` | by name | items in the order of the actions `slot1`, `slot2`, ... |
| `props` | `crate` Carry, `ball` Ball, `door` Door(100) | list of `(name: "barrel", as: Carry, density: 150.0)` |
| `hands_at` | (0, -0.08, -0.16) | moves the hands, view space |
| `muzzle` | (0, 0.05, -0.185) | end of the barrel from the bone `hand_r` |
| `throw` | `(speed: 11, loft: 1.5, recover: 18)` | m/s forward and up; steps until the next throw |
| `mirrors` | `{}` | `{ "ice": (0.12, 0.04, 0.0) }`: material: (reflectance, roughness, distortion). Needs `RenderConfig::mirror_scale` above 0, else E0403 |
| `timings` | false | frame rate and system times on screen |
| `credits` | empty | `(game: "Night Shift", author: "..")`, on the Credits and end screens; `check` warns (E1202) without both |
| `end_event` | `""` | story event that ends the game: once its subtitle is over, the end screen is up, `game.ended` is true and the stage stands still until a reset or load |

A prop is every spawn called `name` or `name_...`. `as` is `Carry` (falls, can be lifted), `Loose` (falls), `Ball`,
`Door(degrees)` (hung on its low-x edge) or `Still` (stays until a rule moves it with `Bodies::move_kinematic`).
`density` is kg per cubic metre of its box, 100 when absent. A prop with the name of an explosive file goes off like
one. Your own `props` list replaces the default one.

### `sounds.ron`

    { "step": (0.09, 45.0, 70.0, 0.5) }      // (seconds, decay per second, tone in Hz, share of noise 0..1)

The sound of a file in `sounds/` has the name of the file. The stage plays these itself when they exist: `step`, `hit`
(something is struck), `door`, `click` (an item is taken), `hurt`. In the same way it uses the effects `muzzle`,
`spark`, `smoke` and `blast_dust`. Every sound in the story's `sounds` list must exist here.

### Names that tie the files together

- An interactable of the story belongs to the prop, item or NPC of its name: `crate_01`, or `crate` for all of them; for
  `npc_guard` also `guard`. `carried` is the prompt for putting a thing down, needed when something can be lifted.
- An item lies at the level node `item_<model>`. Items need `characters/hands.ron` with an action `idle`, and
  `hands.glb` with a bone `hand_r`. A thrown item is an item and an explosive of the same name, and needs the hand
  actions `<item>_hold`, `<item>_throw` (with the event `release`) and `<item>_idle`.
- Events of character files: `hit_start`, `hit_end`, `eject`, `reload_done`, `foot`, `release`. Damage kinds: `bullet`,
  `blade`, `blast`. NPCs hear the noise `shot`.
- `cameras` of the story are spawns of the level; the picture is taken along their -Z until the sequence ends.
- `break_event` of a breakable must be in the story's `events`; it breaks when that event is raised, and raises it when
  it breaks.
- `tables/materials.ron`: `(glass: (effect: "dust_glass", sound: "glass"), wood: .., concrete: .., brick: .., ceramic: ..)`.
- Actions that `input.ron` must have: `run`, `jump`, `crouch`, `use`, `fire`, `reload`, `drop`, `next_item`,
  `previous_item`, `slot1` up to the number of items, and for `run` also `pause` and `reset`. Axes: `move_x`,
  `move_y`, `look_x`, `look_y`, `stick_x`, `stick_y`. Optional: `load`, `skip`.
- Lines that the language files must have: `hud.saved`, `hud.save_failed`, `hud.loaded`, `hud.load_failed`, and
  `menu.title`, `continue`, `reset`, `volume`, `sensitivity`, `invert`, `dither`, `fullscreen`, `quit`, `frame_limit`,
  `crouch_toggle`, `camera_dip`, `loading` (all `menu.*`). Optional: `menu.credits` and `menu.back` (English without), `end.hint` under the end screen, `keys.title` with rows `keys.<name>` and
  `keys.<name>.key` shows a list of keys.
- Prompts show the text of the language file. A player who binds another key still reads the old one there.

## `Rules`: your game

Every method has a default that does nothing, and `()` is a game without rules. In the order they are called:

| Method | When | For |
|---|---|---|
| `start(stage)` | at the start and after every reset | make `self` new; look names up once |
| `away(stage, pad)` | first in every step | `Some(feet)`: the player is elsewhere (a car, a second place) and the stage stands still; `reset` and `load` are then yours |
| `step(stage, pad)` | before the stage's step | the rule itself; move `Still` props |
| `interacted(stage, name)` | after `step` or the stage's step | the player used this interactable; doors, items and carrying are done already |
| `event(stage, name)` | same | an event of the story was raised, by the story, a breaking thing, an item or a rule |
| `hit(stage, prop, damage)` | same | a prop (index into `stage.props`) was hit |
| `died(stage)` | same | true: you deal with it and must give health back. False: back to the checkpoint |
| `save(out)` | in the step of a checkpoint | `out.set(&self.state)`, or `out.set_each(iterator)` for a list |
| `load(stage, saved)` | after a load | `self.state = saved.get()?` |
| `loaded(stage, view, renderer)` | once, models are on the GPU | light in `view.env`, own textures |
| `draw(stage, view, aspect, alpha)` | every frame | add to `view.draws`; true: the stage is not drawn |
| `hud(stage, ui, fps)` | every frame | your text; true: without the stage's HUD |
| `sounds(stage, audio, bank)` | every frame | loops, music; true: without the stage's sounds, and you place the listener |
| `menu()` | pause menu | one more row |
| `open_saves(dir, version)` | once | only for save slots of your own |

For custom lighting and drawing, import `story_engine::fps::{Stage, View}`,
`story_engine::render::Renderer` and `story_engine::core::error::{EngineError, Errors}`.
Add these methods inside your `impl Rules` block. Returning `Ok(false)` keeps the standard stage drawing.

```rust
fn loaded(&mut self, _stage: &Stage, _view: &mut View, _renderer: &mut Renderer) -> Result<(), Errors> {
    Ok(())
}

fn draw(&mut self, _stage: &Stage, _view: &mut View, _aspect: f32, _alpha: f32) -> Result<bool, EngineError> {
    Ok(false)
}
```

What to know:

- 60 steps a second. Nothing may allocate after `start`, `load` and `loaded`: the headless report shows
  `allocs.per_frame_max`, which must be 0. `out.set` has room for 16 KB.
- Look names up in `start`: `stage.prop("crate_01")?`, `stage.slot("cup")?`, `stage.event("won")?`,
  `stage.content.sounds.id("bell")?`, `stage.content.effects.id("smoke")?`.
- Do things with `stage.raise(event)` (story triggers, explosives and breakables hear it), `stage.sound(id, at)`,
  `stage.effect(id, at)`, `stage.show("line.key", seconds)`, `stage.give(slot)`, and the public fields: `bodies`,
  `props`, `npcs`, `walker`, `health`, `story`. `stage.checkpoint = true` saves in this step.
- Prefer the story to code: a dialogue, a sound or a checkpoint after a rule is `raise` and a trigger `on: Event(..)`.
- To move a prop somewhere else, despawn its body and spawn `prop.desc` with a new `pose`; to take it out of the world,
  only despawn. Saves keep both.
- A save holds the stage and what `save` put in. What `start` changed on the stage outside of that (a camera setting,
  light) must be set again in `load`. `load` must leave everything as it was when it returns an error.
- A checkpoint in a step in which the player is dead is not written.
- `fps::hud` has the pieces of the HUD: `counter`, `notice`, `health`, `line`, `keys`.

## The whole example

`src/main.rs`, with `data/` and `assets/` beside `src/`. The level is a model with the spawns `player` and `crate_01`,
`crate_02`, ...; `game/assets/test_world.glb` has them.

```rust
//! A small complete game on `fps::Game`: carry three crates onto the painted spot. Walking, doors, carrying, the
//! story, sounds, pause menu, saves and the headless replay come from the kit; the rule of the game is `Crates`.

use std::path::Path;
use std::process::ExitCode;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use story_engine::core::error::Errors;
use story_engine::core::measure::CountingAlloc;
use story_engine::fps::{About, Game, Pad, Rules, Saved, Stage, hud, run};
use story_engine::render::RenderConfig;
use story_engine::ui::Ui;
use story_engine_pack::{bake, cached_dir};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const WANTED: usize = 3;
const SPOT: Vec3 = Vec3::new(0.0, 0.0, 9.0);

/// What a save must keep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct State {
    steps: u32,
    delivered: bool,
}

#[derive(Default)]
struct Crates {
    state: State,
    on_spot: usize,
    /// Of the story: what the rule tells it.
    done: u16,
}

impl Rules for Crates {
    /// At the start and after every reset. A name that does not exist is an error with the closest one.
    fn start(&mut self, stage: &mut Stage) -> Result<(), Errors> {
        *self = Crates { done: stage.event("delivered")?, ..Crates::default() };
        Ok(())
    }

    /// 60 times a second.
    fn step(&mut self, stage: &mut Stage, _: Pad) {
        if self.state.delivered {
            return;
        }
        self.state.steps += 1;
        let lies = |i: usize| {
            let prop = &stage.props[i];
            let body = prop.prop.body.and_then(|h| stage.bodies.get(h));
            prop.name.starts_with("crate")
                && stage.carried != Some(i)
                && body.is_some_and(|b| b.pose().position().distance(SPOT) < 1.5)
        };
        self.on_spot = (0..stage.props.len()).filter(|&i| lies(i)).count();
        if self.on_spot >= WANTED {
            self.state.delivered = true;
            stage.raise(self.done);
        }
    }

    fn hud(&mut self, _: &Stage, ui: &mut Ui, _: u32) -> bool {
        let seconds = self.state.steps / 60;
        hud::counter(ui, format_args!("{} / {WANTED}   {}:{:02}", self.on_spot, seconds / 60, seconds % 60));
        false
    }

    fn save(&self, out: &mut Saved) {
        out.set(self.state);
    }

    fn load(&mut self, _: &mut Stage, saved: &Saved) -> Result<(), Errors> {
        self.state = saved.get()?;
        Ok(())
    }
}

fn load() -> Result<Game<Crates>, Errors> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let paks = root.join("target/paks");
    cached_dir(&root.join("assets"), &paks, Some(("test_world", bake::Settings::preview())))?;
    Game::new(Stage::load(&root.join("data"), &paks)?, Crates::default())
}

fn main() -> ExitCode {
    let about = About {
        binary: "crates",
        title: "Crates",
        game_id: "story-engine-crates",
        version: env!("CARGO_PKG_VERSION"),
        render: RenderConfig::default(),
    };
    run(about, load)
}
```

`data/stage.ron` is `(level: "test_world")`. The story, `data/story/story.ron`:

```ron
(
    config: (fallback: "en"),
    // `delivered` comes from the rule; the others are what the breakable things of this level raise.
    events: ["delivered", "glass_broken", "wood_broken", "brick_broken"],
    actors: [(id: "voice", name: "name.voice")],
    sounds: [(id: "bell")],
    // An interactable with the name of a prop is that prop; `carried` is what the player holds.
    interactables: [
        (id: "door", prompt: "prompt.door", distance: 2.5, kind: Press),
        (id: "crate", prompt: "prompt.crate", distance: 2.0, kind: Press),
        (id: "carried", prompt: "prompt.put_down", distance: 3.0, kind: Press),
    ],
    triggers: [
        (id: "begin", on: Timer(1.0), do: [Bark("voice", "voice.begin")]),
        // The spot is also the checkpoint.
        (id: "spot", on: Enter(Sphere(center: (0.0, 0.0, 9.0), radius: 1.5)), repeat: 5.0, do: [Checkpoint("spot")]),
        (id: "end", on: Event("delivered"), do: [PlaySound("bell"), Bark("voice", "voice.end"), Checkpoint("end")]),
    ],
)
```

## Run it

    crates                                                              window
    crates --record FILE                                                window, and keeps the input
    crates --headless --frames 600 --input FILE --screenshot OUT.png    replay without a window, report as JSON

Also `--render WxH|native`, `--aa`, `--smooth`, `--size WxH`, `--at FRAME`, `--bench`. `About::render` is the
`RenderConfig` of the game (`render.md`). The settings that the menu and `settings.ron` have: `saves.md`.

Test a game without a window: `Game::new`, then `FirstPerson::step(&StepInput)`; `game.snapshot()` is the whole state
as text, equal for equal input. See `game/tests/kit.rs`.

## Without `Stage`

A game that is not one level of things to use can take the parts and implement `FirstPerson`, the trait of the runner,
itself: `cargo run -p story-engine --example fps` (walk without a window).

| Module | What |
|---|---|
| `walk` | `Walker`: `look`, `walk` (true on a footstep), `eye`, `view`. `Pad` reads a `StepInput` by name. |
| `camera` | `Booms` (flashes, shake), `eye` between two steps with landing dip, `camera`. |
| `hands` | `wheel`, `next_owned`, `switch`, `markers`, `enter`, `Throw::step` with `Toss`, `carry`, `reach`, `matrix`, `socket`. |
| `level` | From a package: `statics`, `prop`, `door` and `drive_door`, `breakables`, `rig`, `spawn`, `spawn_pose`, `spawns`, `node_pose`. |
| `people` | `people`, `remember` (before `Npcs::step`), `animate`, `poses`. |
| `sound` | `SoundSet`, `SoundBank`, `Cues`, `listen`, `keep_loop`. |
| `draw`, `view` | `LevelView`, `daylight`; `View` loads the models, keeps a frame's draw list, light and camera, and presents it. |
| `hud` | `line`, `dialogue`, `timings`, `keys`, `counter`, `health`, `notice`. |
| `run` | `run(About, load)`; `run_with` takes the arguments, for a game with flags of its own. |

Then these are yours: drain `Npcs::events`, give every story event to `Npcs::handle` and act on the rest, read
`control_locked()` before `walker.walk`, call `Audio::update` at the end of `FirstPerson::sounds`, apply
`FirstPerson::settings`, and draw in `present` while loading too, because levels arrive only while frames are drawn. A
headless run gives up with E1300 when `ready` is still false after 30 s.

## Limits

One level per `Stage`; another place is `Rules::away`. One checkpoint slot. At most three dialogue choices on screen.
