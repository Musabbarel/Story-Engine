# Story system (`story_engine::story`)

Flags, triggers, interaction, dialogue, sequences, subtitles, languages, saves and headless
playthroughs from RON data. Logic only: it draws and plays nothing. It emits `StoryEvent`s.

Full example: `engine/examples/passport/` (data) and `engine/examples/passport.rs`.

    cargo run -p story-engine --example passport

## Folder

    mystory/story.ron      any number of *.ron files, merged; any section may be absent
    mystory/lang/en.ron    { "key": "text", }   one per language; `en` is the fallback

## Game code

```rust
let mut story = Story::load_dir("mystory")?;           // every problem at once
for w in story.warnings() { eprintln!("{w}"); }        // missing translations
let counter = story.id(Space::Interactable, "counter").unwrap(); // resolve names once
// every 60 Hz step:
story.step(&Input { player, look: Some((counter, distance)), use_held, choose, skip });
for event in story.events.drain() { /* play sound, move NPC, open barrier ... */ }
if let Some((speaker, lines)) = story.subtitle() { /* draw */ }
for c in story.choices() { /* draw story.text(c.line); c.disabled = reason line */ }
```

Also: `set_flag(id, value)`, `raise(event_id)`, `set_text(id, "name")`, `set_language("tr")`,
`set_sound_seconds(id, secs)`, `flag`, `has_item`, `control_locked`, `hold_progress`, `idle`,
`name`, `text`, `actor_name`, `save`, `load`. There is no other way to start a dialogue from
code: `raise` an event that a trigger listens to.

As a system: call `step` from a `System` whose `SPEC` is `Story::SPEC`.

Types:

- `Space`: `Flag`, `Text`, `Item`, `Actor`, `Sound`, `Camera`, `Anim`, `Point`, `Event`, `Dialogue`, `Trigger`,
  `Interactable`, `Sequence`, `Line`, `Checkpoint`. `story.id(space, name)` gives `Option<u16>`.
- `Input { player: [f32; 3], look: Option<(u16, f32)>, use_held: bool, choose: Option<usize>, skip: bool }`.
  `choose` indexes `choices()`. The list is empty until the node's line has finished; wait for
  `StoryEvent::ChoicesOpen`.
- `flag(id)` returns `i32`; a `Bool` flag is 0 or 1.
- Ids inside a `StoryEvent` are `u16`; turn them into names with `story.name(space, id)`. The variants are in
  `engine/src/story/run.rs`; a `match` needs a `_ => {}` arm for those you do not use.

Keys of the language files that no story file uses are kept, so the game's own text (HUD, key
list) comes from the same tables: `story.id(Space::Line, "hud.saved")`, then `story.text(id)`. One
missing in a language is a warning, also in the fallback; `text` then returns the fallback or `?`.

## Data format

`Some(..)` is never needed: write `next: "b"`. Ids are strings. Positions are `(x, y, z)` metres,
times are seconds.

```ron
(
    flags: [Bool("papers_ok", false), Int("money", 0)],
    texts: ["player"],                                  // set by the game, used as {player}
    items: [(id: "passport", name: "item.passport", start: true)],
    actors: [(id: "guard", name: "name.guard")],
    sounds: [(id: "vo_purpose", seconds: 1.6), (id: "stamp")],
    cameras: ["booth"], animations: ["study"], points: ["counter"], events: ["barrier_open"],
    triggers: [(id: "approach", on: Enter(Box(min: (-2,0,-2), max: (2,3,2))), do: [StartDialogue("border")])],
    interactables: [(id: "counter", prompt: "prompt.give", distance: 2.0, kind: Hold(1.0),
        when: HasItem("passport"), disabled: "reason.no_passport",
        do: [TakeItem("passport"), StartSequence("inspect")], once: true)],
    dialogues: [(id: "border", nodes: [
        (id: "purpose", speaker: "guard", line: "border.purpose", voice: "vo_purpose",
         choices: [(line: "choice.work", next: "welcome"), (line: "choice.tourism", next: "welcome")],
         timeout: (seconds: 8.0, choice: "choice.tourism")),
        (id: "welcome", speaker: "guard", line: "border.welcome", do: [Emit("barrier_open")]),
    ])],
    sequences: [(id: "inspect", tracks: [
        [Lock, Camera("booth"), Anim("guard", "study"), Wait(2.0),
         Do([StartDialogue("border")]), WaitDialogue("border"), Unlock],
        [Move("guard", "counter", 1.0)],
    ])],
)
```

