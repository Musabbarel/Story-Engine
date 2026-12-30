# Author files

Create these Markdown files in `plan/`. Replace sample values. Keep IDs stable.
The example is a proposed game called Last Cup. It is separate from the shipped test world.

## brief.md

- Story verbatim — “Give the watchman his last cup before sunrise.”
- Fixed — watchman receives cup. Assumed — dawn is visual, no timer.
- Language, controls, target machine, frame budget, art reference, exclusions, review points.
- Decisions — date, who chose, reason, affected IDs.

## parts.md

| Beat | Source phrase | Player does | Feedback | State change |
|---|---|---|---|---|
| B1 | last cup | take cup | empty table | carrying true |
| B2 | give | use near guard | thanks | delivered true |

## map.md

Start C1 yard R1. Enter cottage R2 for B1. Return to R1 for B2.
Without cup, guard points inside. On retry restore C1 entry. End on delivered.
Draw one line per alternative. Record what crosses each boundary.

## chapters.md

| ID | Goal | Entry | Regions in order | Beats | Checkpoint | Exit |
|---|---|---|---|---|---|---|
| C1 | deliver | empty hands | R1 R2 R1 | B1 B2 | yard start | delivered, credits |

## regions/R1.md

- XYZ metres, Y up, forward -Z. Yard 12 × 10 on XZ, floor Y=0.
- Player feet (0,0.02,4), yaw 0. Guard (3,0,2). Door visible ahead.
- North wall Z=-5. Leave X=-0.8 to 0.8 clear, height 2.3. Match R2 south entrance.
- Trigger T1 bounds (2,0,1) to (4,2,3). Use with carrying and no delivery.
- Result B2 once. Save delivered. Test outside, inside, re-entry and restored state.
- List solid boxes, movable nodes, lights, sounds, asset IDs and return spawn.

## characters.md

| ID | Role | Place | Height | Rig | Clips | Interaction | Evidence |
|---|---|---|---|---|---|---|---|
| guard | recipient | R1 | 1.75 m | person | idle, talk | T1 | pending |

## assets.md

| ID | Beat | Source and export | Size | Pivot or cue | Budget | Rights and date | Proof |
|---|---|---|---|---|---|---|---|
| cup | B1 | art/cup.blend, cup node in level.glb | 14 cm | base | aim 200 triangles | original, record date | pending |

Include audio duration, gain and loop, effects count and lifetime, clip events and sockets.
Keep actual licence texts with the assets. Track source files even for generated art.

## progress.md

- Root, engine revision, game package and executable, working directory, build command.
- Current C1 / R1 / step 7. Last decision and review status. Open questions.
- Changed files and dependent IDs. Exact command, input recording, frame number, expected state.
- Last pass and failed attempts with dates, actual results and evidence paths.
- Next action — walk south from R2 with cup. If blocked inspect the return collider.
- Repeat rows for each step and region. End with release contents, rights, hardware and untested paths.
