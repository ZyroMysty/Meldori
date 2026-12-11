// Stabilisieren: verschiebt das Bild gegen das Wackeln (Werte kommen als Keyframes aus der
// Bewegungsanalyse) und zoomt leicht hinein, damit keine Ränder sichtbar werden.
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let z = max(params.zoom, 1.0);
    let p = (uv - vec2<f32>(0.5, 0.5)) / z + vec2<f32>(0.5, 0.5) + vec2<f32>(params.shift_x, params.shift_y);
    return sample_src(clamp(p, vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0)));
}
