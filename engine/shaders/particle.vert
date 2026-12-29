#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "sky.glsl"

// `GpuParticle` in render/smoke.rs: position, diameter, rotation, color, texture layer | additive << 31, light.
layout(set = 0, binding = 11, std430) readonly buffer Particles { uint particles[]; };

layout(location = 0) out vec3 v_uv;
layout(location = 1) flat out vec4 v_color;
layout(location = 2) flat out vec2 v_glow_soft;   // 1 = additive; 1 / soft distance
layout(location = 3) out float v_depth;           // meters along the view direction
layout(location = 4) flat out vec4 v_fog;

void main() {
    const vec2 CORNERS[6] = vec2[6](vec2(-1, -1), vec2(-1, 1), vec2(1, 1), vec2(-1, -1), vec2(1, 1), vec2(1, -1));
    vec2 corner = CORNERS[gl_VertexIndex];
    uint at = uint(gl_InstanceIndex) * 8u;
    vec3 center = uintBitsToFloat(uvec3(particles[at], particles[at + 1u], particles[at + 2u]));
    float size = uintBitsToFloat(particles[at + 3u]);
    float turn = uintBitsToFloat(particles[at + 4u]);
    float s = sin(turn), c = cos(turn);
    vec2 p = vec2(corner.x * c - corner.y * s, corner.x * s + corner.y * c) * size * 0.5;
    vec3 world = center + normalize(frame.ray_right.xyz) * p.x + normalize(frame.ray_down.xyz) * p.y;
    gl_Position = frame.view_proj * vec4(world, 1.0);
    v_uv = vec3(corner * 0.5 + 0.5, float(particles[at + 6u] & 0xFFFFu));
    v_color = unpackUnorm4x8(particles[at + 5u]) * vec4(rgb9e5(particles[at + 7u]), 1.0);
    v_glow_soft = vec2(float(particles[at + 6u] >> 31), 2.0 / max(size, 1e-3));
    v_depth = dot(world - frame.eye, frame.ray_forward.xyz);
    v_fog = (frame.flags & S_FOG) != 0u
        ? vec4(sky_base(normalize(center - frame.eye), frame.sky_max_lod * 0.6), fog_amount(center)) : vec4(0.0);
}
