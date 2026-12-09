//! Entry point of the portable build made by `tools/package.ps1`.
//! Starts the bundled Rust bridge (`app/ika-bridge.exe`), pointing it at the
//! bundled viewer and video binaries. No console window and no Python.
#![windows_subsystem = "windows"]

use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn message(text: &str) {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(hwnd: isize, text: *const u16, caption: *const u16, flags: u32) -> i32;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { MessageBoxW(0, wide(text).as_ptr(), wide("Ika Launcher").as_ptr(), 0x10) };
}

fn main() {
    let Some(root) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(PathBuf::from)) else {
        return;
    };
    let app = root.join("app");
    let bridge = app.join("ika-bridge.exe");
    if !bridge.is_file() {
        message("Faltan archivos del launcher. Vuelve a extraer el ZIP completo.");
        return;
    }
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let sessions = local.join("IkaNative").join("sessions");
    let bin = app.join("bin");
    // FFmpeg (clips of the Wallpapers panel) is found through PATH.
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![bin.clone()];
    paths.extend(std::env::split_paths(&path));
    let result = Command::new(&bridge)
        .arg("--no-build")
        .arg("--viewer")
        .arg(app.join("ika-launcher.exe"))
        .arg("--bin")
        .arg(&bin)
        .env("IKA_SESSIONS", sessions)
        .env("IKA_ROOT", &app)
        .env("PATH", std::env::join_paths(paths).unwrap_or(path))
        .current_dir(&app)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = result {
        message(&format!("No se pudo abrir el launcher: {error}"));
    }
}
