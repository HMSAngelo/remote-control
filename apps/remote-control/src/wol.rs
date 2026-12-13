//! Wake-on-LAN (WOL): MAC parsing/formatting, primary physical NIC MAC detection,
//! and multi-interface UDP Magic Packet broadcast (`FF*6 + MAC*16` on ports 9 and 7).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};

use anyhow::{Context, Result, anyhow, bail};

/// Virtual adapter keywords excluded when selecting the host's primary physical MAC
/// or enumerating local LAN interfaces for directed WOL broadcasts.
const VIRTUAL_NIC_KEYWORDS: [&str; 9] = [
    "vethernet",
    "wsl",
    "hyper-v",
    "vmware",
    "virtualbox",
    "docker",
    "tailscale",
    "wireguard",
    "zerotier",
];

/// Parses a MAC address (`AA:BB:CC:DD:EE:FF`, `AA-BB-CC-DD-EE-FF`, or `AABBCCDDEEFF`)
/// into 6 raw octets. Rejects broadcast (`FF:FF:FF:FF:FF:FF`) and all-zero addresses.
pub fn parse_mac(raw: &str) -> Result<[u8; 6]> {
    let trimmed = raw.trim();
    let hex_only: String = trimmed
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | '.' | ' '))
        .collect();
    if hex_only.len() != 12 || !hex_only.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("invalid MAC address `{trimmed}` (expected AA:BB:CC:DD:EE:FF)");
    }
    let mut mac = [0u8; 6];
    for (i, slot) in mac.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex_only[i * 2..i * 2 + 2], 16)
            .with_context(|| format!("invalid hex byte in MAC `{trimmed}`"))?;
    }
    if mac == [0u8; 6] || mac == [0xffu8; 6] {
        bail!("invalid MAC address `{trimmed}` (zero or broadcast)");
    }
    Ok(mac)
}

