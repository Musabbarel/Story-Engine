#version 450

layout(set = 0, binding = 0) uniform sampler2D u_image;

layout(location = 0) in vec2 v_uv;
layout(location = 0) out vec4 out_color;

void main() {
    ivec2 size = textureSize(u_image, 0);
    out_color = texelFetch(u_image, min(ivec2(v_uv * vec2(size)), size - 1), 0);
}
