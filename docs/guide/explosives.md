# Explosives

An explosive kind says how far a blast reaches, how much it hurts and pushes, what sets it off, and which
effect, sound, flash and shake it shows. A charge is a body carried, thrown or placed. Walls shield but are
not destroyed; only loose bodies and breakable objects take damage.

## Where it lives

| What | File |
|---|---|
| Kinds | `game/data/explosives/barrel.ron`, `grenade.ron` |
| Hands, throwing | item `grenade.ron` and `systems.rs` |
| Effect and sound | `data/effects/`, `SOUNDS` |
| Reference | [files](../ai/explosives.md#files), [charges](../ai/explosives.md#charges) |

## Add an explosive kind

1. Create `game/data/explosives/mine.ron`. It goes off on contact or damage.

~~~ron
(
    inner: 0.5, outer: 3.0, damage: 80.0, kind: "blast", impulse: 100.0,
    triggers: [Impact(2.0), Damage],
    effect: "explosion", sound: "boom",
    flash: (color: (1.0, 0.6, 0.25), intensity: 40.0, seconds: 0.3),
    shake: (strength: 0.06, seconds: 0.4),
)
~~~

2. Run `story-engine check game/data`. Expected: `0 errors, 0 warnings`.
3. Place it from code: `explosives.place(explosives.set().id("mine")?, &bodies, body)`. Without this call the
   file does nothing. TODO(game-api)

## To change this, edit that

| Effect | Field | Values |
|---|---|---|
| Full-strength radius / limit | `inner`, `outer` | 0 to outer, 0.1 to 100 m |
| Damage, push | `damage`, `impulse` | 0 to 1e6 |
| Fade between radii | `falloff` | `Linear`, `Squared` |
| Delay | `Fuse(s)` | 1/60 to 600 s |
| Contact trigger | `Impact(speed)` | 0.5 to 1000 m/s, above the bodies' `impact_speed` |
| Chain reaction | `Damage` trigger | a blast sets off the next |
| Script trigger | `Event("name")` | the name must be a game event |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0560, E0561 | unreadable file or syntax | fix the line shown |
| E0562 | unknown kind, effect, sound or event | use the name shown as closest |
| E0563 | value out of range, or a trigger twice | correct it |
| Contact trigger never fires | `impact_speed` of the bodies is higher | lower it |
| Player unhurt behind a box | it shields | expected |
| Charge vanishes | its body was despawned by other code | do not despawn owned bodies |

The complete compiled program is `cargo run -p story-engine --example explosives`.
