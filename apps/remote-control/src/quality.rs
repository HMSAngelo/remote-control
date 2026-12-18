//! The viewer's 画面 menu: resolution, frame rate, highest bitrate,
//! 文字清晰 (YUV 4:4:4, offered when both ends can) and 线路 (only through a
//! self-hosted relay, offered when there is one), kept per device in
//! `%APPDATA%\remote-control\quality.txt`, one line per device
//! (`<id>\t<resolution>\t<fps>\t<mbps>\t<sharp 0|1>\t<relay only 0|1>`, 0 for
//! 自动); a device without a line gets the defaults (自动 everywhere, off). A
//! picture choice goes to the host at once (`Msg::Quality`); the host answers
//! with what it streams now (`Msg::Info`'s `Streaming`), which the menu shows.
//! A 线路 choice makes the session window connect again (see `view`).
//!
//! 自动 resolution fits the screen the session window is on: the host never
//! sends more pixels than this screen can show, nor more than it has. 自动
//! frame rate is that screen's refresh rate (at most `AUTO_FPS_MAX`); the
//! host sends no more frames than its own screen shows.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

use tokio::sync::mpsc::UnboundedSender;
#[cfg(windows)]
use windows::{
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MONITORINFOEXW, MonitorFromPoint, MonitorFromWindow,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::GetCursorPos,
        },
    },
    core::PCWSTR,
};

use crate::{
    log,
    proto::{Msg, Quality, Streaming, VdisplayHello, VdisplaySpec},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Res {
    /// Fit this screen.
    Auto,
    /// The host's display as it is.
    Native,
    /// The shorter side at most this many pixels.
    Short(u16),
}

/// How the remote picture fills the viewer window/screen when aspect ratios differ.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScaleMode {
    /// Preserve aspect ratio completely inside the window (letterbox/pillarbox).
    #[default]
    Fit,
    /// Preserve aspect ratio while covering 100% of the window (crop excess edges).
    Fill,
    /// Stretch to fill 100% of the window with no black bars and no cropping.
    Stretch,
}

impl ScaleMode {
    pub fn label(self) -> &'static str {
        match self {
            ScaleMode::Fit => crate::i18n::tr("适应", "Fit"),
            ScaleMode::Fill => crate::i18n::tr("铺满", "Fill"),
            ScaleMode::Stretch => crate::i18n::tr("拉伸", "Stretch"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ScaleMode::Fit => "fit",
            ScaleMode::Fill => "fill",
            ScaleMode::Stretch => "stretch",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "fit" => Some(ScaleMode::Fit),
            "fill" => Some(ScaleMode::Fill),
            "stretch" => Some(ScaleMode::Stretch),
            _ => None,
        }
    }

    fn to_u8(self) -> u8 {
        match self {
            ScaleMode::Fit => 0,
            ScaleMode::Fill => 1,
            ScaleMode::Stretch => 2,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => ScaleMode::Fill,
            2 => ScaleMode::Stretch,
            _ => ScaleMode::Fit,
        }
    }
}

/// Host-driven smart/adaptive bitrate strategy (`ADAPTIVE_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdaptiveChoice {
    #[default]
    Balanced,
    Conservative,
    Aggressive,
    Off,
}

impl AdaptiveChoice {
    pub fn label(self) -> &'static str {
        match self {
            AdaptiveChoice::Balanced => crate::i18n::tr("均衡", "Balanced"),
            AdaptiveChoice::Conservative => crate::i18n::tr("稳定", "Stable"),
            AdaptiveChoice::Aggressive => crate::i18n::tr("画质", "Quality"),
            AdaptiveChoice::Off => crate::i18n::tr("关闭", "Fixed"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AdaptiveChoice::Balanced => "balanced",
            AdaptiveChoice::Conservative => "conservative",
            AdaptiveChoice::Aggressive => "aggressive",
            AdaptiveChoice::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "balanced" => Some(AdaptiveChoice::Balanced),
            "conservative" => Some(AdaptiveChoice::Conservative),
            "aggressive" => Some(AdaptiveChoice::Aggressive),
            "off" => Some(AdaptiveChoice::Off),
            _ => None,
        }
    }

    pub fn to_wire(self) -> u8 {
        match self {
            AdaptiveChoice::Balanced => crate::proto::ADAPTIVE_BALANCED,
            AdaptiveChoice::Conservative => crate::proto::ADAPTIVE_CONSERVATIVE,
            AdaptiveChoice::Aggressive => crate::proto::ADAPTIVE_AGGRESSIVE,
            AdaptiveChoice::Off => crate::proto::ADAPTIVE_OFF,
        }
    }
}

/// End-to-end 10-bit HDR10 streaming mode (`HDR_MODE_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HdrChoice {
    #[default]
    Auto,
    On,
    Off,
}

impl HdrChoice {
    pub fn label(self) -> &'static str {
        match self {
            HdrChoice::Auto => crate::i18n::tr("自动", "Auto"),
            HdrChoice::On => crate::i18n::tr("开启", "On"),
            HdrChoice::Off => crate::i18n::tr("关闭", "Off"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            HdrChoice::Auto => "auto",
            HdrChoice::On => "on",
            HdrChoice::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(HdrChoice::Auto),
            "on" => Some(HdrChoice::On),
            "off" => Some(HdrChoice::Off),
            _ => None,
        }
    }

    pub fn to_wire(self) -> u8 {
        match self {
            HdrChoice::Off => crate::proto::HDR_MODE_OFF,
            HdrChoice::Auto => crate::proto::HDR_MODE_AUTO,
            HdrChoice::On => crate::proto::HDR_MODE_ON,
        }
    }
}

/// Preferred video codec (`CODEC_PREF_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CodecChoice {
    #[default]
    Auto,
    Av1,
    Hevc,
    H264,
}

impl CodecChoice {
    pub fn label(self) -> &'static str {
        match self {
            CodecChoice::Auto => crate::i18n::tr("自动", "Auto"),
            CodecChoice::Av1 => "AV1",
            CodecChoice::Hevc => "HEVC",
            CodecChoice::H264 => "H.264",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            CodecChoice::Auto => "auto",
            CodecChoice::Av1 => "av1",
            CodecChoice::Hevc => "hevc",
            CodecChoice::H264 => "h264",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(CodecChoice::Auto),
            "av1" => Some(CodecChoice::Av1),
            "hevc" => Some(CodecChoice::Hevc),
            "h264" => Some(CodecChoice::H264),
            _ => None,
        }
    }

    pub fn to_wire(self) -> u8 {
        match self {
            CodecChoice::Auto => crate::proto::CODEC_PREF_AUTO,
            CodecChoice::Av1 => crate::proto::CODEC_PREF_AV1,
            CodecChoice::Hevc => crate::proto::CODEC_PREF_HEVC,
            CodecChoice::H264 => crate::proto::CODEC_PREF_H264,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub res: Res,
    /// 0 = 自动.
    pub fps: u8,
    /// 0 = 自动.
    pub mbps: u16,
    /// 文字清晰: 4:4:4 if both ends can.
    pub sharp: bool,
    /// 线路 只走中转: no direct path, only self-hosted relays.
    pub relay_only: bool,
    /// Viewer-local picture scaling mode (Fit / Fill / Stretch).
    pub scale_mode: ScaleMode,
    /// Smart/adaptive bitrate mode.
    pub adaptive: AdaptiveChoice,
    /// End-to-end 10-bit HDR10 preference.
    pub hdr: HdrChoice,
    /// Preferred video codec (Auto / AV1 / HEVC / H.264).
    pub codec: CodecChoice,
    /// Fullscreen VRR / DXGI AllowTearing ultra-low-latency presentation.
    pub vrr_low_latency: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Choice {
            res: Res::Auto,
            fps: 0,
            mbps: 0,
            sharp: false,
            relay_only: false,
            scale_mode: ScaleMode::Fit,
            adaptive: AdaptiveChoice::Balanced,
            hdr: HdrChoice::Auto,
            codec: CodecChoice::Auto,
            vrr_low_latency: true,
        }
    }
}

