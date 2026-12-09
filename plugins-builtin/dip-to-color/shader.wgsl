fn effect(uv: vec2<f32>) -> vec4<f32> {
    let p = frame.progress;
    if (p < 0.5) { return mix(sample_src(uv), params.color, p * 2.0); }
    return mix(params.color, sample_b(uv), (p - 0.5) * 2.0);
}
