#version 450

// The nearest upscale of upscale.frag with smoothed edges: FXAA (Timothy Lottes, 2011). It looks for the ends of a
// jagged edge and moves the lookup across the edge by the share that the edge covers of this pixel.
layout(set = 0, binding = 0) uniform sampler2D u_image;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

const int SEARCH = 8;
// Texels from one probe along the edge to the next.
const float STEPS[SEARCH] = float[8](1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 4.0, 8.0);

float luma(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

float luma_at(vec2 uv) {
    return luma(textureLod(u_image, uv, 0.0).rgb);
}

void main() {
    ivec2 size = textureSize(u_image, 0);
    vec2 texel = 1.0 / vec2(size);
    vec2 uv = (vec2(min(ivec2(v_uv * vec2(size)), size - 1)) + 0.5) * texel;
    vec3 color = textureLod(u_image, uv, 0.0).rgb;
    float m = luma(color);
    float n = luma(textureLodOffset(u_image, uv, 0.0, ivec2(0, -1)).rgb);
    float s = luma(textureLodOffset(u_image, uv, 0.0, ivec2(0, 1)).rgb);
    float w = luma(textureLodOffset(u_image, uv, 0.0, ivec2(-1, 0)).rgb);
    float e = luma(textureLodOffset(u_image, uv, 0.0, ivec2(1, 0)).rgb);
    float high = max(m, max(max(n, s), max(w, e)));
    float range = high - min(m, min(min(n, s), min(w, e)));
    // Most pixels end here.
    if (range < max(0.04, high * 0.125)) {
        out_color = vec4(color, 1.0);
        return;
    }
    float nw = luma(textureLodOffset(u_image, uv, 0.0, ivec2(-1, -1)).rgb);
    float ne = luma(textureLodOffset(u_image, uv, 0.0, ivec2(1, -1)).rgb);
    float sw = luma(textureLodOffset(u_image, uv, 0.0, ivec2(-1, 1)).rgb);
    float se = luma(textureLodOffset(u_image, uv, 0.0, ivec2(1, 1)).rgb);
    float rows = abs(nw + sw - 2.0 * w) + 2.0 * abs(n + s - 2.0 * m) + abs(ne + se - 2.0 * e);
    float columns = abs(nw + ne - 2.0 * n) + 2.0 * abs(w + e - 2.0 * m) + abs(sw + se - 2.0 * s);
    bool level = rows >= columns;
    float before = level ? n : w, after = level ? s : e;
    bool first = abs(before - m) >= abs(after - m);
    vec2 across = (level ? vec2(0.0, texel.y) : vec2(texel.x, 0.0)) * (first ? -1.0 : 1.0);
    vec2 along = level ? vec2(texel.x, 0.0) : vec2(0.0, texel.y);
    float other = first ? before : after;
    float edge = 0.5 * (m + other), least = 0.25 * abs(other - m);

    // On the border between the two rows, until the brightness there leaves that of the edge.
    vec2 border = uv + 0.5 * across;
    float back = 0.0, forth = 0.0, end_back = 0.0, end_forth = 0.0;
    bool back_done = false, forth_done = false;
    for (int i = 0; i < SEARCH && !(back_done && forth_done); i++) {
        if (!back_done) {
            back += STEPS[i];
            end_back = luma_at(border - along * back) - edge;
            back_done = abs(end_back) >= least;
        }
        if (!forth_done) {
            forth += STEPS[i];
            end_forth = luma_at(border + along * forth) - edge;
            forth_done = abs(end_forth) >= least;
        }
    }
    float nearest = min(back, forth);
    bool toward = ((back < forth ? end_back : end_forth) < 0.0) != (m < edge);
    float shift = toward ? 0.5 - nearest / (back + forth) : 0.0;

    // Single bright or dark pixels.
    float around = (2.0 * (n + s + w + e) + nw + ne + sw + se) / 12.0;
    float lone = smoothstep(0.0, 1.0, clamp(abs(around - m) / range, 0.0, 1.0));
    shift = max(shift, lone * lone * 0.5);
    out_color = vec4(textureLod(u_image, uv + across * shift, 0.0).rgb, 1.0);
}
