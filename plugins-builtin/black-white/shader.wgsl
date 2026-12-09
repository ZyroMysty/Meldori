fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let g = dot(c.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(mix(c.rgb, vec3<f32>(g), params.amount), c.a);
}
