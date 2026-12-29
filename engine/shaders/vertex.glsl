// Vertex work shared by the forward and shadow passes, so that both see the same shape.
#include "common.glsl"

// 24-byte `Vertex`.
layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec4 in_normal;
layout(location = 2) in vec2 in_uv;
layout(location = 3) in vec2 in_uv2;

layout(set = 0, binding = 9, std430) readonly buffer Bones { vec4 bone_rows[]; };
// Joint ids and weights, 4 x 8 bit each.
layout(set = 0, binding = 10, std430) readonly buffer Skin { uvec2 skin[]; };

// Blended bone matrix of this vertex. False = the mesh is not skinned.
bool skin_rows(out vec4 rows[3]) {
    uint pose = instances[gl_InstanceIndex].pose >> 1;
    if (pose == 0u) {
        return false;
    }
    uvec2 s = skin[gl_VertexIndex + instances[gl_InstanceIndex].skin_offset];
    uvec4 row = (uvec4(s.x, s.x >> 8, s.x >> 16, s.x >> 24) & 0xFFu) * 3u + (pose - 1u) * 3u;
    vec4 w = unpackUnorm4x8(s.y);
    for (uint i = 0u; i < 3u; i++) {
        rows[i] = bone_rows[row.x + i] * w.x + bone_rows[row.y + i] * w.y
                + bone_rows[row.z + i] * w.z + bone_rows[row.w + i] * w.w;
    }
    return true;
}

vec3 world_position(uint flags) {
    vec4 rows[3] = instances[gl_InstanceIndex].rows;
    vec4 p = vec4(in_pos, 1.0);
    vec4 bones[3];
    if (skin_rows(bones)) {
        p.xyz = vec3(dot(bones[0], p), dot(bones[1], p), dot(bones[2], p));
    }
    vec3 world = vec3(dot(rows[0], p), dot(rows[1], p), dot(rows[2], p));
    if (feature(flags, F_WIND)) {
        // Sways in proportion to the height above the object's origin; the phase differs from plant to plant.
        uint m = instances[gl_InstanceIndex].material;
        float phase = frame.time * materials[m].wind_speed + rows[0].w * 0.7 + rows[2].w * 0.9;
        float height = max(world.y - rows[1].w, 0.0);
        vec2 sway = vec2(sin(phase) + 0.4 * sin(phase * 2.7 + world.y), 0.6 * sin(phase * 0.8 + 1.3));
        world.xz += sway * materials[m].wind_strength * height * 0.7;
    }
    return world;
}
