use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const WS_MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;
const WS_MASK_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn parse_port(raw: &str) -> Result<u16, String> {
    raw.parse().map_err(|_| format!("invalid port `{raw}`"))
}

fn header_pair(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split_once(':')?;
    Some((name.trim(), value.trim()))
}

fn format_headers(headers: &[(String, String)]) -> String {
    let mut out = String::new();
    for (k, v) in headers {
        out.push_str(k);
        out.push_str(": ");
        out.push_str(v);
        out.push_str("\r\n");
    }
    out
}

fn parse_status(line: &str) -> Option<u16> {
    line.split_whitespace().nth(1)?.parse().ok()
}

#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub id: u32,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub stream: bool,
}

#[derive(Clone, Debug)]
pub struct WsRequest {
    pub id: u32,
    pub url: String,
}

#[derive(Debug)]
pub enum WsCommand {
    Text(String),
    Close { code: u16, reason: String },
}

#[derive(Debug)]
pub enum NetEvent {
    Head { id: u32, status: u16, headers: Vec<(String, String)> },
    Chunk { id: u32, data: String },
    Done { id: u32 },
    Error { id: u32, message: String },
    WsOpen { id: u32 },
    WsText { id: u32, data: String },
    WsClose { id: u32, code: u16, reason: String },
    WsError { id: u32, message: String },
}

pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

pub fn spawn_http(req: HttpRequest, cancel: Arc<AtomicBool>, tx: Sender<NetEvent>, wake: Option<WakeFn>) {
    thread::spawn(move || {
        let id = req.id;
        let emit = |ev: NetEvent| {
            let _ = tx.send(ev);
            if let Some(ref w) = wake {
                w();
            }
        };
        if let Err(message) = execute_http(req, &cancel, &emit) {
            if !cancel.load(Ordering::Relaxed) {
                emit(NetEvent::Error { id, message });
            }
        }
    });
}

pub fn spawn_ws(
    req: WsRequest,
    cancel: Arc<AtomicBool>,
    commands: Receiver<WsCommand>,
    tx: Sender<NetEvent>,
    wake: Option<WakeFn>,
) {
    thread::spawn(move || {
        let id = req.id;
        let sink = EventSink { tx, wake };
        if let Err(message) = execute_ws(req, &cancel, commands, &sink) {
            if !cancel.load(Ordering::Relaxed) {
                sink.emit(NetEvent::WsError { id, message });
            }
        }
    });
}

#[derive(Clone)]
struct EventSink {
    tx: Sender<NetEvent>,
    wake: Option<WakeFn>,
}

impl EventSink {
    fn emit(&self, ev: NetEvent) {
        let _ = self.tx.send(ev);
        if let Some(w) = &self.wake {
            w();
        }
    }
}

struct ParsedWsUrl {
    secure: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_ws_url(raw: &str) -> Result<ParsedWsUrl, String> {
    let (secure, rest) = if let Some(r) = raw.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = raw.strip_prefix("ws://") {
        (false, r)
    } else {
        return Err(format!("unsupported WebSocket URL scheme: `{raw}`"));
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let mut tail = &rest[end..];
    if let Some(i) = tail.find('#') {
        tail = &tail[..i];
    }
    let path = if tail.is_empty() {
        "/".to_string()
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_string()
    };
    if authority.is_empty() {
        return Err("WebSocket URL missing host".into());
    }
    let default_port = if secure { 443 } else { 80 };
    let (host, port) = if let Some(rest_authority) = authority.strip_prefix('[') {
        let Some(close) = rest_authority.find(']') else {
            return Err("invalid IPv6 host in WebSocket URL".into());
        };
        let host = rest_authority[..close].to_string();
        let port_part = &rest_authority[close + 1..];
        if port_part.is_empty() {
            (host, default_port)
        } else if let Some(p) = port_part.strip_prefix(':') {
            (host, parse_port(p)?)
        } else {
            return Err(format!("invalid WebSocket authority `{authority}`"));
        }
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if h.is_empty() {
            return Err("WebSocket URL missing host".into());
        }
        (h.to_string(), parse_port(p)?)
    } else {
        (authority.to_string(), default_port)
    };
    Ok(ParsedWsUrl { secure, host, port, path })
}

fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            let off = i * 4;
            *word = u32::from_be_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

pub(crate) fn ws_accept(key: &str) -> String {
    let digest = sha1(format!("{key}{WS_MASK_GUID}").as_bytes());
    base64_encode(&digest)
}

fn random_bytes<const N: usize>() -> [u8; N] {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut out = [0u8; N];
    let mut filled = 0;
    while filled < N {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        let nanos =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        hasher.write_u128(nanos);
        hasher.write_u32(std::process::id());
        for byte in hasher.finish().to_le_bytes() {
            if filled == N {
                break;
            }
            out[filled] = byte;
            filled += 1;
        }
    }
    out
}

fn ws_host_header(url: &ParsedWsUrl) -> String {
    let host = if url.host.contains(':') { format!("[{}]", url.host) } else { url.host.clone() };
    let default_port = if url.secure { 443 } else { 80 };
    if url.port == default_port {
        host
    } else {
        format!("{host}:{}", url.port)
    }
}

fn close_payload(code: u16, reason: &str) -> Vec<u8> {
    let bytes = reason.as_bytes();
    let mut end = bytes.len().min(123);
    while end > 0 && !reason.is_char_boundary(end) {
        end -= 1;
    }
    let mut payload = Vec::with_capacity(2 + end);
    payload.extend_from_slice(&code.to_be_bytes());
    payload.extend_from_slice(&bytes[..end]);
    payload
}

fn write_ws_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> Result<(), String> {
    let mut wire = Vec::with_capacity(payload.len() + 14);
    wire.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len < 126 {
        wire.push(0x80 | len as u8);
    } else if len <= u16::MAX as usize {
        wire.push(0x80 | 126);
        wire.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        wire.push(0x80 | 127);
        wire.extend_from_slice(&(len as u64).to_be_bytes());
    }
    let mask = random_bytes::<4>();
    wire.extend_from_slice(&mask);
    for (i, byte) in payload.iter().enumerate() {
        wire.push(byte ^ mask[i % 4]);
    }
    stream.write_all(&wire).map_err(|e| format!("websocket write failed: {e}"))?;
    stream.flush().map_err(|e| format!("websocket flush failed: {e}"))
}

struct WsFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
}

fn parse_ws_frame(buf: &mut Vec<u8>) -> Result<Option<WsFrame>, String> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let b0 = buf[0];
    let b1 = buf[1];
    if b0 & 0x70 != 0 {
        return Err("websocket frame has reserved bits set".into());
    }
    let fin = b0 & 0x80 != 0;
    let opcode = b0 & 0x0f;
    if b1 & 0x80 != 0 {
        return Err("server sent a masked websocket frame".into());
    }
    let len = match b1 & 0x7f {
        126 => {
            if buf.len() < 4 {
                return Ok(None);
            }
            u16::from_be_bytes([buf[2], buf[3]]) as usize
        }
        127 => {
            if buf.len() < 10 {
                return Ok(None);
            }
            let raw = u64::from_be_bytes(buf[2..10].try_into().unwrap_or([0; 8]));
            if raw > WS_MAX_FRAME_BYTES as u64 {
                return Err("websocket frame exceeds maximum size".into());
            }
            raw as usize
        }
        n => n as usize,
    };
    if len > WS_MAX_FRAME_BYTES {
        return Err("websocket frame exceeds maximum size".into());
    }
    let header_len = match b1 & 0x7f {
        126 => 4,
        127 => 10,
        _ => 2,
    };
    if opcode >= 8 && (!fin || len > 125) {
        return Err("invalid websocket control frame".into());
    }
    let total = header_len + len;
    if buf.len() < total {
        return Ok(None);
    }
    let payload = buf[header_len..total].to_vec();
    buf.drain(..total);
    Ok(Some(WsFrame { fin, opcode, payload }))
}

