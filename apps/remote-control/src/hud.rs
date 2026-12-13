//! Real-time click-through floating Performance HUD overlay for the Windows viewer.
//!
//! Renders a compact semi-transparent rounded card in the top-left corner of
//! the session picture showing FPS, stream resolution/codec, route/RTT, bitrate,
//! end-to-end latency breakdown, skipped frames, and packet loss. Uses a
//! `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW`
//! window owned by the session window so it never steals focus, passes all mouse
//! clicks straight through to games, stays above the DXGI swap chain, and tracks
//! moves, resizes, fullscreen transitions, and minimization automatically.

use std::{
    cell::RefCell,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{HSTRING, w},
};

use crate::{
    gdi::{self, Canvas, coverage, rect, rgb},
    i18n::tr,
    log,
    toolbar::Tone,
    window,
};

const WM_APP_HUD_UPDATE: u32 = WM_APP + 10;
const WM_APP_HUD_FOLLOW: u32 = WM_APP + 11;

#[derive(Clone, Debug, Default)]
pub struct HudMetrics {
    pub tone: Tone,
    pub fps: u64,
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub path_label: String,
    pub rtt_ms: f64,
    pub mbps: f64,
    pub total_ms: f64,
    pub encode_ms: f64,
    pub net_ms: f64,
    pub decode_ms: f64,
    pub skipped_pct: f64,
    pub lost: u64,
}

impl Default for Tone {
    fn default() -> Self {
        Tone::Fair
    }
}

static HUD_HWND: AtomicIsize = AtomicIsize::new(0);
static HUD_ENABLED: AtomicBool = AtomicBool::new(false);
static HUD_LOADED: AtomicBool = AtomicBool::new(false);
static HUD_DATA: Mutex<Option<HudMetrics>> = Mutex::new(None);

struct HudState {
    owner: HWND,
    hwnd: HWND,
}

thread_local! {
    static HUD_STATE: RefCell<Option<HudState>> = const { RefCell::new(None) };
}

fn pref_path() -> PathBuf {
    crate::net::default_key_path().with_file_name("hud.txt")
}

fn load_enabled_from(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .is_some_and(|s| matches!(s.trim(), "1" | "true" | "on"))
}

fn save_enabled_to(path: &std::path::Path, on: bool) {
    if cfg!(feature = "preview") {
        return;
    }
    let _ = crate::store::write_atomic(path, if on { b"1\n" } else { b"0\n" });
}

fn ensure_loaded() {
    if !HUD_LOADED.swap(true, Ordering::AcqRel) {
        let on = load_enabled_from(&pref_path());
        HUD_ENABLED.store(on, Ordering::Release);
    }
}

pub fn enabled() -> bool {
    ensure_loaded();
    HUD_ENABLED.load(Ordering::Acquire)
}

pub fn set_enabled(on: bool) {
    ensure_loaded();
    let prev = HUD_ENABLED.swap(on, Ordering::AcqRel);
    if prev != on {
        save_enabled_to(&pref_path(), on);
        log!("perf hud: {}", if on { "on" } else { "off" });
    }
    post(WM_APP_HUD_UPDATE);
    crate::toolbar::refresh();
}

pub fn toggle() -> bool {
    let next = !enabled();
    set_enabled(next);
    next
}

pub fn update(metrics: HudMetrics) {
    *HUD_DATA.lock().unwrap() = Some(metrics);
    if enabled() {
        post(WM_APP_HUD_UPDATE);
    }
}

pub fn follow() {
    post(WM_APP_HUD_FOLLOW);
}

pub fn destroy() {
    let raw = HUD_HWND.swap(0, Ordering::AcqRel);
    if raw != 0 {
        unsafe {
            let _ = DestroyWindow(HWND(raw as *mut _));
        }
    }
    HUD_STATE.set(None);
}

