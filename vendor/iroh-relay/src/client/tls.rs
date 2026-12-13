//! Functionality related to lower-level tls-based connection establishment.
//!
//! Primarily to support [`ClientBuilder::connect`].
//!
//! This doesn't work in the browser - thus separated into its own file.

// Based on tailscale/derp/derphttp/derphttp_client.go

use std::{
    collections::VecDeque,
    future::Future,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{
        OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use data_encoding::BASE64;
use http_body_util::Empty;
use hyper::{Request, upgrade::Parts};
use hyper_util::rt::TokioIo;
use n0_error::e;
use n0_future::{
    FuturesUnordered, MaybeFuture, StreamExt, task,
    time::{self},
};
use percent_encoding::percent_decode_str;
use rustls::client::Resumption;
use tokio::net::TcpStream;
use tracing::{Instrument, error, info_span};

use super::{
    streams::{MaybeTlsStream, ProxyStream},
    *,
};
use crate::defaults::timeouts::*;

#[derive(Debug, Clone, Default)]
struct BypassConfig {
    v4_if_index: u32,
    v6_if_index: u32,
    dns_servers: Vec<Ipv4Addr>,
}

static BYPASS_PROXY: AtomicBool = AtomicBool::new(false);
static BYPASS_CFG: OnceLock<RwLock<BypassConfig>> = OnceLock::new();

fn bypass_cfg_lock() -> &'static RwLock<BypassConfig> {
    BYPASS_CFG.get_or_init(|| RwLock::new(BypassConfig::default()))
}

/// Configures local-proxy / TUN bypass for relay TCP dials and Fake-IP DNS avoidance.
///
/// When `bypass_proxy` is `true`, configured HTTP proxy URLs are ignored. On Windows,
/// when `v4_if_index` or `v6_if_index` is non-zero (local TUN adapter detected),
/// non-loopback relay TCP sockets are pinned to the physical NIC via `IP_UNICAST_IF` /
/// `IPV6_UNICAST_IF` and DNS bypasses Fake-IP (`198.18.0.0/15`) via direct physical-NIC UDP DNS.
pub fn set_bypass_proxy(
    bypass_proxy: bool,
    v4_if_index: u32,
    v6_if_index: u32,
    dns_servers: Vec<Ipv4Addr>,
) {
    BYPASS_PROXY.store(bypass_proxy, Ordering::SeqCst);
    let mut g = bypass_cfg_lock()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    g.v4_if_index = if bypass_proxy { v4_if_index } else { 0 };
    g.v6_if_index = if bypass_proxy { v6_if_index } else { 0 };
    g.dns_servers = if bypass_proxy { dns_servers } else { Vec::new() };
}

/// Returns whether local-proxy bypass is enabled for relay connections.
pub fn bypass_proxy_enabled() -> bool {
    BYPASS_PROXY.load(Ordering::SeqCst)
}

fn current_bypass_cfg() -> BypassConfig {
    bypass_cfg_lock()
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn is_fake_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 198 && (o[1] == 18 || o[1] == 19)
        }
        IpAddr::V6(_) => false,
    }
}

fn is_private_or_overlay(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_link_local()
                || matches!(v4.octets(), [100, 64..=127, _, _])
        }
        IpAddr::V6(v6) => (v6.segments()[0] & 0xfe00) == 0xfc00,
    }
}

#[cfg(windows)]
fn apply_windows_tcp_if(raw_socket: usize, is_v6: bool, v4_idx: u32, v6_idx: u32) -> bool {
    const IPPROTO_IP: i32 = 0;
    const IPPROTO_IPV6: i32 = 41;
    const IP_UNICAST_IF: i32 = 31;
    const IPV6_UNICAST_IF: i32 = 31;
    #[link(name = "ws2_32")]
    unsafe extern "system" {
        fn setsockopt(
            s: usize,
            level: i32,
            optname: i32,
            optval: *const u8,
            optlen: i32,
        ) -> i32;
    }
    if !is_v6 && v4_idx != 0 {
        let opt = v4_idx.to_be_bytes();
        let rc = unsafe { setsockopt(raw_socket, IPPROTO_IP, IP_UNICAST_IF, opt.as_ptr(), 4) };
        return rc == 0;
    }
    if is_v6 && v6_idx != 0 {
        let opt = v6_idx.to_ne_bytes();
        let rc = unsafe { setsockopt(raw_socket, IPPROTO_IPV6, IPV6_UNICAST_IF, opt.as_ptr(), 4) };
        return rc == 0;
    }
    false
}

