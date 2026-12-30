# Design the route

Use the [plan templates](../../skill/story-engine-game/references/plans.md).
Start with one sentence per required outcome. Give each an action the player can perform,
a cue they can perceive and a condition you can test after loading a save.

Example — the player brings a cup to a guard. Draw the yard and cottage as two regions.
A visit to the guard before pickup supplies a hint. A return after pickup ends the chapter.
Keep the cup state through both crossings. Assign one owner for that state.
A region can be part of the same GLB. A chapter is a planning unit.

1. Mark entry feet, view direction, target and exit on a metre grid.
2. Draw what blocks movement separately from what blocks sight.
3. Assign trigger IDs and test both sides of each boundary. See [trigger rules](../ai/story.md#triggers).
4. Budget the view seeing both regions through the doorway. Count repeated props.
5. Build [one room](level.md). Time a walk without art. Verify hint, pickup, return and credits.
6. Record a failure route and a save midway. Reuse both when final art replaces the boxes.
