# Non-player characters (`angine_engine::npc`)

Border guards, passers-by, a few enemies: data files plus a small state machine. At most 16 NPCs and
128 points. Each NPC is a physics `Character` with a kinematic body in `Bodies`; this module says what to
show and draws nothing.
Metres, seconds, radians, Y up. Heading (`yaw`, `face`) 0 looks along -Z, positive turns left.

    cargo run --release -p angine-engine --example npc         # data in engine/examples/npcs/, plot in target/shots/
    cargo run --release -p angine-engine --example npc_bench   # step time

## Folder

`points.ron`: named points (feet positions on the ground) and the links you draw between them.
There is no navigation mesh: NPCs walk along links, found with A*.

```ron
(points: [(name: "gate", at: (0.0, 0.0, 0.0)), (name: "booth", at: (0.0, 0.0, -6.0))],
 links: [("gate", "booth")])
```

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
    attack: (range: 1.5, every: 1.2),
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

## Game code

```rust
let actions: Vec<(&str, f32)> = character.actions().iter().map(|a| (a.name(), a.seconds())).collect();
let names = Names { characters: &[CharacterNames { name: "soldier", actions: &actions }], noises: &["shot"] };
let set = NpcSet::load_dir("game/data/npcs", &names)?;     // every problem at once
let mut npcs = Npcs::new(set, &mut bodies)?;               // one kinematic body per NPC
let scene = Scene { world: &world, moving: bodies.colliders() };
for e in npcs.check(scene) { eprintln!("{e}"); }           // start in a wall, stops with no way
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
`WeaponInput::use_pressed`).

Commands: `go_to(i, npcs.point("booth"))`, `follow_route`, `idle`, `talk(i, Target::Player)`,
`end_talk`, `react(i, "action")`, `follow`, `flee`, `attack`, `disable`, `block_link(a, b, true)`,
`noise(index, position, radius)`, `damage(&Damage, &mut bodies)`. Events in `npcs.events`: `Arrived`, `RouteDone`,
`Unreachable`, `Stuck`, `Saw`, `Heard`, `Died`.

## States

`Idle`, `Route`, `GoTo`, `Talk`, `React`, `Follow`, `Flee`, `Attack`, `Disabled`.

- `Talk` and `React` are interruptions: afterwards the NPC returns to what it did. A `React` during a
  `Talk` returns to the talk; if the talk ends meanwhile, to what it did before the talk.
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
- Perception: one ray to the player's eyes (1.6 m) at 5 Hz, spread over the steps.
- `save()` / `load(&save, &world, &mut bodies)`: serde state of every NPC; load refuses other points or
  NPC names and gives every NPC a new body, so old handles are stale. Story links (`bind`) are not saved;
  `block_link` state is. Other bodies are the game's to save.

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
| E1054 | more than 16 NPCs or 128 points |
| E1055 | `check`: no way between route stops |
| E1056 | save does not match the data |
| E1057 | `check`: start inside a solid |
| E1060 | stuck (run time) |

## Limits

One target for perception and reactions (the player). No groups, no cover, no ranged combat tactics:
`Attack` walks to `range` and presses use. `check` cannot see walls across a link; a blocked link shows
up as `Stuck` when walked. Moving obstacles are only seen if they are on `DEFAULT`.
