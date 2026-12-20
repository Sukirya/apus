use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use apus_gpu::Color;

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
    let is_svg = trimmed.starts_with("<svg")
        || trimmed.starts_with("data:image/svg+xml")
        || trimmed.ends_with(".svg");
    let size_key = if is_svg {
        (target_w.clamp(1, 1024), target_h.clamp(1, 1024))
    } else {
        (0, 0)
    };
    let cache = IMAGE_CACHE.get_or_init(|| {
        Mutex::new(ImageCache {
            buckets: HashMap::new(),
            count: 0,
        })
    });
    if let Some(hit) = cache
        .lock()
        .expect("image cache lock")
        .buckets
        .get(&size_key)
        .and_then(|b| b.get(trimmed))
    {
        return hit.clone();
    }

    let decoded = if trimmed.starts_with("<svg") {
        rasterize_svg(trimmed, size_key.0, size_key.1)
    } else if let Some(rest) = trimmed.strip_prefix("data:image/svg+xml,") {
        let decoded_str = percent_decode(rest);
        rasterize_svg(&decoded_str, size_key.0, size_key.1)
    } else if let Some(rest) = trimmed.strip_prefix("data:image/svg+xml;utf8,") {
        let decoded_str = percent_decode(rest);
        rasterize_svg(&decoded_str, size_key.0, size_key.1)
    } else if trimmed.ends_with(".svg") {
        std::fs::read_to_string(trimmed)
            .ok()
            .and_then(|s| rasterize_svg(&s, size_key.0, size_key.1))
    } else {
        std::fs::read(trimmed).ok().and_then(|b| decode_png(&b))
    }
    .map(Arc::new);

    let mut guard = cache.lock().expect("image cache lock");
    if guard.count >= MAX_IMAGE_CACHE {
        guard.buckets.clear();
        guard.count = 0;
    }
    guard
        .buckets
        .entry(size_key)
        .or_default()
        .insert(trimmed.to_string(), decoded.clone());
    guard.count += 1;
    decoded
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (
                (b[i + 1] as char).to_digit(16),
                (b[i + 2] as char).to_digit(16),
            ) {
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

pub fn decode_png(data: &[u8]) -> Option<DecodedImage> {
    if data.len() < 33 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut pos = 8;
    let (mut width, mut height, mut color_type) = (0u32, 0u32, 0u8);
    let mut idat = Vec::new();
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();

    while pos + 12 <= data.len() {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &data[pos + 4..pos + 8];
        let start = pos + 8;
        let end = start.checked_add(len)?;
        if end + 4 > data.len() {
            return None;
        }
        let chunk = &data[start..end];
        match kind {
            b"IHDR" if chunk.len() >= 13 => {
                width = u32::from_be_bytes(chunk[0..4].try_into().ok()?);
                height = u32::from_be_bytes(chunk[4..8].try_into().ok()?);
                let bit_depth = chunk[8];
                color_type = chunk[9];
                if bit_depth != 8 || chunk[10] != 0 || chunk[11] != 0 || chunk[12] != 0 {
                    return None;
                }
            }
            b"PLTE" => {
                for rgb in chunk.as_chunks::<3>().0 {
                    palette.push([rgb[0], rgb[1], rgb[2]]);
                }
            }
            b"tRNS" => trns.extend_from_slice(chunk),
            b"IDAT" => idat.extend_from_slice(chunk),
            b"IEND" => break,
            _ => {}
        }
        pos = end + 4;
    }
    if width == 0 || height == 0 || idat.len() < 6 {
        return None;
    }
    let bpp = match color_type {
        0 | 3 => 1usize,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    let raw = zlib_inflate(&idat)?;
    let stride = (width as usize).checked_mul(bpp)?;
    if raw.len() < (height as usize).checked_mul(stride + 1)? {
        return None;
    }
    let mut prev = vec![0u8; stride];
    let mut cur = vec![0u8; stride];
    let mut pixels = vec![0u8; (width as usize) * (height as usize) * 4];

    for y in 0..height as usize {
        let row = &raw[y * (stride + 1)..(y + 1) * (stride + 1)];
        let filter = row[0];
        let src = &row[1..];
        for i in 0..stride {
            let a = if i >= bpp { cur[i - bpp] } else { 0 };
            let b = prev[i];
            let c = if i >= bpp { prev[i - bpp] } else { 0 };
            cur[i] = match filter {
                0 => src[i],
                1 => src[i].wrapping_add(a),
                2 => src[i].wrapping_add(b),
                3 => src[i].wrapping_add(((a as u16 + b as u16) / 2) as u8),
                4 => src[i].wrapping_add(paeth(a, b, c)),
                _ => return None,
            };
        }
        let dst_row = &mut pixels[y * (width as usize) * 4..(y + 1) * (width as usize) * 4];
        match color_type {
            6 => dst_row.copy_from_slice(&cur),
            2 => {
                for x in 0..width as usize {
                    dst_row[x * 4] = cur[x * 3];
                    dst_row[x * 4 + 1] = cur[x * 3 + 1];
                    dst_row[x * 4 + 2] = cur[x * 3 + 2];
                    dst_row[x * 4 + 3] = 255;
                }
            }
            0 => {
                for x in 0..width as usize {
                    let g = cur[x];
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[g, g, g, 255]);
                }
            }
            4 => {
                for x in 0..width as usize {
                    let g = cur[x * 2];
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[g, g, g, cur[x * 2 + 1]]);
                }
            }
            3 => {
                for x in 0..width as usize {
                    let idx = cur[x] as usize;
                    let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                    let a = trns.get(idx).copied().unwrap_or(255);
                    dst_row[x * 4..x * 4 + 4].copy_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
                }
            }
            _ => return None,
        }
        std::mem::swap(&mut prev, &mut cur);
    }

    Some(DecodedImage {
        width,
        height,
        pixels: Arc::from(pixels),
    })
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (a as i32, b as i32, c as i32);
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, buf: 0, bits: 0 }
    }

    fn fill(&mut self, n: u32) {
        while self.bits < n && self.pos < self.data.len() {
            self.buf |= (self.data[self.pos] as u32) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
    }

    fn read(&mut self, n: u32) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        self.fill(n);
        if self.bits < n {
            return None;
        }
        let val = self.buf & ((1u32 << n) - 1);
        self.buf >>= n;
        self.bits -= n;
        Some(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bits & 7;
        self.buf >>= drop;
        self.bits -= drop;
    }

    fn read_u16_aligned(&mut self) -> Option<u16> {
        self.align_byte();
        Some(self.read(16)? as u16)
    }
}

