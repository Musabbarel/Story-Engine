#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "textures.glsl"

layout(set = 0, binding = 12) uniform sampler2D u_depth;

layout(location = 0) in vec3 v_uv;
layout(location = 1) flat in vec4 v_color;
layout(location = 2) flat in vec2 v_glow_soft;
layout(location = 3) in float v_depth;
layout(location = 4) flat in vec4 v_fog;
layout(location = 0) out vec4 out_color;

// Premultiplied: alpha 0 adds, so one draw does both kinds of blending.
void main() {
    vec4 color = texture(u_textures[frame.particle_texture], v_uv) * v_color;
    float stored = texelFetch(u_depth, ivec2(gl_FragCoord.xy), 0).r;
    float behind = frame.depth.x / (frame.depth.y - (stored - frame.depth.w) * frame.depth.z);
    // Fades where it cuts through a surface, and in front of the eye.
    float a = color.a * clamp((behind - v_depth) * v_glow_soft.y, 0.0, 1.0) * clamp(v_depth * 4.0 - 0.4, 0.0, 1.0);
    float glow = v_glow_soft.x;
    vec3 rgb = mix(mix(color.rgb, v_fog.rgb, v_fog.a), color.rgb * (1.0 - v_fog.a), glow);
    out_color = vec4(rgb * a, a * (1.0 - glow));
}
