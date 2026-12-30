// Data shared by all scene shaders. Layouts mirror engine/src/render/{light,resource,submit}.rs.

// Bit set of material features compiled into this pipeline; a feature runs when the material asks for it too.
layout(constant_id = 0) const uint FEATURES = 0xFFFFFFFFu;

const uint F_UNLIT = 1u;
const uint F_ALPHA_TEST = 2u;
const uint F_EMISSIVE_TEX = 4u;
const uint F_NORMAL_MAP = 8u;
const uint F_REFLECTIVE = 16u;
const uint F_FLOW = 32u;
const uint F_WIND = 64u;
const uint F_SNAP = 128u;
const uint F_AFFINE = 256u;
const uint F_BLEND = 512u;
const uint F_MIRROR = 1024u;

const uint S_FOG = 1u;
const uint S_LIGHTMAP_DIRECTION = 2u;
const uint S_REFLECTION = 4u;
const uint S_SKY = 8u;
const uint S_SKY_TEXTURE = 16u;
const uint S_MIRROR = 32u;       // u_mirror holds the picture of this frame
const uint S_IN_MIRROR = 64u;    // this is the pass that draws it

struct Light {
    vec3 position;
    float inv_range2;
    vec3 color;
    float spot_scale;
    vec3 direction;
    float spot_offset;
};

layout(set = 0, binding = 0, std140) uniform Frame {
    mat4 view_proj;
    mat4 shadow_view_proj;
    mat4 held_view_proj;      // first-person hands and items
    // Stored depth to meters: x / (y - (stored - w) * z).
    vec4 depth;
    vec3 eye;
    float time;
    // View ray of a pixel = forward + ndc.x * right + ndc.y * down.
    vec4 ray_right;
    vec4 ray_down;
    vec4 ray_forward;
    vec4 ambient_sky;
    vec4 ambient_ground;
    vec3 sun_direction;       // towards the sun
    float shadow_strength;    // 0 = no shadow map this frame
    vec3 sun_color;
    float shadow_offset;      // meters along the normal
    vec3 sky_zenith;
    float stars;
    vec3 sky_horizon;
    float sky_max_lod;
    vec3 moon_direction;
    float moon_cos;           // > 1 = no moon
    vec3 moon_color;
    float reflection_max_lod;
    float fog_density;        // at the height of the eye
    float fog_falloff;
    float pad0;
    int shadow_light;         // index into lights, or -1 = sun
    uvec2 pad2;
    uint lightmap_pages;
    uint flags;
    vec2 half_size;           // internal resolution / 2
    uint particle_texture;
    uint pad1;
    vec4 mirror_plane;        // dot(xyz, p) + w = meters in front of it
    vec4 mirror_rect;         // first and last texel center to read, 0 to 1
    Light lights[16];
    vec4 lightmap_intensity[8];   // by page, then light layer
} frame;

struct Instance {
    vec4 rows[3];
    uint material;
    uint baked;               // 0 = ambient colors, 1 = probe, 2 + n = lightmap page n
    uint light_index;         // 4 x 8 bit
    uint light_weight;        // 4 x unorm8
    uint probe[6];            // rgb9e5 for +x -x +y -y +z -z, or lightmap scale and offset (unorm 2x16)
    uint pose;                // bit 0 = held layer, the rest = 1 + first bone, or 0 = not skinned
    int skin_offset;          // from vertex index to skin index
};
layout(set = 0, binding = 1, std430) readonly buffer Instances { Instance instances[]; };

struct Material {
    vec3 base_color;
    float alpha_cutoff;
    vec3 emissive;
    float normal_scale;
    uint tex[4];              // slot << 16 | layer: base, emissive, normal, flow; or the 4 of a custom shader
    float metallic;
    float roughness;
    float flow_speed;
    float flow_strength;
    float params[8];
    float wind_strength;
    float wind_speed;
    uint flags;
    float opacity;            // for F_BLEND
    float mirror_reflectance;
    float mirror_roughness;
    float mirror_distortion;
    float pad;
};
layout(set = 0, binding = 2, std430) readonly buffer Materials { Material materials[]; };

bool feature(uint flags, uint f) {
    return (FEATURES & f) != 0u && (flags & f) != 0u;
}

vec3 rgb9e5(uint v) {
    return vec3(v & 511u, (v >> 9) & 511u, (v >> 18) & 511u) * exp2(float(v >> 27) - 24.0);
}
