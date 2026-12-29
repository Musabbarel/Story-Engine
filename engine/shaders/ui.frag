#version 450

// The font atlas arrives as (1, 1, 1, coverage), images as they are.
layout(set = 0, binding = 0) uniform sampler2D u_image;

layout(location = 0) in vec2 v_uv;
layout(location = 1) flat in vec4 v_color;
layout(location = 2) flat in vec4 v_shape;
layout(location = 3) flat in float v_radius;
layout(location = 0) out vec4 out_color;

// Same rules as `Ui::raster`. The output is UNORM, so blending happens on sRGB bytes.
void main() {
    vec4 color = textureLod(u_image, v_uv, 0.0) * v_color;
    if (v_radius > 0.0) {
        vec2 d = abs(gl_FragCoord.xy - v_shape.xy) - v_shape.zw + v_radius;
        color.a *= clamp(v_radius + 0.5 - length(max(d, 0.0)) - min(max(d.x, d.y), 0.0), 0.0, 1.0);
    }
    out_color = color;
}
