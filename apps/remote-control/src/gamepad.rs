//! Virtual XInput gamepad host (ViGEmBus) and ultra-low-latency physical gamepad viewer.
//!
//! Host side (`GamepadHost` + `GamepadHostThread`): runs on a dedicated
//! `THREAD_PRIORITY_HIGHEST` OS thread completely decoupled from `SendInput`
//! and window enumeration, consumes both zero-HOL-blocking `T_GAMEPAD` QUIC
//! datagrams and sequenced reliable edge backups (`Msg::GamepadStateSeq`),
//! enforces wrap-safe monotonic sequence ordering per slot, coalesces analog
//! bursts while preserving every discrete button/mask transition, and forwards
//! dual-motor rumble notifications back to the viewer.
//!
//! Viewer side (`GamepadViewer`): polls local Windows XInput controllers via
//! native `XInputGetState`/`XInputSetState` at **1000 Hz** (`1 ms` high-res
//! waitable timer + `THREAD_PRIORITY_HIGHEST`) with raw hardware stick/trigger
//! passthrough (zero double deadzone) and non-blocking rumble, falling back to
//! `gilrs` automatically for non-XInput HID/DirectInput pads (DualSense,
//! DualShock, Switch Pro). Sends every change immediately as a 19-byte QUIC
//! unreliable datagram (`T_GAMEPAD`) when supported, plus a sequenced reliable
//! backup on button/mask transitions so buttons never stick under packet loss.

use std::collections::VecDeque;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use bytes::Bytes;
use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Repeat, Ticks};
use gilrs::{Axis, Button, GamepadId, Gilrs};
use iroh::endpoint::Connection;
use rc_stream::wire::GamepadDatagram;
use tokio::sync::mpsc;
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, GetCurrentThread, SetThreadPriority, SetWaitableTimer,
    THREAD_PRIORITY_HIGHEST, WaitForSingleObject,
};
use windows::core::{PCWSTR, s, w};

use crate::log;
use crate::proto::{
    GDRIVER_NOT_INSTALLED, GP_A, GP_B, GP_BACK, GP_DPAD_DOWN, GP_DPAD_LEFT, GP_DPAD_RIGHT,
    GP_DPAD_UP, GP_GUIDE, GP_LB, GP_LTHUMB, GP_RB, GP_RTHUMB, GP_START, GP_X, GP_Y, GamepadState,
    MAX_GAMEPAD_SLOTS, Msg,
};
use crate::view::CtrlTx;

/// Official ViGEmBus v1.22.0 installer from Nefarius GitHub releases.
pub const VIGEMBUS_INSTALLER_URL: &str =
    "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe";

/// Symmetric stick deadzone (±5%).
#[cfg(test)]
pub const STICK_DEADZONE: f32 = 0.05;

/// Minimum interval for strength changes while the motors are running (~60 Hz).
const RUMBLE_THROTTLE: Duration = Duration::from_millis(16);

/// Re-emit sustained non-zero rumble before the viewer's 5 s effect expires.
const RUMBLE_KEEPALIVE: Duration = Duration::from_secs(3);

/// Viewer active gamepad polling interval: 1000 Hz (`1 ms`) via high-res timer.
const POLL_ACTIVE_US: i64 = 1_000;
/// Viewer idle/unfocused polling interval (`16 ms`) to minimize CPU/battery wakeups.
const POLL_IDLE_US: i64 = 16_000;
/// Rest-zone noise filter for raw XInput sticks: ignores ±128 LSB micro-jitter
/// only when a stick is within ±1024 of center, preserving 100% raw sensitivity
/// for all real movements with zero double deadzone.
const XINPUT_REST_ZONE: i32 = 1024;
const XINPUT_REST_DELTA: i32 = 128;
/// Tight deadzone used only for non-XInput `gilrs` fallback controllers.
const GILRS_LIVE_DEADZONE: f32 = 0.015;
const CREATE_WAITABLE_TIMER_HIGH_RESOLUTION: u32 = 0x0000_0002;
const TIMER_ALL_ACCESS: u32 = 0x001F_0003;

/// Wrap-safe monotonic sequence comparison for per-slot gamepad packets.
pub fn seq_is_newer(seq: u32, last: Option<u32>) -> bool {
    match last {
        None => true,
        Some(prev) => (seq.wrapping_sub(prev) as i32) > 0,
    }
}

/// Returns `true` when `next` represents a meaningful state change relative to
/// `prev`, suppressing sub-0.4% center-rest potentiometer chatter on raw XInput
/// sticks while letting every button/trigger/real deflection pass at 1000 Hz.
pub fn xinput_state_changed(prev: Option<GamepadState>, next: GamepadState) -> bool {
    let Some(p) = prev else { return true };
    if p.slot != next.slot
        || p.active_mask != next.active_mask
        || p.buttons != next.buttons
        || p.lt != next.lt
        || p.rt != next.rt
    {
        return true;
    }
    let axis_changed = |a: i16, b: i16| -> bool {
        if a == b {
            return false;
        }
        let (ai, bi) = (i32::from(a), i32::from(b));
        if ai.abs() < XINPUT_REST_ZONE && bi.abs() < XINPUT_REST_ZONE {
            (ai - bi).abs() >= XINPUT_REST_DELTA
        } else {
            true
        }
    };
    axis_changed(p.lx, next.lx)
        || axis_changed(p.ly, next.ly)
        || axis_changed(p.rx, next.rx)
        || axis_changed(p.ry, next.ry)
}

fn boost_thread_priority() {
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
}

struct HighResPacer {
    timer: Option<HANDLE>,
}

impl HighResPacer {
    fn new() -> Self {
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
            .ok()
        };
        Self { timer }
    }

    fn wait_us(&self, us: i64) {
        if let Some(h) = self.timer {
            let due = -(us.max(250) * 10); // negative = relative time in 100 ns units
            unsafe {
                if SetWaitableTimer(h, &due, 0, None, None, false).is_ok() {
                    let _ = WaitForSingleObject(h, 100);
                    return;
                }
            }
        }
        std::thread::sleep(Duration::from_micros(us.max(1_000) as u64));
    }
}

impl Drop for HighResPacer {
    fn drop(&mut self) {
        if let Some(h) = self.timer.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

#[repr(C)]
#[derive(Default, Copy, Clone)]
struct RawXInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Default, Copy, Clone)]
struct RawXInputState {
    packet_number: u32,
    gamepad: RawXInputGamepad,
}

#[repr(C)]
#[derive(Default, Copy, Clone)]
struct RawXInputVibration {
    left_motor_speed: u16,
    right_motor_speed: u16,
}

type XInputGetStateFn = unsafe extern "system" fn(u32, *mut RawXInputState) -> u32;
type XInputSetStateFn = unsafe extern "system" fn(u32, *mut RawXInputVibration) -> u32;

struct NativeXInput {
    get_state: XInputGetStateFn,
    set_state: XInputSetStateFn,
}

impl NativeXInput {
    fn load() -> Option<Self> {
        unsafe {
            let lib = LoadLibraryW(w!("xinput1_4.dll"))
                .or_else(|_| LoadLibraryW(w!("xinput9_1_0.dll")))
                .ok()?;
            let get_ptr = GetProcAddress(lib, s!("XInputGetState"))?;
            let set_ptr = GetProcAddress(lib, s!("XInputSetState"))?;
            Some(Self {
                get_state: std::mem::transmute::<_, XInputGetStateFn>(get_ptr),
                set_state: std::mem::transmute::<_, XInputSetStateFn>(set_ptr),
            })
        }
    }

