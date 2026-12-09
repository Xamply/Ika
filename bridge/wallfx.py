"""Mapas de la transición de fondos (contagio), portada de pocket-dots (wallfx).

El shader (src/demo.wgsl, fx_*) solo lee estos mapas: dicen CUÁNDO llega el
fondo nuevo a cada celda. Unas colonias caen en sitios y momentos al azar y se
comen el fondo viejo siguiendo un campo de ruido (Dijkstra). No dependen de la
imagen: hay POOL mapas y cada uno se renueva tras usarse. De cada fondo solo se
guarda su color más vivo, que es el del frente.

run.py solo lee resultados ya hechos (choose); el trabajo corre en un proceso
aparte con prioridad baja (python wallfx.py serve), que recibe una tarea por
línea: «pool», «renew K» o la ruta de una imagen o fotograma .ikf. Sin numpy
no hay mapas y queda el fundido de siempre.
"""
import colorsys
import ctypes as c
import hashlib
import heapq
import json
import os
from pathlib import Path
import random
import sys
import time

import catalog

ROOT = catalog.CACHE.parent / 'wallfx'          # %LOCALAPPDATA%\IkaNative\wallfx
POOL_DIR = ROOT / 'spread-v1'
PALETTE_DIR = ROOT / 'palette-v1'

GW, GH = 480, 270      # mapa de contagio: celdas de 4 px en 1080p
POOL = 12
THUMB = 256            # basta para la paleta
DEFAULT_EMBER = [1.0, 0.62, 0.32]


def log(message):
    print(f'wallfx: {message}', file=sys.stderr, flush=True)


# ───────────────────────────── imágenes ─────────────────────────────

def _xpress(packed, size):
    cab = c.WinDLL('cabinet')
    handle = c.c_void_p()
    if not cab.CreateDecompressor(3, None, c.byref(handle)):   # COMPRESS_ALGORITHM_XPRESS
        raise OSError('CreateDecompressor')
    try:
        out = c.create_string_buffer(size)
        done = c.c_size_t()
        if not cab.Decompress(handle, packed, c.c_size_t(len(packed)), out, c.c_size_t(size), c.byref(done)):
            raise OSError('Decompress')
        if done.value != size:
            raise OSError('fotograma incompleto')
        return out.raw
    finally:
        cab.CloseDecompressor(handle)


def load_rgb(path, limit=(THUMB, THUMB)):
    """PIL RGB de una imagen o de un fotograma .ikf (ver src/frame_cache.rs)."""
    from PIL import Image
    path = Path(path)
    if path.suffix.lower() != '.ikf':
        with Image.open(path) as im:
            im = im.convert('RGB')
    else:
        data = path.read_bytes()
        width, height, fmt, payload = (int.from_bytes(data[i:i + 4], 'little') for i in range(4, 20, 4))
        size = width * height * 4
        if (data[:4] != b'IKF1' or not (0 < width <= 8192 and 0 < height <= 8192) or fmt not in (28, 87)
                or not 0 < payload <= size or len(data) != 20 + payload):
            raise OSError('fotograma .ikf inválido')
        pixels = data[20:] if payload == size else _xpress(data[20:], size)
        im = Image.frombuffer('RGBA', (width, height), pixels, 'raw',
                              'BGRA' if fmt == 87 else 'RGBA', 0, 1).convert('RGB')
    im.thumbnail(limit)
    return im


def palette(im):
    """El color más vivo de IM, aclarado para que el frente brille."""
    from PIL import Image
    small = im.resize((96, 54)).quantize(8, method=Image.Quantize.MEDIANCUT)
    raw = small.getpalette()[:24]
    colors = [tuple(v / 255 for v in raw[i * 3:i * 3 + 3]) for _, i in small.getcolors()] or [DEFAULT_EMBER]

    def chroma(rgb):
        _, l, s = colorsys.rgb_to_hls(*rgb)
        return s * (1 - abs(2 * l - 1))
    h, l, s = colorsys.rgb_to_hls(*max(colors, key=chroma))
    ember = colorsys.hls_to_rgb(h, min(max(l, 0.62), 0.82), max(s, 0.55))
    return [round(v, 4) for v in ember]


def _save_png(path, arr):
    from PIL import Image
    tmp = path.with_name(f'{path.name}.{os.getpid()}.tmp.png')
    Image.fromarray(arr).save(tmp, compress_level=1)
    os.replace(tmp, path)


