use std::fmt::Write;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender};

use apus_js::{DesktopRequest, WakeFn};

pub type Reply = Result<Option<String>, (&'static str, String)>;

pub struct Worker {
    thread: std::thread::JoinHandle<()>,
    requests: SyncSender<DesktopRequest>,
    pub replies: Receiver<(u32, Reply)>,
}

impl Worker {
    pub fn start(entry: String, wake: WakeFn) -> io::Result<Self> {
        let (requests, jobs) = mpsc::sync_channel::<DesktopRequest>(64);
        let (results, replies) = mpsc::channel();
        let thread = std::thread::Builder::new().name("apus-storage".into()).spawn(move || {
            for job in jobs {
                let reply = call(&entry, &job.method, &job.argument, &job.extra).map_err(|e| {
                    let code = match e.kind() {
                        ErrorKind::InvalidInput => "INVALID_ARGUMENT",
                        ErrorKind::Unsupported => "UNSUPPORTED",
                        _ => "PLATFORM_ERROR",
                    };
                    (code, e.to_string())
                });
                if results.send((job.id, reply)).is_err() {
                    break;
                }
                wake();
            }
        })?;
        Ok(Self { thread, requests, replies })
    }

    pub fn finish(self) {
        drop(self.requests);
        if self.thread.join().is_err() {
            eprintln!("storage worker panicked");
        }
    }

    pub fn submit(&self, job: DesktopRequest) -> Result<(), (&'static str, String)> {
        self.requests.try_send(job).map_err(|e| ("PLATFORM_ERROR", e.to_string()))
    }
}

pub fn handles(method: &str) -> bool {
    matches!(
        method,
        "appDataDir" | "readText" | "writeText" | "readBytes" | "writeBytes" | "kvGet" | "kvSet" | "kvDelete"
    )
}

fn app_dir(entry: &str) -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_DATA_HOME"))
        .ok_or_else(|| io::Error::other("No application data directory"))?;
    let path = fs::canonicalize(entry)?;
    let hash = path
        .as_os_str()
        .as_encoded_bytes()
        .iter()
        .fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3));
    let root = PathBuf::from(base).join("Apus").join(format!("{hash:016x}"));
    fs::create_dir_all(&root)?;
    Ok(root)
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        write!(out, "{b:02x}").unwrap();
    }
    out
}

fn decode(s: &str) -> io::Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(ErrorKind::InvalidInput.into());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| ErrorKind::InvalidInput.into()))
        .collect()
}

fn replace_value(path: &Path, value: &str) -> io::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let (tmp, mut file) = loop {
        let id = SERIAL.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".pending-{}-{id}", std::process::id()));
        match fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    };
    let result = file.write_all(value.as_bytes()).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn kv(dir: &Path, method: &str, key: &str, value: &str) -> io::Result<Option<String>> {
    if key.is_empty() || key.len() > 120 {
        return Err(ErrorKind::InvalidInput.into());
    }
    let path = dir.join(format!("kv-{}", hex(key.as_bytes())));
    let result = match method {
        "kvGet" => fs::read_to_string(path).map(Some),
        "kvDelete" => fs::remove_file(path).map(|_| None),
        "kvSet" => return replace_value(&path, value).map(|_| None),
        _ => return Err(ErrorKind::Unsupported.into()),
    };
    match result {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        other => other,
    }
}

fn call(entry: &str, method: &str, arg: &str, extra: &str) -> io::Result<Option<String>> {
    if arg.contains('\0') {
        return Err(ErrorKind::InvalidInput.into());
    }
    match method {
        "appDataDir" => Ok(Some(app_dir(entry)?.to_string_lossy().into_owned())),
        "readText" => fs::read_to_string(arg).map(Some),
        "writeText" => fs::write(arg, extra).map(|_| None),
        "readBytes" => fs::read(arg).map(|bytes| Some(hex(&bytes))),
        "writeBytes" => fs::write(arg, decode(extra)?).map(|_| None),
        "kvGet" | "kvSet" | "kvDelete" => kv(&app_dir(entry)?, method, arg, extra),
        _ => Err(ErrorKind::Unsupported.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shutdown_drains_queued_writes_in_order() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("apus-drain-{}", std::process::id()));
        let worker = Worker::start(String::new(), std::sync::Arc::new(|| {}))?;
        for id in 1..=8 {
            worker
                .submit(DesktopRequest {
                    id,
                    method: "writeText".into(),
                    argument: path.to_str().unwrap().into(),
                    extra: id.to_string(),
                })
                .unwrap();
        }
        worker.finish();
        assert_eq!(fs::read_to_string(&path)?, "8");
        fs::remove_file(path)
    }

    #[test]
    fn quickjs_worker_round_trip() -> io::Result<()> {
        use std::sync::Arc;
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("apus-worker-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let path = dir.join("data");
        let mut engine = apus_js::JsEngine::new().unwrap();
        let mut tree = apus_runtime::UiTree::new();
        let source = r#"
            import {desktop, signal, mount, Text} from '@apus/runtime';
            const result = signal('pending');
            mount(()=>Text({get children(){return result()}}));
            (async path => {
                await desktop.writeBytes(path, new Uint8Array([0,255,128]));
                const bytes = await desktop.readBytes(path);
                await desktop.writeText(path, '你好\0!');
                const text = await desktop.readText(path);
                try { await desktop.readText(path + '.missing'); }
                catch (e) { result.set(bytes.join(',') + text + e.code); }
            })(PATH);
        "#
        .replace("PATH", &format!("{:?}", path.to_str().unwrap()));
        engine.eval_module("worker.js", &source, &mut tree).unwrap();
        let (notify, ready) = mpsc::channel();
        let worker = Worker::start(
            String::new(),
            Arc::new(move || {
                let _ = notify.send(());
            }),
        )?;
        for _ in 0..5 {
            let mut batch = engine.take_desktop_requests();
            assert_eq!(batch.len(), 1);
            let job = batch.pop().unwrap();
            assert!(handles(&job.method));
            worker.submit(job).unwrap();
            ready.recv_timeout(Duration::from_secs(3)).unwrap();
            let (id, reply) = worker.replies.try_recv().unwrap();
            let (code, value) = match reply {
                Ok(v) => ("", v),
                Err((code, message)) => (code, Some(message)),
            };
            engine.complete_desktop(id, code, value, &mut tree).unwrap();
        }
        fs::remove_file(path)?;
        fs::remove_dir(dir)?;
        assert_eq!(tree.node_text(tree.root().unwrap()), Some("0,255,128你好\0!PLATFORM_ERROR"));
        Ok(())
    }

    #[test]
    fn round_trip() -> io::Result<()> {
        let dir = std::env::temp_dir().join(format!("apus-store-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let file = dir.join("bytes");
        let path = file.to_str().unwrap();
        call("", "writeBytes", path, "00ff80")?;
        assert_eq!(call("", "readBytes", path, "")?.as_deref(), Some("00ff80"));
        assert!(call("", "writeBytes", path, "zz").is_err());
        assert_eq!(fs::read(path)?, [0, 255, 128]);
        kv(&dir, "kvSet", "../chat", "你好")?;
        assert_eq!(kv(&dir, "kvGet", "../chat", "")?.as_deref(), Some("你好"));
        kv(&dir, "kvSet", "../chat", "updated")?;
        assert_eq!(kv(&dir, "kvGet", "../chat", "")?.as_deref(), Some("updated"));
        kv(&dir, "kvDelete", "../chat", "")?;
        assert_eq!(kv(&dir, "kvGet", "../chat", "")?, None);
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }
}
