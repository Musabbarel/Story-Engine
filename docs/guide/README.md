# Story Engine guide

Story Engine makes short, story-driven, low-poly first-person games in Rust and Vulkan. There is no editor:
you write data files and glTF models and check them with the `story-engine` command. Start with
[install](install.md). Given only a story, follow the [game skill](../../skill/story-engine-game/SKILL.md).

Commands assume `story-engine` is on PATH and are written for Linux. Examples using `game/` run from the engine checkout. In a generated game use its own `data/`, `assets/` and `src/`.

## Start

| I want to | Open |
|---|---|
| Install and draw the first frame | [install.md](install.md#linux) |
| Find which file owns a value | [files.md](files.md#change-this-edit-that) |
| Add a data file | [files.md](files.md#add-a-new-data-file) |
| Plan a game from a story | [planning.md](planning.md#plan-the-route) |
| Test the story before making art | [planning.md](planning.md#test-the-beats-before-making-art) |
| Make a whole game from a story | [SKILL.md](../../skill/story-engine-game/SKILL.md) |
| Create a game and write rules | [game-loop.md](game-loop.md) |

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
| Make a shotgun or automatic gun | [weapons.md](weapons.md#change-how-a-gun-shoots) |
| Time a reload or swing to its clip | [weapons.md](weapons.md#time-a-reload-or-a-swing-to-the-animation) |
| Add an explosive | [explosives.md](explosives.md#add-an-explosive-kind) |
| Change how a car drives | [vehicles.md](vehicles.md#change-how-the-car-drives) |
| Move seats, exits, chase camera | [vehicles.md](vehicles.md#move-the-seat-exits-and-camera) |
| Replace a vehicle model | [vehicles.md](vehicles.md#replace-the-model) |
| Make a pane or crate breakable | [fracture.md](fracture.md#make-an-object-breakable) |

## Look, sound, controls

| I want to | Open |
|---|---|
| Change a colour or texture | [materials.md](materials.md#change-a-colour-or-texture) |
| Make glass or a glowing surface | [materials.md](materials.md#make-a-material-in-code) |
| Write a custom shader | [materials.md](materials.md#add-a-custom-shader) |
| Change what a hit on glass or wood shows | [materials.md](materials.md#change-what-a-hit-or-break-shows) |
| Add a mirror, ice or water | [mirrors.md](mirrors.md#add-a-mirror) |
| Change sky, fog or sun; make it night | [lighting.md](lighting.md#change-the-sky-fog-and-daylight) |
| Add a lamp that switches | [lighting.md](lighting.md#add-a-lamp-that-moves-or-switches) |
| Bake static light | [baking.md](baking.md#bake-a-level) |
| Change an effect (smoke, sparks, rain) | [particles.md](particles.md#change-an-effect) |
| Add an effect | [particles.md](particles.md#add-an-effect) |
| Move an action to another key | [input.md](input.md#move-an-action-to-another-key) |
| Add a new action | [input.md](input.md#add-a-new-action) |
| Change mouse or stick feel | [input.md](input.md#change-the-mouse-and-the-sticks) |
| Record and replay a session | [input.md](input.md#record-and-replay-a-session) |
| Change a text on screen | [ui.md](ui.md#change-a-text) |
| Show your own line of text | [ui.md](ui.md#show-your-own-line-of-text) |
| Change the font or text size | [ui.md](ui.md#to-change-this-edit-that) |
| Change how a sound sounds | [audio.md](audio.md#change-how-a-cue-sounds) |
| Add a sound | [audio.md](audio.md#add-a-new-cue) |
| Play a sound file | [audio.md](audio.md#play-a-sound-file) |

## Saves, rules, delivery

| I want to | Open |
|---|---|
| Add a checkpoint | [saves.md](saves.md#add-a-checkpoint) |
| Save one more value | [saves.md](saves.md#add-a-value-to-the-save) |
| Know which player settings work | [settings.md](settings.md#what-works) |
| Change a pause menu text | [settings.md](settings.md#change-a-menu-text) |
| Add a scheduled system | [systems.md](systems.md#add-a-system) |
| Change the player's speed or jump | [physics.md](physics.md#change-the-players-movement) |
| Give an object collision | [physics.md](physics.md#give-a-level-object-collision) |
| Test a game without a window | [testing.md](testing.md#run-the-layers) |
| Measure the frame time | [performance.md](performance.md#measure-your-game) |
| Compare before and after | [performance.md](performance.md#compare-before-and-after) |
| Lower the cost of a scene | [performance.md](performance.md#lower-the-cost) |
| Read an error code | [errors.md](errors.md#steps) |
| Make a release folder | [shipping.md](shipping.md#make-a-release-folder) |
| Know what the licence asks | [license.md](license.md) |
