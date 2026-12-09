fn effect(uv: vec2<f32>) -> vec4<f32> {
    var x = uv.x;
    if (params.direction > 0.5 && params.direction < 1.5) { x = 1.0 - uv.x; }
    if (params.direction > 1.5 && params.direction < 2.5) { x = uv.y; }
    if (params.direction > 2.5) { x = 1.0 - uv.y; }
    let edge = frame.progress * (1.0 + params.softness);
    let m = 1.0 - smoothstep(edge - params.softness - 0.0001, edge, x);
    return mix(sample_src(uv), sample_b(uv), m);
}
