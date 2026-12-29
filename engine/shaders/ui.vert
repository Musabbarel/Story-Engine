#version 450

// `ui::Vertex`.
layout(location = 0) in vec2 in_pos;     // output pixels
layout(location = 1) in vec2 in_uv;
layout(location = 2) in vec4 in_color;   // straight alpha, sRGB encoded
layout(location = 3) in vec4 in_shape;   // center, half extents
layout(location = 4) in float in_radius;

layout(push_constant) uniform UiPush {
    vec2 scale;   // 2 / output size
} pc;

layout(location = 0) out vec2 v_uv;
layout(location = 1) flat out vec4 v_color;
layout(location = 2) flat out vec4 v_shape;
layout(location = 3) flat out float v_radius;

void main() {
    gl_Position = vec4(in_pos * pc.scale - 1.0, 0.0, 1.0);
    v_uv = in_uv;
    v_color = in_color;
    v_shape = in_shape;
    v_radius = in_radius;
}