    fn poll(&self, slot: u32) -> Option<RawXInputState> {
        let mut st = RawXInputState::default();
        if unsafe { (self.get_state)(slot, &mut st) } == 0 {
            Some(st)
        } else {
            None
        }
    }

    fn set_rumble(&self, slot: u32, large_motor: u8, small_motor: u8) {
        let mut vib = RawXInputVibration {
            left_motor_speed: u16::from(large_motor) * 257,
            right_motor_speed: u16::from(small_motor) * 257,
        };
        unsafe {
            let _ = (self.set_state)(slot, &mut vib);
        }
    }
}

/// Normalizes a stick axis for non-XInput `gilrs` live polling with a minimal
/// deadzone (`GILRS_LIVE_DEADZONE`) so games keep crisp micro-aim responsiveness.
fn normalize_axis_low_dz(raw: f32) -> i16 {
    if !raw.is_finite() {
        return 0;
    }
    let clamped = raw.clamp(-1.0, 1.0);
    let abs = clamped.abs();
    if abs < GILRS_LIVE_DEADZONE {
        return 0;
    }
    let scaled = ((abs - GILRS_LIVE_DEADZONE) / (1.0 - GILRS_LIVE_DEADZONE)).clamp(0.0, 1.0);
    let signed = scaled.copysign(clamped);
    if signed >= 0.0 {
        (signed * 32767.0).round().clamp(0.0, 32767.0) as i16
    } else {
        (signed * 32768.0).round().clamp(-32768.0, 0.0) as i16
    }
}

/// Brief grace before unplugging virtual controllers on focus loss while sibling
/// display windows exist, absorbing cross-process focus transitions.
const SIBLING_UNFOCUS_GRACE: Duration = Duration::from_millis(80);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusDecision {
    Forward { force_resync: bool },
    Hold,
    Release,
    Idle,
}

#[derive(Default)]
struct FocusGate {
    active: bool,
    lost_since: Option<Instant>,
    last_epoch: u64,
}

impl FocusGate {
    fn step(
        &mut self,
        focused: bool,
        host_ready: bool,
        has_siblings: bool,
        resync_epoch: u64,
        now: Instant,
    ) -> FocusDecision {
        if focused && host_ready {
            self.lost_since = None;
            let force_resync = self.active && resync_epoch != self.last_epoch;
            self.last_epoch = resync_epoch;
            self.active = true;
            return FocusDecision::Forward { force_resync };
        }
        if !self.active {
            self.lost_since = None;
            self.last_epoch = resync_epoch;
            return FocusDecision::Idle;
        }
        if !host_ready || !has_siblings {
            self.active = false;
            self.lost_since = None;
            self.last_epoch = resync_epoch;
            return FocusDecision::Release;
        }
        let since = *self.lost_since.get_or_insert(now);
        if now.duration_since(since) >= SIBLING_UNFOCUS_GRACE {
            self.active = false;
            self.lost_since = None;
            self.last_epoch = resync_epoch;
            FocusDecision::Release
        } else {
            FocusDecision::Hold
        }
    }
}

/// Windows `CREATE_NO_WINDOW` process creation flag.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Guards against concurrent ViGEmBus driver installations.
static DRIVER_INSTALLING: AtomicBool = AtomicBool::new(false);

/// Returns `true` if a ViGEmBus installation is currently running.
pub fn is_driver_installing() -> bool {
    DRIVER_INSTALLING.load(Ordering::Acquire)
}

/// Probes whether the ViGEmBus kernel driver is installed and reachable.
pub fn driver_installed() -> bool {
    Client::connect().is_ok()
}

struct InstallGuard;

impl Drop for InstallGuard {
    fn drop(&mut self) {
        DRIVER_INSTALLING.store(false, Ordering::Release);
    }
}

