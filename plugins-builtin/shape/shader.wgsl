fn effect(uv: vec2<f32>) -> vec4<f32> {
    // in Pixeln rechnen, damit Kreise rund bleiben
    let p = (uv - 0.5) * frame.resolution;
    let half = params.size * frame.resolution * 0.5;
    var d: f32;
    if (params.shape < 0.5) {
        let r = params.radius * min(half.x, half.y) * 2.0;
        let q = abs(p) - half + r;
        d = length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
    } else {
        d = (length(p / max(half, vec2<f32>(1.0))) - 1.0) * min(half.x, half.y);
    }
    if (params.outline > 0.0) {
        d = abs(d + params.outline * min(half.x, half.y)) - params.outline * min(half.x, half.y);
    }
    let a = 1.0 - smoothstep(-1.0, 1.0, d);
    return vec4<f32>(params.color.rgb, params.color.a * a);
}