impl Res {
    pub fn label(self) -> &'static str {
        match self {
            Res::Auto => crate::i18n::tr("自动", "Auto"),
            Res::Native => crate::i18n::tr("原生", "Native"),
            Res::Short(1440) => "1440p",
            Res::Short(1080) => "1080p",
            Res::Short(720) => "720p",
            Res::Short(_) => "",
        }
    }
}

/// The menu's chips, in order (0 = Auto).
pub const RESOLUTIONS: [Res; 5] = [Res::Auto, Res::Native, Res::Short(1440), Res::Short(1080), Res::Short(720)];
pub const FRAME_RATES: [u8; 6] = [0, 30, 60, 120, 144, 240];
pub const BITRATES: [u16; 7] = [0, 10, 20, 40, 80, 120, 150];
pub const ADAPTIVE_MODES: [AdaptiveChoice; 4] = [
    AdaptiveChoice::Balanced,
    AdaptiveChoice::Conservative,
    AdaptiveChoice::Aggressive,
    AdaptiveChoice::Off,
];
pub const HDR_MODES: [HdrChoice; 3] = [HdrChoice::Auto, HdrChoice::On, HdrChoice::Off];
pub const CODEC_MODES: [CodecChoice; 4] = [CodecChoice::Auto, CodecChoice::Av1, CodecChoice::Hevc, CodecChoice::H264];
pub const SCALE_MODES: [ScaleMode; 3] = [ScaleMode::Fit, ScaleMode::Fill, ScaleMode::Stretch];

/// 自动 frame rate on faster screens: the highest the menu offers.
const AUTO_FPS_MAX: u8 = 240;

/// The screen the session window is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// In pixels.
    pub size: (u16, u16),
    /// Refresh rate; 0 if Windows did not say.
    pub hz: u16,
    /// DPI scaling in percent (100, 125, 150, ...).
    pub dpi_percent: u16,
}

struct State {
    device: String,
    choice: Choice,
    /// Kept in the file; not when the command line chose (tests).
    save: bool,
    screen: Screen,
    ctrl: Option<UnboundedSender<Msg>>,
    /// Where a 线路 choice goes (the session window's connection), and
    /// whether the menu offers it (a self-hosted relay to go through).
    line: Option<UnboundedSender<bool>>,
    /// What the host streams now: picture size and the rest.
    streaming: Option<((u32, u32), Streaming)>,
    /// Host HDR state reported via `Msg::HdrState` (`(host_hdr, streaming_hdr)`).
    hdr_state: (bool, bool),
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// Lock-free mirror of the active viewer `ScaleMode` for the render and input hot paths.
static SCALE_MODE: AtomicU8 = AtomicU8::new(0);
/// Lock-free mirror of fullscreen VRR / AllowTearing low-latency presentation toggle.
static VRR_LOW_LATENCY: AtomicBool = AtomicBool::new(true);
/// Whether this Windows viewer GPU passed hardware AV1 decoder probing.
static VIEWER_CAN_AV1: AtomicBool = AtomicBool::new(false);

pub fn scale_mode() -> ScaleMode {
    ScaleMode::from_u8(SCALE_MODE.load(Ordering::Acquire))
}

pub fn vrr_low_latency() -> bool {
    VRR_LOW_LATENCY.load(Ordering::Acquire)
}

pub fn set_viewer_can_av1(can: bool) {
    VIEWER_CAN_AV1.store(can, Ordering::Release);
}

pub fn viewer_can_av1() -> bool {
    VIEWER_CAN_AV1.load(Ordering::Acquire)
}

/// Disables AV1 decode advertisement mid-session if hardware AV1 decoding fails,
/// immediately notifying a v1.9+ host to step down to HEVC/H.264.
pub fn disable_viewer_av1() {
    if !VIEWER_CAN_AV1.swap(false, Ordering::AcqRel) {
        return;
    }
    let send_msg = {
        let g = STATE.lock().unwrap();
        g.as_ref().and_then(|s| {
            if s.streaming.is_some_and(|(_, st)| st.codec_pref_supported) {
                s.ctrl.clone().map(|c| (c, s.choice.codec.to_wire()))
            } else {
                None
            }
        })
    };
    if let Some((c, pref)) = send_msg {
        let _ = c.send(Msg::SetCodecPref { pref, can_av1: false });
    }
}

impl Choice {
    /// The frame rate to ask for on `screen`.
    pub fn fps_on(&self, screen: Screen) -> u8 {
        match self.fps {
            0 if screen.hz > 1 => screen.hz.min(AUTO_FPS_MAX as u16) as u8,
            0 => 60,
            f => f,
        }
    }

    /// What to ask the host for, on `screen`.
    pub fn quality(&self, screen: Screen) -> Quality {
        let (fit_w, fit_h) = if self.res == Res::Auto { screen.size } else { (0, 0) };
        let short = match self.res {
            Res::Short(s) => s,
            _ => 0,
        };
        Quality {
            fit_w,
            fit_h,
            short,
            fps: self.fps_on(screen),
            kbps: self.mbps as u32 * 1000,
            yuv444: self.sharp,
            auto_fps: self.fps == 0,
        }
    }

    fn line(&self, device: &str) -> String {
        let res = match self.res {
            Res::Auto => "auto".to_string(),
            Res::Native => "native".to_string(),
            Res::Short(s) => s.to_string(),
        };
        if self.scale_mode == ScaleMode::Fit
            && self.adaptive == AdaptiveChoice::Balanced
            && self.hdr == HdrChoice::Auto
            && self.codec == CodecChoice::Auto
            && self.vrr_low_latency
        {
            format!("{device}\t{res}\t{}\t{}\t{}\t{}", self.fps, self.mbps, self.sharp as u8, self.relay_only as u8)
        } else if self.adaptive == AdaptiveChoice::Balanced
            && self.hdr == HdrChoice::Auto
            && self.codec == CodecChoice::Auto
            && self.vrr_low_latency
        {
            format!(
                "{device}\t{res}\t{}\t{}\t{}\t{}\t{}",
                self.fps,
                self.mbps,
                self.sharp as u8,
                self.relay_only as u8,
                self.scale_mode.as_str()
            )
        } else if self.codec == CodecChoice::Auto && self.vrr_low_latency {
            format!(
                "{device}\t{res}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                self.fps,
                self.mbps,
                self.sharp as u8,
                self.relay_only as u8,
                self.scale_mode.as_str(),
                self.adaptive.as_str(),
                self.hdr.as_str()
            )
        } else {
            format!(
                "{device}\t{res}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                self.fps,
                self.mbps,
                self.sharp as u8,
                self.relay_only as u8,
                self.scale_mode.as_str(),
                self.adaptive.as_str(),
                self.hdr.as_str(),
                self.codec.as_str(),
                self.vrr_low_latency as u8
            )
        }
    }

