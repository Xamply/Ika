@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<uniform> params: vec4<f32>; // x: alpha, y: top_uv, zw: tap_delta

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> VsOut {
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var out: VsOut;
    out.pos = vec4(corner * 2.0 - 1.0, 0.0, 1.0);
    out.uv = vec2(corner.x, 1.0 - corner.y);
    return out;
}

fn sample_clamped(uv: vec2<f32>, min_v: f32) -> vec3<f32> {
    let clamped = vec2(clamp(uv.x, 0.0, 1.0), clamp(uv.y, min_v, 1.0));
    return textureSampleLevel(src_tex, linear_sampler, clamped, 0.0).rgb;
}

@fragment
fn fs_downsample(in: VsOut) -> @location(0) vec4<f32> {
    let min_v = params.y;
    let d = params.zw;
    let diag = vec2(d.x, -d.y);
    let rgb = 0.25 * (
        sample_clamped(in.uv - d, min_v)
        + sample_clamped(in.uv + d, min_v)
        + sample_clamped(in.uv - diag, min_v)
        + sample_clamped(in.uv + diag, min_v)
    );
    return vec4(rgb, 1.0);
}

@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    return vec4(textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0).rgb, 1.0);
}

@vertex
fn vs_veil(@location(0) ndc: vec2<f32>, @location(1) uv: vec2<f32>) -> VsOut {
    var out: VsOut;
    out.pos = vec4(ndc, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs_veil(in: VsOut) -> @location(0) vec4<f32> {
    let rgb = textureSampleLevel(src_tex, linear_sampler, in.uv, 0.0).rgb;
    return vec4(rgb, params.x);
}
