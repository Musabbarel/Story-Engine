# Fix a failed check

Read every diagnostic. `ölçülen` gives the measured value, `sınır` the limit,
`düzelt` the repair and `bilgi` the explanation command.

~~~sh
story-engine explain E0704
~~~

| Symptom | First repair | Prove it |
|---|---|---|
| E0704 triangle budget | Verify the object's real kind, remove hidden geometry and bevels | Preview the node, then pack |
| E0708 trigger extra | Move trigger bounds to the story file | Check the GLB and run a crossing script |
| E0709 unknown extra | Compare spelling with [node properties](../ai/assets.md#custom-properties-gltf-extras) | Check warnings as well as exit status |
| E1052 missing point | Supply coordinates or a matching spawn | Check level and NPC files together |
| E1200 unknown data | Move the file to a [recognized folder](../ai/assets.md#story-engine-check) or validate it in the game | Load through the owning reader |
| E1300 loading timeout | Keep drawing during load and check level readiness | Repeat headless startup |
| Old lighting after a change | Use a new package path and check pack status | Compare the same camera |

See [the catalogue](../ai/errors.md). Fix the first broken dependency, rerun the original command,
then rerun the whole folder. Never treat an old output file as proof of success.
