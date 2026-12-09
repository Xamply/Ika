"""Cambios de propiedades en vivo para el Wallpaper Engine aislado.

Wallpaper Engine aplica las propiedades de un fondo sin recargarlo: los fondos
web las reciben por applyUserProperties y las escenas las cambian sobre la
marcha. Su `wallpaper64.exe -control applyProperties` lo hace enviando un
WM_COPYDATA a la ventana WPEEventWindow, pero esa es la del Wallpaper Engine de
Steam. El motor aislado del launcher (modo salvapantallas) tiene la suya,
WPEEventWindowSC, así que el mensaje se envía directamente a ella.

El formato (código 1008, un prefijo de 16 bytes y un JSON) no está documentado:
sale de capturar lo que envía `-control applyProperties` en la versión 2.8.42.
Si no se encuentra la ventana o el envío falla, run.py recarga el fondo como
antes.
"""
import ctypes as c
from ctypes import wintypes as w
import json

MAGIC = b"\x99u\x97'Nd\x8b\xc5;~B=\x02ak\x90"
WM_COPYDATA = 0x4A
APPLY_PROPERTIES = 1008
EVENT_CLASS = 'WPEEventWindowSC'

_user = c.WinDLL('user32', use_last_error=True)
_kernel = c.WinDLL('kernel32', use_last_error=True)
_ENUM = c.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
_user.EnumWindows.argtypes = [_ENUM, w.LPARAM]
_user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
_user.GetClassNameW.argtypes = [w.HWND, w.LPWSTR, c.c_int]
_user.SendMessageTimeoutW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT,
                                      c.POINTER(c.c_size_t)]
_user.SendMessageTimeoutW.restype = c.c_size_t
_kernel.CreateToolhelp32Snapshot.restype = w.HANDLE
_kernel.CreateToolhelp32Snapshot.argtypes = [w.DWORD, w.DWORD]


class _COPYDATA(c.Structure):
    _fields_ = [('dwData', c.c_size_t), ('cbData', w.DWORD), ('lpData', c.c_void_p)]


class _ENTRY(c.Structure):
    _fields_ = [('dwSize', w.DWORD), ('cntUsage', w.DWORD), ('th32ProcessID', w.DWORD),
                ('th32DefaultHeapID', c.c_size_t), ('th32ModuleID', w.DWORD), ('cntThreads', w.DWORD),
                ('th32ParentProcessID', w.DWORD), ('pcPriClassBase', c.c_long), ('dwFlags', w.DWORD),
                ('szExeFile', w.WCHAR * 260)]


def _children(parent):
    snap = _kernel.CreateToolhelp32Snapshot(0x2, 0)          # TH32CS_SNAPPROCESS
    if not snap or snap == w.HANDLE(-1).value:
        return set()
    found = set()
    try:
        entry = _ENTRY(dwSize=c.sizeof(_ENTRY))
        ok = _kernel.Process32FirstW(snap, c.byref(entry))
        while ok:
            if entry.th32ParentProcessID == parent:
                found.add(entry.th32ProcessID)
            ok = _kernel.Process32NextW(snap, c.byref(entry))
    finally:
        _kernel.CloseHandle(snap)
    return found


def event_window(host_pid):
    """La ventana de eventos del motor que lanzó host.exe con ese PID, o None."""
    engines = _children(host_pid)
    if not engines:
        return None
    found = []
    name = c.create_unicode_buffer(64)

    @_ENUM
    def visit(hwnd, _):
        pid = w.DWORD()
        _user.GetWindowThreadProcessId(hwnd, c.byref(pid))
        if pid.value in engines and _user.GetClassNameW(hwnd, name, 64) and name.value == EVENT_CLASS:
            found.append(hwnd)
            return False
        return True
    _user.EnumWindows(visit, 0)
    return found[0] if found else None


def apply_properties(host_pid, properties):
    """Envía PROPERTIES al fondo en marcha. True si el motor recibió el mensaje."""
    hwnd = event_window(host_pid)
    if not hwnd:
        return False
    body = MAGIC + json.dumps({'location': '', 'monitor': -1,
                               'properties': json.dumps(properties)}).encode('utf-8')
    data = c.create_string_buffer(body, len(body))
    packet = _COPYDATA(APPLY_PROPERTIES, len(body), c.cast(data, c.c_void_p))
    result = c.c_size_t()
    # SMTO_ABORTIFHUNG: un motor colgado no debe bloquear el bucle de run.py.
    return bool(_user.SendMessageTimeoutW(hwnd, WM_COPYDATA, 0, c.addressof(packet), 0x2, 1000,
                                          c.byref(result)))
