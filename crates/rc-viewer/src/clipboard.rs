//! Bidirectional clipboard sync over the session connection (`rc/desktop/3`).
//!
//! Stream header and causal ordering live in `rc_proto::clipboard`:
//! - Control stream: `Msg::ClipOffer { seq, seen, format, bytes }` announces a local copy.
//! - Data stream: unidirectional stream at priority `-1` (below input/video/audio):
//!   `[u8 STREAM_CLIPBOARD][u32 BE seq][u32 BE seen][u8 format][u32 BE len][data]`.
//!
//! Supported formats on mobile controllers:
//! - `FORMAT_TEXT` (`1`): UTF-8 text (up to `MAX_TEXT`, 16 MiB).
//! - `FORMAT_PNG` (`2`): PNG image bytes (up to `MAX_TRANSFER`, 64 MiB).
//! - `FORMAT_FILES` (`3`): Windows file-list transfers are politely ignored on mobile.

use std::{
    io::Write as _,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use iroh::endpoint::{Connection, RecvStream};
pub use rc_proto::clipboard::{ClipOrder, decode_stream_header, encode_stream_header};
use rc_proto::proto::{Msg, STREAM_FILE, STREAM_FILE_PUSH};
use serde::Serialize;
use tokio::{sync::mpsc, task::AbortHandle};

use crate::session::Callback;

/// Wire clipboard format: UTF-8 plain text.
pub const FORMAT_TEXT: u8 = 1;
/// Wire clipboard format: PNG image bytes.
pub const FORMAT_PNG: u8 = 2;
/// Wire clipboard format: desktop file list (unsupported on mobile).
pub const FORMAT_FILES: u8 = 3;

/// Largest UTF-8 text accepted/sent (16 MiB, matching desktop `clipboard.rs`).
pub const MAX_TEXT: usize = 16 << 20;
/// Largest clipboard transfer accepted/sent (64 MiB, matching desktop `clipboard.rs`).
pub const MAX_TRANSFER: usize = 64 << 20;

/// Cap initial buffer pre-allocation so a corrupt/oversized header cannot OOM before data arrives.
const INITIAL_RESERVE_CAP: usize = 1 << 20;
const FILE_XFER_TIMEOUT: Duration = Duration::from_secs(30);
const FILE_XFER_CHUNK: usize = 256 * 1024;
const MAX_FILE_ENTRIES: usize = 50_000;
const MAX_FILE_REL_UTF16: usize = 259;

/// Metadata for a single file or directory shared in a `FORMAT_FILES` clipboard payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RemoteClipFile {
    pub index: usize,
    pub rel: String,
    pub dir: bool,
    pub size: u64,
    pub mtime: u64,
}

#[derive(Serialize)]
struct RemoteClipFilesPayload<'a> {
    seq: u32,
    files: &'a [RemoteClipFile],
}

/// Decodes a `FORMAT_FILES` payload matching desktop `clipfiles::encode_list`.
pub fn decode_file_list(b: &[u8]) -> Result<Vec<RemoteClipFile>> {
    let mut off = 0usize;
    let take = |n: usize, pos: &mut usize| -> Result<&[u8]> {
        let s = b.get(*pos..*pos + n).ok_or_else(|| anyhow!("file list ends unexpectedly"))?;
        *pos += n;
        Ok(s)
    };
    let count = u32::from_be_bytes(take(4, &mut off)?.try_into()?) as usize;
    if count == 0 || count > MAX_FILE_ENTRIES {
        bail!("invalid file list count {count}");
    }
    let mut out = Vec::with_capacity(count.min(4096));
    for idx in 0..count {
        let dir = take(1, &mut off)?[0] != 0;
        let size = u64::from_be_bytes(take(8, &mut off)?.try_into()?);
        let mtime = u64::from_be_bytes(take(8, &mut off)?.try_into()?);
        let len = u32::from_be_bytes(take(4, &mut off)?.try_into()?) as usize;
        let rel = String::from_utf8(take(len, &mut off)?.to_vec())?;
        if rel.encode_utf16().count() > MAX_FILE_REL_UTF16
            || !rel.split('/').all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains([':', '\\', '\0']))
        {
            bail!("unsafe path {rel:?} in file list");
        }
        out.push(RemoteClipFile { index: idx, rel, dir, size, mtime });
    }
    Ok(out)
}

