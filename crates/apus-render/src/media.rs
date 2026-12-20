use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use apus_gpu::Color;
use apus_text::{
    FontFamily as ShapingFamily, FontStyle as ShapingStyle, FontWeight as ShapingWeight, TextAlign as ShapingAlign,
};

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

fn base64_decode(input: &str) -> Option<Vec<u8>> {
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
        if color_type == 6 {
            dst_row.copy_from_slice(&cur);
        } else {
            let dst = dst_row.as_chunks_mut::<4>().0;
            match color_type {
                2 => {
                    for (d, s) in dst.iter_mut().zip(cur.as_chunks::<3>().0) {
                        *d = [s[0], s[1], s[2], 255];
                    }
                }
                0 => {
                    for (d, &g) in dst.iter_mut().zip(&cur) {
                        *d = [g, g, g, 255];
                    }
                }
                4 => {
                    for (d, s) in dst.iter_mut().zip(cur.as_chunks::<2>().0) {
                        *d = [s[0], s[0], s[0], s[1]];
                    }
                }
                3 => {
                    for (d, &idx) in dst.iter_mut().zip(&cur) {
                        let idx = idx as usize;
                        let rgb = palette.get(idx).copied().unwrap_or([0, 0, 0]);
                        let a = trns.get(idx).copied().unwrap_or(255);
                        *d = [rgb[0], rgb[1], rgb[2], a];
                    }
                }
                _ => return None,
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }

    Some(DecodedImage { width, height, pixels: Arc::from(pixels) })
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

const LEN_BASE: [usize; 29] =
    [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u32; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [usize; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145,
    8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] =
    [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

fn fixed_tables() -> Option<(HuffTable, HuffTable)> {
    let mut ll = [0u8; 288];
    ll[..144].fill(8);
    ll[144..256].fill(9);
    ll[256..280].fill(7);
    ll[280..288].fill(8);
    Some((HuffTable::from_lengths(&ll)?, HuffTable::from_lengths(&[5u8; 32])?))
}

fn dynamic_tables(r: &mut BitReader<'_>) -> Option<(HuffTable, HuffTable)> {
    let hlit = r.read(5)? as usize + 257;
    let hdist = r.read(5)? as usize + 1;
    let hclen = r.read(4)? as usize + 4;
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut cl = [0u8; 19];
    for i in 0..hclen {
        cl[ORDER[i]] = r.read(3)? as u8;
    }
    let cl_table = HuffTable::from_lengths(&cl)?;
    let mut lens = Vec::with_capacity(hlit + hdist);
    while lens.len() < hlit + hdist {
        match cl_table.decode(r)? {
            sym @ 0..=15 => lens.push(sym as u8),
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
    Some((HuffTable::from_lengths(&lens[..hlit])?, HuffTable::from_lengths(&lens[hlit..hlit + hdist])?))
}

fn inflate_huffman(r: &mut BitReader<'_>, out: &mut Vec<u8>, btype: u32) -> Option<()> {
    let (lit_table, dist_table) = if btype == 1 { fixed_tables()? } else { dynamic_tables(r)? };
    loop {
        let sym = lit_table.decode(r)? as usize;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Some(()),
            257..=285 => {
                let li = sym - 257;
                let length = LEN_BASE[li] + r.read(LEN_EXTRA[li])? as usize;
                let di = dist_table.decode(r)? as usize;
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
            }
            _ => return None,
        }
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
            1 | 2 => inflate_huffman(&mut r, &mut out, btype)?,
            _ => return None,
        }
        if bfinal == 1 {
            break;
        }
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Affine {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    e: f32,
    f: f32,
}

impl Affine {
    const IDENTITY: Self = Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: 0.0, f: 0.0 };

    fn translate(tx: f32, ty: f32) -> Self {
        Self { a: 1.0, b: 0.0, c: 0.0, d: 1.0, e: tx, f: ty }
    }

    fn scale(sx: f32, sy: f32) -> Self {
        Self { a: sx, b: 0.0, c: 0.0, d: sy, e: 0.0, f: 0.0 }
    }

    fn rotate(deg: f32) -> Self {
        let (sin, cos) = deg.to_radians().sin_cos();
        Self { a: cos, b: sin, c: -sin, d: cos, e: 0.0, f: 0.0 }
    }

    fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            e: self.a * rhs.e + self.c * rhs.f + self.e,
            f: self.b * rhs.e + self.d * rhs.f + self.f,
        }
    }

    fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x + self.c * y + self.e, self.b * x + self.d * y + self.f)
    }

    fn is_axis_aligned(self) -> bool {
        self.b.abs() < 1e-6 && self.c.abs() < 1e-6
    }

    fn mean_scale(self) -> f32 {
        let ux = self.a.hypot(self.b);
        let uy = self.c.hypot(self.d);
        (ux + uy) * 0.5
    }
}

fn parse_svg_transform(s: &str) -> Affine {
    let mut out = Affine::IDENTITY;
    let mut rest = s;
    while let Some(start) = rest.find(|c: char| c.is_ascii_alphabetic()) {
        rest = &rest[start..];
        let name_end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let (name, after) = rest.split_at(name_end);
        let Some(open) = after.find('(') else { break };
        let args_start = open + 1;
        let (args_str, next) = match after[args_start..].find(')') {
            Some(close) => (&after[args_start..args_start + close], &after[args_start + close + 1..]),
            None => (&after[args_start..], ""),
        };
        let args = parse_nums(args_str);
        rest = next;
        let m = match name {
            "translate" => Affine::translate(args.first().copied().unwrap_or(0.0), args.get(1).copied().unwrap_or(0.0)),
            "scale" => {
                let sx = args.first().copied().unwrap_or(1.0);
                Affine::scale(sx, args.get(1).copied().unwrap_or(sx))
            }
            "rotate" => {
                let r = Affine::rotate(args.first().copied().unwrap_or(0.0));
                if args.len() >= 3 {
                    let (cx, cy) = (args[1], args[2]);
                    Affine::translate(cx, cy).mul(r).mul(Affine::translate(-cx, -cy))
                } else {
                    r
                }
            }
            _ => Affine::IDENTITY,
        };
        out = out.mul(m);
    }
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TextAnchor {
    #[default]
    Start,
    Middle,
    End,
}

#[derive(Clone, Debug)]
struct SvgState {
    fill: Option<String>,
    stroke: Option<String>,
    stroke_width: Option<f32>,
    opacity: f32,
    transform: Affine,
    font_size: Option<f32>,
    font_family: ShapingFamily,
    font_weight: ShapingWeight,
    text_anchor: TextAnchor,
}

impl Default for SvgState {
    fn default() -> Self {
        Self {
            fill: None,
            stroke: None,
            stroke_width: None,
            opacity: 1.0,
            transform: Affine::IDENTITY,
            font_size: None,
            font_family: ShapingFamily::default(),
            font_weight: ShapingWeight::default(),
            text_anchor: TextAnchor::default(),
        }
    }
}

impl SvgState {
    fn with_attrs(&self, attrs: &str) -> Self {
        let mut next = self.clone();
        if let Some(v) = attr_val(attrs, "fill") {
            next.fill = Some(v);
        }
        if let Some(v) = attr_val(attrs, "stroke") {
            next.stroke = Some(v);
        }
        if let Some(v) = attr_f32(attrs, "stroke-width") {
            next.stroke_width = Some(v);
        }
        if let Some(v) = attr_f32(attrs, "opacity") {
            next.opacity *= v.clamp(0.0, 1.0);
        }
        if let Some(t) = attr_val(attrs, "transform") {
            next.transform = next.transform.mul(parse_svg_transform(&t));
        }
        if let Some(v) = attr_f32(attrs, "font-size") {
            next.font_size = Some(v);
        }
        if let Some(v) = attr_val(attrs, "font-family") {
            next.font_family = parse_font_family(&v);
        }
        if let Some(v) = attr_val(attrs, "font-weight") {
            next.font_weight = parse_font_weight(&v);
        }
        if let Some(v) = attr_val(attrs, "text-anchor") {
            next.text_anchor = parse_text_anchor(&v);
        }
        next
    }
}

struct SvgPaint {
    fill: Option<Color>,
    stroke: Option<Color>,
    stroke_w: f32,
}

#[allow(clippy::too_many_arguments)]
fn paint_rrect(px: &mut [u8], w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, r: f32, paint: &SvgPaint) {
    if let Some(c) = paint.fill {
        svg_fill_rrect(px, w, h, x, y, rw, rh, r, c);
    }
    if let Some(c) = paint.stroke {
        svg_stroke_rrect(px, w, h, x, y, rw, rh, r, paint.stroke_w, c);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_ellipse(px: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, rx: f32, ry: f32, paint: &SvgPaint) {
    if let Some(c) = paint.fill {
        svg_fill_ellipse(px, w, h, cx, cy, rx, ry, c);
    }
    if let Some(c) = paint.stroke {
        svg_stroke_ellipse(px, w, h, cx, cy, rx, ry, paint.stroke_w, c);
    }
}

fn paint_polygon(px: &mut [u8], w: u32, h: u32, pts: &[(f32, f32)], closed: bool, paint: &SvgPaint) {
    if pts.len() < 2 {
        return;
    }
    if let Some(c) = paint.fill {
        if closed || pts.len() >= 3 {
            svg_fill_polygon(px, w, h, pts, c);
        }
    }
    if let Some(c) = paint.stroke {
        svg_stroke_polyline(px, w, h, pts, closed, paint.stroke_w, c);
    }
}

pub fn rasterize_svg(svg: &str, target_w: u32, target_h: u32) -> Option<DecodedImage> {
    let w = target_w.max(1);
    let h = target_h.max(1);
    let (mut vx, mut vy, mut vw, mut vh) = (0.0f32, 0.0f32, w as f32, h as f32);
    let mut state = SvgState::default();
    let mut stack: Vec<SvgState> = Vec::new();

    let mut pixels = vec![0u8; (w as usize) * (h as usize) * 4];
    let mut pos = 0usize;
    let bytes = svg.as_bytes();

    while pos < bytes.len() {
        let Some(lt) = svg[pos..].find('<') else { break };
        pos += lt + 1;
        let Some(gt) = svg[pos..].find('>') else { break };
        let raw_body = svg[pos..pos + gt].trim();
        pos += gt + 1;
        if raw_body.starts_with('!') || raw_body.starts_with('?') {
            continue;
        }
        if let Some(rest) = raw_body.strip_prefix('/') {
            if rest.trim() == "g" {
                state = stack.pop().unwrap_or_default();
            }
            continue;
        }
        let self_closing = raw_body.ends_with('/');
        let tag_body = raw_body.trim_end_matches('/').trim();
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
            state = SvgState::default().with_attrs(attr_str);
            stack.clear();
            continue;
        }

        if tag == "g" {
            if !self_closing {
                stack.push(state.clone());
                state = state.with_attrs(attr_str);
            }
            continue;
        }

        let sx = w as f32 / vw.max(0.001);
        let sy = h as f32 / vh.max(0.001);
        let view = Affine::translate(-vx * sx, -vy * sy).mul(Affine::scale(sx, sy));
        let elem_transform =
            attr_val(attr_str, "transform").map(|t| parse_svg_transform(&t)).unwrap_or(Affine::IDENTITY);
        let m = view.mul(state.transform).mul(elem_transform);
        let mean_scale = m.mean_scale();
        let opacity = (state.opacity * attr_f32(attr_str, "opacity").unwrap_or(1.0)).clamp(0.0, 1.0);
        let fill = match attr_val(attr_str, "fill").or_else(|| state.fill.clone()) {
            Some(v) => parse_svg_color(&v, opacity),
            None => Some([0, 0, 0, (255.0 * opacity).round() as u8]),
        };
        let stroke =
            attr_val(attr_str, "stroke").or_else(|| state.stroke.clone()).and_then(|v| parse_svg_color(&v, opacity));
        let stroke_w = attr_f32(attr_str, "stroke-width").or(state.stroke_width).unwrap_or(1.0) * mean_scale;
        let paint = SvgPaint { fill, stroke, stroke_w };
        let map_pt = |x: f32, y: f32| -> (f32, f32) { m.apply(x, y) };

        match tag {
            "rect" => {
                let x = attr_f32(attr_str, "x").unwrap_or(0.0);
                let y = attr_f32(attr_str, "y").unwrap_or(0.0);
                let rw = attr_f32(attr_str, "width").unwrap_or(0.0);
                let rh = attr_f32(attr_str, "height").unwrap_or(0.0);
                let rx = attr_f32(attr_str, "rx").or_else(|| attr_f32(attr_str, "ry")).unwrap_or(0.0);
                if m.is_axis_aligned() {
                    let (x1, y1) = map_pt(x, y);
                    let (x2, y2) = map_pt(x + rw, y + rh);
                    let (px, py) = (x1.min(x2), y1.min(y2));
                    let (pw, ph, pr) = ((x2 - x1).abs(), (y2 - y1).abs(), rx * mean_scale);
                    paint_rrect(&mut pixels, w, h, px, py, pw, ph, pr, &paint);
                } else {
                    let corners = [map_pt(x, y), map_pt(x + rw, y), map_pt(x + rw, y + rh), map_pt(x, y + rh)];
                    paint_polygon(&mut pixels, w, h, &corners, true, &paint);
                }
            }
            "circle" => {
                let (cx, cy) = map_pt(attr_f32(attr_str, "cx").unwrap_or(0.0), attr_f32(attr_str, "cy").unwrap_or(0.0));
                let r = attr_f32(attr_str, "r").unwrap_or(0.0) * mean_scale;
                paint_ellipse(&mut pixels, w, h, cx, cy, r, r, &paint);
            }
            "ellipse" => {
                let (ucx, ucy) = (attr_f32(attr_str, "cx").unwrap_or(0.0), attr_f32(attr_str, "cy").unwrap_or(0.0));
                let (urx, ury) = (attr_f32(attr_str, "rx").unwrap_or(0.0), attr_f32(attr_str, "ry").unwrap_or(0.0));
                if m.is_axis_aligned() {
                    let (cx, cy) = map_pt(ucx, ucy);
                    paint_ellipse(&mut pixels, w, h, cx, cy, urx * m.a.abs(), ury * m.d.abs(), &paint);
                } else {
                    let pts: Vec<(f32, f32)> = (0..32)
                        .map(|i| {
                            let a = (i as f32 / 32.0) * std::f32::consts::TAU;
                            map_pt(ucx + urx * a.cos(), ucy + ury * a.sin())
                        })
                        .collect();
                    paint_polygon(&mut pixels, w, h, &pts, true, &paint);
                }
            }
            "line" => {
                if let Some(c) = stroke {
                    let p0 = map_pt(attr_f32(attr_str, "x1").unwrap_or(0.0), attr_f32(attr_str, "y1").unwrap_or(0.0));
                    let p1 = map_pt(attr_f32(attr_str, "x2").unwrap_or(0.0), attr_f32(attr_str, "y2").unwrap_or(0.0));
                    svg_stroke_segment(&mut pixels, w, h, p0, p1, stroke_w, c);
                }
            }
            "polygon" | "polyline" => {
                if let Some(pts_str) = attr_val(attr_str, "points") {
                    let pts: Vec<(f32, f32)> =
                        parse_nums(&pts_str).as_chunks::<2>().0.iter().map(|p| map_pt(p[0], p[1])).collect();
                    paint_polygon(&mut pixels, w, h, &pts, tag == "polygon", &paint);
                }
            }
            "path" => {
                if let Some(d) = attr_val(attr_str, "d") {
                    for (pts, closed) in parse_svg_path(&d) {
                        let mapped: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| map_pt(x, y)).collect();
                        paint_polygon(&mut pixels, w, h, &mapped, closed, &paint);
                    }
                }
            }
            "text" => {
                if self_closing {
                    continue;
                }
                let (raw, next_pos) = match svg[pos..].find("</text>") {
                    Some(end) => (&svg[pos..pos + end], pos + end + "</text>".len()),
                    None => (&svg[pos..], bytes.len()),
                };
                pos = next_pos;
                let content = collapse_svg_whitespace(&decode_svg_entities(&strip_svg_tags(raw)));
                if content.is_empty() {
                    continue;
                }
                if let Some(c) = fill {
                    let font_size = attr_f32(attr_str, "font-size").or(state.font_size).unwrap_or(16.0);
                    let style = ShapingStyle {
                        family: attr_val(attr_str, "font-family")
                            .map(|v| parse_font_family(&v))
                            .unwrap_or(state.font_family),
                        weight: attr_val(attr_str, "font-weight")
                            .map(|v| parse_font_weight(&v))
                            .unwrap_or(state.font_weight),
                    };
                    let anchor =
                        attr_val(attr_str, "text-anchor").map(|v| parse_text_anchor(&v)).unwrap_or(state.text_anchor);
                    draw_svg_text(
                        &mut pixels,
                        w,
                        h,
                        &content,
                        attr_f32(attr_str, "x").unwrap_or(0.0),
                        attr_f32(attr_str, "y").unwrap_or(0.0),
                        font_size,
                        anchor,
                        style,
                        m,
                        c,
                    );
                }
            }
            _ => {}
        }
    }

    Some(DecodedImage { width: w, height: h, pixels: Arc::from(pixels) })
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
    attr_val(attrs, name)?.trim().trim_end_matches("px").parse::<f32>().ok()
}

fn scan_f32(s: &str, i: &mut usize) -> Option<f32> {
    let b = s.as_bytes();
    let start = *i;
    if matches!(b[*i], b'-' | b'+') {
        *i += 1;
    }
    let mut seen_dot = false;
    while *i < b.len() {
        match b[*i] {
            b'0'..=b'9' => *i += 1,
            b'.' if !seen_dot => {
                seen_dot = true;
                *i += 1;
            }
            _ => break,
        }
    }
    s[start..*i].parse::<f32>().ok()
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
        if let Some(v) = scan_f32(s, &mut i) {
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
            let byte =
                |hi: u8, lo: u8| Some(((hi as char).to_digit(16)? as u8) * 16 + ((lo as char).to_digit(16)? as u8));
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

fn parse_font_family(s: &str) -> ShapingFamily {
    let t = s.trim().trim_matches(|c| c == '\'' || c == '"').to_ascii_lowercase();
    if t.contains("mono") || t.contains("courier") || t.contains("consolas") {
        ShapingFamily::Monospace
    } else {
        ShapingFamily::SansSerif
    }
}

fn parse_font_weight(s: &str) -> ShapingWeight {
    let t = s.trim().to_ascii_lowercase();
    match t.as_str() {
        "bold" | "bolder" => ShapingWeight::Bold,
        _ => match t.parse::<u32>() {
            Ok(n) if n >= 600 => ShapingWeight::Bold,
            _ => ShapingWeight::Normal,
        },
    }
}

fn parse_text_anchor(s: &str) -> TextAnchor {
    match s.trim().to_ascii_lowercase().as_str() {
        "middle" => TextAnchor::Middle,
        "end" => TextAnchor::End,
        _ => TextAnchor::Start,
    }
}

fn strip_svg_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let after = &rest[lt..];
        match after.find('>') {
            Some(gt) => rest = &after[gt + 1..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_svg_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';') else {
            out.push_str(&rest[amp..]);
            return out;
        };
        let entity = &after[..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16).ok().and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => entity[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn collapse_svg_whitespace(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut pending_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
    out
}

fn baseline_offset(font_size: f32) -> f32 {
    let fs = font_size.max(6.0);
    let lh = apus_text::line_height(fs);
    ((lh + 0.828125 * fs) * 0.5).trunc()
}

#[allow(clippy::too_many_arguments)]
fn draw_svg_text(
    pixels: &mut [u8],
    w: u32,
    h: u32,
    text: &str,
    x: f32,
    y: f32,
    font_size: f32,
    anchor: TextAnchor,
    style: ShapingStyle,
    m: Affine,
    color: Color,
) {
    if text.is_empty() || font_size <= 0.0 || color[3] == 0 {
        return;
    }
    let mean_scale = m.mean_scale();
    if !mean_scale.is_finite() || mean_scale <= 0.0 {
        return;
    }
    let (tx, ty) = m.apply(x, y);
    let fs = (font_size * mean_scale).max(6.0);
    let shaped = apus_text::shape_text_styled(text, fs, None, ShapingAlign::Start, 1.0, style);
    let anchor_shift = match anchor {
        TextAnchor::Start => 0.0,
        TextAnchor::Middle => -shaped.width * 0.5,
        TextAnchor::End => -shaped.width,
    };
    let ox = tx + anchor_shift;
    let oy = ty - baseline_offset(fs);
    for g in &shaped.glyphs {
        let bx = (ox + g.x).round() as i32;
        let by = (oy + g.y).round() as i32;
        let gw = g.width as usize;
        for row in 0..g.height as usize {
            let py = by + row as i32;
            if py < 0 || py as u32 >= h {
                continue;
            }
            let mask_row = &g.pixels[row * gw..(row + 1) * gw];
            for (col, &mask) in mask_row.iter().enumerate() {
                if mask == 0 {
                    continue;
                }
                let px = bx + col as i32;
                if px < 0 || px as u32 >= w {
                    continue;
                }
                let alpha = ((mask as u16 * color[3] as u16 + 127) / 255) as u8;
                blend_px(pixels, w, h, px, py, color, alpha);
            }
        }
    }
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
        scan_f32(d, i)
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
            b'M' | b'm' | b'L' | b'l' => {
                if matches!(cmd, b'M' | b'm') && !cur_pts.is_empty() {
                    subpaths.push((std::mem::take(&mut cur_pts), false));
                }
                let (Some(x), Some(y)) = (next_num(&mut i), next_num(&mut i)) else { break };
                if cmd.is_ascii_lowercase() {
                    cx += x;
                    cy += y;
                } else {
                    cx = x;
                    cy = y;
                }
                if matches!(cmd, b'M' | b'm') {
                    (sx, sy) = (cx, cy);
                    cmd = if cmd == b'm' { b'l' } else { b'L' };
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
                let (Some(x1), Some(y1), Some(x2), Some(y2)) =
                    (next_num(&mut i), next_num(&mut i), next_num(&mut i), next_num(&mut i))
                else {
                    break;
                };
                let (p1x, p1y, p2x, p2y) =
                    if cmd == b'q' { (cx + x1, cy + y1, cx + x2, cy + y2) } else { (x1, y1, x2, y2) };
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
                        u * u * u * cx + 3.0 * u * u * t * p1x + 3.0 * u * t * t * p2x + t * t * t * p3x,
                        u * u * u * cy + 3.0 * u * u * t * p1y + 3.0 * u * t * t * p2y + t * t * t * p3y,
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

fn clamp_grid(x0: f32, x1: f32, y0: f32, y1: f32, pad: i32, w: u32, h: u32) -> (i32, i32, i32, i32) {
    (
        (x0.floor() as i32 - pad).max(0),
        (x1.ceil() as i32 + pad).min(w as i32),
        (y0.floor() as i32 - pad).max(0),
        (y1.ceil() as i32 + pad).min(h as i32),
    )
}

fn rasterize_coverage(
    px: &mut [u8],
    w: u32,
    h: u32,
    bounds: (i32, i32, i32, i32),
    c: Color,
    dist: impl Fn(f32, f32) -> f32,
) {
    let (x0, x1, y0, y1) = bounds;
    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        for gx in x0..x1 {
            let cov = (0.5 - dist(gx as f32 + 0.5, fy)).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_px(px, w, h, gx, py, c, (c[3] as f32 * cov + 0.5) as u8);
            }
        }
    }
}

fn rrect_geom(x: f32, y: f32, rw: f32, rh: f32, r: f32) -> (f32, f32, f32, f32, f32) {
    let r = r.max(0.0).min(rw * 0.5).min(rh * 0.5);
    (x + rw * 0.5, y + rh * 0.5, rw * 0.5, rh * 0.5, r)
}

#[allow(clippy::too_many_arguments)]
fn svg_fill_rrect(px: &mut [u8], w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, r: f32, c: Color) {
    let (cx, cy, hx, hy, r) = rrect_geom(x, y, rw, rh, r);
    let bounds = clamp_grid(x, x + rw, y, y + rh, 0, w, h);
    rasterize_coverage(px, w, h, bounds, c, |fx, fy| sdf_rrect(fx, fy, cx, cy, hx, hy, r));
}

#[allow(clippy::too_many_arguments)]
fn svg_stroke_rrect(px: &mut [u8], w: u32, h: u32, x: f32, y: f32, rw: f32, rh: f32, r: f32, sw: f32, c: Color) {
    let half = (sw * 0.5).max(0.5);
    let (cx, cy, hx, hy, r) = rrect_geom(x, y, rw, rh, r);
    let pad = half.ceil() as i32 + 1;
    let bounds = clamp_grid(x, x + rw, y, y + rh, pad, w, h);
    rasterize_coverage(px, w, h, bounds, c, |fx, fy| sdf_rrect(fx, fy, cx, cy, hx, hy, r).abs() - half);
}

#[allow(clippy::too_many_arguments)]
fn svg_fill_ellipse(px: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, rx: f32, ry: f32, c: Color) {
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let bounds = clamp_grid(cx - rx, cx + rx, cy - ry, cy + ry, 1, w, h);
    let min_r = rx.min(ry);
    rasterize_coverage(px, w, h, bounds, c, |fx, fy| (((fx - cx) / rx).hypot((fy - cy) / ry) - 1.0) * min_r);
}

#[allow(clippy::too_many_arguments)]
fn svg_stroke_ellipse(px: &mut [u8], w: u32, h: u32, cx: f32, cy: f32, rx: f32, ry: f32, sw: f32, c: Color) {
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let half = (sw * 0.5).max(0.5);
    let (ext_x, ext_y) = (rx + half + 1.0, ry + half + 1.0);
    let bounds = clamp_grid(cx - ext_x, cx + ext_x, cy - ext_y, cy + ext_y, 0, w, h);
    let min_r = rx.min(ry);
    rasterize_coverage(px, w, h, bounds, c, |fx, fy| {
        ((((fx - cx) / rx).hypot((fy - cy) / ry) - 1.0) * min_r).abs() - half
    });
}

fn svg_stroke_segment(px: &mut [u8], w: u32, h: u32, a: (f32, f32), b: (f32, f32), sw: f32, c: Color) {
    let half = (sw * 0.5).max(0.5);
    let pad = half + 1.0;
    let bounds = clamp_grid(a.0.min(b.0) - pad, a.0.max(b.0) + pad, a.1.min(b.1) - pad, a.1.max(b.1) + pad, 0, w, h);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = (dx * dx + dy * dy).max(1e-6);
    rasterize_coverage(px, w, h, bounds, c, |fx, fy| {
        let t = (((fx - a.0) * dx + (fy - a.1) * dy) / len2).clamp(0.0, 1.0);
        (fx - (a.0 + dx * t)).hypot(fy - (a.1 + dy * t)) - half
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel_at(img: &DecodedImage, x: u32, y: u32) -> Color {
        let i = ((y * img.width + x) * 4) as usize;
        [img.pixels[i], img.pixels[i + 1], img.pixels[i + 2], img.pixels[i + 3]]
    }

    #[test]
    fn svg_text_renders_fill_and_entities() {
        let svg = r##"<svg viewBox="0 0 64 64"><text x="8" y="32" font-size="24" fill="#ff0000">&#65;</text></svg>"##;
        let img = rasterize_svg(svg, 64, 64).unwrap();
        let (mut lit, mut outside) = (0usize, 0usize);
        for y in 0..64 {
            for x in 0..64 {
                let px = pixel_at(&img, x, y);
                if px[3] > 0 {
                    if (8..40).contains(&x) && (4..36).contains(&y) {
                        lit += 1;
                        assert_eq!([px[0], px[1], px[2]], [255, 0, 0]);
                    } else {
                        outside += 1;
                    }
                }
            }
        }
        assert!(lit > 20, "expected glyph pixels, got {lit}");
        assert_eq!(outside, 0, "expected no glyph pixels outside text box");

        assert_eq!(
            decode_svg_entities("a &amp; &lt;b&gt; &quot;c&quot; &#39;d&#39; &#65;&#x42;"),
            "a & <b> \"c\" 'd' AB"
        );
        assert_eq!(strip_svg_tags("A<tspan>B</tspan>C"), "ABC");
        assert_eq!(collapse_svg_whitespace("  A \n\t B  "), "A B");
    }

    #[test]
    fn svg_text_anchor_middle_centers_glyphs() {
        let render = |anchor: &str| {
            let svg = format!(
                r##"<svg viewBox="0 0 64 64"><text x="32" y="32" font-size="24" fill="#ffffff"{anchor}>AA</text></svg>"##
            );
            rasterize_svg(&svg, 64, 64).unwrap()
        };
        let center_x = |img: &DecodedImage| -> f32 {
            let (mut min_x, mut max_x, mut n) = (u32::MAX, 0u32, 0u32);
            for y in 0..img.height {
                for x in 0..img.width {
                    if pixel_at(img, x, y)[3] > 0 {
                        min_x = min_x.min(x);
                        max_x = max_x.max(x);
                        n += 1;
                    }
                }
            }
            assert!(n > 0);
            (min_x + max_x) as f32 * 0.5
        };
        let start = render("");
        let middle = render(r#" text-anchor="middle""#);
        let end = render(r#" text-anchor="end""#);
        let start_c = center_x(&start);
        let middle_c = center_x(&middle);
        let end_c = center_x(&end);
        assert!((middle_c - 32.0).abs() <= 4.0, "middle center {middle_c}");
        assert!(start_c > middle_c + 8.0, "start {start_c} vs middle {middle_c}");
        assert!(middle_c > end_c + 8.0, "middle {middle_c} vs end {end_c}");
    }

    #[test]
    fn svg_text_inherits_group_fill_and_transform() {
        let red = rasterize_svg(
            r##"<svg viewBox="0 0 64 64"><g fill="#ff0000"><text x="8" y="32" font-size="24">A</text></g></svg>"##,
            64,
            64,
        )
        .unwrap();
        let red_pixels = red
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] > 0 && px[0] == 255 && px[1] == 0 && px[2] == 0)
            .count();
        assert!(red_pixels > 20, "expected inherited red fill, got {red_pixels}");

        let base = rasterize_svg(
            r##"<svg viewBox="0 0 64 64"><text x="8" y="24" font-size="20" fill="#00ff00">A</text></svg>"##,
            64,
            64,
        )
        .unwrap();
        let moved = rasterize_svg(
            r##"<svg viewBox="0 0 64 64"><g transform="translate(16,8)"><text x="8" y="24" font-size="20" fill="#00ff00">A</text></g></svg>"##,
            64,
            64,
        )
        .unwrap();
        let bbox = |img: &DecodedImage| -> (u32, u32, u32, u32) {
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
            for y in 0..img.height {
                for x in 0..img.width {
                    if pixel_at(img, x, y)[3] > 0 {
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x);
                        y1 = y1.max(y);
                    }
                }
            }
            (x0, y0, x1, y1)
        };
        let (bx0, by0, bx1, by1) = bbox(&base);
        let (mx0, my0, mx1, my1) = bbox(&moved);
        assert_eq!((mx0 - bx0, my0 - by0), (16, 8));
        assert_eq!((mx1 - bx1, my1 - by1), (16, 8));

        let via_transform = rasterize_svg(
            r##"<svg viewBox="0 0 64 64"><g transform="translate(4,4) scale(2)"><text x="0" y="12" font-size="10" fill="#00ff00">A</text></g></svg>"##,
            64,
            64,
        )
        .unwrap();
        let direct = rasterize_svg(
            r##"<svg viewBox="0 0 64 64"><text x="4" y="28" font-size="20" fill="#00ff00">A</text></svg>"##,
            64,
            64,
        )
        .unwrap();
        assert_eq!(via_transform.pixels, direct.pixels);
    }

    #[test]
    fn svg_text_font_attributes_map_to_shaping_style() {
        assert_eq!(parse_font_family("sans-serif"), ShapingFamily::SansSerif);
        assert_eq!(parse_font_family("'Courier New'"), ShapingFamily::Monospace);
        assert_eq!(parse_font_family("monospace"), ShapingFamily::Monospace);
        assert_eq!(parse_font_weight("normal"), ShapingWeight::Normal);
        assert_eq!(parse_font_weight("400"), ShapingWeight::Normal);
        assert_eq!(parse_font_weight("bold"), ShapingWeight::Bold);
        assert_eq!(parse_font_weight("700"), ShapingWeight::Bold);
        assert_eq!(parse_text_anchor("start"), TextAnchor::Start);
        assert_eq!(parse_text_anchor("middle"), TextAnchor::Middle);
        assert_eq!(parse_text_anchor("end"), TextAnchor::End);
    }

    fn base64_encode(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(TABLE[((n >> 18) & 63) as usize] as char);
            out.push(TABLE[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
            out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
        }
        out
    }

    #[test]
    fn data_urls_decode_base64_png_and_svg() {
        assert_eq!(base64_decode("").unwrap(), b"");
        assert_eq!(base64_decode("SGVsbG8=").unwrap(), b"Hello");
        assert_eq!(base64_decode("Zm9v\nYmFy").unwrap(), b"foobar");
        assert!(base64_decode("!!!!").is_none());

        let mut fb = crate::Framebuffer::new(2, 2);
        fb.pixels[0..4].copy_from_slice(&[255, 0, 0, 255]);
        fb.pixels[12..16].copy_from_slice(&[0, 0, 255, 128]);
        let png = crate::encode_png(&fb);
        let png_url = format!("data:image/png;base64,{}", base64_encode(&png));
        let img = load_image(&png_url, 2, 2).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(pixel_at(&img, 0, 0), [255, 0, 0, 255]);
        assert_eq!(pixel_at(&img, 1, 1), [0, 0, 255, 128]);

        let svg = r##"<svg viewBox="0 0 8 8"><rect width="8" height="8" fill="#22c55e"/></svg>"##;
        let svg_url = format!("data:image/svg+xml;base64,{}", base64_encode(svg.as_bytes()));
        let img = load_image(&svg_url, 8, 8).unwrap();
        assert_eq!((img.width, img.height), (8, 8));
        assert_eq!(pixel_at(&img, 4, 4), [34, 197, 94, 255]);
    }

    #[test]
    fn svg_polyline_strokes_segments() {
        let svg = r##"<svg viewBox="0 0 16 16" fill="none" stroke="#ff0000" stroke-width="2"><polyline points="2,2 14,2 14,14"/></svg>"##;
        let img = rasterize_svg(svg, 16, 16).unwrap();
        assert_eq!(pixel_at(&img, 8, 2), [255, 0, 0, 255]);
        assert_eq!(pixel_at(&img, 14, 8), [255, 0, 0, 255]);
        assert_eq!(pixel_at(&img, 8, 8)[3], 0);
    }

    #[test]
    fn svg_polygon_fills_and_strokes() {
        let svg = r##"<svg viewBox="0 0 16 16"><polygon points="2,14 8,2 14,14" fill="#00ff00" stroke="#0000ff" stroke-width="1"/></svg>"##;
        let img = rasterize_svg(svg, 16, 16).unwrap();
        assert_eq!(pixel_at(&img, 8, 10), [0, 255, 0, 255]);
        assert_eq!(pixel_at(&img, 2, 2)[3], 0);
        let blue = img.pixels.as_chunks::<4>().0.iter().filter(|px| px[2] > 128 && px[0] < 64).count();
        assert!(blue > 4, "expected stroke pixels, got {blue}");
    }

    #[test]
    fn svg_group_inherits_attributes() {
        let svg = r##"<svg viewBox="0 0 16 16"><g fill="#ff0000" opacity="0.5"><rect x="2" y="2" width="12" height="12"/></g><rect x="0" y="0" width="2" height="2" fill="#00ff00"/></svg>"##;
        let img = rasterize_svg(svg, 16, 16).unwrap();
        assert_eq!(pixel_at(&img, 8, 8), [255, 0, 0, 128]);
        assert_eq!(pixel_at(&img, 0, 0), [0, 255, 0, 255]);
    }

    #[test]
    fn svg_transform_translates_and_scales_rect() {
        let svg = r##"<svg viewBox="0 0 16 16"><rect x="0" y="0" width="4" height="4" fill="#ff0000" transform="translate(8,4)"/></svg>"##;
        let img = rasterize_svg(svg, 16, 16).unwrap();
        assert_eq!(pixel_at(&img, 10, 6), [255, 0, 0, 255]);
        assert_eq!(pixel_at(&img, 1, 1)[3], 0);

        let composed = r##"<svg viewBox="0 0 16 16"><g transform="translate(4,4)"><rect x="0" y="0" width="2" height="2" fill="#00ff00" transform="scale(2)"/></g></svg>"##;
        let img = rasterize_svg(composed, 16, 16).unwrap();
        assert_eq!(pixel_at(&img, 5, 5), [0, 255, 0, 255]);
        assert_eq!(pixel_at(&img, 3, 3)[3], 0);
    }
}