def _save_json(path, data):
    tmp = path.with_name(f'{path.name}.{os.getpid()}.tmp')
    tmp.write_text(json.dumps(data), encoding='utf-8')
    os.replace(tmp, path)


# ───────────────────────────── contagio ─────────────────────────────

def _value_noise(rng, w, h, scale):
    import numpy as np
    lat = rng.random((int(h / scale) + 3, int(w / scale) + 3))
    xs, ys = np.arange(w) / scale, np.arange(h) / scale
    ix, iy = xs.astype(int), ys.astype(int)
    fx, fy = xs - ix, ys - iy
    fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    top = lat[iy][:, ix] * (1 - fx) + lat[iy][:, ix + 1] * fx
    bot = lat[iy + 1][:, ix] * (1 - fx) + lat[iy + 1][:, ix + 1] * fx
    return top * (1 - fy)[:, None] + bot * fy[:, None]


def _blur(a, sigma):
    import numpy as np
    r = int(3 * sigma) + 1
    x = np.arange(-r, r + 1)
    k = np.exp(-x * x / (2.0 * sigma * sigma))
    k /= k.sum()
    a = np.pad(a, r, mode='edge')
    a = sum(k[i] * a[:, i:i + a.shape[1] - 2 * r] for i in range(2 * r + 1))
    return sum(k[i] * a[i:i + a.shape[0] - 2 * r, :] for i in range(2 * r + 1))


def _rgb16(v, extra=None):
    """Campo 0..1 en 16 bits: G alto, B bajo; R queda libre. Sin alfa."""
    import numpy as np
    q = np.clip(v * 65535.0 + 0.5, 0, 65535).astype(np.uint16)
    rgb = np.zeros(v.shape + (3,), np.uint8)
    if extra is not None:
        rgb[..., 0] = extra
    rgb[..., 1] = q >> 8
    rgb[..., 2] = q & 255
    return rgb


_STEPS = [(-1, 0, 1.0), (1, 0, 1.0), (0, -1, 1.0), (0, 1, 1.0),
          (-1, -1, 1.4142), (1, -1, 1.4142), (-1, 1, 1.4142), (1, 1, 1.4142)]


def _arrival(cost, seeds, w, h):
    arrival = [float('inf')] * (w * h)
    heap = []
    for i, t0 in seeds:
        arrival[i] = t0
        heap.append((t0, i))
    heapq.heapify(heap)
    while heap:
        t, i = heapq.heappop(heap)
        if t != arrival[i]:
            continue
        x, y = i % w, i // w
        ci = cost[i]
        for dx, dy, d in _STEPS:
            nx, ny = x + dx, y + dy
            if 0 <= nx < w and 0 <= ny < h:
                j = ny * w + nx
                cand = t + (ci + cost[j]) * 0.5 * d
                if cand < arrival[j]:
                    arrival[j] = cand
                    heapq.heappush(heap, (cand, j))
    return arrival


def _ranked(values, shape):
    """Rango 0..1: el ÁREA cubierta crece a ritmo constante."""
    import numpy as np
    a = np.asarray(values, np.float64).ravel()
    rank = np.empty(a.size)
    rank[np.argsort(a, kind='stable')] = np.arange(a.size)
    return (rank / max(a.size - 1, 1)).reshape(shape)


def contagion_map(seed):
    import numpy as np
    w, h = GW, GH
    rng = np.random.default_rng(seed)
    n = (0.52 * _value_noise(rng, w, h, rng.uniform(18, 65))
         + 0.30 * _value_noise(rng, w, h, rng.uniform(7, 20))
         + 0.18 * _value_noise(rng, w, h, rng.uniform(2, 6)))
    cost = 0.12 + np.exp(rng.uniform(5, 9) * (n - 0.5)) + rng.uniform(0.15, 0.65) * rng.random((h, w))
    seeds = []
    for _ in range(int(rng.integers(6, 13))):
        x, y = int(rng.uniform(0.06, 0.94) * w), int(rng.uniform(0.08, 0.92) * h)
        seeds.append((y * w + x, float(rng.uniform(0, (w * h) ** 0.5 * 0.12))))
    return _ranked(_arrival(cost.ravel().tolist(), seeds, w, h), (h, w))


def pool_paths(k):
    return POOL_DIR / f'spread-{k}.png', POOL_DIR / f'spread-{k}-liso.png'


