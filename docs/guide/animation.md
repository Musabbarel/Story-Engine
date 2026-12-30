# Animation: clips, actions and footsteps

A clip is a motion stored in the model file: bone rotations over time. An action is a named entry in
`characters/<name>.ron` that says which clip to play, how fast, whether it loops and which events it fires.
The engine plays clips on the CPU, blends between actions and turns the head towards a target. It has no
inverse kinematics, no physics-driven limbs and no retargeting between different skeletons.

## Where it lives

| What | File |
|---|---|
| Clips | inside `game/assets/person.glb` and `hands.glb` |
| Actions, fades, event times | `game/data/characters/person.ron`, `hands.ron` |
| Event names the game knows | `EVENTS` in `game/src/content.rs` |
| Script that makes example clips | [make_person.py](characters.md#add-a-new-person-without-a-modelling-tool) |
| Reference | [animation](../ai/animation.md) |

The test game knows these events: `foot`, `hit_start`, `hit_end`, `eject`, `reload_done`, `release`.

## Add a new clip

The example makes the person wave. It was checked and previewed.

1. In `make_person.py`, above the line `clip("react", ...`, add:

~~~python
# Right arm up, then the forearm swings side to side. rz turns about the forward axis.
clip("wave", [0, 0.3, 0.6, 0.9, 1.2, 1.5],
     {"upper_arm_r": [rz(0), rz(150), rz(150), rz(150), rz(150), rz(0)],
      "lower_arm_r": [rz(0), rz(20), rz(-30), rz(20), rz(-30), rz(0)]})
~~~

`clip(name, times, turns)`: `times` are seconds; `turns` gives each bone one rotation per time. `rx(deg)`
turns about the sideways axis (positive moves a hanging limb forward). `rz(deg)` turns about the forward axis.
Rotations are relative to the parent bone, from the rest pose.

2. Add the action to `characters/person.ron`, above the `react` line:

~~~ron
    (name: "wave", clip: "wave", fade: 0.2),
~~~

3. Run and check.

~~~sh
python3 make_person.py
story-engine check person.gltf characters/person.ron
story-engine preview person.gltf --clip wave --out wave.png
~~~

4. Expected: 0 errors. `wave.png` shows 8 pictures: arm down, raised, swinging, down again.
5. Play it from the game: an NPC reaction `do: React("wave")` plays the action
   ([NPC reactions](npc.md)). Starting it from a story event needs game code: TODO(game-api).

## Change an animation

### Make footsteps match the walk

A `foot` event plays a step sound. Put it at the moment each foot lands. For the script's walk the right
foot lands at 0.0 s and the left at 0.5 s; for its run at 0.0 and 0.3 s.

~~~ron
    (name: "walk", clip: "walk", fade: 0.2, loop: true,
     events: [(time: 0.0, event: "foot"), (time: 0.5, event: "foot")]),
~~~

The test game's own `person.ron` uses other times (0.25 and 0.75 s).

### Match walking speed and clip

If feet slide, the body speed and the clip disagree.

1. Run `story-engine preview person.gltf --clip walk --out walk.png` and read `ground_speed_m_s` in the
   JSON. It is the speed of the standing foot. The script's walk gives about 1.3 (the third number).
2. In the NPC file set `walk_clip_speed` to that number and `walk_speed` to the speed you want
   ([NPC fields](../ai/npc.md#folder)). The clip then plays faster or slower to fit.
3. `largest_slide_mm` says how far a foot drifts from a steady speed. A simple swing clip like the
   script's drifts over 100 mm; lower it with more key times shaped to hold the foot still.

### Change speed, blending, looping

Edit the action in `characters/<name>.ron`; no model change.

| Effect | Field | Unit, values | Default |
|---|---|---|---|
| Which clip | `clip` | a clip name in the model | required |
| Cross-fade into this action | `fade` | seconds | 0 |
| Playback speed | `speed` | factor; negative plays backwards | 1 |
| Repeat | `loop` | true or false | false |
| Events | `events` | `(time: seconds, event: "name")` | none |

### Change the motion itself

Edit the numbers in `clip(...)` or `gait(name, seconds, leg, knee, arm, elbow)`: seconds is one loop, then
the swing of the upper leg, knee bend, arm swing and elbow bend in degrees. In Blender, edit the action
and export again.

### Check a clip

| JSON field | Good value |
|---|---|
| `lowest_point.y` | 0 or slightly below |
| `skins[].loop_seam.distance_mm` | near 0 for a looping clip |
| `skins[].bad_bones` | empty |
| `skins[].feet.ground_speed_m_s` | the speed you move the body |
| `not_played` | empty |

## What goes wrong

| Symptom or code | Cause | Fix |
|---|---|---|
| E0656 `animation_name` | action names a clip or event that does not exist | use the name the message suggests |
| E0655 `animation_action` | negative fade, same event twice at one time, bad value | fix the action |
| E0653 | times not increasing, or wrong number of values | one value per time |
| Loop jumps once a cycle | first and last key differ | make them equal |
| Step sound late or early | event time wrong | set it to the contact time |
| Animation never plays | nothing calls that action | use it in an NPC reaction or game code |
| Part of the body does not move | the animated node is not a bone of the skin (`not_played`) | animate the bone |

A one-shot clip may end in another pose than it starts (`death` does).
