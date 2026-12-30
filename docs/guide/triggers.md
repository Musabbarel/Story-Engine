# Triggers and interactables

A trigger fires on its own: the player enters or leaves an area, a flag changes, a timer ends or an event is
raised. An interactable fires when the player looks at a thing and presses use. Both run a list of actions.
Areas are boxes and spheres in world metres, tested against one point: the player position. Triggers live in
story data, not in the level file.

## Where it lives

| What | File |
|---|---|
| Triggers and interactables | `triggers:`, `interactables:` in `<story folder>/*.ron` |
| Test game examples | `checkpoint_01`, `guard_left` in `game/data/story/story.ron` |
| Reference | [triggers](../ai/story.md#triggers), [actions](../ai/story.md#actions-do-lists-and-do), [conditions](../ai/story.md#conditions) |

## Add a new trigger

All five trigger forms and a hold-to-use lever. This folder was checked and played.

`trig/story.ron`:

~~~ron
(
    flags: [Bool("alarm", false)],
    actors: [(id: "voice", name: "name.voice")],
    events: ["bell"],
    interactables: [(id: "lever", prompt: "prompt.pull", distance: 2.0, kind: Hold(1.0), do: [Set("alarm", true)])],
    triggers: [
        (id: "step_in", on: Enter(Box(min: (-1, 0, -1), max: (1, 2, 1))), do: [Bark("voice", "t.in")]),
        (id: "step_out", on: Exit(Box(min: (-1, 0, -1), max: (1, 2, 1))), repeat: 3.0, do: [Bark("voice", "t.out")]),
        (id: "alarm_on", on: Flag("alarm"), when: Flag("alarm"), do: [Emit("bell")]),
        (id: "bell_rang", on: Event("bell"), do: [Bark("voice", "t.bell"), Enable("late")]),
        (id: "late", on: Timer(5.0), enabled: false, do: [Bark("voice", "t.late")]),
    ],
)
~~~

`trig/lang/en.ron`:

~~~ron
{ "name.voice": "Voice", "prompt.pull": "[E] Hold to pull", "t.in": "You step in.", "t.out": "You step out.",
  "t.bell": "A bell rings.", "t.late": "Five seconds later." }
~~~

`trig/play/run.ron`:

~~~ron
[At((5, 0, 0)), At((0, 0, 0)), Wait(2.0), At((5, 0, 0)), Wait(2.0),
 Look("lever", 1.0), Hold(1.2), Wait(7.0), Settle]
~~~

~~~sh
story-engine check trig
~~~

Expected: `0 errors, 0 warnings`. The [transcript](story.md#add-a-new-story) is:

~~~text
[   0.03] Voice: You step in.
[   2.05]   You step out.
[   4.07] prompt: [E] Hold to pull
[   5.07] used lever
[   5.07] event bell
[   5.07]   A bell rings.
[  10.07]   Five seconds later.
flags: alarm=1
~~~

## Change a trigger

### Move or resize an area

`Box(min: (x,y,z), max: (x,y,z))` or `Sphere(center: (x,y,z), radius: r)`. Measure from your level: a door at
`z = 0` with a room behind it at negative Z. Make doorway boxes at least as wide as the door and 2 m or more
high so a player cannot walk past. Every `min` must be smaller than `max` (E0611).

### Make it fire again

`repeat: 5.0` lets it fire again after 5 seconds. Without `repeat` it fires once per story.

### Add a condition

`when: All([Flag("door_open"), Not(HasItem("key"))])`. It is checked at the moment of firing. A player who
is already inside must leave and enter again.

### Turn triggers on and off

`enabled: false` at the start, then `Enable("late")` or `Disable("late")` from any action list.

### Make a door that needs a key

The story part is an interactable with `when: HasItem("key")` and `disabled: "reason.locked"`
([full example](story.md#add-a-new-story)). The door itself is a [level](level.md#add-a-door-that-needs-a-key)
object; game code moves it when the story raises the event.

### Save a checkpoint

`do: [Checkpoint("inside")]` only raises an event. The game writes the file ([saves](saves.md)).

## To change this, edit that

| Effect | Field | Values | Default |
|---|---|---|---|
| Fires when | `on` | `Enter(shape)`, `Exit(shape)`, `Flag("f")`, `Timer(seconds)`, `Event("e")` | required |
| Only if | `when` | condition | true |
| Cooldown | `repeat` | seconds | once |
| Active at start | `enabled` | bool | true |
| Use distance | interactable `distance` | metres | required |
| Press, hold, read | interactable `kind` | `Press`, `Hold(s)`, `Inspect("key")` | required |

## What goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| Area never fires | box too thin or wrong height; `when` false | print the player position, compare; test with a script |
| Fires again and again | `repeat: 0.0` and standing on the edge | raise `repeat` |
| Flag trigger fires when the flag turns off | it fires on any change | add `when: Flag("f")` |
| Prompt never shows | game code does not report that id | see [the story page](story.md#add-a-thing-the-player-can-use) |
| Hold does nothing | released early, or `hold_as_press` changes it | hold for the full time |
| E0614 at run time | actions trigger each other forever | break the loop |
