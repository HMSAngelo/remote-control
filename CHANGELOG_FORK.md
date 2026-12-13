# Remote Control v1.4.0 (1.0 High-Hz / Frame-Gen / WOL Fork Release)

Based on upstream [Peteroooooooo/remote-control](https://github.com/Peteroooooooo/remote-control) v1.3.1, audited against open upstream issues (`#52`, `#50`, `#49`, `#47`, `#37`) and reference streaming projects (Apollo, Sunshine, Osmium, RustDesk, UpSnap).

## Highlights

### 1. 1440p 240Hz Ultra-High-Refresh Streaming
- **Quality Menu & Auto FPS**: Added `240` fps chip (`[Auto, 30, 60, 120, 144, 240]`), raised `AUTO_FPS_MAX` from `144` to `240`, and expanded bitrate chips to `[Auto, 10M, 20M, 40M, 80M, 120M, 150M]`.
- **Auto Bitrate Ceiling**: Raised `pipeline::auto_bps` cap from `150 Mbps` to `200 Mbps` for 1440p 240Hz / 4K 120Hz+ headroom.
- **240Hz Hardware Encoder Tuning**: Added dedicated low-latency speed tier (`10`) in `encode::default_speed` for discrete GPU streams above `165 fps` to stay within the `4.16 ms` frame budget.
- **Triple-Buffered WGC Frame Pool**: Upgraded `Direct3D11CaptureFramePool::CreateFreeThreaded` from 2 to 3 buffers (`wgc.rs`), matching the 3-slot shared capture ring to avoid frame drops at 240Hz and during Frame Generation.

### 2. Frame Generation Capture & Diagnostics
- **Selectable Windows Capture Backend (`CaptureMode`)**: Added `Auto (WGC)` / `WGC` / `DXGI` setting persisted in `settings.txt` (`capture_mode=auto|wgc|dxgi`), switchable live during streaming without reconnecting via Lobby Settings, CLI (`remote-control set capture auto|wgc|dxgi`), and remote admin config.
- **Compatibility Matrix**:
  - **Lossless Scaling (LSFG)** & **AMD FSR 3 FG**: Captured natively out of the box via WGC (`SetMinUpdateInterval(1ms)` + 3-buffer pool).
  - **NVIDIA DLSS 3/4 Frame Generation**: Hardware Independent Flip / MPO bypasses DWM; use Borderless Windowed mode + disable DWM MPO (`OverlayTestMode = 5`, reboot) to route frames through DWM Composed Flip for WGC capture.
- **Built-in `doctor` Frame-Gen Readiness Check**: Inspects HAGS (`HwSchMode`), DWM MPO (`OverlayTestMode`), and active capture backend, with a one-click copyable disable-MPO command.

### 3. Native Wake-on-LAN (Direct LAN + Cross-WAN Peer Relay)
- **Zero-Config MAC Auto-Learning**: Added `ADMIN_GET_MAC` (6) & `ADMIN_WAKE_LAN` (5) on the existing authenticated `AdminReq` channel (100% wire-compatible with upstream v1.3.1 clients and mobile apps). When a saved PC comes online, its primary physical NIC MAC is automatically learned and stored in `devices.txt` (backwards-compatible optional 6th column).
- **Multi-NIC Directed + Global Broadcast**: `wol.rs` binds each active physical IPv4 interface individually (skipping WSL/Hyper-V/VPN virtual adapters) and sends standard 102-byte Magic Packets to both subnet directed broadcast and `255.255.255.255` on UDP ports 9 and 7.
- **Cross-WAN WOL Relay**: Automatically forwards `ADMIN_WAKE_LAN` through up to 4 online "My PC" peers (or an explicit `--via <peer>`) so offline machines can be woken remotely from outside the LAN.
- **Lobby UI & CLI**:
  - Offline PC cards display a direct **Wake (唤醒)** button + right-click **Wake-on-LAN** menu item.
  - Lobby Settings displays and copies this PC's primary LAN MAC.
  - CLI: `remote-control wol <device_or_mac> [--broadcast <ip>] [--via <peer>]` and `remote-control set mac <device-id>=<AA:BB:CC:DD:EE:FF>`.

### 4. Gamepad Polling & Vibration Improvements
- Upgraded viewer gamepad polling from `125 Hz` (`8 ms`) to `250 Hz` (`4 ms`).
- Upgraded host rumble forwarding throttle from `30 Hz` (`33 ms`) to `60 Hz` (`16 ms`).
- Fixed sustained vibration cutoff bug: raised `gilrs` force-feedback effect duration from `1000 ms` to `5000 ms` and added a `3 s` active-rumble keepalive in `RumbleGate::should_send`.

### 5. Upstream Bug Fix (Issue #52)
- Fixed `DXGI_ERROR_INVALID_CALL` during privacy-screen unlock / console handoff terminating the viewer prematurely with `ExactCaptureUnavailable` (`close code 11`) by adding `DXGI_ERROR_INVALID_CALL` to `capture::needs_recheck`, keeping exact output isolation intact within the bounded recovery deadline.
