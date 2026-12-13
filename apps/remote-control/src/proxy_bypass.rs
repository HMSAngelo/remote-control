//! Built-in local proxy & TUN bypass (Windows system proxy, env proxy, Clash / Mihomo /
//! sing-box / v2rayN Wintun TUN adapters, and Fake-IP `198.18.0.0/15` DNS hijacking).
//!
//! When enabled:
//! 1. All HTTP/WebSocket relay clients ignore `HTTP_PROXY` / `HTTPS_PROXY` / Windows System Proxy.
//! 2. Whenever a local TUN/proxy adapter (Wintun / Clash / Mihomo / sing-box / Fake-IP) is
//!    detected, wildcard QUIC UDP sockets (`netwatch`) and relay TCP dials (`iroh-relay`) are
//!    pinned to the active physical Ethernet/Wi-Fi adapter via Windows `IP_UNICAST_IF` /
//!    `IPV6_UNICAST_IF`, and relay DNS resolves directly over the physical NIC (bypassing Fake-IP).
//! 3. When no TUN proxy adapter is present, normal OS routing is preserved so virtual LANs
//!    (Tailscale / EasyTier / ZeroTier) continue working natively.

use std::{
    net::{Ipv4Addr, Ipv6Addr},
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

use netdev::interface::types::InterfaceType;

use crate::log;

const VM_KEYWORDS: [&str; 6] = ["vethernet", "wsl", "hyper-v", "vmware", "virtualbox", "docker"];
const VLAN_KEYWORDS: [&str; 7] = ["tailscale", "easytier", "zerotier", "radmin", "hamachi", "nebula", "headscale"];
const TUN_KEYWORDS: [&str; 36] = [
    "wintun",
    "clash",
    "mihomo",
    "sing-box",
    "singbox",
    "v2ray",
    "xray",
    "nekoray",
    "flclash",
    "clash verge",
    "clash-verge",
    "shadowsocks",
    "wireguard",
    "openvpn",
    "tap-windows",
    "nordlynx",
    "mullvad",
    "cloudflare warp",
    "letsvpn",
    "sangfor",
    "easyconnect",
    "atrust",
    "anyconnect",
    "globalprotect",
    "fortinet",
    "fortissl",
    "softether",
    "hillstone",
    "sslvpn",
    "pulse secure",
    "ivanti",
    "netextender",
    "sonicwall",
    "uu accelerator",
    "netease uu",
    "leigod",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BypassSnapshot {
    pub enabled: bool,
    pub tun_detected: Option<String>,
    pub sys_proxy_detected: Option<String>,
    pub env_proxy_detected: Option<String>,
    pub physical_adapter: Option<String>,
    pub v4_if_index: u32,
    pub v6_if_index: u32,
    pub pinned: bool,
}

impl BypassSnapshot {
    /// Short human-readable summary of detected local proxies / TUN adapters, if any.
    pub fn detected_summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(t) = &self.tun_detected {
            parts.push(format!("TUN ({t})"));
        }
        if let Some(p) = &self.sys_proxy_detected {
            parts.push(format!("{} {p}", crate::i18n::tr("系统代理", "System Proxy")));
        }
        if let Some(e) = &self.env_proxy_detected {
            parts.push(format!("ENV {e}"));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);
static INITIALIZED: AtomicBool = AtomicBool::new(false);
static STATE: OnceLock<RwLock<BypassSnapshot>> = OnceLock::new();

fn state_lock() -> &'static RwLock<BypassSnapshot> {
    STATE.get_or_init(|| RwLock::new(BypassSnapshot::default()))
}

pub fn snapshot() -> BypassSnapshot {
    state_lock().read().unwrap().clone()
}

/// Returns `true` when bypass is enabled and actively pinning traffic to a physical NIC
/// to evade a detected local TUN adapter.
pub fn active_tun_bypass() -> bool {
    let s = state_lock().read().unwrap();
    s.enabled && s.pinned
}

/// Ensures standalone CLI/viewer processes read `bypass_proxy` from `settings.txt` once
/// before creating an `iroh::Endpoint`.
pub fn ensure_initialized() {
    if !INITIALIZED.load(Ordering::Acquire) {
        let key = crate::net::default_key_path();
        let settings = crate::store::Settings::load(&crate::store::settings_path(&key));
        let _ = set_enabled(settings.bypass_proxy);
    }
}

/// Enables or disables local-proxy bypass and immediately re-scans adapters.
/// Returns `true` if effective socket pinning `(v4_if_index, v6_if_index)` changed.
pub fn set_enabled(on: bool) -> bool {
    ENABLED.store(on, Ordering::SeqCst);
    INITIALIZED.store(true, Ordering::Release);
    refresh()
}

/// Re-scans local network adapters & proxy settings, updating kernel `IP_UNICAST_IF`
/// pinning for `netwatch` (UDP) and `iroh-relay` (TCP + Fake-IP DNS).
/// Returns `true` when effective socket pinning `(v4_if_index, v6_if_index)` changed.
pub fn refresh() -> bool {
    let enabled = ENABLED.load(Ordering::SeqCst);
    let (next, dns_servers) = probe_environment(enabled);
    let (pin_v4, pin_v6) = if next.pinned {
        (next.v4_if_index, next.v6_if_index)
    } else {
        (0, 0)
    };

    let prev = {
        let mut g = state_lock().write().unwrap();
        let old = g.clone();
        *g = next.clone();
        old
    };

    iroh::set_bypass_interface(pin_v4, pin_v6);
    iroh_relay::set_bypass_proxy(enabled, pin_v4, pin_v6, dns_servers);

    let prev_pin = if prev.pinned { (prev.v4_if_index, prev.v6_if_index) } else { (0, 0) };
    let pin_changed = prev_pin != (pin_v4, pin_v6) || prev.enabled != next.enabled;
    if pin_changed {
        if next.pinned {
            log!(
                "proxy-bypass: active — bypassing {} via physical NIC '{}' (if_v4={}, if_v6={})",
                next.tun_detected.as_deref().unwrap_or("TUN"),
                next.physical_adapter.as_deref().unwrap_or("unknown"),
                pin_v4,
                pin_v6
            );
        } else if enabled {
            if let Some(desc) = next.detected_summary() {
                log!("proxy-bypass: enabled (ignoring {desc}; no TUN pinning required)");
            } else {
                log!("proxy-bypass: enabled (no local proxy/TUN detected; using native routing)");
            }
        } else {
            log!("proxy-bypass: disabled");
        }
    }
    prev_pin != (pin_v4, pin_v6)
}

fn is_fake_ip(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 198 && (o[1] == 18 || o[1] == 19)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xe000) == 0x2000
}

pub(crate) fn is_vm_label(label_lower: &str) -> bool {
    VM_KEYWORDS.iter().any(|k| label_lower.contains(k))
}

pub(crate) fn is_vlan_label(label_lower: &str) -> bool {
    VLAN_KEYWORDS.iter().any(|k| label_lower.contains(k))
}

pub(crate) fn is_tun_label(label_lower: &str, if_type: InterfaceType) -> bool {
    if TUN_KEYWORDS.iter().any(|k| label_lower.contains(k))
        || label_lower.contains("uu加速器")
        || label_lower.contains("biubiu")
    {
        return true;
    }
    let has_token = label_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| matches!(tok, "tun" | "utun" | "meta" | "warp" | "mihomo" | "clash"));
    if has_token {
        return true;
    }
    matches!(if_type, InterfaceType::Tunnel | InterfaceType::ProprietaryVirtual)
}

