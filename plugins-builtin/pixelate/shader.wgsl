fn effect(uv: vec2<f32>) -> vec4<f32> {
    let cell = max(params.size, 1.0) / frame.resolution;
    return sample_src((floor(uv / cell) + 0.5) * cell);
}
