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
layout(location = 4) flat out uint v_instance;
layout(location = 5) out vec3 v_haze;

void main() {
    uint flags = materials[instances[gl_InstanceIndex].material].flags;
    vec4 rows[3] = instances[gl_InstanceIndex].rows;
    v_world = world_position(flags);

    // The cofactor matrix keeps normals right under non-uniform scale; its sign fixes mirrored objects.
    vec3 c0 = cross(rows[1].xyz, rows[2].xyz);
    vec3 n = vec3(dot(c0, in_normal.xyz),
                  dot(cross(rows[2].xyz, rows[0].xyz), in_normal.xyz),
                  dot(cross(rows[0].xyz, rows[1].xyz), in_normal.xyz));
    v_normal = normalize(dot(rows[0].xyz, c0) < 0.0 ? -n : n);

    vec4 clip = frame.view_proj * vec4(v_world, 1.0);
    if (feature(flags, F_SNAP) && clip.w > 0.0) {
        clip.xy = round(clip.xy / clip.w * frame.half_size) / frame.half_size * clip.w;
    }
    gl_Position = clip;
    // Behind the camera w is negative, so clamp: such vertices only matter after clipping.
    float w = feature(flags, F_AFFINE) ? max(clip.w, 0.01) : 1.0;
    v_uv = vec3(in_uv * w, w);
    v_uv2 = in_uv2;
    v_instance = gl_InstanceIndex;
    // Per vertex, because the direction lookup is dear and haze has no detail. A blurred mip for the same reason.
    v_haze = (frame.flags & S_FOG) != 0u
        ? sky_base(normalize(v_world - frame.eye), frame.sky_max_lod * 0.6) : vec3(0.0);
}
