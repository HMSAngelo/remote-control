//! Built-in NVIDIA DLSS 3 / DLSS 4 (MFG) Composed Flip Enforcer & DWM MPO control.
//!
//! Modern NVIDIA DLSS Frame Generation (v310+ / DLSS 4 Multi-Frame Generation on
//! RTX 50 series) uses hardware flip metering / Independent Flip + Multiplane
//! Overlays (MPO) to send interpolated frames straight to display scanout,
//! bypassing DWM composition. Because WGC and DXGI Desktop Duplication read the
//! DWM compositor output, capture sees only base rendered frames unless DWM is
//! kept in **Composed Flip** mode.
//!
//! Like `ForceComposedFlip`, this module combines:
//! 1. One-click DWM MPO disable/restore (`HKLM\SOFTWARE\Microsoft\Windows\Dwm\OverlayTestMode = 5`).
//! 2. Runtime invisible `1x1` pixel topmost click-through layered overlay(s)
//!    (`WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`,
//!    `LWA_ALPHA = 1/255`, NOT `0` so DWM never optimizes it out, and NOT excluded
//!    from capture) anchored to the currently streamed monitor so DWM stays in
//!    Composed Flip whenever a borderless game is streamed.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicIsize, Ordering},
};

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{BeginPaint, EndPaint, FillRect, GetStockObject, BLACK_BRUSH, HBRUSH, PAINTSTRUCT},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, w},
};
use winreg::{RegKey, enums::*};

use crate::log;

static DLSS_FG_CAPTURE: AtomicBool = AtomicBool::new(false);
static MPO_CACHE_INIT: AtomicBool = AtomicBool::new(false);
static MPO_DISABLED_CACHE: AtomicBool = AtomicBool::new(false);

const TIMER_REASSERT_TOPMOST: usize = 1;
const REASSERT_INTERVAL_MS: u32 = 1500;
const WM_REPOSITION_OVERLAY: u32 = WM_APP + 10;

/// Enables or disables runtime DWM Composed Flip enforcement for DLSS 3/4 FG capture.
pub fn set_enabled(on: bool) {
    DLSS_FG_CAPTURE.store(on, Ordering::SeqCst);
}

/// Returns whether runtime DLSS 3/4 Frame Generation capture (Composed Flip) is enabled.
pub fn is_enabled() -> bool {
    DLSS_FG_CAPTURE.load(Ordering::SeqCst)
}

/// Returns `true` when Windows DWM Multiplane Overlays (MPO) are disabled via
/// `HKLM\SOFTWARE\Microsoft\Windows\Dwm\OverlayTestMode == 5`.
pub fn is_mpo_disabled() -> bool {
    let disabled = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows\Dwm")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("OverlayTestMode").ok())
        .is_some_and(|v| v == 5);
    MPO_DISABLED_CACHE.store(disabled, Ordering::Release);
    MPO_CACHE_INIT.store(true, Ordering::Release);
    disabled
}

/// Cached read of `is_mpo_disabled()` for high-frequency UI rendering (avoids per-frame registry I/O).
pub fn is_mpo_disabled_cached() -> bool {
    if !MPO_CACHE_INIT.load(Ordering::Acquire) {
        return is_mpo_disabled();
    }
    MPO_DISABLED_CACHE.load(Ordering::Acquire)
}

/// Forces a fresh registry read to update `is_mpo_disabled_cached()`.
pub fn refresh_mpo_cache() -> bool {
    is_mpo_disabled()
}

/// Disables or restores Windows DWM MPO (`HKLM\SOFTWARE\Microsoft\Windows\Dwm\OverlayTestMode`).
/// Requires Administrator / SYSTEM privileges; Windows applies the change on next reboot.
pub fn set_mpo_disabled(disable: bool) -> Result<String> {
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let (key, _) = hklm
        .create_subkey(r"SOFTWARE\Microsoft\Windows\Dwm")
        .context("open HKLM\\SOFTWARE\\Microsoft\\Windows\\Dwm")?;
    if disable {
        key.set_value("OverlayTestMode", &5u32)
            .context("write OverlayTestMode=5")?;
        Ok(crate::i18n::tr(
            "已禁用 DWM MPO（OverlayTestMode=5），重启电脑后 DLSS 3/4 帧生成捕获达到最佳效果",
            "Disabled DWM MPO (OverlayTestMode=5); reboot Windows for full DLSS 3/4 Frame Gen capture",
        )
        .into())
    } else {
        match key.delete_value("OverlayTestMode") {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("delete OverlayTestMode"),
        }
        Ok(crate::i18n::tr(
            "已恢复 Windows 默认 MPO 设置，重启电脑后生效",
            "Restored default Windows DWM MPO setting; takes effect after reboot",
        )
        .into())
    }
}

/// Number of 1x1 alpha=1/255 overlay windows to spawn on the active display:
/// - 1 when MPO is disabled (exact `ForceComposedFlip` strategy).
/// - 4 staggered pixels when MPO is still enabled (helps exceed hardware MPO plane limits
///   immediately even before a reboot).
pub(crate) fn overlay_count(mpo_disabled: bool) -> usize {
    if mpo_disabled { 1 } else { 4 }
}

struct SharedPos {
    left: i32,
    top: i32,
}

