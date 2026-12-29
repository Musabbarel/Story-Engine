// `PostPush` in engine/src/render/pipeline.rs.
layout(push_constant) uniform PostPush {
    float exposure;
    float color_steps;
    float dither;
    float bloom_threshold;
    float bloom_intensity;
} pc;
