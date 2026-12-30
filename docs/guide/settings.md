# Player settings

Settings are the player's choices, kept in `settings.ron` next to the saves. The engine reads and writes the
file and reports bad values one by one. The FPS runner applies only some of them; the others are stored and
have no effect yet.

## Where it lives

| What | Where |
|---|---|
| File | Linux `~/.local/share/<game id>/settings.ron`, Windows `%APPDATA%\<game id>\settings.ron` |
| Pause menu | built into `fps::run` |
| Menu texts | `menu.*` lines in `game/data/story/lang/tr.ron` |
| Reference | [settings](../ai/saves.md#settings) |

## Game defaults

Set `walk_speed`, `run_speed`, `health`, `reach`, `slots`, `credits` and `end_event` in
`data/stage.ron`. See [stage fields](../ai/fps.md#stageron) for units and defaults.
The generated game's `src/main.rs` sets the window title and save directory independently.
To change the ending, declare the event in the story, emit it on each final path and test
that the end screen appears after the subtitle.

## What works

| Key | Values | Default | Applied by the FPS runner |
|---|---|---|---|
| `volume_master` | 0 to 4 | 1.0 | yes, menu slider goes to 1 |
| `mouse_sensitivity` | 0.05 to 10 | 1.0 | yes, menu slider 0.2 to 3.0 |
| `invert_x`, `invert_y` | bool | false | yes (the menu has Y only) |
| `dither` | bool | true | yes |
| `fullscreen` | bool | false | yes |
| `frame_cap` | 0, or 30 to 1000 | 60 | 30, otherwise 60 |
| `crouch_toggle` | bool | false | yes |
| `camera_dip` | bool | true | passed to the game |
| `volume_music`, `volume_voice`, `volume_effects`, `volume_ambience` | 0 to 4 | 1.0 | no |
| `language`, `subtitle_size`, `subtitle_background`, `hold_to_press`, `window_size`, `bindings` | | | no |

Do not offer a setting in your game's texts that is marked "no".

## Change a value by hand

1. Close the game.
2. Edit `settings.ron`. It is a map with one key per value.

~~~ron
{ "volume_master": 0.5, "invert_y": true, }
~~~

3. Start the game. Missing keys take their defaults. A wrong value prints E0958 and only that key takes its
   default.

## Change a menu text

Edit `menu.volume` and the other `menu.*` lines in `lang/tr.ron`, then run
`story-engine check game/data`.

## Add your own setting

The runner's menu has a fixed list of rows. The one row a game can add is a choice
(`Rules::menu`, used by the test game for the place). It acts by pressing an input action and is
not stored. A stored setting of your own needs your own file and menu.

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0958 | unknown, mistyped or out of range value | fix that key; unknown keys are written back unchanged |
| E0959 | syntax error | all defaults apply; the next write keeps the broken file as `.damaged-N` |
| Change has no effect | the key is marked "no" above, or the game was running | see the table; edit while closed |
