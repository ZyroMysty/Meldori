fn effect(uv: vec2<f32>) -> vec4<f32> {
    let aspect = frame.resolution.x / frame.resolution.y;
    let d = length((uv - 0.5) * vec2<f32>(aspect, 1.0)) / length(vec2<f32>(aspect, 1.0) * 0.5);
    let r = frame.progress * (1.0 + params.softness);
    let m = 1.0 - smoothstep(r - params.softness - 0.0001, r, d);
    return mix(sample_src(uv), sample_b(uv), m);
}
