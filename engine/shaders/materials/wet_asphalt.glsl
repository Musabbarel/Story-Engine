// Asphalt with snow along the edges of the road and melted tire tracks.
// tex 0 = asphalt, tex 1 = snow, tex 2 = noise.
// params: 0 = half road width in m, 1 = uv repeats per m, 2 = snow amount 0..1
void material(in MaterialIn m, inout MaterialOut o) {
    vec2 uv = m.world_pos.xz * m.params[1];
    float noise = tex(2, uv * 0.23).r;
    float side = abs(m.world_pos.x) / m.params[0];
    float track = smoothstep(0.10, 0.0, abs(abs(fract(m.world_pos.x / m.params[0]) - 0.5) - 0.24));
    float snow = smoothstep(0.45, 0.75, side * 0.65 + noise * 0.5 + m.params[2] * 0.4 - track * 0.35);
    o.base_color = mix(tex(0, uv).rgb, tex(1, uv).rgb, snow);
}
