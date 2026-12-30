# Non-player characters (`story_engine::npc`)

Border guards, passers-by, a few enemies: data files plus a small state machine. At most 16 NPCs,
128 points and 256 stops per route (the stop index is a `u8`; more is `E1054`). Each NPC is a physics `Character` with a kinematic body in `Bodies`; this module says what to
show and draws nothing.
Metres, seconds, radians, Y up. Heading (`yaw`, `face`) 0 looks along -Z, positive turns left.

    cargo run --release -p story-engine --example npc         # data in engine/examples/npcs/, plot in target/shots/
    cargo run --release -p story-engine --example npc_bench   # step time

## Folder

`points.ron`: named points (feet positions on the ground) and the links you draw between them.
There is no navigation mesh: NPCs walk along links, found with A*.

```ron
(points: [(name: "gate", at: (0.0, 0.0, 0.0)), (name: "booth", at: (0.0, 0.0, -6.0))],
 links: [("gate", "booth")])
```

A point without `at` stands at the level spawn of its name: `(name: "route_01")`. Load such a
folder with `NpcSet::load_dir(dir, &names, &fps::level::spawns(&package))`: `spawns` are
`(name, position)` pairs, `&[]` when every point has an `at`. An unknown name is E1052. `story-engine check` matches them against the spawns of
the `.glb` files among its paths.

Every other `*.ron` is one NPC; the file name is its name (and the story actor id).

```ron
(
    character: "soldier",                 // animation character, from `Names::characters`
    start: "gate",
    face: 0.0,
    walk_speed: 1.4, run_speed: 3.5,
    route: (mode: PingPong, stops: [(point: "gate", wait: 2.0, face: 3.14), (point: "booth")]),
    look: (distance: 6.0, angle: 1.6),    // angle is half the cone
    sight: (distance: 14.0, angle: 0.8),
    health: 100.0,
    attack: (range: 1.5, every: 1.2, damage: 10.0),
    reactions: [(on: Noise("shot"), do: Attack), (on: Hurt, do: React("flinch"))],
)
```

| Field | Default | Meaning |
|---|---|---|
| `radius`, `height` | 0.35, 1.8 | capsule |
| `walk_clip_speed`, `run_clip_speed` | walk and run speed | ground speed the clips were made for |
| `route` | none (idles) | `mode`: `Loop`, `PingPong`, `Once`; stop `wait` 0, `face` none |
| `actions` | `(idle: "idle", walk: "walk", run: "run", talk: "talk", turn: "turn")` | clip action per role |
| `look`, `sight`, `health`, `attack` | none | off when absent |
| `follow_distance` | 2.0 | like `attack.range`, at least `radius` + 0.45 |
| `reactions` | [] | `on`: `Noise("n")`, `Seen`, `Hurt`; `do`: `React("action")`, `Flee`, `Follow`, `Attack`. First match wins |

Ranges: `walk_speed` 0.1..=10, `run_speed` walk speed..=12, clip speeds 0.1..=12, `radius` 0.1..=1,
`height` max(2 `radius`, 0.8)..=3, `face` -7..=7, stop `wait` 0..=3600 s, `health` 1..=1e6,
`attack.range` and `follow_distance` ..=30, `attack.every` 0.1..=60, `attack.damage` 0..=1e6 (10 when absent), cone
`distance` 0.1..=200, `angle` 0.05..=3.14159. NPC names are unique. A route may have one stop: the NPC walks there and then, with
`Once`, goes `Idle` with `RouteDone`; with `Loop` or `PingPong` it arrives again after each `wait`.

## Signatures

```rust
NpcSet::parse(points: &str, files: &[(&str, &str)] /* (npc name, text) */, names: &Names, spawns: &[(&str, Vec3)])
    -> Result<NpcSet, Errors>
enum Target { Player, Npc(usize) }
enum State { Idle, Route, GoTo(u8), Talk(Target), React { action: u16, left: u32 /* steps */ },
             Follow(Target), Flee(Target), Attack(Target), Disabled }
enum NpcEvent { Arrived { npc: usize, point: u8 }, RouteDone { npc: usize }, Unreachable { npc: usize, point: u8 },
                Stuck { npc: usize }, Saw { npc: usize }, Heard { npc: usize, noise: u16 }, Died { npc: usize } }
```