/// Encodes a minimal RFC 1035 standard DNS query packet (`qtype`: 1 = A, 28 = AAAA).
fn build_dns_query(host: &str, qtype: u16, txid: u16) -> Option<Vec<u8>> {
    let trimmed = host.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return None;
    }
    let mut pkt = Vec::with_capacity(trimmed.len() + 18);
    pkt.extend_from_slice(&txid.to_be_bytes());
    pkt.extend_from_slice(&0x0100u16.to_be_bytes()); // standard recursive query (RD=1)
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT = 1
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT = 0
    pkt.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT = 0
    pkt.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT = 0
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        pkt.push(label.len() as u8);
        pkt.extend_from_slice(label.as_bytes());
    }
    pkt.push(0);
    pkt.extend_from_slice(&qtype.to_be_bytes());
    pkt.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    Some(pkt)
}

fn skip_dns_name(pkt: &[u8], mut off: usize) -> Option<usize> {
    let mut steps = 0usize;
    while off < pkt.len() {
        let len = pkt[off];
        if len == 0 {
            return Some(off + 1);
        }
        if (len & 0xC0) == 0xC0 {
            if off + 1 >= pkt.len() {
                return None;
            }
            return Some(off + 2);
        }
        if (len & 0xC0) != 0 {
            return None;
        }
        off = off.checked_add(1 + usize::from(len))?;
        steps += 1;
        if steps > 128 {
            return None;
        }
    }
    None
}

/// Parses A / AAAA records from an RFC 1035 DNS response packet, rejecting Fake-IPs.
fn parse_dns_response(pkt: &[u8], expected_txid: u16) -> Vec<IpAddr> {
    let mut out = Vec::new();
    if pkt.len() < 12 {
        return out;
    }
    let txid = u16::from_be_bytes([pkt[0], pkt[1]]);
    if txid != expected_txid {
        return out;
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    // QR=1 and RCODE=0 (NOERROR)
    if (flags & 0x8000) == 0 || (flags & 0x000F) != 0 {
        return out;
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]);
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]);
    let mut off = 12usize;
    for _ in 0..qdcount {
        let Some(next) = skip_dns_name(pkt, off) else {
            return out;
        };
        off = match next.checked_add(4) {
            Some(v) if v <= pkt.len() => v,
            _ => return out,
        };
    }
    for _ in 0..ancount {
        let Some(next) = skip_dns_name(pkt, off) else {
            break;
        };
        if next + 10 > pkt.len() {
            break;
        }
        let rtype = u16::from_be_bytes([pkt[next], pkt[next + 1]]);
        let rclass = u16::from_be_bytes([pkt[next + 2], pkt[next + 3]]);
        let rdlen = usize::from(u16::from_be_bytes([pkt[next + 8], pkt[next + 9]]));
        let rdata_start = next + 10;
        let Some(rdata_end) = rdata_start.checked_add(rdlen) else {
            break;
        };
        if rdata_end > pkt.len() {
            break;
        }
        if rclass == 1 {
            if rtype == 1 && rdlen == 4 {
                let ip = IpAddr::V4(Ipv4Addr::new(
                    pkt[rdata_start],
                    pkt[rdata_start + 1],
                    pkt[rdata_start + 2],
                    pkt[rdata_start + 3],
                ));
                if !is_fake_ip(ip) && !ip.is_unspecified() && !out.contains(&ip) {
                    out.push(ip);
                }
            } else if rtype == 28 && rdlen == 16 {
                let mut arr = [0u8; 16];
                arr.copy_from_slice(&pkt[rdata_start..rdata_end]);
                let ip = IpAddr::V6(Ipv6Addr::from(arr));
                if !ip.is_unspecified() && !out.contains(&ip) {
                    out.push(ip);
                }
            }
        }
        off = rdata_end;
    }
    out
}

