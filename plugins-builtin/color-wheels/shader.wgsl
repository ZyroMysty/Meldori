fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    var rgb = c.rgb;
    let lift = (params.lift.rgb - vec3<f32>(0.5)) * 0.5 + vec3<f32>(params.lift_amount);
    let gain = vec3<f32>(1.0) + (params.gain.rgb - vec3<f32>(0.5)) + vec3<f32>(params.gain_amount);
    let gam = max(vec3<f32>(1.0) + (params.gamma.rgb - vec3<f32>(0.5)) + vec3<f32>(params.gamma_amount), vec3<f32>(0.05));
    rgb = rgb * gain + lift * (vec3<f32>(1.0) - rgb);
    rgb = pow(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0) / gam);
    return vec4<f32>(rgb , c.a);
}
