#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "textures.glsl"

layout(location = 0) in vec2 v_uv;
layout(location = 1) flat in uint v_texture;
layout(location = 2) flat in float v_cutoff;

void main() {
    if (sample_layer(v_texture, v_uv).a < v_cutoff) {
        discard;
    }
}
