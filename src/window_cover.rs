//! winit has no `Occluded` event on Win32, so Windows never tells the launcher
//! that other windows hide it (for example after Alt+Tab). Walk the windows
//! above it in z-order and subtract each opaque one from its visible area.
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::{
            ClientToScreen, CombineRgn, CreateRectRgnIndirect, DeleteObject, GetMonitorInfoW, HRGN,
            MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow, NULLREGION, RGN_DIFF,
        },
    },
    System::Threading::GetCurrentProcessId,
    UI::WindowsAndMessaging::{
        GW_HWNDPREV, GWL_EXSTYLE, GetClientRect, GetLayeredWindowAttributes, GetWindow,
        GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY, WS_EX_LAYERED, WS_EX_TRANSPARENT,
    },
};

struct Region(HRGN);

impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

fn region(rect: &RECT) -> Option<Region> {
    let handle = unsafe { CreateRectRgnIndirect(rect) };
    (!handle.0.is_null()).then_some(Region(handle))
}

/// True when windows above `hwnd` hide all of its client area on its monitor.
/// Any doubt (an API failure, a see-through window) counts as visible.
pub fn covered(hwnd: HWND) -> bool {
    unsafe {
        let mut client = RECT::default();
        let mut origin = POINT::default();
        if GetClientRect(hwnd, &mut client).is_err() || !ClientToScreen(hwnd, &mut origin).as_bool() {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if monitor.0.is_null() || !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return false;
        }
        let screen = info.rcMonitor;
        let area = RECT {
            left: origin.x.max(screen.left),
            top: origin.y.max(screen.top),
            right: (origin.x + client.right).min(screen.right),
            bottom: (origin.y + client.bottom).min(screen.bottom),
        };
        if area.right <= area.left || area.bottom <= area.top {
            return false;
        }
        let Some(visible) = region(&area) else { return false };
        let own = GetCurrentProcessId();
        let mut next = hwnd;
        // The bound only guards against a z-order that changes during the walk.
        for _ in 0..4096 {
            let Ok(above) = GetWindow(next, GW_HWNDPREV) else { return false };
            next = above;
            let Some(rect) = opaque_rect(above, own) else { continue };
            let Some(cover) = region(&rect) else { return false };
            if CombineRgn(Some(visible.0), Some(visible.0), Some(cover.0), RGN_DIFF) == NULLREGION {
                return true;
            }
        }
        false
    }
}

/// Screen bounds of a window that hides what is below it, if it does.
unsafe fn opaque_rect(hwnd: HWND, own: u32) -> Option<RECT> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid as *mut u32));
        if pid == own {
            return None;
        }
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_EX_TRANSPARENT.0 != 0 {
            return None;
        }
        if style & WS_EX_LAYERED.0 != 0 {
            // Per-pixel alpha windows (UpdateLayeredWindow) fail this call
            // and may be see-through overlays, so they do not cover.
            let (mut alpha, mut flags) = (0u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
            if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha as *mut u8), Some(&mut flags as *mut _))
                .is_err()
                || flags.0 & LWA_COLORKEY.0 != 0
                || (flags.0 & LWA_ALPHA.0 != 0 && alpha < 255)
            {
                return None;
            }
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4).is_ok()
            && cloaked != 0
        {
            return None;
        }
        // Extended frame bounds leave out the invisible resize borders.
        let mut rect = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&mut rect as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
            && GetWindowRect(hwnd, &mut rect).is_err()
        {
            return None;
        }
        Some(rect)
    }
}