    fn parse(line: &str) -> Option<(&str, Choice)> {
        let f: Vec<&str> = line.trim_end().split('\t').collect();
        let (device, res, fps, mbps, sharp, relay_only, scale, adaptive, hdr, codec, vrr) = match f[..] {
            [d, r, f, m] => (d, r, f, m, "0", "0", "fit", "balanced", "auto", "auto", "1"),
            [d, r, f, m, s] => (d, r, f, m, s, "0", "fit", "balanced", "auto", "auto", "1"),
            [d, r, f, m, s, o] => (d, r, f, m, s, o, "fit", "balanced", "auto", "auto", "1"),
            [d, r, f, m, s, o, sc] => (d, r, f, m, s, o, sc, "balanced", "auto", "auto", "1"),
            [d, r, f, m, s, o, sc, ad] => (d, r, f, m, s, o, sc, ad, "auto", "auto", "1"),
            [d, r, f, m, s, o, sc, ad, hd] => (d, r, f, m, s, o, sc, ad, hd, "auto", "1"),
            [d, r, f, m, s, o, sc, ad, hd, cd] => (d, r, f, m, s, o, sc, ad, hd, cd, "1"),
            [d, r, f, m, s, o, sc, ad, hd, cd, vr] => (d, r, f, m, s, o, sc, ad, hd, cd, vr),
            _ => return None,
        };
        let res = match res {
            "auto" => Res::Auto,
            "native" => Res::Native,
            s => Res::Short(s.parse().ok().filter(|&v| v >= 240)?),
        };
        let flag = |s: &str| match s {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        Some((
            device,
            Choice {
                res,
                fps: fps.parse().ok()?,
                mbps: mbps.parse().ok()?,
                sharp: flag(sharp)?,
                relay_only: flag(relay_only)?,
                scale_mode: ScaleMode::parse(scale)?,
                adaptive: AdaptiveChoice::parse(adaptive)?,
                hdr: HdrChoice::parse(hdr)?,
                codec: CodecChoice::parse(codec)?,
                vrr_low_latency: flag(vrr)?,
            },
        ))
    }
}

fn path() -> PathBuf {
    crate::net::default_key_path().with_file_name("quality.txt")
}

fn load(device: &str) -> Option<Choice> {
    let text = std::fs::read_to_string(path()).ok()?;
    text.lines().filter_map(Choice::parse).find(|(d, _)| *d == device).map(|(_, c)| c)
}

fn store(device: &str, choice: &Choice) -> anyhow::Result<()> {
    if cfg!(feature = "preview") {
        return Ok(());
    }
    let path = path();
    crate::store::update_locked(&path, |current| {
        let text = current.unwrap_or_default();
        let mut out: String = text
            .lines()
            .filter(|l| Choice::parse(l).is_some_and(|(d, _)| d != device))
            .map(|l| format!("{l}\n"))
            .collect();
        if *choice != Choice::default() {
            out += &format!("{}\n", choice.line(device));
        }
        Some(out.into_bytes())
    })
}

#[cfg(windows)]
fn screen_of(m: HMONITOR) -> Screen {
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if !unsafe { GetMonitorInfoW(m, &mut mi as *mut MONITORINFOEXW as *mut MONITORINFO) }.as_bool() {
        return Screen { size: (0, 0), hz: 0, dpi_percent: 100 };
    }
    let r = mi.monitorInfo.rcMonitor;
    let mon_size = ((r.right - r.left).clamp(0, 65535) as u16, (r.bottom - r.top).clamp(0, 65535) as u16);
    let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    let ok = unsafe { EnumDisplaySettingsW(PCWSTR(mi.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut dm) }.as_bool();
    // Prefer DEVMODEW physical pixels when valid so DPI transitions never distort
    // the reported physical resolution or aspect ratio.
    let size = if ok && dm.dmPelsWidth >= 320 && dm.dmPelsHeight >= 240 {
        (dm.dmPelsWidth.min(65535) as u16, dm.dmPelsHeight.min(65535) as u16)
    } else {
        mon_size
    };
    let (mut dx, mut dy) = (96u32, 96u32);
    let dpi_percent = if unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) }.is_ok() && dx > 0 {
        ((dx * 100 + 48) / 96).clamp(100, 300) as u16
    } else {
        100
    };
    let hz = if ok && dm.dmDisplayFrequency > 1 {
        crate::monitors::normalize_refresh_hz(dm.dmDisplayFrequency).min(1000)
    } else {
        0
    };
    Screen { size, hz, dpi_percent }
}

/// The saved choice for `device` (before connecting: its 线路).
pub fn saved(device: &str) -> Choice {
    load(device).unwrap_or_default()
}

/// The session with `device` starts: its saved choice, or the command
/// line's frame rate and bitrate (not saved). Before the window exists the
/// screen is the one under the pointer.
pub fn start(device: &str, fps: Option<u8>, mbps: Option<f64>) {
    let mut choice = load(device).unwrap_or_default();
    let save = fps.is_none() && mbps.is_none();
    if let Some(f) = fps {
        choice.fps = f;
    }
    if let Some(m) = mbps {
        choice.mbps = m.clamp(1.0, 1000.0).round() as u16;
    }
    let screen = screen_at_pointer();
    SCALE_MODE.store(choice.scale_mode.to_u8(), Ordering::Release);
    VRR_LOW_LATENCY.store(choice.vrr_low_latency, Ordering::Release);
    log!("picture: {choice:?} on a {}x{} screen at {} Hz", screen.size.0, screen.size.1, screen.hz);
    *STATE.lock().unwrap() =
        Some(State { device: device.to_string(), choice, save, screen, ctrl: None, line: None, streaming: None, hdr_state: (false, false) });
}

/// The screen under the pointer.
#[cfg(windows)]
fn screen_at_pointer() -> Screen {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    screen_of(unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) })
}

