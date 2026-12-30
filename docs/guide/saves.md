# Persist a checkpoint

Use [the test world save code](../../game/src/save.rs) and [store API](../ai/saves.md#api).
Give each game a distinct ID. Use `SaveStore::open_in` with a separate directory for tests.

1. Handle a checkpoint after the step. Capture story and game state at the same instant.
2. Include region, facing, inventory, physics, NPC state, remaining timers and active interactions.
3. Queue the write with `checkpoint`. Poll for the result before showing success.
4. Load the slot, inspect `damaged`, restore the matching level and story, then restore game state.
5. Rebuild transient handles. Compare the next step with uninterrupted play.

For a concrete regression test see `twenty_checkpoints_match_continuous_play` in the sample.
Test a save during dialogue and another with a running fuse. Corrupt only a disposable copy
and check recovery from the previous save. See [files](../ai/saves.md#files) and [safety](../ai/saves.md#safety).