/// Resolves `host` via direct UDP DNS pinned to the physical IPv4 NIC, bypassing TUN Fake-IP.
#[cfg(windows)]
async fn direct_dns_resolve_windows(host: &str, v4_if_index: u32, servers: &[Ipv4Addr]) -> Vec<IpAddr> {
    use std::os::windows::io::AsRawSocket;

    let mut targets: Vec<Ipv4Addr> = servers
        .iter()
        .copied()
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified() && !is_fake_ip(IpAddr::V4(*ip)))
        .collect();
    for fallback in [
        Ipv4Addr::new(223, 5, 5, 5),
        Ipv4Addr::new(119, 29, 29, 29),
        Ipv4Addr::new(1, 1, 1, 1),
    ] {
        if !targets.contains(&fallback) {
            targets.push(fallback);
        }
    }
    let Ok(sock2) = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    ) else {
        return Vec::new();
    };
    let _ = apply_windows_tcp_if(sock2.as_raw_socket() as usize, false, v4_if_index, 0);
    if sock2
        .bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)).into())
        .is_err()
        || sock2.set_nonblocking(true).is_err()
    {
        return Vec::new();
    }
    let std_udp: std::net::UdpSocket = sock2.into();
    let Ok(udp) = tokio::net::UdpSocket::from_std(std_udp) else {
        return Vec::new();
    };

    let Some(q_a) = build_dns_query(host, 1, 0x5243) else {
        return Vec::new();
    };
    let Some(q_aaaa) = build_dns_query(host, 28, 0x5244) else {
        return Vec::new();
    };

    let mut results = Vec::new();
    for dns_ip in targets.into_iter().take(4) {
        let dst = SocketAddr::from((dns_ip, 53));
        let _ = udp.send_to(&q_a, dst).await;
        let _ = udp.send_to(&q_aaaa, dst).await;
        let mut buf = [0u8; 512];
        let deadline = tokio::time::Instant::now() + Duration::from_millis(650);
        let mut got_a = false;
        let mut got_aaaa = false;
        while !(got_a && got_aaaa) {
            let rem = deadline.saturating_duration_since(tokio::time::Instant::now());
            if rem.is_zero() {
                break;
            }
            match time::timeout(rem, udp.recv_from(&mut buf)).await {
                Ok(Ok((n, _))) => {
                    let slice = &buf[..n];
                    if n >= 2 {
                        let id = u16::from_be_bytes([slice[0], slice[1]]);
                        if id == 0x5243 {
                            got_a = true;
                            for ip in parse_dns_response(slice, 0x5243) {
                                if !results.contains(&ip) {
                                    results.push(ip);
                                }
                            }
                        } else if id == 0x5244 {
                            got_aaaa = true;
                            for ip in parse_dns_response(slice, 0x5244) {
                                if !results.contains(&ip) {
                                    results.push(ip);
                                }
                            }
                        }
                    }
                }
                _ => break,
            }
        }
        if !results.is_empty() {
            break;
        }
    }
    results
}

#[derive(Debug, Clone)]
pub(super) struct MaybeTlsStreamBuilder {
    url: Url,
    dns_resolver: DnsResolver,
    proxy_url: Option<Url>,
    prefer_ipv6: bool,
    tls_config: rustls::ClientConfig,
}

impl MaybeTlsStreamBuilder {
    pub(super) fn new(
        url: Url,
        dns_resolver: DnsResolver,
        tls_config: rustls::ClientConfig,
    ) -> Self {
        Self {
            url,
            dns_resolver,
            proxy_url: None,
            prefer_ipv6: false,
            tls_config,
        }
    }

    pub(super) fn proxy_url(mut self, proxy_url: Option<Url>) -> Self {
        self.proxy_url = proxy_url;
        self
    }

    pub(super) fn prefer_ipv6(mut self, prefer: bool) -> Self {
        self.prefer_ipv6 = prefer;
        self
    }