fn post(msg: u32) {
    let raw = HUD_HWND.load(Ordering::Acquire);
    if raw != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

/// Creates the owned click-through Performance HUD window on the session window's UI thread.
pub fn create(owner: HWND) {
    ensure_loaded();
    if let Err(e) = open(owner) {
        log!("perf hud could not open: {e}");
    }
}

fn open(owner: HWND) -> windows::core::Result<()> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let cls = w!("remote-control-perf-hud");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(hud_wndproc),
            hInstance: inst.into(),
            lpszClassName: cls,
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            cls,
            &HSTRING::from(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(inst.into()),
            None,
        )?;
        HUD_STATE.set(Some(HudState { owner, hwnd }));
        HUD_HWND.store(hwnd.0 as isize, Ordering::Release);
        if enabled() {
            let _ = PostMessageW(Some(hwnd), WM_APP_HUD_UPDATE, WPARAM(0), LPARAM(0));
        }
        Ok(())
    }
}

/// Formats the two-line HUD text from live metrics.
pub fn format_lines(m: &HudMetrics) -> (String, String) {
    let res = if m.width > 0 && m.height > 0 {
        format!("{}×{}", m.width, m.height)
    } else {
        "--".into()
    };
    let codec = short_codec(&m.codec);
    let line1 = if codec.is_empty() {
        format!("{} FPS  ·  {res}  ·  {} {:.0}ms  ·  {:.1} Mbps", m.fps, m.path_label, m.rtt_ms, m.mbps)
    } else {
        format!(
            "{} FPS  ·  {res} {codec}  ·  {} {:.0}ms  ·  {:.1} Mbps",
            m.fps, m.path_label, m.rtt_ms, m.mbps
        )
    };
    let line2 = format!(
        "{} {:.0}ms ({} {:.1} · {} {:.1} · {} {:.1})  ·  {} {:.1}%  {} {}",
        tr("延迟", "Lat"),
        m.total_ms,
        tr("编", "Enc"),
        m.encode_ms,
        tr("网", "Net"),
        m.net_ms,
        tr("解", "Dec"),
        m.decode_ms,
        tr("跳帧", "Skip"),
        m.skipped_pct,
        tr("丢包", "Loss"),
        m.lost,
    );
    (line1, line2)
}

fn short_codec(encoder: &str) -> &'static str {
    let lower = encoder.to_ascii_lowercase();
    if lower.contains("4:4:4") || lower.contains("444") {
        "HEVC 4:4:4"
    } else if lower.contains("hevc") || lower.contains("265") {
        "HEVC"
    } else if lower.contains("h.264") || lower.contains("h264") || lower.contains("264") {
        "H.264"
    } else {
        ""
    }
}

fn dot_color(tone: Tone) -> u32 {
    match tone {
        Tone::Good => 0x30d158,
        Tone::Fair => 0xffb340,
        Tone::Bad => 0xff453a,
    }
}

