//! Win32 pieces of run.py, signals.py and engine_control.py: named events,
//! child processes with an inheritable parent handle, window enumeration.
use std::{
    ffi::OsStr,
    io,
    os::windows::{ffi::OsStrExt, io::AsRawHandle, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, DuplicateHandle, BOOL, DUPLICATE_SAME_ACCESS, HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0},
    Graphics::{
        Dwm::DwmGetWindowAttribute,
        Gdi::{GetDC, GetDeviceCaps, MonitorFromWindow, ReleaseDC},
    },
    System::{
        DataExchange::COPYDATASTRUCT,
        Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
        Threading::{
            CreateEventW, GetCurrentProcess, OpenProcess, SetEvent, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        },
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetClientRect, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_CLOSE, WM_COPYDATA,
    },
};

pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

pub fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// `signals.Event`: `Local\IkaWallpaper-<folder>-<suffix>`, shared with the
/// viewer (src/bridge_signal.rs) and the producers.
pub struct Event {
    pub name: String,
    handle: HANDLE,
}

unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    pub fn new(folder: &Path, suffix: &str, manual: bool) -> io::Result<Self> {
        let folder_name = folder.file_name().unwrap_or_default().to_string_lossy();
        let name = format!("Local\\IkaWallpaper-{folder_name}-{suffix}");
        let handle = unsafe { CreateEventW(std::ptr::null(), manual as BOOL, 0, wide(&name).as_ptr()) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { name, handle })
    }

    pub fn set(&self) {
        unsafe { SetEvent(self.handle) };
    }

    /// True when signaled within SECONDS.
    pub fn wait(&self, seconds: f64) -> bool {
        unsafe { WaitForSingleObject(self.handle, (seconds * 1000.0).round() as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

/// An owned process handle (SYNCHRONIZE) for waiting on a producer.
pub struct ProcessHandle(HANDLE);

unsafe impl Send for ProcessHandle {}
unsafe impl Sync for ProcessHandle {}

impl ProcessHandle {
    pub fn open(pid: u32) -> io::Result<Self> {
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(handle)) }
    }

    pub fn wait(&self, timeout: Duration) -> bool {
        unsafe { WaitForSingleObject(self.0, timeout.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// An inheritable duplicate of this process's handle, passed to host.exe as
/// `IKA_WE_BRIDGE_PARENT`: the host exits with the bridge even if the bridge
/// dies before the host starts.
pub struct InheritableSelf(pub HANDLE);

impl InheritableSelf {
    pub fn new() -> io::Result<Self> {
        let mut out: HANDLE = std::ptr::null_mut();
        let current = unsafe { GetCurrentProcess() };
        // SYNCHRONIZE (0x100000), inheritable.
        let ok = unsafe { DuplicateHandle(current, current, current, &mut out, 0x0010_0000, 1, 0) };
        if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(Self(out)) }
    }
}

impl Drop for InheritableSelf {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[allow(dead_code)]
const _: u32 = DUPLICATE_SAME_ACCESS;

/// `Popen(..., creationflags=CREATE_NO_WINDOW)`.
pub fn hidden(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null());
    command
}

pub fn alive(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}

/// run.py `stop`: post WM_CLOSE to the child's windows when asked, then terminate.
pub fn stop(child: &mut Child, close_window: bool) {
    if !alive(child) {
        return;
    }
    if close_window {
        for hwnd in windows_on_display(&[child.id()]) {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
        if wait_child(child, Duration::from_secs(2)) {
            return;
        }
    }
    let _ = child.kill();
    wait_child(child, Duration::from_secs(3));
}

pub fn wait_child(child: &mut Child, timeout: Duration) -> bool {
    let handle = child.as_raw_handle() as HANDLE;
    if unsafe { WaitForSingleObject(handle, timeout.as_millis() as u32) } == WAIT_OBJECT_0 {
        let _ = child.wait();
        true
    } else {
        false
    }
}

struct EnumState<'a> {
    pids: &'a [u32],
    out: Vec<HWND>,
}

unsafe extern "system" fn visible_cb(hwnd: HWND, data: LPARAM) -> BOOL {
    let state = unsafe { &mut *(data as *mut EnumState) };
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
    if state.pids.contains(&owner) && unsafe { IsWindowVisible(hwnd) } != 0 && !unsafe { MonitorFromWindow(hwnd, 0) }.is_null() {
        let mut cloaked = 0u32;
        // DWMWA_CLOAKED
        let ok = unsafe { DwmGetWindowAttribute(hwnd, 14, (&mut cloaked as *mut u32).cast(), 4) };
        if ok == 0 && cloaked != 0 {
            return 1;
        }
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(hwnd, &mut rect) };
        if rect.right != 0 && rect.bottom != 0 {
            state.out.push(hwnd);
        }
    }
    1
}

/// Visible, uncloaked windows with a client area owned by PIDS.
pub fn windows_on_display(pids: &[u32]) -> Vec<HWND> {
    let mut state = EnumState { pids, out: Vec::new() };
    unsafe { EnumWindows(Some(visible_cb), &mut state as *mut EnumState as LPARAM) };
    state.out
}

/// A process this bridge did not start (the window it adopted): exit code
/// and closing by WM_CLOSE.
pub struct ProcessWatch(HANDLE);

unsafe impl Send for ProcessWatch {}
unsafe impl Sync for ProcessWatch {}

impl ProcessWatch {
    pub fn open(pid: u32) -> io::Result<Self> {
        use windows_sys::Win32::System::Threading::{PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, pid) };
        if handle.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(handle)) }
    }

    pub fn exit_code(&self) -> Option<i32> {
        use windows_sys::Win32::System::Threading::GetExitCodeProcess;
        if unsafe { WaitForSingleObject(self.0, 0) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(self.0, &mut code) };
        Some(code as i32)
    }

    pub fn close_window(&self, pid: u32) {
        use windows_sys::Win32::System::Threading::TerminateProcess;
        if self.exit_code().is_some() {
            return;
        }
        for hwnd in windows_on_display(&[pid]) {
            unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
        }
        if unsafe { WaitForSingleObject(self.0, 2000) } != WAIT_OBJECT_0 {
            unsafe { TerminateProcess(self.0, 1) };
            unsafe { WaitForSingleObject(self.0, 3000) };
        }
    }
}