/// The screen under the pointer (size in pixels).
#[cfg(not(windows))]
fn screen_at_pointer() -> Screen {
    let (x, y) = crate::inject::cursor_location();
    let displays = crate::macsys::active_displays();
    let d = displays
        .iter()
        .copied()
        .find(|&d| {
            let b = crate::macsys::display_bounds(d);
            (x as i32) >= b.left && (x as i32) < b.right && (y as i32) >= b.top && (y as i32) < b.bottom
        })
        .or(displays.first().copied());
    let Some(d) = d else {
        return Screen { size: (0, 0), hz: 0, dpi_percent: 100 };
    };
    let (pw, ph) = crate::macsys::display_pixels(d);
    let b = crate::macsys::display_bounds(d);
    let scale = if b.width() > 0 { pw as f64 / b.width() as f64 } else { 1.0 };
    Screen {
        size: (pw.min(65535) as u16, ph.min(65535) as u16),
        hz: crate::monitors::normalize_refresh_hz(crate::macsys::display_hz(d)).min(1000),
        dpi_percent: ((scale * 100.0).round() as u16).clamp(100, 300),
    }
}

/// Where to send later choices.
pub fn connect(ctrl: UnboundedSender<Msg>) {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        s.ctrl = Some(ctrl);
    }
}

/// The menu offers 线路; its choices go to `line`.
pub fn connect_line(line: UnboundedSender<bool>) {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        s.line = Some(line);
    }
}

pub fn line_offered() -> bool {
    STATE.lock().unwrap().as_ref().is_some_and(|s| s.line.is_some())
}

pub fn choice() -> Choice {
    STATE.lock().unwrap().as_ref().map(|s| s.choice).unwrap_or_default()
}

/// The screen the session window is on (the one under the pointer before it opens).
pub fn screen() -> Screen {
    STATE.lock().unwrap().as_ref().map_or(Screen { size: (0, 0), hz: 0, dpi_percent: 100 }, |s| s.screen)
}

/// Scales `(raw_w, raw_h)` into SudoVDA's accepted bounds (`1280..=3840` long
/// side, `720..=2160` short side, even pixels) while strictly preserving the
/// original aspect ratio instead of clamping axes independently.
pub fn fit_vdisplay_dimensions(raw_w: u16, raw_h: u16) -> (u16, u16) {
    if raw_w < 320 || raw_h < 240 {
        return (crate::vdisplay::DEFAULT_WIDTH, crate::vdisplay::DEFAULT_HEIGHT);
    }
    let portrait = raw_h > raw_w;
    let long0 = raw_w.max(raw_h) as f64;
    let short0 = raw_w.min(raw_h) as f64;
    let max_l = crate::vdisplay::MAX_LONG_SIDE as f64;
    let max_s = crate::vdisplay::MAX_SHORT_SIDE as f64;
    let min_l = crate::vdisplay::MIN_LONG_SIDE as f64;
    let min_s = crate::vdisplay::MIN_SHORT_SIDE as f64;
    let scale = if long0 > max_l || short0 > max_s {
        (max_l / long0).min(max_s / short0)
    } else if long0 < min_l || short0 < min_s {
        let up = (min_l / long0).max(min_s / short0);
        up.min((max_l / long0).min(max_s / short0))
    } else {
        1.0
    };
    let long = ((long0 * scale).round() as u16)
        .clamp(crate::vdisplay::MIN_LONG_SIDE, crate::vdisplay::MAX_LONG_SIDE)
        & !1;
    let short = ((short0 * scale).round() as u16)
        .clamp(crate::vdisplay::MIN_SHORT_SIDE, crate::vdisplay::MAX_SHORT_SIDE)
        & !1;
    if portrait { (short, long) } else { (long, short) }
}

pub fn follow_vdisplay_spec_for_screen(s: Screen) -> VdisplaySpec {
    let (w, h) = fit_vdisplay_dimensions(s.size.0, s.size.1);
    let hz = if s.hz >= crate::vdisplay::MIN_HZ {
        s.hz.clamp(crate::vdisplay::MIN_HZ, crate::vdisplay::MAX_HZ)
    } else {
        60
    };
    VdisplaySpec { width: w, height: h, hz, dpi_percent: s.dpi_percent.clamp(100, 300) }
}

/// "Follow controller" virtual display spec matching the monitor holding the viewer window
/// (exact resolution & aspect ratio whenever within 1280..=3840 × 720..=2160, otherwise
/// proportionally scaled to preserve aspect ratio).
pub fn follow_vdisplay_spec() -> VdisplaySpec {
    let s = screen();
    if s.size.0 >= 320 && s.size.1 >= 240 {
        follow_vdisplay_spec_for_screen(s)
    } else {
        follow_vdisplay_spec_for_screen(screen_at_pointer())
    }
}

/// Virtual display spec matching the local monitor currently under the pointer
/// (used by Lobby Settings when no viewer session is active).
pub fn local_vdisplay_spec() -> VdisplaySpec {
    follow_vdisplay_spec_for_screen(screen_at_pointer())
}

/// Per-host virtual display preferences saved on the Windows controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VdisplayPref {
    pub last_display_id: String,
    pub has_auto: bool,
    pub auto_mode: bool,
    pub custom_w: u16,
    pub custom_h: u16,
    pub custom_hz: u16,
    pub auto_privacy: bool,
    pub lock_on_disconnect: bool,
    pub remember_vdisplays: bool,
    pub remembered_vdisplays: Vec<VdisplaySpec>,
    pub monitor_dpi: BTreeMap<String, u16>,
    pub remember_monitor_dpi: bool,
}

impl Default for VdisplayPref {
    fn default() -> Self {
        Self {
            last_display_id: String::new(),
            has_auto: false,
            auto_mode: true,
            custom_w: crate::vdisplay::DEFAULT_WIDTH,
            custom_h: crate::vdisplay::DEFAULT_HEIGHT,
            custom_hz: crate::vdisplay::DEFAULT_HZ,
            auto_privacy: false,
            lock_on_disconnect: false,
            remember_vdisplays: false,
            remembered_vdisplays: Vec::new(),
            monitor_dpi: BTreeMap::new(),
            remember_monitor_dpi: false,
        }
    }
}

fn vdisp_pref_path() -> PathBuf {
    crate::net::default_key_path().with_file_name("vdisplay-view.txt")
}

fn parse_remembered_vdisplays(s: &str) -> Vec<VdisplaySpec> {
    if s.is_empty() {
        return Vec::new();
    }
    s.split(',')
        .filter_map(|item| {
            let (wh, hz_dpi) = item.split_once('@')?;
            let (w, h) = wh.split_once('x')?;
            let (hz, dpi) = hz_dpi.split_once(':')?;
            let (w, h, hz) = crate::vdisplay::validate_spec(w.parse().ok()?, h.parse().ok()?, hz.parse().ok()?).ok()?;
            let dpi_percent = dpi.parse::<u16>().ok()?;
            Some(VdisplaySpec { width: w, height: h, hz, dpi_percent })
        })
        .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
        .collect()
}

fn format_remembered_vdisplays(specs: &[VdisplaySpec]) -> String {
    specs
        .iter()
        .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
        .map(|s| format!("{}x{}@{}:{}", s.width, s.height, s.hz, s.dpi_percent))
        .collect::<Vec<_>>()
        .join(",")
}

