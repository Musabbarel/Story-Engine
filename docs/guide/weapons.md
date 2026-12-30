# Guns and blades

A weapon is an item whose use is `Shoot` or `Melee`. It has draw, use, reload and holster states driven by the
hand animation. Bullets and melee hits produce damage that your game applies. There is no aiming down sights,
no weapon attachments and no recoil pattern beyond one kick per shot.

## Where it lives

| What | File |
|---|---|
| Weapon values | `game/data/items/pistol.ron`, `sword.ron` |
| Hand clips and their events | `game/data/characters/hands.ron`, `game/assets/hands.glb` |
| Firing, hits, damage | `engine/src/fps/stage/step.rs` |
| Reference | [state machine](../ai/items.md#state-machine), [bullets](../ai/items.md#bullets) |

Add a weapon and change its model or sound: [items](items.md).

## Change how a gun shoots

1. Edit `use:` in `pistol.ron`. This is a three-round shotgun:

~~~ron
    use: Shoot(damage: 9.0, kind: "bullet", impulse: 3.0, range: 25.0, interval: 0.8,
               pellets: 8, spread: 0.08, magazine: 3, reserve: 12, recoil: (0.08, 0.02)),
~~~

2. Run `story-engine check game/data`. Expected: `0 errors, 0 warnings`.
3. Start the game and fire.

## Time a reload or a swing to the animation

The clip's events in `hands.ron` decide when things happen.

~~~ron
    (name: "pistol_reload", clip: "pistol_reload", fade: 0.1, events: [(time: 1.2, event: "reload_done")]),
    (name: "sword_swing", clip: "sword_swing",
     events: [(time: 0.18, event: "hit_start"), (time: 0.36, event: "hit_end")]),
~~~

`time` is in seconds from the clip start. `eject` drops a casing, `reload_done` moves the rounds, `hit_start`
and `hit_end` bound the time a blade can hit. Without them the engine times a melee hit from 30% to 60% of the
clip. `Shoot` waits `interval`, not the clip length.

## To change this, edit that

| Effect | Field | Values |
|---|---|---|
| Hitscan or flying bullet | `speed` | 0 = instant, else m/s |
| Full automatic | `automatic: true` | bool |
| Blade reach and thickness | `base`, `tip`, `radius` | metres from the hand socket |
| Push | `impulse` | N·s |

All other fields: [item table](items.md#to-change-this-edit-that).

## What goes wrong

| Symptom | Cause | Fix |
|---|---|---|
| Sword hits nothing | `hit_start` never comes, or `base` and `tip` point the wrong way | the hand's -Z is forward |
| Reload keeps the old count | the weapon was holstered before `reload_done` | wait for the event |
| Nothing fires from the empty gun | no reserve | raise `reserve` |
| Bullet passes through a wall | it starts past the wall | move the eye point, not the range |
