#version 450
#extension GL_GOOGLE_include_directive : require

// Runs at internal resolution: 9 times fewer pixels than a 720p output.

layout(set = 0, binding = 0) uniform sampler2D u_scene;
layout(set = 0, binding = 1) uniform sampler2D u_bloom;
layout(set = 0, binding = 2) uniform sampler3D u_table;

#include "post_push.glsl"

// Fixed per pipeline, so that an option that is off costs nothing.
layout(constant_id = 0) const uint OPTIONS = 0u;
const uint BLOOM = 1u;
const uint TABLE = 2u;

layout(location = 0) in vec2 v_uv;

layout(location = 0) out vec4 out_color;

const float BAYER4[16] = float[16](
     0.0,  8.0,  2.0, 10.0,
    12.0,  4.0, 14.0,  6.0,
     3.0, 11.0,  1.0,  9.0,
    15.0,  7.0, 13.0,  5.0
);

// Narkowicz ACES fit.
vec3 tonemap(vec3 x) {
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), 0.0, 1.0);
}

vec3 linear_to_srgb(vec3 c) {
    return mix(c * 12.92, 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055, greaterThan(c, vec3(0.0031308)));
}

void main() {
    ivec2 px = ivec2(gl_FragCoord.xy);
    vec3 hdr = texelFetch(u_scene, px, 0).rgb;

    if ((OPTIONS & BLOOM) != 0u) {
        hdr += textureLod(u_bloom, v_uv, 0.0).rgb * pc.bloom_intensity;
    }

    vec3 srgb = linear_to_srgb(tonemap(hdr * pc.exposure));

    if ((OPTIONS & TABLE) != 0u) {
        // From texel center to texel center. Before the dither, so that the graded colors are the reduced ones.
        float n = float(textureSize(u_table, 0).x);
        srgb = textureLod(u_table, srgb * ((n - 1.0) / n) + 0.5 / n, 0.0).rgb;
    }

    // Dither before the upscale, so that the pattern grows with the image.
    float threshold = (BAYER4[(px.y & 3) * 4 + (px.x & 3)] + 0.5) / 16.0 - 0.5;
    srgb = floor(srgb * pc.color_steps + threshold * pc.dither + 0.5) / pc.color_steps;

    // Target and output are UNORM on an sRGB display: write encoded values as they are.
    out_color = vec4(srgb, 1.0);
}
