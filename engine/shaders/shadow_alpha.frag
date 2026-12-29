#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "textures.glsl"

layout(location = 0) in vec2 v_uv;
layout(location = 1) flat in uint v_material;

void main() {
    if (sample_layer(materials[v_material].tex[0], v_uv).a < materials[v_material].alpha_cutoff) {
        discard;
    }
}
