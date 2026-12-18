//! Shows decoded frames in the viewer window: a flip-model swap chain, a
//! pixel shader (`torgb.rs`) drawing the picture into the back buffer, and
//! Present. If the shader cannot run, the video processor draws instead.
//!
//! In full screen the frame goes to the screen directly (the compositor
//! skips the window), at the next refresh, a newer frame replacing one still
//! waiting: measured 2026-11-20 on a 120 Hz laptop, 11 ms from Present to
//! the screen and no frame lost, against 15 ms and 11% in a window. Tearing
//! is never asked for: in full screen it would cut the picture across.
//!
//! In a window the desktop compositor takes the newest frame at each
//! refresh, so two frames within one refresh lose the first. There each
//! frame waits for a refresh of its own, Present holding the render thread
//! while the frame before still waits (one refresh at most; frames that came
//! meanwhile give way to the newest). Not when frames come faster than the
//! screen shows them: then every frame would wait a refresh and some would
//! be lost all the same.

use anyhow::{Context, Result};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, RECT, WAIT_OBJECT_0},
        Graphics::{
            Direct3D11::{ID3D11RenderTargetView, ID3D11Texture2D},
            Dxgi::{
                Common::{
                    DXGI_ALPHA_MODE_IGNORE, DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
                    DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, DXGI_FORMAT_B8G8R8A8_UNORM,
                    DXGI_FORMAT_R10G10B10A2_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
                },
                DXGI_FEATURE_PRESENT_ALLOW_TEARING, DXGI_HDR_METADATA_HDR10, DXGI_HDR_METADATA_TYPE_HDR10,
                DXGI_HDR_METADATA_TYPE_NONE, DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_PRESENT_ALLOW_TEARING,
                DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
                DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
                DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice1, IDXGIFactory2,
                IDXGIFactory5, IDXGIOutput1, IDXGIOutput6, IDXGISwapChain1, IDXGISwapChain2, IDXGISwapChain3,
                IDXGISwapChain4,
            },
        },
        System::Threading::WaitForSingleObjectEx,
        UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetClientRect, IsIconic},
    },
    core::Interface,
};

use crate::{
    decode::Picture,
    gpu::Gpu,
    torgb::ToRgb,
    vp::{self, Vp},
};

pub struct Presenter {
    hwnd: HWND,
    swap: IDXGISwapChain1,
    waitable: Option<HANDLE>,
    wait_acquired: bool,
    cur_latency: u32,
    size: (u32, u32),
    tearing_supported: bool,
    hdr_swapchain: bool,
    sdr_white_nits: f32,
    display_max_lum: f32,
    display_max_full_lum: f32,
    last_hdr_probe: std::time::Instant,
    display_hdr_capable: bool,
    scale_mode: crate::quality::ScaleMode,
    /// None once it failed: the video processor draws from then on.
    shader: Option<ToRgb>,
    rtv: Option<ID3D11RenderTargetView>,
    vp: Option<Vp>,
}

fn raw_client_size(hwnd: HWND) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut r);
    }
    (r.right - r.left, r.bottom - r.top)
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let (w, h) = raw_client_size(hwnd);
    (w.max(1) as u32, h.max(1) as u32)
}

/// True when the top-level window owning `hwnd` (a child picture window or root) is minimized.
pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe {
        let root = GetAncestor(hwnd, GA_ROOT);
        let top = if root.is_invalid() { hwnd } else { root };
        IsIconic(top).as_bool()
    }
}

