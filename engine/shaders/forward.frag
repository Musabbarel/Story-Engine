#version 450
#extension GL_GOOGLE_include_directive : require
#extension GL_EXT_control_flow_attributes : require
#include "common.glsl"
#include "textures.glsl"
#include "sky.glsl"

layout(set = 0, binding = 4) uniform sampler2DArray u_lightmap;
layout(set = 0, binding = 5) uniform sampler2DArray u_lightmap_direction;
layout(set = 0, binding = 6) uniform sampler2DShadow u_shadow;
layout(set = 0, binding = 7) uniform samplerCube u_reflection;

layout(set = 0, binding = 13) uniform sampler2D u_mirror;

layout(location = 0) in vec3 v_world;
layout(location = 1) in vec3 v_normal;
layout(location = 2) in vec3 v_uv;
layout(location = 3) in vec2 v_uv2;
layout(location = 5) in vec3 v_haze;
layout(location = 6) flat in uvec4 v_ids;
layout(location = 9) flat in vec3 v_base;
layout(location = 10) flat in uvec4 v_material;
layout(location = 11) flat in vec3 v_emissive;
layout(location = 7) flat in uvec2 v_texture;
layout(location = 12) flat in uvec4 v_probe;
layout(location = 13) flat in uvec2 v_probe_z;

layout(location = 0) out vec4 out_color;

#define MAT materials[v_ids.x]

#ifdef CUSTOM_MATERIAL
struct MaterialIn {
    vec2 uv;
    vec3 world_pos;
    vec3 normal;       // world space, unit length
    float time;        // seconds
    float params[8];
};
struct MaterialOut {
    vec3 base_color;   // linear
    vec3 emissive;     // linear, added after lighting
    float alpha;       // below the material's alpha cutoff = hole
    vec3 normal;       // world space
};
vec4 tex(int index, vec2 uv) {
    return sample_layer(MAT.tex[index], uv);
}
#include "custom_material.glsl"
#endif

// Tangent frame from screen derivatives (Schueler): vertices carry no tangents.
vec3 bend_normal(vec3 n, vec3 map, vec2 uv) {
    vec3 dx = dFdx(v_world), dy = dFdy(v_world);
    vec2 ux = dFdx(uv), uy = dFdy(uv);
    // Which way the triangle and the y axis of the screen turn decides the sign.
    float turn = dot(dx, cross(dy, n)) < 0.0 ? -1.0 : 1.0;
    vec3 px = cross(n, dx) * turn, py = cross(dy, n) * turn;
    vec3 t = py * ux.x + px * uy.x;
    vec3 b = py * ux.y + px * uy.y;
    float len2 = max(dot(t, t), dot(b, b));
    if (len2 <= 0.0) {
        return n;
    }
    // In texture space y points down, in normal maps up.
    return normalize((t * map.x - b * map.y) * inversesqrt(len2) + n * map.z);
}

vec3 baked_light(vec3 n, vec3 face_n) {
    uint baked = v_ids.y;
    if (baked == 0u) {
        return mix(frame.ambient_ground.rgb, frame.ambient_sky.rgb, 0.5 * n.y + 0.5);
    }
    if (baked == 1u) {
        vec3 n2 = n * n;
        return n2.x * rgb9e5(n.x < 0.0 ? v_probe.y : v_probe.x) + n2.y * rgb9e5(n.y < 0.0 ? v_probe.w : v_probe.z)
             + n2.z * rgb9e5(n.z < 0.0 ? v_probe_z.y : v_probe_z.x);
    }
    vec2 uv = v_uv2 * unpackUnorm2x16(v_probe.x) + unpackUnorm2x16(v_probe.y);
    vec3 sum = vec3(0.0);
    vec3 intensity = frame.lightmap_intensity[min(baked - 2u, 7u)].xyz;
    for (uint i = 0u; i < 3u; i++) {
        if (intensity[i] <= 0.0) {
            continue;
        }
        vec3 at = vec3(uv, float(baked - 2u + i * frame.lightmap_pages));
        vec3 light = textureLod(u_lightmap, at, 0.0).rgb * intensity[i];
        if ((frame.flags & S_LIGHTMAP_DIRECTION) != 0u && feature(v_material.x, F_NORMAL_MAP)) {
            // Re-aim the baked light at the bumped normal. The factor is 1 where the map is flat.
            vec4 d = textureLod(u_lightmap_direction, at, 0.0);
            vec3 dir = d.xyz * 2.0 - 1.0;
            light *= mix(1.0, max(dot(n, dir), 0.0) / max(dot(face_n, dir), 0.25), d.a);
        }
        sum += light;
    }
    return sum;
}