fn format_vdisp_pref_line(device: &str, p: &VdisplayPref) -> String {
    let clean_id = p.last_display_id.replace(['\t', '\r', '\n'], "");
    let remembered = format_remembered_vdisplays(&p.remembered_vdisplays);
    let dpi = serde_json::to_string(&p.monitor_dpi).expect("string keys and integer values");
    format!(
        "{device}\t{clean_id}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{remembered}\t{dpi}\t{}",
        p.has_auto as u8,
        p.auto_mode as u8,
        p.custom_w,
        p.custom_h,
        p.custom_hz,
        p.auto_privacy as u8,
        p.lock_on_disconnect as u8,
        p.remember_vdisplays as u8,
        p.remember_monitor_dpi as u8,
    )
}

fn parse_vdisp_pref_line(line: &str) -> Option<(&str, VdisplayPref)> {
    let f: Vec<&str> = line.trim_end().split('\t').collect();
    if f.len() < 6 {
        return None;
    }
    let dev = f[0];
    if dev.is_empty() {
        return None;
    }
    Some((
        dev,
        VdisplayPref {
            last_display_id: f[1].to_string(),
            has_auto: f[2] == "1",
            auto_mode: f[3] != "0",
            custom_w: f[4].parse().unwrap_or(crate::vdisplay::DEFAULT_WIDTH),
            custom_h: f[5].parse().unwrap_or(crate::vdisplay::DEFAULT_HEIGHT),
            custom_hz: f.get(6).and_then(|s| s.parse().ok()).unwrap_or(crate::vdisplay::DEFAULT_HZ),
            auto_privacy: f.get(7).is_some_and(|s| *s == "1"),
            lock_on_disconnect: f.get(8).is_some_and(|s| *s == "1"),
            remember_vdisplays: f.get(9).is_some_and(|s| *s == "1"),
            remembered_vdisplays: f.get(10).map(|s| parse_remembered_vdisplays(s)).unwrap_or_default(),
            monitor_dpi: f.get(11).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default(),
            remember_monitor_dpi: f.get(12).is_some_and(|s| *s == "1"),
        },
    ))
}

pub fn vdisp_pref(device: &str) -> VdisplayPref {
    let Ok(text) = std::fs::read_to_string(vdisp_pref_path()) else {
        return VdisplayPref::default();
    };
    text.lines()
        .filter_map(parse_vdisp_pref_line)
        .find(|(d, _)| *d == device)
        .map(|(_, p)| p)
        .unwrap_or_default()
}

pub fn current_device_id() -> Option<String> {
    STATE.lock().unwrap().as_ref().map(|s| s.device.clone())
}

pub fn save_vdisp_pref(device: &str, f: impl FnOnce(&mut VdisplayPref)) {
    if cfg!(feature = "preview") {
        return;
    }
    let path = vdisp_pref_path();
    let _ = crate::store::update_locked(&path, |current| {
        let text = current.unwrap_or_default();
        let mut p = text
            .lines()
            .filter_map(parse_vdisp_pref_line)
            .find(|(d, _)| *d == device)
            .map(|(_, p)| p)
            .unwrap_or_default();
        let before = p.clone();
        f(&mut p);
        if p == before {
            return None;
        }
        let mut out: String = text
            .lines()
            .filter(|l| parse_vdisp_pref_line(l).is_some_and(|(d, _)| d != device))
            .map(|l| format!("{l}\n"))
            .collect();
        out += &format!("{}\n", format_vdisp_pref_line(device, &p));
        Some(out.into_bytes())
    });
}

fn vdisplay_hello_mode(pref: &VdisplayPref) -> u8 {
    match (pref.has_auto, pref.auto_mode) {
        (true, true) => 1,
        (true, false) => 2,
        // auto_mode defaults to true; false means the user explicitly chose custom.
        (false, false) => crate::privacy::PRIVACY_CUSTOM_ONLY,
        (false, true) if pref.auto_privacy => crate::privacy::PRIVACY_FOLLOW_ONLY,
        (false, true) => 0,
    }
}

pub fn build_vdisp_hello(device: &str, read_only: bool) -> VdisplayHello {
    let pref = vdisp_pref(device);
    let follow = follow_vdisplay_spec();
    let custom = VdisplaySpec {
        width: pref.custom_w,
        height: pref.custom_h,
        hz: pref.custom_hz,
        dpi_percent: follow.dpi_percent,
    };
    let auto_mode = vdisplay_hello_mode(&pref);
    VdisplayHello {
        auto_spec: follow,
        auto_mode,
        saved_spec: custom,
        last_display_id: pref.last_display_id,
        read_only,
        auto_privacy: pref.auto_privacy,
    }
}

pub fn toggle_auto_privacy() -> bool {
    let Some(dev) = current_device_id() else {
        return false;
    };
    let mut next = false;
    save_vdisp_pref(&dev, |p| {
        p.auto_privacy = !p.auto_privacy;
        next = p.auto_privacy;
    });
    next
}

pub fn lock_on_disconnect() -> bool {
    current_device_id().is_some_and(|dev| vdisp_pref(&dev).lock_on_disconnect)
}

pub fn toggle_lock_on_disconnect() -> bool {
    let Some(dev) = current_device_id() else {
        return false;
    };
    let mut next = false;
    save_vdisp_pref(&dev, |p| {
        p.lock_on_disconnect = !p.lock_on_disconnect;
        next = p.lock_on_disconnect;
    });
    next
}

pub fn remember_vdisplays() -> bool {
    current_device_id().is_some_and(|dev| vdisp_pref(&dev).remember_vdisplays)
}

pub fn remembered_vdisplays() -> Vec<VdisplaySpec> {
    current_device_id().map(|dev| vdisp_pref(&dev).remembered_vdisplays).unwrap_or_default()
}

pub fn set_remember_vdisplays(on: bool, specs: Option<Vec<VdisplaySpec>>) {
    let Some(dev) = current_device_id() else { return };
    save_vdisp_pref(&dev, |p| {
        p.remember_vdisplays = on;
        if let Some(mut list) = specs {
            list.truncate(crate::proto::MAX_REMEMBERED_VDISPLAYS);
            p.remembered_vdisplays = list;
        }
    });
}

pub fn set_remembered_vdisplays(mut specs: Vec<VdisplaySpec>) {
    let Some(dev) = current_device_id() else { return };
    specs.truncate(crate::proto::MAX_REMEMBERED_VDISPLAYS);
    save_vdisp_pref(&dev, |p| {
        p.remembered_vdisplays = specs;
    });
}

pub fn restore_vdisplays(device: &str, read_only: bool) -> Vec<VdisplaySpec> {
    if read_only {
        return Vec::new();
    }
    let pref = vdisp_pref(device);
    if !pref.remember_vdisplays {
        return Vec::new();
    }
    pref.remembered_vdisplays.into_iter().take(crate::proto::MAX_REMEMBERED_VDISPLAYS).collect()
}

