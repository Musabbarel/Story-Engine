# Keys, buttons and mouse

A RON file maps action names to keys, mouse buttons, the wheel and gamepad controls. Game code asks for an
action by name, so you can move a key without touching code. A new action does nothing until code reads it.
One key or button can belong to one action only. There is no in-game key rebinding screen.

## Where it lives

| What | File |
|---|---|
| Bindings of the test game | `game/data/input.ron` |
| On-screen key list | `keys.*` lines in `game/data/story/lang/tr.ron` |
| Actions the FPS runner reads | [names](../ai/fps.md#names-that-tie-the-files-together) |
| Pause menu keys | built into the engine: arrows, Enter, D-pad, South, mouse click |
| Reference | [bindings file](../ai/input.md#bindings-file-ron) |

## Move an action to another key

1. In `game/data/input.ron` change the line, for example `use` from E to F.

~~~ron
        "use": [Key(KeyF), Pad(West)],
~~~

2. Check that no other line uses `KeyF`.
3. Run `story-engine check game/data/input.ron`. Expected: `0 errors, 0 warnings`.
4. Change the on-screen texts: `keys.use.key` and every prompt that shows `[E]` in `lang/tr.ron`.
5. Start the game, press F at the door. Holding F must not repeat a one-time action.

## Add a gamepad button or a second key

Add one more entry to the list: `"jump": [Key(Space), Key(KeyJ), Pad(South)],`.

## Add a new action

1. Add it to `actions`, on a free key.

~~~ron
        "whistle": [Key(KeyH)],
~~~

`Pad(DPadDown)` is taken by `drop` in the test game, so adding it here would fail with E0205. Use a free button, or
leave the pad entry out.

2. Name the input argument `pad` in `Rules::step`. For example, request a checkpoint on H.

~~~rust
if pad.pressed("whistle") {
    stage.checkpoint = true;
}
~~~

Use `stage: &mut Stage` for the first argument after `self`.

3. Run `story-engine check game/data/input.ron`, build, press H.

## Change the mouse and the sticks

| To change | Edit | Default |
|---|---|---|
| Mouse sensitivity | the player's `mouse_sensitivity` in `settings.ron` or the pause menu ([settings](settings.md)) | 1.0 |
| Invert mouse Y | pause menu | off |
| Raw mouse scale for one game | `"look_x": [MouseX(scale: 0.5)],` | 1.0 |
| Stick dead zone | `Pad(axis: LeftStickX, deadzone: 0.2)` | 0.15, range 0 to 1 |
| Crouch as toggle | pause menu | hold |

## Record and replay a session

1. `test-dunyasi --record target/walk.txt`, play, close the window.
2. `test-dunyasi --headless --frames 600 --input target/walk.txt --screenshot target/walk.png`.
3. The same input gives the same report. A new action does not break old recordings. A renamed or removed
   action does (E0208).

## Valid names

Keys: `KeyA`..`KeyZ`, `Digit0`..`Digit9`, `F1`..`F12`, arrows, `Space`, `Enter`, `Escape`, `Tab`,
`Backspace`, left and right `Shift`, `Control`, `Alt`. Keys are physical positions. Mouse: `Left`, `Right`,
`Middle`, `Back`, `Forward`; wheel: `Wheel(Up)`, `Wheel(Down)`. Limits: 64 actions, 8 axes.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0202 | syntax error or unknown key name | the message lists the valid names |
| E0205 | one key on two actions | pick a free key |
| E0203, E0204 | empty list, or the same key twice | fix the list |
| E0207 | dead zone outside 0 to 1 | use a value in range |
| E0208 on replay | recording made with other actions | record again |
| E0210 | gamepad system could not start | keyboard and mouse still work |
