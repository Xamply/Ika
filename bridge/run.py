"""Play official Wallpaper Engine scenes and local MP4s in one wgpu window."""

import argparse
import _winapi
from concurrent.futures import ThreadPoolExecutor
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

import catalog
from catalog import Media
from signals import Event
from startup_cache import FrameCache, primary_display
import engine_control
import wallfx


HERE = Path(__file__).resolve().parent
ROOT = HERE.parent
WORKSHOP = ROOT / 'media'
CHISA = WORKSHOP / '3608457742'
LYNAE = WORKSHOP / '3635457818'
MP4 = WORKSHOP / '3003524837/Chainsaw Man Girls 1080p.mp4'
DEFAULT_WALLPAPER = HERE / 'default-wallpaper.png'
WE = Path(os.environ.get('ProgramFiles(x86)', r'C:\Program Files (x86)')) / (
    'Steam/steamapps/common/wallpaper_engine'
)
VIEWER = HERE.parent / 'target/release/ika-launcher.exe'
# The portable build (tools/package.ps1) keeps session folders out of its
# install directory and passes --viewer/--bin with its own binaries.
SESSIONS = Path(os.environ['IKA_SESSIONS']) if os.environ.get('IKA_SESSIONS') else None
DEFAULT_BIN = ROOT / 'scratch/we-bridge-bin'
TRANSFER_BIN = ROOT / 'scratch/we-bridge-transfer-bin'
PARTS = ('host.exe', 'producer.dll', 'video.exe')
VIDEO_PART = 'video.exe'
# Always the binaries built from this checkout by tools/build.ps1; never guess
# between leftover folders, or a git revert would still run other code.
BIN = DEFAULT_BIN


def transfer_arch():
    """Use zero-copy alias by default; preserve explicit benchmark overrides."""
    return os.environ.get('IKA_TRANSFER_ARCH') or 'direct_alias'


def has_engine(path):
    return all((path / name).is_file() for name in ('wallpaper64.exe', 'version.json')) and all(
        (path / name).is_dir() for name in ('bin', 'assets', 'locale'))


def can_play(item, engine_available):
    return item.playable and (not item.uses_engine or engine_available)


def default_wallpaper():
    return Media('Fondo de Ika', DEFAULT_WALLPAPER, 'image', 'builtin', 'builtin:ika', DEFAULT_WALLPAPER)


U = c.WinDLL('user32', use_last_error=True)
K = c.WinDLL('kernel32', use_last_error=True)
DWM = c.WinDLL('dwmapi')
DWM.DwmGetWindowAttribute.argtypes = [w.HWND, w.DWORD, c.c_void_p, w.DWORD]
DWM.DwmGetWindowAttribute.restype = c.c_long
K.OpenProcess.argtypes = [w.DWORD, w.BOOL, w.DWORD]
K.OpenProcess.restype = w.HANDLE
K.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
K.WaitForSingleObject.restype = w.DWORD
K.CloseHandle.argtypes = [w.HANDLE]
U.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
U.MonitorFromWindow.argtypes = [w.HWND, w.DWORD]
U.MonitorFromWindow.restype = w.HMONITOR
U.IsWindowVisible.argtypes = [w.HWND]
U.GetClientRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
U.GetWindowRect.argtypes = [w.HWND, c.POINTER(w.RECT)]
U.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
U.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
CALLBACK = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
U.EnumWindows.argtypes = [CALLBACK, w.LPARAM]
U.EnumChildWindows.argtypes = [w.HWND, CALLBACK, w.LPARAM]
U.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, c.POINTER(c.c_size_t)]
U.SendMessageTimeoutW.restype = w.LPARAM
U.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]


def link_or_copy(source, destination):
    try:
        os.link(source, destination)
    except OSError:
        shutil.copy2(source, destination)


def stage_engine(installation, stage_dir):
    # Run the signed, unmodified engine executable with disposable local
    # settings. Screensaver preview mode has its own worker process.
    for name in ('wallpaper64.exe', 'version.json'):
        link_or_copy(installation / name, stage_dir / name)
    (stage_dir / 'bin').mkdir()
    for file in (installation / 'bin').iterdir():
        if file.is_file() and (file.suffix.lower() in ('.dll', '.pak', '.dat', '.bin', '.json')
                               or file.name in ('winrtutil64.exe', 'webwallpaper64.exe', 'edgewallpaper64.exe')):
            link_or_copy(file, stage_dir / 'bin' / file.name)
    # Junctions share installed assets. Pass paths as data to one shell invocation.
    env = dict(os.environ, IKA_BRIDGE_STAGE=str(stage_dir), IKA_BRIDGE_INSTALL=str(installation))
    subprocess.run(['powershell.exe', '-NoProfile', '-NonInteractive', '-Command',
                    "foreach ($name in 'assets', 'locale') { "
                    'New-Item -ItemType Junction -Path (Join-Path $env:IKA_BRIDGE_STAGE $name) '
                    '-Target (Join-Path $env:IKA_BRIDGE_INSTALL $name) -ErrorAction Stop | Out-Null }; '
                    "$loc = Join-Path $env:IKA_BRIDGE_INSTALL 'bin\\locales'; "
                    "if (Test-Path $loc) { New-Item -ItemType Junction -Path (Join-Path $env:IKA_BRIDGE_STAGE 'bin\\locales') "
                    '-Target $loc -ErrorAction Stop | Out-Null }'],
                   env=env, creationflags=subprocess.CREATE_NO_WINDOW, check=True, timeout=10)


DEFAULT_SCENE_FPS = 60
HIGH_REFRESH_SCENE_FPS = 120
PREVIEW_HOVER_SECONDS = 0.18
ENGINE_USER_AUDIO_KEYS = (
    'audioinputdevice',
    'audioinputvolume',
    'audioinputthreshold',
    'reloadaudio',
    'mediaintegration',
)


def default_scene_fps():
    # GDI reports whole Hz; a 119.88 Hz mode can appear as 119 Hz.
    return HIGH_REFRESH_SCENE_FPS if primary_display()[2] >= 119 else DEFAULT_SCENE_FPS


def engine_audio_prefs(stage_dir):
    try:
        install = (stage_dir / 'assets').resolve().parent
        data = json.loads((install / 'config.json').read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict):
        return {}
    block = data.get(os.getlogin())
    if not (isinstance(block, dict) and isinstance(block.get('general'), dict)):
        block = next((v for v in data.values() if isinstance(v, dict) and isinstance(v.get('general'), dict)), None)
    user = block['general'].get('user') if block else None
    if not isinstance(user, dict):
        return {}
    return {k: user[k] for k in ENGINE_USER_AUDIO_KEYS if k in user}


def stage_scene(item, stage_dir, index, overrides, fps=DEFAULT_SCENE_FPS):
    # Keep shader caches local to the disposable install. The project file
    # supplies the actual scene entry inside scene.pkg (scene.json, gifscene.json, etc.).
    scene = stage_dir / f'scene-{index}'
    if not scene.exists():
        source = item.path
        if item.package:
            scene.mkdir()
            shutil.copy2(source / 'project.json', scene / 'project.json')
            link_or_copy(item.package, scene / item.package.name)
            if (source / 'shaders/blobsSM40').is_dir():
                shutil.copytree(source / 'shaders/blobsSM40', scene / 'shaders/blobsSM40')
        else:
            subprocess.run(['cmd', '/c', 'mklink', '/J', str(scene), str(source)],
                           creationflags=subprocess.CREATE_NO_WINDOW, check=True, stdout=subprocess.DEVNULL)
    config = {'layout': 0, 'profile': None, 'selectedwallpapers': {
        f'Monitor{i}': {'file': (scene / 'project.json').as_posix(), 'local': True}
        for i in range(16)}}
    properties = {f'Monitor{i}': {**(item.preset or {}), **overrides} for i in range(16)}
    user_prefs = {
        'reloadaudio': True,
        **engine_audio_prefs(stage_dir),
        'hasshownwelcomedialog': True,
        'hasshownhighprioritywarning': True,
        'fps': fps,
        'resolution': 'full',
        'playbackmaximized': 'run',
        'playbackfullscreen': 'run',
        'playbackfocus': 'run',
        'playbackaudio': 'run',
    }
    prop_names = ['project.json']
    if item.package:
        prop_names.append(item.package.name)
    elif item.uses_engine:
        try:
            entry = json.loads((item.path / 'project.json').read_text(encoding='utf-8-sig')).get('file')
            if isinstance(entry, str) and entry and entry not in prop_names:
                prop_names.append(entry)
        except (OSError, ValueError):
            pass
    (stage_dir / 'config.json').write_text(json.dumps({os.getlogin(): {
        'general': {'wallpaperconfig': config,
                    'user': user_prefs,
                    'wallpaperconfigscreensaver': {**config, 'sameaswallpaper': True}},
        'wproperties': {(scene / name).as_posix(): properties for name in prop_names},
    }}), encoding='utf-8')


