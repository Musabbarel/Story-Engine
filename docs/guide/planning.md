# Plan a game from a story

A plan turns a story into beats, places and numbers before you make art. A beat is one thing the player does
that changes something. You write the plan as text files. The engine does not read them; it reads the story,
level and data files you make from them. The [game skill](../../skill/story-engine-game/SKILL.md) is the full
method; this page is the short form for one change at a time.

## Where it lives

| What | File |
|---|---|
| Plan files | `plan/` in your game folder, with the [templates](../../skill/story-engine-game/references/plans.md) |
| Splitting and layout method | [planning method](../../skill/story-engine-game/references/planning-method.md) |
| Flags, items, triggers, speech | your story folder ([story.md](story.md)) |
| Places | your level `.glb` ([level.md](level.md)) |

## Plan the route

1. Write the story in one paragraph, in the user's own words, in `plan/brief.md`.
2. Write one beat for each change the player causes: what they do, what they see or hear, which flag or item
   changes. 3 to 5 beats make about 3 minutes; 6 to 15 beats make about 10 minutes.
3. Start at the ending. For each beat ask what the player needs for it, and find the earlier beat that gives it.
4. Give each place a region. A region is what the player sees at once: a room, a yard, a corridor.
5. Write each region in metres with the [sizes](level.md#sizes-that-work).
6. Time the walk. The test game walks 3.3 m/s and runs 5.5 m/s, so 30 m takes 9 s.

## Test the beats before making art

This two-beat story runs without any model. It was checked and played.

1. Create `cup/story.ron`.

~~~ron
(
    flags: [Bool("delivered", false)],
    items: [(id: "cup", name: "item.cup")],
    actors: [(id: "guard", name: "name.guard")],
    interactables: [
        (id: "cup", prompt: "prompt.take", distance: 2.0, kind: Press, once: true, do: [GiveItem("cup")]),
        (id: "guard", prompt: "prompt.give", distance: 2.5, kind: Press, once: true,
         when: HasItem("cup"), disabled: "reason.no_cup",
         do: [TakeItem("cup"), Set("delivered", true), Bark("guard", "guard.thanks")]),
    ],
)
~~~

2. Create `cup/lang/en.ron`.

~~~ron
{
    "item.cup": "Cup",
    "name.guard": "Guard",
    "prompt.take": "[E] Take the cup",
    "prompt.give": "[E] Give the cup",
    "reason.no_cup": "The cup is inside.",
    "guard.thanks": "Thank you.",
}
~~~

3. Create `cup/play/deliver.ron`. It tries the wrong order first, then the right one.

~~~ron
[Look("guard", 1.0), Press, Settle, Look("cup", 1.0), Press, Settle, Look("guard", 1.0), Press, Settle]
~~~

4. Check it.

~~~sh
story-engine check cup
~~~

Expected: `0 errors, 0 warnings`. To read what happens line by line, use the
[transcript program](story.md#add-a-new-story).

## Change the plan

### Add a beat

1. Add its row to `plan/parts.md` with a new id. Never reuse an id.
2. Add the flag or item to the story and the interactable or trigger that changes it.
3. Extend a play script so it goes through the new beat, and run `story-engine check`.

### Add a place

1. Write `plan/regions/<id>.md`: floor size, player feet and yaw, doorways, triggers, solid boxes.
2. Build it grey ([add a new level](level.md#add-a-new-level)) and walk it before making models.

### Change the order of beats

Change the `when:` conditions, not the text ids. Replay every script. A save made before the change may no
longer fit ([saves](saves.md)).

## Numbers to plan with

| Thing | Value |
|---|---|
| Player | 0.7 m wide, 1.8 m high, eye 1.65 m |
| Doorway | 1.2 to 1.6 m wide, 2.2 m high |
| Highest step without a jump | 0.3 m |
| Use distance | 2.0 to 2.5 m |
| Visible triangles / draw calls per frame | at most 100,000 / 500 |
| Frame time, CPU, GPU | 16.67 ms, 4 ms, 5 ms |

Count triangles for the worst view, usually two regions seen through a doorway ([performance](performance.md)).

## What goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| Player does not know what to do | the goal is not said or shown | add a line of speech, or put the object in view from the start |
| Player is stuck | a beat needs something no earlier beat gives | walk the chain from the ending back |
| Wrong order breaks the story | no condition on the second step | add `when:` and `disabled:` |
| Verb needs code | the engine has walk, run, jump, crouch, use, hold, read, choose, items, shoot, swing, throw, drive, break | replace the verb, or write game code ([systems](systems.md)) |
