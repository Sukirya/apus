use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct HttpRequest {
    pub id: u32,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub stream: bool,
}

#[derive(Debug)]
pub enum NetEvent {
    Head {
        id: u32,
        status: u16,
        headers: Vec<(String, String)>,
    },
    Chunk {
        id: u32,
        data: String,
    },
    Done {
        id: u32,
    },
    Error {
        id: u32,
        message: String,
    },
}

pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

pub fn spawn_http(
    req: HttpRequest,
    cancel: Arc<AtomicBool>,
    tx: Sender<NetEvent>,
    wake: Option<WakeFn>,
) {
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
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("invalid port `{p}`"))?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), default_port)
    };
    Ok(ParsedUrl {
        https,
        host,
        port,
        path: path.to_string(),
    })
}

fn execute_http(
    req: HttpRequest,
    cancel: &AtomicBool,
    emit: &impl Fn(NetEvent),
) -> Result<(), String> {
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
    let addr = (url.host.as_str(), url.port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed: {e}"))?
        .next()
        .ok_or_else(|| "DNS returned no addresses".to_string())?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(15))
        .map_err(|e| format!("connect failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let body_bytes = req.body.as_deref().unwrap_or("").as_bytes();
    let mut wire = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n",
        req.method,
        url.path,
        if url.port == 80 {
            url.host.clone()
        } else {
            format!("{}:{}", url.host, url.port)
        }
    );
    let mut has_ua = false;
    let mut has_cl = false;
    for (k, v) in &req.headers {
        let lower = k.to_ascii_lowercase();
        if lower == "user-agent" {
            has_ua = true;
        }
        if lower == "content-length" {
            has_cl = true;
        }
        wire.push_str(k);
        wire.push_str(": ");
        wire.push_str(v);
        wire.push_str("\r\n");
    }
    if !has_ua {
        wire.push_str("User-Agent: Apus/0.1\r\n");
    }
    if !body_bytes.is_empty() && !has_cl {
        wire.push_str(&format!("Content-Length: {}\r\n", body_bytes.len()));
    }
    wire.push_str("\r\n");

    stream
        .write_all(wire.as_bytes())
        .map_err(|e| format!("write headers failed: {e}"))?;
    if !body_bytes.is_empty() {
        stream
            .write_all(body_bytes)
            .map_err(|e| format!("write body failed: {e}"))?;
    }
    stream
        .flush()
        .map_err(|e| format!("flush request failed: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .map_err(|e| format!("read status failed: {e}"))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("malformed HTTP status line: `{}`", status_line.trim()))?;

    let mut headers = Vec::new();
    let mut chunked = false;
    let mut content_len: Option<usize> = None;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("read header failed: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            } else if key == "content-length" {
                content_len = val.parse::<usize>().ok();
            }
            headers.push((key, val));
        }
    }

    emit(NetEvent::Head {
        id: req.id,
        status,
        headers,
    });

    if chunked {
        let mut full = Vec::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Ok(());
            }
            let mut size_line = String::new();
            let n = reader
                .read_line(&mut size_line)
                .map_err(|e| format!("read chunk size failed: {e}"))?;
            if n == 0 {
                break;
            }
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(hex, 16)
                .map_err(|_| format!("invalid chunk size `{hex}`"))?;
            if size == 0 {
                break;
            }
            let mut buf = vec![0u8; size];
            reader
                .read_exact(&mut buf)
                .map_err(|e| format!("read chunk payload failed: {e}"))?;
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf);
            if req.stream {
                emit(NetEvent::Chunk {
                    id: req.id,
                    data: String::from_utf8_lossy(&buf).into_owned(),
                });
            } else {
                full.extend_from_slice(&buf);
            }
        }
        if !req.stream && !full.is_empty() {
            emit(NetEvent::Chunk {
                id: req.id,
                data: String::from_utf8_lossy(&full).into_owned(),
            });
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
            let n = reader
                .read(&mut buf[..max_read])
                .map_err(|e| format!("read body failed: {e}"))?;
            if n == 0 {
                break;
            }
            if let Some(ref mut r) = remaining {
                *r = r.saturating_sub(n);
            }
            emit(NetEvent::Chunk {
                id: req.id,
                data: String::from_utf8_lossy(&buf[..n]).into_owned(),
            });
        }
    } else {
        let mut body = Vec::new();
        if let Some(len) = content_len {
            body.resize(len, 0);
            reader
                .read_exact(&mut body)
                .map_err(|e| format!("read body failed: {e}"))?;
        } else {
            reader
                .read_to_end(&mut body)
                .map_err(|e| format!("read body failed: {e}"))?;
        }
        if !body.is_empty() {
            emit(NetEvent::Chunk {
                id: req.id,
                data: String::from_utf8_lossy(&body).into_owned(),
            });
        }
    }

    if !cancel.load(Ordering::Relaxed) {
        emit(NetEvent::Done { id: req.id });
    }
    Ok(())
}

