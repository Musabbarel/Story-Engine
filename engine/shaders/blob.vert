#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"

layout(location = 0) out vec3 v_world;
layout(location = 1) out vec2 v_disk;
layout(location = 2) flat out float v_strength;

void main() {
    const vec2 CORNERS[6] = vec2[6](vec2(-1, -1), vec2(1, -1), vec2(1, 1), vec2(-1, -1), vec2(1, 1), vec2(-1, 1));
    v_disk = CORNERS[gl_VertexIndex];
    vec4 rows[3] = instances[gl_InstanceIndex].rows;
    vec4 p = vec4(v_disk.x, 0.0, v_disk.y, 1.0);
    v_world = vec3(dot(rows[0], p), dot(rows[1], p), dot(rows[2], p));
    v_strength = uintBitsToFloat(instances[gl_InstanceIndex].probe[0]);
    gl_Position = frame.view_proj * vec4(v_world, 1.0);
}
