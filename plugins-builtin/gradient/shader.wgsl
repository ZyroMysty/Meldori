fn effect(uv: vec2<f32>) -> vec4<f32> {
    var t: f32;
    if (params.mode < 0.5) {
        // Winkel 90° = von oben nach unten
        let dir = vec2<f32>(cos(params.angle - 1.5708), sin(params.angle - 1.5708));
        t = dot(uv - 0.5, dir) / (abs(dir.x) * 0.5 + abs(dir.y) * 0.5) * 0.5 + 0.5;
    } else {
        let aspect = frame.resolution.x / frame.resolution.y;
        t = length((uv - 0.5) * vec2<f32>(aspect, 1.0)) / length(vec2<f32>(aspect, 1.0) * 0.5);
    }
    return mix(params.color_a, params.color_b, clamp(t, 0.0, 1.0));
}
