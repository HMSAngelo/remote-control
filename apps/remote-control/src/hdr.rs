//! Display HDR state detection (Windows DisplayConfig) and the scRGB -> SDR
//! sRGB tone map the host's shaders share.

use std::mem::size_of;

use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO, DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
            DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
            DISPLAYCONFIG_SDR_WHITE_LEVEL, DisplayConfigGetDeviceInfo,
        },
        Foundation::ERROR_SUCCESS,
        Graphics::Dxgi::{Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020, IDXGIOutput1, IDXGIOutput6},
    },
    core::Interface,
};

/// HLSL `hdr_to_srgb(c, inv_sdr_white)`: scRGB (`1.0 = 80 nits`) to SDR sRGB,
/// for `concat!` into the shaders of `nv12.rs` and `yuv444.rs`, so both use
/// this one copy. `inv_sdr_white` (`DisplayHdrInfo::inv_sdr_white`) brings
/// the desktop's SDR white to 1.0; luminance up to 0.85 passes unchanged,
/// highlights above it roll off smoothly towards 1.0, then the sRGB curve.
macro_rules! hdr_to_srgb_hlsl {
    () => {
        r#"
float3 hdr_to_srgb(float3 c, float inv_sdr_white) {
    c = max(c, 0.0) * inv_sdr_white;
    float l = dot(c, float3(0.2126, 0.7152, 0.0722));
    if (l > 0.85) {
        float over = l - 0.85;
        float l_new = 0.85 + 0.15 * (over / (over + 0.15));
        c *= (l_new / l);
    }
    c = saturate(c);
    float3 lo = c * 12.92;
    float3 hi = 1.055 * pow(max(c, 0.0031308), 1.0 / 2.4) - 0.055;
    return lerp(lo, hi, step(0.0031308, c));
}
"#
    };
}
pub(crate) use hdr_to_srgb_hlsl;

/// HLSL `scrgb_to_pq_bt2020(c)`: Windows linear scRGB (`1.0 = 80 nits`, BT.709 primaries)
/// to SMPTE ST.2084 PQ BT.2020 RGB `[0..1]` (`1.0 = 10000 nits`) for 10-bit HDR10 encoding.
macro_rules! scrgb_to_pq_bt2020_hlsl {
    () => {
        r#"
float3 linear_to_pq(float3 nits_norm) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = (2523.0 / 4096.0) * 128.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = (2413.0 / 4096.0) * 32.0;
    const float c3 = (2392.0 / 4096.0) * 32.0;
    float3 y = pow(saturate(nits_norm), m1);
    return pow(saturate((c1 + c2 * y) / (1.0 + c3 * y)), m2);
}

float3 scrgb_to_pq_bt2020(float3 c) {
    c = max(c, 0.0);
    // ITU-R BT.709 linear -> BT.2020 linear matrix
    float3 rgb2020 = float3(
        0.6274040 * c.r + 0.3292820 * c.g + 0.0433136 * c.b,
        0.0690970 * c.r + 0.9195400 * c.g + 0.0113612 * c.b,
        0.0163916 * c.r + 0.0880132 * c.g + 0.8955950 * c.b
    );
    // scRGB 1.0 = 80 nits; PQ 1.0 = 10000 nits
    return linear_to_pq(rgb2020 * (80.0 / 10000.0));
}
"#
    };
}
pub(crate) use scrgb_to_pq_bt2020_hlsl;