/// Returns true when `(format, len)` is supported and within protocol limits.
pub fn validate_payload(format: u8, len: usize) -> bool {
    match format {
        FORMAT_TEXT => len > 0 && len <= MAX_TEXT,
        FORMAT_PNG | FORMAT_FILES => len > 0 && len <= MAX_TRANSFER,
        _ => false,
    }
}

/// Streams a single file `index` from host copy `seq` (`STREAM_FILE`) directly into `dest_path`.
pub async fn download_file(
    conn: Connection,
    seq: u32,
    index: u32,
    dest_path: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<u64> {
    let (mut send, mut recv) = tokio::time::timeout(FILE_XFER_TIMEOUT, conn.open_bi())
        .await
        .context("open file stream timed out")??;
    let mut req = Vec::with_capacity(17);
    req.push(STREAM_FILE);
    req.extend_from_slice(&seq.to_be_bytes());
    req.extend_from_slice(&index.to_be_bytes());
    req.extend_from_slice(&0u64.to_be_bytes());
    send.write_all(&req).await?;
    send.finish()?;

    let mut status = [0u8; 1];
    tokio::time::timeout(FILE_XFER_TIMEOUT, recv.read_exact(&mut status))
        .await
        .context("file header timed out")??;
    if status[0] != 0 {
        let mut len_b = [0u8; 4];
        recv.read_exact(&mut len_b).await?;
        let n = (u32::from_be_bytes(len_b) as usize).min(4096);
        let mut msg = vec![0u8; n];
        recv.read_exact(&mut msg).await?;
        bail!("{}", String::from_utf8_lossy(&msg));
    }
    let mut len_b = [0u8; 8];
    recv.read_exact(&mut len_b).await?;
    let total = u64::from_be_bytes(len_b);

    let mut file = std::fs::File::create(dest_path)
        .with_context(|| format!("create {}", dest_path.display()))?;
    let mut received: u64 = 0;
    let mut last_pct: u64 = 0;
    on_progress(0, total);
    while received < total {
        let want = FILE_XFER_CHUNK.min((total - received) as usize);
        match tokio::time::timeout(FILE_XFER_TIMEOUT, recv.read_chunk(want))
            .await
            .context("file download timed out")?
        {
            Ok(Some(chunk)) => {
                if chunk.is_empty() {
                    continue;
                }
                if received + chunk.len() as u64 > total {
                    bail!("host sent more bytes than declared ({total})");
                }
                received += chunk.len() as u64;
                let (mut f, data) = (file, chunk);
                file = tokio::task::spawn_blocking(move || -> Result<std::fs::File> {
                    f.write_all(&data)?;
                    Ok(f)
                })
                .await??;
                let pct = if total > 0 { received * 100 / total } else { 100 };
                if pct >= last_pct + 2 || received == total {
                    last_pct = pct;
                    on_progress(received, total);
                }
            }
            Ok(None) => bail!("download interrupted at {received}/{total} bytes"),
            Err(e) => return Err(anyhow!(e)),
        }
    }
    file.flush()?;
    Ok(total)
}

/// Pushes a local file directly to the connected Windows host (`STREAM_FILE_PUSH`)
/// into its `Downloads\RemoteControl\` directory, returning the remote saved path.
pub async fn push_file(
    conn: Connection,
    file_name: &str,
    src_path: &Path,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<String> {
    use std::io::Read as _;
    let clean_name = file_name.trim();
    if clean_name.is_empty() {
        bail!("file name is empty");
    }
    let meta = std::fs::metadata(src_path)
        .with_context(|| format!("stat {}", src_path.display()))?;
    let total = meta.len();
    let (mut send, mut recv) = tokio::time::timeout(FILE_XFER_TIMEOUT, conn.open_bi())
        .await
        .context("open upload stream timed out")??;
    let _ = send.set_priority(-2);

    let name_bytes = clean_name.as_bytes();
    let name_len = name_bytes.len().min(1024);
    let mut header = Vec::with_capacity(13 + name_len);
    header.push(STREAM_FILE_PUSH);
    header.extend_from_slice(&(name_len as u32).to_be_bytes());
    header.extend_from_slice(&name_bytes[..name_len]);
    header.extend_from_slice(&total.to_be_bytes());
    send.write_all(&header).await?;

    let mut file = std::fs::File::open(src_path)
        .with_context(|| format!("open {}", src_path.display()))?;
    let mut sent: u64 = 0;
    let mut last_pct: u64 = 0;
    on_progress(0, total);
    while sent < total {
        let want = FILE_XFER_CHUNK.min((total - sent) as usize);
        let (f, chunk) = tokio::task::spawn_blocking(move || {
            let mut file = f_from(file);
            let mut buf = vec![0u8; want];
            let n = file.read(&mut buf);
            (file, n.map(|n| {
                buf.truncate(n);
                buf
            }))
        })
        .await?;
        file = f;
        let chunk = chunk?;
        if chunk.is_empty() {
            bail!("source file ended early at {sent}/{total}");
        }
        send.write_all(&chunk).await?;
        sent += chunk.len() as u64;
        let pct = if total > 0 { sent * 100 / total } else { 100 };
        if pct >= last_pct + 2 || sent == total {
            last_pct = pct;
            on_progress(sent, total);
        }
    }
    send.finish()?;

    let mut status = [0u8; 1];
    tokio::time::timeout(FILE_XFER_TIMEOUT, recv.read_exact(&mut status))
        .await
        .context("upload ack timed out")??;
    let mut len_b = [0u8; 4];
    recv.read_exact(&mut len_b).await?;
    let msg_len = (u32::from_be_bytes(len_b) as usize).min(4096);
    let mut msg = vec![0u8; msg_len];
    recv.read_exact(&mut msg).await?;
    let text = String::from_utf8_lossy(&msg).into_owned();
    if status[0] != 0 {
        bail!("{text}");
    }
    Ok(text)
}

#[inline]
fn f_from(f: std::fs::File) -> std::fs::File {
    f
}

/// Per-connection clipboard sync controller (viewer side: `host = false`).
///
/// Created fresh on every QUIC connection (including redials and route switches)
/// because the Windows host starts a new `ClipSync` with `seq = 1` per connection.
pub struct ClipSession {
    conn: Connection,
    ctrl_tx: mpsc::UnboundedSender<Msg>,
    order: Mutex<ClipOrder>,
    current_send: Mutex<Option<AbortHandle>>,
}

impl ClipSession {
    pub fn new(conn: Connection, ctrl_tx: mpsc::UnboundedSender<Msg>) -> Self {
        Self {
            conn,
            ctrl_tx,
            order: Mutex::new(ClipOrder::new(false)),
            current_send: Mutex::new(None),
        }
    }

    /// Records an incoming `Msg::ClipOffer` from the host.
    pub fn on_offer(&self, seq: u32) {
        self.order.lock().unwrap_or_else(|e| e.into_inner()).heard(seq);
    }

    /// Announces and streams a local clipboard copy to the host.
    pub fn send_local(&self, format: u8, data: Vec<u8>) {
        if !validate_payload(format, data.len()) {
            return;
        }
        let Ok(bytes_len) = u32::try_from(data.len()) else {
            return;
        };
        let (seq, seen) = self.order.lock().unwrap_or_else(|e| e.into_inner()).local_copy();
        if self.ctrl_tx.send(Msg::ClipOffer { seq, seen, format, bytes: bytes_len }).is_err() {
            self.order.lock().unwrap_or_else(|e| e.into_inner()).unsent();
            return;
        }
        let conn = self.conn.clone();
        let handle = tokio::spawn(async move {
            let _ = send_one(&conn, seq, seen, format, &data).await;
        })
        .abort_handle();

        let mut slot = self.current_send.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(prev) = slot.replace(handle) {
            prev.abort();
        }
    }

    /// Receives one `STREAM_CLIPBOARD` unidirectional stream from the host and
    /// delivers it to `cb.on_clipboard` if it is still the newest copy.
    pub async fn receive_stream(&self, mut r: RecvStream, cb: Arc<dyn Callback>, token: u64) {
        let mut head = [0u8; 13];
        if r.read_exact(&mut head).await.is_err() {
            return;
        }
        let (seq, seen, format, len) = decode_stream_header(&head);
        if !validate_payload(format, len) {
            let _ = r.stop(0u32.into());
            return;
        }
        self.order.lock().unwrap_or_else(|e| e.into_inner()).heard(seq);

        let mut data = Vec::with_capacity(len.min(INITIAL_RESERVE_CAP));
        while data.len() < len {
            let still_wanted = self.order.lock().unwrap_or_else(|e| e.into_inner()).wanted(seq);
            if !still_wanted {
                let _ = r.stop(0u32.into());
                return;
            }
            match r.read_chunk(len - data.len()).await {
                Ok(Some(chunk)) => data.extend_from_slice(&chunk),
                Ok(None) | Err(_) => return,
            }
        }
        if data.len() != len {
            return;
        }
        let should_apply = self.order.lock().unwrap_or_else(|e| e.into_inner()).apply(seq, seen);
        if should_apply {
            if format == FORMAT_FILES {
                if let Ok(files) = decode_file_list(&data)
                    && let Ok(json) = serde_json::to_string(&RemoteClipFilesPayload { seq, files: &files })
                {
                    cb.on_clipboard_files(token, seq, &json);
                }
            } else {
                cb.on_clipboard(token, format, &data);
            }
        }
    }

    pub fn abort_pending(&self) {
        if let Some(h) = self.current_send.lock().unwrap_or_else(|e| e.into_inner()).take() {
            h.abort();
        }
    }
}

impl Drop for ClipSession {
    fn drop(&mut self) {
        self.abort_pending();
    }
}

async fn send_one(conn: &Connection, seq: u32, seen: u32, format: u8, data: &[u8]) -> Result<(), ()> {
    let mut s = conn.open_uni().await.map_err(|_| ())?;
    let _ = s.set_priority(-1);
    let head = encode_stream_header(seq, seen, format, data.len() as u32);
    s.write_all(&head).await.map_err(|_| ())?;
    s.write_all(data).await.map_err(|_| ())?;
    s.finish().map_err(|_| ())?;
    let _ = s.stopped().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_proto::proto::STREAM_CLIPBOARD;

    #[test]
    fn order_alternating_copies_both_sides_converge() {
        let (mut host, mut viewer) = (ClipOrder::new(true), ClipOrder::new(false));

        let (v1, v1_seen) = viewer.local_copy();
        assert_eq!((v1, v1_seen), (1, 0));
        assert!(host.apply(v1, v1_seen));

        let (h1, h1_seen) = host.local_copy();
        assert_eq!((h1, h1_seen), (1, 1));
        viewer.heard(h1);
        assert!(viewer.apply(h1, h1_seen));

        let (v2, v2_seen) = viewer.local_copy();
        assert_eq!((v2, v2_seen), (2, 1));
        assert!(host.apply(v2, v2_seen));
    }

    #[test]
    fn order_simultaneous_copies_host_wins_tie() {
        let (mut host, mut viewer) = (ClipOrder::new(true), ClipOrder::new(false));
        let (h1, h1_seen) = host.local_copy();
        let (v1, v1_seen) = viewer.local_copy();
        assert_eq!((h1, h1_seen), (1, 0));
        assert_eq!((v1, v1_seen), (1, 0));

        // Viewer accepts host's tie-breaking copy; host rejects viewer's concurrent copy.
        assert!(viewer.apply(h1, h1_seen));
        assert!(!host.apply(v1, v1_seen));
    }

    #[test]
    fn order_local_copy_after_hearing_offer_cancels_in_flight_remote() {
        let (mut host, mut viewer) = (ClipOrder::new(true), ClipOrder::new(false));
        let (h1, h1_seen) = host.local_copy();
        viewer.heard(h1);

        // User copies locally on iOS before host's large PNG finishes downloading.
        let (v1, v1_seen) = viewer.local_copy();
        assert_eq!(v1_seen, 1);
        assert!(!viewer.wanted(h1));
        assert!(!viewer.apply(h1, h1_seen));
        assert!(host.apply(v1, v1_seen));
    }

    #[test]
    fn order_unsent_rolls_back_seq() {
        let mut viewer = ClipOrder::new(false);
        assert_eq!(viewer.local_copy(), (1, 0));
        viewer.unsent();
        assert_eq!(viewer.local_copy(), (1, 0));
    }

    #[test]
    fn wire_header_roundtrip() {
        let head = encode_stream_header(42, 7, FORMAT_PNG, 123_456);
        assert_eq!(head[0], STREAM_CLIPBOARD);
        assert_eq!(&head[1..], &[0, 0, 0, 42, 0, 0, 0, 7, 2, 0, 1, 0xe2, 0x40]);
        let tail: [u8; 13] = head[1..14].try_into().unwrap();
        assert_eq!(decode_stream_header(&tail), (42, 7, FORMAT_PNG, 123_456));
    }

    #[test]
    fn validate_payload_checks_format_and_bounds() {
        assert!(!validate_payload(FORMAT_TEXT, 0));
        assert!(validate_payload(FORMAT_TEXT, 1));
        assert!(validate_payload(FORMAT_TEXT, MAX_TEXT));
        assert!(!validate_payload(FORMAT_TEXT, MAX_TEXT + 1));

        assert!(!validate_payload(FORMAT_PNG, 0));
        assert!(validate_payload(FORMAT_PNG, MAX_TRANSFER));
        assert!(!validate_payload(FORMAT_PNG, MAX_TRANSFER + 1));

        assert!(validate_payload(FORMAT_FILES, 128));
        assert!(!validate_payload(99, 16));
    }

    #[test]
    fn decode_file_list_parses_and_rejects_traversal() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u32.to_be_bytes());
        // Dir entry
        buf.push(1);
        buf.extend_from_slice(&0u64.to_be_bytes());
        buf.extend_from_slice(&123u64.to_be_bytes());
        buf.extend_from_slice(&4u32.to_be_bytes());
        buf.extend_from_slice(b"docs");
        // File entry
        buf.push(0);
        buf.extend_from_slice(&4096u64.to_be_bytes());
        buf.extend_from_slice(&456u64.to_be_bytes());
        buf.extend_from_slice(&10u32.to_be_bytes());
        buf.extend_from_slice(b"docs/a.txt");

        let parsed = decode_file_list(&buf).unwrap();
        assert_eq!(parsed.len(), 2);
        assert!(parsed[0].dir);
        assert_eq!(parsed[1].rel, "docs/a.txt");
        assert_eq!(parsed[1].size, 4096);

        // Traversal path must fail
        let mut bad = Vec::new();
        bad.extend_from_slice(&1u32.to_be_bytes());
        bad.push(0);
        bad.extend_from_slice(&10u64.to_be_bytes());
        bad.extend_from_slice(&0u64.to_be_bytes());
        bad.extend_from_slice(&6u32.to_be_bytes());
        bad.extend_from_slice(b"../bad");
        assert!(decode_file_list(&bad).is_err());
    }
}
