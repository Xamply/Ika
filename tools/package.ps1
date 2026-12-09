# Builds a portable copy of the launcher to share: dist\Ika Launcher\ and a ZIP.
# Contents: "Ika Launcher.exe" (starter, tools/portable), app\ with the wgpu
# viewer, the Rust bridge (ika-bridge.exe), the video and Wallpaper Engine
# bridge binaries, libmpv, FFmpeg and the MSVC runtime.
# Never includes ika.build.local, media/ or user data.
param([switch]$NoZip)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$cache = Join-Path $root 'scratch/pkg-cache'
$dist = Join-Path $root 'dist'
$out = Join-Path $dist 'Ika Launcher'
$app = Join-Path $out 'app'

Write-Host '== Launcher y puente (tools/build.ps1)' -ForegroundColor Cyan
& (Join-Path $PSScriptRoot 'build.ps1')
Write-Host '== Puente Rust (bridge-rs)' -ForegroundColor Cyan
cargo build --release --manifest-path (Join-Path $root 'bridge-rs/Cargo.toml')
if ($LASTEXITCODE) { throw 'cargo build (bridge-rs) failed' }
Write-Host '== Lanzador portable' -ForegroundColor Cyan
cargo build --release --manifest-path (Join-Path $PSScriptRoot 'portable/Cargo.toml')
if ($LASTEXITCODE) { throw 'cargo build (portable) failed' }

if (Test-Path $out) {
    $resolved = (Resolve-Path $out).Path
    if (-not $resolved.StartsWith($dist)) { throw "Ruta inesperada: $resolved" }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
New-Item -ItemType Directory -Force $app, (Join-Path $app 'bin'), (Join-Path $app 'bridge') | Out-Null

Copy-Item (Join-Path $PSScriptRoot 'portable/target/release/ika-launcher.exe') (Join-Path $out 'Ika Launcher.exe')
Copy-Item (Join-Path $root 'target/release/ika-launcher.exe') $app
Copy-Item (Join-Path $root 'bridge-rs/target/release/ika-bridge.exe') $app

# Fallback wallpaper asset used by ika-bridge.
Copy-Item (Join-Path $root 'bridge/default-wallpaper.png') (Join-Path $app 'bridge')

$bin = Join-Path $root 'scratch/we-bridge-bin'
foreach ($name in 'host.exe', 'producer.dll', 'video.exe', 'ika_video.dll', 'libmpv-2.dll', 'd3dcompiler_43.dll') {
    $file = Join-Path $bin $name
    if (-not (Test-Path $file)) { throw "Falta $file" }
    Copy-Item $file (Join-Path $app 'bin')
}

# MSVC runtime beside the binaries that need it (no installer on the other PC).
$vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products * -property installationPath
$crt = Get-ChildItem (Join-Path $vs 'VC/Redist/MSVC/*/x64/Microsoft.VC14*.CRT') | Select-Object -Last 1
if (-not $crt) { throw 'No se encontró el runtime de MSVC (VC/Redist)' }
foreach ($name in 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll') {
    Copy-Item (Join-Path $crt.FullName $name) $app
    Copy-Item (Join-Path $crt.FullName $name) (Join-Path $app 'bin')
}

# FFmpeg with libx264 prepares the clips of the Wallpapers panel.
$ffmpeg = (Get-Command ffmpeg -ErrorAction SilentlyContinue).Source
if ($ffmpeg) {
    Copy-Item $ffmpeg (Join-Path $app 'bin/ffmpeg.exe')
} else {
    Write-Warning 'FFmpeg no está en PATH: el paquete no tendrá miniaturas animadas.'
}

$readme = @(
    'Ika Launcher 1.6.1 (alpha)',
    '==========================',
    '',
    'Abre "Ika Launcher.exe". No hace falta instalar nada.',
    '',
    '- Windows 10/11 de 64 bits y una GPU con DirectX 12.',
    '- Los fondos de Wallpaper Engine requieren tener Wallpaper Engine (Steam)',
    '  instalado. Sin él, puedes usar vídeos, imágenes y MotionBGs.',
    '- Tus datos se guardan en %LOCALAPPDATA%\IkaNative. Para desinstalar,',
    '  borra esta carpeta y esa.',
    '',
    'Es una versión de prueba: puede tener errores.'
)
$readme | Set-Content (Join-Path $out 'LEEME.txt') -Encoding utf8

$size = (Get-ChildItem $out -Recurse -File | Measure-Object Length -Sum).Sum / 1MB
Write-Host ("Carpeta: {0} ({1:N0} MB)" -f $out, $size) -ForegroundColor Green
if (-not $NoZip) {
    $zipOut = Join-Path $dist 'Ika-Launcher-1.6.1-alpha-win64.zip'
    Remove-Item $zipOut -ErrorAction SilentlyContinue
    Compress-Archive -Path $out -DestinationPath $zipOut -CompressionLevel Optimal
    Write-Host ("ZIP: {0} ({1:N0} MB)" -f $zipOut, ((Get-Item $zipOut).Length / 1MB)) -ForegroundColor Green
}
