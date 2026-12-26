use super::{eval_err, set_fn, JsError, NetworkWake};
use rquickjs::{Array, Ctx, Object};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::thread;

#[cfg(test)]
const WS_MASK_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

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

#[derive(Clone)]
struct EventSink {
    tx: Sender<NetEvent>,
    wake: NetworkWake,
}

impl EventSink {
    fn emit(&self, ev: NetEvent) {
        if self.tx.send(ev).is_ok() {
            self.wake.notify();
        }
    }
}

fn spawn_worker(
    id: u32,
    cancel: Arc<AtomicBool>,
    tx: Sender<NetEvent>,
    wake: NetworkWake,
    work: impl FnOnce(&AtomicBool, &EventSink) -> Result<(), String> + Send + 'static,
    on_error: fn(u32, String) -> NetEvent,
) {
    thread::spawn(move || {
        let sink = EventSink { tx, wake };
        if let Err(message) = work(&cancel, &sink) {
            if !cancel.load(Ordering::Relaxed) {
                sink.emit(on_error(id, message));
            }
        }
    });
}

fn spawn_http(req: HttpRequest, cancel: Arc<AtomicBool>, tx: Sender<NetEvent>, wake: NetworkWake) {
    spawn_worker(
        req.id,
        cancel,
        tx,
        wake,
        move |cancel, sink| execute_http(&req, cancel, sink),
        |id, message| NetEvent::Error { id, message },
    );
}

fn spawn_ws(
    req: WsRequest,
    cancel: Arc<AtomicBool>,
    commands: Receiver<WsCommand>,
    tx: Sender<NetEvent>,
    wake: NetworkWake,
) {
    spawn_worker(
        req.id,
        cancel,
        tx,
        wake,
        move |cancel, sink| execute_ws(&req, cancel, commands, sink),
        |id, message| NetEvent::WsError { id, message },
    );
}

#[cfg(test)]
fn sha1(input: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut msg = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    let total = (msg.len() + 8).div_ceil(64) * 64;
    msg.resize(total, 0);
    let tail = total - 8;
    msg[tail..].copy_from_slice(&bits.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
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
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            (e, d, c, b, a) = (d, c, b.rotate_left(30), a, t);
        }
        for (slot, v) in h.iter_mut().zip([a, b, c, d, e]) {
            *slot = slot.wrapping_add(v);
        }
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
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if c.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if c.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn ws_key() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut bytes = [0u8; 16];
    let mut filled = 0;
    while filled < bytes.len() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u128(nanos);
        for b in hasher.finish().to_le_bytes() {
            if filled < bytes.len() {
                bytes[filled] = b;
                filled += 1;
            }
        }
    }
    base64_encode(&bytes)
}

#[cfg(test)]
pub(crate) fn ws_accept(key: &str) -> String {
    base64_encode(&sha1(format!("{key}{WS_MASK_GUID}").as_bytes()))
}

mod win {
    use super::*;
    use core::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Networking::WinHttp::*;

    const WS_MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

    fn lossy(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }

