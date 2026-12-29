#version 450
#extension GL_GOOGLE_include_directive : require
#include "vertex.glsl"

layout(location = 0) out vec2 v_uv;
layout(location = 1) flat out uint v_material;

void main() {
    v_material = instances[gl_InstanceIndex].material;
    gl_Position = frame.shadow_view_proj * vec4(world_position(materials[v_material].flags), 1.0);
    v_uv = in_uv;
}
