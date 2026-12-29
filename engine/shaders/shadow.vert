#version 450
#extension GL_GOOGLE_include_directive : require
#include "vertex.glsl"

layout(location = 0) out vec2 v_uv;
layout(location = 1) flat out uint v_texture;
layout(location = 2) flat out float v_cutoff;

void main() {
    uint material = instances[gl_InstanceIndex].material;
    v_texture = materials[material].tex[0];
    v_cutoff = materials[material].alpha_cutoff;
    gl_Position = frame.shadow_view_proj * vec4(world_position(materials[material].flags), 1.0);
    v_uv = in_uv;
}