enum FrameOutcome {
    Continue,
    Closed { code: u16, reason: String },
}

fn handle_server_frame(
    id: u32,
    frame: &WsFrame,
    fragment: &mut Option<(u8, Vec<u8>)>,
    stream: &mut TcpStream,
    close_sent: bool,
    sink: &EventSink,
) -> Result<FrameOutcome, String> {
    match frame.opcode {
        0x0 => {
            let Some((msg_opcode, buf)) = fragment.as_mut() else {
                return Err("unexpected websocket continuation frame".into());
            };
            if buf.len() + frame.payload.len() > WS_MAX_FRAME_BYTES {
                return Err("fragmented websocket message exceeds maximum size".into());
            }
            buf.extend_from_slice(&frame.payload);
            if frame.fin {
                let opcode = *msg_opcode;
                let payload = std::mem::take(buf);
                *fragment = None;
                if opcode == 0x1 {
                    sink.emit(NetEvent::WsText { id, data: lossy(&payload) });
                }
            }
            Ok(FrameOutcome::Continue)
        }
        0x1 | 0x2 => {
            if fragment.is_some() {
                return Err("unexpected websocket data frame during fragmented message".into());
            }
            if frame.fin {
                if frame.opcode == 0x1 {
                    sink.emit(NetEvent::WsText { id, data: lossy(&frame.payload) });
                }
            } else {
                *fragment = Some((frame.opcode, frame.payload.clone()));
            }
            Ok(FrameOutcome::Continue)
        }
        0x8 => {
            let (code, reason) = if frame.payload.is_empty() {
                (1005, String::new())
            } else if frame.payload.len() == 1 {
                return Err("invalid websocket close frame payload".into());
            } else {
                let code = u16::from_be_bytes([frame.payload[0], frame.payload[1]]);
                let reason = lossy(&frame.payload[2..]);
                (code, reason)
            };
            if !close_sent {
                let reply = if frame.payload.is_empty() { Vec::new() } else { close_payload(code, &reason) };
                write_ws_frame(stream, 0x8, &reply)?;
            }
            Ok(FrameOutcome::Closed { code, reason })
        }
        0x9 => {
            if !close_sent {
                write_ws_frame(stream, 0xA, &frame.payload)?;
            }
            Ok(FrameOutcome::Continue)
        }
        0xA => Ok(FrameOutcome::Continue),
        other => Err(format!("unsupported websocket opcode {other}")),
    }
}

