# Make a door block and release the player

Use [the starter walk test](../../pack/examples/starter_assets/verify.rs) as a collision example.
Keep the frame and floor static. Give the leaf a separate moving shape.
Place its hinge on the low-X edge as in the orchard. Use metres and radians.

At 60 Hz move kinematic objects first, advance bodies, then move the player.
Query the resulting scene for focus. Keep the drawing transform tied to that same body.
For a loose crate use a dynamic body. Stop applying forces once it rests.

Test the closed door, a full opening, a corner graze and a return while closing.
If the player passes through, inspect layers and shape bounds. If an invisible wall remains,
check for a duplicate static collider. Test fast moving objects against thin barriers too.
See [step order](../ai/physics.md#order-of-one-60-hz-step), [queries](../ai/physics.md#shapes-world-and-queries)
and [character motion](../ai/physics.md#character).
