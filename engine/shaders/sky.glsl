// Sky color and the fog that takes its color from it.
layout(set = 0, binding = 8) uniform sampler2D u_sky;

// Sky without stars and moon. Below the horizon it stays at the horizon color.
vec3 sky_base(vec3 dir, float lod) {
    float up = clamp(dir.y, 0.0, 1.0);
    if ((frame.flags & S_SKY_TEXTURE) != 0u) {
        vec2 uv = vec2(atan(dir.x, -dir.z) * 0.15915494 + 0.5, acos(up) * 0.31830989);
        return textureLod(u_sky, uv, lod).rgb;
    }
    float down = 1.0 - up;
    return mix(frame.sky_zenith, frame.sky_horizon, down * down * down);
}

// Part of the light that fog replaces between the eye and `world`: exponential in distance and height.
float fog_amount(vec3 world) {
    vec3 ray = world - frame.eye;
    float density = frame.fog_density;
    if ((frame.flags & S_IN_MIRROR) != 0u) {
        // Only from the mirror on. The way to the mirror gets its fog when the mirror is drawn.
        float behind = dot(frame.mirror_plane.xyz, frame.eye) + frame.mirror_plane.w;
        float in_front = dot(frame.mirror_plane.xyz, world) + frame.mirror_plane.w;
        vec3 skipped = ray * clamp(behind / (behind - in_front), 0.0, 1.0);
        ray -= skipped;
        density *= exp(-frame.fog_falloff * skipped.y);
    }
    float k = frame.fog_falloff * ray.y;
    float along = abs(k) > 1e-3 ? (1.0 - exp(-k)) / k : 1.0;
    return 1.0 - exp(-density * along * length(ray));
}

// `haze` = sky color behind `world`.
vec3 apply_fog(vec3 color, vec3 world, vec3 haze) {
    return (frame.flags & S_FOG) != 0u ? mix(color, haze, fog_amount(world)) : color;
}