/// HLSL `pq_bt2020_to_srgb(pq)` and `srgb_to_pq_bt2020(srgb, sdr_white_nits)` for the
/// Windows viewer shader (`torgb.rs`): accurate HDR10 -> SDR tone mapping on SDR monitors,
/// and properly scaled sRGB cursor rendering onto an HDR10 PQ swapchain.
macro_rules! viewer_hdr_hlsl {
    () => {
        r#"
float3 pq_to_linear(float3 pq) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = (2523.0 / 4096.0) * 128.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = (2413.0 / 4096.0) * 32.0;
    const float c3 = (2392.0 / 4096.0) * 32.0;
    float3 p = pow(saturate(pq), 1.0 / m2);
    float3 num = max(p - c1, 0.0);
    float3 den = max(c2 - c3 * p, 1e-6);
    return pow(num / den, 1.0 / m1);
}

float3 linear_to_pq_viewer(float3 nits_norm) {
    const float m1 = 2610.0 / 16384.0;
    const float m2 = (2523.0 / 4096.0) * 128.0;
    const float c1 = 3424.0 / 4096.0;
    const float c2 = (2413.0 / 4096.0) * 32.0;
    const float c3 = (2392.0 / 4096.0) * 32.0;
    float3 y = pow(saturate(nits_norm), m1);
    return pow(saturate((c1 + c2 * y) / (1.0 + c3 * y)), m2);
}

float3 pq_bt2020_to_srgb(float3 pq) {
    // PQ -> linear BT.2020 in [0..10000 nits], reference SDR white ~240 nits
    float3 nits2020 = pq_to_linear(pq) * 10000.0;
    float3 c2020 = nits2020 / 240.0;
    // BT.2020 linear -> BT.709 linear
    float3 c = float3(
         1.6604910 * c2020.r - 0.5876411 * c2020.g - 0.0728499 * c2020.b,
        -0.1245505 * c2020.r + 1.1328999 * c2020.g - 0.0083494 * c2020.b,
        -0.0181508 * c2020.r - 0.1005789 * c2020.g + 1.1187297 * c2020.b
    );
    c = max(c, 0.0);
    float l = dot(c, float3(0.2126, 0.7152, 0.0722));
    if (l > 0.85) {
        float over = l - 0.85;
        float l_new = 0.85 + 0.15 * (over / (over + 0.25));
        c *= (l_new / l);
    }
    c = saturate(c);
    float3 lo = c * 12.92;
    float3 hi = 1.055 * pow(max(c, 0.0031308), 1.0 / 2.4) - 0.055;
    return lerp(lo, hi, step(0.0031308, c));
}

float3 srgb_to_pq_bt2020(float3 srgb, float sdr_white_nits) {
    float3 s = saturate(srgb);
    float3 lo = s / 12.92;
    float3 hi = pow((s + 0.055) / 1.055, 2.4);
    float3 lin709 = lerp(lo, hi, step(0.04045, s));
    float3 lin2020 = float3(
        0.6274040 * lin709.r + 0.3292820 * lin709.g + 0.0433136 * lin709.b,
        0.0690970 * lin709.r + 0.9195400 * lin709.g + 0.0113612 * lin709.b,
        0.0163916 * lin709.r + 0.0880132 * lin709.g + 0.8955950 * lin709.b
    );
    return linear_to_pq_viewer(lin2020 * (sdr_white_nits / 10000.0));
}
"#
    };
}
pub(crate) use viewer_hdr_hlsl;

/// Pure CPU reference implementation of SMPTE ST.2084 PQ OETF (`nits_norm = nits / 10000.0`).
#[cfg(test)]
pub fn pq_oetf(nits_norm: f64) -> f64 {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = (2523.0 / 4096.0) * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = (2413.0 / 4096.0) * 32.0;
    const C3: f64 = (2392.0 / 4096.0) * 32.0;
    let y = nits_norm.clamp(0.0, 1.0).powf(M1);
    ((C1 + C2 * y) / (1.0 + C3 * y)).clamp(0.0, 1.0).powf(M2)
}

/// Pure CPU reference implementation of SMPTE ST.2084 PQ EOTF (returns `nits / 10000.0`).
#[cfg(test)]
pub fn pq_eotf(pq: f64) -> f64 {
    const M1: f64 = 2610.0 / 16384.0;
    const M2: f64 = (2523.0 / 4096.0) * 128.0;
    const C1: f64 = 3424.0 / 4096.0;
    const C2: f64 = (2413.0 / 4096.0) * 32.0;
    const C3: f64 = (2392.0 / 4096.0) * 32.0;
    let p = pq.clamp(0.0, 1.0).powf(1.0 / M2);
    let num = (p - C1).max(0.0);
    let den = (C2 - C3 * p).max(1e-9);
    (num / den).powf(1.0 / M1)
}

/// Per-display HDR state and SDR white-level scale in scRGB units (`1.0 = 80 nits`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayHdrInfo {
    /// Whether Windows Advanced Color / HDR is enabled on the display.
    pub hdr_enabled: bool,
    /// Windows "SDR content brightness" slider in scRGB units (`1.0 = 80 nits`,
    /// e.g. `2.5` for 200 nits). Defaults to `1.0` when SDR or unavailable.
    pub sdr_white_scale: f32,
}

impl DisplayHdrInfo {
    /// Default SDR display description (`hdr_enabled = false`, `sdr_white_scale = 1.0`).
    pub fn sdr() -> Self {
        Self {
            hdr_enabled: false,
            sdr_white_scale: 1.0,
        }
    }

    /// Reciprocal of `sdr_white_scale`, clamped safely to `[40 nits, 1000 nits]`
    /// (`[0.5, 12.5]` in scRGB units) so corrupt driver values cannot divide by
    /// zero or blow up.
    pub fn inv_sdr_white(&self) -> f32 {
        let clamped = if self.sdr_white_scale.is_finite() {
            self.sdr_white_scale.clamp(0.5, 12.5)
        } else {
            1.0
        };
        1.0 / clamped
    }
}