/// Formats 6 MAC octets as canonical uppercase colon-separated `AA:BB:CC:DD:EE:FF`.
pub fn format_mac(mac: [u8; 6]) -> String {
    format!(
        "{:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

/// Normalizes a MAC string into canonical uppercase `AA:BB:CC:DD:EE:FF` or returns `None`.
pub fn normalize_mac(raw: &str) -> Option<String> {
    parse_mac(raw).ok().map(format_mac)
}

/// Builds the standard 102-byte Wake-on-LAN Magic Packet (`6 x 0xFF` + `16 x MAC`).
pub fn build_magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut pkt = [0u8; 102];
    pkt[..6].fill(0xFF);
    for chunk in pkt[6..].chunks_exact_mut(6) {
        chunk.copy_from_slice(&mac);
    }
    pkt
}

fn is_virtual_nic(i: &netdev::Interface) -> bool {
    let label = format!(
        "{} {} {}",
        i.name,
        i.friendly_name.as_deref().unwrap_or(""),
        i.description.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    VIRTUAL_NIC_KEYWORDS.iter().any(|k| label.contains(k))
}

/// Returns this machine's best physical LAN adapter MAC address (prefers an active
/// non-virtual interface with a default gateway, falling back to any active non-virtual NIC).
pub fn local_primary_mac() -> Option<String> {
    let mut gw_mac: Option<[u8; 6]> = None;
    let mut fallback_mac: Option<[u8; 6]> = None;
    for i in netdev::get_interfaces() {
        if !i.is_up() || i.is_loopback() || is_virtual_nic(&i) {
            continue;
        }
        let Some(m) = i.mac_addr else { continue };
        let octets = m.octets();
        if octets == [0u8; 6] || octets == [0xffu8; 6] {
            continue;
        }
        let has_usable_v4 = i.ipv4.iter().any(|n| !n.addr().is_link_local() && !n.addr().is_loopback());
        if i.gateway.is_some() && has_usable_v4 {
            gw_mac = Some(octets);
            break;
        }
        if fallback_mac.is_none() && has_usable_v4 {
            fallback_mac = Some(octets);
        }
    }
    gw_mac.or(fallback_mac).map(format_mac)
}

/// Computes the IPv4 directed broadcast address for `(addr, prefix_len)`.
fn directed_broadcast(addr: Ipv4Addr, prefix_len: u8) -> Option<Ipv4Addr> {
    if prefix_len == 0 || prefix_len >= 31 {
        return None;
    }
    let mask = !0u32 << (32 - prefix_len);
    let bcast = u32::from(addr) | !mask;
    Some(Ipv4Addr::from(bcast))
}

/// Sends Wake-on-LAN Magic Packets for `mac_str`.
///
/// When `broadcast_override` is provided, sends to that IP (ports 9 and 7).
/// Otherwise broadcasts across every active non-virtual local IPv4 interface
/// (binding each socket to the interface IP so Windows does not route global
/// broadcasts out a Hyper-V / WSL / VPN virtual adapter), sending both the
/// subnet-directed broadcast and `255.255.255.255`.
///
/// Returns a short human-readable summary of targets reached.
pub fn send_wol(mac_str: &str, broadcast_override: Option<&str>) -> Result<String> {
    let mac = parse_mac(mac_str)?;
    let canonical = format_mac(mac);
    let pkt = build_magic_packet(mac);
    let mut sent_targets: Vec<String> = Vec::new();

    if let Some(raw_ip) = broadcast_override.map(str::trim).filter(|s| !s.is_empty()) {
        let ip: IpAddr = raw_ip
            .parse()
            .with_context(|| format!("invalid WOL broadcast IP `{raw_ip}`"))?;
        let bind_addr = match ip {
            IpAddr::V4(_) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
            IpAddr::V6(_) => SocketAddr::from(([0u16; 8], 0)),
        };
        let sock = UdpSocket::bind(bind_addr).context("bind WOL UDP socket")?;
        sock.set_broadcast(true).context("enable SO_BROADCAST")?;
        for port in [9u16, 7u16] {
            let dst = SocketAddr::new(ip, port);
            sock.send_to(&pkt, dst)
                .with_context(|| format!("send WOL packet to {dst}"))?;
        }
        return Ok(format!("{canonical} -> {ip}:9,7"));
    }

    // Enumerate every active physical IPv4 interface and bind explicitly per NIC.
    let mut nic_targets: Vec<(Ipv4Addr, Vec<Ipv4Addr>)> = Vec::new();
    for i in netdev::get_interfaces() {
        if !i.is_up() || i.is_loopback() || is_virtual_nic(&i) {
            continue;
        }
        for net4 in &i.ipv4 {
            let ip = net4.addr();
            if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
                continue;
            }
            let mut dsts = vec![Ipv4Addr::BROADCAST];
            if let Some(bcast) = directed_broadcast(ip, net4.prefix_len())
                && bcast != Ipv4Addr::BROADCAST
            {
                dsts.push(bcast);
            }
            nic_targets.push((ip, dsts));
        }
    }

    if nic_targets.is_empty() {
        nic_targets.push((Ipv4Addr::UNSPECIFIED, vec![Ipv4Addr::BROADCAST]));
    }

    let mut last_err: Option<anyhow::Error> = None;
    for (bind_ip, dsts) in nic_targets {
        let sock = match UdpSocket::bind(SocketAddrV4::new(bind_ip, 0)) {
            Ok(s) => s,
            Err(e) => {
                last_err = Some(anyhow!("bind {bind_ip}: {e}"));
                continue;
            }
        };
        if let Err(e) = sock.set_broadcast(true) {
            last_err = Some(anyhow!("SO_BROADCAST on {bind_ip}: {e}"));
            continue;
        }
        for dst_ip in dsts {
            let mut ok_any = false;
            for port in [9u16, 7u16] {
                if sock.send_to(&pkt, SocketAddrV4::new(dst_ip, port)).is_ok() {
                    ok_any = true;
                }
            }
            if ok_any {
                let tag = format!("{dst_ip} (via {bind_ip})");
                if !sent_targets.contains(&tag) {
                    sent_targets.push(tag);
                }
            }
        }
    }

    if sent_targets.is_empty() {
        return Err(last_err.unwrap_or_else(|| anyhow!("failed to send WOL packet on any local interface")));
    }
    Ok(format!("{canonical} -> {}", sent_targets.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_mac_variants() {
        let expected = [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF];
        assert_eq!(parse_mac("aa:bb:cc:dd:ee:ff").unwrap(), expected);
        assert_eq!(parse_mac("AA-BB-CC-DD-EE-FF").unwrap(), expected);
        assert_eq!(parse_mac("aabb.ccdd.eeff").unwrap(), expected);
        assert_eq!(parse_mac("aabbccddeeff").unwrap(), expected);
        assert_eq!(format_mac(expected), "AA:BB:CC:DD:EE:FF");
        assert_eq!(normalize_mac("aa-bb-cc-dd-ee-ff").as_deref(), Some("AA:BB:CC:DD:EE:FF"));

        assert!(parse_mac("").is_err());
        assert!(parse_mac("00:00:00:00:00:00").is_err());
        assert!(parse_mac("FF:FF:FF:FF:FF:FF").is_err());
        assert!(parse_mac("AA:BB:CC:DD:EE").is_err());
        assert!(parse_mac("GG:BB:CC:DD:EE:FF").is_err());
    }

    #[test]
    fn magic_packet_has_exact_102_byte_layout() {
        let mac = [0x01, 0x23, 0x45, 0x67, 0x89, 0xAB];
        let pkt = build_magic_packet(mac);
        assert_eq!(pkt.len(), 102);
        assert_eq!(&pkt[..6], &[0xFF; 6]);
        for i in 0..16 {
            let start = 6 + i * 6;
            assert_eq!(&pkt[start..start + 6], &mac);
        }
    }

    #[test]
    fn directed_broadcast_math() {
        assert_eq!(
            directed_broadcast(Ipv4Addr::new(192, 168, 1, 42), 24),
            Some(Ipv4Addr::new(192, 168, 1, 255))
        );
        assert_eq!(
            directed_broadcast(Ipv4Addr::new(10, 0, 12, 5), 16),
            Some(Ipv4Addr::new(10, 0, 255, 255))
        );
        assert_eq!(directed_broadcast(Ipv4Addr::new(10, 0, 0, 1), 32), None);
    }
}
