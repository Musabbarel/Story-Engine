# Story Engine guide

Story Engine makes short, story-driven, low-poly first-person games in Rust and Vulkan. There is no editor:
you write data files and glTF models and check them with the `story-engine` command. Start with
[install](install.md). Given only a story, follow the [game skill](../../skill/story-engine-game/SKILL.md).

Commands assume `story-engine` is on PATH and are written for Linux. `TODO(game-api)` marks steps that depend
on the first-person game API, which is still changing.

## Start

| I want to | Open |
|---|---|
| Install and draw the first frame | [install.md](install.md) |
| Find which file owns a value | [files.md](files.md) |
| Plan a game from a story | [planning.md](planning.md) |
| Make a whole game from a story | [SKILL.md](../../skill/story-engine-game/SKILL.md) |
| Start a game from the test game | [game-loop.md](game-loop.md) |

## Level

| I want to | Open |
|---|---|
| Make a new room | [level.md](level.md#add-a-new-level) |
| Know door, corridor and stair sizes | [level.md](level.md#sizes-that-work) |
| Move or resize a wall | [level.md](level.md#move-or-resize-a-wall) |
| Cut a doorway | [level.md](level.md#add-a-doorway-to-a-wall) |
| Add a second room | [level.md](level.md#add-a-second-room) |
| Add a spawn point | [level.md](level.md#add-a-spawn-point) |
| Add a door that needs a key | [level.md](level.md#add-a-door-that-needs-a-key) |
| Add a crate to push | [level.md](level.md#add-a-prop-that-can-be-pushed) |
| Add a second level | [level.md](level.md#add-a-second-level-or-a-loading-zone) |
| Change walking speed or player size | [level.md](level.md#to-change-this-edit-that) |

## Models

| I want to | Open |
|---|---|
| Make a new prop | [models.md](models.md#add-a-new-prop-without-a-modelling-tool) |
| Build a model in Blender | [models.md](models.md#build-a-model-in-blender) |
| Change a model's colour | [models.md](models.md#change-its-colour) |
| Change a model's size | [models.md](models.md#change-its-size) |
| Move a model's origin or grip | [models.md](models.md#change-its-origin) |
| Replace a model in the test game | [models.md](models.md#replace-a-model-in-the-test-game) |
| Raise a triangle or texture budget | [models.md](models.md#to-change-this-edit-that) |

## Characters and animation

| I want to | Open |
|---|---|
| Make a new person | [characters.md](characters.md#add-a-new-person-without-a-modelling-tool) |
| Change clothes, height or shape | [characters.md](characters.md#change-the-person) |
| Add a clip | [animation.md](animation.md#add-a-new-clip) |
| Time the footsteps | [animation.md](animation.md#make-footsteps-match-the-walk) |
| Stop feet sliding | [animation.md](animation.md#match-walking-speed-and-clip) |
| Change animation speed or blending | [animation.md](animation.md#change-speed-blending-looping) |

## Story

| I want to | Open |
|---|---|
| Write a new story folder | [story.md](story.md#add-a-new-story) |
| Change a line of text | [story.md](story.md#change-a-line-of-text) |
| Add a language | [story.md](story.md#add-a-language) |
| Add a flag | [story.md](story.md#add-a-flag) |
| Add an item to the story | [story.md](story.md#add-an-item) |
| Add a thing the player can use | [story.md](story.md#add-a-thing-the-player-can-use) |
| Add a scripted scene | [story.md](story.md#add-a-scene) |
| Add a conversation | [dialogue.md](dialogue.md#add-a-new-conversation) |
| Add a choice | [dialogue.md](dialogue.md#add-a-choice) |
| Add a voice file | [dialogue.md](dialogue.md#add-a-voice) |
| Change subtitle speed or width | [dialogue.md](dialogue.md#to-change-this-edit-that) |
| Fire something when the player enters a room | [triggers.md](triggers.md#add-a-new-trigger) |
| Move or resize a trigger | [triggers.md](triggers.md#move-or-resize-an-area) |
| Save a checkpoint | [triggers.md](triggers.md#save-a-checkpoint) |

## NPCs

| I want to | Open |
|---|---|
| Add an NPC | [npc.md](npc.md#add-a-new-npc) |
| Make an NPC walk a route | [npc.md](npc.md#make-an-npc-walk-a-route) |
| Make an NPC react to a shot | [npc.md](npc.md#make-it-react) |
| Move an NPC from the story | [npc.md](npc.md#control-it-from-the-story) |

## Items, weapons, vehicles

| I want to | Open |
|---|---|
| Add an item | [items.md](items.md#add-a-new-item) |
| Change damage, ammo or fire rate | [items.md](items.md#change-damage-ammunition-and-fire-rate) |
| Change where an item sits in the hand | [items.md](items.md#change-where-it-sits-in-the-hand) |
| Change an item's sound | [items.md](items.md#change-its-sound) |
| Change weapons | [weapons.md](weapons.md) |
| Change explosives | [explosives.md](explosives.md) |
| Change a car or boat | [vehicles.md](vehicles.md) |
| Break a pane or crate | [fracture.md](fracture.md) |

## Look, sound, controls

| I want to | Open |
|---|---|
| Change a surface look | [materials.md](materials.md) |
| Add a mirror, ice or water | [mirrors.md](mirrors.md) |
| Change lights, sky or fog | [lighting.md](lighting.md) |
| Bake static light | [baking.md](baking.md) |
| Add particles | [particles.md](particles.md) |
| Change keys or buttons | [input.md](input.md) |
| Change text, HUD or menu | [ui.md](ui.md) |
| Add or change sound | [audio.md](audio.md) |

## Saves, rules, delivery

| I want to | Open |
|---|---|
| Save and load progress | [saves.md](saves.md) |
| Add a player setting | [settings.md](settings.md) |
| Add a game rule | [systems.md](systems.md) |
| Change physics | [physics.md](physics.md) |
| Test a game | [testing.md](testing.md) |
| Meet the frame budget | [performance.md](performance.md) |
| Read an error code | [errors.md](errors.md) |
| Package and ship | [shipping.md](shipping.md) |
| Know what the licence asks | [license.md](license.md) |
