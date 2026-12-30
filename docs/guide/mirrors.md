# Reflect a moving object

Compare the same built-in scene at the same step.

~~~sh
story-engine run --headless --frames 3 --scene night --features all --screenshot target/night.png
story-engine run --headless --frames 3 --scene night --features all,mirror --screenshot target/mirror.png
~~~

Inspect the reflective surface. For your own scene start from
[the mirror example](../../engine/examples/mirrors.rs). Set `mirror_scale` to 0.5 in
`RenderConfig`. Set the flat surface material's `mirror` with reflectance 0.08,
roughness 0.05 and distortion 0.3 as in [the recipe](../ai/materials.md#mirrors).
Check the surface normal, the camera side and texture alpha if the image is missing.
Move an object in front and behind the plane. Compare GPU time with scale zero.
