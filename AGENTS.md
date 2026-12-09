# Instrucciones para agentes de IA (Ika Launcher 1.6, wgpu + bridge-rs)

Este archivo es obligatorio para cualquier IA que trabaje en este repo.

## Cómo se abre el launcher (regla principal)

Este repositorio **no usa Python**: tanto el launcher como el puente viven en Rust
(`src/` y `bridge-rs/`). `bridge/run.py` y los demás `bridge/*.py` son solo
referencia legacy o herramientas antiguas de verificación (`--verify`); **nunca**
los uses para abrir el launcher ni implementes funciones nuevas ahí.

El launcher **siempre** se abre así, desde la raíz del repo:

```powershell
cargo run --release --manifest-path bridge-rs/Cargo.toml
```

(Si ya está compilado, `.\bridge-rs\target\release\ika-bridge.exe` también lo abre.)

`ika-bridge` compila antes de abrir: ejecuta `cargo build --release --locked`
para `target\release\ika-launcher.exe`, recompila el puente C++ de vídeo y
Wallpaper Engine (`scratch\we-bridge-bin` mediante `tools/build.ps1 -BridgeOnly`)
solo si sus fuentes cambiaron, y si la compilación falla no abre nada.

- Si modificas `bridge-rs/`, debes recompilar **tanto** `bridge-rs` como el
  binario principal (`ika-launcher` depende de `ika-bridge = { path = "bridge-rs" }`
  y lo embebe mediante `--bridge`).
- **No** abras `target\release\ika-launcher.exe` directamente ni compiles en otro
  `--target-dir`: `ika-bridge` usa `target\release` y `scratch\we-bridge-bin`,
  así que tu cambio no se vería.
- Si sale "Acceso denegado", el launcher está abierto: pide al usuario que lo
  cierre. No lo esquives con otra carpeta.

## Antes de dar un cambio por terminado

1. `cargo test --release --locked` y
   `cargo test --release --manifest-path bridge-rs/Cargo.toml --locked` pasan.
2. Abre la app con `cargo run --release --manifest-path bridge-rs/Cargo.toml` y
   comprueba el flujo que tocaste. Si no puedes verlo (por ejemplo, sin acceso
   a la pantalla), dilo claramente y explica al usuario qué debe probar; no lo
   des por hecho.
3. Informa de lo que no pudiste comprobar.

## Límites

- No hagas `git push`, tags ni releases sin confirmación explícita del usuario.
- No subas a git: `ika.build.local` (credenciales), `media/`, `scratch/`, `target/`,
  `bridge-rs/target/`, `tools/portable/target/`.
- No cambies los formatos de datos en disco ni el contrato con el servicio de
  Cloudflare (`profile/social.rs`): los usuarios de la 1.5.x migran con sus datos.
- La versión WebView2 está en la rama `legacy-webview2`. Es solo referencia:
  no la modifiques.
- Detalles técnicos: `docs/ARQUITECTURA.md`.