#version 450

// Binding 0: 24-byte `Vertex`. Its uv2 (unorm16x2 at byte 20) is location 3, bound when lightmaps arrive (F4).
layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec4 in_normal;
layout(location = 2) in vec2 in_uv;

// Binding 1: 64-byte `GpuInstance`: rows of the 3x4 world matrix, then (layer, tint rg, tint ba, flags).
layout(location = 4) in vec4 inst_row0;
layout(location = 5) in vec4 inst_row1;
layout(location = 6) in vec4 inst_row2;
layout(location = 7) in uvec4 inst_material;

layout(push_constant) uniform ForwardPush {
    mat4 view_proj;
} pc;

layout(location = 0) out vec3 v_normal;
layout(location = 1) out vec2 v_uv;
layout(location = 2) flat out vec3 v_tint;
layout(location = 3) flat out uvec2 v_layer_flags;

void main() {
    vec4 p = vec4(in_pos, 1.0);
    vec3 world = vec3(dot(inst_row0, p), dot(inst_row1, p), dot(inst_row2, p));
    gl_Position = pc.view_proj * vec4(world, 1.0);

    // The rows of the cofactor matrix keep normals right under non-uniform scale without an inverse.
    vec3 n = in_normal.xyz;
    v_normal = vec3(dot(cross(inst_row1.xyz, inst_row2.xyz), n),
                    dot(cross(inst_row2.xyz, inst_row0.xyz), n),
                    dot(cross(inst_row0.xyz, inst_row1.xyz), n));
    v_normal = normalize(v_normal);
    v_uv = in_uv;
    v_tint = vec3(unpackHalf2x16(inst_material.y), unpackHalf2x16(inst_material.z).x);
    v_layer_flags = uvec2(inst_material.x, inst_material.w);
}
