fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let d = distance(uv, vec2<f32>(0.5)) * 1.414;
    let v = smoothstep(1.0 - params.amount - params.softness, 1.0 - params.amount + 0.001, d) * params.amount * 2.0;
    return vec4<f32>(mix(c.rgb, params.color.rgb, clamp(v, 0.0, 1.0)), c.a);
}