impl Drop for ProcessWatch {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn quote_arg(arg: &OsStr, out: &mut Vec<u16>) {
    let text: Vec<u16> = arg.encode_wide().collect();
    let needs = text.is_empty() || text.iter().any(|&c| c == b' ' as u16 || c == 9 || c == b'"' as u16);
    if !needs {
        out.extend(text);
        return;
    }
    out.push(b'"' as u16);
    let mut backslashes = 0;
    for c in text {
        if c == 92u16 {
            backslashes += 1;
        } else {
            if c == b'"' as u16 {
                out.extend(std::iter::repeat_n(92u16, backslashes * 2 + 1));
            } else {
                out.extend(std::iter::repeat_n(92u16, backslashes));
            }
            backslashes = 0;
            out.push(c);
        }
    }
    out.extend(std::iter::repeat_n(92u16, backslashes * 2));
    out.push(b'"' as u16);
}

/// Starts EXE with PARENT as its parent process (Task Manager groups it under
/// that app). It gets this process's environment plus ENV, no console window.
pub fn spawn_with_parent(exe: &Path, args: &[std::ffi::OsString], env: &[(&str, String)], parent: u32) -> io::Result<()> {
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, InitializeProcThreadAttributeList, UpdateProcThreadAttribute,
        CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_CREATE_PROCESS,
        PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PARENT_PROCESS, STARTUPINFOEXW,
    };
    let parent_handle = unsafe { OpenProcess(PROCESS_CREATE_PROCESS, 0, parent) };
    if parent_handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let result = (|| {
        let mut size = 0usize;
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
        let mut buffer = vec![0u8; size];
        let list = buffer.as_mut_ptr() as LPPROC_THREAD_ATTRIBUTE_LIST;
        if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut handle = parent_handle;
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_PARENT_PROCESS as usize,
                (&mut handle as *mut HANDLE).cast(),
                std::mem::size_of::<HANDLE>(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            unsafe { DeleteProcThreadAttributeList(list) };
            return Err(error);
        }
        let mut command: Vec<u16> = Vec::new();
        quote_arg(exe.as_os_str(), &mut command);
        for arg in args {
            command.push(b' ' as u16);
            quote_arg(arg, &mut command);
        }
        command.push(0);
        let mut block: Vec<u16> = Vec::new();
        let mut vars: Vec<(std::ffi::OsString, std::ffi::OsString)> =
            std::env::vars_os().filter(|(k, _)| !env.iter().any(|(n, _)| OsStr::new(n).eq_ignore_ascii_case(k))).collect();
        vars.extend(env.iter().map(|(k, v)| (k.into(), v.into())));
        for (k, v) in vars {
            block.extend(k.encode_wide());
            block.push(b'=' as u16);
            block.extend(v.encode_wide());
            block.push(0);
        }
        block.push(0);
        let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = list;
        let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let cwd = std::env::current_dir().map(|d| wide(d.as_os_str())).unwrap_or_else(|_| vec![0]);
        let created = unsafe {
            CreateProcessW(
                std::ptr::null(),
                command.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
                block.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        let error = io::Error::last_os_error();
        unsafe { DeleteProcThreadAttributeList(list) };
        if created == 0 {
            return Err(error);
        }
        unsafe {
            CloseHandle(info.hThread);
            CloseHandle(info.hProcess);
        }
        Ok(())
    })();
    unsafe { CloseHandle(parent_handle) };
    result
}

/// Lowers this thread's CPU and disk I/O priority (THREAD_MODE_BACKGROUND_BEGIN).
pub fn background_thread() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}

/// A GUI-subsystem exe has no console: reuse the one it was started from, so
/// the cargo progress bar and messages still show when run from a terminal.
pub fn attach_parent_console() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

/// (width, height, refresh) of the primary desktop, `startup_cache.primary_display`.
pub fn primary_display() -> (i32, i32, i32) {
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return (0, 0, 0);
        }
        // DESKTOPHORZRES, DESKTOPVERTRES, VREFRESH
        let out = (GetDeviceCaps(dc, 118), GetDeviceCaps(dc, 117), GetDeviceCaps(dc, 116));
        ReleaseDC(std::ptr::null_mut(), dc);
        out
    }
}

