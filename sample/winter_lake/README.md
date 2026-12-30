# Last light at the lake

Original procedural models, textures and idle animations for Story Engine. All assets here
are dedicated to the public domain under CC0 1.0. No external source images or models.

From the repository root run

    cargo run --release -p story-engine-pack --example winter_lake
    story-engine check sample/winter_lake
    story-engine preview sample/winter_lake/kneeling.glb --clip idle --frames 5 --out idle.png
    story-engine preview sample/winter_lake/lake.glb --node tree2 --out spruce.png

The example regenerates the four GLBs and renders a single headless 1600×900 frame to
`target/shots/winter-lake.png`. The example owns the main camera, placement, sky, fog,
sun, contact shadows and animation time. Each person has a separate skin and a 3.2 s
`idle` clip for breathing and looking around. These are posed models with three joints,
not locomotion rigs.

The lake mesh, node and material are all named `ice`. Its plane is y = 0. The scratches
are in the base colour texture. The example does not render a planar reflection.
`tree0` is a bare tree. `tree1`, `tree2` and `tree3` show the three spruce variants.
The level loader reduces the three 2,016-triangle branch meshes to 299, 227 and 387 triangles at distance. The default detail threshold
is 50 internal pixels, so close trees can all use full detail. The scene contains
98,820 triangles before culling, including the characters. The example asserts the
100,000 visible triangle budget and zero rejected instances.
