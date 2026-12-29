#version 450

// Blurs the smaller image while it is added to the next larger one.
layout(set = 0, binding = 0) uniform sampler2D u_image;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

void main() {
    vec2 texel = 1.0 / vec2(textureSize(u_image, 0));
    vec3 sum = vec3(0.0);
    for (int i = 0; i < 4; i++) {
        sum += textureLod(u_image, v_uv + vec2((i & 1) * 2 - 1, (i & 2) - 1) * 0.75 * texel, 0.0).rgb;
    }
    // Alpha 0: the blend state adds.
    out_color = vec4(sum * 0.25, 0.0);
}
