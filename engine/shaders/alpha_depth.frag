#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "textures.glsl"

// Behind forward.vert: depth of alpha-tested surfaces, so that the real shader runs for visible pixels only.
layout(location = 2) in vec3 v_uv;
// From the vertex shader: looking them up here would cost more than the rest of this shader.
layout(location = 7) flat in uvec2 v_texture;

void main() {
    if (sample_layer(v_texture.x, v_uv.xy / v_uv.z).a < uintBitsToFloat(v_texture.y)) {
        discard;
    }
}
