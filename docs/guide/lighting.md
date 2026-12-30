# Light a room

Choose a reference view of the entrance, an interior corner and a moving face.
Keep the camera fixed for each comparison. Use [the lighting example](../../engine/examples/lighting.rs)
for the `Environment` sent to each draw.

1. Set sky and ground ambient for unbaked objects. Choose a sun direction and sky colour.
2. [Bake](baking.md) fixed walls and fixtures. Check static surfaces against moving props using probes.
3. Add a point light for a moving lamp or a spot for a beam. Use linear RGB.
   Keep within 16 point or spot slots. Pick one live shadow source.
4. Tune fog last. Check silhouettes, then compare the same screenshots and GPU timings.

If the guard is black next to a bright wall, inspect probe coverage and ambient light.
If one lamp doubles in brightness, check whether you count it in both paths.
See [light choice](../ai/lighting.md#what-to-use), [shadows](../ai/lighting.md#live-shadow)
and [probes](../ai/lighting.md#probes).
