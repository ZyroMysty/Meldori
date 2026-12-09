fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let t = params.temperature * 0.15;
    let g = params.tint * 0.15;
    let rgb = c.rgb + vec3<f32>(t, -g, -t);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}