Optional fields:

| Where | Field | Default | Meaning |
|---|---|---|---|
| dialogue | `on_interrupt` | `Resume` | `Resume` (replay the line), `Restart`, `Drop` |
| dialogue | `priority` | 1 | subtitle priority |
| node | `speaker`, `line`, `voice`, `duration` | none | no `line` = routing node |
| node | `once` | false | second visit skips line and actions |
| node | `do` | [] | runs when the line appears |
| node | `branches: [(when: c, next: "n")]`, `next` | end | first true branch, else `next`, else end |
| node | `choices`, `timeout` | none | instead of `next`/`branches` |
| choice | `when`, `disabled` | none | false `when`: hidden, or shown greyed with `disabled` |
| choice | `once`, `do`, `next` | false, [], end | |
| trigger | `when` | true | checked at the moment it would fire |
| trigger | `repeat` | absent = once | seconds of cooldown |
| trigger, interactable | `enabled` | true | |
| interactable | `when`, `disabled`, `once` | | like choices; `once` = usable one time |
| sequence | `skippable` | true | |

Interrupt: `StartDialogue` while another dialogue runs. Stack depth `dialogue_stack`.

## Triggers

| `on:` | Fires when |
|---|---|
| `Enter(Box(min:, max:))`, `Enter(Sphere(center:, radius:))` | the player position goes in |
| `Exit(shape)` | it goes out |
| `Flag("f")` | the flag changes value (add `when:` to pick the value) |
| `Timer(s)` | `s` seconds after it became enabled; with `repeat: c`, every `s + c` |
| `Event("e")` | `Emit("e")` or `raise` |

## Conditions

| Condition | True when |
|---|---|
| `Flag("f")` | Bool flag is true |
| `Is("n", Ge, 2)` | Int flag compares: `Eq Ne Lt Le Gt Ge` |
| `HasItem("i")` | player holds it |
| `Not(c)`, `All([c, ..])`, `Any([c, ..])` | logic |

## Actions (`do:` lists and `Do([..])`)

| Action | Effect |
|---|---|
| `Set("f", true)`, `SetInt("n", 3)`, `Add("n", -1)` | change a flag |
| `StartDialogue("d")` | start, or interrupt the running one |
| `StartSequence("s")`, `StopSequence("s")` | a second start queues; stop runs nothing more |
| `PlaySound("s")` | `Sound` event |
| `Bark("actor", "key")` | subtitle outside any dialogue, lowest priority |
| `GiveItem("i")`, `TakeItem("i")` | inventory; hand over = `when: HasItem` + `TakeItem` |
| `Enable("id")`, `Disable("id")` | trigger or interactable |
| `Emit("e")` | `Game` event, and `Event` triggers and `WaitEvent` react |
| `Checkpoint("name")` | `Checkpoint` event; the game then calls `story.save()` |

Order: a list runs top to bottom. Whatever an action causes (flag or event triggers) runs after
the lists already waiting (first in, first out).

## Sequence steps (tracks run in parallel, each top to bottom)

| Step | Waits |
|---|---|
| `Wait(s)` | `s` |
| `Say("actor", "key")` | until the subtitle is over |
| `Move("actor", "point", s)`, `FadeOut(s)`, `FadeIn(s)` | `s` |
| `Camera("c")`, `Anim("actor", "a")`, `Sound("s")`, `Do([..])`, `Lock`, `Unlock` | no |
| `WaitFor(cond)`, `WaitEvent("e")`, `WaitDialogue("d")` | until true / raised / finished |

`Lock` takes player control (no interaction; choices still work). Sequence end unlocks.

Skip (`Input::skip`) runs the same steps at once with sound and subtitles muted, so flags and
items equal those of watching. It stops at open choices. If it stops at a `WaitFor`/`WaitEvent`
that only the game can satisfy, control is given back and the sequence finishes later.

## Interaction

The game passes the looked-at id and distance each step. `Press` fires on the press, `Hold(s)`
after `s` seconds held, `Inspect("key")` opens a text (`InspectOpen`), next press closes it.
One press never fires twice. A button already held when focus, a sequence, a skip or a load
happens does nothing until released.

## Subtitles and limits (`config:`, at most once)