    pub(super) async fn connect(mut self) -> Result<MaybeTlsStream<ProxyStream>, ConnectError> {
        if bypass_proxy_enabled() {
            self.proxy_url = None;
        }
        let mut config = self.tls_config.clone();
        config.resumption = Resumption::default();
        let tls_connector: tokio_rustls::TlsConnector = Arc::new(config).into();

        if self.proxy_url.is_none() && self.use_tls() {
            let hostname = self
                .tls_servername()
                .ok_or_else(|| e!(ConnectError::InvalidTlsServername))?
                .to_owned();
            // A TUN can acknowledge TCP before it reaches the relay. A direct
            // TLS connection only wins after authenticating the relay.
            return race_addresses(&self.dns_resolver, &self.url, self.prefer_ipv6, |addr| {
                let hostname = hostname.clone();
                let tls_connector = tls_connector.clone();
                async move {
                    let tcp = ProxyStream::Raw(connect_tcp(addr).await?);
                    let stream = time::timeout(
                        Duration::from_secs(10),
                        tls_connector.connect(hostname, tcp),
                    )
                    .await
                    .map_err(DialError::from)?
                    .map_err(|err| e!(ConnectError::Tls, err))?;
                    Ok(MaybeTlsStream::Tls(stream))
                }
            })
            .await;
        }

        let tcp_stream = self.dial_url(&tls_connector).await?;

        let local_addr = tcp_stream
            .local_addr()
            .map_err(|_| e!(ConnectError::NoLocalAddr))?;

        debug!(server_addr = ?tcp_stream.peer_addr(), %local_addr, "TCP stream connected");

        if self.use_tls() {
            trace!("Starting TLS handshake");
            let hostname = self
                .tls_servername()
                .ok_or_else(|| e!(ConnectError::InvalidTlsServername))?;

            let hostname = hostname.to_owned();
            let tls_stream = tls_connector
                .connect(hostname, tcp_stream)
                .await
                .map_err(|err| e!(ConnectError::Tls, err))?;
            trace!("tls_connector connect success");
            Ok(MaybeTlsStream::Tls(tls_stream))
        } else {
            trace!("Starting handshake");
            Ok(MaybeTlsStream::Raw(tcp_stream))
        }
    }

    fn use_tls(&self) -> bool {
        // only disable tls if we are explicitly dialing a http url
        #[allow(clippy::match_like_matches_macro)]
        match self.url.scheme() {
            "http" => false,
            "ws" => false,
            _ => true,
        }
    }

    fn tls_servername(&self) -> Option<rustls::pki_types::ServerName<'_>> {
        let host_str = self.url.host_str()?;
        let servername = rustls::pki_types::ServerName::try_from(host_str).ok()?;
        Some(servername)
    }

    async fn dial_url(
        &self,
        tls_connector: &tokio_rustls::TlsConnector,
    ) -> Result<ProxyStream, DialError> {
        if let Some(ref proxy) = self.proxy_url {
            let stream = self.dial_url_proxy(proxy.clone(), tls_connector).await?;
            Ok(ProxyStream::Proxied(stream))
        } else {
            let stream =
                dial_happy_eyeballs(&self.dns_resolver, &self.url, self.prefer_ipv6).await?;
            Ok(ProxyStream::Raw(stream))
        }
    }

    async fn dial_url_proxy(
        &self,
        proxy_url: Url,
        tls_connector: &tokio_rustls::TlsConnector,
    ) -> Result<util::Chain<std::io::Cursor<Bytes>, MaybeTlsStream<tokio::net::TcpStream>>, DialError>
    {
        debug!(%self.url, %proxy_url, "dial url via proxy");

        let tcp_stream = dial_happy_eyeballs(&self.dns_resolver, &proxy_url, self.prefer_ipv6)
            .await
            .map_err(|err| match err {
                DialError::InvalidTargetPort { meta } => DialError::ProxyInvalidTargetPort { meta },
                err => err,
            })?;

        // Setup TLS if necessary
        let io = if proxy_url.scheme() == "http" {
            MaybeTlsStream::Raw(tcp_stream)
        } else {
            let hostname = proxy_url.host_str().ok_or_else(|| {
                e!(DialError::ProxyInvalidUrl {
                    proxy_url: proxy_url.clone()
                })
            })?;
            let hostname =
                rustls::pki_types::ServerName::try_from(hostname.to_string()).map_err(|_| {
                    e!(DialError::ProxyInvalidTlsServername {
                        proxy_hostname: hostname.to_string()
                    })
                })?;
            let tls_stream = tls_connector.connect(hostname, tcp_stream).await?;
            MaybeTlsStream::Tls(tls_stream)
        };
        let io = TokioIo::new(io);

        let target_host = self.url.host_str().ok_or_else(|| {
            e!(DialError::InvalidUrl {
                url: self.url.clone()
            })
        })?;

        let port = url_port(&self.url).ok_or_else(|| e!(DialError::InvalidTargetPort))?;

        // Establish Proxy Tunnel
        let mut req_builder = Request::builder()
            .uri(format!("{target_host}:{port}"))
            .method("CONNECT")
            .header("Host", target_host)
            .header("Proxy-Connection", "Keep-Alive");
        if !proxy_url.username().is_empty() {
            // Passthrough authorization
            // https://developer.mozilla.org/en-US/docs/Web/HTTP/Headers/Proxy-Authorization
            debug!(
                "setting proxy-authorization: username={}",
                proxy_url.username()
            );
            // `Url` keeps the username and password percent-encoded.
            let mut to_encode: Vec<u8> = percent_decode_str(proxy_url.username()).collect();
            to_encode.push(b':');
            to_encode.extend(percent_decode_str(proxy_url.password().unwrap_or_default()));
            let encoded = BASE64.encode(&to_encode);
            req_builder = req_builder.header("Proxy-Authorization", format!("Basic {encoded}"));
        }
        let req = req_builder
            .body(Empty::<Bytes>::new())
            .expect("fixed config");

        debug!("Sending proxy request: {:?}", req);

        let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
            .await
            .map_err(|err| e!(DialError::ProxyConnect, err))?;
        task::spawn(async move {
            if let Err(err) = conn.with_upgrades().await {
                error!("Proxy connection failed: {:?}", err);
            }
        });

        let res = sender
            .send_request(req)
            .await
            .map_err(|err| e!(DialError::ProxyConnect, err))?;
        if !res.status().is_success() {
            return Err(e!(DialError::ProxyConnectInvalidStatus {
                status: res.status()
            }));
        }

        let upgraded = hyper::upgrade::on(res)
            .await
            .map_err(|err| e!(DialError::ProxyConnect, err))?;
        let Parts { io, read_buf, .. } = upgraded
            .downcast::<TokioIo<MaybeTlsStream<tokio::net::TcpStream>>>()
            .expect("only this upgrade used");

        let res = util::chain(std::io::Cursor::new(read_buf), io.into_inner());

        Ok(res)
    }
}

