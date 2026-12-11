fn curve(x: vec3<f32>, s: vec3<f32>, m: vec3<f32>, h: vec3<f32>) -> vec3<f32> {
    let bs = x * (vec3<f32>(1.0) - x) * 4.0;
    let ws = max(vec3<f32>(0.0), vec3<f32>(1.0) - abs(x - vec3<f32>(0.25)) * 4.0);
    let wm = max(vec3<f32>(0.0), vec3<f32>(1.0) - abs(x - vec3<f32>(0.5)) * 4.0);
    let wh = max(vec3<f32>(0.0), vec3<f32>(1.0) - abs(x - vec3<f32>(0.75)) * 4.0);
    return x + bs * (s * ws + m * wm + h * wh);
}
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    var rgb = c.rgb;
    rgb = curve(rgb, vec3<f32>(params.master_shadows), vec3<f32>(params.master_mids), vec3<f32>(params.master_highs));
    rgb = curve(rgb, vec3<f32>(params.red_shadows, params.green_shadows, params.blue_shadows), vec3<f32>(params.red_mids, params.green_mids, params.blue_mids), vec3<f32>(params.red_highs, params.green_highs, params.blue_highs));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)) , c.a);
}