def scene_has_native_parallax(item, overrides=None):
    if not item.scene or not item.package:
        return False
    try:
        project = json.loads((item.path / 'project.json').read_text(encoding='utf-8-sig'))
    except (OSError, ValueError):
        project = {}
    entry_name = project.get('file') if isinstance(project, dict) and isinstance(project.get('file'), str) else 'scene.json'
    try:
        with item.package.open('rb') as fp:
            def u32():
                chunk = fp.read(4)
                if len(chunk) != 4:
                    raise ValueError
                return int.from_bytes(chunk, 'little')
            magic_len = u32()
            if magic_len > 32 or not fp.read(magic_len).startswith(b'PKGV'):
                return False
            count = u32()
            if count > 4096:
                return False
            target = None
            for _ in range(count):
                nlen = u32()
                if nlen > 1024:
                    return False
                name = fp.read(nlen).decode('utf-8', 'replace')
                off, length = u32(), u32()
                if name == entry_name:
                    target = (off, length)
            if not target or target[1] > 16 * 1024 * 1024:
                return False
            fp.seek(fp.tell() + target[0])
            scene = json.loads(fp.read(target[1]).decode('utf-8-sig'))
    except (OSError, ValueError):
        return False
    general = scene.get('general') if isinstance(scene, dict) else None
    if not isinstance(general, dict):
        return False
    props = project.get('general', {}).get('properties', {}) if isinstance(project, dict) else {}

    def resolve(val, default):
        if isinstance(val, dict):
            user = val.get('user')
            name = user.get('name') if isinstance(user, dict) else user
            if isinstance(name, str):
                if isinstance(overrides, dict) and name in overrides:
                    return overrides[name]
                if isinstance(item.preset, dict) and name in item.preset:
                    return item.preset[name]
                if isinstance(props, dict) and isinstance(props.get(name), dict) and 'value' in props[name]:
                    return props[name]['value']
            return val.get('value', default)
        return default if val is None else val

    if not bool(resolve(general.get('cameraparallax'), False)):
        return False
    influence = resolve(general.get('cameraparallaxmouseinfluence'), 1.0)
    amount = resolve(general.get('cameraparallaxamount'), 0.5)
    try:
        return float(influence) != 0.0 and float(amount) != 0.0
    except (TypeError, ValueError):
        return True


def scene_settings(path):
    try:
        data = json.loads(path.read_text(encoding='utf-8'))
        return data if isinstance(data, dict) else {}
    except (OSError, ValueError):
        return {}


def windows_on_display(*pids):
    result = []

    @CALLBACK
    def visit(hwnd, _):
        owner = w.DWORD()
        U.GetWindowThreadProcessId(hwnd, c.byref(owner))
        if owner.value in pids and U.IsWindowVisible(hwnd) and U.MonitorFromWindow(hwnd, 0):
            cloaked = w.DWORD()
            if DWM.DwmGetWindowAttribute(hwnd, 14, c.byref(cloaked), c.sizeof(cloaked)) == 0 and cloaked.value:
                return True
            # The Win32 event sink may set WS_VISIBLE but has no GPU window.
            rect = w.RECT()
            U.GetClientRect(hwnd, c.byref(rect))
            if rect.right and rect.bottom:
                result.append(hwnd)
        return True

    U.EnumWindows(visit, 0)
    return result


def stop(child, close_window=False):
    if not child or child.poll() is not None:
        return
    if close_window:
        for hwnd in windows_on_display(child.pid):
            U.PostMessageW(hwnd, 0x10, 0, 0)
        try:
            child.wait(timeout=2)
            return
        except subprocess.TimeoutExpired:
            pass
    child.terminate()
    child.wait(timeout=3)


def wait_for(check, host, viewer=None, timeout=12, wake=None, *, cancel=None):
    limit = time.monotonic() + timeout
    while time.monotonic() < limit:
        if cancel is not None and cancel.is_set():
            raise InterruptedError('Vista previa cancelada')
        if host.poll() is not None:
            raise RuntimeError(f'El motor aislado salió con código {host.returncode}')
        if viewer is not None and viewer.poll() is not None:
            raise RuntimeError(f'La ventana wgpu salió con código {viewer.returncode}')
        if value := check():
            return value
        if wake:
            wake.wait(.04)
        else:
            time.sleep(.04)
    raise TimeoutError('No llegaron cuadros oficiales; revisa el registro del puente')


def prove(host, viewer, folder, producer, soak):
    sys.path.insert(0, str(HERE.parent))
    from verify import click_blur, evaluate, image_when_ready, USER32

    before = wait_for(lambda: image_when_ready(folder / 'before.png'), host, viewer, 35)
    # The only window drawn on a monitor is the winit presentation window.
    on_screen = windows_on_display(host.pid, producer)
    if on_screen:
        details = []
        for hwnd in on_screen:
            rect, cls = w.RECT(), c.create_unicode_buffer(128)
            U.GetWindowRect(hwnd, c.byref(rect))
            U.GetClassNameW(hwnd, cls, len(cls))
            title = c.create_unicode_buffer(512)
            U.GetWindowTextW(hwnd, title, len(title))
            children = []

            @CALLBACK
            def text(child, _):
                data = c.create_unicode_buffer(512)
                size = c.c_size_t()
                U.SendMessageTimeoutW(child, 0xD, len(data), c.addressof(data), 2, 100, c.byref(size))
                if data.value:
                    children.append(data.value)
                return True

            U.EnumChildWindows(hwnd, text, 0)
            details.append((cls.value, title.value, children, rect.left, rect.top, rect.right, rect.bottom))
        raise AssertionError(f'La fuente apareció en un monitor: {details}')
    surfaces = windows_on_display(viewer.pid)
    assert len(surfaces) == 1, f'Esperaba una ventana winit, obtuve {surfaces}'
    hwnd = surfaces[0]
    click_blur(hwnd)
    after = wait_for(lambda: image_when_ready(folder / 'after.png'), host, viewer)
    moving = wait_for(lambda: image_when_ready(folder / 'animated.png'), host, viewer)
    result = {'wallpaper_engine_pid': producer, 'wgpu_pid': viewer.pid,
              'engine_windows_on_monitors': 0, 'wgpu_windows_on_monitors': 1,
              'native_mouse_click': True, **evaluate(before, after, moving, USER32.GetDpiForWindow(hwnd) / 96)}
    if soak:
        def rendered():
            log = (folder / 'viewer.log').read_text(encoding='utf-8')
            return max(map(int, re.findall(r'Shared frames rendered: (\d+)', log)), default=0)

        print(f'Comprobando respuesta y cuadros nuevos durante {soak} s…', flush=True)
        start = time.monotonic()
        first = rendered()
        samples = 0
        while time.monotonic() < start + soak:
            status = c.c_size_t()
            if host.poll() is not None or viewer.poll() is not None or not U.SendMessageTimeoutW(
                    hwnd, 0, 0, 0, 0x22, 700, c.byref(status)):
                raise RuntimeError('La prueba dejó de responder durante la ejecución prolongada')
            samples += 1
            time.sleep(min(1, max(0, start + soak - time.monotonic())))
        frame_delta = rendered() - first
        assert frame_delta >= 60, 'Se dejó de recibir animación desde el motor oficial'
        assert not windows_on_display(host.pid, producer)
        result.update(soak_seconds=soak, responsive_samples=samples, rendered_frame_count_lower_bound=frame_delta)
    (folder / 'result.json').write_text(json.dumps(result, indent=2) + '\n', encoding='utf-8')
    print(json.dumps(result, indent=2), flush=True)


def read_surface(path):
    try:
        return path.read_text(encoding='ascii')
    except (FileNotFoundError, PermissionError):
        # Windows can briefly deny reads while the producer atomically renames the file.
        return None


