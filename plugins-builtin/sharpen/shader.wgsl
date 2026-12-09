fn effect(uv: vec2<f32>) -> vec4<f32> {
    let px = 1.0 / frame.resolution;
    let c = sample_src(uv);
    let n = sample_src(uv + vec2<f32>(0.0, -px.y)) + sample_src(uv + vec2<f32>(0.0, px.y))
          + sample_src(uv + vec2<f32>(-px.x, 0.0)) + sample_src(uv + vec2<f32>(px.x, 0.0));
    let rgb = c.rgb + (c.rgb * 4.0 - n.rgb) * params.amount * 0.5;
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}
