use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub use crate::png::decode_png;
pub use crate::svg::rasterize_svg;

#[derive(Clone, Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}

type ImageCacheMap = HashMap<(u32, u32), HashMap<String, Option<Arc<DecodedImage>>>>;

struct ImageCache {
    buckets: ImageCacheMap,
    count: usize,
}

static IMAGE_CACHE: OnceLock<Mutex<ImageCache>> = OnceLock::new();
const MAX_IMAGE_CACHE: usize = 256;

pub fn load_image(src: &str, target_w: u32, target_h: u32) -> Option<Arc<DecodedImage>> {
    let trimmed = src.trim();
    if trimmed.is_empty() {
        return None;
    }
    let is_svg = trimmed.starts_with("<svg") || trimmed.starts_with("data:image/svg+xml") || trimmed.ends_with(".svg");
    let size_key = if is_svg { (target_w.clamp(1, 1024), target_h.clamp(1, 1024)) } else { (0, 0) };
    let cache = IMAGE_CACHE.get_or_init(|| Mutex::new(ImageCache { buckets: HashMap::new(), count: 0 }));
    if let Some(hit) = cache.lock().expect("image cache lock").buckets.get(&size_key).and_then(|b| b.get(trimmed)) {
        return hit.clone();
    }

    let decoded = if trimmed.starts_with("<svg") {
        rasterize_svg(trimmed, size_key.0, size_key.1)
    } else if trimmed.starts_with("data:") {
        decode_data_url(trimmed, size_key.0, size_key.1)
    } else if trimmed.ends_with(".svg") {
        std::fs::read_to_string(trimmed).ok().and_then(|s| rasterize_svg(&s, size_key.0, size_key.1))
    } else {
        std::fs::read(trimmed).ok().and_then(|b| decode_png(&b))
    }
    .map(Arc::new);

    let mut guard = cache.lock().expect("image cache lock");
    if guard.count >= MAX_IMAGE_CACHE {
        guard.buckets.clear();
        guard.count = 0;
    }
    guard.buckets.entry(size_key).or_default().insert(trimmed.to_string(), decoded.clone());
    guard.count += 1;
    decoded
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = ((b[i + 1] as char).to_digit(16), (b[i + 2] as char).to_digit(16)) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn decode_data_url(src: &str, target_w: u32, target_h: u32) -> Option<DecodedImage> {
    let rest = src.strip_prefix("data:")?;
    let (header, payload) = rest.split_once(',')?;
    let mut parts = header.split(';');
    let mime = parts.next()?.trim().to_ascii_lowercase();
    let is_base64 = parts.any(|p| p.trim().eq_ignore_ascii_case("base64"));
    let bytes = if is_base64 { base64_decode(payload)? } else { percent_decode(payload).into_bytes() };
    match mime.as_str() {
        "image/svg+xml" => rasterize_svg(&String::from_utf8_lossy(&bytes), target_w, target_h),
        "image/png" => decode_png(&bytes),
        _ => None,
    }
}

pub(crate) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    let mut padded = false;
    for &b in input.as_bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padded = true;
                continue;
            }
            b' ' | b'\t' | b'\n' | b'\r' | 0x0c => continue,
            _ => return None,
        };
        if padded {
            return None;
        }
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1u32 << bits).wrapping_sub(1);
        }
    }
    (bits < 6).then_some(out)
}