## Game code

```rust
let actions: Vec<(&str, f32)> = character.actions().iter().map(|a| (a.name(), a.seconds())).collect();
let names = Names { characters: &[CharacterNames { name: "soldier", actions: &actions }], noises: &["shot"], ..Names::NONE };
let set = NpcSet::load_dir("game/data/npcs", &names, &fps::level::spawns(&package))?;   // every problem at once
let mut npcs = Npcs::new(set, &mut bodies)?;               // one kinematic body per NPC
let scene = Scene { world: &world, moving: bodies.colliders() };
npcs.check(scene)?;                                        // start in a wall, stops with no way
npcs.bind(&story)?;                                        // story points, actors, animations

// every 60 Hz step
bodies.step(&world, &mut impacts);                         // bodies first
npcs.step(&world, &mut bodies, &NpcInput { player, view: camera.position, view_dir: camera.forward });
npcs.report(&mut story);                                   // raises `<npc>_arrived`
story.step(&input);
for event in story.events.drain() { npcs.handle(&event); }
for i in 0..npcs.len() { let a = npcs.anim(i); /* position(i), a.yaw, action_name(i, a.action) */ }
```

`Anim`: `action` (play it when it changes), `rate` (`player.set_speed(rate)`, matches feet to ground),
`yaw`, `look` (direction for `anim::LookAt`, `None` looks ahead), `attack` (true for one step: pass to
`WeaponInput::use_pressed`, or take `strike(i)`: the target and the damage of its file in that step, else `None`).
`fps::Stage` turns a strike at the player into damage unless something stands between them.

Commands: `go_to(i, npcs.point("booth"))`, `follow_route`, `idle`, `talk(i, Target::Player)`,
`end_talk`, `react(i, "action")`, `follow`, `flee`, `attack`, `disable`, `block_link(a, b, true)`,
`noise(index, position, radius)`, `damage(&Damage, &mut bodies)`. Events in `npcs.events`: `Arrived`, `RouteDone`,
`Unreachable`, `Stuck`, `Saw`, `Heard`, `Died`.

Commands act at once, so of several in one step the last wins; `talk` and `react` are interruptions
(below). `Disabled` is final until a `restore`. A `Target::Npc` that does not exist is ignored.

To damage an NPC, pass the `Damage` of a bullet or blade, or build one; only `target` and `amount`
matter here:

```rust
let Some(body) = npcs.body(i) else { return }; // dead or gone
let hit = Damage { source: combat::NOBODY, target: Bodies::object(body), amount: 25.0,
                   point, direction, impulse: 0.0, kind: 0 };
npcs.damage(&hit, &mut bodies);
```

`Bodies::object` names a slot, which a later body may reuse. Do not despawn an NPC's body yourself:
if you do, the next `step` or `damage` notices, disables the NPC and `body(i)` returns `None`. Until
then `npc_of` can claim a new body in that slot.

## States

`Idle`, `Route`, `GoTo`, `Talk`, `React`, `Follow`, `Flee`, `Attack`, `Disabled`.

- `Talk` and `React` are interruptions: afterwards the NPC returns to what it did. A `React` during a
  `Talk` returns to the talk; if the talk ends meanwhile, to what it did before the talk.
- After an interruption the rest of a waypoint `wait` and the stop's `face` are kept. Any other
  command drops them.
- `GoTo` ends in `Idle`. Call `follow_route` to start the route again.
- `Flee` picks a point further from the threat; with none it stays. At 20 m it returns to its route.
- `Seen` only triggers from `Idle` and `Route`. The cause of every reaction is the player.

## Story

| Story event | NPC (actor with the same name) |
|---|---|
| `Move(actor, point, _)` | `GoTo(point)` at walk speed; the seconds are ignored, nobody teleports |
| `Anim(actor, anim)` | `React` for the length of that action, if the character has it |
| subtitle of the actor inside a dialogue | `Talk(Player)` until the last dialogue ends |

To make a sequence wait for a walk, declare the event `guard_arrived` and write
`[Move("guard", "booth", 0.0), WaitEvent("guard_arrived")]`. Skipping such a sequence stops at the wait
until the NPC is there.