/// Downloads and silently installs the official ViGEmBus driver.
///
/// Idempotent: returns `Ok(())` immediately if ViGEmBus is already installed.
/// When running elevated (e.g. as a Windows service or Administrator), runs the
/// installer silently with `/qn /norestart`. Otherwise invokes `ShellExecuteW`
/// with the `runas` verb to prompt UAC and waits for the driver to appear.
pub async fn install_driver() -> Result<()> {
    if driver_installed() {
        log!("gamepad: ViGEmBus driver is already installed");
        return Ok(());
    }
    if DRIVER_INSTALLING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        bail!("ViGEmBus driver installation is already in progress");
    }
    let _guard = InstallGuard;

    let tls = rc_relay::tls::ca()
        .client_config(iroh_relay::tls::default_provider())
        .context("TLS setup for ViGEmBus download")?;
    let http = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(format!("remote-control/{}", crate::update::APP_VERSION))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .build()
        .context("build HTTP client")?;

    log!("gamepad: downloading ViGEmBus installer from {VIGEMBUS_INSTALLER_URL}");
    let resp = http
        .get(VIGEMBUS_INSTALLER_URL)
        .send()
        .await
        .context("download ViGEmBus installer")?
        .error_for_status()
        .context("ViGEmBus download HTTP error")?;
    let bytes = resp.bytes().await.context("read ViGEmBus installer body")?;
    if bytes.is_empty() {
        bail!("downloaded ViGEmBus installer is empty");
    }

    let exe_path: PathBuf = std::env::temp_dir().join(format!(
        "ViGEmBus_1.22.0_x64_x86_arm64_{}.exe",
        std::process::id()
    ));
    tokio::task::spawn_blocking({
        let exe_path = exe_path.clone();
        move || std::fs::write(&exe_path, &bytes).context("write ViGEmBus installer to temp dir")
    })
    .await
    .context("write installer task panicked")??;

    let elevated = crate::vdisplay_driver::is_elevated();
    let run_res = tokio::task::spawn_blocking({
        let exe_path = exe_path.clone();
        move || -> Result<()> {
            if elevated {
                log!("gamepad: running ViGEmBus installer silently (/qn /norestart)");
                let status = std::process::Command::new(&exe_path)
                    .args(["/qn", "/norestart"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .context("launch ViGEmBus installer")?;
                let code = status.code().unwrap_or(-1);
                // 0 = success, 3010 = success (reboot recommended)
                if code != 0 && code != 3010 {
                    bail!("ViGEmBus installer exited with code {code}");
                }
            } else {
                log!("gamepad: launching ViGEmBus installer via ShellExecuteW (runas)");
                launch_elevated_installer(&exe_path)?;
            }

            let wait_secs = if elevated { 10 } else { 30 };
            let deadline = Instant::now() + Duration::from_secs(wait_secs);
            while Instant::now() < deadline {
                if driver_installed() {
                    log!("gamepad: ViGEmBus driver installed and ready");
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            bail!("ViGEmBus installer finished but driver is not responding yet")
        }
    })
    .await
    .context("ViGEmBus install task panicked")?;

    let _ = std::fs::remove_file(&exe_path);
    run_res
}

fn launch_elevated_installer(exe_path: &std::path::Path) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_HIDE};
    use windows::core::PCWSTR;

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let verb = wide(OsStr::new("runas"));
    let file = wide(exe_path.as_os_str());
    let params = wide(OsStr::new("/qn /norestart"));
    let r = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    if (r.0 as isize) <= 32 {
        return Err(anyhow!(
            "ShellExecuteW(runas) failed ({})",
            r.0 as isize
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Axis / trigger / button normalization helpers
// ---------------------------------------------------------------------------

/// Normalizes a stick axis in `[-1.0, 1.0]` to XInput `i16` (`-32768..=32767`)
/// with a symmetric ±5% deadzone and smooth rescaling outside the deadzone.
#[cfg(test)]
pub fn normalize_axis(raw: f32) -> i16 {
    if !raw.is_finite() {
        return 0;
    }
    let clamped = raw.clamp(-1.0, 1.0);
    let abs = clamped.abs();
    if abs < STICK_DEADZONE {
        return 0;
    }
    let scaled = ((abs - STICK_DEADZONE) / (1.0 - STICK_DEADZONE)).clamp(0.0, 1.0);
    let signed = scaled.copysign(clamped);
    if signed >= 0.0 {
        (signed * 32767.0).round().clamp(0.0, 32767.0) as i16
    } else {
        (signed * 32768.0).round().clamp(-32768.0, 0.0) as i16
    }
}

/// Normalizes a trigger value in `[0.0, 1.0]` to XInput `u8` (`0..=255`).
pub fn normalize_trigger(raw: f32) -> u8 {
    if !raw.is_finite() {
        return 0;
    }
    (raw.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Maps a single `gilrs::Button` to its XInput `GP_*` bitmask bit (or `0` if unmapped).
pub fn map_button_bit(btn: Button) -> u16 {
    match btn {
        Button::DPadUp => GP_DPAD_UP,
        Button::DPadDown => GP_DPAD_DOWN,
        Button::DPadLeft => GP_DPAD_LEFT,
        Button::DPadRight => GP_DPAD_RIGHT,
        Button::Start => GP_START,
        Button::Select => GP_BACK,
        Button::LeftThumb => GP_LTHUMB,
        Button::RightThumb => GP_RTHUMB,
        Button::LeftTrigger => GP_LB,
        Button::RightTrigger => GP_RB,
        Button::Mode => GP_GUIDE,
        Button::South => GP_A,
        Button::East => GP_B,
        Button::West => GP_X,
        Button::North => GP_Y,
        _ => 0,
    }
}

/// Builds an XInput `GP_*` button bitmask from an iterator of pressed `gilrs::Button`s.
pub fn buttons_from_iter(buttons: impl IntoIterator<Item = Button>) -> u16 {
    buttons.into_iter().fold(0u16, |mask, b| mask | map_button_bit(b))
}

const MAPPED_BUTTONS: [Button; 15] = [
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
    Button::Start,
    Button::Select,
    Button::LeftThumb,
    Button::RightThumb,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::Mode,
    Button::South,
    Button::East,
    Button::West,
    Button::North,
];

// ---------------------------------------------------------------------------
// Host-side virtual gamepad manager (ViGEmBus)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RumbleGate {
    last_sent: Option<((u8, u8), Instant)>,
}

impl RumbleGate {
    fn should_send(&mut self, motors: (u8, u8), now: Instant) -> bool {
        if let Some((last, sent_at)) = self.last_sent {
            if last == motors {
                if motors == (0, 0) || now.duration_since(sent_at) < RUMBLE_KEEPALIVE {
                    return false;
                }
            } else if last != (0, 0) && motors != (0, 0) && now.duration_since(sent_at) < RUMBLE_THROTTLE {
                // Preserve both edges of a pulse. XInput may send the start only once.
                return false;
            }
        }
        self.last_sent = Some((motors, now));
        true
    }
}

struct VirtualSlot {
    target: Xbox360Wired<Arc<Client>>,
    notif_thread: Option<std::thread::JoinHandle<()>>,
}

impl VirtualSlot {
    fn unplug_and_join(mut self) {
        let _ = self.target.update(&XGamepad::default());
        let _ = self.target.unplug();
        drop(self.target);
        if let Some(handle) = self.notif_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Manages up to 4 virtual Xbox 360 controllers via ViGEmBus on the host.
pub struct GamepadHost {
    client: Option<Arc<Client>>,
    slots: [Option<VirtualSlot>; MAX_GAMEPAD_SLOTS],
    rumble_tx: mpsc::UnboundedSender<Msg>,
    driver_missing_notified: bool,
}

impl GamepadHost {
    /// Creates a new idle `GamepadHost`. Does NOT connect to ViGEmBus until the
    /// first active `GamepadState` arrives.
    pub fn new(rumble_tx: mpsc::UnboundedSender<Msg>) -> Self {
        Self {
            client: None,
            slots: [None, None, None, None],
            rumble_tx,
            driver_missing_notified: false,
        }
    }

    /// Resets the one-shot missing-driver notification flag (e.g. after a
    /// driver installation completes).
    pub fn reset_driver_notice(&mut self) {
        self.driver_missing_notified = false;
    }

    /// Returns how many virtual controller slots are currently plugged in.
    #[cfg(test)]
    pub fn active_slot_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Reconciles active slots and applies a `GamepadState` snapshot.
    pub fn apply(&mut self, state: GamepadState) {
        let active_mask = state.active_mask & 0x0F;

        // If no slots are active, never lazily connect to ViGEmBus; just unplug
        // any previously active slots.
        if active_mask == 0 {
            self.reconcile_unplug_only(0);
            return;
        }

        if self.client.is_none() {
            match Client::connect() {
                Ok(c) => {
                    log!("gamepad: connected to ViGEmBus driver");
                    self.client = Some(Arc::new(c));
                    self.driver_missing_notified = false;
                }
                Err(e) => {
                    if !self.driver_missing_notified {
                        self.driver_missing_notified = true;
                        log!("gamepad: ViGEmBus driver unavailable: {e:?}");
                        let _ = self.rumble_tx.send(Msg::GamepadDriverStatus {
                            status: GDRIVER_NOT_INSTALLED,
                            error: format!("ViGEmBus driver not installed ({e:?})"),
                        });
                    }
                    return;
                }
            }
        }

        // First unplug any slots cleared in `active_mask`.
        self.reconcile_unplug_only(active_mask);

        // Plug in any newly active slots.
        let Some(client) = self.client.clone() else {
            return;
        };
        for slot_idx in 0..MAX_GAMEPAD_SLOTS {
            let want = (active_mask & (1u8 << slot_idx)) != 0;
            if want && self.slots[slot_idx].is_none() {
                match Self::plug_slot(&client, slot_idx as u8, self.rumble_tx.clone()) {
                    Ok(vslot) => {
                        log!("gamepad: plugged in virtual Xbox 360 controller slot {slot_idx}");
                        self.slots[slot_idx] = Some(vslot);
                    }
                    Err(e) => {
                        log!("gamepad: failed to plug in slot {slot_idx}: {e:#}");
                    }
                }
            }
        }

        // Update the target slot state.
        let idx = state.slot as usize;
        if idx < MAX_GAMEPAD_SLOTS
            && let Some(vslot) = self.slots[idx].as_mut()
        {
            let report = XGamepad {
                buttons: XButtons(state.buttons),
                left_trigger: state.lt,
                right_trigger: state.rt,
                thumb_lx: state.lx,
                thumb_ly: state.ly,
                thumb_rx: state.rx,
                thumb_ry: state.ry,
            };
            if let Err(e) = vslot.target.update(&report) {
                log!("gamepad: slot {idx} update failed: {e:?}");
            }
        }
    }

    fn reconcile_unplug_only(&mut self, active_mask: u8) {
        for slot_idx in 0..MAX_GAMEPAD_SLOTS {
            let want = (active_mask & (1u8 << slot_idx)) != 0;
            if !want && let Some(vslot) = self.slots[slot_idx].take() {
                log!("gamepad: unplugging virtual Xbox 360 controller slot {slot_idx}");
                vslot.unplug_and_join();
            }
        }
    }

    fn plug_slot(
        client: &Arc<Client>,
        slot: u8,
        rumble_tx: mpsc::UnboundedSender<Msg>,
    ) -> Result<VirtualSlot> {
        let mut target = Xbox360Wired::new(client.clone(), TargetId::XBOX360_WIRED);
        target
            .plugin()
            .map_err(|e| anyhow!("ViGEm plugin failed: {e:?}"))?;
        target
            .wait_ready()
            .map_err(|e| anyhow!("ViGEm wait_ready failed: {e:?}"))?;

        let notif_thread = match target.request_notification() {
            Ok(req) => {
                let mut gate = RumbleGate::default();
                Some(req.spawn_thread(move |_reqn, notif| {
                    let motors = (notif.large_motor, notif.small_motor);
                    if !gate.should_send(motors, Instant::now()) {
                        return;
                    }
                    let _ = rumble_tx.send(Msg::GamepadRumble {
                        slot,
                        large_motor: notif.large_motor,
                        small_motor: notif.small_motor,
                    });
                }))
            }
            Err(e) => {
                log!("gamepad: slot {slot} rumble notification unavailable: {e:?}");
                None
            }
        };

        Ok(VirtualSlot {
            target,
            notif_thread,
        })
    }

    /// Zeroes out and unplugs all virtual controllers.
    pub fn release_all(&mut self) {
        for slot_idx in 0..MAX_GAMEPAD_SLOTS {
            if let Some(vslot) = self.slots[slot_idx].take() {
                log!("gamepad: releasing virtual Xbox 360 controller slot {slot_idx}");
                vslot.unplug_and_join();
            }
        }
    }
}

impl Drop for GamepadHost {
    fn drop(&mut self) {
        self.release_all();
    }
}

// ---------------------------------------------------------------------------
// Dedicated high-priority host thread (`GamepadHostThread`)
// ---------------------------------------------------------------------------

const MAX_PENDING_GAMEPAD_UPDATES: usize = 32;

#[derive(Default)]
struct GamepadHostMailbox {
    queue: VecDeque<GamepadState>,
    last_seq: [Option<u32>; MAX_GAMEPAD_SLOTS],
    release_all: bool,
    reset_notice: bool,
    stop: bool,
}

impl GamepadHostMailbox {
    /// Accepts a state update with optional monotonic sequence number.
    /// Coalesces consecutive analog-only updates for the same slot while
    /// preserving every discrete `buttons` / `active_mask` transition.
    fn push(&mut self, seq: Option<u32>, state: GamepadState) -> bool {
        let slot = usize::from(state.slot.min((MAX_GAMEPAD_SLOTS - 1) as u8));
        if let Some(s) = seq {
            if !seq_is_newer(s, self.last_seq[slot]) {
                return false;
            }
            self.last_seq[slot] = Some(s);
        }
        // If the most recent queued update for this slot has identical discrete
        // buttons and active_mask, overwrite it in-place so analog sticks never
        // queue stale backlog behind ViGEmBus updates.
        if let Some(existing) = self.queue.iter_mut().rev().find(|g| g.slot == state.slot)
            && existing.buttons == state.buttons
            && existing.active_mask == state.active_mask
        {
            *existing = state;
            return true;
        }
        if self.queue.len() >= MAX_PENDING_GAMEPAD_UPDATES {
            self.queue.pop_front();
        }
        self.queue.push_back(state);
        true
    }

    fn request_release_all(&mut self) {
        self.queue.clear();
        self.last_seq = [None; MAX_GAMEPAD_SLOTS];
        self.release_all = true;
    }
}

/// Runs `GamepadHost` on its own `THREAD_PRIORITY_HIGHEST` OS thread so ViGEmBus
/// updates never stall behind `SendInput`, touch hover sleeps, or `winlist::enumerate`.
pub struct GamepadHostThread {
    shared: Arc<(Mutex<GamepadHostMailbox>, Condvar)>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl GamepadHostThread {
    pub fn spawn(rumble_tx: mpsc::UnboundedSender<Msg>) -> Result<Arc<Self>> {
        let shared = Arc::new((Mutex::new(GamepadHostMailbox::default()), Condvar::new()));
        let bg = shared.clone();
        let handle = std::thread::Builder::new()
            .name("gamepad-host".into())
            .spawn(move || {
                boost_thread_priority();
                let mut host = GamepadHost::new(rumble_tx);
                let (lock, cv) = &*bg;
                loop {
                    let (do_release, do_reset, batch, stop) = {
                        let mut m = lock.lock().unwrap();
                        while !m.stop && !m.release_all && !m.reset_notice && m.queue.is_empty() {
                            m = cv.wait(m).unwrap();
                        }
                        let do_release = std::mem::take(&mut m.release_all);
                        let do_reset = std::mem::take(&mut m.reset_notice);
                        let batch: Vec<GamepadState> = m.queue.drain(..).collect();
                        let stop = m.stop;
                        (do_release, do_reset, batch, stop)
                    };
                    if do_reset {
                        host.reset_driver_notice();
                    }
                    if do_release {
                        host.release_all();
                    }
                    for state in batch {
                        host.apply(state);
                    }
                    if stop {
                        break;
                    }
                }
                host.release_all();
            })
            .context("spawn gamepad-host thread")?;
        Ok(Arc::new(Self {
            shared,
            thread: Mutex::new(Some(handle)),
        }))
    }

    pub fn apply_seq(&self, seq: Option<u32>, state: GamepadState) {
        let (lock, cv) = &*self.shared;
        let mut m = lock.lock().unwrap();
        if m.push(seq, state) {
            cv.notify_one();
        }
    }

    pub fn release_all(&self) {
        let (lock, cv) = &*self.shared;
        let mut m = lock.lock().unwrap();
        m.request_release_all();
        cv.notify_one();
    }

    pub fn reset_driver_notice(&self) {
        let (lock, cv) = &*self.shared;
        let mut m = lock.lock().unwrap();
        m.reset_notice = true;
        cv.notify_one();
    }
}

impl Drop for GamepadHostThread {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.shared;
            let mut m = lock.lock().unwrap();
            m.stop = true;
            m.queue.clear();
            cv.notify_all();
        }
        if let Some(h) = self.thread.lock().unwrap().take() {
            let _ = h.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Viewer-side ultra-low-latency physical gamepad poller (XInput 1000Hz + gilrs fallback)
// ---------------------------------------------------------------------------

/// Polls physical gamepads on the viewer at 1000 Hz (native XInput fast-path
/// with automatic `gilrs` fallback for non-XInput controllers) and forwards
/// changes via QUIC unreliable datagrams + sequenced reliable edge backups.
pub struct GamepadViewer {
    stop: Arc<AtomicBool>,
    rumble_tx: std::sync::mpsc::Sender<(u8, u8, u8)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl GamepadViewer {
    /// Starts the background 1000 Hz gamepad polling thread.
    pub fn start(
        ctrl_tx: CtrlTx,
        active_conn: Arc<Mutex<Connection>>,
        focused: Arc<AtomicBool>,
        host_ready: Arc<AtomicBool>,
        dgram_ready: Arc<AtomicBool>,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (rumble_tx, rumble_rx) = std::sync::mpsc::channel::<(u8, u8, u8)>();
        let stop_bg = stop.clone();

        let thread = std::thread::Builder::new()
            .name("gamepad-poll".into())
            .spawn(move || {
                boost_thread_priority();
                Self::poll_loop(ctrl_tx, active_conn, focused, host_ready, dgram_ready, stop_bg, rumble_rx);
            })
            .ok();

        Self {
            stop,
            rumble_tx,
            thread,
        }
    }

    /// Forwards an incoming `Msg::GamepadRumble` from the host to the local physical gamepad.
    pub fn rumble(&self, slot: u8, large_motor: u8, small_motor: u8) {
        let _ = self.rumble_tx.send((slot, large_motor, small_motor));
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn poll_loop(
        ctrl_tx: CtrlTx,
        active_conn: Arc<Mutex<Connection>>,
        focused: Arc<AtomicBool>,
        host_ready: Arc<AtomicBool>,
        dgram_ready: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        rumble_rx: std::sync::mpsc::Receiver<(u8, u8, u8)>,
    ) {
        let xinput = NativeXInput::load();
        if xinput.is_some() {
            log!("gamepad-viewer: native XInput 1000 Hz fast-path active (raw hardware passthrough)");
        }
        let mut gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(e) => {
                log!("gamepad-viewer: gilrs fallback unavailable ({e})");
                None
            }
        };
        if xinput.is_none() && gilrs.is_none() {
            log!("gamepad-viewer: no gamepad backend available; physical gamepad forwarding disabled");
            return;
        }

        let pacer = HighResPacer::new();
        let mut gilrs_slots: [Option<GamepadId>; MAX_GAMEPAD_SLOTS] = [None; MAX_GAMEPAD_SLOTS];
        let mut xinput_connected = [false; MAX_GAMEPAD_SLOTS];
        let mut xinput_pkt = [0u32; MAX_GAMEPAD_SLOTS];
        let mut xinput_raw = [RawXInputGamepad::default(); MAX_GAMEPAD_SLOTS];
        let mut last_sent: [Option<GamepadState>; MAX_GAMEPAD_SLOTS] = [None; MAX_GAMEPAD_SLOTS];
        let mut seq_counter = [0u32; MAX_GAMEPAD_SLOTS];
        let mut active_effects: [Option<Effect>; MAX_GAMEPAD_SLOTS] = [None, None, None, None];
        let mut sent_any_active = false;
        let mut focus_gate = FocusGate::default();
        let mut poll_tick: u32 = 0;

        let send_state = |slot_idx: usize,
                          state: GamepadState,
                          prev: Option<GamepadState>,
                          seqs: &mut [u32; MAX_GAMEPAD_SLOTS]| {
            let use_dgram = dgram_ready.load(Ordering::Acquire);
            if !use_dgram {
                let _ = ctrl_tx.send(Msg::GamepadState(state));
                return;
            }
            seqs[slot_idx] = seqs[slot_idx].wrapping_add(1);
            let seq = seqs[slot_idx];
            let dgram = GamepadDatagram {
                seq,
                payload: state.to_bytes(),
            }
            .encode();
            let dgram_ok = {
                let conn = active_conn.lock().unwrap();
                conn.send_datagram(Bytes::copy_from_slice(&dgram)).is_ok()
            };
            // Always send a sequenced reliable backup on discrete button/mask
            // transitions (or if datagram send failed) so buttons can never stick
            // under packet loss while analog motion stays 100% HOL-free.
            let discrete_edge = prev.is_none_or(|p| {
                p.buttons != state.buttons || p.active_mask != state.active_mask
            });
            if discrete_edge || !dgram_ok {
                let _ = ctrl_tx.send(Msg::GamepadStateSeq { seq, state });
            }
        };

        while !stop.load(Ordering::Acquire) {
            poll_tick = poll_tick.wrapping_add(1);
            let (is_focused, has_siblings, resync_epoch) = crate::window::gamepad_focus_state(&focused);
            let decision = focus_gate.step(
                is_focused,
                host_ready.load(Ordering::Acquire),
                has_siblings,
                resync_epoch,
                Instant::now(),
            );
            let allow_rumble = matches!(decision, FocusDecision::Forward { .. });

            // 1. Poll native XInput slots (0..4). Poll disconnected slots at ~16 Hz
            // to avoid XInputGetState overhead on empty ports while keeping
            // connected controllers at full 1000 Hz!
            let probe_empty = (poll_tick & 63) == 1;
            let mut xinput_mask = 0u8;
            if let Some(xi) = &xinput {
                for slot_idx in 0..MAX_GAMEPAD_SLOTS {
                    if !xinput_connected[slot_idx] && !probe_empty {
                        continue;
                    }
                    match xi.poll(slot_idx as u32) {
                        Some(st) => {
                            if !xinput_connected[slot_idx] {
                                log!("gamepad-viewer: native XInput controller connected on slot {slot_idx}");
                                xinput_connected[slot_idx] = true;
                                xinput_pkt[slot_idx] = st.packet_number.wrapping_sub(1);
                            }
                            if st.packet_number != xinput_pkt[slot_idx] || last_sent[slot_idx].is_none() {
                                xinput_pkt[slot_idx] = st.packet_number;
                                xinput_raw[slot_idx] = st.gamepad;
                            }
                            xinput_mask |= 1u8 << slot_idx;
                        }
                        None => {
                            if xinput_connected[slot_idx] {
                                log!("gamepad-viewer: native XInput slot {slot_idx} disconnected");
                                xinput_connected[slot_idx] = false;
                                last_sent[slot_idx] = None;
                            }
                        }
                    }
                }
            }

            // 2. Poll gilrs fallback for non-XInput pads (DualSense, Switch Pro, DirectInput)
            // when native XInput is not occupying all slots.
            let mut gilrs_mask = 0u8;
            if let Some(g) = gilrs.as_mut() {
                // Drain gilrs events at 1000 Hz when a gilrs pad is active, or ~60 Hz when checking for hotplug.
                let any_gilrs = gilrs_slots.iter().any(Option::is_some);
                if any_gilrs || (poll_tick & 15) == 0 {
                    while g.next_event().is_some() {}
                    for slot_idx in 0..MAX_GAMEPAD_SLOTS {
                        if xinput_connected[slot_idx] {
                            gilrs_slots[slot_idx] = None;
                            active_effects[slot_idx] = None;
                            continue;
                        }
                        if let Some(gid) = gilrs_slots[slot_idx]
                            && !g.gamepad(gid).is_connected()
                        {
                            log!("gamepad-viewer: gilrs slot {slot_idx} disconnected");
                            gilrs_slots[slot_idx] = None;
                            last_sent[slot_idx] = None;
                            active_effects[slot_idx] = None;
                        }
                    }
                    let connected_ids: Vec<GamepadId> = g
                        .gamepads()
                        .filter(|(_, gp)| {
                            if !gp.is_connected() {
                                return false;
                            }
                            // Avoid double-claiming XInput controllers already polled natively.
                            if xinput_mask != 0 {
                                let name = gp.name();
                                if name.contains("XInput") || name.contains("Xbox") {
                                    return false;
                                }
                            }
                            true
                        })
                        .map(|(id, _)| id)
                        .collect();
                    for gid in connected_ids {
                        if gilrs_slots.contains(&Some(gid)) {
                            continue;
                        }
                        if let Some(free_idx) = (0..MAX_GAMEPAD_SLOTS)
                            .find(|&i| !xinput_connected[i] && gilrs_slots[i].is_none())
                        {
                            let name = g.gamepad(gid).name().to_string();
                            log!("gamepad-viewer: assigned gilrs '{name}' to slot {free_idx}");
                            gilrs_slots[free_idx] = Some(gid);
                        }
                    }
                }
                for (i, s) in gilrs_slots.iter().enumerate() {
                    if s.is_some() && !xinput_connected[i] {
                        gilrs_mask |= 1u8 << i;
                    }
                }
            }

            // 3. Process incoming rumble commands (instant non-blocking XInputSetState when native).
            while let Ok((slot, large_motor, small_motor)) = rumble_rx.try_recv() {
                let idx = slot as usize;
                if idx >= MAX_GAMEPAD_SLOTS {
                    continue;
                }
                let (lm, sm) = if allow_rumble { (large_motor, small_motor) } else { (0, 0) };
                if xinput_connected[idx]
                    && let Some(xi) = &xinput
                {
                    xi.set_rumble(idx as u32, lm, sm);
                    continue;
                }
                active_effects[idx] = None;
                if lm == 0 && sm == 0 {
                    continue;
                }
                if let Some(g) = gilrs.as_mut()
                    && let Some(gid) = gilrs_slots[idx]
                    && g.gamepad(gid).is_ff_supported()
                {
                    active_effects[idx] = start_rumble_effect(g, gid, lm, sm);
                }
            }

            // 4. Gate forwarding on window-group focus and host gamepad capability.
            match decision {
                FocusDecision::Release => {
                    if let Some(xi) = &xinput {
                        for i in 0..MAX_GAMEPAD_SLOTS {
                            if xinput_connected[i] {
                                xi.set_rumble(i as u32, 0, 0);
                            }
                        }
                    }
                    for eff in &mut active_effects {
                        *eff = None;
                    }
                    if sent_any_active {
                        send_state(0, GamepadState::default(), last_sent[0], &mut seq_counter);
                        last_sent = [None; MAX_GAMEPAD_SLOTS];
                        sent_any_active = false;
                    }
                    pacer.wait_us(POLL_IDLE_US);
                    continue;
                }
                FocusDecision::Hold => {
                    pacer.wait_us(POLL_ACTIVE_US);
                    continue;
                }
                FocusDecision::Idle => {
                    pacer.wait_us(POLL_IDLE_US);
                    continue;
                }
                FocusDecision::Forward { force_resync } => {
                    if force_resync {
                        last_sent = [None; MAX_GAMEPAD_SLOTS];
                    }
                }
            }

            // 5. Emit change-triggered state snapshots at up to 1000 Hz.
            let active_mask = xinput_mask | gilrs_mask;
            if active_mask == 0 {
                if sent_any_active {
                    send_state(0, GamepadState::default(), last_sent[0], &mut seq_counter);
                    last_sent = [None; MAX_GAMEPAD_SLOTS];
                    sent_any_active = false;
                }
                pacer.wait_us(POLL_IDLE_US);
                continue;
            }

            for slot_idx in 0..MAX_GAMEPAD_SLOTS {
                if xinput_connected[slot_idx] {
                    let g = xinput_raw[slot_idx];
                    let state = GamepadState {
                        slot: slot_idx as u8,
                        active_mask,
                        buttons: g.buttons,
                        lt: g.left_trigger,
                        rt: g.right_trigger,
                        lx: g.thumb_lx,
                        ly: g.thumb_ly,
                        rx: g.thumb_rx,
                        ry: g.thumb_ry,
                    };
                    if xinput_state_changed(last_sent[slot_idx], state) {
                        send_state(slot_idx, state, last_sent[slot_idx], &mut seq_counter);
                        last_sent[slot_idx] = Some(state);
                        sent_any_active = true;
                    }
                } else if let Some(gid) = gilrs_slots[slot_idx]
                    && let Some(g) = gilrs.as_ref()
                {
                    let state = read_gamepad_state_low_dz(&g.gamepad(gid), slot_idx as u8, active_mask);
                    if last_sent[slot_idx] != Some(state) {
                        send_state(slot_idx, state, last_sent[slot_idx], &mut seq_counter);
                        last_sent[slot_idx] = Some(state);
                        sent_any_active = true;
                    }
                }
            }

            pacer.wait_us(POLL_ACTIVE_US);
        }

        // Clean shutdown: stop rumble and clear any active virtual controllers on host.
        if let Some(xi) = &xinput {
            for i in 0..MAX_GAMEPAD_SLOTS {
                if xinput_connected[i] {
                    xi.set_rumble(i as u32, 0, 0);
                }
            }
        }
        drop(active_effects);
        if sent_any_active {
            send_state(0, GamepadState::default(), last_sent[0], &mut seq_counter);
        }
    }
}

impl Drop for GamepadViewer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn read_gamepad_state_low_dz(gp: &gilrs::Gamepad<'_>, slot: u8, active_mask: u8) -> GamepadState {
    let buttons = buttons_from_iter(
        MAPPED_BUTTONS
            .iter()
            .copied()
            .filter(|&b| gp.is_pressed(b)),
    );

    let lt_raw = gp
        .button_data(Button::LeftTrigger2)
        .map(|d| d.value())
        .filter(|&v| v > 0.0)
        .unwrap_or_else(|| {
            let z = gp.value(Axis::LeftZ);
            if z > 0.0 { z } else { 0.0 }
        });
    let rt_raw = gp
        .button_data(Button::RightTrigger2)
        .map(|d| d.value())
        .filter(|&v| v > 0.0)
        .unwrap_or_else(|| {
            let z = gp.value(Axis::RightZ);
            if z > 0.0 { z } else { 0.0 }
        });

    GamepadState {
        slot,
        active_mask,
        buttons,
        lt: normalize_trigger(lt_raw),
        rt: normalize_trigger(rt_raw),
        lx: normalize_axis_low_dz(gp.value(Axis::LeftStickX)),
        ly: normalize_axis_low_dz(gp.value(Axis::LeftStickY)),
        rx: normalize_axis_low_dz(gp.value(Axis::RightStickX)),
        ry: normalize_axis_low_dz(gp.value(Axis::RightStickY)),
    }
}

fn start_rumble_effect(
    gilrs: &mut Gilrs,
    gid: GamepadId,
    large_motor: u8,
    small_motor: u8,
) -> Option<Effect> {
    let duration = Ticks::from_ms(5000);
    let mut builder = EffectBuilder::new();
    if large_motor > 0 {
        builder.add_effect(BaseEffect {
            kind: BaseEffectType::Strong {
                magnitude: u16::from(large_motor) * 257,
            },
            scheduling: Replay {
                play_for: duration,
                ..Default::default()
            },
            envelope: Default::default(),
        });
    }
    if small_motor > 0 {
        builder.add_effect(BaseEffect {
            kind: BaseEffectType::Weak {
                magnitude: u16::from(small_motor) * 257,
            },
            scheduling: Replay {
                play_for: duration,
                ..Default::default()
            },
            envelope: Default::default(),
        });
    }
    let effect = builder
        .repeat(Repeat::For(duration))
        .gamepads(&[gid])
        .finish(gilrs)
        .ok()?;
    let _ = effect.play();
    Some(effect)
}

// ---------------------------------------------------------------------------
// Unit & live host smoke tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_deadzone_and_normalization() {
        // Inside ±5% deadzone -> 0
        assert_eq!(normalize_axis(0.0), 0);
        assert_eq!(normalize_axis(0.049), 0);
        assert_eq!(normalize_axis(-0.049), 0);
        assert_eq!(normalize_axis(f32::NAN), 0);
        assert_eq!(normalize_axis(f32::INFINITY), 0);

        // Full deflection -> XInput extremes
        assert_eq!(normalize_axis(1.0), 32767);
        assert_eq!(normalize_axis(1.5), 32767);
        assert_eq!(normalize_axis(-1.0), -32768);
        assert_eq!(normalize_axis(-1.5), -32768);

        // Midpoint outside deadzone (~0.525 -> ~0.5 scaled -> ~16384)
        let mid_pos = normalize_axis(0.525);
        assert!((16000..=16800).contains(&mid_pos), "mid_pos={mid_pos}");
        let mid_neg = normalize_axis(-0.525);
        assert!((-16800..=-16000).contains(&mid_neg), "mid_neg={mid_neg}");
    }

    #[test]
    fn trigger_normalization() {
        assert_eq!(normalize_trigger(0.0), 0);
        assert_eq!(normalize_trigger(-0.5), 0);
        assert_eq!(normalize_trigger(f32::NAN), 0);
        assert_eq!(normalize_trigger(0.5), 128);
        assert_eq!(normalize_trigger(1.0), 255);
        assert_eq!(normalize_trigger(1.5), 255);
    }

    #[test]
    fn button_bitmask_mapping() {
        assert_eq!(map_button_bit(Button::DPadUp), GP_DPAD_UP);
        assert_eq!(map_button_bit(Button::DPadDown), GP_DPAD_DOWN);
        assert_eq!(map_button_bit(Button::DPadLeft), GP_DPAD_LEFT);
        assert_eq!(map_button_bit(Button::DPadRight), GP_DPAD_RIGHT);
        assert_eq!(map_button_bit(Button::Start), GP_START);
        assert_eq!(map_button_bit(Button::Select), GP_BACK);
        assert_eq!(map_button_bit(Button::LeftThumb), GP_LTHUMB);
        assert_eq!(map_button_bit(Button::RightThumb), GP_RTHUMB);
        assert_eq!(map_button_bit(Button::LeftTrigger), GP_LB);
        assert_eq!(map_button_bit(Button::RightTrigger), GP_RB);
        assert_eq!(map_button_bit(Button::Mode), GP_GUIDE);
        assert_eq!(map_button_bit(Button::South), GP_A);
        assert_eq!(map_button_bit(Button::East), GP_B);
        assert_eq!(map_button_bit(Button::West), GP_X);
        assert_eq!(map_button_bit(Button::North), GP_Y);
        assert_eq!(map_button_bit(Button::Unknown), 0);

        let combo = buttons_from_iter([
            Button::South,
            Button::RightTrigger,
            Button::DPadUp,
            Button::Start,
        ]);
        assert_eq!(combo, GP_A | GP_RB | GP_DPAD_UP | GP_START);
    }

    #[test]
    fn rumble_gate_preserves_start_and_stop_but_throttles_strength_changes() {
        let mut gate = RumbleGate::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(gate.should_send((0, 0), at(0))); // Initial ViGEm notification.
        assert!(gate.should_send((195, 97), at(1)));
        assert!(!gate.should_send((195, 97), at(2)));
        assert!(!gate.should_send((110, 45), at(3)));
        assert!(gate.should_send((0, 0), at(4)));
        assert!(!gate.should_send((0, 0), at(5)));
        assert!(!gate.should_send((0, 0), at(5000))); // Zero never re-emits on keepalive.
        assert!(gate.should_send((195, 97), at(5006)));
        assert!(!gate.should_send((110, 45), at(5021)));
        assert!(gate.should_send((110, 45), at(5022)));
        // Sustained rumble re-emits after RUMBLE_KEEPALIVE (3 s) so long effects never cut off.
        assert!(!gate.should_send((110, 45), at(8021)));
        assert!(gate.should_send((110, 45), at(8022)));
    }

    #[test]
    fn gamepad_host_live_vigem_smoke() {
        if !driver_installed() {
            eprintln!("ViGEmBus driver not installed on this machine; skipping live plug-in smoke test");
            return;
        }
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut host = GamepadHost::new(tx);
        assert_eq!(host.active_slot_count(), 0);

        // Sending active_mask == 0 must stay lazy and plug in nothing.
        host.apply(GamepadState::default());
        assert_eq!(host.active_slot_count(), 0);

        // Plug in slot 0 and push button + stick state.
        host.apply(GamepadState {
            slot: 0,
            active_mask: 0b0001,
            buttons: GP_A | GP_RB,
            lt: 128,
            rt: 255,
            lx: 16384,
            ly: -16384,
            rx: 0,
            ry: 32767,
        });
        assert_eq!(host.active_slot_count(), 1);

        // Unplug via active_mask == 0.
        host.apply(GamepadState {
            slot: 0,
            active_mask: 0,
            ..Default::default()
        });
        assert_eq!(host.active_slot_count(), 0);

        // Plug in again and verify release_all() cleans up cleanly.
        host.apply(GamepadState {
            slot: 0,
            active_mask: 0b0001,
            buttons: GP_X,
            ..Default::default()
        });
        assert_eq!(host.active_slot_count(), 1);
        host.release_all();
        assert_eq!(host.active_slot_count(), 0);
    }

    #[test]
    fn gamepad_host_xinput_readback_and_rumble_e2e() {
        if !driver_installed() {
            eprintln!("ViGEmBus driver not installed; skipping XInput E2E readback test");
            return;
        }
        #[repr(C)]
        #[derive(Default, Copy, Clone)]
        struct XInputGamepad {
            buttons: u16,
            left_trigger: u8,
            right_trigger: u8,
            thumb_lx: i16,
            thumb_ly: i16,
            thumb_rx: i16,
            thumb_ry: i16,
        }
        #[repr(C)]
        #[derive(Default, Copy, Clone)]
        struct XInputState {
            packet_number: u32,
            gamepad: XInputGamepad,
        }
        #[repr(C)]
        #[derive(Default, Copy, Clone)]
        struct XInputVibration {
            left_motor_speed: u16,
            right_motor_speed: u16,
        }
        type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
        type SetStateFn = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;

        let lib = unsafe {
            windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::w!("xinput1_4.dll"))
        }
        .expect("load xinput1_4.dll");
        let get_state: GetStateFn = unsafe {
            let p = windows::Win32::System::LibraryLoader::GetProcAddress(
                lib,
                windows::core::s!("XInputGetState"),
            )
            .expect("XInputGetState");
            std::mem::transmute(p)
        };
        let set_state: SetStateFn = unsafe {
            let p = windows::Win32::System::LibraryLoader::GetProcAddress(
                lib,
                windows::core::s!("XInputSetState"),
            )
            .expect("XInputSetState");
            std::mem::transmute(p)
        };

        // Record which XInput user indices are already occupied before we plug in.
        let mut before = [false; 4];
        for i in 0..4u32 {
            let mut st = XInputState::default();
            before[i as usize] = unsafe { get_state(i, &mut st) } == 0;
        }

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GamepadHost::new(tx);
        let expected = GamepadState {
            slot: 0,
            active_mask: 0b0001,
            buttons: GP_A | GP_RB | GP_DPAD_UP,
            lt: 200,
            rt: 100,
            lx: 16000,
            ly: -12000,
            rx: -8000,
            ry: 24000,
        };
        host.apply(expected);

        // Wait up to 1.5s for Windows PnP / XInput to enumerate our virtual controller and reflect state.
        let deadline = Instant::now() + Duration::from_millis(1500);
        let mut matched_idx = None;
        while Instant::now() < deadline {
            host.apply(expected);
            for i in 0..4u32 {
                if before[i as usize] {
                    continue;
                }
                let mut st = XInputState::default();
                if unsafe { get_state(i, &mut st) } == 0
                    && st.gamepad.buttons == expected.buttons
                    && st.gamepad.left_trigger == expected.lt
                    && st.gamepad.right_trigger == expected.rt
                    && st.gamepad.thumb_lx == expected.lx
                    && st.gamepad.thumb_ly == expected.ly
                    && st.gamepad.thumb_rx == expected.rx
                    && st.gamepad.thumb_ry == expected.ry
                {
                    matched_idx = Some(i);
                    break;
                }
            }
            if matched_idx.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let user_idx = matched_idx.expect("Windows XInputGetState did not observe injected virtual controller state");
        eprintln!("[E2E] Windows XInput user_index={user_idx} read back exact buttons/triggers/sticks!");

        // Trigger real XInputSetState vibration and verify ViGEmBus notification round-trips as Msg::GamepadRumble.
        let mut vib = XInputVibration {
            left_motor_speed: 50000,  // ~195/255
            right_motor_speed: 25000, // ~97/255
        };
        assert_eq!(unsafe { set_state(user_idx, &mut vib) }, 0);
        let rumble_deadline = Instant::now() + Duration::from_millis(1000);
        let mut got_rumble = None;
        while Instant::now() < rumble_deadline {
            if let Ok(Msg::GamepadRumble { slot, large_motor, small_motor }) = rx.try_recv() {
                if slot == 0 && large_motor > 150 && small_motor > 70 {
                    got_rumble = Some((large_motor, small_motor));
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let (lm, sm) = got_rumble.expect("Did not receive Msg::GamepadRumble from XInputSetState");
        eprintln!("[E2E] Received Msg::GamepadRumble slot=0 large={lm} small={sm}!");

        // Stop vibration & unplug; verify XInput reports device disconnected (no ghost controller).
        let mut zero_vib = XInputVibration::default();
        let _ = unsafe { set_state(user_idx, &mut zero_vib) };
        host.release_all();

        let unplug_deadline = Instant::now() + Duration::from_millis(1000);
        let mut disconnected = false;
        while Instant::now() < unplug_deadline {
            let mut st = XInputState::default();
            if unsafe { get_state(user_idx, &mut st) } != 0 {
                disconnected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(disconnected, "Virtual XInput controller remained connected after release_all()");
        eprintln!("[E2E] Confirmed XInput user_index={user_idx} cleanly unplugged!");
    }

    #[test]
    fn focus_gate_absorbs_sibling_switch_resyncs_on_epoch_and_releases_after_grace() {
        let t0 = Instant::now();
        let mut gate = FocusGate::default();

        // Starts idle while unfocused.
        assert_eq!(gate.step(false, true, true, 0, t0), FocusDecision::Idle);
        // Focused + host ready -> forward without forced resync.
        assert_eq!(gate.step(true, true, true, 0, t0), FocusDecision::Forward { force_resync: false });

        // Brief focus gap with sibling windows open -> holds without unplugging.
        let t1 = t0 + Duration::from_millis(10);
        assert_eq!(gate.step(false, true, true, 0, t1), FocusDecision::Hold);
        let t2 = t0 + Duration::from_millis(30);
        assert_eq!(gate.step(true, true, true, 0, t2), FocusDecision::Forward { force_resync: false });

        // If a ReleaseAll bumped the resync epoch before sibling focus landed,
        // returning to focus forces a full snapshot resend instead of leaving
        // the host controller ghost-unplugged.
        let t3 = t2 + Duration::from_millis(10);
        assert_eq!(gate.step(false, true, true, 1, t3), FocusDecision::Hold);
        let t4 = t3 + Duration::from_millis(10);
        assert_eq!(gate.step(true, true, true, 1, t4), FocusDecision::Forward { force_resync: true });
        assert_eq!(gate.step(true, true, true, 1, t4), FocusDecision::Forward { force_resync: false });

        // Real unfocus (e.g. switched to local app or sibling crashed) releases after grace.
        let t5 = t4 + Duration::from_millis(10);
        assert_eq!(gate.step(false, true, true, 1, t5), FocusDecision::Hold);
        let t6 = t5 + SIBLING_UNFOCUS_GRACE;
        assert_eq!(gate.step(false, true, true, 1, t6), FocusDecision::Release);
        assert_eq!(gate.step(false, true, true, 1, t6 + Duration::from_millis(8)), FocusDecision::Idle);

        // Single-window mode (no siblings) releases immediately with zero grace.
        assert_eq!(gate.step(true, true, false, 1, t6), FocusDecision::Forward { force_resync: false });
        assert_eq!(gate.step(false, true, false, 1, t6), FocusDecision::Release);
    }

    #[test]
    fn mailbox_orders_seq_coalesces_analog_and_preserves_button_edges() {
        assert!(seq_is_newer(1, None));
        assert!(seq_is_newer(2, Some(1)));
        assert!(!seq_is_newer(2, Some(2)));
        assert!(!seq_is_newer(1, Some(2)));
        // Wrap-around across u32::MAX -> 0
        assert!(seq_is_newer(0, Some(u32::MAX)));
        assert!(!seq_is_newer(u32::MAX, Some(0)));

        let mut mb = GamepadHostMailbox::default();
        let s1 = GamepadState { slot: 0, active_mask: 1, buttons: GP_A, lx: 1000, ..Default::default() };
        let s2 = GamepadState { slot: 0, active_mask: 1, buttons: GP_A, lx: 5000, ..Default::default() };
        let s3 = GamepadState { slot: 0, active_mask: 1, buttons: 0, lx: 5000, ..Default::default() };

        assert!(mb.push(Some(10), s1));
        // Duplicate / older reliable backup is rejected.
        assert!(!mb.push(Some(10), s1));
        assert!(!mb.push(Some(9), s1));
        // Analog-only update coalesces onto s1 (no stale stick backlog).
        assert!(mb.push(Some(11), s2));
        assert_eq!(mb.queue.len(), 1);
        assert_eq!(mb.queue[0].lx, 5000);
        // Button release transition is preserved as a separate event (never swallowed!).
        assert!(mb.push(Some(12), s3));
        assert_eq!(mb.queue.len(), 2);
        assert_eq!(mb.queue[0].buttons, GP_A);
        assert_eq!(mb.queue[1].buttons, 0);
    }

    #[test]
    fn xinput_rest_filter_suppresses_center_chatter_without_adding_deadzone() {
        let base = GamepadState { slot: 0, active_mask: 1, lx: 100, ..Default::default() };
        // Tiny ±50 LSB jitter inside rest zone is suppressed.
        let jitter = GamepadState { lx: 150, ..base };
        assert!(!xinput_state_changed(Some(base), jitter));
        // Real small deflection (>= 128 LSB) passes immediately without a 5% deadzone!
        let small_move = GamepadState { lx: 300, ..base };
        assert!(xinput_state_changed(Some(base), small_move));
        // Outside rest zone, even 1 LSB change passes immediately.
        let aimed = GamepadState { lx: 2000, ..base };
        assert!(xinput_state_changed(Some(aimed), GamepadState { lx: 2001, ..base }));
        // Button edges always pass immediately.
        assert!(xinput_state_changed(Some(base), GamepadState { buttons: GP_A, ..base }));
    }
}
