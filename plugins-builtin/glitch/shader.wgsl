fn rnd(x: f32) -> f32 { return fract(sin(x * 91.3458) * 47453.5453); }
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let t = floor(frame.time * 12.0);
    let band = floor(uv.y * 24.0);
    let jump = select(0.0, (rnd(band + t) - 0.5) * 0.12, rnd(band * 3.1 + t) > 1.0 - params.amount * 0.4);
    let p = vec2<f32>(fract(uv.x + jump * params.amount), uv.y);
    let off = vec2<f32>(0.012 * params.amount, 0.0);
    let r = sample_src(p + off).r;
    let g = sample_src(p).g;
    let b = sample_src(p - off).b;
    return vec4<f32>(r, g, b, sample_src(p).a);
}