fn children(parent: u32) -> Vec<u32> {
    let mut found = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap as isize == -1 {
            return found;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            if entry.th32ParentProcessID == parent {
                found.push(entry.th32ProcessID);
            }
            ok = Process32NextW(snap, &mut entry);
        }
        CloseHandle(snap);
    }
    found
}

struct ClassSearch {
    pids: Vec<u32>,
    class: Vec<u16>,
    found: HWND,
}

unsafe extern "system" fn class_cb(hwnd: HWND, data: LPARAM) -> BOOL {
    let state = unsafe { &mut *(data as *mut ClassSearch) };
    let mut owner = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut owner) };
    if state.pids.contains(&owner) {
        let mut name = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), 64) } as usize;
        if len > 0 && name[..len] == state.class[..state.class.len() - 1] {
            state.found = hwnd;
            return 0;
        }
    }
    1
}

const ENGINE_MAGIC: &[u8] = b"\x99u\x97'Nd\x8b\xc5;~B=\x02ak\x90";

/// engine_control.apply_properties: WM_COPYDATA 1008 to the isolated engine's
/// `WPEEventWindowSC`. True if the engine took the message.
pub fn apply_properties(host_pid: u32, properties: &serde_json::Value) -> bool {
    let engines = children(host_pid);
    if engines.is_empty() {
        return false;
    }
    let mut search = ClassSearch { pids: engines, class: wide("WPEEventWindowSC"), found: std::ptr::null_mut() };
    unsafe { EnumWindows(Some(class_cb), &mut search as *mut ClassSearch as LPARAM) };
    if search.found.is_null() {
        return false;
    }
    let inner = serde_json::json!({
        "location": "",
        "monitor": -1,
        "properties": py_json(properties),
    });
    let mut body = ENGINE_MAGIC.to_vec();
    body.extend_from_slice(py_json(&inner).as_bytes());
    let packet = COPYDATASTRUCT { dwData: 1008, cbData: body.len() as u32, lpData: body.as_mut_ptr().cast() };
    let mut result = 0usize;
    let sent = unsafe {
        SendMessageTimeoutW(search.found, WM_COPYDATA, 0, &packet as *const COPYDATASTRUCT as LPARAM, SMTO_ABORTIFHUNG, 1000, &mut result)
    };
    sent != 0
}

