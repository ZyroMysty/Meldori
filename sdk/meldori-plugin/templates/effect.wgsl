// Wird für jedes Pixel aufgerufen. `uv` läuft von (0,0) oben links bis (1,1) unten rechts.
// sample_src(uv) liest das Quellbild, params.<id> die Werte aus manifest.json,
// frame.time die Zeit in Sekunden, frame.resolution die Bildgröße in Pixeln.
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let tinted = c.rgb * params.color.rgb;
    return vec4<f32>(mix(c.rgb, tinted, params.amount), c.a);
}