#[cfg(windows)]
struct WinHttpApi {
    open: unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> *mut core::ffi::c_void,
    connect: unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, u16, u32) -> *mut core::ffi::c_void,
    open_request: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *const u16,
        *const u16,
        *const u16,
        *const u16,
        *const *const u16,
        u32,
    ) -> *mut core::ffi::c_void,
    send_request: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        *const u16,
        u32,
        *mut core::ffi::c_void,
        u32,
        u32,
        usize,
    ) -> i32,
    receive_response: unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void) -> i32,
    query_headers: unsafe extern "system" fn(
        *mut core::ffi::c_void,
        u32,
        *const u16,
        *mut core::ffi::c_void,
        *mut u32,
        *mut u32,
    ) -> i32,
    query_data_available: unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32,
    read_data: unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void, u32, *mut u32) -> i32,
    close_handle: unsafe extern "system" fn(*mut core::ffi::c_void) -> i32,
}

#[cfg(windows)]
fn load_winhttp() -> Result<&'static WinHttpApi, String> {
    use std::sync::OnceLock;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    static API: OnceLock<Result<WinHttpApi, String>> = OnceLock::new();
    API.get_or_init(|| {
        let dll: Vec<u16> = "winhttp.dll\0".encode_utf16().collect();
        // SAFETY: `dll` is a null-terminated UTF-16 system DLL name loaded lazily on first HTTPS call.
        let module = unsafe { LoadLibraryW(dll.as_ptr()) };
        if module.is_null() {
            return Err("LoadLibraryW(winhttp.dll) failed".into());
        }
        macro_rules! sym {
            ($name:literal, $ty:ty) => {{
                // SAFETY: `module` is a live HMODULE from LoadLibraryW and `$name` is null-terminated ASCII.
                let ptr = unsafe { GetProcAddress(module, concat!($name, "\0").as_ptr()) };
                let Some(f) = ptr else {
                    return Err(format!("missing winhttp symbol `{}`", $name));
                };
                // SAFETY: Each WinHTTP export signature matches Microsoft Learn WinHTTP ABI.
                unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f) }
            }};
        }
        Ok(WinHttpApi {
            open: sym!("WinHttpOpen", unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> *mut core::ffi::c_void),
            connect: sym!("WinHttpConnect", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, u16, u32) -> *mut core::ffi::c_void),
            open_request: sym!("WinHttpOpenRequest", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, *const u16, *const u16, *const u16, *const *const u16, u32) -> *mut core::ffi::c_void),
            send_request: sym!("WinHttpSendRequest", unsafe extern "system" fn(*mut core::ffi::c_void, *const u16, u32, *mut core::ffi::c_void, u32, u32, usize) -> i32),
            receive_response: sym!("WinHttpReceiveResponse", unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void) -> i32),
            query_headers: sym!("WinHttpQueryHeaders", unsafe extern "system" fn(*mut core::ffi::c_void, u32, *const u16, *mut core::ffi::c_void, *mut u32, *mut u32) -> i32),
            query_data_available: sym!("WinHttpQueryDataAvailable", unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> i32),
            read_data: sym!("WinHttpReadData", unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void, u32, *mut u32) -> i32),
            close_handle: sym!("WinHttpCloseHandle", unsafe extern "system" fn(*mut core::ffi::c_void) -> i32),
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

