#version 450

layout(set = 0, binding = 0) uniform sampler2DArray u_albedo;

layout(location = 0) in vec3 v_normal;
layout(location = 1) in vec2 v_uv;
layout(location = 2) flat in vec3 v_tint;
layout(location = 3) flat in uvec2 v_layer_flags;

layout(location = 0) out vec4 out_color;

const uint FLAG_UNLIT = 1u;

void main() {
    vec3 color = texture(u_albedo, vec3(v_uv, float(v_layer_flags.x))).rgb * v_tint;
    if ((v_layer_flags.y & FLAG_UNLIT) == 0u) {
        // Fixed shade so geometry reads before lighting exists. F4 replaces this block with lightmap + lights.
        vec3 n = normalize(v_normal);
        color *= mix(0.28, 0.85, 0.5 * n.y + 0.5) + 0.35 * max(dot(n, vec3(0.408, 0.816, 0.408)), 0.0);
    }
    out_color = vec4(color, 1.0);
}
