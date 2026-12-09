fn effect(uv: vec2<f32>) -> vec4<f32> {
    var p = uv;
    if (params.mode < 0.5 || params.mode > 1.5) { p.x = 1.0 - p.x; }
    if (params.mode > 0.5) { p.y = 1.0 - p.y; }
    return sample_src(p);
}