/// The menu changed the choice: keep it and tell the host, or for 线路 the
/// connection.
pub fn choose(f: impl FnOnce(&mut Choice)) {
    let mut g = STATE.lock().unwrap();
    let Some(s) = g.as_mut() else { return };
    let before = s.choice;
    f(&mut s.choice);
    if s.choice == before {
        return;
    }
    let scale_changed = s.choice.scale_mode != before.scale_mode;
    if scale_changed {
        SCALE_MODE.store(s.choice.scale_mode.to_u8(), Ordering::Release);
    }
    if s.choice.vrr_low_latency != before.vrr_low_latency {
        VRR_LOW_LATENCY.store(s.choice.vrr_low_latency, Ordering::Release);
    }
    log!("picture: {:?}", s.choice);
    if s.save
        && let Err(e) = store(&s.device, &s.choice)
    {
        log!("picture choice not saved: {e}");
    }
    let stream_changed = s.choice.res != before.res
        || s.choice.fps != before.fps
        || s.choice.mbps != before.mbps
        || s.choice.sharp != before.sharp;
    let adaptive_changed = s.choice.adaptive != before.adaptive;
    let hdr_changed = s.choice.hdr != before.hdr;
    let codec_changed = s.choice.codec != before.codec;
    if s.choice.relay_only != before.relay_only {
        if let Some(l) = &s.line {
            let _ = l.send(s.choice.relay_only);
        }
    } else {
        if stream_changed {
            send(s);
        }
        if s.streaming.is_some_and(|(_, st)| st.stream_ext_supported) {
            if adaptive_changed
                && let Some(c) = &s.ctrl
            {
                let _ = c.send(Msg::AdaptiveBitrate { mode: s.choice.adaptive.to_wire() });
            }
            if hdr_changed
                && let Some(c) = &s.ctrl
            {
                let _ = c.send(Msg::SetHdr { mode: s.choice.hdr.to_wire() });
            }
        }
        if codec_changed
            && s.streaming.is_some_and(|(_, st)| st.codec_pref_supported)
            && let Some(c) = &s.ctrl
        {
            let _ = c.send(Msg::SetCodecPref {
                pref: s.choice.codec.to_wire(),
                can_av1: viewer_can_av1(),
            });
        }
    }
    drop(g);
    if scale_changed {
        crate::window::wake_render();
    }
}

/// The 线路 the connection uses, when not the one chosen: the relay did not
/// answer (saved, so the menu and the next session show what is in use), or
/// the command line's (`save` false, for tests).
pub fn line_used(relay_only: bool, save: bool) {
    let mut g = STATE.lock().unwrap();
    let Some(s) = g.as_mut() else { return };
    if s.choice.relay_only == relay_only {
        return;
    }
    s.choice.relay_only = relay_only;
    if save
        && s.save
        && let Err(e) = store(&s.device, &s.choice)
    {
        log!("picture choice not saved: {e}");
    }
    drop(g);
    crate::toolbar::refresh();
}

fn send(s: &State) {
    if let Some(c) = &s.ctrl {
        let _ = c.send(Msg::Quality(s.choice.quality(s.screen)));
    }
}

/// The session window moved or changed size, or a display changed (its
/// thread): with 自动, another screen size or refresh rate asks the host for
/// another picture.
#[cfg(windows)]
pub fn follow_window(hwnd: HWND) {
    follow_screen(screen_of(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }));
}

/// The session window is on another screen now (the Mac viewer: the screen
/// under the pointer when the window moved).
#[cfg(not(windows))]
pub fn follow_window() {
    follow_screen(screen_at_pointer());
}

fn follow_screen(screen: Screen) {
    if screen.size.0 == 0 {
        return;
    }
    let mut g = STATE.lock().unwrap();
    let Some(s) = g.as_mut() else { return };
    if s.screen == screen {
        return;
    }
    let before = s.choice.quality(s.screen);
    s.screen = screen;
    if s.choice.quality(screen) != before {
        log!("picture: now on a {}x{} screen at {} Hz", screen.size.0, screen.size.1, screen.hz);
        send(s);
    }
}

/// Every window of a device takes the picture its siblings chose: the choice
/// is kept in the device's line, so a window only has to watch that file and
/// ask its own host session for the same picture.
pub fn follow_shared(device: String) {
    std::thread::Builder::new()
        .name("follow-picture".into())
        .spawn(move || {
            let mut seen = stamp();
            loop {
                std::thread::sleep(std::time::Duration::from_millis(1200));
                let now = stamp();
                if now == seen {
                    continue;
                }
                seen = now;
                if reload(&device) {
                    crate::toolbar::refresh();
                }
            }
        })
        .ok();
}

/// When the file last changed, to notice a choice made in another window.
fn stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

/// The file's picture is not this window's: one of the four settings the
/// windows share differs. 线路 is not one of them: a window keeps its route.
fn takes(now: &Choice, file: &Choice) -> bool {
    now.res != file.res
        || now.fps != file.fps
        || now.mbps != file.mbps
        || now.sharp != file.sharp
        || now.scale_mode != file.scale_mode
        || now.adaptive != file.adaptive
        || now.hdr != file.hdr
        || now.codec != file.codec
        || now.vrr_low_latency != file.vrr_low_latency
}

/// Take the file's picture and ask the host for it. A device without a line is
/// back at the defaults, which is a choice too.
fn reload(device: &str) -> bool {
    let want = load(device).unwrap_or_default();
    let mut g = STATE.lock().unwrap();
    let Some(s) = g.as_mut() else { return false };
    // The command line said what this window shows: it is not in the file.
    if !s.save {
        return false;
    }
    if !takes(&s.choice, &want) {
        return false;
    }
    let stream_changed = s.choice.res != want.res
        || s.choice.fps != want.fps
        || s.choice.mbps != want.mbps
        || s.choice.sharp != want.sharp;
    let scale_changed = s.choice.scale_mode != want.scale_mode;
    let adaptive_changed = s.choice.adaptive != want.adaptive;
    let hdr_changed = s.choice.hdr != want.hdr;
    let codec_changed = s.choice.codec != want.codec;
    s.choice.res = want.res;
    s.choice.fps = want.fps;
    s.choice.mbps = want.mbps;
    s.choice.sharp = want.sharp;
    s.choice.scale_mode = want.scale_mode;
    s.choice.adaptive = want.adaptive;
    s.choice.hdr = want.hdr;
    s.choice.codec = want.codec;
    s.choice.vrr_low_latency = want.vrr_low_latency;
    if scale_changed {
        SCALE_MODE.store(want.scale_mode.to_u8(), Ordering::Release);
    }
    VRR_LOW_LATENCY.store(want.vrr_low_latency, Ordering::Release);
    log!("picture: the same as the other windows: {:?}", s.choice);
    if stream_changed {
        send(s);
    }
    if s.streaming.is_some_and(|(_, st)| st.stream_ext_supported)
        && let Some(c) = &s.ctrl
    {
        if adaptive_changed {
            let _ = c.send(Msg::AdaptiveBitrate { mode: s.choice.adaptive.to_wire() });
        }
        if hdr_changed {
            let _ = c.send(Msg::SetHdr { mode: s.choice.hdr.to_wire() });
        }
    }
    if codec_changed
        && s.streaming.is_some_and(|(_, st)| st.codec_pref_supported)
        && let Some(c) = &s.ctrl
    {
        let _ = c.send(Msg::SetCodecPref {
            pref: s.choice.codec.to_wire(),
            can_av1: viewer_can_av1(),
        });
    }
    drop(g);
    if scale_changed {
        crate::window::wake_render();
    }
    true
}

