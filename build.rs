#[path = "src/shader_source.rs"]
mod source;

use naga::{ResourceBinding, ShaderStage, back::hlsl};
use std::{
    collections::hash_map::RandomState,
    env,
    ffi::CString,
    fs,
    hash::{BuildHasher, Hasher},
    path::{Path, PathBuf},
    slice,
    time::SystemTime,
};
use windows::{
    Win32::Graphics::Direct3D::{
        Fxc::{D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile},
        ID3DBlob, ID3DInclude,
    },
    core::{PCSTR, s},
};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/shader_source.rs");
    for file in source::FILES {
        println!("cargo:rerun-if-changed=src/{file}");
    }
    println!("cargo:rerun-if-changed=src/comparador/stage.wgsl");
    println!("cargo:rerun-if-changed=src/gestor/stage.wgsl");
    // Task Manager lists the process by this FileDescription ("Ika Launcher").
    println!("cargo:rerun-if-changed=src/app.rc");
    embed_resource::compile("src/app.rc", embed_resource::NONE).manifest_optional().unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    seal(&out);

    // Match the one bind group in Gpu::new and wgpu-hal 29.0.4's DX12 root
    // signature. D3D12 also checks the compiled shaders against that signature.
    let target = |register| hlsl::BindTarget {
        register,
        ..Default::default()
    };
    let mut opts = hlsl::Options {
        fake_missing_bindings: false,
        special_constants_binding: Some(target(1)),
        ..Default::default()
    };
    opts.sampler_heap_target.comparison_samplers = target(2048);
    opts.sampler_buffer_binding_map
        .insert(hlsl::SamplerIndexBufferKey { group: 0 }, target(16));
    for (binding, register) in [0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15].into_iter().enumerate() {
        opts.binding_map.insert(
            ResourceBinding {
                group: 0,
                binding: binding as u32,
            },
            hlsl::BindTarget {
                space: if binding == 2 { 255 } else { 0 },
                ..target(register)
            },
        );
    }

    compile_wgsl(
        source::WGSL,
        &opts,
        &out,
        &[
            (ShaderStage::Vertex, "vertex", s!("vs_5_1"), "vertex.cso"),
            (ShaderStage::Vertex, "wall_picker_vertex", s!("vs_5_1"), "wall_picker_vertex.cso"),
            (ShaderStage::Fragment, "glass_capture", s!("ps_5_1"), "glass_capture.cso"),
            (ShaderStage::Fragment, "audio_bars_overlay", s!("ps_5_1"), "audio_bars.cso"),
            (ShaderStage::Fragment, "shared_home", s!("ps_5_1"), "home.cso"),
            (ShaderStage::Fragment, "wallpaper_only", s!("ps_5_1"), "wallpaper.cso"),
            (ShaderStage::Fragment, "fragment", s!("ps_5_1"), "fragment.cso"),
            (ShaderStage::Fragment, "shared_video_fragment", s!("ps_5_1"), "video.cso"),
            (ShaderStage::Fragment, "overlay", s!("ps_5_1"), "overlay.cso"),
            (ShaderStage::Fragment, "titlebar_overlay", s!("ps_5_1"), "titlebar_overlay.cso"),
            (ShaderStage::Fragment, "wallpapers_overlay", s!("ps_5_1"), "wallpapers.cso"),
            (ShaderStage::Fragment, "dock_tip_overlay", s!("ps_5_1"), "dock_tip.cso"),
            (ShaderStage::Fragment, "modal_overlay", s!("ps_5_1"), "modal.cso"),
        ],
    );

    // Comparador stage: group 0 has 1 CBV (b0), 2 SRVs (t0..t1), 2 samplers (s0..s1), sampler buffer at t2.
    let mut cmp_opts = hlsl::Options {
        fake_missing_bindings: false,
        special_constants_binding: Some(target(1)),
        ..Default::default()
    };
    cmp_opts.sampler_heap_target.comparison_samplers = target(2048);
    cmp_opts
        .sampler_buffer_binding_map
        .insert(hlsl::SamplerIndexBufferKey { group: 0 }, target(2));
    for (binding, (space, register)) in [
        (0u32, (0u8, 0u32)),
        (1, (0, 0)),
        (2, (255, 0)),
        (3, (0, 1)),
        (4, (255, 1)),
    ] {
        cmp_opts.binding_map.insert(
            ResourceBinding { group: 0, binding },
            hlsl::BindTarget {
                space,
                ..target(register)
            },
        );
    }
    compile_wgsl(
        include_str!("src/comparador/stage.wgsl"),
        &cmp_opts,
        &out,
        &[
            (ShaderStage::Vertex, "vs_backdrop", s!("vs_5_1"), "cmp_vs_backdrop.cso"),
            (ShaderStage::Fragment, "fs_backdrop", s!("ps_5_1"), "cmp_fs_backdrop.cso"),
            (ShaderStage::Vertex, "vs_base", s!("vs_5_1"), "cmp_vs_base.cso"),
            (ShaderStage::Fragment, "fs_base", s!("ps_5_1"), "cmp_fs_base.cso"),
            (ShaderStage::Vertex, "vs_border", s!("vs_5_1"), "cmp_vs_border.cso"),
            (ShaderStage::Fragment, "fs_border", s!("ps_5_1"), "cmp_fs_border.cso"),
            (ShaderStage::Vertex, "vs_orb", s!("vs_5_1"), "cmp_vs_orb.cso"),
            (ShaderStage::Fragment, "fs_orb", s!("ps_5_1"), "cmp_fs_orb.cso"),
            (ShaderStage::Vertex, "vs_energy", s!("vs_5_1"), "cmp_vs_energy.cso"),
            (ShaderStage::Fragment, "fs_energy", s!("ps_5_1"), "cmp_fs_energy.cso"),
        ],
    );

    // Gestor stage: group 0 has 1 CBV (b0), 4 SRVs (t0..t3), 1 sampler (s0), sampler buffer at t4.
    let mut gestor_opts = hlsl::Options {
        fake_missing_bindings: false,
        special_constants_binding: Some(target(1)),
        ..Default::default()
    };
    gestor_opts.sampler_heap_target.comparison_samplers = target(2048);
    gestor_opts
        .sampler_buffer_binding_map
        .insert(hlsl::SamplerIndexBufferKey { group: 0 }, target(4));
    for (binding, (space, register)) in [
        (0u32, (0u8, 0u32)),
        (1, (0, 0)),
        (2, (0, 1)),
        (3, (0, 2)),
        (4, (0, 3)),
        (5, (255, 0)),
    ] {
        gestor_opts.binding_map.insert(
            ResourceBinding { group: 0, binding },
            hlsl::BindTarget {
                space,
                ..target(register)
            },
        );
    }
    compile_wgsl(
        include_str!("src/gestor/stage.wgsl"),
        &gestor_opts,
        &out,
        &[
            (ShaderStage::Vertex, "vs_island", s!("vs_5_1"), "gestor_vs_island.cso"),
            (ShaderStage::Fragment, "fs_island", s!("ps_5_1"), "gestor_fs_island.cso"),
            (ShaderStage::Vertex, "vs_fx", s!("vs_5_1"), "gestor_vs_fx.cso"),
            (ShaderStage::Fragment, "fs_fx", s!("ps_5_1"), "gestor_fs_fx.cso"),
            (ShaderStage::Vertex, "vs_plate", s!("vs_5_1"), "gestor_vs_plate.cso"),
            (ShaderStage::Fragment, "fs_face", s!("ps_5_1"), "gestor_fs_face.cso"),
            (ShaderStage::Fragment, "fs_light", s!("ps_5_1"), "gestor_fs_light.cso"),
            (ShaderStage::Vertex, "vs_wave", s!("vs_5_1"), "gestor_vs_wave.cso"),
            (ShaderStage::Fragment, "fs_wave", s!("ps_5_1"), "gestor_fs_wave.cso"),
            (ShaderStage::Vertex, "vs_star", s!("vs_5_1"), "gestor_vs_star.cso"),
            (ShaderStage::Fragment, "fs_star", s!("ps_5_1"), "gestor_fs_star.cso"),
            (ShaderStage::Vertex, "vs_veil", s!("vs_5_1"), "gestor_vs_veil.cso"),
            (ShaderStage::Fragment, "fs_veil", s!("ps_5_1"), "gestor_fs_veil.cso"),
            (ShaderStage::Fragment, "fs_shade", s!("ps_5_1"), "gestor_fs_shade.cso"),
        ],
    );
}