/// Active host-side Composed Flip anchor windows; cleanly destroyed on `Drop`.
pub struct ComposedFlipGuard {
    stop: Arc<AtomicBool>,
    primary_hwnd: Arc<AtomicIsize>,
    pos: Arc<Mutex<SharedPos>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ComposedFlipGuard {
    /// Spawns invisible 1x1 Composed-Flip anchor overlay(s) at `(left, top)` of the streamed monitor.
    pub fn start(left: i32, top: i32) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let primary_hwnd = Arc::new(AtomicIsize::new(0));
        let pos = Arc::new(Mutex::new(SharedPos { left, top }));
        let stop_bg = stop.clone();
        let hwnd_bg = primary_hwnd.clone();
        let pos_bg = pos.clone();
        let count = overlay_count(is_mpo_disabled());

        let thread = std::thread::Builder::new()
            .name("composed-flip".into())
            .spawn(move || {
                if let Err(e) = run_overlay_loop(count, stop_bg, hwnd_bg, pos_bg) {
                    log!("composed-flip: {e:#}");
                }
            })
            .ok();

        Self { stop, primary_hwnd, pos, thread }
    }

    /// Moves the Composed-Flip anchor(s) onto a newly selected monitor's top-left corner.
    pub fn move_to(&self, left: i32, top: i32) {
        let changed = {
            let mut p = self.pos.lock().unwrap();
            if p.left == left && p.top == top {
                false
            } else {
                p.left = left;
                p.top = top;
                true
            }
        };
        if changed {
            let h = self.primary_hwnd.load(Ordering::Acquire);
            if h != 0 {
                unsafe {
                    let _ = PostMessageW(Some(HWND(h as *mut _)), WM_REPOSITION_OVERLAY, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}

impl Drop for ComposedFlipGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let h = self.primary_hwnd.load(Ordering::SeqCst);
        if h != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

thread_local! {
    static OVERLAY_HWNDS: std::cell::RefCell<Vec<HWND>> = const { std::cell::RefCell::new(Vec::new()) };
    static OVERLAY_POS: std::cell::RefCell<Option<Arc<Mutex<SharedPos>>>> = const { std::cell::RefCell::new(None) };
}

fn reposition_all() {
    let Some((left, top)) = OVERLAY_POS.with(|p| {
        p.borrow().as_ref().map(|arc| {
            let g = arc.lock().unwrap();
            (g.left, g.top)
        })
    }) else {
        return;
    };
    OVERLAY_HWNDS.with(|list| {
        for (i, &hwnd) in list.borrow().iter().enumerate() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    left + i as i32,
                    top,
                    1,
                    1,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    });
}

unsafe extern "system" fn overlay_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                if !hdc.is_invalid() {
                    let brush = HBRUSH(GetStockObject(BLACK_BRUSH).0);
                    let _ = FillRect(hdc, &ps.rcPaint, brush);
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_TIMER if wp.0 == TIMER_REASSERT_TOPMOST => {
                reposition_all();
                LRESULT(0)
            }
            WM_REPOSITION_OVERLAY => {
                reposition_all();
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = KillTimer(Some(hwnd), TIMER_REASSERT_TOPMOST);
                let all: Vec<HWND> = OVERLAY_HWNDS.with(|list| std::mem::take(&mut *list.borrow_mut()));
                for h in all {
                    let _ = DestroyWindow(h);
                }
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn run_overlay_loop(
    count: usize,
    stop: Arc<AtomicBool>,
    primary_hwnd: Arc<AtomicIsize>,
    pos: Arc<Mutex<SharedPos>>,
) -> windows::core::Result<()> {
    // Attach to the active input desktop when hosted from Windows Service mode.
    let _ = crate::desktop::follow();
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let class = w!("remote-control-composed-flip");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wndproc),
            hInstance: inst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let (left, top) = {
            let g = pos.lock().unwrap();
            (g.left, g.top)
        };
        let ex = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let mut hwnds = Vec::with_capacity(count);
        for i in 0..count {
            let h = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(""),
                WS_POPUP,
                left + i as i32,
                top,
                1,
                1,
                None,
                None,
                Some(inst.into()),
                None,
            )?;
            // Alpha = 1/255: visually imperceptible, non-zero so DWM must composite every frame.
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 1, LWA_ALPHA);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            hwnds.push(h);
        }

        let Some(&first) = hwnds.first() else {
            return Ok(());
        };
        OVERLAY_POS.with(|slot| *slot.borrow_mut() = Some(pos));
        OVERLAY_HWNDS.with(|list| *list.borrow_mut() = hwnds);
        primary_hwnd.store(first.0 as isize, Ordering::SeqCst);
        log!(
            "composed-flip: active ({count}x 1px alpha=1 overlay at ({left},{top}), mpo_disabled={})",
            is_mpo_disabled()
        );
        if stop.load(Ordering::SeqCst) {
            let _ = PostMessageW(Some(first), WM_CLOSE, WPARAM(0), LPARAM(0));
        } else {
            let _ = SetTimer(Some(first), TIMER_REASSERT_TOPMOST, REASSERT_INTERVAL_MS, None);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        primary_hwnd.store(0, Ordering::Release);
        OVERLAY_HWNDS.with(|list| list.borrow_mut().clear());
        OVERLAY_POS.with(|slot| *slot.borrow_mut() = None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_count_adapts_to_mpo_state() {
        assert_eq!(overlay_count(true), 1);
        assert_eq!(overlay_count(false), 4);
    }

    #[test]
    fn enabled_flag_toggles_cleanly() {
        let prev = is_enabled();
        set_enabled(true);
        assert!(is_enabled());
        set_enabled(false);
        assert!(!is_enabled());
        set_enabled(prev);
    }

    #[test]
    fn guard_starts_moves_and_drops_cleanly() {
        let guard = ComposedFlipGuard::start(0, 0);
        std::thread::sleep(std::time::Duration::from_millis(60));
        guard.move_to(16, 16);
        std::thread::sleep(std::time::Duration::from_millis(40));
        drop(guard);
    }
}