/// The host said what it streams now (`Msg::Info`).
pub fn set_streaming(size: (u32, u32), streaming: Streaming) {
    let mut sync_ext = None;
    let mut sync_codec = None;
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        let first_ext = streaming.stream_ext_supported
            && !s.streaming.is_some_and(|(_, prev)| prev.stream_ext_supported);
        let first_codec = streaming.codec_pref_supported
            && !s.streaming.is_some_and(|(_, prev)| prev.codec_pref_supported);
        s.streaming = Some((size, streaming));
        if first_ext
            && let Some(c) = &s.ctrl
        {
            sync_ext = Some((c.clone(), s.choice.adaptive.to_wire(), s.choice.hdr.to_wire()));
        }
        if first_codec
            && let Some(c) = &s.ctrl
        {
            sync_codec = Some((c.clone(), s.choice.codec.to_wire(), viewer_can_av1()));
        }
    }
    if let Some((c, adaptive, hdr)) = sync_ext {
        let _ = c.send(Msg::AdaptiveBitrate { mode: adaptive });
        let _ = c.send(Msg::SetHdr { mode: hdr });
    }
    if let Some((c, pref, can_av1)) = sync_codec {
        let _ = c.send(Msg::SetCodecPref { pref, can_av1 });
    }
    crate::toolbar::refresh();
}

/// Resets cached host streaming flags on reconnect so extensions re-sync cleanly.
pub fn reset_streaming_ext() {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        if let Some((_, st)) = &mut s.streaming {
            st.stream_ext_supported = false;
            st.codec_pref_supported = false;
        }
        s.hdr_state = (false, false);
    }
}

/// Host reported HDR state (`Msg::HdrState`).
pub fn set_hdr_state(host_hdr: bool, streaming_hdr: bool) {
    if let Some(s) = STATE.lock().unwrap().as_mut() {
        s.hdr_state = (host_hdr, streaming_hdr);
    }
    crate::toolbar::refresh();
}

/// Returns `(host_hdr_available, streaming_hdr10_active)`.
pub fn hdr_state() -> (bool, bool) {
    STATE.lock().unwrap().as_ref().map_or((false, false), |s| s.hdr_state)
}

/// For the menu's last line: what the host streams now, if it said.
pub fn streaming() -> Option<((u32, u32), Streaming)> {
    STATE.lock().unwrap().as_ref().and_then(|s| s.streaming)
}

/// The host is a Mac (it said so in `Msg::Info`).
pub fn host_mac() -> bool {
    streaming().is_some_and(|(_, s)| s.host_mac)
}