| Field | Default | Source |
|---|---|---|
| `fallback` | `"en"` | |
| `chars_per_line`, `lines_per_page` | 40, 2 | Game Accessibility Guidelines |
| `reading_cps` | 17.0 | Netflix children's limit (adults 20) |
| `min_seconds`, `max_seconds` | 0.833, 7.0 | Netflix |
| `gap_seconds` | 0.1 | our choice |
| `hold_seconds` (added after reading time) | 0.5 | our choice |
| `min_font_px_1080p`, `box_alpha` | 46, 0.6 | stored for the UI, not used here |
| `hold_as_press` | false | every `Hold` acts as `Press` |
| `subtitle_queue`, `dialogue_stack` | 8, 4 | |
| `max_actions_per_step`, `event_capacity` | 256, 256 | |

Lines are wrapped by characters (Turkish is safe). Page time = characters / `reading_cps` +
`hold_seconds`, clamped to min..max; extra text becomes more pages. A line lasts as long as its
pages, or `duration` / voice length if longer. One subtitle at a time: higher priority replaces
the current one (dialogue 1, `Say` 2, `Bark` 0; a replaced bark is lost).
`StoryEvent::Subtitle { show_name }` is true only when the speaker changes.

## Saves

`save() -> SaveState` (serde; writing the file is yours), `save_into(&mut state)` reuses its buffers, `load(&state)`. Stored by name. New names
get defaults. A missing or renamed one is E0615 and nothing changes, unless data says
`renamed: [("old", "new")]` or `removed: ["old"]`. A save made during a sequence or dialogue is
refused (E0615) if that timeline or the current node was edited; renames listed in `renamed` are
not edits. After `load`, camera, fade, lock, subtitle and choices are emitted again; the first
position test fires no volume trigger.

## Headless playthrough

`play(&mut story, script) -> Result<String, StoryErrors>`: transcript plus final flags and items.

| Command | Does |
|---|---|
| `At((x,y,z))`, `Look("id", metres)`, `LookAway` | move, look |
| `Press`, `Hold(s)`, `Wait(s)` | button, time |
| `Settle` | run until nothing runs or choices are open |
| `Choose("choice.key")`, `Skip`, `Raise("event")`, `Lang("tr")` | |

## Common mistakes

| Wrong | Right |
|---|---|
| `Flag("money")` for an Int | `Is("money", Gt, 0)` |
| `Set("count", true)` for an Int | `SetInt("count", 1)` |
| every choice has `when` | one choice without `when` and `once` |
| `next: "a"` as the only way out of a loop | give one node or choice no `next` |
| `on: Flag("ok")` expecting only true | add `when: Flag("ok")` |
| `Box(min: (2,0,0), max: (-2,3,2))` | every `min` smaller than `max` |
| putting text in `line:` | a key; text goes in `lang/*.ron` |
| name lookup every step | `story.id(..)` once at setup |

## Errors

All load problems come in one `StoryErrors`, with `file: entry` and a suggestion for typos.
`story-engine explain E06xx` prints cause and fix.

| Code | Meaning |
|---|---|
| E0600 | RON syntax or unknown field (other files are not checked until fixed) |
| E0601 | duplicate id, key or `config` |
| E0602 / E0603 | unknown flag / Bool used as Int or reverse |
| E0604 | unknown item, actor, sound, camera, animation, point, event, dialogue, sequence, target |
| E0605 / E0606 | text missing in fallback / in another language (warning) |
| E0607 / E0608 / E0609 | unknown node / unreachable node / dialogue with no exit |
| E0610 | choice list can become empty |
| E0611 | value out of range or bad field combination |
| E0612 | unknown `{placeholder}` |
| E0613 | unreadable folder or file |
| E0614 | action or node loop (run time, `StoryEvent::Error`) |
| E0615 / E0616 | save does not match the story / other save version |
| E0617 | fixed capacity exceeded (`StoryEvent::Error`) |
| E0618 | playthrough script failed |

## Limits

One tracked position (the player) for volumes. One sequence at a time (4 queued). `set_text`
values are cut at 32 characters. A skip also fast-forwards a dialogue and timers that run beside
the sequence. Names are kept in memory for the life of the process.

## Cost

Measure with `cargo run --release -p story-engine --example story_bench`. Idle flag and event
triggers cost nothing per step; volumes are tested only when the player moved; only the looked-at
interactable is evaluated. Steps do not allocate after load.