fn find_header_end(bytes: &[u8]) -> Option<usize> {
    bytes.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn connect_tcp(host: &str, port: u16) -> Result<TcpStream, String> {
    let addr = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed: {e}"))?
        .next()
        .ok_or_else(|| "DNS returned no addresses".to_string())?;
    TcpStream::connect_timeout(&addr, Duration::from_secs(15)).map_err(|e| format!("connect failed: {e}"))
}

enum CloseState {
    Open,
    Requested { deadline: Instant, reply: (u16, String) },
}

impl CloseState {
    fn new() -> Self {
        Self::Open
    }

    fn is_sent(&self) -> bool {
        matches!(self, Self::Requested { .. })
    }

    fn begin(&mut self, code: u16, reason: String) {
        *self = Self::Requested { deadline: Instant::now() + Duration::from_secs(2), reply: (code, reason) };
    }

    fn expired(&self) -> bool {
        matches!(self, Self::Requested { deadline, .. } if Instant::now() >= *deadline)
    }

    fn resolve(&mut self, code: u16, reason: String) -> (u16, String) {
        let Self::Requested { reply, .. } = std::mem::replace(self, Self::Open) else {
            return (code, reason);
        };
        if code == 1005 {
            reply
        } else {
            (code, reason)
        }
    }

    fn take_or(&mut self, fallback_code: u16) -> (u16, String) {
        match std::mem::replace(self, Self::Open) {
            Self::Requested { reply, .. } => reply,
            Self::Open => (fallback_code, String::new()),
        }
    }
}

fn execute_ws(
    req: WsRequest,
    cancel: &AtomicBool,
    commands: Receiver<WsCommand>,
    sink: &EventSink,
) -> Result<(), String> {
    let url = parse_ws_url(&req.url)?;
    if url.secure {
        #[cfg(windows)]
        {
            return execute_winhttp_ws(req.id, url, cancel, commands, sink);
        }
        #[cfg(not(windows))]
        {
            let _ = (cancel, commands, sink);
            return Err("wss:// requires Windows WinHTTP in this build".into());
        }
    }
    execute_plain_ws(req.id, url, cancel, commands, sink)
}

fn execute_plain_ws(
    id: u32,
    url: ParsedWsUrl,
    cancel: &AtomicBool,
    commands: Receiver<WsCommand>,
    sink: &EventSink,
) -> Result<(), String> {
    let mut stream = connect_tcp(&url.host, url.port)?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(15)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let key = base64_encode(&random_bytes::<16>());
    let host_header = ws_host_header(&url);
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        url.path, host_header, key
    );
    stream.write_all(request.as_bytes()).map_err(|e| format!("write handshake failed: {e}"))?;
    stream.flush().map_err(|e| format!("flush handshake failed: {e}"))?;

    let mut pending = Vec::new();
    let mut buf = [0u8; 4096];
    let header_end = loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        if let Some(pos) = find_header_end(&pending) {
            break pos;
        }
        if pending.len() > 64 * 1024 {
            return Err("websocket handshake headers too large".into());
        }
        match stream.read(&mut buf) {
            Ok(0) => return Err("connection closed during WebSocket handshake".into()),
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(e) => return Err(format!("read handshake failed: {e}")),
        }
    };
    let head = lossy(&pending[..header_end]);
    pending.drain(..header_end);
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status = parse_status(status_line)
        .ok_or_else(|| format!("malformed WebSocket handshake status line: `{}`", status_line.trim()))?;
    if status != 101 {
        return Err(format!("WebSocket handshake rejected with HTTP status {status}"));
    }
    let accept = lines.find_map(|line| {
        let (name, value) = header_pair(line)?;
        name.eq_ignore_ascii_case("sec-websocket-accept").then(|| value.to_string())
    });
    match accept {
        Some(value) if value == ws_accept(&key) => {}
        Some(_) => return Err("WebSocket handshake Sec-WebSocket-Accept mismatch".into()),
        None => return Err("WebSocket handshake missing Sec-WebSocket-Accept".into()),
    }
    sink.emit(NetEvent::WsOpen { id });

    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
    let mut fragment: Option<(u8, Vec<u8>)> = None;
    let mut close = CloseState::new();

    loop {
        if cancel.load(Ordering::Relaxed) {
            sink.emit(NetEvent::WsClose { id, code: 1000, reason: String::new() });
            return Ok(());
        }
        while let Ok(cmd) = commands.try_recv() {
            match cmd {
                WsCommand::Text(text) => {
                    if !close.is_sent() {
                        write_ws_frame(&mut stream, 0x1, text.as_bytes())?;
                    }
                }
                WsCommand::Close { code, reason } => {
                    if !close.is_sent() {
                        let payload = close_payload(code, &reason);
                        write_ws_frame(&mut stream, 0x8, &payload)?;
                        close.begin(code, reason);
                    }
                }
            }
        }
        while let Some(frame) = parse_ws_frame(&mut pending)? {
            if let FrameOutcome::Closed { code, reason } =
                handle_server_frame(id, &frame, &mut fragment, &mut stream, close.is_sent(), sink)?
            {
                let (code, reason) = close.resolve(code, reason);
                sink.emit(NetEvent::WsClose { id, code, reason });
                let _ = stream.shutdown(Shutdown::Both);
                return Ok(());
            }
        }
        if close.expired() {
            let (code, reason) = close.take_or(1000);
            sink.emit(NetEvent::WsClose { id, code, reason });
            let _ = stream.shutdown(Shutdown::Both);
            return Ok(());
        }
        match stream.read(&mut buf) {
            Ok(0) => {
                sink.emit(NetEvent::WsClose { id, code: 1006, reason: String::new() });
                return Ok(());
            }
            Ok(n) => pending.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {}
            Err(e) => return Err(format!("websocket read failed: {e}")),
        }
    }
}

struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path: String,
}

fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
    let (https, rest) = if let Some(r) = raw.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = raw.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("unsupported URL scheme: `{raw}`"));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.is_empty() {
        return Err("URL missing host".into());
    }
    let default_port = if https { 443 } else { 80 };
    let (host, port) = if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_string(), parse_port(p)?)
    } else {
        (authority.to_string(), default_port)
    };
    Ok(ParsedUrl { https, host, port, path: path.to_string() })
}

fn execute_http(req: HttpRequest, cancel: &AtomicBool, emit: &impl Fn(NetEvent)) -> Result<(), String> {
    let parsed = parse_url(&req.url)?;
    if parsed.https {
        #[cfg(windows)]
        {
            return execute_winhttp(req, parsed, cancel, emit);
        }
        #[cfg(not(windows))]
        {
            return Err("https:// requires Windows WinHTTP in this build".into());
        }
    }
    execute_plain_http(req, parsed, cancel, emit)
}

fn execute_plain_http(
    req: HttpRequest,
    url: ParsedUrl,
    cancel: &AtomicBool,
    emit: &impl Fn(NetEvent),
) -> Result<(), String> {
    let mut stream = connect_tcp(&url.host, url.port)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let body_bytes = req.body.as_deref().unwrap_or("").as_bytes();
    let host_header = if url.port == 80 { url.host.clone() } else { format!("{}:{}", url.host, url.port) };
    let mut wire = format!("{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n", req.method, url.path, host_header);
    let has_header = |name: &str| req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    wire.push_str(&format_headers(&req.headers));
    if !has_header("user-agent") {
        wire.push_str("User-Agent: Apus/0.1\r\n");
    }
    if !body_bytes.is_empty() && !has_header("content-length") {
        wire.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    wire.push_str("\r\n");

    stream.write_all(wire.as_bytes()).map_err(|e| format!("write headers failed: {e}"))?;
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).map_err(|e| format!("write body failed: {e}"))?;
    }
    stream.flush().map_err(|e| format!("flush request failed: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader.read_line(&mut status_line).map_err(|e| format!("read status failed: {e}"))?;
    let status =
        parse_status(&status_line).ok_or_else(|| format!("malformed HTTP status line: `{}`", status_line.trim()))?;

    let mut headers = Vec::new();
    let mut chunked = false;
    let mut content_len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).map_err(|e| format!("read header failed: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = header_pair(&line) {
            let key = k.to_ascii_lowercase();
            let val = v.to_string();
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if key == "content-length" {
                content_len = val.parse::<usize>().ok();
            }
            headers.push((key, val));
        }
    }

    emit(NetEvent::Head { id: req.id, status, headers });

    if chunked {
        let mut full = Vec::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let mut size_line = String::new();
            let n = reader.read_line(&mut size_line).map_err(|e| format!("read chunk size failed: {e}"))?;
            if n == 0 {
                break;
            }
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16).map_err(|_| format!("invalid chunk size `{hex}`"))?;
            if size == 0 {
                break;
            }
            let mut buf = vec![0u8; size];
            reader.read_exact(&mut buf).map_err(|e| format!("read chunk payload failed: {e}"))?;
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
            if req.stream {
                emit(NetEvent::Chunk { id: req.id, data: lossy(&buf) });
            } else {
                full.extend_from_slice(&buf);
            }
        }
        if !req.stream && !full.is_empty() {
            emit(NetEvent::Chunk { id: req.id, data: lossy(&full) });
        }
    } else if req.stream {
        let mut remaining = content_len;
        let mut buf = [0u8; 4096];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let max_read = remaining.map_or(buf.len(), |r| r.min(buf.len()));
            if max_read == 0 {
                break;
            }
            let n = reader.read(&mut buf[..max_read]).map_err(|e| format!("read body failed: {e}"))?;
            if n == 0 {
                break;
            }
            if let Some(ref mut r) = remaining {
                *r = r.saturating_sub(n);
            }
            emit(NetEvent::Chunk { id: req.id, data: lossy(&buf[..n]) });
        }
    } else {
        let mut body = Vec::new();
        if let Some(len) = content_len {
            body.resize(len, 0);
            reader.read_exact(&mut body).map_err(|e| format!("read body failed: {e}"))?;
        } else {
            reader.read_to_end(&mut body).map_err(|e| format!("read body failed: {e}"))?;
        }
        if !body.is_empty() {
            emit(NetEvent::Chunk { id: req.id, data: lossy(&body) });
        }
    }

    if !cancel.load(Ordering::Relaxed) {
        emit(NetEvent::Done { id: req.id });
    }
    Ok(())
}

#[cfg(windows)]
fn winhttp_module() -> Result<windows_sys::Win32::Foundation::HMODULE, String> {
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

    let dll: Vec<u16> = "winhttp.dll\0".encode_utf16().collect();
    // SAFETY: `dll` is a null-terminated UTF-16 system DLL name loaded lazily on first HTTPS/wss call.
    let module = unsafe { LoadLibraryW(dll.as_ptr()) };
    if module.is_null() {
        return Err("LoadLibraryW(winhttp.dll) failed".into());
    }
    Ok(module)
}

