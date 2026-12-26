use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, Mutex};

mod gsub;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GlyphPoint {
    pub x: f32,
    pub y: f32,
    pub on_curve: bool,
}

pub(crate) struct Outline {
    pub contours: Vec<Vec<GlyphPoint>>,
}

pub(crate) struct Font {
    data: Arc<[u8]>,
    units_per_em: f32,
    ascent: i16,
    descent: i16,
    number_of_hmetrics: u16,
    index_to_loc_format: i16,
    num_glyphs: u16,
    cmap_subtable: usize,
    gsub: Option<Range<usize>>,
    kern_subtable: Option<usize>,
    loca_offset: usize,
    glyf: Range<usize>,
    glyph_file: Option<Mutex<File>>,
    hmtx_offset: usize,
}

fn u16_at(d: &[u8], off: usize) -> Option<u16> {
    d.get(off..off + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn i16_at(d: &[u8], off: usize) -> Option<i16> {
    u16_at(d, off).map(|v| v as i16)
}

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn f2dot14_at(d: &[u8], off: usize) -> Option<f32> {
    i16_at(d, off).map(|v| v as f32 / 16384.0)
}

const STREAM_THRESHOLD: usize = 2 * 1024 * 1024;
const MAX_METADATA: usize = 16 * 1024 * 1024;
const MAX_GLYPH: usize = 1024 * 1024;

struct Directory(Vec<([u8; 4], Range<usize>)>);

fn read_at(reader: &mut (impl Read + Seek), offset: usize, bytes: &mut [u8]) -> Option<()> {
    reader.seek(SeekFrom::Start(offset as u64)).ok()?;
    reader.read_exact(bytes).ok()
}

impl Directory {
    fn read(reader: &mut (impl Read + Seek), len: usize, face: usize) -> Option<Self> {
        let mut header = [0; 12];
        read_at(reader, 0, &mut header)?;
        if &header[..4] == b"ttcf" {
            if face >= u32_at(&header, 8)? as usize {
                return None;
            }
            let mut offset = [0; 4];
            read_at(reader, face.checked_mul(4)?.checked_add(12)?, &mut offset)?;
            read_at(reader, u32::from_be_bytes(offset) as usize, &mut header)?;
        }
        if header[..4] != [0, 1, 0, 0] && &header[..4] != b"true" {
            return None;
        }
        let mut records = vec![0; u16_at(&header, 4)? as usize * 16];
        reader.read_exact(&mut records).ok()?;
        let mut tables = Vec::new();
        for record in records.as_chunks::<16>().0 {
            let tag: [u8; 4] = record[..4].try_into().ok()?;
            if !matches!(&tag, b"head" | b"maxp" | b"hhea" | b"hmtx" | b"loca" | b"glyf" | b"cmap" | b"kern" | b"GSUB")
            {
                continue;
            }
            let start = u32_at(record, 8)? as usize;
            let end = start.checked_add(u32_at(record, 12)? as usize)?;
            if end > len || tables.iter().any(|(name, _)| *name == tag) {
                return None;
            }
            tables.push((tag, start..end));
        }
        Some(Self(tables))
    }

    fn table(&self, tag: &[u8; 4]) -> Option<Range<usize>> {
        self.0.iter().find(|(name, _)| name == tag).map(|(_, range)| range.clone())
    }
}

impl Font {
    pub fn open(path: &Path, face: usize) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let len = usize::try_from(file.metadata().ok()?.len()).ok()?;
        if len < STREAM_THRESHOLD {
            let mut data = vec![0; len];
            file.read_exact(&mut data).ok()?;
            return Self::parse(data.into(), face);
        }
        Self::from_file(file, len, face)
    }

    fn from_file(mut file: File, len: usize, face: usize) -> Option<Self> {
        let mut dir = Directory::read(&mut file, len, face)?;
        let mut data = Vec::new();
        for (tag, range) in &mut dir.0 {
            if tag == b"glyf" {
                continue;
            }
            let start = data.len();
            let end = start.checked_add(range.len())?;
            if end > MAX_METADATA {
                return None;
            }
            data.resize(end, 0);
            read_at(&mut file, range.start, &mut data[start..])?;
            *range = start..end;
        }
        Self::from_tables(data.into(), dir, Some(Mutex::new(file)))
    }

    pub fn parse(data: Arc<[u8]>, face: usize) -> Option<Self> {
        let dir = Directory::read(&mut Cursor::new(&*data), data.len(), face)?;
        Self::from_tables(data, dir, None)
    }

    fn from_tables(data: Arc<[u8]>, dir: Directory, glyph_file: Option<Mutex<File>>) -> Option<Self> {
        let d = &data[..];
        let find_table = |name: &[u8; 4]| Some(dir.table(name)?.start);
        let gsub = dir.table(b"GSUB");
        let head = find_table(b"head")?;
        let maxp = find_table(b"maxp")?;
        let hhea = find_table(b"hhea")?;
        let hmtx = find_table(b"hmtx")?;
        let loca = dir.table(b"loca")?;
        let glyf = dir.table(b"glyf")?;

        let units_per_em = u16_at(d, head + 18)? as f32;
        if units_per_em <= 0.0 {
            return None;
        }
        let index_to_loc_format = i16_at(d, head + 50)?;
        let num_glyphs = u16_at(d, maxp + 4)?;
        let stride = match index_to_loc_format {
            0 => 2,
            1 => 4,
            _ => return None,
        };
        if loca.len() < (num_glyphs as usize + 1) * stride {
            return None;
        }
        let ascent = i16_at(d, hhea + 4)?;
        let descent = i16_at(d, hhea + 6)?;
        let number_of_hmetrics = u16_at(d, hhea + 34)?;

        let cmap = find_table(b"cmap")?;
        let num_subtables = u16_at(d, cmap + 2)? as usize;
        let mut cmap_subtable = None;
        let mut best_score = 0u8;
        for i in 0..num_subtables {
            let rec = cmap + 4 + i * 8;
            let platform = u16_at(d, rec)?;
            let encoding = u16_at(d, rec + 2)?;
            let sub = cmap + u32_at(d, rec + 4)? as usize;
            let format = u16_at(d, sub)?;
            let score = match (platform, encoding, format) {
                (3, 10, 12) | (0, 4, 12) | (0, 6, 12) => 3,
                (3, 1, 4) | (0, 3, 4) | (0, 0, 4) => 2,
                (3, 1, 12) => 2,
                _ => continue,
            };
            if score > best_score && sub < d.len() {
                best_score = score;
                cmap_subtable = Some(sub);
            }
        }
        let cmap_subtable = cmap_subtable?;

        let kern_subtable = find_table(b"kern").and_then(|k| {
            let n = u16_at(d, k + 2)? as usize;
            let mut off = k + 4;
            for _ in 0..n {
                let len = u16_at(d, off + 2)? as usize;
                let coverage = u16_at(d, off + 4)?;
                if coverage & 0xFF00 == 0 && coverage & 0x0001 != 0 {
                    return Some(off + 6);
                }
                if len == 0 {
                    return None;
                }
                off += len;
            }
            None
        });

        Some(Self {
            data,
            units_per_em,
            ascent,
            descent,
            number_of_hmetrics,
            index_to_loc_format,
            num_glyphs,
            cmap_subtable,
            gsub,
            kern_subtable,
            loca_offset: loca.start,
            glyf,
            glyph_file,
            hmtx_offset: hmtx,
        })
    }

    pub fn units_per_em(&self) -> f32 {
        self.units_per_em
    }

    pub fn ascent(&self) -> f32 {
        self.ascent as f32 / self.units_per_em
    }

    pub fn descent(&self) -> f32 {
        self.descent as f32 / self.units_per_em
    }

    pub fn glyph_index(&self, ch: char) -> u16 {
        let code = ch as u32;
        let d: &[u8] = &self.data[..];
        let sub = self.cmap_subtable;
        let format = u16_at(d, sub).unwrap_or(0);
        match format {
            4 => {
                if code >= 0x10000 {
                    return 0;
                }
                let seg_count_x2 = u16_at(d, sub + 6).unwrap_or(0) as usize;
                if seg_count_x2 < 2 {
                    return 0;
                }
                let seg_count = seg_count_x2 / 2;
                let end_codes = sub + 14;
                let start_codes = end_codes + seg_count_x2 + 2;
                let id_deltas = start_codes + seg_count_x2;
                let id_range_offsets = id_deltas + seg_count_x2;
                for i in 0..seg_count {
                    let end = u16_at(d, end_codes + i * 2).unwrap_or(0) as u32;
                    if code <= end {
                        let start = u16_at(d, start_codes + i * 2).unwrap_or(0) as u32;
                        if code < start {
                            return 0;
                        }
                        let delta = u16_at(d, id_deltas + i * 2).unwrap_or(0);
                        let ro = u16_at(d, id_range_offsets + i * 2).unwrap_or(0) as usize;
                        if ro == 0 {
                            return (code as u16).wrapping_add(delta);
                        }
                        let glyph_addr = id_range_offsets + i * 2 + ro + ((code - start) as usize) * 2;
                        let gid = u16_at(d, glyph_addr).unwrap_or(0);
                        if gid == 0 {
                            return 0;
                        }
                        return gid.wrapping_add(delta);
                    }
                }
                0
            }
            12 => {
                let n_groups = u32_at(d, sub + 12).unwrap_or(0);
                let mut lo = 0u32;
                let mut hi = n_groups;
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    let g = sub + 16 + (mid as usize) * 12;
                    let start = u32_at(d, g).unwrap_or(0);
                    let end = u32_at(d, g + 4).unwrap_or(0);
                    if code < start {
                        hi = mid;
                    } else if code > end {
                        lo = mid + 1;
                    } else {
                        let start_glyph = u32_at(d, g + 8).unwrap_or(0);
                        return (start_glyph + (code - start)) as u16;
                    }
                }
                0
            }
            _ => 0,
        }
    }

    pub fn has_glyph(&self, ch: char) -> bool {
        self.glyph_index(ch) != 0 || ch == '\0' || ch == ' '
    }

    pub fn advance_width(&self, glyph_id: u16) -> f32 {
        if glyph_id >= self.num_glyphs || self.number_of_hmetrics == 0 {
            return 0.0;
        }
        let idx = (glyph_id as usize).min(self.number_of_hmetrics as usize - 1);
        u16_at(&self.data[..], self.hmtx_offset + idx * 4).unwrap_or(0) as f32 / self.units_per_em
    }

    pub fn kerning(&self, left: u16, right: u16) -> f32 {
        let Some(mut off) = self.kern_subtable else {
            return 0.0;
        };
        let d: &[u8] = &self.data[..];
        let n_pairs = u16_at(d, off + 6).unwrap_or(0) as usize;
        off += 14;
        let key = ((left as u32) << 16) | right as u32;
        let mut lo = 0usize;
        let mut hi = n_pairs;
        while lo < hi {
            let mid = (lo + hi) / 2;
            let rec = off + mid * 6;
            let k = u32_at(d, rec).unwrap_or(0);
            if key < k {
                hi = mid;
            } else if key > k {
                lo = mid + 1;
            } else {
                return i16_at(d, rec + 4).unwrap_or(0) as f32 / self.units_per_em;
            }
        }
        0.0
    }

    fn glyph_range(&self, glyph_id: u16) -> Option<(usize, usize)> {
        if glyph_id >= self.num_glyphs {
            return None;
        }
        let d: &[u8] = &self.data[..];
        let gid = glyph_id as usize;
        if self.index_to_loc_format == 1 {
            let s = u32_at(d, self.loca_offset + gid * 4)? as usize;
            let e = u32_at(d, self.loca_offset + (gid + 1) * 4)? as usize;
            Some((s, e))
        } else {
            let s = (u16_at(d, self.loca_offset + gid * 2)? as usize) * 2;
            let e = (u16_at(d, self.loca_offset + (gid + 1) * 2)? as usize) * 2;
            Some((s, e))
        }
    }

    pub fn outline(&self, glyph_id: u16) -> Option<Outline> {
        self.outline_depth(glyph_id, 0)
    }

    fn outline_depth(&self, glyph_id: u16, depth: u32) -> Option<Outline> {
        if depth > 8 {
            return None;
        }
        let (start, end) = self.glyph_range(glyph_id)?;
        let len = end.checked_sub(start)?;
        if end > self.glyf.len() || len > MAX_GLYPH {
            return None;
        }
        if len == 0 {
            return Some(Outline { contours: Vec::new() });
        }
        let offset = self.glyf.start + start;
        let mut bytes;
        let d = if let Some(file) = &self.glyph_file {
            bytes = vec![0; len];
            read_at(&mut *file.lock().ok()?, offset, &mut bytes)?;
            &bytes[..]
        } else {
            self.data.get(offset..offset + len)?
        };
        let n_contours = i16_at(d, 0)?;
        if n_contours >= 0 {
            Self::simple_outline(d, n_contours as usize)
        } else {
            self.composite_outline(d, depth)
        }
    }

    fn simple_outline(d: &[u8], n_contours: usize) -> Option<Outline> {
        let mut end_pts = Vec::with_capacity(n_contours);
        for i in 0..n_contours {
            end_pts.push(u16_at(d, 10 + i * 2)? as usize);
        }
        let num_points = end_pts.last().map_or(0, |&v| v + 1);
        if num_points == 0 {
            return Some(Outline { contours: Vec::new() });
        }
        let instr_len = u16_at(d, 10 + n_contours * 2)? as usize;
        let mut pos = 12 + n_contours * 2 + instr_len;
        if pos >= d.len() {
            return None;
        }

        let mut flags = Vec::with_capacity(num_points);
        while flags.len() < num_points {
            let f = *d.get(pos)?;
            pos += 1;
            flags.push(f);
            if f & 0x08 != 0 {
                let rep = *d.get(pos)? as usize;
                pos += 1;
                for _ in 0..rep {
                    if flags.len() >= num_points {
                        break;
                    }
                    flags.push(f);
                }
            }
        }
        if flags.len() != num_points {
            return None;
        }

        let mut xs = Vec::with_capacity(num_points);
        let mut x: i32 = 0;
        for &f in &flags {
            if f & 0x02 != 0 {
                let dx = *d.get(pos)? as i32;
                pos += 1;
                x += if f & 0x10 != 0 { dx } else { -dx };
            } else if f & 0x10 == 0 {
                x += i16_at(d, pos)? as i32;
                pos += 2;
            }
            xs.push(x);
        }

        let mut ys = Vec::with_capacity(num_points);
        let mut y: i32 = 0;
        for &f in &flags {
            if f & 0x04 != 0 {
                let dy = *d.get(pos)? as i32;
                pos += 1;
                y += if f & 0x20 != 0 { dy } else { -dy };
            } else if f & 0x20 == 0 {
                y += i16_at(d, pos)? as i32;
                pos += 2;
            }
            ys.push(y);
        }

        let mut contours = Vec::with_capacity(n_contours);
        let mut start_idx = 0usize;
        for &end_idx in &end_pts {
            if end_idx >= num_points || end_idx < start_idx {
                return None;
            }
            let mut pts = Vec::with_capacity(end_idx - start_idx + 1);
            for i in start_idx..=end_idx {
                pts.push(GlyphPoint { x: xs[i] as f32, y: ys[i] as f32, on_curve: flags[i] & 0x01 != 0 });
            }
            contours.push(pts);
            start_idx = end_idx + 1;
        }
        Some(Outline { contours })
    }

    fn composite_outline(&self, d: &[u8], depth: u32) -> Option<Outline> {
        let mut pos = 10;
        let mut contours: Vec<Vec<GlyphPoint>> = Vec::new();
        loop {
            let flags = u16_at(d, pos)?;
            let glyph_id = u16_at(d, pos + 2)?;
            pos += 4;
            let (arg1, arg2, next_after_args) = if flags & 0x0001 != 0 {
                (i16_at(d, pos)? as i32, i16_at(d, pos + 2)? as i32, pos + 4)
            } else {
                let a = *d.get(pos)? as i8 as i32;
                let b = *d.get(pos + 1)? as i8 as i32;
                (a, b, pos + 2)
            };
            pos = next_after_args;

            let (mut a, mut b, mut c, mut e) = (1.0f32, 0.0f32, 0.0f32, 1.0f32);
            if flags & 0x0008 != 0 {
                a = f2dot14_at(d, pos)?;
                e = a;
                pos += 2;
            } else if flags & 0x0040 != 0 {
                a = f2dot14_at(d, pos)?;
                e = f2dot14_at(d, pos + 2)?;
                pos += 4;
            } else if flags & 0x0080 != 0 {
                a = f2dot14_at(d, pos)?;
                b = f2dot14_at(d, pos + 2)?;
                c = f2dot14_at(d, pos + 4)?;
                e = f2dot14_at(d, pos + 6)?;
                pos += 8;
            }

            if let Some(sub) = self.outline_depth(glyph_id, depth + 1) {
                for contour in sub.contours {
                    let transformed: Vec<GlyphPoint> = contour
                        .into_iter()
                        .map(|p| {
                            let (x, y) = if flags & 0x0002 != 0 {
                                (a * p.x + c * p.y + arg1 as f32, b * p.x + e * p.y + arg2 as f32)
                            } else {
                                (a * p.x + c * p.y, b * p.x + e * p.y)
                            };
                            GlyphPoint { x, y, on_curve: p.on_curve }
                        })
                        .collect();
                    contours.push(transformed);
                }
            }

            if flags & 0x0020 == 0 {
                break;
            }
        }
        Some(Outline { contours })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn load(path: &str) -> Arc<Font> {
        let bytes = std::fs::read(path).expect("read font");
        Arc::new(Font::parse(Arc::from(bytes), 0).expect("parse ttf"))
    }

    #[test]
    fn parses_system_fonts_ttf_and_ttc() {
        let seg = load(r"C:\Windows\Fonts\segoeui.ttf");
        let msyh = load(r"C:\Windows\Fonts\msyh.ttc");
        assert_eq!(seg.units_per_em(), 2048.0);
        assert!(seg.glyph_index('A') != 0);
        assert!(seg.glyph_index('中') == 0 || seg.advance_width(seg.glyph_index('中')) > 0.0);
        assert!(msyh.glyph_index('中') != 0);
        assert!(msyh.advance_width(msyh.glyph_index('中')) > 0.5);

        let latin = seg.outline(seg.glyph_index('A')).unwrap();
        assert!(latin.contours.len() >= 2, "'A' should have outer and inner contours");
        let han = msyh.outline(msyh.glyph_index('永')).unwrap();
        assert!(han.contours.len() >= 3, "unexpected contour count for composite glyph: {}", han.contours.len());
    }
    #[cfg(windows)]
    #[test]
    fn streamed_fonts_match_resident_metrics_and_pixels() {
        use crate::raster::rasterize_outline;
        let root = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts");
        for (name, sample) in [
            ("msyh.ttc", "\u{4e2d}\u{6587}\u{6c34}\u{4efb}\u{52a1}\u{ff0c}"),
            ("msyhbd.ttc", "\u{4e2d}\u{6587}\u{6c34}\u{4efb}\u{52a1}\u{ff0c}"),
            ("seguiemj.ttf", "\u{1f600}"),
            ("segoeui.ttf", "A\u{e9}"),
        ] {
            let path = root.join(name);
            if !path.exists() {
                continue;
            }
            let bytes: Arc<[u8]> = std::fs::read(&path).unwrap().into();
            let faces = if &bytes[..4] == b"ttcf" { u32_at(&bytes, 8).unwrap() as usize } else { 1 };
            for face in 0..faces {
                let full = Font::parse(bytes.clone(), face).unwrap();
                let streamed = Font::from_file(File::open(&path).unwrap(), bytes.len(), face).unwrap();
                assert!(streamed.data.len() < bytes.len() - full.glyf.len());
                assert_eq!(streamed.ascent(), full.ascent());
                assert_eq!(streamed.descent(), full.descent());
                let mut ids = Vec::new();
                for ch in sample.chars() {
                    let id = full.glyph_index(ch);
                    assert_ne!(id, 0, "{name} {ch}");
                    assert_eq!(streamed.glyph_index(ch), id);
                    ids.push(id);
                }
                if name == "seguiemj.ttf" {
                    let sequence = "\u{1f469}\u{200d}\u{1f4bb}";
                    let id = full.emoji_ligature(sequence).unwrap();
                    assert_eq!(streamed.emoji_ligature(sequence), Some(id));
                    ids.push(id);
                }
                for id in ids {
                    assert_eq!(streamed.advance_width(id), full.advance_width(id));
                    let render = |font: &Font| {
                        rasterize_outline(&font.outline(id).unwrap(), 24.0 / font.units_per_em()).unwrap()
                    };
                    let a = render(&full);
                    let b = render(&streamed);
                    assert_eq!((a.left, a.top, a.width, a.height), (b.left, b.top, b.width, b.height));
                    assert_eq!(a.pixels, b.pixels, "{name} face {face} glyph {id}");
                }
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn rejects_glyph_outside_its_table() {
        let mut font = Font::open(Path::new(r"C:\Windows\Fonts\msyh.ttc"), 0).unwrap();
        assert!(font.glyph_file.is_some());
        let id = font.glyph_index('\u{4e2d}');
        let (_, end) = font.glyph_range(id).unwrap();
        font.glyf.end = font.glyf.start + end - 1;
        assert!(font.outline(id).is_none());
    }
}
