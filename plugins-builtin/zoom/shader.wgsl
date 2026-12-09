fn effect(uv: vec2<f32>) -> vec4<f32> {
    let p = frame.progress;
    let za = (uv - 0.5) / (1.0 + p * 1.5) + 0.5;
    let zb = (uv - 0.5) * (1.0 + (1.0 - p) * 0.5) + 0.5;
    return mix(sample_src(za), sample_b(clamp(zb, vec2<f32>(0.0), vec2<f32>(1.0))), smoothstep(0.2, 0.8, p));
}
