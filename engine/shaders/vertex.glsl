// Vertex work shared by the forward and shadow passes, so that both see the same shape.
#include "common.glsl"

// 24-byte `Vertex`.
layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec4 in_normal;
layout(location = 2) in vec2 in_uv;
layout(location = 3) in vec2 in_uv2;

vec3 world_position(uint flags) {
    vec4 rows[3] = instances[gl_InstanceIndex].rows;
    vec4 p = vec4(in_pos, 1.0);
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
