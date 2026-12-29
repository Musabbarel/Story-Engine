#version 450
#extension GL_GOOGLE_include_directive : require
#include "common.glsl"
#include "sky.glsl"

layout(location = 0) in vec3 v_ray;
layout(location = 0) out vec4 out_color;

float hash(vec3 p) {
    p = fract(p * vec3(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yxz + 33.33);
    return fract((p.x + p.y) * p.z);
}

void main() {
    vec3 dir = normalize(v_ray);
    vec3 color = sky_base(dir, 0.0);
    if (frame.stars > 0.0 && dir.y > 0.0) {
        // One star at most per cell of a cube around the eye, about one internal pixel wide.
        vec3 cell = floor(dir * 160.0);
        float h = hash(cell);
        vec3 center = (cell + 0.5) / 160.0;
        if (h > 0.992 && distance(dir, normalize(center)) < 0.0035) {
            color += frame.stars * (h - 0.992) * 125.0 * smoothstep(0.0, 0.25, dir.y);
        }
    }
    float moon = dot(dir, frame.moon_direction);
    if (frame.moon_cos <= 1.0) {
        color = moon > frame.moon_cos ? frame.moon_color : color + frame.moon_color * 0.05 * pow(max(moon, 0.0), 200.0);
    }
    out_color = vec4(color, 1.0);
}