class Worker:
    def __init__(self, item, index, generation, runtime, folder, binaries, viewer, scene_720p,
                 settings_dir, scene_fps, *, warm=False, cache_frame=None, cancel=None, cover=None,
                 max_width=None, catalog_capture=None, scene_overrides=None, still_delay_ms=None):
        self.process = None
        self.handle = None
        self.audio = self.audio_wake = None
        self.pid = None
        self.runtime = runtime
        self.audio_id = str(generation).removesuffix('-recovered')
        self.settings = None
        self.info = folder / f'surface-{generation}.txt'
        self.engine = item.uses_engine
        env = dict(os.environ, IKA_TRANSFER_ARCH=transfer_arch(), IKA_WE_BRIDGE_INFO=str(self.info),
                   IKA_WE_BRIDGE_LOG=str(folder / f'dxgi-{generation}.log'))
        if viewer is not None:
            env['IKA_WE_BRIDGE_VIEWER_PID'] = str(viewer.pid)
        try:
            if cover is not None:
                start, end = cover
                env.update(IKA_PROFILE_VIDEO_START=format(start, '.6f'),
                           IKA_PROFILE_VIDEO_END=format(end, '.6f'))
            if warm:
                env['IKA_WE_BRIDGE_PREPARE'] = '1'
            if cache_frame is not None:
                env['IKA_WE_BRIDGE_CACHE_FRAME'] = str(cache_frame)
            if still_delay_ms is not None:
                env['IKA_WE_BRIDGE_STILL_DELAY_MS'] = str(int(still_delay_ms))
            if cancel is not None:
                env.pop('IKA_WE_BRIDGE_AUDIO', None)
                env.pop('IKA_WE_BRIDGE_AUDIO_WAKE', None)
                if cancel.is_set():
                    raise InterruptedError('Vista previa cancelada')
            if item.kind != 'image' and (cancel is None or item.uses_engine):
                # SceneAudio needs a permanently disabled event to mute an isolated scene.
                self.audio = Event(folder, f'audio-{self.audio_id}', manual=True)
                self.audio_wake = Event(folder, f'audio-wake-{self.audio_id}')
                env.update(IKA_WE_BRIDGE_AUDIO=self.audio.name,
                           IKA_WE_BRIDGE_AUDIO_WAKE=self.audio_wake.name)
            if item.uses_engine:
                self.settings = (scene_settings(settings_dir / (catalog.key(item.id) + '.json'))
                                 if scene_overrides is None else scene_overrides)
                stage_scene(item, runtime, index, self.settings, scene_fps)
                cef_dir = runtime / f'cef-{generation}'
                cef_dir.mkdir(exist_ok=True)
                env['IKA_WEB_CEF_DIR'] = str(cef_dir)
                command = [binaries / 'host.exe', runtime / 'wallpaper64.exe',
                           binaries / 'producer.dll', runtime]
                if catalog_capture is not None:
                    pipe, ready = catalog_capture
                    env['IKA_WE_BRIDGE_CATALOG_PIPE'] = str(pipe)
                    env['IKA_WE_BRIDGE_CATALOG_CAPTURE'] = str(ready)
                    command.append('--catalog-loop')
                elif scene_720p:
                    command.append('--scene-720p')
            else:
                video = binaries / (VIDEO_PART if (binaries / VIDEO_PART).is_file() else 'video.exe')
                command = [video, item.path, str(os.getpid())]
                if item.kind == 'image':
                    command.append('--image')
                elif max_width:
                    command.extend(['--max-width', str(max_width)])
            with Event(folder, f'frame-{generation}') as first_frame:
                env['IKA_WE_BRIDGE_FRAME_EVENT'] = first_frame.name
                self.log = (folder / f'worker-{generation}.log').open('w', encoding='utf-8', buffering=1)
                startup = None
                parent = None
                if item.uses_engine:
                    # Pass a real process handle. Even if Python exits before
                    # the host starts, the handle still identifies this launch.
                    current = _winapi.GetCurrentProcess()
                    parent = _winapi.DuplicateHandle(current, current, current, 0x100000, True)
                    env['IKA_WE_BRIDGE_PARENT'] = str(parent)
                    startup = subprocess.STARTUPINFO(lpAttributeList={'handle_list': [parent]})
                try:
                    self.process = subprocess.Popen(command, env=env, stdout=self.log, stderr=self.log,
                                                    startupinfo=startup,
                                                    creationflags=subprocess.CREATE_NO_WINDOW)
                finally:
                    if parent is not None:
                        _winapi.CloseHandle(parent)
                if catalog_capture is not None:
                    wait_for(ready.is_file, self.process, viewer, timeout=35, cancel=cancel)
                    return
                if still_delay_ms is not None and cache_frame is not None:
                    wait_for(cache_frame.is_file, self.process, viewer, timeout=20, wake=first_frame, cancel=cancel)
                    return
                metadata = wait_for(lambda: read_surface(self.info), self.process, viewer,
                                    wake=first_frame, cancel=cancel)
            self.pid, *_ = map(int, metadata.split())
            self.handle = K.OpenProcess(0x100000, False, self.pid)
            if not self.handle:
                raise c.WinError(c.get_last_error())
            tag = None
            if item.kind in ('video', 'image'):
                tag = item.kind
            elif item.uses_engine:
                tag = 'scene_parallax' if scene_has_native_parallax(item, self.settings) else 'scene'
            if tag:
                # Tag the manifest here so older producer binaries work too.
                # Still images stay immutable; videos and scenes overwrite the
                # shared texture once the viewer signals the used fence.
                catalog.atomic(self.info, f'{metadata.rstrip()} {tag}\n'.encode('ascii'))
        except BaseException:
            self.close()
            raise

    def close(self):
        try:
            stop(self.process)
        finally:
            if hasattr(self, 'log') and self.log:
                try:
                    self.log.close()
                except OSError:
                    pass
            try:
                if self.handle:
                    handle, self.handle = self.handle, None
                    try:
                        # Stopping the scene host also closes its kill-on-close job.
                        if K.WaitForSingleObject(handle, 3000) != 0:
                            raise RuntimeError(f'Worker {self.pid} did not stop')
                    finally:
                        K.CloseHandle(handle)
            finally:
                for event in (self.audio, self.audio_wake):
                    if event:
                        event.close()


class Previews:
    """Muted preview workers, independent of the applied wallpaper."""

    def __init__(self, playlist, channel):
        self.playlist = playlist
        self.channel = channel
        self.command = None
        self.pending = None
        self.jobs = {}
        self.executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix=f'{channel}-preview')

    def start(self, item, index, token, cancel, cover=None):
        if cancel.is_set():
            return None
        p = self.playlist
        isolated = (tempfile.TemporaryDirectory(prefix=f'{self.channel}-', dir=p.runtime, ignore_cleanup_errors=True)
                    if item.uses_engine else None)
        try:
            runtime = Path(isolated.name) if isolated else p.runtime
            if item.uses_engine:
                stage_engine(p.engine, runtime)
            worker = Worker(item, index, f'{self.channel}-{token}', runtime, p.folder, p.binaries, p.viewer,
                            p.scene_720p, p.settings_dir, p.fps_for(item), warm=True, cancel=cancel, cover=cover,
                            max_width=640 if self.channel == 'dock' else None)
            return worker, isolated
        except BaseException:
            if isolated:
                isolated.cleanup()
            raise

    @staticmethod
    def stop(future):
        try:
            opened = future.result()
        except (OSError, ValueError, RuntimeError, subprocess.SubprocessError):
            return
        if opened:
            worker, isolated = opened
            try:
                worker.close()
            finally:
                if isolated:
                    isolated.cleanup()

    def retire(self, token):
        cancel, future = self.jobs.pop(token)
        cancel.set()
        self.playlist.close_executor.submit(self.stop, future)

    def publish(self, token, kind, index):
        p = self.playlist
        catalog.atomic(p.folder / f'{self.channel}-result-{token}.txt', f'{kind} {index}'.encode('ascii'))
        if p.ready:
            p.ready.set()

    def tick(self):
        p = self.playlist
        try:
            fields = (p.folder / f'{self.channel}-preview.txt').read_text(encoding='ascii').split()
            keep, token, mode = map(int, fields[:3])
            key, = fields[3:]
            base = -1 if self.channel == 'profile' and mode == 3 else int(key)
            command = keep, token, mode, base
        except (OSError, ValueError):
            return
        if command != self.command:
            self.command = command
            for stale in self.jobs.keys() - {keep, token}:
                self.retire(stale)
            self.pending = None
            if token > 0 and token not in self.jobs:
                items = p.items[:]
                cover = None
                if self.channel == 'profile' and mode == 3:
                    index, item = -1, None
                    try:
                        raw = json.loads((p.folder / f'profile-cover-{token}.json').read_text(encoding='utf-8'))
                        path = Path(raw['path']).resolve(strict=True)
                        local = Path(os.environ['LOCALAPPDATA']).resolve()
                        roots = [local / app / 'EBWebView' / 'Default' / 'IndexedDB'
                                 for app in ('com.modcomparer.desktop', 'com.modcomparer.app')]
                        roots.append(local / 'IkaNative' / 'profile-covers')
                        if path.is_file() and any(path.is_relative_to(root) for root in roots):
                            start, duration = float(raw['start']), float(raw['duration'])
                            if 0 <= start <= 86400 and 0.1 <= duration <= 86400:
                                cover = start, start + duration
                                item = Media('Portada', path, 'video', 'profile', str(token))
                    except (OSError, ValueError, KeyError, TypeError):
                        pass
                else:
                    candidates = ([base] if mode else
                                  [(base + step) % len(items) for step in range(1, len(items))])
                    index = next((i for i in candidates if 0 <= i < len(items) and p.can_play(items[i])
                                  and (items[i].kind != 'web' if self.channel == 'dock' else items[i].animated)), None)
                    item = None if index is None else items[index]
                if item is None:
                    self.publish(token, 'skip', base)
                else:
                    cancel = threading.Event()
                    future = self.executor.submit(self.start, item, index, token, cancel, cover)
                    self.jobs[token] = cancel, future
                    self.pending = token, index
                    if p.request_wake:
                        future.add_done_callback(lambda _: p.request_wake.set())
        if self.pending:
            token, index = self.pending
            _, future = self.jobs[token]
            if future.done():
                self.pending = None
                try:
                    opened = future.result()
                    playing = opened and opened[0].process.poll() is None
                except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
                    print(f'No se pudo preparar la vista previa: {error}', file=sys.stderr, flush=True)
                    playing = False
                self.publish(token, 'worker' if playing else 'skip', index)

    def close(self):
        for token in tuple(self.jobs):
            self.retire(token)
        self.executor.shutdown(wait=True)


def _load_translation_cache(cache_path):
    cache = {}
    legacy = Path(os.environ.get('LOCALAPPDATA', '')) / 'Ika/cache/translations.json'
    for p in (legacy, cache_path):
        try:
            if p.is_file():
                data = json.loads(p.read_text(encoding='utf-8'))
                if isinstance(data, dict):
                    cache.update(data)
        except (OSError, ValueError):
            pass
    return cache


def _tidy_translation(val):
    val = str(val or '').strip().rstrip('.。')
    return (val[0].upper() + val[1:]) if val else ''


def translate_texts_cached(texts, cache_path, target='es'):
    cache = _load_translation_cache(cache_path)
    missing = []
    seen = set()
    out = []
    for t in texts:
        t = (t or '').strip()
        k = f'{target}|{t}'
        if t and k not in cache and t not in seen:
            seen.add(t)
            missing.append(t)
        out.append(_tidy_translation(cache.get(k, t)))
    return out, missing


