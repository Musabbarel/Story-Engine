layout(constant_id = 1) const uint TEXTURE_SLOTS = 1u;
// Slot 0 is a white pixel. Unused slots point at it.
layout(set = 0, binding = 3) uniform sampler2DArray u_textures[TEXTURE_SLOTS];

// All instances of one draw share the material, so the slot is the same for the whole draw.
vec4 sample_layer(uint ref, vec2 uv) {
    return texture(u_textures[ref >> 16], vec3(uv, float(ref & 0xFFFFu)));
}