fn compile_wgsl(
    wgsl: &str,
    opts: &hlsl::Options,
    out: &Path,
    entries: &[(ShaderStage, &str, PCSTR, &str)],
) {
    let module = naga::front::wgsl::parse_str(wgsl)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(wgsl)));
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), Default::default())
        .validate(&module)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(wgsl)));

    for &(stage, entry, profile, file) in entries {
        let (module, info) = naga::back::pipeline_constants::process_overrides(
            &module,
            &info,
            Some((stage, entry)),
            &Default::default(),
        )
        .unwrap();
        let pipeline = hlsl::PipelineOptions {
            entry_point: Some((stage, entry.to_owned())),
        };
        let mut hlsl = String::new();
        let reflection = hlsl::Writer::new(&mut hlsl, opts, &pipeline)
            .write(&module, &info, None)
            .unwrap();
        let name = CString::new(
            reflection
                .entry_point_names
                .into_iter()
                .next()
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        let mut code = None;
        let mut errors = None;
        let result = unsafe {
            D3DCompile(
                hlsl.as_ptr().cast(),
                hlsl.len(),
                PCSTR::null(),
                None,
                None::<&ID3DInclude>,
                PCSTR(name.as_ptr().cast()),
                profile,
                D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                Some(&mut errors),
            )
        };
        let bytes = |blob: &ID3DBlob| unsafe {
            slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
        };
        if let Err(error) = result {
            panic!(
                "FXC {entry}: {error}: {}",
                errors
                    .as_ref()
                    .map(|blob| String::from_utf8_lossy(bytes(blob)))
                    .unwrap_or_default()
            );
        }
        fs::write(out.join(file), bytes(&code.unwrap())).unwrap();
    }
}