float shadow(vec3 face_n) {
    if (frame.shadow_strength <= 0.0) {
        return 1.0;
    }
    vec4 p = frame.shadow_view_proj * vec4(v_world + face_n * frame.shadow_offset, 1.0);
    vec3 at = vec3(p.xy / p.w * 0.5 + 0.5, p.z / p.w);
    if (p.w <= 0.0 || any(lessThan(at, vec3(0.0))) || any(greaterThan(at, vec3(1.0)))) {
        return 1.0;
    }
    return mix(1.0, textureLod(u_shadow, at, 0.0), frame.shadow_strength);
}

struct Lit {
    vec3 diffuse;
    vec3 specular;
};

void add_light(inout Lit lit, vec3 n, vec3 v, vec3 l, vec3 color, bool glossy, vec3 f0, float rough) {
    float nl = dot(n, l);
    if (nl <= 0.0) {
        return;
    }
    lit.diffuse += color * nl;
    if (glossy) {
        // GGX with a cheap visibility and Fresnel term.
        vec3 h = normalize(l + v);
        float nh = max(dot(n, h), 0.0), lh = max(dot(l, h), 0.1);
        float a2 = max(rough * rough * rough * rough, 1e-3);
        float d = nh * nh * (a2 - 1.0) + 1.0;
        lit.specular += color * nl * f0 * min(a2 / (4.0 * d * d * lh * lh * (rough + 0.5)), 16.0);
    }
}

// What a mirror shows towards `v`: the picture of this frame, or the environment when another plane has it.
vec3 mirror_image(vec3 n, vec3 face_n, vec3 v, float rough) {
    vec4 plane = frame.mirror_plane;
    if ((frame.flags & S_MIRROR) == 0u || abs(dot(plane.xyz, v_world) + plane.w) > 0.02
        || dot(plane.xyz, face_n) < 0.95) {
        vec3 dir = reflect(-v, n);
        return (frame.flags & S_REFLECTION) != 0u ? textureLod(u_reflection, dir, rough * frame.reflection_max_lod).rgb
                                                  : sky_base(dir, rough * frame.sky_max_lod);
    }
    // How a tilted normal turns the reflected ray, put on the screen. Right for things far away.
    vec3 tilt = n - face_n;
    vec3 turn = (dot(n, v) * tilt - dot(tilt, v) * face_n) * MAT.mirror_distortion
              / max(dot(-v, frame.ray_forward.xyz), 0.3);
    vec2 uv = gl_FragCoord.xy / (2.0 * frame.half_size)
            + vec2(dot(turn, frame.ray_right.xyz) / dot(frame.ray_right.xyz, frame.ray_right.xyz),
                   dot(turn, frame.ray_down.xyz) / dot(frame.ray_down.xyz, frame.ray_down.xyz));
    vec4 rect = frame.mirror_rect;
    vec3 sum = textureLod(u_mirror, clamp(uv, rect.xy, rect.zw), 0.0).rgb;
    if (rough <= 0.0) {
        return sum;
    }
    const vec2 RING[8] = vec2[8](vec2(0.4, 0.1), vec2(-0.1, 0.4), vec2(-0.4, -0.1), vec2(0.1, -0.4),
                                 vec2(0.6, 0.7), vec2(-0.7, 0.6), vec2(-0.6, -0.7), vec2(0.7, -0.6));
    vec2 radius = rough * 0.04 * vec2(frame.half_size.y / frame.half_size.x, 1.0);
    [[unroll]] for (int i = 0; i < 8; i++) {
        sum += textureLod(u_mirror, clamp(uv + RING[i] * radius, rect.xy, rect.zw), 0.0).rgb;
    }
    return sum / 9.0;
}

