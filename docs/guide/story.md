# Story: flags, actions, consequences

The story system runs flags, items, triggers, things you can use, dialogue, timed sequences, subtitles,
languages and saves from RON data files. It is logic only: it draws and plays nothing. It sends events
(for example "give item" or "open the barrier") that the game code turns into pictures and sound.
You can play a whole story in text, without a window.

## Where it lives

| What | File |
|---|---|
| Story of the test game | `game/data/story/story.ron` |
| Text, one file per language | `game/data/story/lang/tr.ron` (the test game's fallback is `tr`) |
| Test scripts | `<story folder>/play/*.ron` |
| Code that runs the story | `game/src/systems.rs` |
| Data format, all actions | [story reference](../ai/story.md#data-format) |
| Bigger example | `engine/examples/passport/` |

More pages: [dialogue](dialogue.md) (speech and choices), [triggers](triggers.md) (areas, timers, events).

## The parts

| Part | Means | Example |
|---|---|---|
| flag | a remembered true/false or number | `Bool("door_open", false)` |
| item | something the player carries | `(id: "key", name: "item.key")` |
| actor | someone who speaks | `(id: "keeper", name: "name.keeper")` |
| interactable | something the player looks at and uses | a door |
| trigger | something that fires by itself | walking into a room |
| dialogue | lines and choices | a conversation |
| sequence | timed steps, can take control away | a short scene |

## Add a new story

This folder is complete: talk, pick up a key, open a locked door, walk in, a short scene plays.

1. Create `visit/story.ron`.

~~~ron
(
    flags: [Bool("door_open", false), Int("knocks", 0)],
    items: [(id: "key", name: "item.key")],
    actors: [(id: "keeper", name: "name.keeper")],
    sounds: [(id: "latch")],
    events: ["open_door"],
    interactables: [
        (id: "keeper", prompt: "prompt.talk", distance: 2.5, kind: Press, do: [StartDialogue("keeper")]),
        (id: "key", prompt: "prompt.take", distance: 2.0, kind: Press, once: true,
         do: [GiveItem("key"), Bark("keeper", "keeper.careful")]),
        (id: "door", prompt: "prompt.open", distance: 2.0, kind: Press, once: true,
         when: HasItem("key"), disabled: "reason.locked",
         do: [TakeItem("key"), PlaySound("latch"), Set("door_open", true), Emit("open_door")]),
    ],
    triggers: [
        (id: "arrival", on: Enter(Sphere(center: (0, 0, 0), radius: 2.0)), do: [Bark("keeper", "keeper.hello")]),
        (id: "inside", on: Enter(Box(min: (-2, 0, -8), max: (2, 3, -4))), when: Flag("door_open"),
         do: [Checkpoint("inside"), StartSequence("welcome")]),
    ],
    dialogues: [(id: "keeper", nodes: [
        (id: "start", branches: [(when: HasItem("key"), next: "has_key")], next: "ask"),
        (id: "ask", speaker: "keeper", line: "keeper.ask", do: [Add("knocks", 1)],
         choices: [(line: "choice.where", next: "where"), (line: "choice.bye")]),
        (id: "where", speaker: "keeper", line: "keeper.where"),
        (id: "has_key", speaker: "keeper", line: "keeper.go"),
    ])],
    sequences: [(id: "welcome", tracks: [[Lock, Wait(1.0), Say("keeper", "keeper.sit"), Unlock]])],
)
~~~

2. Create `visit/lang/en.ron`. Every text key used above must be here.

~~~ron
{
    "name.keeper": "Keeper",
    "item.key": "Brass key",
    "prompt.talk": "[E] Talk",
    "prompt.take": "[E] Take the key",
    "prompt.open": "[E] Unlock the door",
    "reason.locked": "Locked.",
    "keeper.hello": "Evening.",
    "keeper.careful": "Mind how you hold that.",
    "keeper.ask": "You want to go in?",
    "keeper.where": "The key is on the table.",
    "keeper.go": "You have it. Go on.",
    "keeper.sit": "Sit down. You look tired.",
    "choice.where": "Where is the key?",
    "choice.bye": "Later.",
}
~~~

3. Create `visit/play/with_key.ron`, a scripted playthrough.

~~~ron
[At((0, 0, 0)), Settle, Look("keeper", 1.0), Press, Settle, Choose("choice.where"), Settle,
 Look("door", 1.0), Press, Settle,
 Look("key", 1.0), Press, Settle, Look("door", 1.0), Press, Settle,
 At((0, 0, -6)), Wait(8.0), Settle]
~~~

4. Check. `check` loads the folder and runs every script.

~~~sh
story-engine check visit
~~~

Expected: `checked 3 files (story 3): 0 errors, 0 warnings`.

5. `check` does not print what happened. To read the transcript, add this file as
   `engine/examples/guide_story.rs` in a working copy. It was compiled and run.

~~~rust
use story_engine::story::{Story, play};

/// Prints what a play script does: `guide_story <story folder> <script.ron>`.
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (dir, script) = (args.next().ok_or("story folder")?, args.next().ok_or("script")?);
    let mut story = Story::load_dir(dir)?;
    print!("{}", play(&mut story, &std::fs::read_to_string(script)?)?);
    Ok(())
}
~~~

~~~sh
cargo run -p story-engine --example guide_story -- visit visit/play/with_key.ron
~~~

Output for the folder above:

~~~text
[   0.02] Keeper: Evening.
[   0.98] prompt: [E] Talk
[   1.00] used keeper
[   1.00] dialogue keeper start
[   1.07]   You want to go in?
[   2.63] choices: [ ] Where is the key?  [ ] Later.
[   2.73]   The key is on the table.
[   4.65] dialogue keeper end
[   4.67] prompt: [E] Unlock the door (disabled: Locked.)
[   4.73] prompt: [E] Take the key
[   4.75] used key
[   4.75] item + key
[   4.75]   Mind how you hold that.
[   6.62] prompt: [E] Unlock the door
[   6.63] used door
[   6.63] item - key
[   6.63] sound latch
[   6.63] event open_door
[   6.68] checkpoint inside
[   6.68] sequence welcome start
[   6.68] control locked
[   7.67]   Sit down. You look tired.
[   9.63] control free
[   9.63] sequence welcome end
flags: door_open=1 knocks=1
items:
~~~

The script moves the player and the eyes by hand. It does not test walls or reach; test those in the game.

## Change the story

After every change run `story-engine check <folder>` and replay the scripts.

### Change a line of text

Change the value in `lang/*.ron`. Keep the key. The test game: `"guard.hello"` in `lang/tr.ron`.

### Add a language

Copy `lang/en.ron` to `lang/tr.ron` and translate the values. A missing key is warning E0606; the fallback
text shows. The fallback is `en` unless `config: (fallback: "tr")`.

### Add a flag

Add `Bool("met", false)` or `Int("coins", 0)` to `flags`. Set it with `Set("met", true)`,
`SetInt("coins", 3)`, `Add("coins", -1)`. Test it with `Flag("met")` or `Is("coins", Ge, 2)`.

### Add an item

Add `(id: "map", name: "item.map")` to `items` and the key to `lang`. `start: true` puts it in the
player's pocket at the start. Give with `GiveItem`, take with `TakeItem`, test with `HasItem`.

### Add a thing the player can use

~~~ron
(id: "lamp", prompt: "prompt.lamp", distance: 2.0, kind: Press, do: [Add("knocks", 1)]),
~~~

`kind`: `Press`, `Hold(seconds)`, or `Inspect("text.key")` (opens a text). The game must report which id the
player looks at and how far; a new id needs game code that knows the object. In the test game this is
`game/src/world.rs` (search `"barrel"`): TODO(game-api).

### Add a scene

Add a sequence: a list of tracks that run at the same time, each a list of steps.

~~~ron
(id: "goodbye", tracks: [[Lock, Say("keeper", "keeper.go"), FadeOut(1.0), Unlock]]),
~~~

Start it with `StartSequence("goodbye")`. Always put `Unlock` at the end. [Steps](../ai/story.md#sequence-steps-tracks-run-in-parallel-each-top-to-bottom).

## Connect it to a game

Each 60 Hz step the game gives the story the player position and the looked-at id, then handles the events
(sound, NPC orders, checkpoints) and draws the subtitle and choices ([code](../ai/story.md#game-code)).
In the test game this is in `game/src/systems.rs`. Making a new game around your story folder:
TODO(game-api).

## To change this, edit that

| Effect | Where | Unit, values | Default |
|---|---|---|---|
| Use distance | interactable `distance` | metres | required |
| Press or hold | interactable `kind` | `Press`, `Hold(s)`, `Inspect("key")` | required |
| Single use | `once` | bool | false |
| Allowed only if | `when` | condition | always |
| Greyed reason | `disabled` | text key | hidden |
| Cooldown of a trigger | `repeat` | seconds | fires once |
| Subtitle speed | `config: (reading_cps: 15.0)` | characters per second | 17 |
| Subtitle width | `config: (chars_per_line: 40, lines_per_page: 2)` | | 40, 2 |
| Every hold becomes press | `config: (hold_as_press: true)` | bool | false |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0600 | syntax or unknown field | fix the line shown; other files are not checked until then |
| E0600 naming `Step` | an action such as `Emit` used directly as a sequence step | wrap it: `Do([Emit("x")])` |
| E0601 | the same id twice | rename one |
| E0602, E0603 | unknown flag, or `Flag` on a number | declare it; numbers use `Is` |
| E0604 | unknown actor, item, sound, event, dialogue ... | use the name the message suggests |
| E0605 / E0606 | text missing in fallback / in another language | add the key |
| E0611 | box with `min` not below `max`, or another bad value | fix the value |
| E0614 | nodes or actions loop forever | break the loop |
| E0615 | old save does not fit the changed story | declare `renamed` or `removed` ([saves](saves.md)) |
| E0618 | play script failed | read which command failed; usually a choice that is not open |
| Area trigger silent after loading a save | the save was made inside it | the first position test after `restore` fires no area trigger; leave and come back |
