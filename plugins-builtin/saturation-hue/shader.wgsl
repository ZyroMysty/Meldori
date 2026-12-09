fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    // in YIQ drehen (Farbton) und skalieren (Sättigung)
    let y = dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let i = dot(c.rgb, vec3<f32>(0.596, -0.274, -0.322));
    let q = dot(c.rgb, vec3<f32>(0.211, -0.523, 0.312));
    let s = sin(params.hue);
    let co = cos(params.hue);
    let i2 = (i * co - q * s) * params.saturation;
    let q2 = (i * s + q * co) * params.saturation;
    let rgb = vec3<f32>(y + 0.956 * i2 + 0.621 * q2, y - 0.272 * i2 - 0.647 * q2, y - 1.106 * i2 + 1.703 * q2);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}
