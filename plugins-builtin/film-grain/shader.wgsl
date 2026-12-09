fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let n = hash(floor(uv * frame.resolution) + fract(frame.time) * 97.0) - 0.5;
    return vec4<f32>(clamp(c.rgb + n * params.amount, vec3<f32>(0.0), vec3<f32>(1.0)), c.a);
}
