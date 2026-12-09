// Zwei Durchgänge: 0 = waagrecht, 1 = senkrecht
fn effect(uv: vec2<f32>) -> vec4<f32> {
    if (params.radius < 0.5) { return sample_src(uv); }
    var dir = vec2<f32>(1.0, 0.0);
    if (frame.pass_index == 1u) { dir = vec2<f32>(0.0, 1.0); }
    let step = dir * (params.radius / 12.0) / frame.resolution;
    let sigma = 6.0;
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    for (var i = -12; i <= 12; i++) {
        let x = f32(i);
        let w = exp(-(x * x) / (2.0 * sigma * sigma));
        acc += sample_src(clamp(uv + step * x, vec2<f32>(0.0), vec2<f32>(1.0))) * w;
        total += w;
    }
    return acc / total;
}