impl Presenter {
    pub fn new(gpu: &Gpu, hwnd: HWND) -> Result<Presenter> {
        unsafe {
            let factory: IDXGIFactory2 = gpu.adapter.GetParent()?;
            let tearing_supported = probe_tearing_support(&factory);
            let swap_flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32
                | if tearing_supported { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32 } else { 0 };
            let size = client_size(hwnd);
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.0,
                Height: size.1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 3,
                Scaling: DXGI_SCALING_NONE,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                Flags: swap_flags,
                ..Default::default()
            };
            let swap = factory
                .CreateSwapChainForHwnd(&gpu.device, hwnd, &desc, None, None)
                .context("CreateSwapChainForHwnd")?;
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
            let shader = match ToRgb::new(gpu) {
                Ok(shader) => Some(shader),
                Err(e) if gpu.is_warp => return Err(e.context("WARP picture shader")),
                Err(e) => {
                    crate::log!("picture shader: {e:#}; using video processor");
                    None
                }
            };
            let waitable = if let Ok(sc2) = swap.cast::<IDXGISwapChain2>() {
                let _ = sc2.SetMaximumFrameLatency(1);
                let h = sc2.GetFrameLatencyWaitableObject();
                (!h.is_invalid()).then_some(h)
            } else {
                if let Ok(d) = gpu.device.cast::<IDXGIDevice1>() {
                    let _ = d.SetMaximumFrameLatency(1);
                }
                None
            };
            let (display_hdr_capable, sdr_white_nits, display_max_lum, display_max_full_lum) = probe_swap_hdr(&swap);
            if tearing_supported {
                crate::log!("DXGI VRR / AllowTearing swapchain ready");
            }
            Ok(Presenter {
                hwnd,
                swap,
                waitable,
                wait_acquired: false,
                cur_latency: 1,
                size,
                tearing_supported,
                hdr_swapchain: false,
                sdr_white_nits,
                display_max_lum,
                display_max_full_lum,
                last_hdr_probe: std::time::Instant::now(),
                display_hdr_capable,
                scale_mode: crate::quality::scale_mode(),
                shader,
                rtv: None,
                vp: None,
            })
        }
    }

    fn resize_flags(&self) -> DXGI_SWAP_CHAIN_FLAG {
        let mut f = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0;
        if self.tearing_supported {
            f |= DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0;
        }
        DXGI_SWAP_CHAIN_FLAG(f)
    }

    pub fn clear_cache(&mut self) {
        if let Some(shader) = &mut self.shader {
            shader.clear_cache();
        }
    }

    /// Waits up to `timeout_ms` for the swap chain's waitable frame-latency
    /// object if not already acquired. Returns `false` on timeout (or wait
    /// failure), in which case `Present` must NOT be called.
    pub fn wait_ready(&mut self, timeout_ms: u32) -> bool {
        let Some(h) = self.waitable else { return true };
        if self.wait_acquired {
            return true;
        }
        let r = unsafe { WaitForSingleObjectEx(h, timeout_ms, false) };
        if r == WAIT_OBJECT_0 {
            self.wait_acquired = true;
            true
        } else {
            false
        }
    }

    /// Replaces the submitted picture, not just its CPU-side cache. Retry on restore/occlusion.
    pub fn blank(&mut self, gpu: &Gpu) -> Result<bool> {
        if is_minimized(self.hwnd) || !self.wait_ready(0) {
            return Ok(false);
        }
        unsafe {
            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            let mut target = None;
            gpu.device.CreateRenderTargetView(&back, None, Some(&mut target))?;
            gpu.ctx.ClearRenderTargetView(target.as_ref().context("no blanking render target")?, &[0.0, 0.0, 0.0, 1.0]);
            self.wait_acquired = false;
            let hr = self.swap.Present(0, DXGI_PRESENT(0));
            hr.ok().context("blank Present")?;
            Ok(hr == windows::Win32::Foundation::S_OK)
        }
    }

    /// Draws `pic` (showing the top-left `stream` pixels of it) letterboxed into the window.
    /// When `frame_hdr` is true and the viewer display supports HDR10, dynamically switches the
    /// flip-model swapchain to `R10G10B10A2_UNORM` + `G2084_NONE_P2020`; on SDR displays,
    /// renders via PQ -> BT.709 tone mapping into `B8G8R8A8_UNORM`.
    /// Returns `Ok(None)` when skipped (window minimized, zero-sized, or wait timed out).
    pub fn present(&mut self, gpu: &Gpu, pic: &Picture, stream: (u32, u32), frame_hdr: bool) -> Result<Option<()>> {
        unsafe {
            if is_minimized(self.hwnd) {
                return Ok(None);
            }
            let raw = raw_client_size(self.hwnd);
            if raw.0 <= 0 || raw.1 <= 0 {
                return Ok(None);
            }
            let now = (raw.0 as u32, raw.1 as u32);
            if self.last_hdr_probe.elapsed() >= std::time::Duration::from_secs(2) {
                let (hdr_cap, white, max_lum, max_full) = probe_swap_hdr(&self.swap);
                self.display_hdr_capable = hdr_cap;
                self.sdr_white_nits = white;
                self.display_max_lum = max_lum;
                self.display_max_full_lum = max_full;
                self.last_hdr_probe = std::time::Instant::now();
            }
            let want_hdr_swap = frame_hdr && self.display_hdr_capable && self.shader.is_some();
            if now != self.size || want_hdr_swap != self.hdr_swapchain {
                self.vp = None;
                self.rtv = None;
                let fmt = if want_hdr_swap != self.hdr_swapchain {
                    if want_hdr_swap { DXGI_FORMAT_R10G10B10A2_UNORM } else { DXGI_FORMAT_B8G8R8A8_UNORM }
                } else {
                    DXGI_FORMAT_UNKNOWN
                };
                let rflags = self.resize_flags();
                if let Err(e) = self.swap.ResizeBuffers(
                    0,
                    now.0,
                    now.1,
                    fmt,
                    rflags,
                ) {
                    if want_hdr_swap && !self.hdr_swapchain {
                        crate::log!("HDR10 swapchain unsupported ({e:#}); tone mapping to SDR");
                        self.display_hdr_capable = false;
                        if now != self.size {
                            self.swap
                                .ResizeBuffers(
                                    0,
                                    now.0,
                                    now.1,
                                    DXGI_FORMAT_UNKNOWN,
                                    rflags,
                                )
                                .context("ResizeBuffers")?;
                        }
                    } else {
                        return Err(e).context("ResizeBuffers");
                    }
                } else if want_hdr_swap != self.hdr_swapchain {
                    if let Ok(sc3) = self.swap.cast::<IDXGISwapChain3>() {
                        let cs = if want_hdr_swap {
                            DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020
                        } else {
                            DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709
                        };
                        if let Err(e) = sc3.SetColorSpace1(cs) {
                            crate::log!("SetColorSpace1({cs:?}) failed: {e:#}");
                        } else {
                            self.hdr_swapchain = want_hdr_swap;
                            apply_hdr10_metadata(&self.swap, want_hdr_swap, self.display_max_lum, self.display_max_full_lum);
                            crate::log!(
                                "viewer swapchain switched to {}",
                                if want_hdr_swap { "HDR10 (10-bit PQ BT.2020 + ST.2086 metadata)" } else { "SDR (8-bit sRGB)" }
                            );
                        }
                    }
                }
                self.size = now;
            }
            if !self.wait_ready(100) {
                return Ok(None);
            }
            let scale_mode = crate::quality::scale_mode();
            self.scale_mode = scale_mode;
            let dest = vp::display_rect(stream, self.size, scale_mode);
            let back: ID3D11Texture2D = self.swap.GetBuffer(0)?;
            if !self.shade(gpu, pic, stream, &back, dest) {
                if gpu.is_warp {
                    return Err(windows::core::Error::new(windows::Win32::Graphics::Dxgi::DXGI_ERROR_UNSUPPORTED,
                        "WARP has no usable picture shader").into());
                }
                if self.vp.as_ref().is_none_or(|v| v.input != stream) {
                    self.vp = Some(Vp::new(gpu, stream, self.size, vp::YUV_709, vp::RGB_FULL)?);
                }
                self.vp.as_ref().expect("set above").blt(&pic.tex, pic.slice, &back, dest)?;
            }
            drop(back);
            let fullscreen = crate::window::fullscreen();
            let own_refresh = !fullscreen && crate::quality::frames_fit_screen();
            let want_latency = if own_refresh { 1 } else { 2 };
            if want_latency != self.cur_latency {
                if let Ok(sc2) = self.swap.cast::<IDXGISwapChain2>() {
                    let _ = sc2.SetMaximumFrameLatency(want_latency);
                }
                self.cur_latency = want_latency;
            }
            self.wait_acquired = false;
            let sync_interval = u32::from(own_refresh);
            // DXGI_PRESENT_ALLOW_TEARING activates hardware independent flip + VRR (G-Sync / FreeSync)
            // with zero compositor frame delay. DXGI forbids it when sync_interval > 0.
            let present_flags = if sync_interval == 0
                && fullscreen
                && self.tearing_supported
                && crate::quality::vrr_low_latency()
            {
                DXGI_PRESENT_ALLOW_TEARING
            } else {
                DXGI_PRESENT(0)
            };
            self.swap.Present(sync_interval, present_flags).ok().context("Present")?;
            Ok(Some(()))
        }
    }

    /// Draws with the shader; false if there is none (any more).
    fn shade(&mut self, gpu: &Gpu, pic: &Picture, stream: (u32, u32), back: &ID3D11Texture2D, dest: RECT) -> bool {
        let Some(shader) = self.shader.as_mut() else { return false };
        let r: Result<()> = (|| {
            if self.rtv.is_none() {
                let mut v = None;
                unsafe { gpu.device.CreateRenderTargetView(back, None, Some(&mut v)) }.context("CreateRenderTargetView")?;
                self.rtv = v;
            }
            let rtv = self.rtv.as_ref().context("no render target")?;
            shader.draw_target_hdr(gpu, pic, stream, rtv, dest, self.size, self.hdr_swapchain)?;
            if let Some(cur) = crate::window::host_cursor_overlay() {
                let (tw, th) = crate::window::viewer_cursor_target_size(
                    cur.disp_w,
                    cur.disp_h,
                    stream,
                    self.size,
                    cur.monitor_wh,
                );
                let hx = cur.hot_x as f32 * tw as f32 / cur.width.max(1) as f32;
                let hy = cur.hot_y as f32 * th as f32 / cur.height.max(1) as f32;
                let cx = dest.left as f32 + (cur.x_norm as f32 / 65535.0) * (dest.right - dest.left).max(1) as f32;
                let cy = dest.top as f32 + (cur.y_norm as f32 / 65535.0) * (dest.bottom - dest.top).max(1) as f32;
                let clip_dest = RECT {
                    left: dest.left.max(0),
                    top: dest.top.max(0),
                    right: dest.right.min(self.size.0 as i32),
                    bottom: dest.bottom.min(self.size.1 as i32),
                };
                shader.draw_cursor_hdr(
                    gpu,
                    rtv,
                    cur.shape_id,
                    cur.width,
                    cur.height,
                    &cur.bgra,
                    cx - hx,
                    cy - hy,
                    tw as f32,
                    th as f32,
                    clip_dest,
                    self.hdr_swapchain,
                    self.sdr_white_nits,
                )?;
            }
            Ok(())
        })();
        if let Err(e) = r {
            let fallback = if gpu.is_warp { "" } else { "; the video processor draws" };
            crate::log!("picture shader: {e:#}{fallback}");
            self.shader = None;
            self.rtv = None;
            return false;
        }
        true
    }

    /// The window's client area or display scale mode no longer matches the last present.
    pub fn resized(&self) -> bool {
        if is_minimized(self.hwnd) {
            return false;
        }
        if crate::quality::scale_mode() != self.scale_mode {
            return true;
        }
        let raw = raw_client_size(self.hwnd);
        raw.0 > 0 && raw.1 > 0 && (raw.0 as u32, raw.1 as u32) != self.size
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        if let Some(h) = self.waitable {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

/// Checks whether the DXGI factory/OS supports `DXGI_PRESENT_ALLOW_TEARING` for VRR / low-latency flip.
fn probe_tearing_support(factory: &IDXGIFactory2) -> bool {
    unsafe {
        let Ok(f5) = factory.cast::<IDXGIFactory5>() else {
            return false;
        };
        let mut allow: u32 = 0;
        f5.CheckFeatureSupport(
            DXGI_FEATURE_PRESENT_ALLOW_TEARING,
            &mut allow as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok()
            && allow != 0
    }
}

/// Builds standard SMPTE ST.2086 BT.2020 HDR10 static metadata clamped to the viewer monitor's peak luminance.
fn build_hdr10_metadata(max_lum_nits: f32, max_full_lum_nits: f32) -> DXGI_HDR_METADATA_HDR10 {
    let peak = if max_lum_nits.is_finite() && max_lum_nits >= 200.0 {
        max_lum_nits.clamp(200.0, 10_000.0).round() as u32
    } else {
        1000
    };
    let max_fall = if max_full_lum_nits.is_finite() && max_full_lum_nits >= 100.0 {
        max_full_lum_nits.clamp(100.0, peak as f32).round() as u16
    } else {
        (peak / 2).clamp(200, 600) as u16
    };
    DXGI_HDR_METADATA_HDR10 {
        // ITU-R BT.2020 primaries scaled by 50,000 per SMPTE ST.2086 / DXGI spec.
        RedPrimary: [35400, 14600],
        GreenPrimary: [8500, 39850],
        BluePrimary: [6550, 2300],
        WhitePoint: [15635, 16450],
        MaxMasteringLuminance: peak * 10_000,
        MinMasteringLuminance: 50, // 0.005 nits (units of 0.0001 cd/m²)
        MaxContentLightLevel: peak.min(u16::MAX as u32) as u16,
        MaxFrameAverageLightLevel: max_fall,
    }
}

/// Applies or clears HDR10 static metadata on `swap` via `IDXGISwapChain4::SetHDRMetaData`.
fn apply_hdr10_metadata(swap: &IDXGISwapChain1, hdr_on: bool, max_lum_nits: f32, max_full_lum_nits: f32) {
    unsafe {
        let Ok(sc4) = swap.cast::<IDXGISwapChain4>() else {
            return;
        };
        if hdr_on {
            let meta = build_hdr10_metadata(max_lum_nits, max_full_lum_nits);
            let bytes = std::slice::from_raw_parts(
                &meta as *const DXGI_HDR_METADATA_HDR10 as *const u8,
                std::mem::size_of::<DXGI_HDR_METADATA_HDR10>(),
            );
            if let Err(e) = sc4.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes)) {
                crate::log!("SetHDRMetaData(HDR10) ignored: {e:#}");
            }
        } else {
            let _ = sc4.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_NONE, None);
        }
    }
}

