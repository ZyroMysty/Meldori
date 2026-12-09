fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let rgb = (c.rgb - 0.5) * params.contrast + 0.5 + params.brightness;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}
