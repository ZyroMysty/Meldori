fn chroma(c: vec3<f32>) -> vec2<f32> {
    return vec2<f32>(dot(c, vec3<f32>(-0.169, -0.331, 0.5)), dot(c, vec3<f32>(0.5, -0.419, -0.081)));
}
fn effect(uv: vec2<f32>) -> vec4<f32> {
    let c = sample_src(uv);
    let d = distance(chroma(c.rgb), chroma(params.key.rgb));
    let a = smoothstep(params.tolerance * 0.5, params.tolerance * 0.5 + params.softness * 0.5 + 0.001, d);
    // Farbsaum: Anteil der Schlüsselfarbe in Kanten dämpfen
    let grey = dot(c.rgb, vec3<f32>(0.299, 0.587, 0.114));
    let rgb = mix(c.rgb, vec3<f32>(grey), (1.0 - a) * params.spill);
    return vec4<f32>(rgb, c.a * a);
}