def _fetch_translations_bg(missing, cache_path, target, on_done):
    import urllib.parse
    import urllib.request
    cache = _load_translation_cache(cache_path)
    changed = False
    batch, chars = [], 0

    def flush():
        nonlocal changed
        if not batch:
            return
        q = '\n'.join(s.replace('\n', ' ') for s in batch)
        url = (
            'https://translate.googleapis.com/translate_a/single?client=gtx&sl=auto'
            f'&tl={urllib.parse.quote(target)}&dt=t&q={urllib.parse.quote(q)}'
        )
        try:
            with urllib.request.urlopen(url, timeout=4) as resp:
                data = json.loads(resp.read().decode('utf-8'))
            translated = ''.join(p[0] for p in (data[0] or []) if p and p[0])
            lines = [l.strip() for l in translated.split('\n')]
            if len(lines) == len(batch):
                for src, out in zip(batch, lines):
                    if out:
                        cache[f'{target}|{src}'] = out
                        changed = True
        except Exception:
            pass
        batch.clear()

    for t in missing:
        if len(batch) >= 25 or (batch and chars + len(t) > 1600):
            flush()
            chars = 0
        batch.append(t)
        chars += len(t) + 1
    flush()
    if changed:
        try:
            catalog.atomic(cache_path, json.dumps(cache, ensure_ascii=False).encode('utf-8'))
        except OSError:
            pass
        on_done()