fn repaint_hud() {
    let Some((owner, hwnd)) = HUD_STATE.with(|s| s.borrow().as_ref().map(|h| (h.owner, h.hwnd))) else {
        return;
    };
    if owner.0.is_null() || hwnd.0.is_null() {
        return;
    }
    let minimized = unsafe { IsIconic(owner) }.as_bool();
    if !enabled() || minimized {
        unsafe {
            if IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
        return;
    }

    let metrics = HUD_DATA.lock().unwrap().clone().unwrap_or_else(|| HudMetrics {
        tone: Tone::Fair,
        path_label: tr("等待画面…", "Waiting…").into(),
        ..Default::default()
    });
    let (line1, line2) = format_lines(&metrics);

    let px = gdi::scale(owner);
    let mut measure = Canvas::offscreen(1, 1, rgb(0x0f1218));
    let f1 = measure.font_weight(px(12), 600);
    let f2 = measure.font(px(11), false);
    let w1 = measure.text_width(&line1, f1);
    let w2 = measure.text_width(&line2, f2);
    let pad_x = px(12);
    let pad_y = px(7);
    let dot_space = px(14);
    let h1 = px(17);
    let h2 = px(15);
    let gap = px(2);
    let card_w = (pad_x * 2 + (dot_space + w1).max(w2)).max(px(220));
    let card_h = pad_y * 2 + h1 + gap + h2;

    // Anchor to top-left of the picture area inside the viewer window.
    let mut origin = POINT::default();
    let mut client = RECT::default();
    unsafe {
        let _ = ClientToScreen(owner, &mut origin);
        let _ = GetClientRect(owner, &mut client);
    }
    if client.right < px(120) || client.bottom < px(60) {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return;
    }
    let top_inset = if window::fullscreen() {
        px(12)
    } else {
        px(crate::toolbar::CAPTION) + px(10)
    };
    let pos_x = origin.x + px(12);
    let pos_y = origin.y + top_inset;
    let draw_w = card_w.min((client.right - px(24)).max(px(120)));

    let mut c = Canvas::offscreen(draw_w, card_h, rgb(0x0e1117));
    let f1 = c.font_weight(px(12), 600);
    let f2 = c.font(px(11), false);
    let dot_r = px(3).max(2);
    let dot_cx = pad_x + dot_r;
    let dot_cy = pad_y + h1 / 2;
    c.circle(dot_cx, dot_cy, dot_r, Some(rgb(dot_color(metrics.tone))), None);
    c.text(
        &rect(pad_x + dot_space, pad_y, draw_w - pad_x, pad_y + h1),
        &line1,
        f1,
        rgb(0xf4f6fa),
        false,
    );
    c.text(
        &rect(pad_x, pad_y + h1 + gap, draw_w - pad_x, pad_y + h1 + gap + h2),
        &line2,
        f2,
        rgb(0xa8b0c0),
        false,
    );

    let wf = draw_w as f32;
    let hf = card_h as f32;
    let rad = px(8) as f32;
    let outer = [0.0, 0.0, wf, hf];
    let inner = [1.0, 1.0, (wf - 1.0).max(1.0), (hf - 1.0).max(1.0)];
    let inner_rad = (rad - 1.0).max(0.0);
    c.present_layered_with(hwnd, pos_x, pos_y, |x, y, col| {
        let out_cov = coverage(outer, rad, x, y);
        if out_cov <= 0.0 {
            return ([0.0, 0.0, 0.0], 0.0);
        }
        let in_cov = coverage(inner, inner_rad, x, y);
        let border_cov = (out_cov - in_cov).max(0.0);
        // Slightly boost alpha on brighter text pixels so characters read crisply over bright games.
        let luma = (0.299 * col[0] + 0.587 * col[1] + 0.114 * col[2]) / 255.0;
        let fill_a = (0.78 + luma * 0.20).clamp(0.0, 0.98) * in_cov;
        let rim_a = 0.20 * border_cov;
        let a = (fill_a + rim_a).clamp(0.0, 1.0);
        let r = col[0] * fill_a + 255.0 * rim_a;
        let g = col[1] * fill_a + 255.0 * rim_a;
        let b = col[2] * fill_a + 255.0 * rim_a;
        ([r, g, b], a)
    });

    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

unsafe extern "system" fn hud_wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_APP_HUD_UPDATE | WM_APP_HUD_FOLLOW => {
            repaint_hud();
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCDESTROY => {
            HUD_HWND.store(0, Ordering::Release);
            HUD_STATE.set(None);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_pref_round_trip_and_formatting() {
        let dir = std::env::temp_dir().join(format!("rc-hud-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("hud.txt");
        let _ = std::fs::remove_file(&p);

        assert!(!load_enabled_from(&p));
        save_enabled_to(&p, true);
        assert!(load_enabled_from(&p));
        save_enabled_to(&p, false);
        assert!(!load_enabled_from(&p));

        let m = HudMetrics {
            tone: Tone::Good,
            fps: 144,
            width: 2560,
            height: 1600,
            codec: "NVENC HEVC".into(),
            path_label: "直连".into(),
            rtt_ms: 3.4,
            mbps: 42.5,
            total_ms: 11.2,
            encode_ms: 2.3,
            net_ms: 1.7,
            decode_ms: 1.4,
            skipped_pct: 0.0,
            lost: 0,
        };
        let (l1, l2) = format_lines(&m);
        assert!(l1.contains("144 FPS"));
        assert!(l1.contains("2560×1600 HEVC"));
        assert!(l1.contains("42.5 Mbps"));
        assert!(l2.contains("11ms"));
        assert!(l2.contains("2.3"));
        assert!(l2.contains("1.4"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