async fn dial_happy_eyeballs(
    dns_resolver: &DnsResolver,
    url: &Url,
    prefer_ipv6: bool,
) -> Result<TcpStream, DialError> {
    race_addresses(dns_resolver, url, prefer_ipv6, connect_tcp).await
}

async fn connect_tcp(addr: SocketAddr) -> Result<TcpStream, DialError> {
    #[cfg(windows)]
    {
        let cfg = current_bypass_cfg();
        let pin_idx = match addr {
            SocketAddr::V4(_) => cfg.v4_if_index,
            SocketAddr::V6(_) => cfg.v6_if_index,
        };
        if pin_idx != 0 && !addr.ip().is_loopback() {
            use std::os::windows::io::AsRawSocket;
            let pinned_fut = async {
                let sock = match addr {
                    SocketAddr::V4(_) => tokio::net::TcpSocket::new_v4()?,
                    SocketAddr::V6(_) => tokio::net::TcpSocket::new_v6()?,
                };
                let _ = apply_windows_tcp_if(
                    sock.as_raw_socket() as usize,
                    addr.is_ipv6(),
                    cfg.v4_if_index,
                    cfg.v6_if_index,
                );
                sock.connect(addr).await
            };
            match time::timeout(DIAL_ENDPOINT_TIMEOUT, pinned_fut).await {
                Ok(Ok(stream)) => {
                    stream.set_nodelay(true)?;
                    return Ok(stream);
                }
                Ok(Err(e)) if !is_private_or_overlay(addr.ip()) => return Err(e.into()),
                Err(e) if !is_private_or_overlay(addr.ip()) => return Err(e.into()),
                Ok(Err(_)) | Err(_) => {
                    // Private/overlay relay (e.g. Tailscale/EasyTier): fall back to OS routing.
                }
            }
        }
    }
    let stream = time::timeout(DIAL_ENDPOINT_TIMEOUT, TcpStream::connect(addr)).await??;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// Resolves `url` and races connection attempts across the resulting addresses,
/// Happy Eyeballs style (RFC 8305).
///
/// IPv4 and IPv6 addresses stream in as their lookups resolve and are appended
/// to a single queue. The loop dials them one at a time, [`pop_family`] taking
/// the next address interleaved by family, the preferred one (`prefer_ipv6`)
/// first:
///
/// - the first attempt waits a [`RESOLUTION_DELAY`] head start for the preferred
///   family while only the other family has resolved, and starts immediately
///   once the preferred family resolves;
/// - each later attempt starts [`CONNECTION_ATTEMPT_DELAY`] after the previous
///   one, or as soon as the last in-flight attempt fails, whichever comes first,
///   except the other family's first address, which starts at once;
/// - each dialer limits the time spent on a single address.
///
/// The first connection to succeed is returned; the rest are dropped, which
/// cancels them.
async fn race_addresses<T, E, F, Fut>(
    dns_resolver: &DnsResolver,
    url: &Url,
    prefer_ipv6: bool,
    dial: F,
) -> Result<T, E>
where
    E: From<DialError>,
    F: Fn(SocketAddr) -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let port = url_port(url).ok_or_else(|| e!(DialError::InvalidTargetPort))?;

    // Stream of resolved addresses.
    let resolve_stream = dns_resolver.resolve_host_all(url, DNS_TIMEOUT);
    tokio::pin!(resolve_stream);
    // Set to `true` once `resolve_stream` yielded `None`, to not poll it again after completion.
    let mut resolve_stream_finished = false;
    // Addresses resolved but not yet tried, in arrival order.
    let mut queue: VecDeque<IpAddr> = VecDeque::new();
    #[cfg(windows)]
    {
        let cfg = current_bypass_cfg();
        if cfg.v4_if_index != 0
            && let Some(host) = url.host_str()
            && host.parse::<IpAddr>().is_err()
            && !host.eq_ignore_ascii_case("localhost")
        {
            let direct_ips = direct_dns_resolve_windows(host, cfg.v4_if_index, &cfg.dns_servers).await;
            for ip in direct_ips {
                if !queue.contains(&ip) {
                    queue.push_back(ip);
                }
            }
            if !queue.is_empty() {
                resolve_stream_finished = true;
            }
        }
    }
    // Family to dial next, toggled to interleave.
    let mut next_prefer_v6 = prefer_ipv6;
    // In-progress connection attempts.
    let mut dials = FuturesUnordered::new();
    // Whether the first connection attempt has been started yet.
    let mut started = false;
    // Whether an address of each family has been dialed, by `is_ipv6()`.
    let mut tried = [false; 2];
    // Last error that occurred, returned if no connection attempt succeeded.
    let mut last_err = None;
    // Timer after which to start the next connection attempt, or `None` for immediately.
    let next_dial_delayed_until = MaybeFuture::None;
    tokio::pin!(next_dial_delayed_until);

    loop {
        if resolve_stream_finished && queue.is_empty() && dials.is_empty() {
            // Nothing left to resolve, attempt, or wait on.
            return Err(last_err.unwrap_or_else(|| DialError::from(e!(DnsError::NoResponse)).into()));
        }

        // The next dial is due and an address is waiting: dial the next address,
        // interleaved by family, and set the timer for the next attempt.
        if next_dial_delayed_until.is_none()
            && let Some(ip) = pop_family(&mut queue, &mut next_prefer_v6)
        {
            let addr = SocketAddr::new(ip, port);
            dials.push(dial(addr).instrument(info_span!("connect", %addr)));
            started = true;
            tried[usize::from(ip.is_ipv6())] = true;
            if queue.iter().any(|a| !tried[usize::from(a.is_ipv6())]) {
                // The other family starts at once: whichever connects first
                // is kept. A family that works but takes a much longer way
                // (IPv4 at 200 ms with loss beside IPv6 at 50 ms, the same
                // relay) would otherwise win just by starting first.
                next_dial_delayed_until.as_mut().set_none();
            } else {
                next_dial_delayed_until
                    .as_mut()
                    .set_future(time::sleep(CONNECTION_ATTEMPT_DELAY));
            }
        }

        // All three arms are guarded, but it is guaranteed that at least one arm
        // is enabled, otherwise the check at the top of the loop returns.
        tokio::select! {
            biased;
            // Yields when a dial attempt completed.
            Some(res) = dials.next(), if !dials.is_empty() => match res {
                Ok(stream) => return Ok(stream),
                Err(err) => {
                    last_err = Some(err);
                    if dials.is_empty() {
                        // Fail fast: start the next attempt now rather than waiting it out.
                        next_dial_delayed_until.as_mut().set_none();
                    }
                }
            },
            // Yields when the next address is resolved.
            addr = resolve_stream.next(), if !resolve_stream_finished => {
                match addr {
                    Some(Ok(ip)) => {
                        if bypass_proxy_enabled() && is_fake_ip(ip) {
                            continue;
                        }
                        if !queue.contains(&ip) {
                            queue.push_back(ip);
                        }
                        if !started {
                            // If no connection attempt has been started, and a non-preferred
                            // address is resolved, delay the connect by `RESOLUTION_DELAY`.
                            // If a preferred address arrives later but before this delay expires,
                            // it will be dialed instead.
                            if prefer_ipv6 == ip.is_ipv6() {
                                next_dial_delayed_until.as_mut().set_none();
                            } else if next_dial_delayed_until.is_none() {
                                next_dial_delayed_until.as_mut().set_future(time::sleep(RESOLUTION_DELAY));
                            }
                        } else if !tried[usize::from(ip.is_ipv6())] {
                            next_dial_delayed_until.as_mut().set_none();
                        }
                    }
                    Some(Err(err)) => {
                    last_err = Some(DialError::from(err).into());
                    }
                    None => {
                        resolve_stream_finished = true;
                        if !started {
                            next_dial_delayed_until.as_mut().set_none();
                        }
                    }
                }
            }
            // Yields when the next dial attempt is due, if the timer is set.
            () = &mut next_dial_delayed_until, if next_dial_delayed_until.is_some() => {},
        }
    }
}