class Playlist:
    # Verification subclasses share this API. Test sessions keep their properties
    # beside their disposable scenes.
    settings_dir = None
    # Keep a separate cap for each producer type. Extra workers beyond these
    # mostly contend for shader compilation and hardware decoding.
    preload_scene_workers = min(5, max(1, (os.cpu_count() or 4) // 4))
    preload_media_workers = min(4, max(1, (os.cpu_count() or 4) // 3))

    def __init__(self, items, runtime, folder, binaries, scene_720p, scene_fps=DEFAULT_SCENE_FPS, *,
                 web_fps=DEFAULT_SCENE_FPS, viewer=None, engine=WE, frame_cache=None):
        self.items = items
        self.runtime = runtime
        self.folder = folder
        self.binaries = binaries
        self.engine = engine
        self.engine_available = has_engine(engine)
        self.engine_staged = False
        self.engine_stage_lock = threading.Lock()
        self.scene_720p = scene_720p
        self.scene_fps = scene_fps
        self.web_fps = web_fps
        self.generation = 0
        self.index = 0
        self.viewer = viewer
        self.settings_dir = self.settings_dir or runtime
        self.frame_cache = frame_cache
        self.wallfx = None
        self.worker = self.start(0, 0)
        self.persist = False
        self.catalog = None
        self.ready = None
        self.request_wake = None
        self.preparing = None
        self.prepared_at = 0
        self.prepare_serial = 0
        self.hover_serial = 0
        self.hover_since = 0
        self.alternate_runtime = None
        self.executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix='wallpaper-preview')
        self.retiring = []
        self.close_executor = ThreadPoolExecutor(max_workers=2, thread_name_prefix='wallpaper-close')
        self.dock_previews = Previews(self, 'dock')
        self.profile_previews = Previews(self, 'profile')

    def start(self, index, generation, *, runtime=None, warm=False):
        runtime = runtime or self.runtime
        if self.items[index].uses_engine and runtime == self.runtime and not self.engine_staged:
            # A video can start without staging the official engine. If the
            # library is already cached, this work can wait for scene playback.
            with self.engine_stage_lock:
                if not self.engine_staged:
                    stage_engine(self.engine, self.runtime)
                    self.engine_staged = True
        file = self.frame_path(index)
        item = self.items[index]
        return Worker(item, index, generation, runtime,
                      self.folder, self.binaries, self.viewer, self.scene_720p, self.settings_dir, self.fps_for(item),
                      warm=warm, cache_frame=file if file and not FrameCache.ready(file) else None)

    def can_play(self, item):
        return can_play(item, self.engine_available)

    def fps_for(self, item):
        return self.web_fps if item.kind == 'web' else self.scene_fps

    def frame_path(self, index):
        if self.frame_cache is None:
            return None
        item = self.items[index]
        settings = scene_settings(self.settings_dir / (catalog.key(item.id) + '.json')) if item.uses_engine else None
        return self.frame_cache.path(item, settings)

    def start_wallfx(self):
        """Mapas de la transición en segundo plano: el grupo de contagio y la
        paleta de cada fondo que ya tenga imagen o primer fotograma."""
        try:
            self.wallfx = wallfx.Service()
        except OSError as error:
            print(f'Sin transiciones wallfx: {error}', file=sys.stderr, flush=True)
            return
        self.wallfx.put('pool')
        for index in range(len(self.items)):
            if src := self.fx_source(index):
                self.wallfx.put(src)

    def fx_source(self, index):
        """La imagen de la que sale el color del frente: el archivo de una
        imagen o el primer fotograma guardado de un vídeo o escena."""
        if not 0 <= index < len(self.items) or not self.can_play(self.items[index]):
            return None
        item = self.items[index]
        if item.kind == 'image':
            return item.path
        try:
            file = self.frame_path(index)
            return file if FrameCache.ready(file) else None
        except OSError:
            return None

    def plan_transition(self, index, generation):
        """fx-N.json: qué mapas usa el visor para este cambio. Sin él, fundido."""
        if self.wallfx is None:
            return
        try:
            src = self.fx_source(index)
            plan, k = wallfx.choose(src)
            if plan:
                catalog.publish(self.folder / f'fx-{generation}.json', plan)
            if k is not None:
                self.wallfx.put(f'renew {k}', delay=6.0)
            if src:
                self.wallfx.put(src)      # por si su fotograma acaba de guardarse
        except OSError as error:
            print(f'No se pudo preparar la transición: {error}', file=sys.stderr, flush=True)

    def apply_live(self, index, old, new, rows):
        """Aplica propiedades al fondo en marcha, como Wallpaper Engine, sin
        recargarlo. False si hay que recargar: no es el fondo visible, su
        motor no responde, o el cambio activa o quita el paralaje nativo,
        que el visor solo detecta al cargar."""
        worker = self.worker
        if (index != self.index or not worker.engine or worker.process is None
                or worker.process.poll() is not None):
            return False
        item = self.items[index]
        if scene_has_native_parallax(item, old) != scene_has_native_parallax(item, new):
            return False
        # Only what differs from what the engine shows: a web wallpaper gets
        # every key in applyUserProperties, and some restart on any of them.
        current = worker.settings or {}
        props = {row['key']: row['value'] for row in rows
                 if row['type'] not in ('group', 'text')
                 and row['value'] != current.get(row['key'], row['default'])}
        try:
            if props and not engine_control.apply_properties(worker.process.pid, props):
                return False
        except OSError:
            return False
        worker.settings = dict(new)
        return True

    def next_index(self):
        return next((i % len(self.items) for i in range(self.index + 1, self.index + len(self.items) + 1)
                     if self.can_play(self.items[i % len(self.items)])), self.index)

    def prepare(self, index, generation, alternate):
        if alternate and self.alternate_runtime is None:
            runtime = Path(tempfile.mkdtemp(prefix='alternate-', dir=self.runtime))
            stage_engine(self.engine, runtime)
            self.alternate_runtime = runtime
        runtime = self.alternate_runtime if alternate else self.runtime
        return self.start(index, generation, runtime=runtime, warm=True)

    def preload_library(self):
        """Ensure active wallpaper is ready; avoid hammering the GPU with parallel workers at startup."""
        total = max(1, len(self.items))
        progress = self.folder / 'preload-progress.txt'
        catalog.atomic(progress, f'{total} {total}'.encode('ascii'))
        catalog.publish(self.folder / 'preload-result.json', dict(
            total=total, reused=total, rendered=0, failures=[]))
        return self.viewer.poll() is None

    def prime(self, index):
        """Keep a downloaded wallpaper's first frame ready for an instant click."""
        if not 0 <= index < len(self.items) or not self.can_play(self.items[index]) or index == self.index:
            return
        if self.preparing:
            if self.preparing[0] == index:
                return
            if not self.preparing[1].done():
                return
            self.take_prepared()
        alternate = self.items[index].uses_engine and self.worker.runtime == self.runtime
        self.prepared_at = time.monotonic()
        future = self.executor.submit(self.prepare, index, f'prime-{index}', alternate)
        self.preparing = index, future

    def take_prepared(self, index=None, timeout=0):
        if not self.preparing:
            return None
        wanted, future = self.preparing
        try:
            worker = future.result(timeout=timeout)
        except TimeoutError:
            # Keep speculative load alive; click may arrive just before its
            # first frame is published.
            return None
        except (OSError, RuntimeError, subprocess.SubprocessError):
            self.preparing = None
            return None  # Speculative load; the normal path can retry on click.
        self.preparing = None
        if wanted == index and worker.process.poll() is None:
            item = self.items[index]
            if not worker.engine or worker.settings == scene_settings(
                    self.settings_dir / (catalog.key(item.id) + '.json')):
                return worker
        worker.close()
        return None

    def poll_prepare(self):
        try:
            serial, choice = (self.folder / 'prepare.txt').read_text(encoding='ascii').split()
            serial, choice = int(serial), int(choice)
        except (OSError, ValueError):
            return
        target = self.next_index() if choice == -1 else choice
        wanted = 0 <= target < len(self.items) and target != self.index and self.can_play(self.items[target])
        now = time.monotonic()
        if serial != self.hover_serial:
            self.hover_serial = serial
            self.hover_since = now
        new = serial > self.prepare_serial
        if new and wanted and self.wallfx and (src := self.fx_source(target)):
            self.wallfx.put(src, urgent=True)
        if self.preparing:
            index, future = self.preparing
            if not future.done():
                return
            # Leave a short grace period when the cursor crosses a card
            # boundary on click. A newer playable target can still replace it.
            if (new and wanted and target != index) or now - self.prepared_at > 4:
                self.take_prepared()
        # Sweep across cards without launching a new GPU worker for each one.
        # Clicks still dispatch immediately through the foreground request.
        if not new or (wanted and now - self.hover_since < PREVIEW_HOVER_SECONDS):
            return
        self.prepare_serial = serial
        if wanted and not self.preparing:
            alternate = self.items[target].uses_engine and self.worker.runtime == self.runtime
            self.prepared_at = now
            future = self.executor.submit(self.prepare, target, f'warm-{serial}', alternate)
            self.preparing = target, future

    def close(self):
        if self.wallfx:
            self.wallfx.close()
        try:
            prepared = self.take_prepared()
            if prepared is not None:
                prepared.close()
        finally:
            self.dock_previews.close()
            self.profile_previews.close()
            self.executor.shutdown(wait=True)
            self.close_executor.shutdown(wait=True)
            self.retiring.clear()
            self.worker.close()

    def retire(self, worker):
        # The old host can remain blocked in its D3D11 Present interception
        # while the already-ready replacement is attached. Do not make the
        # visible switch wait for that teardown.
        self.retiring.append(worker)
        self.close_executor.submit(worker.close)

    def tick(self):
        if self.viewer.poll() is not None:
            return
        self.dock_previews.tick()
        self.profile_previews.tick()
        generation = self.generation + 1
        request = self.folder / f'request-{generation}'
        if not request.exists():
            if self.worker.process.poll() is not None:
                raise RuntimeError(f'Wallpaper producer exited: {self.worker.process.returncode}')
            if self.catalog:
                self.catalog.tick()
            self.poll_prepare()
            return
        choice = request.read_text(encoding='ascii').strip()
        index = int(choice) if choice else self.next_index()
        if not 0 <= index < len(self.items) or not self.can_play(self.items[index]):
            index = self.index
        message = self.items[index].title
        if index != self.index:
            self.plan_transition(index, generation)
        try:
            if index != self.index and FrameCache.ready(file := self.frame_path(index)):
                catalog.atomic(self.folder / f'preview-{generation}.txt', os.fsencode(file))
                if self.ready:
                    self.ready.set()
        except OSError:
            pass  # The live source is still available if the cache cannot be read.
        try:
            if self.preparing and self.preparing[0] != index and not self.preparing[1].done():
                # Start the clicked item first. The speculative worker may
                # still be writing to the other engine runtime.
                old = self.worker
                self.worker = self.start(index, generation, runtime=old.runtime)
                old.close()
            else:
                # Give an already-started candidate a short chance to publish
                # its first frame before tearing down the visible producer.
                prepared = self.take_prepared(index, timeout=0.25)
                if prepared is not None:
                    old = self.worker
                    self.worker = prepared
                    self.retire(old)
                else:
                    old = self.worker
                    old.close()
                    self.worker = self.start(index, generation)
        except (OSError, TimeoutError, RuntimeError) as error:
            if self.viewer.poll() is not None:
                return
            # Recover the previous source without opening a second window.
            print(f'Could not start {message}: {error}', file=sys.stderr, flush=True)
            self.worker = self.start(self.index, f'{generation}-recovered', runtime=self.worker.runtime)
            message = f'{self.items[self.index].title} (no se pudo cambiar)'
        else:
            self.index = index
        publication = self.folder / f'ready-{generation}.tmp'
        surface = self.folder / f'surface-{generation}.txt'
        if self.worker.info != surface:
            shutil.copyfile(self.worker.info, surface)
        if self.worker.audio and self.worker.audio_id != str(generation):
            (self.folder / f'audio-{generation}.txt').write_text(self.worker.audio_id, encoding='ascii')
        (self.folder / f'active-{generation}.txt').write_text(str(self.index), encoding='ascii')
        publication.write_text(message, encoding='utf-8')
        publication.replace(self.folder / f'ready-{generation}.txt')
        if self.ready:
            self.ready.set()
        self.generation = generation
        request.unlink()
        if self.persist:
            try:
                catalog.atomic(catalog.CACHE / 'active.txt', self.items[self.index].id.encode('ascii'))
            except OSError:
                pass


class CatalogJobs:
    def __init__(self, playlist, engine, scan):
        self.playlist, self.folder, self.engine, self.scan = playlist, playlist.folder, engine, scan
        self.seen, self.jobs = {}, {}
        self.online_rows = []
        self.loop_pool = ThreadPoolExecutor(max_workers=1, thread_name_prefix='catalog-loop')
        self.loop_jobs = {}  # One uncached preview at a time, independent of source kind.
        self.loop_wanted = ()
        self.loop_library = None
        self.loop_priority = None
        self.loop_online = None
        self.loop_candidates = {}
        self.loop_done = set()
        self.loop_retry = {}
        self.loop_capture_at = float('inf')
        self.loop_prune = False
        self.loop_disk_error = None
        self.loop_disk_at = 0
        self.fan_display = primary_display()[:2]
        self.fan_pool = ThreadPoolExecutor(max_workers=1, thread_name_prefix='fan-scene')
        self.fan_wanted = ()
        self.fan_scene_job = None
        self.fan_retry = {}
        self.fan_scan_at = 0
        self.fan_media_serial = None
        self.library_scanned = not scan or len(self.playlist.items) > 1
        self.write_library()
        if not self.library_scanned:
            threading.Thread(target=self.rescan, daemon=True, name='catalog-rescan').start()

    def write_library(self):
        items = [(item, dict(item.row(), playable=self.playlist.can_play(item)))
                 for item in self.playlist.items]
        fan_entries = {}
        for index, (item, row) in enumerate(items):
            if not row['playable'] or not row['poster']:
                continue
            preview = row['poster']
            settings = frame = None
            if item.uses_engine:
                p = self.playlist
                settings = scene_settings(p.settings_dir / (catalog.key(item.id) + '.json'))
                frame = p.frame_cache.path(item, settings) if p.frame_cache else None
                preview = catalog.key(json.dumps(
                    [row['poster'], item.id, item.modified_ns, item.preset, settings,
                     frame.stem if frame else None, self.fan_display], sort_keys=True))
            row['fan_preview'] = preview
            fan_entries[preview] = (index, item, settings, frame)
        self.fan_entries = fan_entries
        catalog.publish(self.folder / 'library.json', [row for _, row in items])
        # Resolve keys once per library update, not on every wheel step.
        self.loop_local = {row['clip']: item for item, row in items if row['animated'] and row['clip']}
        self.local_posters = {row['poster']: index for index, (_, row) in enumerate(items) if row['poster']}

    def rescan(self):
        if not self.scan:
            return
        # Existing indices are part of the switch protocol and stay stable during a session.
        items = self.playlist.items
        found = {item.id: item for item in catalog.discover(self.engine)}
        for n, item in enumerate(items):
            if (fresh := found.pop(item.id, None)) is not None:
                items[n] = fresh
        items.extend(found.values())
        self.write_library()
        self.library_scanned = True

    def start(self, channel, serial, action, data):
        job = self.folder / f'{channel}-{serial}.job'
        result = job.with_suffix('.result')
        catalog.publish(job, [action, data, str(result)])
        child = subprocess.Popen([sys.executable, '-B', catalog.__file__, str(job)],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                 creationflags=subprocess.CREATE_NO_WINDOW)
        self.jobs[channel] = (child, serial, action, job, result)

    def finish(self, channel, result):
        child, serial, action, job, path = self.jobs.pop(channel)
        result['serial'] = serial
        if action == 'online':
            self.online_rows = result.get('rows', [])
            for row in self.online_rows:
                row['poster'] = (catalog.poster_key(row['name'], row['image'])
                                 if row['image'] or catalog.unicode_title(row['name']) else '')
                row['animated'] = 'slug' in row or bool(row['image'])
            catalog.publish(self.folder / 'online.json', result)
        if action in ('download', 'import', 'url'):
            if file := result.get('path'):
                item = Media.from_path(Path(file), 'motion' if action == 'download' else 'imported')
                items = self.playlist.items
                index = next((i for i, entry in enumerate(items) if entry.id == item.id), len(items))
                if index == len(items):
                    items.append(item)
                self.write_library()
                result['index'] = index
                # Start decoding the new item as soon as the download has
                # finished. Keep its first frame alive so selecting it can
                # attach immediately instead of starting cold.
                self.playlist.prime(index)
            catalog.publish(self.folder / 'action.json', result)
        job.unlink(missing_ok=True)
        path.unlink(missing_ok=True)

    def make_catalog_loop(self, key, item, capture, cancel):
        p = self.playlist
        # Background mode lowers both thread and disk I/O priority.
        K.SetThreadPriority(c.c_void_p(-2), 0x10000)
        error = None
        with tempfile.TemporaryDirectory(prefix='catalog-loop-', dir=p.runtime, ignore_cleanup_errors=True) as tmp:
            folder = Path(tmp)
            if capture:
                pipe = Path(r'\\.\pipe') / f'ika-{os.getpid()}-{folder.name}'
                ready = folder / 'capture.ready'
                try:
                    stage_engine(p.engine, folder)
                    if cancel.is_set():
                        return
                    worker = Worker(item, 0, f'catalog-{key}', folder, folder, p.binaries, p.viewer,
                                    False, p.settings_dir, catalog.CLIP_FPS, cancel=cancel,
                                    catalog_capture=(pipe, ready))
                    try:
                        if catalog.encode_clip(key, pipe, folder, cancel, raw=True):
                            return True
                    finally:
                        worker.close()
                except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as cause:
                    if cancel.is_set():
                        return
                    error = cause
                # An installed scene can fail to render in the isolated host.
                # Keep its supplied animated preview available as fallback.
            if isinstance(item, dict):
                if file := catalog.online_preview(item, folder, cancel):
                    return catalog.encode_clip(key, file, folder, cancel)
                if 'slug' in item and not cancel.is_set():
                    raise RuntimeError('No se pudo descargar la vista previa de vídeo')
            else:
                # A local MP4 must use the real video. A short GIF cover
                # would otherwise look as if the video ended early.
                paths = (item.path,) if item.kind == 'video' else (item.path, item.preview)
                sources = dict.fromkeys(path for path in paths
                                        if path and path.is_file())
                for file in sources:
                    if cancel.is_set():
                        return
                    try:
                        if catalog.encode_clip(key, file, folder, cancel):
                            return True
                    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as cause:
                        error = error or cause
                if error:
                    raise error
                if item.kind == 'video' or item.uses_engine:
                    raise RuntimeError('No se encontró una fuente animada utilizable')

    def loop_has_space(self, target, now):
        if now >= self.loop_disk_at:
            self.loop_disk_at = now + 10
            try:
                target.mkdir(parents=True, exist_ok=True)
                free = shutil.disk_usage(target).free
                if free < catalog.CLIP_FREE_BYTES and self.scan and self.library_scanned:
                    catalog.prune_clips(target, self.loop_library, self.loop_wanted, free_bytes=free)
                    self.loop_done.intersection_update(self.loop_library)
                    free = shutil.disk_usage(target).free
                error = None
                if free < catalog.CLIP_FREE_BYTES or shutil.disk_usage(self.playlist.runtime).free < catalog.CLIP_FREE_BYTES:
                    error = 'Espacio insuficiente para preparar clips del catálogo'
            except OSError as cause:
                error = str(cause)
            if error and error != self.loop_disk_error:
                print(error, file=sys.stderr, flush=True)
            self.loop_disk_error = error
        return not self.loop_disk_error

    def tick_loops(self):
        target = catalog.CACHE / catalog.LOOPS
        now = time.monotonic()
        try:
            state = json.loads((self.folder / 'loops.request').read_text(encoding='utf-8'))
        except (OSError, ValueError):
            state = None
        if state and self.seen.get('loops') != state.get('serial'):
            self.seen['loops'] = state['serial']
            self.loop_wanted = tuple(state['posters'][:40])
            self.loop_capture_at = now + .4 if state['capture'] else float('inf')
        local, online = self.loop_local, self.online_rows
        if (local is not self.loop_library or online is not self.loop_online
                or self.loop_wanted != self.loop_priority):
            self.loop_priority, self.loop_online = self.loop_wanted, online
            if local is not self.loop_library:
                self.loop_library = local
            online_by_key = {row['poster']: row for row in online}
            visible = {key: local[key] if key in local else online_by_key[key]
                       for key in self.loop_wanted if key in local or key in online_by_key}
            # Opening Wallpapers shouldn't prepare unrelated rows or recheck
            # their clip files. Every row gets the same visible/nearby priority.
            self.loop_candidates = visible
            self.loop_done.intersection_update(local.keys() | online_by_key.keys())
            self.loop_retry = {key: retry for key, retry in self.loop_retry.items()
                               if key in local or key in online_by_key}
            for key, _, cancel, _ in self.loop_jobs.values():
                # An installed job may finish during a scroll; cancel when the
                # panel closes or an online preview is no longer wanted.
                if not self.loop_wanted or (key not in local and key not in visible):
                    cancel.set()
        if self.loop_prune and self.scan and self.library_scanned and now >= self.loop_capture_at:
            self.loop_done.difference_update(catalog.prune_clips(target, local, self.loop_wanted))
            self.loop_prune = False
        for lane, (key, item, cancel, future) in list(self.loop_jobs.items()):
            if not future.done():
                continue
            del self.loop_jobs[lane]
            if cancel.is_set() or (key not in local and key not in self.loop_candidates):
                continue
            try:
                if future.result():
                    if not catalog.clip_ready(target / (key + catalog.CLIP_EXT)):
                        raise RuntimeError('El clip generado no se puede leer')
                    # The viewer switches to the H.264 clip on its next read.
                    catalog.drop_legacy(target, key)
                else:
                    (target / (key + '.still')).touch()
                self.loop_retry.pop(key, None)
                self.loop_done.add(key)
                if key not in local:
                    self.loop_prune = True
            except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
                id = item.id if isinstance(item, Media) else item['id']
                print(f'Clip del catálogo {id}: {error}', file=sys.stderr, flush=True)
                attempts = self.loop_retry.get(key, (0, 0))[1] + 1
                self.loop_retry[key] = now + min(30 * attempts, 300), attempts
        if now < self.loop_capture_at or self.loop_jobs:
            return
        # A failing card must not block the other visible and nearby cards.
        for key in sorted(self.loop_candidates, key=lambda key: self.loop_retry.get(key, (0, 0))[1]):
            if key in self.loop_done or now < self.loop_retry.get(key, (0, 0))[0]:
                continue
            item = self.loop_candidates[key]
            capture = isinstance(item, Media) and item.uses_engine and self.playlist.can_play(item)
            clip, still = target / (key + catalog.CLIP_EXT), target / (key + '.still')
            cached = catalog.clip_ready(clip)
            # Older `.ikc`/`.hapq` clips keep playing while this one is encoded.
            legacy = not cached and catalog.legacy_clip(target, key)
            if not cached and not legacy and not (isinstance(item, Media) and (item.kind == 'video' or item.uses_engine)):
                try:
                    cached = time.time() - still.stat().st_mtime < 600
                except OSError:
                    pass
            if cached:
                self.loop_done.add(key)
                continue
            if not self.loop_has_space(target, now):
                return
            try:
                still.unlink(missing_ok=True)
            except OSError:
                pass
            cancel = threading.Event()
            future = self.loop_pool.submit(self.make_catalog_loop, key, item, capture, cancel)
            self.loop_jobs[capture] = key, item, cancel, future
            return

    def tick(self):
        self.tick_loops()
        for channel, (child, _, action, _, result) in list(self.jobs.items()):
            if child.poll() is None:
                continue
            value = json.loads(result.read_text(encoding='utf-8')) if result.is_file() else {}
            if child.returncode and action not in ('thumbs', 'fan-previews'):
                value = dict(error='No se pudo completar la operación')
            self.finish(channel, value)
        for channel in ('library', 'properties', 'online', 'thumbs', 'action'):
            # One job per channel. An updated request replaces any queued work.
            if channel in self.jobs:
                continue
            try:
                state = json.loads((self.folder / f'{channel}.request').read_text(encoding='utf-8'))
            except (FileNotFoundError, PermissionError):
                continue
            serial = state['serial']
            if self.seen.get(channel) == serial:
                continue
            self.seen[channel] = serial
            if channel == 'library':
                self.rescan()
                catalog.publish(self.folder / 'library-ready.json', dict(serial=serial))
            elif channel == 'properties':
                self.properties(state)
            elif channel == 'online':
                self.start(channel, serial, 'online', state)
            elif channel == 'thumbs':
                wanted = set(state['posters'][:30])
                paths = [(row['poster'], (row['image'], row['name'], '')) for row in self.online_rows
                         if row['poster'] in wanted]
                for poster in wanted:
                    if (index := self.local_posters.get(poster)) is not None:
                        item = self.playlist.items[index]
                        source = item.poster_input
                        video = str(item.path) if item.kind == 'video' and source != item.path else ''
                        paths.append((poster, (str(source) if source else '', item.name, video)))
                paths = [(id, *data) for id, data in dict(paths).items()
                         if not (catalog.CACHE / catalog.POSTERS / (id + '.png')).is_file()]
                if paths:
                    self.start(channel, serial, 'thumbs', paths)
            elif state.get('kind') == 'import':
                self.start(channel, serial, 'import', None)
            elif state.get('kind') == 'url':
                self.start(channel, serial, 'url', state['url'])
            elif state.get('kind') == 'download':
                row = next((r for r in self.online_rows if 'slug' in r and r['id'] == state['id']), None)
                if row:
                    self.start(channel, serial, 'download', row)
                else:
                    catalog.publish(self.folder / 'action.json', dict(serial=serial, error='Vuelve a buscar este fondo'))
            elif state.get('kind') == 'folder':
                result = dict(serial=serial)
                try:
                    folder = self.playlist.items[self.playlist.index].directory
                    if not folder.is_dir():
                        raise FileNotFoundError(folder)
                    os.startfile(folder)
                except (OSError, IndexError):
                    result['error'] = 'No se pudo abrir la carpeta del fondo'
                catalog.publish(self.folder / 'action.json', result)
            elif state.get('kind') == 'delete':
                result = dict(serial=serial)
                try:
                    item = self.playlist.items[state['index']]
                    target = item.project_dir if item.project_dir else item.path
                    if target.is_dir():
                        shutil.rmtree(target)
                    elif target.is_file():
                        target.unlink()
                    result['deleted'] = True
                except (OSError, IndexError) as error:
                    result['error'] = str(error) or 'No se pudo borrar el fondo'
                catalog.publish(self.folder / 'action.json', result)
        self.tick_fan_previews()

    def tick_fan_previews(self):
        channel = 'fan-previews'
        try:
            state = json.loads((self.folder / f'{channel}.request').read_text(encoding='utf-8'))
        except (FileNotFoundError, PermissionError):
            return
        serial = state['serial']
        if self.seen.get(channel) != serial:
            self.seen[channel] = serial
            self.fan_wanted = tuple(key for key in state['posters'][:30] if key in self.fan_entries)
            self.fan_retry = {key: until for key, until in self.fan_retry.items() if key in self.fan_wanted}
            self.fan_scan_at = 0
            if self.fan_scene_job and self.fan_scene_job[0] not in self.fan_wanted:
                self.fan_scene_job[1].set()
        # Scene captures and still extraction from MP4s have separate queues.
        if channel not in self.jobs and self.fan_media_serial != serial:
            self.fan_media_serial = serial
            paths = []
            for key in self.fan_wanted:
                entry = self.fan_entries.get(key)
                if entry is None:
                    continue
                _, item, _, _ = entry
                if not item.uses_engine and not self.fan_destination(key).is_file():
                    sources = dict.fromkeys((item.path, item.preview))
                    paths.append((key, [str(path) for path in sources if path]))
            if paths:
                self.start(channel, serial, channel, paths)
        self.tick_fan_scenes()

    @staticmethod
    def fan_destination(key):
        return catalog.CACHE / catalog.FAN_PREVIEWS / f'{key}.png'

    def render_fan_scene(self, key, entry, cancel):
        p = self.playlist
        index, item, settings, _frame = entry
        dst = self.fan_destination(key)
        if cancel.is_set() or dst.is_file():
            return
        with tempfile.TemporaryDirectory(prefix='fan-scene-', dir=p.runtime, ignore_cleanup_errors=True) as tmp:
            folder = Path(tmp)
            stage_engine(p.engine, folder)
            frame = folder / 'still.ikf'
            # Capture after 4 seconds so intro fades/web scenes finish loading.
            worker = Worker(item, index, f'fan-{key}', folder, folder, p.binaries, None,
                            False, p.settings_dir, 30, cache_frame=frame,
                            cancel=cancel, scene_overrides=settings, still_delay_ms=4000)
            worker.close()
            image = wallfx.load_rgb(frame, catalog.FAN_SIZE)
        if not cancel.is_set():
            dst.parent.mkdir(parents=True, exist_ok=True)
            camera = 2 if scene_has_native_parallax(item, settings) else 1
            catalog.write_fan_preview(dst, image, camera)
            catalog.prune(dst.parent, 4096)

    def tick_fan_scenes(self):
        now = time.monotonic()
        if self.fan_scene_job:
            key, cancel, future = self.fan_scene_job
            if not future.done():
                return
            self.fan_scene_job = None
            try:
                future.result()
            except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
                if not cancel.is_set():
                    self.fan_retry[key] = now + 60
                    print(f'No se pudo capturar la escena para Abanico ({key}): {error}', file=sys.stderr, flush=True)
        if now < self.fan_scan_at:
            return
        for key in self.fan_wanted:
            entry = self.fan_entries.get(key)
            if (entry and entry[1].uses_engine and now >= self.fan_retry.get(key, 0)
                    and not self.fan_destination(key).is_file()):
                cancel = threading.Event()
                future = self.fan_pool.submit(self.render_fan_scene, key, entry, cancel)
                self.fan_scene_job = key, cancel, future
                return
        self.fan_scan_at = now + 1

    def properties(self, state):
        serial = state['serial']
        # A slider being dragged: send it to the engine only. No save, no
        # reload and no answer; the release sends the normal request.
        live_only = state.get('live') is True
        try:
            index = state['index']
            item = self.playlist.items[index]
            if not item.uses_engine:
                raise ValueError('Este fondo no es una escena')
            path = self.playlist.settings_dir / (catalog.key(item.id) + '.json')
            controls = []
            values = scene_settings(path)
            changes = state.get('values')
            output = {}
            for key, prop in item.controls().items():
                if key == 'schemecolor' or not isinstance(prop, dict):
                    continue
                text = str(prop.get('text') or '').strip()
                if not text or text.startswith('ui_browse_'):
                    continue
                label, promo = catalog.clean_we_label(text)
                kind = str(prop.get('type') or '').lower()
                if kind == 'txt':
                    kind = 'text'
                if kind == 'text' and (promo or not label):
                    continue
                if not label and kind != 'group':
                    continue
                default = (item.preset or {}).get(key, prop.get('value'))
                order = prop.get('order', prop.get('index', 9999))
                row = dict(key=key, type=kind, name=label or key, default=default,
                           value=values.get(key, default),
                           order=order if type(order) in (int, float) else 9999)
                if kind == 'slider':
                    minimum, maximum = prop.get('min', 0), prop.get('max', 100)
                    if type(minimum) not in (int, float) or type(maximum) not in (int, float) or maximum <= minimum:
                        continue
                    step = prop.get('step', 0)
                    row.update(min=minimum, max=maximum, step=step if type(step) in (int, float) and step > 0 else max(1 if type(default) is int else .01, (maximum - minimum) / 100))
                elif kind == 'combo':
                    row['options'] = [dict(label=catalog.clean_we_label(x.get('label') or x.get('value'))[0] or catalog.clean(x.get('label') or x.get('value')), value=x.get('value'))
                                      for x in prop.get('options', []) if isinstance(x, dict)
                                      and isinstance(x.get('value'), (str, int, float))]
                    if not row['options']:
                        continue
                elif kind not in ('bool', 'group', 'text', 'color', 'textinput'):
                    continue
                controls.append(row)
                if isinstance(changes, dict) and key in changes:
                    value = changes[key]
                    if (kind == 'bool' and type(value) is bool or
                        kind == 'slider' and type(value) in (int, float) and row['min'] <= value <= row['max'] or
                        kind == 'combo' and any(x['value'] == value for x in row['options']) or
                        kind in ('color', 'textinput') and isinstance(value, str)):
                        if value != default:
                            output[key] = value
                        row['value'] = value
            controls.sort(key=lambda c: c['order'])
            cache_path = self.playlist.settings_dir / 'translations.json'
            def apply_cached(rows):
                if not rows:
                    return []
                to_translate = [c['name'] for c in rows]
                for c in rows:
                    if c['type'] == 'combo':
                        to_translate.extend(o['label'] for o in c['options'])
                translated, missing = translate_texts_cached(to_translate, cache_path)
                it = iter(translated)
                for c in rows:
                    c['name'] = next(it)
                    if c['type'] == 'group':
                        c['name'] = c['name'].upper()
                for c in rows:
                    if c['type'] == 'combo':
                        for o in c['options']:
                            o['label'] = next(it)
                return missing
            missing = apply_cached(controls) if controls else []
            live = False
            if changes is not None:
                if not live_only:
                    path.parent.mkdir(exist_ok=True, parents=True)
                    catalog.publish(path, output)
                    if values != output:
                        self.write_library()
                live = self.playlist.apply_live(index, values, output, controls)
            if live_only:
                return
            # apply=True hace que el visor recargue el fondo: solo si no se pudo en vivo.
            result = dict(rows=controls, index=index, apply=changes is not None and not live)
            if missing:
                def republish():
                    apply_cached(controls)
                    catalog.publish(self.folder / 'properties.json', dict(serial=serial, rows=controls, index=index, apply=False))
                threading.Thread(
                    target=_fetch_translations_bg,
                    args=(missing, cache_path, 'es', republish),
                    daemon=True,
                ).start()
        except (OSError, KeyError, IndexError, ValueError, TypeError) as error:
            if live_only:
                return
            result = dict(error=str(error))
        catalog.publish(self.folder / 'properties.json', dict(serial=serial, **result))

    def close(self):
        if self.fan_scene_job:
            self.fan_scene_job[1].set()
        self.fan_pool.shutdown(wait=True, cancel_futures=True)
        for _, _, cancel, _ in self.loop_jobs.values():
            cancel.set()
        self.loop_pool.shutdown(wait=True, cancel_futures=True)
        for child, _, _, job, result in self.jobs.values():
            stop(child)
            job.unlink(missing_ok=True)
            result.unlink(missing_ok=True)


BRIDGE_SOURCES = ('*.cpp', '*.h', '*.def', '*.rc', 'build.cmd')


def build_all():
    """Compile what changed before opening, like `tauri dev`: the launcher with
    cargo (its progress bar shows here) and the bridge only when its sources are
    newer than its binaries. Returns False when compilation fails."""
    print('Compilando el launcher...', flush=True)
    if subprocess.run(['cargo', 'build', '--release', '--locked'], cwd=ROOT).returncode:
        print('\nLa compilación falló; el launcher no se abrió.'
              '\nSi dice "Acceso denegado", cierra el launcher que está abierto y repite.', flush=True)
        return False
    sources = [path for pattern in BRIDGE_SOURCES for path in HERE.glob(pattern)]
    outputs = [DEFAULT_BIN / part for part in (*PARTS, VIDEO_PART)]
    newest = max(path.stat().st_mtime for path in sources)
    if all(path.is_file() for path in outputs) and min(path.stat().st_mtime for path in outputs) >= newest:
        return True
    print('Compilando el puente de video y Wallpaper Engine...', flush=True)
    script = ROOT / 'tools/build.ps1'
    if subprocess.run(['powershell', '-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', str(script),
                       '-BridgeOnly'], cwd=ROOT).returncode:
        print('\nLa compilación del puente falló; el launcher no se abrió.', flush=True)
        return False
    return True


def main():
    if sys.stdout is None:
        sys.stdout = open(os.devnull, 'w', encoding='utf-8')
    if sys.stderr is None:
        sys.stderr = open(os.devnull, 'w', encoding='utf-8')
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--engine', type=Path, help='Wallpaper Engine install directory (auto-detected by default)')
    p.add_argument('--chisa', type=Path, default=CHISA)
    p.add_argument('--scene', type=Path, action='append', help='additional Workshop scene directory (repeatable)')
    p.add_argument('--mp4', type=Path, action='append', help='local MP4 to add (repeatable)')
    p.add_argument('--bin', type=Path, default=BIN,
                   help='directory with host.exe, producer.dll, video.exe and optional video-mpv.exe')
    p.add_argument('--viewer', type=Path, default=VIEWER, help='path to the compiled wgpu viewer')
    p.add_argument('--single', action='store_true', help='single Chisa source, without the switch button')
    p.add_argument('--fullscreen', action='store_true',
                   help='open a borderless viewer on the primary monitor')
    p.add_argument('--scene-720p', action='store_true',
                   help='opt in to a wallpaper resolution of up to 720p')
    p.add_argument('--scene-fps', type=int, choices=(30, 60, 120),
                   help='override the scene frame rate (default: 120 on 120 Hz or faster displays, otherwise 60)')
    p.add_argument('--no-trim', action='store_true', help='disable viewer working-set trims at startup and when idle')
    p.add_argument('--verify', action='store_true')
    p.add_argument('--fixtures', action='store_true', help='use the original three verification wallpapers')
    p.add_argument('--no-save', action='store_true', help='do not read or write saved playback preferences')
    p.add_argument('--leave-open', action='store_true')
    p.add_argument('--soak-seconds', type=int, default=0)
    p.add_argument('--no-build', action='store_true', help='open the existing binaries without compiling first')
    args = p.parse_args()
    if not args.no_build and args.viewer == VIEWER and args.bin == BIN and not build_all():
        sys.exit(1)
    viewer_exe = args.viewer.resolve()
    if not viewer_exe.is_file():
        p.error(f'Compila el visor o indica el ejecutable con --viewer: {viewer_exe}')
    if args.soak_seconds < 0 or args.soak_seconds and not args.verify:
        p.error('--soak-seconds requires --verify and a non-negative duration')
    if args.single and (args.scene or args.mp4):
        p.error('--scene and --mp4 require the switch button')
    scan = not (args.verify or args.fixtures or args.single or args.scene or args.mp4)
    engine = args.engine.resolve() if args.engine else next(
        (path for path in (WE, *(root / 'steamapps/common/wallpaper_engine'
                                  for root in catalog.steam_roots(WE))) if has_engine(path)), WE)
    engine_available = has_engine(engine)
    scene_fps = args.scene_fps or default_scene_fps()
    if scan:
        catalog.CACHE.mkdir(parents=True, exist_ok=True)
        saved = catalog.CACHE / 'active.txt'
        chosen = saved.read_text(encoding='ascii').strip() if saved.is_file() and not args.no_save else f'we:{args.chisa.name}'
        first = None
        if args.chisa != CHISA:
            first = Media.from_path(args.chisa)
            if not can_play(first, engine_available):
                first = None
        if not first:
            if chosen.startswith('we:') and chosen[3:].isdecimal():
                target_id = chosen[3:]
                for root in catalog.steam_dirs(engine):
                    p = root / target_id
                    if p.is_dir():
                        try:
                            m = Media.from_path(p)
                            if can_play(m, engine_available):
                                first = m
                                break
                        except (OSError, ValueError):
                            pass
            elif chosen.startswith('file:'):
                for source, root in (('motion', catalog.DOWNLOADS), ('imported', catalog.DOWNLOADS / 'imported')):
                    for path in catalog.entries(root):
                        try:
                            m = Media.from_path(path, source)
                            if m.id == chosen and can_play(m, engine_available):
                                first = m
                                break
                        except (OSError, ValueError):
                            pass
                    if first:
                        break
        if not first:
            items = catalog.discover(engine)
            first = next((item for item in items if item.id == chosen and can_play(item, engine_available)), None)
            first = first or next((item for item in items if can_play(item, engine_available)), None)
            first = first or default_wallpaper()
            items = [first, *(item for item in items if item.id != first.id)]
        else:
            items = [first]
    else:
        require_fixtures = args.verify or args.fixtures or args.single
        if (require_fixtures or args.scene) and not engine_available:
            p.error(f'Las escenas de prueba requieren Wallpaper Engine: {engine}')
        paths = [args.chisa] if require_fixtures or engine_available or args.chisa != CHISA else []
        if not args.single:
            paths.extend(args.scene or ([LYNAE] if require_fixtures or engine_available else []))
            paths.extend(args.mp4 or [MP4])
        items = [Media.from_path(path) for path in paths]
    out_root = SESSIONS or ROOT / 'scratch'
    out_root.mkdir(parents=True, exist_ok=True)
    if SESSIONS:
        # Portable build: keep only recent session folders (logs, requests).
        for old in out_root.glob('we-wgpu-bridge-*'):
            try:
                if time.time() - old.stat().st_mtime > 86400:
                    shutil.rmtree(old, ignore_errors=True)
            except OSError:
                pass
    folder = Path(tempfile.mkdtemp(prefix='we-wgpu-bridge-', dir=out_root))
    print(f'Resultados: {folder}', flush=True)
    persist = scan and not args.no_save
    startup_source = folder / 'startup-surface.txt'

    def launch_viewer(waiting):
        source_arg = '--await-source' if waiting else '--shared-source'
        source = startup_source if waiting else folder / 'surface-0.txt'
        argv = [viewer_exe, source_arg, source, '--title', items[0].title]
        if args.fullscreen:
            argv.append('--fullscreen')
        if not args.single:
            argv.extend(['--switch-dir', folder])
        if not (args.single or args.verify or args.no_trim):
            argv.append('--trim-viewer-once')
        if args.verify:
            argv.extend(['--proof-dir', folder])
        env = dict(os.environ, IKA_TRANSFER_ARCH=transfer_arch(), IKA_WALLPAPER_CACHE=str(catalog.CACHE),
                   IKA_BRIDGE_SCRIPT=str(Path(__file__).resolve()), IKA_BRIDGE_PYTHON=sys.executable)
        if scan or any(item.kind == 'video' for item in items):
            # Permit a shared video frame to copy directly into the surface
            # when it covers the client area. Smaller sources use the light
            # shader path instead.
            env['IKA_PRESENT_COPY'] = '1'
        if persist:
            env['IKA_WALLPAPER_PREFS'] = str(catalog.CACHE / 'playlist.json')
        log = (folder / 'viewer.log').open('w', encoding='utf-8', buffering=1)
        proc = subprocess.Popen(argv, stdout=log, stderr=log, env=env,
                                creationflags=subprocess.CREATE_NO_WINDOW)
        proc._log = log
        return proc

    playlist = viewer = None
    with (tempfile.TemporaryDirectory(prefix='ika-we-isolated-', ignore_cleanup_errors=True) as temp,
          Event(folder, 'request') as request_event, Event(folder, 'ready') as ready_event):
        runtime = Path(temp)
        try:
            if not args.verify:
                viewer = launch_viewer(waiting=True)
            Playlist.settings_dir = (catalog.CACHE / 'scene-controls') if scan and not args.no_save else None
            binaries = args.bin.resolve()
            frame_cache = None
            if scan:
                try:
                    frame_cache = FrameCache(catalog.CACHE / 'frames-v1', engine, binaries,
                                             args.scene_720p, scene_fps)
                except OSError as error:
                    print(f'No se pudo abrir la caché de fotogramas: {error}', file=sys.stderr, flush=True)
            playlist = Playlist(items, runtime, folder, binaries, args.scene_720p, scene_fps,
                                web_fps=args.scene_fps or DEFAULT_SCENE_FPS,
                                viewer=viewer, engine=engine, frame_cache=frame_cache)
            playlist.ready = ready_event
            playlist.request_wake = request_event
            playlist.persist = persist
            if viewer is None:
                viewer = launch_viewer(waiting=False)
            else:
                # Publish the active source without waiting for the catalog.
                if not playlist.preload_library():
                    if viewer.returncode:
                        raise RuntimeError(f'Viewer exited with code {viewer.returncode}')
                    return
                if playlist.worker.process.poll() is not None:
                    raise RuntimeError('El fondo inicial se cerró durante la precarga')
                catalog.atomic(startup_source, playlist.worker.info.read_bytes())
                ready_event.set()
            playlist.viewer = viewer
            playlist.catalog = CatalogJobs(playlist, engine, scan)
            if scan and not args.verify:
                playlist.start_wallfx()
            if args.verify:
                if args.single:
                    prove(playlist.worker.process, viewer, folder, playlist.worker.pid, args.soak_seconds)
                else:
                    from switch_verify import prove_switches
                    prove_switches(playlist, args.soak_seconds, fullscreen=args.fullscreen)
                if not args.leave_open:
                    return
            while viewer.poll() is None:
                playlist.tick()
                request_event.wait(.05)
            if viewer.returncode:
                raise RuntimeError(f'Viewer exited with code {viewer.returncode}')
        finally:
            try:
                stop(viewer, close_window=True)
            finally:
                if playlist:
                    try:
                        if playlist.catalog:
                            playlist.catalog.close()
                    finally:
                        playlist.close()


if __name__ == '__main__':
    main()

