# Give the surface a purpose

For painted plaster use a tiled base texture. For a lit sign add an emissive mask.
To light the floor below the sign add a light or bake the illumination.
For glass use the [transparency rules](../ai/render.md#see-through-surfaces).
Use [mirrors](mirrors.md) when moving objects need a planar reflection.

For a runtime brick wall follow [the material example](../ai/materials.md).
Load the colour array and a separate linear normal array. Select an existing layer in each.
Set the normal strength to 1.0 and inspect the wall from a grazing angle.
If E0403 appears, check array type, layer bounds and handle lifetime.
Check UVs for zero-area faces if the bumps twist. Keep custom shaders separate
from incompatible texture options. See [shader constraints](../ai/materials.md#custom-material-shader).