/// Query Windows DisplayConfig for the HDR status and SDR white level of the
/// active display matching `device_name` (e.g. `\\.\DISPLAY1`), which `output` drives.
///
/// Never panics; returns [`DisplayHdrInfo::sdr()`] if any Win32 call fails or
/// no active path matches `device_name`.
pub fn query_display_hdr(device_name: &str, output: &IDXGIOutput1) -> DisplayHdrInfo {
    // HDR only when the desktop goes out as HDR10: Windows 11 Auto Color
    // Management sets `advancedColorEnabled` (below) on SDR displays too.
    let hdr10 = unsafe { output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) }
        .is_ok_and(|d| d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020);
    if !hdr10 {
        return DisplayHdrInfo::sdr();
    }
    let Ok((paths, _)) = crate::ccd::query_active_config() else {
        return DisplayHdrInfo::sdr();
    };

    for path in &paths {
        if !crate::ccd::source_device_name(path).is_some_and(|name| name.eq_ignore_ascii_case(device_name)) {
            continue;
        }

        let mut adv = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        adv.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
            size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        if unsafe { DisplayConfigGetDeviceInfo(&mut adv.header) } != ERROR_SUCCESS.0 as i32 {
            return DisplayHdrInfo::sdr();
        }
        // Bit 1 of DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_0_0 is `advancedColorEnabled`.
        let hdr_enabled = unsafe { (adv.Anonymous.value & 0x2) != 0 };

        let mut sdr_white = DISPLAYCONFIG_SDR_WHITE_LEVEL::default();
        sdr_white.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
            size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        let sdr_white_scale = if unsafe { DisplayConfigGetDeviceInfo(&mut sdr_white.header) }
            != ERROR_SUCCESS.0 as i32
            || sdr_white.SDRWhiteLevel == 0
        {
            1.0
        } else {
            (sdr_white.SDRWhiteLevel as f32 / 1000.0).clamp(0.5, 12.5)
        };

        return DisplayHdrInfo {
            hdr_enabled,
            sdr_white_scale,
        };
    }

    DisplayHdrInfo::sdr()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inv_sdr_white_clamps_to_safe_bounds() {
        let cases = [
            (0.0f32, 2.0f32),
            (0.1, 2.0),
            (2.5, 0.4),
            (999.0, 1.0 / 12.5),
            (f32::NAN, 1.0),
        ];
        for (scale, expected) in cases {
            let info = DisplayHdrInfo {
                hdr_enabled: true,
                sdr_white_scale: scale,
            };
            assert!(
                (info.inv_sdr_white() - expected).abs() < 1e-6,
                "scale={scale}: got {}, expected {expected}",
                info.inv_sdr_white()
            );
        }
    }

    #[test]
    fn pq_oetf_and_eotf_match_smpte_st2084_reference_points() {
        // 0 nits -> 0.0, 80 nits -> ~0.485, 100 nits -> ~0.508, 1000 nits -> ~0.752, 10000 nits -> 1.0
        assert!((pq_oetf(0.0) - 0.0).abs() < 1e-6);
        assert!((pq_oetf(1.0) - 1.0).abs() < 1e-6);
        let pq_100 = pq_oetf(100.0 / 10000.0);
        let pq_1000 = pq_oetf(1000.0 / 10000.0);
        assert!((pq_100 - 0.5081).abs() < 0.002, "100 nits PQ = {pq_100}");
        assert!((pq_1000 - 0.7518).abs() < 0.002, "1000 nits PQ = {pq_1000}");
        for nits in [0.0, 1.0, 80.0, 200.0, 1000.0, 4000.0, 10000.0] {
            let norm = nits / 10000.0;
            let round = pq_eotf(pq_oetf(norm));
            assert!((round - norm).abs() < 1e-5, "nits={nits}: round={round}, expected={norm}");
        }
        // P010 10-bit limited-range Y bounds (64..=940); ST.2084 has c1^m2 ≈ 7.3e-7 at L=0.
        let y_black = 64.0 + 876.0 * pq_oetf(0.0);
        let y_peak = 64.0 + 876.0 * pq_oetf(1.0);
        assert!((y_black - 64.0).abs() < 1e-3, "y_black={y_black}");
        assert_eq!(y_black.round() as u32, 64);
        assert!((y_peak - 940.0).abs() < 1e-3, "y_peak={y_peak}");
        assert_eq!(y_peak.round() as u32, 940);
    }
}