/// `json.dumps` with Python's default separators (", " and ": ") and ASCII escapes.
pub fn py_json(value: &serde_json::Value) -> String {
    let mut out = String::new();
    write_py_json(value, &mut out);
    out
}

fn write_py_json(value: &serde_json::Value, out: &mut String) {
    use serde_json::Value;
    match value {
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_py_str(k, out);
                out.push_str(": ");
                write_py_json(v, out);
            }
            out.push('}');
        }
        Value::Array(list) => {
            out.push('[');
            for (i, v) in list.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                write_py_json(v, out);
            }
            out.push(']');
        }
        Value::String(s) => write_py_str(s, out),
        Value::Number(n) => {
            if let Some(f) = n.as_f64().filter(|_| n.is_f64()) {
                out.push_str(&py_float(f));
            } else {
                out.push_str(&n.to_string());
            }
        }
        other => out.push_str(&other.to_string()),
    }
}

/// Python float repr for JSON (1.0, 0.5, 1e-05...).
pub fn py_float(f: f64) -> String {
    if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e16 {
        format!("{f:.1}")
    } else {
        let s = format!("{f}");
        if f.abs() >= 1e16 || (f != 0.0 && f.abs() < 1e-4) {
            let e = format!("{f:e}");
            // Rust: 1e-5 -> "1e-5"; Python: "1e-05".
            if let Some((mant, exp)) = e.split_once('e') {
                let (sign, digits) = exp.strip_prefix('-').map_or(("+", exp), |d| ("-", d));
                let mant = if mant.contains('.') { mant.to_string() } else { mant.to_string() };
                return format!("{mant}e{sign}{digits:0>2}");
            }
        }
        s
    }
}

fn write_py_str(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in c.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Waits (polling every 40 ms or on WAKE) until CHECK returns a value, failing
/// when the producer or the viewer exits or after TIMEOUT. run.py `wait_for`.
pub fn wait_for<T>(
    mut check: impl FnMut() -> Option<T>,
    host: &mut Child,
    viewer: Option<&crate::Viewer>,
    timeout: Duration,
    wake: Option<&Event>,
    cancel: Option<&crate::Cancel>,
) -> Result<T, crate::BridgeError> {
    let limit = Instant::now() + timeout;
    while Instant::now() < limit {
        if cancel.is_some_and(|c| c.is_set()) {
            return Err(crate::BridgeError::Cancelled);
        }
        if let Ok(Some(status)) = host.try_wait() {
            return Err(crate::BridgeError::msg(format!("El motor aislado salió con código {}", status.code().unwrap_or(-1))));
        }
        if let Some(viewer) = viewer
            && let Some(code) = viewer.exit_code()
        {
            return Err(crate::BridgeError::msg(format!("La ventana wgpu salió con código {code}")));
        }
        if let Some(value) = check() {
            return Ok(value);
        }
        match wake {
            Some(event) => {
                event.wait(0.04);
            }
            None => std::thread::sleep(Duration::from_millis(40)),
        }
    }
    Err(crate::BridgeError::msg("No llegaron cuadros oficiales; revisa el registro del puente"))
}

pub fn private_working_set_bytes() -> Option<usize> {
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2};
    let mut counters: PROCESS_MEMORY_COUNTERS_EX2 = unsafe { std::mem::zeroed() };
    counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX2).cast(),
            counters.cb,
        )
    };
    (ok != 0).then_some(counters.PrivateWorkingSetSize)
}

pub fn trim_working_set(heap_hook: Option<fn()>) {
    use windows_sys::Win32::System::{
        Memory::{GetProcessHeap, HeapCompact},
        ProcessStatus::K32EmptyWorkingSet,
    };
    if let Some(hook) = heap_hook {
        hook();
    }
    unsafe {
        let heap = GetProcessHeap();
        if !heap.is_null() {
            HeapCompact(heap, 0);
        }
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn py_json_matches_python_dumps() {
        // json.dumps({'a': 1, 'b': [True, None, 'x'], 'c': 0.5, 'd': 2.0, 'é': 'ñ'})
        let v = json!({"a": 1, "b": [true, null, "x"], "c": 0.5, "d": 2.0, "é": "ñ"});
        assert_eq!(py_json(&v), r#"{"a": 1, "b": [true, null, "x"], "c": 0.5, "d": 2.0, "\u00e9": "\u00f1"}"#);
    }
}
