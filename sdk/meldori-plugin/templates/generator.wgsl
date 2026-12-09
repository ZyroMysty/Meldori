// Ein Generator erzeugt ein Bild ohne Quelle (sample_src ist durchsichtig).
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let stripe = step(0.5, fract((uv.x + frame.time * params.speed) * params.count));
    return mix(params.background, params.color, stripe);
}
