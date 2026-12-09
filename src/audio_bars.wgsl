// Soften the continuous silhouette without blurring the wallpaper or
// drawing a separate cap. The tip feather is tighter than the sides.
fn audio_bar_opacity(xy: vec2<f32>) -> f32 {
    let pitch = p.audio_bar_view.x;
    if pitch <= 0.0 || xy.y < p.audio_bar_view.y { return 0.0; }
    let from_edge = min(xy.x, p.screen.x - xy.x);
    let slot = from_edge / pitch;
    let column = min(u32(slot), 34u);
    let tip = p.audio_bands[column / 4u][column % 4u];
    let tip_feather = p.audio_bar_view.z;
    if tip >= p.screen.y || xy.y < tip - tip_feather { return 0.0; }
    let x = (fract(slot) - 0.5) * pitch;
    let width = pitch * 0.19;
    let feather = min(clamp(4.5 * p.screen.w, 3.5, 7.0), pitch * 0.16);
    let side = abs(x) - width;
    if side >= feather { return 0.0; }
    let mask = (1.0 - smoothstep(-feather, feather, side))
        * smoothstep(-tip_feather, tip_feather, xy.y - tip);
    return mask * (1.0 - 0.45 * p.wall_state.w);
}

fn composite_audio_bars(background: vec3<f32>, opacity: f32) -> vec3<f32> {
    if opacity <= 0.0 { return background; }
    return mix(background, wallpaper_overlay(background), opacity);
}

fn audio_bar_background(xy: vec2<f32>, background: vec3<f32>) -> vec3<f32> {
    return composite_audio_bars(background, audio_bar_opacity(xy));
}

@fragment
fn audio_bars_overlay(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let opacity = audio_bar_opacity(pos.xy);
    if opacity <= 0.0 { return vec4(0.0); }
    // The texture-copy path is one-to-one, so this is the exact texel already
    // copied to the destination. The render pass applies the feather as alpha.
    let background = textureLoad(atlas, vec2<i32>(pos.xy), 0).rgb;
    return vec4(wallpaper_overlay(background) * opacity, opacity);
}
