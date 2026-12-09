// Übergang von Bild A (sample_src) zu Bild B (sample_b).
// frame.progress läuft von 0 (nur A) bis 1 (nur B).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let edge = (uv.x + uv.y) * 0.5;
    let p = frame.progress * (1.0 + params.softness);
    let m = smoothstep(edge, edge + params.softness, p);
    return mix(sample_src(uv), sample_b(uv), m);
}