#[cfg(windows)]
macro_rules! winhttp_sym {
    ($module:expr, $name:literal, $ty:ty) => {{
        // SAFETY: `$module` is a live HMODULE from LoadLibraryW and `$name` is null-terminated ASCII.
        let ptr = unsafe {
            windows_sys::Win32::System::LibraryLoader::GetProcAddress($module, concat!($name, "\0").as_ptr())
        };
        let Some(f) = ptr else {
            return Err(format!("missing winhttp symbol `{}`", $name));
        };
        // SAFETY: Each WinHTTP export signature matches Microsoft Learn WinHTTP ABI.
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f) }
    }};
}

#[cfg(windows)]
macro_rules! winhttp_api {
    ($type:ident, $loader:ident, $($field:ident: $name:literal, $ty:ty;)*) => {
        struct $type {
            $($field: $ty,)*
        }

        fn $loader() -> Result<&'static $type, String> {
            use std::sync::OnceLock;

            static API: OnceLock<Result<$type, String>> = OnceLock::new();
            API.get_or_init(|| {
                let module = winhttp_module()?;
                Ok($type {
                    $($field: winhttp_sym!(module, $name, $ty)),*
                })
            })
            .as_ref()
            .map_err(Clone::clone)
        }
    };
}

#[cfg(windows)]
winhttp_api!(
    WinHttpApi,
    load_winhttp,
    open: "WinHttpOpen", unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> *mut core::ffi::c_void;
    connect: "WinHttpConnect", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, u16, u32) -> *mut core::ffi::c_void;
    open_request: "WinHttpOpenRequest", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, *const u16, *const u16, *const u16, *const *const u16, u32) -> *mut core::ffi::c_void;
    send_request: "WinHttpSendRequest", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, u32, *mut core::ffi::c_void, u32, u32, usize) -> i32;
    receive_response: "WinHttpReceiveResponse", unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void) -> i32;
    query_headers: "WinHttpQueryHeaders", unsafe extern "system" fn(*mut core::ffi::c_void, u32, *const u16, *mut core::ffi::c_void, *mut u32, *mut u32) -> i32;
    query_data_available: "WinHttpQueryDataAvailable", unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32;
    read_data: "WinHttpReadData", unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void, u32, *mut u32) -> i32;
    close_handle: "WinHttpCloseHandle", unsafe extern "system" fn(*mut core::ffi::c_void) -> i32;
);

#[cfg(windows)]
winhttp_api!(
    WinHttpWsApi,
    load_winhttp_ws,
    complete_upgrade: "WinHttpWebSocketCompleteUpgrade", unsafe extern "system" fn(*mut core::ffi::c_void, usize) -> *mut core::ffi::c_void;
    send: "WinHttpWebSocketSend", unsafe extern "system" fn(*mut core::ffi::c_void, u32, *const core::ffi::c_void, u32) -> u32;
    receive: "WinHttpWebSocketReceive", unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void, u32, *mut u32, *mut u32) -> u32;
    close: "WinHttpWebSocketClose", unsafe extern "system" fn(*mut core::ffi::c_void, u16, *const core::ffi::c_void, u32) -> u32;
    shutdown: "WinHttpWebSocketShutdown", unsafe extern "system" fn(*mut core::ffi::c_void, u16, *const core::ffi::c_void, u32) -> u32;
    query_close_status: "WinHttpWebSocketQueryCloseStatus", unsafe extern "system" fn(*mut core::ffi::c_void, *mut u16, *mut core::ffi::c_void, u32, *mut u32) -> u32;
    set_timeouts: "WinHttpSetTimeouts", unsafe extern "system" fn(*mut core::ffi::c_void, i32, i32, i32, i32) -> i32;
    set_option: "WinHttpSetOption", unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut core::ffi::c_void, u32) -> i32;
    add_request_headers: "WinHttpAddRequestHeaders", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, u32, u32) -> i32;
);