#[cfg(windows)]
fn read_windows_system_proxy() -> Option<String> {
    use winreg::{RegKey, enums::*};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .ok()?;
    let enabled: u32 = key.get_value("ProxyEnable").unwrap_or(0);
    if enabled == 0 {
        return None;
    }
    let server: String = key.get_value("ProxyServer").unwrap_or_default();
    let trimmed = server.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[cfg(not(windows))]
fn read_windows_system_proxy() -> Option<String> {
    None
}

fn read_env_proxy() -> Option<String> {
    for var in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
        if let Ok(v) = std::env::var(var) {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn probe_environment(enabled: bool) -> (BypassSnapshot, Vec<Ipv4Addr>) {
    let sys_proxy_detected = read_windows_system_proxy();
    let env_proxy_detected = read_env_proxy();

    let mut tun_detected: Option<String> = None;
    let mut best_v4: Option<(u32, String, Vec<Ipv4Addr>, bool)> = None;
    let mut best_v6: Option<(u32, String)> = None;

    for iface in netdev::get_interfaces() {
        if !iface.is_up() || iface.is_loopback() {
            continue;
        }
        let friendly = iface
            .friendly_name
            .clone()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| iface.name.clone());
        let desc = iface.description.clone().unwrap_or_default();
        let label = format!("{} {} {}", iface.name, friendly, desc).to_ascii_lowercase();

        let is_vm = is_vm_label(&label);
        let is_vlan = is_vlan_label(&label);
        let has_fake_ip = iface.ipv4.iter().any(|n| is_fake_ip(n.addr()));
        let is_tun = !is_vlan && (is_tun_label(&label, iface.if_type) || has_fake_ip);

        if is_tun {
            if tun_detected.is_none() {
                tun_detected = Some(if desc.is_empty() || desc.eq_ignore_ascii_case(&friendly) {
                    friendly
                } else {
                    format!("{friendly} ({desc})")
                });
            }
            continue;
        }
        if is_vm || is_vlan {
            continue;
        }

        let has_real_v4 = iface
            .ipv4
            .iter()
            .any(|n| !n.addr().is_loopback() && !n.addr().is_link_local() && !is_fake_ip(n.addr()));
        let has_gw_v4 = iface
            .gateway
            .as_ref()
            .is_some_and(|g| g.ipv4.iter().any(|ip| !is_fake_ip(*ip)));
        if has_real_v4 && iface.index != 0 {
            let dns_v4: Vec<Ipv4Addr> = iface
                .dns_servers
                .iter()
                .filter_map(|ip| match ip {
                    std::net::IpAddr::V4(v4)
                        if !v4.is_loopback() && !v4.is_unspecified() && !is_fake_ip(*v4) =>
                    {
                        Some(*v4)
                    }
                    _ => None,
                })
                .collect();
            let replace = match &best_v4 {
                None => true,
                Some((_, _, _, prev_gw)) => has_gw_v4 && !*prev_gw,
            };
            if replace {
                best_v4 = Some((iface.index, friendly.clone(), dns_v4, has_gw_v4));
            }
        }

        let has_global_v6 = iface.ipv6.iter().any(|n| is_public_v6(n.addr()));
        if has_global_v6 && iface.index != 0 && best_v6.is_none() {
            best_v6 = Some((iface.index, friendly));
        }
    }

    let (v4_if_index, physical_adapter, dns_servers) = match best_v4 {
        Some((idx, name, dns, _)) => (idx, Some(name), dns),
        None => (0, best_v6.as_ref().map(|(_, n)| n.clone()), Vec::new()),
    };
    let v6_if_index = best_v6.map_or(0, |(idx, _)| idx);

    // Engage kernel IP_UNICAST_IF pinning on Windows whenever bypass is enabled AND a local
    // TUN adapter is active (preserves native routing for Tailscale/EasyTier when no TUN exists).
    let pinned = cfg!(windows) && enabled && tun_detected.is_some() && (v4_if_index != 0 || v6_if_index != 0);

    (
        BypassSnapshot {
            enabled,
            tun_detected,
            sys_proxy_detected,
            env_proxy_detected,
            physical_adapter,
            v4_if_index,
            v6_if_index,
            pinned,
        },
        dns_servers,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_tun_vm_and_vlan_labels_accurately() {
        assert!(is_tun_label("meta wintun userspace tunnel", InterfaceType::Tunnel));
        assert!(is_tun_label("clash-verge tun", InterfaceType::Ethernet));
        assert!(is_tun_label("singbox_tun", InterfaceType::Ethernet));
        assert!(!is_tun_label("intel(r) wi-fi 6e ax211", InterfaceType::Wireless80211));
        assert!(is_vlan_label("tailscale tunnel"));
        assert!(is_vlan_label("easytier virtual nic"));
        assert!(is_vm_label("vethernet (wsl (hyper-v firewall))"));
        assert!(!is_vm_label("realtek gaming 2.5gbe family controller"));
    }

    #[test]
    fn fake_ip_and_snapshot_summary_work() {
        assert!(is_fake_ip(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_fake_ip(Ipv4Addr::new(198, 19, 255, 254)));
        assert!(!is_fake_ip(Ipv4Addr::new(223, 5, 5, 5)));

        let s = BypassSnapshot {
            enabled: true,
            tun_detected: Some("Meta (Wintun)".into()),
            sys_proxy_detected: Some("127.0.0.1:7897".into()),
            env_proxy_detected: None,
            physical_adapter: Some("WLAN".into()),
            v4_if_index: 12,
            v6_if_index: 12,
            pinned: true,
        };
        let text = s.detected_summary().unwrap();
        assert!(text.contains("Meta (Wintun)"));
        assert!(text.contains("127.0.0.1:7897"));
    }
}
