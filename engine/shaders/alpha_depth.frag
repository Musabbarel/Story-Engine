#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "textures.glsl"

// Behind forward.vert: depth of alpha-tested surfaces, so that the real shader runs for visible pixels only.
layout(location = 2) in vec3 v_uv;
layout(location = 4) flat in uint v_instance;

void main() {
    uint m = instances[v_instance].material;
    if (sample_layer(materials[m].tex[0], v_uv.xy / v_uv.z).a < materials[m].alpha_cutoff) {
        discard;
    }
}
