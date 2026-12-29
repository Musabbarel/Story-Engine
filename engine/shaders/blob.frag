#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "sky.glsl"

layout(location = 0) in vec3 v_world;
layout(location = 1) in vec2 v_disk;
layout(location = 2) flat in float v_strength;
layout(location = 0) out vec4 out_color;

// Blending multiplies what is there by 1 - alpha.
void main() {
    float edge = max(1.0 - dot(v_disk, v_disk), 0.0);
    float fog = (frame.flags & S_FOG) != 0u ? fog_amount(v_world) : 0.0;
    out_color = vec4(0.0, 0.0, 0.0, v_strength * edge * (1.0 - fog));
}
