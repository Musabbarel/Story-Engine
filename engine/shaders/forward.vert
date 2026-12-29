#version 450
#extension GL_GOOGLE_include_directive : require
#include "vertex.glsl"
#include "sky.glsl"

// Drawn twice for alpha-tested surfaces, with an equal-depth test the second time.
invariant gl_Position;
layout(location = 0) out vec3 v_world;
layout(location = 1) out vec3 v_normal;
layout(location = 2) out vec3 v_uv;     // xy / z; z = clip w turns perspective correction off
layout(location = 3) out vec2 v_uv2;
layout(location = 5) out vec3 v_haze;
layout(location = 6) flat out uvec4 v_ids;   // material, baked, light index, light weight
layout(location = 9) flat out vec3 v_base;
layout(location = 10) flat out uvec4 v_material;   // flags, normal map, emissive map, normal scale
layout(location = 11) flat out vec3 v_emissive;
layout(location = 12) flat out uvec4 v_probe;   // probe +x -x +y -y, or lightmap scale and offset
layout(location = 13) flat out uvec2 v_probe_z;
layout(location = 7) flat out uvec2 v_texture;   // base color, alpha cutoff

void main() {
    uint flags = materials[instances[gl_InstanceIndex].material].flags;
    vec4 rows[3] = instances[gl_InstanceIndex].rows;
    v_world = world_position(flags);

    vec3 normal = in_normal.xyz;
    vec4 bones[3];
    if (skin_rows(bones)) {
        // Bones turn and scale evenly, so their matrix works for normals too.
        normal = vec3(dot(bones[0].xyz, normal), dot(bones[1].xyz, normal), dot(bones[2].xyz, normal));
    }
    // The cofactor matrix keeps normals right under non-uniform scale; its sign fixes mirrored objects.
    vec3 c0 = cross(rows[1].xyz, rows[2].xyz);
    vec3 n = vec3(dot(c0, normal),
                  dot(cross(rows[2].xyz, rows[0].xyz), normal),
                  dot(cross(rows[0].xyz, rows[1].xyz), normal));
    v_normal = normalize(dot(rows[0].xyz, c0) < 0.0 ? -n : n);

    bool held = (instances[gl_InstanceIndex].pose & 1u) != 0u;
    vec4 clip = (held ? frame.held_view_proj : frame.view_proj) * vec4(v_world, 1.0);
    if (feature(flags, F_SNAP) && clip.w > 0.0) {
        clip.xy = round(clip.xy / clip.w * frame.half_size) / frame.half_size * clip.w;
    }
    gl_Position = clip;
    // Behind the camera w is negative, so clamp: such vertices only matter after clipping.
    float w = feature(flags, F_AFFINE) ? max(clip.w, 0.01) : 1.0;
    v_uv = vec3(in_uv * w, w);
    v_uv2 = in_uv2;
    v_probe = uvec4(instances[gl_InstanceIndex].probe[0], instances[gl_InstanceIndex].probe[1],
                    instances[gl_InstanceIndex].probe[2], instances[gl_InstanceIndex].probe[3]);
    v_probe_z = uvec2(instances[gl_InstanceIndex].probe[4], instances[gl_InstanceIndex].probe[5]);
    uint m = instances[gl_InstanceIndex].material;
    v_base = materials[m].base_color;
    v_emissive = materials[m].emissive;
    v_material = uvec4(flags, materials[m].tex[2], materials[m].tex[1], floatBitsToUint(materials[m].normal_scale));
    v_texture = uvec2(materials[instances[gl_InstanceIndex].material].tex[0],
                      floatBitsToUint(materials[instances[gl_InstanceIndex].material].alpha_cutoff));
    v_ids = uvec4(instances[gl_InstanceIndex].material, instances[gl_InstanceIndex].baked,
                  instances[gl_InstanceIndex].light_index, instances[gl_InstanceIndex].light_weight);
    // Per vertex, because the direction lookup is dear and haze has no detail. A blurred mip for the same reason.
    v_haze = (frame.flags & S_FOG) != 0u
        ? sky_base(normalize(v_world - frame.eye), frame.sky_max_lod * 0.6) : vec3(0.0);
}