/// Frames come no faster than the screen the session window is on shows
/// them: what the host said it streams, else what was asked for.
pub fn frames_fit_screen() -> bool {
    let g = STATE.lock().unwrap();
    let Some(s) = g.as_ref() else { return false };
    let fps = match s.streaming {
        Some((_, st)) => st.fps,
        None => s.choice.fps_on(s.screen),
    };
    s.screen.hz > 1 && u16::from(fps) <= s.screen.hz
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issue33_manual_custom_does_not_enable_headless_auto() {
        assert_eq!(vdisplay_hello_mode(&VdisplayPref::default()), 0);
        let (_, p) = parse_vdisp_pref_line("peer\t\t0\t0\t2560\t1440\t120\t1\t0").unwrap();
        assert_eq!(vdisplay_hello_mode(&p), crate::privacy::PRIVACY_CUSTOM_ONLY);
        assert!(!p.has_auto);
        assert_eq!(vdisplay_hello_mode(&VdisplayPref { has_auto: true, ..p }), 2);
    }

    #[test]
    fn automatic_privacy_follows_controller_unless_custom_was_selected() {
        let follow = follow_vdisplay_spec_for_screen(Screen {
            size: (2560, 1600), hz: 240, dpi_percent: 150,
        });
        let saved = VdisplaySpec { width: 3840, height: 2160, hz: 144, dpi_percent: 200 };
        let mut pref = VdisplayPref { auto_privacy: true, ..Default::default() };
        let mut hello = VdisplayHello {
            auto_spec: follow,
            saved_spec: saved,
            auto_privacy: true,
            auto_mode: vdisplay_hello_mode(&pref),
            ..Default::default()
        };
        assert_eq!(crate::privacy::preferred_spec(&hello), Some(VdisplaySpec {
            width: 2560, height: 1600, hz: 240, dpi_percent: 150,
        }));
        pref.auto_mode = false;
        hello.auto_mode = vdisplay_hello_mode(&pref);
        assert_eq!(crate::privacy::preferred_spec(&hello), Some(saved));
    }

    #[test]
    fn vdisp_pref_remember_round_trip_and_legacy_compat() {
        for legacy in [
            "peer\tdisp1\t1\t0\t1920\t1080",
            "peer\tdisp1\t1\t0\t1920\t1080\t120",
            "peer\tdisp1\t1\t0\t1920\t1080\t120\t1",
            "peer\tdisp1\t1\t0\t1920\t1080\t120\t1\t1",
        ] {
            let (dev, p) = parse_vdisp_pref_line(legacy).unwrap();
            assert_eq!(dev, "peer");
            assert!(!p.remember_vdisplays);
            assert!(p.remembered_vdisplays.is_empty());
            assert!(p.monitor_dpi.is_empty());
            assert!(!p.remember_monitor_dpi);
        }

        let specs = vec![
            VdisplaySpec { width: 2560, height: 1440, hz: 120, dpi_percent: 150 },
            VdisplaySpec { width: 1920, height: 1080, hz: 60, dpi_percent: 0 },
        ];
        let pref = VdisplayPref {
            last_display_id: "id-1".into(),
            remember_vdisplays: true,
            remembered_vdisplays: specs.clone(),
            monitor_dpi: BTreeMap::from([("panel\\with\ttab".into(), 225)]),
            remember_monitor_dpi: true,
            ..Default::default()
        };
        let line = format_vdisp_pref_line("peer", &pref);
        assert_eq!(parse_vdisp_pref_line(&line), Some(("peer", pref)));

        // Toggle ON with empty list must survive trim_end() on trailing tab.
        let empty_on = VdisplayPref { remember_vdisplays: true, ..Default::default() };
        let line = format_vdisp_pref_line("peer", &empty_on);
        assert_eq!(parse_vdisp_pref_line(&line), Some(("peer", empty_on)));

        // Cap at MAX_REMEMBERED_VDISPLAYS and skip malformed entries.
        let raw = "1920x1080@60:100,bad,2560x1440@120:125,1280x720@60:100,3840x2160@60:200,1920x1080@144:100";
        assert_eq!(parse_remembered_vdisplays(raw).len(), crate::proto::MAX_REMEMBERED_VDISPLAYS);
    }

    #[test]
    fn lines_round_trip() {
        for c in [
            Choice::default(),
            Choice { res: Res::Native, fps: 144, mbps: 80, sharp: true, relay_only: false, scale_mode: ScaleMode::Fill, adaptive: AdaptiveChoice::Aggressive, hdr: HdrChoice::On, codec: CodecChoice::Av1, vrr_low_latency: true },
            Choice { res: Res::Short(1440), fps: 240, mbps: 150, sharp: true, relay_only: false, scale_mode: ScaleMode::Stretch, adaptive: AdaptiveChoice::Conservative, hdr: HdrChoice::Off, codec: CodecChoice::Hevc, vrr_low_latency: false },
            Choice { res: Res::Short(1080), fps: 30, mbps: 5, sharp: false, relay_only: true, scale_mode: ScaleMode::Fit, adaptive: AdaptiveChoice::Off, hdr: HdrChoice::Auto, codec: CodecChoice::H264, vrr_low_latency: true },
        ] {
            let line = c.line("abc");
            assert_eq!(Choice::parse(&line), Some(("abc", c)), "{line}");
        }
        assert_eq!(Choice::parse("abc\t100\t60\t0"), None, "no such resolution");
        assert_eq!(Choice::parse("abc\tauto\t60"), None);
        let auto = Choice::default();
        assert_eq!(Choice::parse("abc\tauto\t0\t0"), Some(("abc", auto)));
        let before_sharp = Choice { res: Res::Short(720), fps: 30, mbps: 5, ..auto };
        assert_eq!(Choice::parse("abc\t720\t30\t5"), Some(("abc", before_sharp)));
        let before_line = Choice { sharp: true, ..before_sharp };
        assert_eq!(Choice::parse("abc\t720\t30\t5\t1"), Some(("abc", before_line)));
        assert_eq!(Choice::parse("abc\t720\t30\t5\t1\t2"), None);
        assert_eq!(Choice::parse("abc\t720\t30\t5\t1\t0\tinvalid"), None);
    }

    #[test]
    fn a_picture_from_another_window_leaves_the_route_alone() {
        let mine = Choice {
            res: Res::Short(1080),
            fps: 60,
            mbps: 20,
            sharp: true,
            relay_only: true,
            scale_mode: ScaleMode::Fit,
            adaptive: AdaptiveChoice::Balanced,
            hdr: HdrChoice::Auto,
            codec: CodecChoice::Auto,
            vrr_low_latency: true,
        };
        assert!(!takes(&mine, &mine));
        assert!(!takes(&mine, &Choice { relay_only: false, ..mine }), "线路 is each window's own");
        assert!(takes(&mine, &Choice { fps: 30, ..mine }));
        assert!(takes(&mine, &Choice { sharp: false, ..mine }));
        assert!(takes(&mine, &Choice { res: Res::Native, ..mine }));
        assert!(takes(&mine, &Choice { mbps: 5, ..mine }));
        assert!(takes(&mine, &Choice { scale_mode: ScaleMode::Fill, ..mine }));
    }

    #[test]
    fn what_the_host_is_asked_for() {
        let screen = Screen { size: (2560, 1440), hz: 165, dpi_percent: 100 };
        let q = Choice::default().quality(screen);
        assert_eq!((q.fit_w, q.fit_h, q.short, q.fps, q.kbps, q.yuv444, q.auto_fps), (2560, 1440, 0, 165, 0, false, true));
        let q = Choice { res: Res::Short(720), fps: 30, mbps: 10, sharp: true, relay_only: false, scale_mode: ScaleMode::Fit, adaptive: AdaptiveChoice::Balanced, hdr: HdrChoice::Auto, codec: CodecChoice::Auto, vrr_low_latency: true }.quality(screen);
        assert_eq!((q.fit_w, q.fit_h, q.short, q.fps, q.kbps, q.yuv444, q.auto_fps), (0, 0, 720, 30, 10_000, true, false));
        let q = Choice { res: Res::Native, fps: 120, ..Choice::default() }.quality(screen);
        assert_eq!((q.fit_w, q.fit_h, q.short, q.auto_fps), (0, 0, 0, false));
    }

    #[test]
    fn follow_vdisplay_preserves_controller_resolution_and_aspect_ratio() {
        // Exact 16:10, 3:2, 21:9, and portrait screens pass through 1:1.
        assert_eq!(fit_vdisplay_dimensions(2560, 1600), (2560, 1600));
        assert_eq!(fit_vdisplay_dimensions(2880, 1800), (2880, 1800));
        assert_eq!(fit_vdisplay_dimensions(2880, 1920), (2880, 1920));
        assert_eq!(fit_vdisplay_dimensions(3440, 1440), (3440, 1440));
        assert_eq!(fit_vdisplay_dimensions(1080, 2400), (1080, 2400));

        // 4K 16:10 (3840x2400) scales proportionally to 3456x2160 (exact 16:10),
        // never mangled into 3840x2160 (16:9).
        assert_eq!(fit_vdisplay_dimensions(3840, 2400), (3456, 2160));
        // 5K 16:9 scales proportionally to 3840x2160.
        assert_eq!(fit_vdisplay_dimensions(5120, 2880), (3840, 2160));
        // 5K 32:9 scales proportionally to 3840x1080.
        assert_eq!(fit_vdisplay_dimensions(5120, 1440), (3840, 1080));
        // Small 3:2 scales up proportionally to 1280x852.
        assert_eq!(fit_vdisplay_dimensions(1200, 800), (1280, 852));

        let spec = follow_vdisplay_spec_for_screen(Screen { size: (2560, 1600), hz: 240, dpi_percent: 150 });
        assert_eq!((spec.width, spec.height, spec.hz, spec.dpi_percent), (2560, 1600, 240, 150));
    }

    #[test]
    fn auto_frame_rate_follows_the_screen() {
        let auto = Choice::default();
        assert_eq!(auto.fps_on(Screen { size: (2880, 1920), hz: 120, dpi_percent: 100 }), 120);
        assert_eq!(auto.fps_on(Screen { size: (1920, 1080), hz: 59, dpi_percent: 100 }), 59);
        assert_eq!(auto.fps_on(Screen { size: (2560, 1440), hz: 240, dpi_percent: 100 }), 240, "native 240 Hz");
        assert_eq!(auto.fps_on(Screen { size: (1920, 1080), hz: 360, dpi_percent: 100 }), 240, "at most the menu's highest");
        assert_eq!(auto.fps_on(Screen { size: (1920, 1080), hz: 0, dpi_percent: 100 }), 60, "unknown");
        assert_eq!(auto.fps_on(Screen { size: (1920, 1080), hz: 1, dpi_percent: 100 }), 60, "the hardware's default");
        let fixed = Choice { fps: 30, ..auto };
        assert_eq!(fixed.fps_on(Screen { size: (1920, 1080), hz: 120, dpi_percent: 100 }), 30);
    }
}