#[cfg(windows)]
fn execute_winhttp(
    req: HttpRequest,
    url: ParsedUrl,
    cancel: &AtomicBool,
    emit: &impl Fn(NetEvent),
) -> Result<(), String> {
    use std::ptr::{null, null_mut};

    const WINHTTP_QUERY_RAW_HEADERS_CRLF: u32 = 22;

    let api = load_winhttp()?;
    let session_guard = winhttp_session(api)?;
    let conn_guard = winhttp_connect(api, session_guard.handle, &url.host, url.port)?;
    let flags = if url.https { WINHTTP_FLAG_SECURE } else { 0 };
    let req_guard = winhttp_open_request(api, conn_guard.handle, &req.method, &url.path, flags)?;
    let hreq = req_guard.handle;

    let hdr_block = format_headers(&req.headers);
    let hdr_w = (!hdr_block.is_empty()).then(|| wide(&hdr_block));
    let (hdr_ptr, hdr_len) = match &hdr_w {
        Some(w) => (w.as_ptr(), (w.len() - 1) as u32),
        None => (null(), 0),
    };
    let body_bytes = req.body.as_deref().unwrap_or("").as_bytes();
    let (body_ptr, body_len) = if body_bytes.is_empty() {
        (null_mut(), 0)
    } else {
        (body_bytes.as_ptr() as *mut core::ffi::c_void, body_bytes.len() as u32)
    };

    // SAFETY: `hreq` is live; optional header and body pointers remain valid across the synchronous send.
    let sent = unsafe { (api.send_request)(hreq, hdr_ptr, hdr_len, body_ptr, body_len, body_len, 0) };
    if sent == 0 {
        return Err("WinHttpSendRequest failed".into());
    }
    winhttp_receive_response(api, hreq)?;
    let status = winhttp_status(api, hreq);

    let mut raw_len: u32 = 0;
    // SAFETY: Probing required buffer byte length for raw response headers.
    unsafe {
        (api.query_headers)(hreq, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), null_mut(), &mut raw_len, null_mut());
    }
    let mut headers = Vec::new();
    if raw_len >= 2 {
        let mut raw_u16 = vec![0u16; (raw_len as usize) / 2 + 1];
        // SAFETY: `raw_u16` has at least `raw_len` bytes of writable capacity.
        let ok = unsafe {
            (api.query_headers)(
                hreq,
                WINHTTP_QUERY_RAW_HEADERS_CRLF,
                null(),
                raw_u16.as_mut_ptr() as *mut core::ffi::c_void,
                &mut raw_len,
                null_mut(),
            )
        };
        if ok != 0 {
            let text = String::from_utf16_lossy(&raw_u16[..(raw_len as usize) / 2]);
            for line in text.lines().skip(1) {
                if let Some((k, v)) = header_pair(line) {
                    headers.push((k.to_ascii_lowercase(), v.to_string()));
                }
            }
        }
    }

    emit(NetEvent::Head { id: req.id, status, headers });

    let mut full = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut avail: u32 = 0;
        // SAFETY: Querying available response bytes on `hreq`.
        if unsafe { (api.query_data_available)(hreq, &mut avail) } == 0 {
            return Err("WinHttpQueryDataAvailable failed".into());
        }
        if avail == 0 {
            break;
        }
        let mut buf = vec![0u8; avail as usize];
        let mut read: u32 = 0;
        // SAFETY: Reading up to `avail` bytes into `buf`.
        if unsafe { (api.read_data)(hreq, buf.as_mut_ptr() as *mut core::ffi::c_void, avail, &mut read) } == 0 {
            return Err("WinHttpReadData failed".into());
        }
        if read == 0 {
            break;
        }
        buf.truncate(read as usize);
        if req.stream {
            emit(NetEvent::Chunk { id: req.id, data: lossy(&buf) });
        } else {
            full.extend_from_slice(&buf);
        }
    }

    if !req.stream && !full.is_empty() {
        emit(NetEvent::Chunk { id: req.id, data: lossy(&full) });
    }
    if !cancel.load(Ordering::Relaxed) {
        emit(NetEvent::Done { id: req.id });
    }
    Ok(())
}

#[cfg(windows)]
const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
#[cfg(windows)]
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;

#[cfg(windows)]
struct WinHandleGuard {
    handle: *mut core::ffi::c_void,
    close: unsafe extern "system" fn(*mut core::ffi::c_void) -> i32,
}

#[cfg(windows)]
impl Drop for WinHandleGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            // SAFETY: Closing a valid WinHTTP handle owned by this guard.
            unsafe {
                (self.close)(self.handle);
            }
        }
    }
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn winhttp_guard(api: &WinHttpApi, handle: *mut core::ffi::c_void) -> WinHandleGuard {
    WinHandleGuard { handle, close: api.close_handle }
}

#[cfg(windows)]
fn winhttp_session(api: &WinHttpApi) -> Result<WinHandleGuard, String> {
    use std::ptr::null;

    let agent = wide("Apus/0.1");
    // SAFETY: Calling WinHTTP open with null proxy strings under automatic proxy mode.
    let session = unsafe { (api.open)(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) };
    if session.is_null() {
        return Err("WinHttpOpen failed".into());
    }
    Ok(winhttp_guard(api, session))
}

#[cfg(windows)]
fn winhttp_connect(
    api: &WinHttpApi,
    session: *mut core::ffi::c_void,
    host: &str,
    port: u16,
) -> Result<WinHandleGuard, String> {
    let host_w = wide(host);
    // SAFETY: `session` is live and `host_w` is null-terminated UTF-16.
    let conn = unsafe { (api.connect)(session, host_w.as_ptr(), port, 0) };
    if conn.is_null() {
        return Err(format!("WinHttpConnect failed for `{host}`"));
    }
    Ok(winhttp_guard(api, conn))
}

#[cfg(windows)]
fn winhttp_open_request(
    api: &WinHttpApi,
    conn: *mut core::ffi::c_void,
    method: &str,
    path: &str,
    flags: u32,
) -> Result<WinHandleGuard, String> {
    use std::ptr::null;

    let method_w = wide(method);
    let path_w = wide(path);
    // SAFETY: `conn` is live; method and path are null-terminated UTF-16 strings.
    let hreq = unsafe { (api.open_request)(conn, method_w.as_ptr(), path_w.as_ptr(), null(), null(), null(), flags) };
    if hreq.is_null() {
        return Err("WinHttpOpenRequest failed".into());
    }
    Ok(winhttp_guard(api, hreq))
}

#[cfg(windows)]
fn winhttp_receive_response(api: &WinHttpApi, hreq: *mut core::ffi::c_void) -> Result<(), String> {
    // SAFETY: Receiving HTTP response headers on the live request handle.
    if unsafe { (api.receive_response)(hreq, std::ptr::null_mut()) } == 0 {
        return Err("WinHttpReceiveResponse failed".into());
    }
    Ok(())
}