/// Removes the next address to attempt, preferring `*next_is_v6`'s family and
/// flipping it so families interleave; falls back to whatever is available.
fn pop_family(addrs: &mut VecDeque<IpAddr>, next_is_v6: &mut bool) -> Option<IpAddr> {
    let idx = addrs
        .iter()
        .position(|ip| ip.is_ipv6() == *next_is_v6)
        .unwrap_or(0);
    let addr = addrs.remove(idx)?;
    *next_is_v6 = !*next_is_v6;
    Some(addr)
}

fn url_port(url: &Url) -> Option<u16> {
    if let Some(port) = url.port() {
        return Some(port);
    }

    match url.scheme() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use tokio::net::TcpListener;

    use super::*;
    use crate::test_utils::static_resolver;

    fn relay_url(port: u16) -> Url {
        format!("http://relay.test:{port}")
            .parse()
            .expect("valid url")
    }

    /// An unreachable IPv4 address (RFC 5737 TEST-NET-1).
    fn dead_v4(n: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 0, 2, n)
    }

    /// An unreachable IPv6 address (RFC 3849 documentation prefix).
    fn dead_v6(n: u16) -> Ipv6Addr {
        Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, n)
    }

    /// Tests that all addresses are tried until one succeeds.
    #[tokio::test]
    async fn tries_addresses_until_one_connects() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let addrs = (1..5).map(dead_v4).chain([Ipv4Addr::LOCALHOST]).collect();
        let resolver = static_resolver(addrs, vec![]);
        let stream = dial_happy_eyeballs(&resolver, &relay_url(port), false)
            .await
            .expect("should skip the invalid addrs and still connect");
        assert_eq!(stream.peer_addr().unwrap().ip(), Ipv4Addr::LOCALHOST);
    }

    /// Tests if the preferred family is unreachable the non-preferred family is used.
    #[tokio::test]
    async fn falls_back_from_unreachable_preferred_family() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let resolver = static_resolver(vec![Ipv4Addr::LOCALHOST], vec![dead_v6(1), dead_v6(2)]);

        let stream = dial_happy_eyeballs(&resolver, &relay_url(port), true)
            .await
            .expect("falls back to IPv4");
        assert!(stream.peer_addr().unwrap().is_ipv4());
    }

    /// Tests that the other family does not wait for the preferred one: a
    /// preferred IPv4 address that never answers does not hold IPv6 back.
    #[tokio::test]
    async fn other_family_races_from_the_start() {
        let listener = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let resolver = static_resolver(vec![dead_v4(1)], vec![Ipv6Addr::LOCALHOST]);

        let t = std::time::Instant::now();
        let stream = dial_happy_eyeballs(&resolver, &relay_url(port), false)
            .await
            .expect("IPv6 connects");
        assert!(stream.peer_addr().unwrap().is_ipv6());
        assert!(t.elapsed() < CONNECTION_ATTEMPT_DELAY, "took {:?}", t.elapsed());
    }

    #[tokio::test]
    async fn errors_when_all_addresses_unreachable() {
        let resolver = static_resolver(vec![dead_v4(1), dead_v4(2)], vec![dead_v6(1)]);
        let err = dial_happy_eyeballs(&resolver, &relay_url(80), true)
            .await
            .expect_err("nothing reachable");
        dbg!(&err);
        assert!(matches!(
            err,
            DialError::Io { .. } | DialError::Timeout { .. }
        ));
    }

    #[tokio::test]
    async fn errors_when_nothing_resolves() {
        let resolver = static_resolver(vec![], vec![]);
        let err = dial_happy_eyeballs(&resolver, &relay_url(80), false)
            .await
            .expect_err("no addresses to dial");
        assert!(matches!(err, DialError::Dns { .. }));
    }

    /// Dials through a fake proxy with the given userinfo and returns the
    /// `Proxy-Authorization` header the proxy received.
    ///
    /// The proxy reads the `CONNECT` request and hangs up, so the dial fails.
    #[cfg(with_crypto_provider)]
    async fn proxy_authorization_for(userinfo: &str) -> String {
        use std::time::Duration;

        use tokio::io::AsyncReadExt;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy = task::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(stream.read_u8().await.unwrap());
            }
            String::from_utf8(head).unwrap()
        });

        let proxy_url = format!("http://{userinfo}@proxy.test:{port}")
            .parse()
            .expect("valid url");
        let resolver = static_resolver(vec![Ipv4Addr::LOCALHOST], vec![]);
        let res = MaybeTlsStreamBuilder::new(
            relay_url(443),
            resolver,
            crate::tls::make_dangerous_client_config(),
        )
        .proxy_url(Some(proxy_url))
        .connect()
        .await;
        assert!(res.is_err(), "the proxy never opens the tunnel");

        let head = time::timeout(Duration::from_secs(5), proxy)
            .await
            .expect("the proxy received no request")
            .unwrap();
        head.lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("proxy-authorization")
                    .then(|| value.trim().to_string())
            })
            .expect("no Proxy-Authorization header")
    }

    /// Tests that the proxy credentials use the standard base64 alphabet (RFC 7617).
    #[cfg(with_crypto_provider)]
    #[tokio::test]
    async fn proxy_authorization_uses_standard_base64() {
        // The URL-safe alphabet gives "dXNlcjpzM2NyZXR-fg==".
        assert_eq!(
            proxy_authorization_for("user:s3cret~~").await,
            "Basic dXNlcjpzM2NyZXR+fg=="
        );
    }

    /// Tests that the proxy credentials are percent-decoded before they are encoded.
    #[cfg(with_crypto_provider)]
    #[tokio::test]
    async fn proxy_authorization_decodes_credentials() {
        // `Url` keeps these passwords as "s3cret%3E%3E" and "p%40ss".
        assert_eq!(
            proxy_authorization_for("user:s3cret>>").await,
            "Basic dXNlcjpzM2NyZXQ+Pg=="
        );
        assert_eq!(
            proxy_authorization_for("user:p%40ss").await,
            "Basic dXNlcjpwQHNz"
        );
    }

    #[test]
    fn direct_dns_codec_round_trip_and_fake_ip_filter() {
        let q = build_dns_query("aps1-1.relay.n0.iroh.link.", 1, 0x1234).expect("valid query");
        assert_eq!(&q[0..2], &[0x12, 0x34]);
        assert!(is_fake_ip(IpAddr::V4(Ipv4Addr::new(198, 18, 0, 42))));
        assert!(is_fake_ip(IpAddr::V4(Ipv4Addr::new(198, 19, 255, 1))));
        assert!(!is_fake_ip(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));

        // Synthetic DNS response with compressed name pointer (0xC00C):
        // answer 1 = Fake-IP 198.18.0.5 (must be dropped), answer 2 = 203.0.113.7 (kept).
        let mut resp = q.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, RCODE=0
        resp[6] = 0x00;
        resp[7] = 0x02; // ANCOUNT=2
        // RR1: Fake-IP
        resp.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 18, 0, 5]);
        // RR2: Real IP
        resp.extend_from_slice(&[0xC0, 0x0C, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, 7]);
        let ips = parse_dns_response(&resp, 0x1234);
        assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 7))]);
    }
}
