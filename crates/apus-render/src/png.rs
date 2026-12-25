use std::sync::Arc;

use crate::media::DecodedImage;
use crate::{Framebuffer, PixelFormat};

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if (c & 1) != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// CRC-32 (IEEE 802.3, reflected polynomial 0xEDB88320).
pub struct Crc32 {
    state: u32,
}

impl Crc32 {
    pub fn new() -> Self {
        Self { state: 0xFFFF_FFFF }
    }

    pub fn update(&mut self, data: &[u8]) {
        let mut s = self.state;
        for &b in data {
            s = CRC32_TABLE[((s ^ b as u32) & 0xFF) as usize] ^ (s >> 8);
        }
        self.state = s;
    }

    pub fn finish(self) -> u32 {
        !self.state
    }
}

impl Default for Crc32 {
    fn default() -> Self {
        Self::new()
    }
}

/// Adler-32 checksum as used by zlib.
pub fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &byte in chunk {
            a += byte as u32;
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = Crc32::new();
    crc.update(kind);
    crc.update(data);
    out.extend_from_slice(&crc.finish().to_be_bytes());
}

/// Encodes an RGBA8 or BGRA8 framebuffer as a PNG file (color type 6, 8-bit, no interlace).
pub fn encode_png(fb: &Framebuffer) -> Vec<u8> {
    let mut out = Vec::with_capacity(fb.pixels.len() + fb.height as usize + 128);
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&fb.width.to_be_bytes());
    ihdr.extend_from_slice(&fb.height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    write_chunk(&mut out, b"IHDR", &ihdr);

    let row_len = fb.width as usize * 4;
    let mut raw = Vec::with_capacity((row_len + 1) * fb.height as usize);
    for y in 0..fb.height as usize {
        raw.push(0);
        let row = &fb.pixels[y * row_len..(y + 1) * row_len];
        match fb.format {
            PixelFormat::Rgba => raw.extend_from_slice(row),
            PixelFormat::Bgra => {
                for px in row.as_chunks::<4>().0 {
                    raw.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            }
        }
    }
    let mut zlib = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut offset = 0;
    loop {
        let len = (raw.len() - offset).min(65535);
        let final_block = offset + len == raw.len();
        zlib.push(u8::from(final_block));
        zlib.extend_from_slice(&(len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
        if final_block {
            break;
        }
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    write_chunk(&mut out, b"IDAT", &zlib);
    write_chunk(&mut out, b"IEND", &[]);
    out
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

    fn read_u16_aligned(&mut self) -> Option<u16> {
        let drop = self.bits & 7;
        self.buf >>= drop;
        self.bits -= drop;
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