/// Checks whether the DXGI output currently containing `swap` is running in Windows HDR10 mode
/// (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`) and returns `(hdr_capable, sdr_white_nits, max_lum, max_full_lum)`.
fn probe_swap_hdr(swap: &IDXGISwapChain1) -> (bool, f32, f32, f32) {
    unsafe {
        let Ok(output) = swap.GetContainingOutput() else {
            return (false, 200.0, 1000.0, 400.0);
        };
        let Ok(out6) = output.cast::<IDXGIOutput6>() else {
            return (false, 200.0, 1000.0, 400.0);
        };
        let Ok(desc) = out6.GetDesc1() else {
            return (false, 200.0, 1000.0, 400.0);
        };
        if desc.ColorSpace != DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020 {
            return (false, 200.0, 1000.0, 400.0);
        }
        let white_nits = output
            .cast::<IDXGIOutput1>()
            .ok()
            .and_then(|o1| {
                let name = crate::capture::device_name(&o1).ok()?;
                let info = crate::hdr::query_display_hdr(&name, &o1);
                Some((info.sdr_white_scale * 80.0).clamp(80.0, 500.0))
            })
            .unwrap_or(200.0);
        (true, white_nits, desc.MaxLuminance, desc.MaxFullFrameLuminance)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr10_metadata_uses_bt2020_primaries_and_clamps_luminance() {
        let m = build_hdr10_metadata(1000.0, 450.0);
        assert_eq!(m.RedPrimary, [35400, 14600]);
        assert_eq!(m.GreenPrimary, [8500, 39850]);
        assert_eq!(m.BluePrimary, [6550, 2300]);
        assert_eq!(m.WhitePoint, [15635, 16450]);
        assert_eq!(m.MaxMasteringLuminance, 10_000_000);
        assert_eq!(m.MaxContentLightLevel, 1000);
        assert_eq!(m.MaxFrameAverageLightLevel, 450);

        let fallback = build_hdr10_metadata(0.0, 0.0);
        assert_eq!(fallback.MaxContentLightLevel, 1000);
        assert_eq!(fallback.MaxFrameAverageLightLevel, 500);
    }
}