void main() {
    uint flags = v_material.x;
    vec3 face_n = normalize(gl_FrontFacing ? v_normal : -v_normal);
    vec3 n = face_n;
    vec2 uv = v_uv.xy / v_uv.z;
    vec3 base, emissive;
    float alpha;

#ifdef CUSTOM_MATERIAL
    MaterialIn mi = MaterialIn(uv, v_world, face_n, frame.time, MAT.params);
    MaterialOut mo = MaterialOut(vec3(1.0), vec3(0.0), 1.0, face_n);
    material(mi, mo);
    base = mo.base_color * v_base;
    emissive = mo.emissive + v_emissive;
    alpha = mo.alpha;
    n = normalize(mo.normal);
#else
    vec4 texel;
    vec2 bump = vec2(0.0);
    bool bumped = feature(flags, F_NORMAL_MAP);
    if (feature(flags, F_FLOW)) {
        // Two copies of the texture scroll along the flow; each fades out before it jumps back.
        vec2 flow = (sample_layer(MAT.tex[3], uv).xy * 2.0 - 1.0) * MAT.flow_strength;
        float t = frame.time * MAT.flow_speed;
        vec2 uv0 = uv - flow * fract(t), uv1 = uv - flow * fract(t + 0.5) + 0.5;
        float blend = abs(fract(t) * 2.0 - 1.0);
        texel = mix(sample_layer(v_texture.x, uv0), sample_layer(v_texture.x, uv1), blend);
        if (bumped) {
            bump = mix(sample_layer(v_material.y, uv0).xy, sample_layer(v_material.y, uv1).xy, blend) * 2.0 - 1.0;
        }
    } else {
        texel = sample_layer(v_texture.x, uv);
        if (bumped) {
            bump = sample_layer(v_material.y, uv).xy * 2.0 - 1.0;
        }
    }
    if (bumped) {
        // Z is rebuilt, because BC5 stores only X and Y.
        float z = sqrt(max(1.0 - dot(bump, bump), 0.0));
        n = bend_normal(face_n, vec3(bump * uintBitsToFloat(v_material.w), z), uv);
    }
    base = texel.rgb * v_base;
    alpha = texel.a;
    emissive = v_emissive;
    if (feature(flags, F_EMISSIVE_TEX)) {
        emissive *= sample_layer(v_material.z, uv).rgb;
    }
#endif
    if (feature(flags, F_ALPHA_TEST) && alpha < uintBitsToFloat(v_texture.y)) {
        discard;
    }

    // How much of what lies behind is covered. Highlights and mirror images are as bright on thin glass.
    float cover = feature(flags, F_BLEND) ? alpha * MAT.opacity : 1.0;
    vec3 color = base * cover;
    if (!feature(flags, F_UNLIT)) {
        bool glossy = feature(flags, F_REFLECTIVE);
        vec3 v = vec3(0.0), f0 = vec3(0.0);
        float rough = 1.0;
        if (glossy) {
            v = normalize(frame.eye - v_world);
            f0 = mix(vec3(0.04), base, MAT.metallic);
            rough = MAT.roughness;
            base *= 1.0 - MAT.metallic;
        }
        Lit lit = Lit(baked_light(n, face_n), vec3(0.0));

        if (frame.sun_color != vec3(0.0)) {
            vec3 sun = frame.sun_color * (frame.shadow_light == -1 ? shadow(face_n) : 1.0);
            add_light(lit, n, v, frame.sun_direction, sun, glossy, f0, rough);
        }
        uint weights = v_ids.w;
        [[unroll]] for (int i = 0; i < 4; i++) {
            uint weight = (weights >> (8 * i)) & 0xFFu;
            if (weight == 0u) {
                continue;
            }
            int index = int((v_ids.z >> (8 * i)) & 0xFFu);
            Light light = frame.lights[index];
            vec3 to = light.position - v_world;
            float d2 = dot(to, to);
            float x = d2 * light.inv_range2;
            if (x >= 1.0) {
                continue;
            }
            vec3 l = to * inversesqrt(max(d2, 1e-6));
            if (dot(n, l) <= 0.0) {
                continue;
            }
            // Inverse square, limited near the light, and pulled smoothly to 0 at the range.
            float fade = 1.0 - x * x;
            float power = fade * fade / (d2 + 0.05);
            float cone = clamp(dot(-l, light.direction) * light.spot_scale
                               + light.spot_offset, 0.0, 1.0);
            power *= cone * cone * float(weight) / 255.0;
            if (power <= 0.0) {
                continue;
            }
            if (index == frame.shadow_light) {
                power *= shadow(face_n);
            }
            add_light(lit, n, v, l, light.color * power, glossy, f0, rough);
        }
        color = base * lit.diffuse * cover + lit.specular;

        if (glossy && (frame.flags & S_REFLECTION) != 0u && !feature(flags, F_MIRROR)) {
            // Environment BRDF fit by Karis.
            vec4 r = rough * vec4(-1.0, -0.0275, -0.572, 0.022) + vec4(1.0, 0.0425, 1.04, -0.04);
            float nv = clamp(dot(n, v), 0.0, 1.0);
            float a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
            vec2 ab = vec2(-1.04, 1.04) * a + r.zw;
            vec3 mirror = textureLod(u_reflection, reflect(-v, n), rough * frame.reflection_max_lod).rgb;
            color += mirror * (f0 * ab.x + ab.y);
        }
    }
    if (feature(flags, F_MIRROR)) {
        vec3 v = normalize(frame.eye - v_world);
        float rough = MAT.mirror_roughness, straight = MAT.mirror_reflectance;
        // Schlick, weaker along rough surfaces. Bumps may turn the normal away from the eye.
        float away = 1.0 - clamp(dot(n, v), 0.0, 1.0);
        float share = straight + max(1.0 - rough - straight, 0.0) * away * away * away * away * away;
        // On a solid surface the alpha of the texture is free to say where it is polished.
        share *= feature(flags, F_BLEND) ? 1.0 : clamp(alpha, 0.0, 1.0);
        color = mix(color, mirror_image(n, face_n, v, rough), share);
        cover += (1.0 - cover) * share;
    }
    out_color = vec4(apply_fog(color + emissive, v_world, v_haze * cover), cover);
}