struct HuffTable {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l as usize >= 16 {
                return None;
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total += counts[bits];
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[len as usize] as usize;
                symbols[idx] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Some(Self { counts, symbols })
    }

    fn decode(&self, r: &mut BitReader<'_>) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0usize);
        for len in 1..16 {
            code |= r.read(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return self.symbols.get(index + (code - first) as usize).copied();
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

fn zlib_inflate(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 6 || (data[0] & 0x0F) != 8 {
        return None;
    }
    let mut start = 2;
    if (data[1] & 0x20) != 0 {
        start += 4;
    }
    if start >= data.len() {
        return None;
    }
    let mut r = BitReader::new(&data[start..]);
    let mut out = Vec::new();
    const LEN_BASE: [usize; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u32; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [usize; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u32; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];

    loop {
        let bfinal = r.read(1)?;
        let btype = r.read(2)?;
        match btype {
            0 => {
                let len = r.read_u16_aligned()? as usize;
                let nlen = r.read_u16_aligned()?;
                if (len as u16) != !nlen {
                    return None;
                }
                for _ in 0..len {
                    out.push(r.read(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit_table, dist_table) = if btype == 1 {
                    let mut ll = [0u8; 288];
                    ll[..144].fill(8);
                    ll[144..256].fill(9);
                    ll[256..280].fill(7);
                    ll[280..288].fill(8);
                    (HuffTable::from_lengths(&ll)?, HuffTable::from_lengths(&[5u8; 32])?)
                } else {
                    let hlit = r.read(5)? as usize + 257;
                    let hdist = r.read(5)? as usize + 1;
                    let hclen = r.read(4)? as usize + 4;
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut cl = [0u8; 19];
                    for i in 0..hclen {
                        cl[ORDER[i]] = r.read(3)? as u8;
                    }
                    let cl_table = HuffTable::from_lengths(&cl)?;
                    let mut lens = Vec::with_capacity(hlit + hdist);
                    while lens.len() < hlit + hdist {
                        let sym = cl_table.decode(&mut r)?;
                        match sym {
                            0..=15 => lens.push(sym as u8),
                            16 => {
                                let prev = *lens.last()?;
                                let rep = r.read(2)? as usize + 3;
                                lens.resize(lens.len() + rep, prev);
                            }
                            17 => {
                                let rep = r.read(3)? as usize + 3;
                                lens.resize(lens.len() + rep, 0);
                            }
                            18 => {
                                let rep = r.read(7)? as usize + 11;
                                lens.resize(lens.len() + rep, 0);
                            }
                            _ => return None,
                        }
                    }
                    (
                        HuffTable::from_lengths(&lens[..hlit])?,
                        HuffTable::from_lengths(&lens[hlit..hlit + hdist])?,
                    )
                };

                loop {
                    let sym = lit_table.decode(&mut r)? as usize;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else if sym <= 285 {
                        let li = sym - 257;
                        let length = LEN_BASE[li] + r.read(LEN_EXTRA[li])? as usize;
                        let di = dist_table.decode(&mut r)? as usize;
                        if di >= 30 {
                            return None;
                        }
                        let dist = DIST_BASE[di] + r.read(DIST_EXTRA[di])? as usize;
                        if dist == 0 || dist > out.len() {
                            return None;
                        }
                        for _ in 0..length {
                            let b = out[out.len() - dist];
                            out.push(b);
                        }
                    } else {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if bfinal == 1 {
            break;
        }
    }
    Some(out)
}

pub fn rasterize_svg(svg: &str, target_w: u32, target_h: u32) -> Option<DecodedImage> {
    let w = target_w.max(1);
    let h = target_h.max(1);
    let (mut vx, mut vy, mut vw, mut vh) = (0.0f32, 0.0f32, w as f32, h as f32);
    let mut inherited_fill: Option<String> = None;
    let mut inherited_stroke: Option<String> = None;
    let mut inherited_stroke_width: Option<f32> = None;

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut pos = 0usize;
    let bytes = svg.as_bytes();

    while pos < bytes.len() {
        let Some(lt) = svg[pos..].find('<') else { break };
        pos += lt + 1;
        let Some(gt) = svg[pos..].find('>') else { break };
        let tag_body = svg[pos..pos + gt].trim();
        pos += gt + 1;
        if tag_body.starts_with('/') || tag_body.starts_with('!') || tag_body.starts_with('?') {
            continue;
        }
        let tag_body = tag_body.trim_end_matches('/').trim();
        let mut parts = tag_body.splitn(2, char::is_whitespace);
        let tag = parts.next().unwrap_or("");
        let attr_str = parts.next().unwrap_or("");

        if tag == "svg" {
            if let Some(vb) = attr_val(attr_str, "viewBox") {
                let nums = parse_nums(&vb);
                if nums.len() >= 4 && nums[2] > 0.0 && nums[3] > 0.0 {
                    (vx, vy, vw, vh) = (nums[0], nums[1], nums[2], nums[3]);
                }
            } else {
                if let Some(sw) = attr_f32(attr_str, "width").filter(|&v| v > 0.0) {
                    vw = sw;
                }
                if let Some(sh) = attr_f32(attr_str, "height").filter(|&v| v > 0.0) {
                    vh = sh;
                }
            }
            inherited_fill = attr_val(attr_str, "fill");
            inherited_stroke = attr_val(attr_str, "stroke");
            inherited_stroke_width = attr_f32(attr_str, "stroke-width");
            continue;
        }

        let sx = w as f32 / vw.max(0.001);
        let sy = h as f32 / vh.max(0.001);
        let s_avg = (sx + sy) * 0.5;
        let opacity = attr_f32(attr_str, "opacity").unwrap_or(1.0).clamp(0.0, 1.0);
        let fill = match attr_val(attr_str, "fill").or_else(|| inherited_fill.clone()) {
            Some(v) => parse_svg_color(&v, opacity),
            None => Some([0, 0, 0, (255.0 * opacity).round() as u8]),
        };
        let stroke = attr_val(attr_str, "stroke")
            .or_else(|| inherited_stroke.clone())
            .and_then(|v| parse_svg_color(&v, opacity));
        let stroke_w = attr_f32(attr_str, "stroke-width")
            .or(inherited_stroke_width)
            .unwrap_or(1.0)
            * s_avg;
        let map_pt = |x: f32, y: f32| -> (f32, f32) { ((x - vx) * sx, (y - vy) * sy) };

        match tag {
            "rect" => {
                let x = attr_f32(attr_str, "x").unwrap_or(0.0);
                let y = attr_f32(attr_str, "y").unwrap_or(0.0);
                let rw = attr_f32(attr_str, "width").unwrap_or(0.0);
                let rh = attr_f32(attr_str, "height").unwrap_or(0.0);
                let rx = attr_f32(attr_str, "rx")
                    .or_else(|| attr_f32(attr_str, "ry"))
                    .unwrap_or(0.0);
                let (px, py) = map_pt(x, y);
                let (pw, ph, pr) = (rw * sx, rh * sy, rx * s_avg);
                if let Some(c) = fill {
                    svg_fill_rrect(&mut pixels, w, h, px, py, pw, ph, pr, c);
                }
                if let Some(c) = stroke {
                    svg_stroke_rrect(&mut pixels, w, h, px, py, pw, ph, pr, stroke_w, c);
                }
            }
            "circle" => {
                let (cx, cy) = map_pt(
                    attr_f32(attr_str, "cx").unwrap_or(0.0),
                    attr_f32(attr_str, "cy").unwrap_or(0.0),
                );
                let r = attr_f32(attr_str, "r").unwrap_or(0.0) * s_avg;
                if let Some(c) = fill {
                    svg_fill_ellipse(&mut pixels, w, h, cx, cy, r, r, c);
                }
                if let Some(c) = stroke {
                    svg_stroke_circle(&mut pixels, w, h, cx, cy, r, stroke_w, c);
                }
            }
            "ellipse" => {
                let (cx, cy) = map_pt(
                    attr_f32(attr_str, "cx").unwrap_or(0.0),
                    attr_f32(attr_str, "cy").unwrap_or(0.0),
                );
                let rx = attr_f32(attr_str, "rx").unwrap_or(0.0) * sx;
                let ry = attr_f32(attr_str, "ry").unwrap_or(0.0) * sy;
                if let Some(c) = fill {
                    svg_fill_ellipse(&mut pixels, w, h, cx, cy, rx, ry, c);
                }
            }
            "line" => {
                if let Some(c) = stroke {
                    let p0 = map_pt(
                        attr_f32(attr_str, "x1").unwrap_or(0.0),
                        attr_f32(attr_str, "y1").unwrap_or(0.0),
                    );
                    let p1 = map_pt(
                        attr_f32(attr_str, "x2").unwrap_or(0.0),
                        attr_f32(attr_str, "y2").unwrap_or(0.0),
                    );
                    svg_stroke_segment(&mut pixels, w, h, p0, p1, stroke_w, c);
                }
            }
            "polygon" | "polyline" => {
                if let Some(pts_str) = attr_val(attr_str, "points") {
                    let nums = parse_nums(&pts_str);
                    let pts: Vec<(f32, f32)> = nums
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|p| map_pt(p[0], p[1]))
                        .collect();
                    if pts.len() >= 2 {
                        if tag == "polygon" {
                            if let Some(c) = fill {
                                svg_fill_polygon(&mut pixels, w, h, &pts, c);
                            }
                        }
                        if let Some(c) = stroke {
                            svg_stroke_polyline(&mut pixels, w, h, &pts, tag == "polygon", stroke_w, c);
                        }
                    }
                }
            }
            "path" => {
                if let Some(d) = attr_val(attr_str, "d") {
                    for (pts, closed) in parse_svg_path(&d) {
                        let mapped: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| map_pt(x, y)).collect();
                        if mapped.len() >= 2 {
                            if let Some(c) = fill {
                                if closed || mapped.len() >= 3 {
                                    svg_fill_polygon(&mut pixels, w, h, &mapped, c);
                                }
                            }
                            if let Some(c) = stroke {
                                svg_stroke_polyline(&mut pixels, w, h, &mapped, closed, stroke_w, c);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    Some(DecodedImage {
        width: w,
        height: h,
        pixels: Arc::from(pixels),
    })
}

fn attr_val(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].split_whitespace().last().unwrap_or("");
        let after = rest[eq + 1..].trim_start();
        let quote = after.as_bytes().first().copied()?;
        if quote != b'"' && quote != b'\'' {
            return None;
        }
        let inner = &after[1..];
        let end = inner.find(quote as char)?;
        if key == name {
            return Some(inner[..end].to_string());
        }
        rest = &inner[end + 1..];
    }
    None
}

fn attr_f32(attrs: &str, name: &str) -> Option<f32> {
    attr_val(attrs, name)?
        .trim()
        .trim_end_matches("px")
        .parse::<f32>()
        .ok()
}

fn parse_nums(s: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        while i < b.len() && !matches!(b[i], b'0'..=b'9' | b'-' | b'+' | b'.') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        if matches!(b[i], b'-' | b'+') {
            i += 1;
        }
        let mut seen_dot = false;
        while i < b.len() {
            match b[i] {
                b'0'..=b'9' => i += 1,
                b'.' if !seen_dot => {
                    seen_dot = true;
                    i += 1;
                }
                _ => break,
            }
        }
        if let Ok(v) = s[start..i].parse::<f32>() {
            out.push(v);
        }
    }
    out
}

fn parse_svg_color(s: &str, opacity: f32) -> Option<Color> {
    let t = s.trim();
    let mut c = match t {
        "none" | "transparent" => return None,
        "white" => [255, 255, 255, 255],
        "black" => [0, 0, 0, 255],
        _ => {
            let h = t.strip_prefix('#')?;
            let b = h.as_bytes();
            let nib = |x: u8| (x as char).to_digit(16).map(|d| (d * 17) as u8);
            let byte = |hi: u8, lo: u8| {
                Some(((hi as char).to_digit(16)? as u8) * 16 + ((lo as char).to_digit(16)? as u8))
            };
            match b.len() {
                3 => [nib(b[0])?, nib(b[1])?, nib(b[2])?, 255],
                6 => [byte(b[0], b[1])?, byte(b[2], b[3])?, byte(b[4], b[5])?, 255],
                8 => [byte(b[0], b[1])?, byte(b[2], b[3])?, byte(b[4], b[5])?, byte(b[6], b[7])?],
                _ => return None,
            }
        }
    };
    c[3] = (c[3] as f32 * opacity + 0.5).clamp(0.0, 255.0) as u8;
    (c[3] > 0).then_some(c)
}

fn parse_svg_path(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut subpaths = Vec::new();
    let mut cur_pts: Vec<(f32, f32)> = Vec::new();
    let (mut cx, mut cy, mut sx, mut sy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let b = d.as_bytes();
    let mut i = 0;
    let mut cmd = b' ';

    let next_num = |i: &mut usize| -> Option<f32> {
        while *i < b.len() && matches!(b[*i], b' ' | b',' | b'\t' | b'\n' | b'\r') {
            *i += 1;
        }
        if *i >= b.len() || !matches!(b[*i], b'0'..=b'9' | b'-' | b'+' | b'.') {
            return None;
        }
        let start = *i;
        if matches!(b[*i], b'-' | b'+') {
            *i += 1;
        }
        let mut dot = false;
        while *i < b.len() {
            match b[*i] {
                b'0'..=b'9' => *i += 1,
                b'.' if !dot => {
                    dot = true;
                    *i += 1;
                }
                _ => break,
            }
        }
        d[start..*i].parse::<f32>().ok()
    };

    while i < b.len() {
        while i < b.len() && matches!(b[i], b' ' | b',' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i].is_ascii_alphabetic() {
            cmd = b[i];
            i += 1;
        }
        match cmd {
            b'M' | b'm' => {
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), false));
                }
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else { break };
                if cmd == b'm' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                (sx, sy) = (cx, cy);
                cur_pts.push((cx, cy));
                cmd = if cmd == b'm' { b'l' } else { b'L' };
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else { break };
                if cmd == b'l' {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                cur_pts.push((cx, cy));
            }
            b'H' | b'h' => {
                let Some(x) = next_num(&mut i) else { break };
                cx = if cmd == b'h' { cx + x } else { x };
                cur_pts.push((cx, cy));
            }
            b'V' | b'v' => {
                let Some(y) = next_num(&mut i) else { break };
                cy = if cmd == b'v' { cy + y } else { y };
                cur_pts.push((cx, cy));
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (p1x, p1y, p2x, p2y) = if cmd == b'q' {
                    (cx + x1, cy + y1, cx + x2, cy + y2)
                } else {
                    (x1, y1, x2, y2)
                };
                for s in 1..=8 {
                    let t = s as f32 / 8.0;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * cx + 2.0 * u * t * p1x + t * t * p2x,
                        u * u * cy + 2.0 * u * t * p1y + t * t * p2y,
                    ));
                }
                (cx, cy) = (p2x, p2y);
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                    next_num(&mut i),
                ) else {
                    break;
                };
                let (p1x, p1y, p2x, p2y, p3x, p3y) = if cmd == b'c' {
                    (cx + x1, cy + y1, cx + x2, cy + y2, cx + x3, cy + y3)
                } else {
                    (x1, y1, x2, y2, x3, y3)
                };
                for s in 1..=10 {
                    let t = s as f32 / 10.0;
                    let u = 1.0 - t;
                    cur_pts.push((
                        u * u * u * cx
                            + 3.0 * u * u * t * p1x
                            + 3.0 * u * t * t * p2x
                            + t * t * t * p3x,
                        u * u * u * cy
                            + 3.0 * u * u * t * p1y
                            + 3.0 * u * t * t * p2y
                            + t * t * t * p3y,
                    ));
                }
                (cx, cy) = (p3x, p3y);
            }
            b'Z' | b'z' => {
                (cx, cy) = (sx, sy);
                if !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), true));
                }
                cmd = b' ';
            }
            _ => i += 1,
        }
    }
    if !cur_pts.is_empty() {
        subpaths.push((cur_pts, false));
    }
    subpaths
}

#[inline]
fn blend_px(pixels: &mut [u8], w: u32, h: u32, x: i32, y: i32, color: Color, alpha: u8) {
    if alpha == 0 || x < 0 || y < 0 || x as u32 >= w || y as u32 >= h {
        return;
    }
    let i = ((y as usize) * (w as usize) + x as usize) * 4;
    let dst_a = pixels[i + 3];
    if alpha == 255 || dst_a == 0 {
        pixels[i..i + 4].copy_from_slice(&[color[0], color[1], color[2], alpha]);
        return;
    }
    let (sa, da) = (alpha as f32 / 255.0, dst_a as f32 / 255.0);
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for c in 0..3 {
        let v = ((color[c] as f32) * sa + (pixels[i + c] as f32) * da * (1.0 - sa)) / out_a;
        pixels[i + c] = v.round().clamp(0.0, 255.0) as u8;
    }
    pixels[i + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn sdf_rrect(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

#[allow(clippy::too_many_arguments)]
fn svg_fill_rrect(px: &mut [u8], w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, r: f32, c: Color) {
    let r = r.max(0.0).min(rw * 0.5).min(rh * 0.5);
    let (cx, cy, hx, hy) = (x + rw * 0.5, y + rh * 0.5, rw * 0.5, rh * 0.5);
    let (x0, x1) = ((x.floor() as i32).max(0), ((x + rw).ceil() as i32).min(w as i32));
    let (y0, y1) = ((y.floor() as i32).max(0), ((y + rh).ceil() as i32).min(h as i32));
    for py in y0..y1 {
        for gx in x0..x1 {
            let d = sdf_rrect(gx as f32 + 0.5, py as f32 + 0.5, cx, cy, hx, hy, r);
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(px, w, h, gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn svg_stroke_rrect(px: &mut [u8], w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, r: f32, sw: f32, c: Color) {
    let half = (sw * 0.5).max(0.5);
    let r = r.max(0.0).min(rw * 0.5).min(rh * 0.5);
    let (cx, cy, hx, hy) = (x + rw * 0.5, y + rh * 0.5, rw * 0.5, rh * 0.5);
    let pad = half.ceil() as i32 + 1;
    let (x0, x1) = ((x.floor() as i32 - pad).max(0), ((x + rw).ceil() as i32 + pad).min(w as i32));
    let (y0, y1) = ((y.floor() as i32 - pad).max(0), ((y + rh).ceil() as i32 + pad).min(h as i32));
    for py in y0..y1 {
        for gx in x0..x1 {
            let d = sdf_rrect(gx as f32 + 0.5, py as f32 + 0.5, cx, cy, hx, hy, r).abs() - half;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(px, w, h, gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn svg_fill_ellipse(px: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, rx: f32, ry: f32, c: Color) {
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let (x0, x1) = (((cx - rx).floor() as i32 - 1).max(0), ((cx + rx).ceil() as i32 + 1).min(w as i32));
    let (y0, y1) = (((cy - ry).floor() as i32 - 1).max(0), ((cy + ry).ceil() as i32 + 1).min(h as i32));
    let inv_r = rx.min(ry);
    for py in y0..y1 {
        let dy = (py as f32 + 0.5 - cy) / ry;
        for gx in x0..x1 {
            let dx = (gx as f32 + 0.5 - cx) / rx;
            let dist = (dx.hypot(dy) - 1.0) * inv_r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(px, w, h, gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn svg_stroke_circle(px: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, r: f32, sw: f32, c: Color) {
    let half = (sw * 0.5).max(0.5);
    let ext = r + half + 1.0;
    let (x0, x1) = (((cx - ext).floor() as i32).max(0), ((cx + ext).ceil() as i32).min(w as i32));
    let (y0, y1) = (((cy - ext).floor() as i32).max(0), ((cy + ext).ceil() as i32).min(h as i32));
    for py in y0..y1 {
        let dy = py as f32 + 0.5 - cy;
        for gx in x0..x1 {
            let dx = gx as f32 + 0.5 - cx;
            let d = (dx.hypot(dy) - r).abs() - half;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(px, w, h, gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
            }
        }
    }
}

fn svg_stroke_segment(px: &mut [u8], w: u32, h: u32, a: (f32, f32), b: (f32, f32), sw: f32, c: Color) {
    let half = (sw * 0.5).max(0.5);
    let pad = half + 1.0;
    let (x0, x1) = ((a.0.min(b.0) - pad).floor().max(0.0) as i32, (a.0.max(b.0) + pad).ceil().min(w as f32) as i32);
    let (y0, y1) = ((a.1.min(b.1) - pad).floor().max(0.0) as i32, (a.1.max(b.1) + pad).ceil().min(h as f32) as i32);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        for gx in x0..x1 {
            let fx = gx as f32 + 0.5;
            let t = (((fx - a.0) * dx + (fy - a.1) * dy) / len2).clamp(0.0, 1.0);
            let dist = (fx - (a.0 + dx * t)).hypot(fy - (a.1 + dy * t)) - half;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(px, w, h, gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
            }
        }
    }
}

fn svg_stroke_polyline(px: &mut [u8], w: u32, h: u32, pts: &[(f32, f32)], closed: bool, sw: f32, c: Color) {
    for pair in pts.windows(2) {
        svg_stroke_segment(px, w, h, pair[0], pair[1], sw, c);
    }
    if closed && pts.len() >= 3 {
        svg_stroke_segment(px, w, h, pts[pts.len() - 1], pts[0], sw, c);
    }
}

fn svg_fill_polygon(px: &mut [u8], w: u32, h: u32, pts: &[(f32, f32)], c: Color) {
    if pts.len() < 3 {
        return;
    }
    let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
    for &(_, y) in pts {
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    let y0 = (min_y.floor() as i32).max(0);
    let y1 = (max_y.ceil() as i32).min(h as i32);
    let mut xs = Vec::new();
    const SS: usize = 4;
    let mut row_cov = vec![0u8; w as usize];

    for py in y0..y1 {
        row_cov.fill(0);
        for sub in 0..SS {
            let sy = py as f32 + (sub as f32 + 0.5) / SS as f32;
            xs.clear();
            for i in 0..pts.len() {
                let (x0, y0) = pts[i];
                let (x1, y1) = pts[(i + 1) % pts.len()];
                if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                    xs.push(x0 + (sy - y0) * (x1 - x0) / (y1 - y0));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.as_chunks::<2>().0 {
                let sx0 = (pair[0].round() as i32).max(0).min(w as i32) as usize;
                let sx1 = (pair[1].round() as i32).max(0).min(w as i32) as usize;
                for cov in &mut row_cov[sx0..sx1] {
                    *cov += 1;
                }
            }
        }
        for (gx, &cov) in row_cov.iter().enumerate() {
            if cov > 0 {
                let alpha = ((c[3] as u32 * cov as u32 + (SS as u32 / 2)) / SS as u32) as u8;
                blend_px(px, w, h, gx as i32, py, c, alpha);
            }
        }
    }
}