/// Seals the catalog credentials into OUT_DIR/sealed.rs, masked with a pad that
/// changes on every build so neither value appears as plain text in the binary.
/// The value comes from IKA_SEED or from ika.build.local (git-ignored).
fn seal(out: &Path) {
    const LOCAL: &str = "ika.build.local";
    println!("cargo:rerun-if-env-changed=IKA_SEED");
    if Path::new(LOCAL).exists() {
        println!("cargo:rerun-if-changed={LOCAL}");
    }
    let seed = env::var("IKA_SEED")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            fs::read_to_string(LOCAL).ok()?.lines().find_map(|line| {
                let (k, v) = line.split_once('=')?;
                (k.trim() == "IKA_SEED").then(|| v.trim().trim_matches(['\'', '"']).to_owned())
            })
        })
        .unwrap_or_default();
    if seed.is_empty() && env::var("PROFILE").as_deref() == Ok("release") {
        println!("cargo:warning=IKA_SEED is not set: this build has no CurseForge access.");
    }
    let mut state = RandomState::new().build_hasher();
    state.write_u128(
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
    );
    let mut x = state.finish() | 1;
    let mut mask = |name: &str, value: &str| {
        let pad: Vec<u8> = value
            .bytes()
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 32) as u8
            })
            .collect();
        let data: Vec<u8> = value.bytes().zip(&pad).map(|(b, p)| b ^ p).collect();
        format!("static {name}: (&[u8], &[u8]) = (&{data:?}, &{pad:?});\n")
    };
    let code = mask("SEED", &seed) + &mask("BASE", "https://api.curseforge.com/v1");
    fs::write(out.join("sealed.rs"), code).unwrap();
}