## Movement

- NPCs walk with the physics `Character`: walls stop them, kerbs are climbed, they stand on the ground.
- Their bodies are on `NPC_LAYER` and collide with every other layer. `Scene { moving: bodies.colliders() }`
  holds them: bullets and blades filter `Layers::ALL` or `NPC_LAYER`; `npcs.npc_of(hit.object)` says who.
  `npcs.body(i)` is the handle, for `Filter::exclude`.
- A death despawns the body: no more hits, no more contact. `disable` keeps it.
- They push loose bodies as a character does (300 N, about 50 kg); heavier ones are walls. Bodies push
  them aside but give them no speed. Nothing on a path is planned round unless it blocks the line to a point.
- The player's `Character` is solid to them. A sight ray that ends within 0.5 m of `input.player` counts
  as seen.
- They steer round the player and each other. Where two cannot pass, after 1.5 s they pass through each
  other for 2 s. They never do that with the player; they wait.
- Stuck (no 0.2 m progress in 1.5 s): an `E1060` line on stderr (`npcs.log = false` stops it) and
  `Stuck`; re-plan, then give up that link, then `Unreachable` and another try after 3 s.
- Further than 30 m from `view`, or behind it beyond 10 m: 10 Hz, one sweep and one ray instead of six
  character steps (the full step runs when anything is near, and on a moving body). Arrival stays exact.
- Perception: from the NPC's eyes (0.9 `height`), one ray to the player's eyes (1.6 m) at 5 Hz. NPC `i`
  looks on the steps where `(step + i) % 12 == 0`.
- `look`: inside the cone it looks for 3 s and away for 2 s, NPC `i` shifted by 17 `i` steps; a talk
  partner inside or outside the cone is looked at all the time.
- `save()` / `restore(&save, &world, &mut bodies)`: serde state of every NPC; it refuses other points or
  NPC names and gives every NPC a new body, so old handles are stale. Story links (`bind`) are not saved.
  Other bodies are the game's to save.

## Saves

For a complete physics checkpoint use `npcs.save_with_bodies()` and save `bodies.save()`
separately. After rebuilding and binding NPCs, restore Bodies first. Then
`npcs.adopt(&saved, &bodies)?` restores characters, handles, animation and arrival state
without spawning bodies. Drain events before saving.

`NpcsSave` holds the step counter, point names, closed links and dialogue depth; per NPC its name,
position, health, velocity, whether it is in the air, ground speed and state machine (state, return
state, talk partner, heading, route progress and wait, path, given-up links, stuck, ghost, attack and
look counters). A save is untrusted input: `restore` checks every field first, and one that is out of
range gives one `E1056` naming all of them (`guard.look_for, save.step`), changing nothing. Saves
without the velocity, air, speed and dialogue fields still load.

## Cost

`npc_bench`, 2026-12-29, release, 16 NPCs all walking, 100352 triangles, 20000 steps, machine busy
(load average 23 to 31 on 8 threads). Thread CPU time per step: all at 60 Hz mean 0.20 ms, p99 0.28-0.30 ms;
all at 10 Hz mean 0.02 ms, p99 0.03-0.04 ms. Wall-clock p99 was 2.4-7.6 ms from preemption by other
programs. 0 allocations. Not measured on an idle machine.

## Errors

| Code | Meaning |
|---|---|
| E1050 | folder, `points.ron` or NPC file unreadable |
| E1051 | RON syntax or unknown field |
| E1052 | unknown point, character, action or noise (with the closest name) |
| E1053 | value out of range or inconsistent |
| E1054 | more than 16 NPCs, 128 points or 256 route stops |
| E1055 | `check`: no chain of links between route stops (a clear straight line does not count) |
| E1056 | save does not match the data, or a value is out of range |
| E1057 | `check`: start inside a solid |
| E1060 | stuck (run time) |

## Limits

One target for perception and reactions (the player). No groups, no cover, no ranged combat tactics:
`Attack` walks to `range` and presses use. `check` cannot see walls across a link; a blocked link shows
up as `Stuck` when walked. Moving obstacles are only seen if they are on `DEFAULT`.
