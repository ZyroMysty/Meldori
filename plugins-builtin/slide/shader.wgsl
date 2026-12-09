fn effect(uv: vec2<f32>) -> vec4<f32> {
    var d = vec2<f32>(1.0, 0.0);
    if (params.direction > 0.5 && params.direction < 1.5) { d = vec2<f32>(-1.0, 0.0); }
    if (params.direction > 1.5 && params.direction < 2.5) { d = vec2<f32>(0.0, 1.0); }
    if (params.direction > 2.5) { d = vec2<f32>(0.0, -1.0); }
    let p = frame.progress;
    let a = uv - d * p;
    let b = uv - d * (p - 1.0);
    if (all(b >= vec2<f32>(0.0)) && all(b <= vec2<f32>(1.0))) { return sample_b(b); }
    return sample_src(clamp(a, vec2<f32>(0.0), vec2<f32>(1.0)));
}
