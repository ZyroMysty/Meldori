fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let aspect = frame.resolution.x / frame.resolution.y;
    let a = radians(params.angle);
    var p = (uv - vec2<f32>(params.center_x, params.center_y)) * vec2<f32>(aspect, 1.0);
    p = vec2<f32>(p.x * cos(a) + p.y * sin(a), -p.x * sin(a) + p.y * cos(a));
    let half = max(vec2<f32>(params.width * aspect, params.height) * 0.5, vec2<f32>(0.0001));
    var d: f32;
    if (params.shape < 0.5) {
        let q = abs(p) - half;
        d = max(q.x, q.y);
    } else {
        d = (length(p / half) - 1.0) * min(half.x, half.y);
    }
    let fe = max(params.feather, 0.0001);
    var m = 1.0 - smoothstep(-fe * 0.5, fe * 0.5, d);
    if (params.invert > 0.5) { m = 1.0 - m; }
    return vec4<f32>(c.rgb, c.a * m);
}
