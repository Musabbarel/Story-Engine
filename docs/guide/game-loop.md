# Start a game from the working sample

TODO(game-api) — Recheck this integration when the first-person API changes.

Use a separate working copy of the repository for the game. Keep the workspace layout
and start with [the included game](../../game/Cargo.toml). Follow [install](install.md)
before editing. Use a distinct `game_id` and title in [main.rs](../../game/src/main.rs)
so the new game has its own user data. Keep the binary name until launch tests pass.

1. Follow `load` and `packages` to load models and game data. Preserve the
   [required spawns](../../game/assets/README.md) while changing a room.
2. The sample calls `story_engine::fps::run(about, load)`. Its `App` implements `FirstPerson`.
   Adapt `Game::step` in [lib.rs](../../game/src/lib.rs) for game rules.
   See [step order](../ai/fps.md#a-step-in-order) and [the walking example](../../engine/examples/fps.rs).
3. Keep drawing during loading. Forward events and apply audio, HUD and saves as described
   in [game responsibilities](../ai/fps.md#what-the-game-must-do-itself).
4. Change one [dialogue](dialogue.md), rebuild and [replay](testing.md).
   Then replace rooms and dependent rules together. Remove unused sample systems only
   after their registrations, spawns, menu entries and save references are accounted for.

For a missing model or name, compare the first load error with the asset inventory.
The orchard assets use different names. A package from the CLI needs a game to load it.