#[cfg(windows)]
fn execute_winhttp(
    req: HttpRequest,
    url: ParsedUrl,
    cancel: &AtomicBool,
    emit: &impl Fn(NetEvent),
) -> Result<(), String> {
    use std::ptr::{null, null_mut};

    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_RAW_HEADERS_CRLF: u32 = 22;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

    let api = load_winhttp()?;

    struct HandleGuard {
        handle: *mut core::ffi::c_void,
        close: unsafe extern "system" fn(*mut core::ffi::c_void) -> i32,
    }
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                // SAFETY: Closing a valid WinHTTP handle owned by this guard.
                unsafe {
                    (self.close)(self.handle);
                }
            }
        }
    }

    let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let agent = wide("Apus/0.1");
    // SAFETY: Calling WinHTTP open with null proxy strings under automatic proxy mode.
    let session = unsafe {
        (api.open)(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    };
    if session.is_null() {
        return Err("WinHttpOpen failed".into());
    }
    let _session_guard = HandleGuard { handle: session, close: api.close_handle };

    let host_w = wide(&url.host);
    // SAFETY: `session` is live and `host_w` is null-terminated UTF-16.
    let conn = unsafe { (api.connect)(session, host_w.as_ptr(), url.port, 0) };
    if conn.is_null() {
        return Err(format!("WinHttpConnect failed for `{}`", url.host));
    }
    let _conn_guard = HandleGuard { handle: conn, close: api.close_handle };

    let method_w = wide(&req.method);
    let path_w = wide(&url.path);
    let flags = if url.https { WINHTTP_FLAG_SECURE } else { 0 };
    // SAFETY: `conn` is live; method and path are null-terminated UTF-16 strings.
    let hreq = unsafe {
        (api.open_request)(
            conn,
            method_w.as_ptr(),
            path_w.as_ptr(),
            null(),
            null(),
            null(),
            flags,
        )
    };
    if hreq.is_null() {
        return Err("WinHttpOpenRequest failed".into());
    }
    let _req_guard = HandleGuard { handle: hreq, close: api.close_handle };

    let mut hdr_block = String::new();
    for (k, v) in &req.headers {
        hdr_block.push_str(k);
        hdr_block.push_str(": ");
        hdr_block.push_str(v);
        hdr_block.push_str("\r\n");
    }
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
    let sent = unsafe {
        (api.send_request)(hreq, hdr_ptr, hdr_len, body_ptr, body_len, body_len, 0)
    };
    if sent == 0 {
        return Err("WinHttpSendRequest failed".into());
    }
    // SAFETY: Receiving HTTP response headers on the live request handle.
    if unsafe { (api.receive_response)(hreq, null_mut()) } == 0 {
        return Err("WinHttpReceiveResponse failed".into());
    }

    let mut status: u32 = 0;
    let mut status_len = std::mem::size_of::<u32>() as u32;
    // SAFETY: Querying numeric HTTP status code into `status`.
    unsafe {
        (api.query_headers)(
            hreq,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            &mut status as *mut u32 as *mut core::ffi::c_void,
            &mut status_len,
            null_mut(),
        );
    }

    let mut raw_len: u32 = 0;
    // SAFETY: Probing required buffer byte length for raw response headers.
    unsafe {
        (api.query_headers)(
            hreq,
            WINHTTP_QUERY_RAW_HEADERS_CRLF,
            null(),
            null_mut(),
            &mut raw_len,
            null_mut(),
        );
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
                if let Some((k, v)) = line.split_once(':') {
                    headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
                }
            }
        }
    }

    emit(NetEvent::Head {
        id: req.id,
        status: status as u16,
        headers,
    });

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
        if unsafe {
            (api.read_data)(
                hreq,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                avail,
                &mut read,
            )
        } == 0
        {
            return Err("WinHttpReadData failed".into());
        }
        if read == 0 {
            break;
        }
        buf.truncate(read as usize);
        if req.stream {
            emit(NetEvent::Chunk {
                id: req.id,
                data: String::from_utf8_lossy(&buf).into_owned(),
            });
        } else {
            full.extend_from_slice(&buf);
        }
    }

    if !req.stream && !full.is_empty() {
        emit(NetEvent::Chunk {
            id: req.id,
            data: String::from_utf8_lossy(&full).into_owned(),
        });
    }
    if !cancel.load(Ordering::Relaxed) {
        emit(NetEvent::Done { id: req.id });
    }
    Ok(())
}
