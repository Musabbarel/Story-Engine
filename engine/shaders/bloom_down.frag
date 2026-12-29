#version 450
#extension GL_GOOGLE_include_directive : require

// Halves the image. The first step also keeps only what is brighter than the threshold.
layout(constant_id = 0) const uint FIRST = 0u;

layout(set = 0, binding = 0) uniform sampler2D u_image;

#include "post_push.glsl"

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

void main() {
    vec2 texel = 1.0 / vec2(textureSize(u_image, 0));
    vec3 sum = vec3(0.0);
    float weights = 0.0;
    for (int i = 0; i < 4; i++) {
        vec2 offset = vec2((i & 1) * 2 - 1, (i & 2) - 1);
        vec3 c = textureLod(u_image, v_uv + offset * texel, 0.0).rgb;
        float w = 1.0;
        if (FIRST != 0u) {
            // Bright pixels alone in the dark count less, or they would flicker as the camera moves.
            float peak = max(c.r, max(c.g, c.b)) * pc.exposure;
            c *= max(peak - pc.bloom_threshold, 0.0) / max(peak, 1e-4);
            w = 1.0 / (1.0 + peak);
        }
        sum += c * w;
        weights += w;
    }
    out_color = vec4(sum / weights, 1.0);
}
