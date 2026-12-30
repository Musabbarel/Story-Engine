# Items: things the player holds

An item is a RON file that names a model, the hand socket, animation clips, sounds and one use action:
shoot, swing, consume, inspect or raise an event. The engine has no "gun" or "sword" type. The test game
has exactly four item slots: `pistol`, `sword`, `cup`, `grenade`. A fifth slot needs game code.

## Where it lives

| What | File |
|---|---|
| Item files | `game/data/items/<name>.ron` |
| Held clips | `game/data/characters/hands.ron`, clips in `game/assets/hands.glb` |
| Item meshes and pickup spawns | `game/assets/test_world.glb`: spawns `item_pistol`, `item_sword`, `item_cup`, `item_grenade` |
| Names the game accepts (sounds, damage kinds, events) | `game/src/content.rs` |
| Pickup prompts | `game/data/story/story.ron` (`interactables`), `lang/tr.ron` |
| Reference | [item files](../ai/items.md#item-files), [use actions](../ai/items.md#use) |

Names the test game accepts: socket `hand_r`; sounds `shot step hit glass wood brick ceramic door click
boom car_engine boat_engine tire_skid water_spray car_door_open car_door_close boat_board boat_step
concrete`; damage kinds `bullet blade blast`; item models `pistol sword cup grenade`.

## Add a new item

This flare gun borrows the pistol's model and clips. It passed `check`. It is not in a slot, so the player
cannot hold it until game code gives it one.

1. Create `game/data/items/flare.ron`.

~~~ron
// A flare gun: one slow, falling shot, then reload. It borrows the pistol's model and hand clips.
(
    model: "pistol", socket: "hand_r",
    clips: { "idle": "pistol_idle", "use": "pistol_fire", "reload": "pistol_reload" },
    sounds: { "use": "boom", "dry": "click", "reload": "click" },
    use: Shoot(damage: 10.0, kind: "blade", speed: 40.0, gravity: 9.81, interval: 0.5,
               magazine: 1, reserve: 6, recoil: (0.06, 0.01)),
)
~~~

2. Run `story-engine check game/data`. Expected: `0 errors, 0 warnings`.
3. To replace the pistol with it instead, copy its content into `pistol.ron`. This needs no code.
4. To add a real fifth item you must: add its name to `ITEMS` in `game/src/content.rs`; add a mesh and a
   spawn `item_flare` to the level; add its name to the interactable list in `game/src/world.rs`; add an
   interactable and prompt to the story; add a slot key in `game/data/input.ron` and `game/src/systems.rs`;
   check the save code in `game/src/save.rs`. TODO(game-api).

## Change an item

Edit the file, run `story-engine check game/assets game/data`, then start the game.

### Change its name on screen

The pickup prompt is `prompt.pistol` in `game/data/story/lang/tr.ron`. The item file has no name.

### Change its model

`model` must be one of the four model names. To change how it looks, change the mesh with that name in the
level source ([replace a model](models.md#replace-a-model-in-the-test-game)).

### Change where it sits in the hand

The mesh is attached to the `hand_r` socket with its own origin at the socket. Move the origin of the item
mesh (the grip), or change the hand pose in the item's idle clip. There is no offset field in the item file.

### Change damage, ammunition and fire rate

~~~ron
    use: Shoot(damage: 40.0, kind: "bullet", impulse: 6.0, range: 60.0, interval: 0.5,
               magazine: 6, reserve: 18, recoil: (0.04, 0.01)),
~~~

For a sword: `Melee(damage:, kind:, impulse:, base:, tip:, radius:)`. `base` and `tip` are metres from the
socket along the blade.

### Change how many times a cup or grenade can be used

`Consume(amount: 25.0, uses: 1)`. `uses` must be 1 or more. In the test game the grenade's `uses` is the
size of the stack. The test game does not act on `amount`: nothing heals. Give it an effect in code:
TODO(game-api).

### Change its sound

`sounds: { "use": "shot", "reload": "click", "dry": "click" }`. Keys: `draw`, `use`, `reload`, `holster`,
`dry`. The test game generates its sounds in `game/src/sound.rs` ([audio](audio.md)).

### Change pickup distance

`distance` of the interactable with the item's name in `story.ron`, in metres.

## To change this, edit that

| Effect | Field | Unit, range | Default |
|---|---|---|---|
| Damage per hit | `damage` | 0 to 1e6 | required |
| Time between shots | `interval` | 1/60 to 60 s | required |
| Rounds in the gun | `magazine` | 1 or more | required |
| Spare rounds | `reserve` | number | 0 |
| Bullet speed, 0 = instant | `speed` | 0 to 10000 m/s | 0 |
| Bullet drop | `gravity` | m/s² | 0 |
| Reach of a bullet | `range` | metres | 100 |
| Push on the target | `impulse` | N·s | 0 |
| Shots per trigger pull | `pellets`, `spread` | 1 to 32, radians | 1, 0 |
| Keep firing while held | `automatic` | bool | false |
| Camera kick | `recoil` | (pitch, yaw) radians, 0 to 1 | (0, 0) |
| Early press remembered | `buffer` (outside `use`) | 0 to 2 s | 0.25 |

Weapon behaviour (draw, fire, reload) is in [items reference](../ai/items.md#state-machine).

## What goes wrong

`check` on data alone validates clip names against `hands.ron` but not models, sockets, sounds or damage
kinds; it prints `not checked`. The game checks those when it loads.

| Code | Cause | Fix |
|---|---|---|
| E0550 | file unreadable | check the path |
| E0551 | syntax or unknown field | fix the line shown |
| E0552 `item_unknown_name` | unknown clip, sound, model, kind or socket; the message shows the closest | use that name |
| E0553 `item_value_invalid` | value out of range, for example `uses: 0` | use a value in range |
| E0554 `item_clip_missing` | `idle` or `use` missing, or `reload` missing on `Shoot` | add the clip |
| Item held but nothing happens | `Consume`, `Inspect` and `Event` need game code to act | handle them in code |
| Gun will not fire | magazine and reserve empty | reload or raise the numbers |
