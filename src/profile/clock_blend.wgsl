struct ClockVertex {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) index: u32) -> ClockVertex {
    let uv = vec2(f32((index << 1u) & 2u), f32(index & 2u));
    return ClockVertex(vec4(uv * vec2(2.0, -2.0) + vec2(-1.0, 1.0), 0.0, 1.0), uv);
}

@group(0) @binding(0) var silhouette: texture_2d<f32>;
@group(0) @binding(1) var wallpaper: texture_2d<f32>;

@fragment
fn fs(in: ClockVertex) -> @location(0) vec4<f32> {
    let xy = vec2<i32>(in.uv * vec2<f32>(textureDimensions(silhouette)));
    let mask = textureLoad(silhouette, xy, 0).a;
    if mask <= 0.0 { discard; }
    let bg = textureLoad(wallpaper, xy, 0);
    return vec4(mix(bg.rgb, wallpaper_overlay(bg.rgb), mask), bg.a);
}