#[cfg(windows)]
fn winhttp_status(api: &WinHttpApi, hreq: *mut core::ffi::c_void) -> u16 {
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    // SAFETY: `hreq` is live and `status`/`status_len` are valid out pointers.
    unsafe {
        (api.query_headers)(
            hreq,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            std::ptr::null(),
            &mut status as *mut u32 as *mut core::ffi::c_void,
            &mut status_len,
            std::ptr::null_mut(),
        );
    }
    status as u16
}

#[cfg(windows)]
fn byte_ptr(bytes: &[u8]) -> (*const core::ffi::c_void, u32) {
    if bytes.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (bytes.as_ptr() as *const core::ffi::c_void, bytes.len() as u32)
    }
}

#[cfg(windows)]
fn ws_reason_bytes(reason: &str) -> &[u8] {
    let bytes = reason.as_bytes();
    &bytes[..bytes.len().min(123)]
}

#[cfg(windows)]
fn winhttp_ws_close(api: &WinHttpWsApi, ws: *mut core::ffi::c_void, code: u16, reason: &str) {
    let (ptr, len) = byte_ptr(ws_reason_bytes(reason));
    // SAFETY: `ws` is live and `ptr`/`len` describe a valid reason buffer for the duration of the call.
    let _ = unsafe { (api.close)(ws, code, ptr, len) };
}

#[cfg(windows)]
fn query_winhttp_ws_close_status(api: &WinHttpWsApi, ws: *mut core::ffi::c_void) -> (u16, String) {
    let mut status: u16 = 1005;
    let mut reason_buf = [0u8; 128];
    let mut consumed: u32 = 0;
    // SAFETY: `ws` is a live WebSocket handle; `reason_buf` has 128 writable bytes and `consumed` is a valid out pointer.
    let rc = unsafe {
        (api.query_close_status)(
            ws,
            &mut status,
            reason_buf.as_mut_ptr() as *mut core::ffi::c_void,
            reason_buf.len() as u32,
            &mut consumed,
        )
    };
    if rc != 0 {
        return (1005, String::new());
    }
    let len = (consumed as usize).min(reason_buf.len());
    (status, lossy(&reason_buf[..len]))
}

#[cfg(windows)]
enum WsReceiveOutcome {
    Closed { code: u16, reason: String },
    Failed(String),
}