    fn header_pair(line: &str) -> Option<(&str, &str)> {
        let (name, value) = line.split_once(':')?;
        Some((name.trim(), value.trim()))
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Scheme {
        Http,
        Https,
        Ws,
        Wss,
    }

    impl Scheme {
        fn parse(raw: &str) -> Option<(Self, &str)> {
            [("https://", Self::Https), ("http://", Self::Http), ("wss://", Self::Wss), ("ws://", Self::Ws)]
                .into_iter()
                .find_map(|(p, s)| raw.strip_prefix(p).map(|rest| (s, rest)))
        }

        fn secure(self) -> bool {
            matches!(self, Self::Https | Self::Wss)
        }

        fn default_port(self) -> u16 {
            if self.secure() {
                443
            } else {
                80
            }
        }
    }

    struct Url {
        scheme: Scheme,
        host: String,
        port: u16,
        path: String,
    }

    impl Url {
        fn parse(raw: &str, ws: bool) -> Result<Self, String> {
            let Some((scheme, rest)) = Scheme::parse(raw).filter(|(s, _)| matches!(s, Scheme::Ws | Scheme::Wss) == ws)
            else {
                return Err(format!("unsupported {} scheme: `{raw}`", if ws { "WebSocket URL" } else { "URL" }));
            };
            let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
            let (authority, tail) = (&rest[..end], rest[end..].split('#').next().unwrap_or(""));
            let path = match tail {
                "" => "/".into(),
                t if t.starts_with('?') => format!("/{t}"),
                t => t.into(),
            };
            let port = |p: &str| p.parse::<u16>().map_err(|_| format!("invalid port `{p}`"));
            let (host, port) = if let Some(r) = authority.strip_prefix('[') {
                let close = r.find(']').ok_or("invalid IPv6 host in URL")?;
                let rest = &r[close + 1..];
                let p = match rest {
                    "" => scheme.default_port(),
                    _ => port(rest.strip_prefix(':').ok_or_else(|| format!("invalid URL authority `{authority}`"))?)?,
                };
                (r[..close].to_string(), p)
            } else if let Some((h, p)) = authority.rsplit_once(':') {
                (h.to_string(), port(p)?)
            } else {
                (authority.to_string(), scheme.default_port())
            };
            if host.is_empty() {
                return Err("URL missing host".into());
            }
            Ok(Self { scheme, host, port, path })
        }
    }

    struct Handles {
        session: *mut c_void,
        conn: *mut c_void,
        req: *mut c_void,
    }

    impl Drop for Handles {
        fn drop(&mut self) {
            for h in [self.req, self.conn, self.session] {
                if !h.is_null() {
                    // SAFETY: each handle was returned by WinHTTP to this connection and is closed once here.
                    unsafe { WinHttpCloseHandle(h) };
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn non_null(ptr: *mut c_void, what: &str) -> Result<*mut c_void, String> {
        if ptr.is_null() {
            Err(format!("{what} failed"))
        } else {
            Ok(ptr)
        }
    }

    impl Handles {
        fn open(method: &str, url: &Url, ws: bool) -> Result<Self, String> {
            let agent = wide("Apus/0.1");
            // SAFETY: `agent` is null-terminated UTF-16; proxy strings are null under automatic proxy mode.
            let session = non_null(
                unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) },
                "WinHttpOpen",
            )?;
            let host = wide(&url.host);
            // SAFETY: `session` is live and `host` is null-terminated UTF-16.
            let conn = unsafe { WinHttpConnect(session, host.as_ptr(), url.port, 0) };
            let conn = match non_null(conn, &format!("WinHttpConnect for `{}`", url.host)) {
                Ok(c) => c,
                Err(e) => {
                    // SAFETY: `session` is owned by this function and not used afterwards.
                    unsafe { WinHttpCloseHandle(session) };
                    return Err(e);
                }
            };
            let (method_w, path_w) = (wide(method), wide(&url.path));
            let flags = if url.scheme.secure() { WINHTTP_FLAG_SECURE } else { 0 };
            // SAFETY: `conn` is live; method/path are null-terminated UTF-16 and null extras are permitted.
            let req =
                unsafe { WinHttpOpenRequest(conn, method_w.as_ptr(), path_w.as_ptr(), null(), null(), null(), flags) };
            let handles = Self { session, conn, req };
            if req.is_null() {
                return Err("WinHttpOpenRequest failed".into());
            }
            if ws {
                // SAFETY: `req` is live and the upgrade option takes a null payload of length 0.
                if unsafe { WinHttpSetOption(req, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, null(), 0) } == 0 {
                    return Err("WinHttpSetOption(UPGRADE_TO_WEB_SOCKET) failed".into());
                }
                // SAFETY: `session` is live and timeouts are non-negative milliseconds.
                let _ = unsafe { WinHttpSetTimeouts(session, 15_000, 15_000, 15_000, 20_000) };
            }
            Ok(handles)
        }

        fn send(&self, headers: &str, body: &[u8]) -> Result<(), String> {
            let body_ptr = if body.is_empty() { null() } else { body.as_ptr().cast() };
            let headers_w = wide(headers);
            let (hdr_ptr, hdr_len) =
                if headers.is_empty() { (null(), 0) } else { (headers_w.as_ptr(), (headers_w.len() - 1) as u32) };
            // SAFETY: `self.req` is live; header/body buffers outlive this synchronous send.
            let sent = unsafe {
                WinHttpSendRequest(self.req, hdr_ptr, hdr_len, body_ptr, body.len() as u32, body.len() as u32, 0)
            };
            if sent == 0 {
                return Err("WinHttpSendRequest failed".into());
            }
            // SAFETY: `self.req` is live and has been sent.
            if unsafe { WinHttpReceiveResponse(self.req, null_mut()) } == 0 {
                return Err("WinHttpReceiveResponse failed".into());
            }
            Ok(())
        }

        fn status(&self) -> u16 {
            let (mut status, mut len) = (0u32, 4u32);
            // SAFETY: `self.req` is live and `status`/`len` are valid out pointers.
            unsafe {
                WinHttpQueryHeaders(
                    self.req,
                    WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                    null(),
                    (&mut status as *mut u32).cast(),
                    &mut len,
                    null_mut(),
                );
            }
            status as u16
        }

        fn response_headers(&self) -> Vec<(String, String)> {
            let query = |buf: *mut c_void, len: &mut u32| {
                // SAFETY: `self.req` is live; `buf` is either null (size probe) or has `*len` writable bytes.
                unsafe { WinHttpQueryHeaders(self.req, WINHTTP_QUERY_RAW_HEADERS_CRLF, null(), buf, len, null_mut()) }
            };
            let mut len: u32 = 0;
            query(null_mut(), &mut len);
            if len < 2 {
                return Vec::new();
            }
            let mut raw = vec![0u16; len as usize / 2 + 1];
            if query(raw.as_mut_ptr().cast(), &mut len) == 0 {
                return Vec::new();
            }
            String::from_utf16_lossy(&raw[..len as usize / 2])
                .lines()
                .skip(1)
                .filter_map(header_pair)
                .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
                .collect()
        }

        fn read_chunk(&self) -> Result<Option<Vec<u8>>, String> {
            let mut avail: u32 = 0;
            // SAFETY: Querying available response bytes on the live request handle.
            if unsafe { WinHttpQueryDataAvailable(self.req, &mut avail) } == 0 {
                return Err("WinHttpQueryDataAvailable failed".into());
            }
            if avail == 0 {
                return Ok(None);
            }
            let mut buf = vec![0u8; avail as usize];
            let mut read: u32 = 0;
            // SAFETY: Reading up to `avail` bytes into `buf`, which has that length.
            if unsafe { WinHttpReadData(self.req, buf.as_mut_ptr().cast(), avail, &mut read) } == 0 {
                return Err("WinHttpReadData failed".into());
            }
            buf.truncate(read as usize);
            Ok((read > 0).then_some(buf))
        }
    }

    fn execute_http(req: &HttpRequest, url: &Url, cancel: &AtomicBool, sink: &EventSink) -> Result<(), String> {
        let conn = Handles::open(&req.method, url, false)?;
        let headers: String = req.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect();
        conn.send(&headers, req.body.as_deref().unwrap_or("").as_bytes())?;
        sink.emit(NetEvent::Head { id: req.id, status: conn.status(), headers: conn.response_headers() });
        let mut full = Vec::new();
        while let Some(chunk) = conn.read_chunk()? {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            if req.stream {
                sink.emit(NetEvent::Chunk { id: req.id, data: lossy(&chunk) });
            } else {
                full.extend_from_slice(&chunk);
            }
        }
        if !req.stream && !full.is_empty() {
            sink.emit(NetEvent::Chunk { id: req.id, data: lossy(&full) });
        }
        if !cancel.load(Ordering::Relaxed) {
            sink.emit(NetEvent::Done { id: req.id });
        }
        Ok(())
    }

    #[derive(Default)]
    struct CloseState(Option<((u16, String), Instant)>);

    impl CloseState {
        fn is_sent(&self) -> bool {
            self.0.is_some()
        }

        fn begin(&mut self, code: u16, reason: String) {
            self.0 = Some(((code, reason), Instant::now() + Duration::from_secs(2)));
        }

        fn expired(&self) -> bool {
            self.0.as_ref().is_some_and(|(_, deadline)| Instant::now() >= *deadline)
        }

        fn resolve(&mut self, code: u16, reason: String) -> (u16, String) {
            match self.0.take() {
                Some((reply, _)) if code == 1005 => reply,
                _ => (code, reason),
            }
        }

        fn take_or(&mut self, fallback: u16) -> (u16, String) {
            self.0.take().map_or((fallback, String::new()), |(reply, _)| reply)
        }
    }

    fn reason_bytes(reason: &str) -> &[u8] {
        let mut end = reason.len().min(123);
        while end > 0 && !reason.is_char_boundary(end) {
            end -= 1;
        }
        &reason.as_bytes()[..end]
    }

    fn ws_close(hws: *mut c_void, code: u16, reason: &str) {
        let r = reason_bytes(reason);
        let (ptr, len) = if r.is_empty() { (null(), 0) } else { (r.as_ptr().cast(), r.len() as u32) };
        // SAFETY: `hws` is live and `ptr`/`len` describe a valid reason buffer for the call.
        unsafe { WinHttpWebSocketClose(hws, code, ptr, len) };
    }

    fn query_close_status(hws: *mut c_void) -> (u16, String) {
        let (mut status, mut consumed) = (1005u16, 0u32);
        let mut reason = [0u8; 128];
        // SAFETY: `hws` is live, `reason` has 128 writable bytes and `consumed` is a valid out pointer.
        let rc = unsafe {
            WinHttpWebSocketQueryCloseStatus(hws, &mut status, reason.as_mut_ptr().cast(), 128, &mut consumed)
        };
        if rc != 0 {
            return (1005, String::new());
        }
        (status, lossy(&reason[..(consumed as usize).min(128)]))
    }

    enum Outcome {
        Closed { code: u16, reason: String },
        Failed(String),
    }

    fn spawn_receiver(hws: usize, id: u32, sink: EventSink) -> (Receiver<Outcome>, thread::JoinHandle<()>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let handle = thread::spawn(move || {
            let hws = hws as *mut c_void;
            let (mut fragment, mut active) = (Vec::new(), false);
            let mut buf = vec![0u8; 16 * 1024];
            let fail = |tx: &Sender<Outcome>, msg: String| {
                let _ = tx.send(Outcome::Failed(msg));
            };
            let append = |fragment: &mut Vec<u8>, data: &[u8]| -> Result<(), String> {
                if fragment.len() + data.len() > WS_MAX_FRAME_BYTES {
                    return Err("fragmented websocket message exceeds maximum size".into());
                }
                fragment.extend_from_slice(data);
                Ok(())
            };
            loop {
                let (mut read, mut kind) = (0u32, 0);
                // SAFETY: `hws` lives until the coordinator joins this thread; `buf` is writable for its length.
                let rc = unsafe {
                    WinHttpWebSocketReceive(hws, buf.as_mut_ptr().cast(), buf.len() as u32, &mut read, &mut kind)
                };
                if rc != 0 {
                    fail(&tx, format!("WinHttpWebSocketReceive failed: {rc}"));
                    return;
                }
                let data = &buf[..(read as usize).min(buf.len())];
                match kind {
                    WINHTTP_WEB_SOCKET_UTF8_FRAGMENT_BUFFER_TYPE => {
                        active = true;
                        if let Err(e) = append(&mut fragment, data) {
                            fail(&tx, e);
                            return;
                        }
                    }
                    WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE => {
                        let text = if active {
                            active = false;
                            if let Err(e) = append(&mut fragment, data) {
                                fail(&tx, e);
                                return;
                            }
                            let text = lossy(&fragment);
                            fragment.clear();
                            text
                        } else {
                            lossy(data)
                        };
                        sink.emit(NetEvent::WsText { id, data: text });
                    }
                    WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE => {
                        let (code, reason) = query_close_status(hws);
                        ws_close(hws, code, &reason);
                        let _ = tx.send(Outcome::Closed { code, reason });
                        return;
                    }
                    _ => {
                        fragment.clear();
                        active = false;
                    }
                }
            }
        });
        (rx, handle)
    }

    fn execute_ws(
        req: &WsRequest,
        url: &Url,
        cancel: &AtomicBool,
        commands: Receiver<WsCommand>,
        sink: &EventSink,
    ) -> Result<(), String> {
        let conn = Handles::open("GET", url, true)?;
        let headers = wide(&format!(
            "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n",
            ws_key()
        ));
        // SAFETY: `conn.req` is live; `headers` is null-terminated UTF-16 and u32::MAX selects null-terminated mode.
        let added = unsafe {
            WinHttpAddRequestHeaders(
                conn.req,
                headers.as_ptr(),
                u32::MAX,
                WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
            )
        };
        if added == 0 {
            return Err("WinHttpAddRequestHeaders failed".into());
        }
        conn.send("", &[])?;
        let status = conn.status();
        if status != 101 {
            return Err(format!("WebSocket handshake rejected with HTTP status {status}"));
        }
        // SAFETY: `conn.req` is live and its response status was verified as 101.
        let hws = non_null(unsafe { WinHttpWebSocketCompleteUpgrade(conn.req, 0) }, "WinHttpWebSocketCompleteUpgrade")?;
        struct WsHandle(*mut c_void);
        impl Drop for WsHandle {
            fn drop(&mut self) {
                // SAFETY: the upgraded WebSocket handle is owned solely by this guard.
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
        let ws = WsHandle(hws);
        let id = req.id;
        sink.emit(NetEvent::WsOpen { id });
        let (outcomes, receiver) = spawn_receiver(hws as usize, id, sink.clone());
        let abort = |receiver: thread::JoinHandle<()>| {
            ws_close(ws.0, 1000, "");
            let _ = receiver.join();
        };
        let mut close = CloseState::default();
        loop {
            let failed = match outcomes.try_recv() {
                Ok(Outcome::Closed { code, reason }) => {
                    let (code, reason) = close.resolve(code, reason);
                    let _ = receiver.join();
                    sink.emit(NetEvent::WsClose { id, code, reason });
                    return Ok(());
                }
                Ok(Outcome::Failed(message)) => Some(message),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(String::new()),
            };
            if let Some(message) = failed {
                let _ = receiver.join();
                if !message.is_empty() && !close.is_sent() {
                    return Err(message);
                }
                let (code, reason) = close.take_or(1006);
                sink.emit(NetEvent::WsClose { id, code, reason });
                return Ok(());
            }
            if cancel.load(Ordering::Relaxed) {
                abort(receiver);
                sink.emit(NetEvent::WsClose { id, code: 1000, reason: String::new() });
                return Ok(());
            }
            match commands.recv_timeout(Duration::from_millis(20)) {
                Ok(WsCommand::Text(text)) if !close.is_sent() => {
                    // SAFETY: `ws.0` is live and `text` stays valid across the synchronous send.
                    let rc = unsafe {
                        WinHttpWebSocketSend(
                            ws.0,
                            WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
                            text.as_ptr().cast(),
                            text.len() as u32,
                        )
                    };
                    if rc != 0 {
                        abort(receiver);
                        return Err(format!("WinHttpWebSocketSend failed: {rc}"));
                    }
                }
                Ok(WsCommand::Close { code, reason }) if !close.is_sent() => {
                    let r = reason_bytes(&reason);
                    let (ptr, len) = if r.is_empty() { (null(), 0) } else { (r.as_ptr().cast(), r.len() as u32) };
                    // SAFETY: `ws.0` is live and `ptr`/`len` describe the reason bytes for the call.
                    let rc = unsafe { WinHttpWebSocketShutdown(ws.0, code, ptr, len) };
                    if rc != 0 {
                        abort(receiver);
                        return Err(format!("WinHttpWebSocketShutdown failed: {rc}"));
                    }
                    close.begin(code, reason);
                }
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    abort(receiver);
                    return Ok(());
                }
            }
            if close.expired() {
                let (code, reason) = close.take_or(1000);
                ws_close(ws.0, code, &reason);
                let _ = receiver.join();
                sink.emit(NetEvent::WsClose { id, code, reason });
                return Ok(());
            }
        }
    }

    pub(super) fn http(req: &HttpRequest, cancel: &AtomicBool, sink: &EventSink) -> Result<(), String> {
        execute_http(req, &Url::parse(&req.url, false)?, cancel, sink)
    }

    pub(super) fn ws(
        req: &WsRequest,
        cancel: &AtomicBool,
        commands: Receiver<WsCommand>,
        sink: &EventSink,
    ) -> Result<(), String> {
        execute_ws(req, &Url::parse(&req.url, true)?, cancel, commands, sink)
    }
}

use win::{http as execute_http, ws as execute_ws};

struct WsConn {
    cancel: Arc<AtomicBool>,
    commands: Sender<WsCommand>,
}

pub(super) struct NetBridge {
    pub(super) tx: Sender<NetEvent>,
    rx: Receiver<NetEvent>,
    cancels: HashMap<u32, Arc<AtomicBool>>,
    ws: HashMap<u32, WsConn>,
    pub(super) wake: NetworkWake,
}

impl Default for NetBridge {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, cancels: HashMap::new(), ws: HashMap::new(), wake: NetworkWake::default() }
    }
}

impl NetBridge {
    pub(super) fn cancel_all(&mut self) {
        for (_, flag) in self.cancels.drain() {
            flag.store(true, Ordering::Relaxed);
        }
        for (_, connection) in self.ws.drain() {
            connection.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for NetBridge {
    fn drop(&mut self) {
        self.cancel_all();
    }
}

impl NetBridge {
    pub(super) fn pending(&self) -> bool {
        !self.cancels.is_empty() || !self.ws.is_empty()
    }
    pub(super) fn events(&mut self) -> Vec<NetEvent> {
        let mut net_events = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            match &ev {
                NetEvent::Done { id } | NetEvent::Error { id, .. } => {
                    self.cancels.remove(id);
                }
                NetEvent::WsClose { id, .. } | NetEvent::WsError { id, .. } => {
                    self.ws.remove(id);
                }
                _ => {}
            }
            net_events.push(ev);
        }
        net_events
    }
}

pub(super) fn register<'js>(
    ctx: &Ctx<'js>,
    globals: &Object<'js>,
    net: Rc<RefCell<NetBridge>>,
) -> rquickjs::Result<()> {
    let net_http_abort = Rc::clone(&net);
    let net_ws_start = Rc::clone(&net);
    let net_start = Rc::clone(&net);
    set_fn(ctx, globals, "__apus_http_start", move |opts: Object<'_>| {
        let id: u32 = opts.get("id").unwrap_or(0);
        let method: String = opts.get("method").unwrap_or_else(|_| "GET".into());
        let url: String = opts.get("url").unwrap_or_default();
        let body: Option<String> = opts.get("body").ok();
        let stream: bool = opts.get("stream").unwrap_or(false);
        let mut headers = Vec::new();
        if let Ok(hdr_arr) = opts.get::<_, Array<'_>>("headers") {
            for pair in hdr_arr.iter::<Array<'_>>().flatten() {
                if let (Ok(k), Ok(v)) = (pair.get::<String>(0), pair.get::<String>(1)) {
                    headers.push((k, v));
                }
            }
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, wake) = {
            let mut nb = net_start.borrow_mut();
            nb.cancels.insert(id, Arc::clone(&cancel));
            (nb.tx.clone(), nb.wake.clone())
        };
        spawn_http(HttpRequest { id, method, url, headers, body, stream }, cancel, tx, wake);
    })?;

