fn effect(uv: vec2<f32>) -> vec4<f32> {
    return mix(sample_src(uv), sample_b(uv), frame.progress);
}