#[cfg(windows)]
fn execute_winhttp_ws(
    id: u32,
    url: ParsedWsUrl,
    cancel: &AtomicBool,
    commands: Receiver<WsCommand>,
    sink: &EventSink,
) -> Result<(), String> {
    use std::ptr::{null, null_mut};

    const WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET: u32 = 114;
    const WINHTTP_ADDREQ_FLAG_ADD: u32 = 0x2000_0000;
    const WINHTTP_ADDREQ_FLAG_REPLACE: u32 = 0x8000_0000;
    const WINHTTP_WEB_SOCKET_UTF8_MESSAGE: u32 = 2;
    const WINHTTP_WEB_SOCKET_UTF8_FRAGMENT: u32 = 3;
    const WINHTTP_WEB_SOCKET_CLOSE: u32 = 4;

    let http = load_winhttp()?;
    let ws_api = load_winhttp_ws()?;
    let session_guard = winhttp_session(http)?;
    let session = session_guard.handle;
    // SAFETY: `session` is a live WinHTTP session handle; timeouts are non-negative milliseconds.
    let _ = unsafe { (ws_api.set_timeouts)(session, 15_000, 15_000, 15_000, 20_000) };
    let conn_guard = winhttp_connect(http, session, &url.host, url.port)?;
    let req_guard = winhttp_open_request(http, conn_guard.handle, "GET", &url.path, WINHTTP_FLAG_SECURE)?;
    let hreq = req_guard.handle;
    // SAFETY: `hreq` is a live request handle and the option payload is null with length 0.
    if unsafe { (ws_api.set_option)(hreq, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, null_mut(), 0) } == 0 {
        return Err("WinHttpSetOption(UPGRADE_TO_WEB_SOCKET) failed".into());
    }

    let key = base64_encode(&random_bytes::<16>());
    let header_block = format!(
        "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n"
    );
    let header_w = wide(&header_block);
    // SAFETY: `hreq` is live; `header_w` is a null-terminated UTF-16 header block and length -1 selects null-terminated mode.
    if unsafe {
        (ws_api.add_request_headers)(
            hreq,
            header_w.as_ptr(),
            u32::MAX,
            WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
        )
    } == 0
    {
        return Err("WinHttpAddRequestHeaders failed".into());
    }
    // SAFETY: `hreq` is live with null headers/body pointers and zero lengths for a GET request.
    if unsafe { (http.send_request)(hreq, null(), 0, null_mut(), 0, 0, 0) } == 0 {
        return Err("WinHttpSendRequest failed".into());
    }
    winhttp_receive_response(http, hreq)?;
    let status = winhttp_status(http, hreq);
    if status != 101 {
        return Err(format!("WebSocket handshake rejected with HTTP status {status}"));
    }

    // SAFETY: `hreq` is a live request handle whose response status was verified as 101.
    let hws = unsafe { (ws_api.complete_upgrade)(hreq, 0) };
    if hws.is_null() {
        return Err("WinHttpWebSocketCompleteUpgrade failed".into());
    }
    let _ws_guard = winhttp_guard(http, hws);
    sink.emit(NetEvent::WsOpen { id });

    let hws_addr = hws as usize;
    let (outcome_tx, outcome_rx) = std::sync::mpsc::channel::<WsReceiveOutcome>();
    let recv_sink = sink.clone();
    let receiver = thread::spawn(move || {
        let hws = hws_addr as *mut core::ffi::c_void;
        let mut fragment = Vec::new();
        let mut fragment_active = false;
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let mut read: u32 = 0;
            let mut buf_type: u32 = 0;
            // SAFETY: `hws` remains a live WebSocket handle until the coordinator joins this thread; `buf` is writable for `buf.len()` bytes.
            let rc = unsafe {
                (ws_api.receive)(
                    hws,
                    buf.as_mut_ptr() as *mut core::ffi::c_void,
                    buf.len() as u32,
                    &mut read,
                    &mut buf_type,
                )
            };
            if rc != 0 {
                let _ = outcome_tx.send(WsReceiveOutcome::Failed(format!("WinHttpWebSocketReceive failed: {rc}")));
                return;
            }
            let data = &buf[..(read as usize).min(buf.len())];
            match buf_type {
                WINHTTP_WEB_SOCKET_UTF8_FRAGMENT => {
                    if fragment.len() + data.len() > WS_MAX_FRAME_BYTES {
                        let _ = outcome_tx
                            .send(WsReceiveOutcome::Failed("fragmented websocket message exceeds maximum size".into()));
                        return;
                    }
                    fragment.extend_from_slice(data);
                    fragment_active = true;
                }
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE => {
                    if fragment_active && !fragment.is_empty() {
                        if fragment.len() + data.len() > WS_MAX_FRAME_BYTES {
                            let _ = outcome_tx.send(WsReceiveOutcome::Failed(
                                "fragmented websocket message exceeds maximum size".into(),
                            ));
                            return;
                        }
                        fragment.extend_from_slice(data);
                        let text = lossy(&fragment);
                        fragment.clear();
                        fragment_active = false;
                        recv_sink.emit(NetEvent::WsText { id, data: text });
                    } else {
                        fragment_active = false;
                        recv_sink.emit(NetEvent::WsText { id, data: lossy(data) });
                    }
                }
                WINHTTP_WEB_SOCKET_CLOSE => {
                    let (code, reason) = query_winhttp_ws_close_status(ws_api, hws);
                    winhttp_ws_close(ws_api, hws, code, &reason);
                    let _ = outcome_tx.send(WsReceiveOutcome::Closed { code, reason });
                    return;
                }
                _ => {
                    fragment.clear();
                    fragment_active = false;
                }
            }
        }
    });

    let abort_receiver = |hws: *mut core::ffi::c_void, receiver: thread::JoinHandle<()>| {
        winhttp_ws_close(ws_api, hws, 1000, "");
        let _ = receiver.join();
    };

    let mut close = CloseState::new();

    loop {
        match outcome_rx.try_recv() {
            Ok(WsReceiveOutcome::Closed { code, reason }) => {
                let (code, reason) = close.resolve(code, reason);
                let _ = receiver.join();
                sink.emit(NetEvent::WsClose { id, code, reason });
                return Ok(());
            }
            Ok(WsReceiveOutcome::Failed(message)) => {
                let _ = receiver.join();
                if close.is_sent() {
                    let (code, reason) = close.take_or(1006);
                    sink.emit(NetEvent::WsClose { id, code, reason });
                    return Ok(());
                }
                return Err(message);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                let _ = receiver.join();
                let (code, reason) = close.take_or(1006);
                sink.emit(NetEvent::WsClose { id, code, reason });
                return Ok(());
            }
        }
        if cancel.load(Ordering::Relaxed) {
            abort_receiver(hws, receiver);
            sink.emit(NetEvent::WsClose { id, code: 1000, reason: String::new() });
            return Ok(());
        }
        match commands.recv_timeout(Duration::from_millis(20)) {
            Ok(WsCommand::Text(text)) => {
                if !close.is_sent() {
                    let (ptr, len) = byte_ptr(text.as_bytes());
                    // SAFETY: `hws` is live and `ptr`/len describe a valid UTF-8 buffer for the duration of the call.
                    let rc = unsafe { (ws_api.send)(hws, WINHTTP_WEB_SOCKET_UTF8_MESSAGE, ptr, len) };
                    if rc != 0 {
                        abort_receiver(hws, receiver);
                        return Err(format!("WinHttpWebSocketSend failed: {rc}"));
                    }
                }
            }
            Ok(WsCommand::Close { code, reason }) => {
                if !close.is_sent() {
                    let (ptr, len) = byte_ptr(ws_reason_bytes(&reason));
                    // SAFETY: `hws` is live and `ptr`/len describe the reason bytes for the duration of the call.
                    let rc = unsafe { (ws_api.shutdown)(hws, code, ptr, len) };
                    if rc != 0 {
                        abort_receiver(hws, receiver);
                        return Err(format!("WinHttpWebSocketShutdown failed: {rc}"));
                    }
                    close.begin(code, reason);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                abort_receiver(hws, receiver);
                return Ok(());
            }
        }
        if close.expired() {
            let (code, reason) = close.take_or(1000);
            winhttp_ws_close(ws_api, hws, code, &reason);
            let _ = receiver.join();
            sink.emit(NetEvent::WsClose { id, code, reason });
            return Ok(());
        }
    }
}