    set_fn(ctx, globals, "__apus_http_abort", move |id: u32| {
        if let Some(flag) = net_http_abort.borrow_mut().cancels.remove(&id) {
            flag.store(true, Ordering::Relaxed);
        }
    })?;

    set_fn(ctx, globals, "__apus_ws_start", move |opts: Object<'_>| {
        let id: u32 = opts.get("id").unwrap_or(0);
        let url: String = opts.get("url").unwrap_or_default();
        let cancel = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (tx, wake) = {
            let mut nb = net_ws_start.borrow_mut();
            if let Some(old) = nb.ws.insert(id, WsConn { cancel: Arc::clone(&cancel), commands: cmd_tx }) {
                old.cancel.store(true, Ordering::Relaxed);
            }
            (nb.tx.clone(), nb.wake.clone())
        };
        spawn_ws(WsRequest { id, url }, cancel, cmd_rx, tx, wake);
    })?;

    let net_ws_send = Rc::clone(&net);
    set_fn(ctx, globals, "__apus_ws_send", move |id: u32, text: String| {
        if let Some(conn) = net_ws_send.borrow().ws.get(&id) {
            let _ = conn.commands.send(WsCommand::Text(text));
        }
    })?;

    set_fn(ctx, globals, "__apus_ws_close", move |id: u32, code: Option<u16>, reason: Option<String>| {
        if let Some(conn) = net.borrow().ws.get(&id) {
            let _ =
                conn.commands.send(WsCommand::Close { code: code.unwrap_or(1000), reason: reason.unwrap_or_default() });
        }
    })?;
    Ok(())
}
pub(super) fn net_event_object<'js>(ctx: &Ctx<'js>, ev: NetEvent) -> Result<(Object<'js>, bool), JsError> {
    fn put<'js, T: rquickjs::IntoJs<'js>>(ctx: &Ctx<'js>, obj: &Object<'js>, key: &str, value: T) {
        let _ = obj.set(key, value.into_js(ctx).ok());
    }
    let obj = Object::new(ctx.clone()).map_err(eval_err)?;
    let is_ws = match ev {
        NetEvent::Head { id, status, headers } => {
            let hdrs = Object::new(ctx.clone()).map_err(eval_err)?;
            for (k, v) in headers {
                let _ = hdrs.set(k, v);
            }
            put(ctx, &obj, "type", "head");
            put(ctx, &obj, "id", id);
            put(ctx, &obj, "status", status);
            let _ = obj.set("headers", hdrs);
            false
        }
        NetEvent::Chunk { id, data } => {
            put(ctx, &obj, "type", "chunk");
            put(ctx, &obj, "id", id);
            put(ctx, &obj, "data", data);
            false
        }
        NetEvent::Done { id } => {
            put(ctx, &obj, "type", "done");
            put(ctx, &obj, "id", id);
            false
        }
        NetEvent::Error { id, message } => {
            put(ctx, &obj, "type", "error");
            put(ctx, &obj, "id", id);
            put(ctx, &obj, "message", message);
            false
        }
        NetEvent::WsOpen { id } => {
            put(ctx, &obj, "type", "open");
            put(ctx, &obj, "id", id);
            true
        }
        NetEvent::WsText { id, data } => {
            put(ctx, &obj, "type", "message");
            put(ctx, &obj, "id", id);
            put(ctx, &obj, "data", data);
            true
        }
        NetEvent::WsClose { id, code, reason } => {
            put(ctx, &obj, "type", "close");
            put(ctx, &obj, "id", id);
            put(ctx, &obj, "code", code);
            put(ctx, &obj, "reason", reason);
            true
        }
        NetEvent::WsError { id, message } => {
            put(ctx, &obj, "type", "error");
            put(ctx, &obj, "id", id);
            put(ctx, &obj, "message", message);
            true
        }
    };
    Ok((obj, is_ws))
}