def write_contagion(k):
    """Mapa celda a celda (R alto, G bajo) y su gemelo suave (G alto, B bajo)."""
    import numpy as np
    POOL_DIR.mkdir(parents=True, exist_ok=True)
    field, smooth = pool_paths(k)
    a = contagion_map(random.randrange(1 << 30))
    q = (a * 65535 + 0.5).astype(np.uint16)
    rgb = np.zeros(a.shape + (3,), np.uint8)
    rgb[..., 0] = q >> 8
    rgb[..., 1] = q & 255
    _save_png(smooth, _rgb16(_blur(a, 2.5)))
    _save_png(field, rgb)

# ───────────────────────────── paleta por fondo ─────────────────────────────

def source_key(src):
    st = os.stat(src)
    return hashlib.sha1(f'{os.path.realpath(src)}|{st.st_size}|{st.st_mtime_ns}'.encode()).hexdigest()[:20]


def palette_path(key):
    return PALETTE_DIR / f'{key}.json'


def process(src):
    """Guarda la paleta de SRC (color del frente). Se salta lo ya hecho."""
    path = palette_path(source_key(src))
    if path.is_file():
        return
    PALETTE_DIR.mkdir(parents=True, exist_ok=True)
    ember = palette(load_rgb(src))
    _save_json(path, {'src': str(src), 'ember': ember})


def choose(src):
    """(plan, k): el plan que lee el visor y el mapa del grupo usado, o (None, None)."""
    ember = DEFAULT_EMBER
    if src:
        try:
            ember = json.loads(palette_path(source_key(src)).read_text(encoding='utf-8')).get('ember', ember)
        except (OSError, ValueError):
            pass
    ready = [k for k in range(POOL) if all(path.is_file() for path in pool_paths(k))]
    if not ready:
        return None, None
    k = random.choice(ready)
    field, smooth = pool_paths(k)
    return dict(kind='contagio', field=str(field), line=str(smooth), ember=ember), k


class Service:
    """El proceso «serve» y su cola, del lado de run.py: lo urgente (el fondo
    bajo el cursor) primero, y las renovaciones con retraso, porque el visor
    puede estar leyendo ese mismo par de mapas."""

    def __init__(self):
        import collections
        import subprocess
        import threading
        flags = 0x00004000 | 0x08000000      # BELOW_NORMAL_PRIORITY_CLASS | CREATE_NO_WINDOW
        here = Path(__file__).resolve()
        self.process = subprocess.Popen(
            [sys.executable, '-B', str(here), 'serve'], cwd=here.parent,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf-8',
            creationflags=flags)
        self.tasks = collections.deque()
        self.later = []
        self.closed = False
        self.cond = threading.Condition()
        threading.Thread(target=self._feed, daemon=True, name='wallfx').start()

    def put(self, task, urgent=False, delay=0.0):
        task = str(task)
        with self.cond:
            if delay:
                self.later.append((time.monotonic() + delay, task))
            else:
                if task in self.tasks:
                    self.tasks.remove(task)
                (self.tasks.appendleft if urgent else self.tasks.append)(task)
            self.cond.notify()

    def _next(self):
        with self.cond:
            while not self.closed:
                now = time.monotonic()
                for entry in [e for e in self.later if e[0] <= now]:
                    self.later.remove(entry)
                    self.tasks.append(entry[1])
                if self.tasks:
                    return self.tasks.popleft()
                self.cond.wait(min((e[0] - now for e in self.later), default=None))
            return None

    def _feed(self):
        while (task := self._next()) is not None:
            try:
                self.process.stdin.write(task + '\n')
                self.process.stdin.flush()
                if not self.process.stdout.readline():
                    return
            except (OSError, ValueError):
                return

    def close(self):
        with self.cond:
            self.closed = True
            self.cond.notify()
        try:
            self.process.kill()
        except OSError:
            pass


def run_task(task):
    if task == 'pool':
        for k in range(POOL):
            if not all(path.is_file() for path in pool_paths(k)):
                write_contagion(k)
    elif task.startswith('renew '):
        write_contagion(int(task.split()[1]) % POOL)
    elif task:
        process(Path(task))


def main(argv):
    """serve: lee de stdin una tarea por línea y responde «ok» al terminarla.
    Las tareas son «pool», «renew K» o la ruta de una imagen o fotograma .ikf."""
    if argv[:1] != ['serve']:
        print(main.__doc__, file=sys.stderr)
        return 2
    sys.stdin.reconfigure(encoding='utf-8')
    sys.stdout.reconfigure(encoding='utf-8')
    for line in sys.stdin:
        task = line.strip()
        try:
            run_task(task)
        except Exception as error:   # un fondo roto no para el resto
            log(f'{task}: {error}')
        print('ok', flush=True)
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))
