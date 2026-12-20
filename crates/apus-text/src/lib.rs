#![forbid(unsafe_code)]

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use cosmic_text::{
    Align, Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, SwashCache, SwashContent,
    Weight, Wrap,
};

const MAX_MEASURE_CACHE: usize = 4096;
const MAX_SHAPE_CACHE: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextAlign {
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontFamily {
    #[default]
    SansSerif,
    Monospace,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontWeight {
    #[default]
    Normal,
    Bold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontStyle {
    pub family: FontFamily,
    pub weight: FontWeight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GlyphKey {
    pub font_id: u64,
    pub glyph_id: u16,
    pub font_size_bits: u32,
}

#[derive(Clone, Debug)]
pub struct PositionedGlyph {
    pub key: GlyphKey,
    pub x: f32,
    pub y: f32,
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<[u8]>,
}

#[derive(Clone, Debug)]
pub struct ShapedText {
    pub width: f32,
    pub height: f32,
    pub line_count: usize,
    pub glyphs: Vec<PositionedGlyph>,
}

#[derive(Clone, Debug)]
pub struct TextLine {
    pub start: usize,
    pub end: usize,
    pub top: f32,
    pub width: f32,
    stops: Vec<(usize, f32)>,
}

#[derive(Clone, Debug)]
pub struct TextLayout {
    pub width: f32,
    pub height: f32,
    pub line_height: f32,
    pub lines: Vec<TextLine>,
}

impl TextLayout {
    fn nearest_x(stops: &[(usize, f32)], offset: usize) -> f32 {
        let mut best = stops.first().map_or(0.0, |s| s.1);
        let mut best_d = usize::MAX;
        for &(o, x) in stops {
            let d = o.abs_diff(offset);
            if d < best_d {
                best_d = d;
                best = x;
            }
        }
        best
    }

    pub fn line_of(&self, offset: usize) -> usize {
        let mut line = 0usize;
        for (i, l) in self.lines.iter().enumerate() {
            if offset >= l.start {
                line = i;
            }
        }
        line
    }

    pub fn caret_position(&self, offset: usize) -> (f32, f32) {
        let i = self.line_of(offset);
        let line = &self.lines[i];
        (line.top, Self::nearest_x(&line.stops, offset))
    }

    pub fn hit(&self, x: f32, y: f32) -> usize {
        let mut idx = self.lines.len().saturating_sub(1);
        for (i, line) in self.lines.iter().enumerate() {
            if y < line.top + self.line_height {
                idx = i;
                break;
            }
        }
        let line = &self.lines[idx];
        let mut best = line.start;
        let mut best_d = f32::INFINITY;
        for &(o, sx) in &line.stops {
            let d = (sx - x).abs();
            if d < best_d {
                best_d = d;
                best = o;
            }
        }
        best
    }

    pub fn selection_spans(&self, lo: usize, hi: usize) -> Vec<(f32, f32, f32)> {
        let mut spans = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            let seg_lo = lo.max(line.start);
            let seg_hi = hi.min(line.end);
            if seg_lo < seg_hi {
                let x0 = Self::nearest_x(&line.stops, seg_lo);
                let x1 = Self::nearest_x(&line.stops, seg_hi);
                let (x0, x1) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
                spans.push((self.lines[i].top, x0, x1.max(x0 + 2.0)));
            }
        }
        spans
    }
}

struct CachedBitmap {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MeasureBucketKey {
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    style: FontStyle,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ShapeBucketKey {
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    align: TextAlign,
    scale_bits: u32,
    style: FontStyle,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LayoutBucketKey {
    font_size_bits: u32,
    max_width_bits: Option<u32>,
    align: TextAlign,
    style: FontStyle,
}

struct TextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    bitmap_cache: HashMap<CacheKey, Option<CachedBitmap>>,
    measure_cache: HashMap<MeasureBucketKey, HashMap<String, (f32, f32)>>,
    measure_count: usize,
    shape_cache: HashMap<ShapeBucketKey, HashMap<String, Arc<ShapedText>>>,
    shape_count: usize,
    layout_cache: HashMap<LayoutBucketKey, HashMap<String, Arc<TextLayout>>>,
    layout_count: usize,
    #[cfg(windows)]
    loaded_bold: bool,
    #[cfg(windows)]
    loaded_cjk_bold: bool,
    #[cfg(windows)]
    loaded_mono: bool,
}

impl TextEngine {
    fn new() -> Self {
        let mut db = cosmic_text::fontdb::Database::new();
        let mut loaded = 0usize;

        #[cfg(windows)]
        {
            for path in [r"C:\Windows\Fonts\segoeui.ttf", r"C:\Windows\Fonts\msyh.ttc"] {
                if db.load_font_file(path).is_ok() {
                    loaded += 1;
                }
            }
        }

        if loaded == 0 {
            db.load_system_fonts();
        }

        let font_system = FontSystem::new_with_locale_and_db("zh-CN".into(), db);
        Self {
            font_system,
            swash_cache: SwashCache::new(),
            bitmap_cache: HashMap::new(),
            measure_cache: HashMap::new(),
            measure_count: 0,
            shape_cache: HashMap::new(),
            shape_count: 0,
            layout_cache: HashMap::new(),
            layout_count: 0,
            #[cfg(windows)]
            loaded_bold: loaded == 0,
            #[cfg(windows)]
            loaded_cjk_bold: loaded == 0,
            #[cfg(windows)]
            loaded_mono: loaded == 0,
        }
    }

    fn ensure_fonts(&mut self, style: FontStyle, text: &str) {
        #[cfg(windows)]
        {
            if style.weight == FontWeight::Bold {
                if !self.loaded_bold {
                    self.loaded_bold = true;
                    let _ = self.font_system.db_mut().load_font_file(r"C:\Windows\Fonts\segoeuib.ttf");
                }
                if !self.loaded_cjk_bold && !text.is_ascii() {
                    self.loaded_cjk_bold = true;
                    let _ = self.font_system.db_mut().load_font_file(r"C:\Windows\Fonts\msyhbd.ttc");
                }
            }
            if style.family == FontFamily::Monospace && !self.loaded_mono {
                self.loaded_mono = true;
                for path in [r"C:\Windows\Fonts\consola.ttf", r"C:\Windows\Fonts\consolab.ttf"] {
                    let _ = self.font_system.db_mut().load_font_file(path);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = (style, text);
    }

    fn rasterize(&mut self, cache_key: CacheKey) -> Option<&CachedBitmap> {
        if !self.bitmap_cache.contains_key(&cache_key) {
            let entry = self
                .swash_cache
                .get_image_uncached(&mut self.font_system, cache_key)
                .and_then(|img| {
                    let w = img.placement.width;
                    let h = img.placement.height;
                    if w == 0 || h == 0 {
                        return None;
                    }
                    let pixels: Arc<[u8]> = match img.content {
                        SwashContent::Mask => Arc::from(img.data),
                        SwashContent::Color => {
                            let alpha: Vec<u8> =
                                img.data.as_chunks::<4>().0.iter().map(|c| c[3]).collect();
                            Arc::from(alpha)
                        }
                        SwashContent::SubpixelMask => {
                            let alpha: Vec<u8> = img
                                .data
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .map(|c| ((c[0] as u16 + c[1] as u16 + c[2] as u16) / 3) as u8)
                                .collect();
                            Arc::from(alpha)
                        }
                    };
                    Some(CachedBitmap {
                        left: img.placement.left,
                        top: img.placement.top,
                        width: w,
                        height: h,
                        pixels,
                    })
                });
            self.bitmap_cache.insert(cache_key, entry);
        }
        self.bitmap_cache.get(&cache_key).and_then(|o| o.as_ref())
    }
}

static ENGINE: OnceLock<Mutex<TextEngine>> = OnceLock::new();

fn with_engine<R>(f: impl FnOnce(&mut TextEngine) -> R) -> R {
    let lock = ENGINE.get_or_init(|| Mutex::new(TextEngine::new()));
    let mut guard = lock.lock().expect("text engine lock");
    f(&mut guard)
}

pub fn line_height(font_size: f32) -> f32 {
    (font_size.max(6.0) * 1.35).ceil()
}

fn layout_buffer(
    font_system: &mut FontSystem,
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    style: FontStyle,
) -> Buffer {
    let fs = font_size.max(6.0);
    let lh = line_height(fs);
    let mut buffer = Buffer::new(font_system, Metrics::new(fs, lh));
    buffer.set_wrap(font_system, Wrap::WordOrGlyph);
    buffer.set_size(font_system, max_width.map(|w| w.max(1.0)), None);
    let family = match style.family {
        FontFamily::SansSerif => Family::SansSerif,
        FontFamily::Monospace => Family::Monospace,
    };
    let weight = match style.weight {
        FontWeight::Normal => Weight::NORMAL,
        FontWeight::Bold => Weight::BOLD,
    };
    let attrs = Attrs::new().family(family).weight(weight);
    let ct_align = match align {
        TextAlign::Start => Some(Align::Left),
        TextAlign::Center => Some(Align::Center),
        TextAlign::End => Some(Align::Right),
    };
    buffer.set_text(font_system, text, attrs, Shaping::Advanced);
    for line in buffer.lines.iter_mut() {
        line.set_align(ct_align);
    }
    buffer.shape_until_scroll(font_system, false);
    buffer
}

pub fn measure_text(text: &str, font_size: f32, max_width: Option<f32>) -> (f32, f32) {
    measure_text_styled(text, font_size, max_width, FontStyle::default())
}

pub fn measure_text_styled(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    style: FontStyle,
) -> (f32, f32) {
    let fs = font_size.max(6.0);
    let lh = line_height(fs);
    if text.is_empty() {
        return (0.0, lh);
    }
    let bucket_key = MeasureBucketKey {
        font_size_bits: fs.to_bits(),
        max_width_bits: max_width.map(|w| w.max(1.0).round().to_bits()),
        style,
    };
    with_engine(|eng| {
        if let Some(hit) = eng
            .measure_cache
            .get(&bucket_key)
            .and_then(|bucket| bucket.get(text))
        {
            return *hit;
        }
        eng.ensure_fonts(style, text);
        let buffer = layout_buffer(&mut eng.font_system, text, fs, max_width, TextAlign::Start, style);
        let mut width = 0.0f32;
        let mut lines = 0usize;
        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            lines += 1;
        }
        let out = (width.ceil(), (lines.max(1) as f32) * lh);
        if eng.measure_count >= MAX_MEASURE_CACHE {
            eng.measure_cache.clear();
            eng.measure_count = 0;
        }
        eng.measure_cache
            .entry(bucket_key)
            .or_default()
            .insert(text.to_string(), out);
        eng.measure_count += 1;
        out
    })
}

pub fn shape_text(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
) -> Arc<ShapedText> {
    shape_text_styled(text, font_size, max_width, align, 1.0, FontStyle::default())
}

pub fn shape_text_scaled(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    scale: f32,
) -> Arc<ShapedText> {
    shape_text_styled(text, font_size, max_width, align, scale, FontStyle::default())
}

pub fn shape_text_styled(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    scale: f32,
    style: FontStyle,
) -> Arc<ShapedText> {
    let fs = font_size.max(6.0);
    let lh = line_height(fs);
    let scale = scale.clamp(0.5, 4.0);
    if text.is_empty() {
        return Arc::new(ShapedText {
            width: 0.0,
            height: lh,
            line_count: 1,
            glyphs: Vec::new(),
        });
    }

    let bucket_key = ShapeBucketKey {
        font_size_bits: fs.to_bits(),
        max_width_bits: max_width.map(|w| w.max(1.0).round().to_bits()),
        align,
        scale_bits: scale.to_bits(),
        style,
    };

    with_engine(|eng| {
        if let Some(hit) = eng
            .shape_cache
            .get(&bucket_key)
            .and_then(|bucket| bucket.get(text))
        {
            return Arc::clone(hit);
        }

        eng.ensure_fonts(style, text);
        let buffer = layout_buffer(&mut eng.font_system, text, fs, max_width, align, style);
        let mut width = 0.0f32;
        let mut line_count = 0usize;
        let mut raw_glyphs: Vec<(CacheKey, GlyphKey, f32, f32)> = Vec::new();

        for run in buffer.layout_runs() {
            width = width.max(run.line_w);
            line_count += 1;
            for glyph in run.glyphs.iter() {
                let physical = glyph.physical((0.0, run.line_y), scale);
                let mut hasher = DefaultHasher::new();
                physical.cache_key.font_id.hash(&mut hasher);
                let key = GlyphKey {
                    font_id: hasher.finish(),
                    glyph_id: physical.cache_key.glyph_id,
                    font_size_bits: physical.cache_key.font_size_bits,
                };
                raw_glyphs.push((
                    physical.cache_key,
                    key,
                    physical.x as f32,
                    physical.y as f32,
                ));
            }
        }

        let mut glyphs = Vec::with_capacity(raw_glyphs.len());
        for (cache_key, key, px, py) in raw_glyphs {
            if let Some(bmp) = eng.rasterize(cache_key) {
                glyphs.push(PositionedGlyph {
                    key,
                    x: px + bmp.left as f32,
                    y: py - bmp.top as f32,
                    width: bmp.width,
                    height: bmp.height,
                    pixels: Arc::clone(&bmp.pixels),
                });
            }
        }

        let shaped = Arc::new(ShapedText {
            width: width.ceil(),
            height: (line_count.max(1) as f32) * lh,
            line_count: line_count.max(1),
            glyphs,
        });
        if eng.shape_count >= MAX_SHAPE_CACHE {
            eng.shape_cache.clear();
            eng.shape_count = 0;
        }
        eng.shape_cache
            .entry(bucket_key)
            .or_default()
            .insert(text.to_string(), Arc::clone(&shaped));
        eng.shape_count += 1;
        shaped
    })
}

pub fn text_layout(text: &str, font_size: f32, max_width: Option<f32>) -> Arc<TextLayout> {
    text_layout_styled(
        text,
        font_size,
        max_width,
        TextAlign::Start,
        FontStyle::default(),
    )
}

pub fn text_layout_styled(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    style: FontStyle,
) -> Arc<TextLayout> {
    let fs = font_size.max(6.0);
    let lh = line_height(fs);
    let bucket_key = LayoutBucketKey {
        font_size_bits: fs.to_bits(),
        max_width_bits: max_width.map(|w| w.max(1.0).round().to_bits()),
        align,
        style,
    };

    with_engine(|eng| {
        if let Some(hit) = eng
            .layout_cache
            .get(&bucket_key)
            .and_then(|bucket| bucket.get(text))
        {
            return Arc::clone(hit);
        }

        eng.ensure_fonts(style, text);
        let layout = if text.is_empty() {
            TextLayout {
                width: 0.0,
                height: lh,
                line_height: lh,
                lines: vec![TextLine {
                    start: 0,
                    end: 0,
                    top: 0.0,
                    width: 0.0,
                    stops: vec![(0, 0.0)],
                }],
            }
        } else {
            let buffer = layout_buffer(&mut eng.font_system, text, fs, max_width, align, style);
            let logical: Vec<&str> = text.split('\n').collect();
            let mut line_starts = Vec::with_capacity(logical.len());
            let mut acc = 0usize;
            for l in &logical {
                line_starts.push(acc);
                acc += l.len() + 1;
            }
            let mut lines: Vec<TextLine> = Vec::new();
            let mut width = 0.0f32;
            for run in buffer.layout_runs() {
                let ls = line_starts.get(run.line_i).copied().unwrap_or(0);
                let line_text = logical.get(run.line_i).copied().unwrap_or("");
                let first_rel = run.glyphs.first().map_or(0, |g| g.start);
                let last_rel = run.glyphs.last().map_or(line_text.len(), |g| g.end);
                let start = if run.line_i < logical.len() && run.glyphs.is_empty() {
                    ls
                } else {
                    ls + first_rel
                };
                let end = ls + last_rel;
                let mut stops: Vec<(usize, f32)> = Vec::with_capacity(run.glyphs.len() * 2 + 2);
                stops.push((start, 0.0));
                for g in run.glyphs {
                    stops.push((ls + g.start, g.x));
                    stops.push((ls + g.end, g.x + g.w));
                }
                stops.push((end, run.line_w));
                stops.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
                stops.dedup_by(|a, b| a.0 == b.0);
                width = width.max(run.line_w);
                lines.push(TextLine {
                    start,
                    end,
                    top: lines.len() as f32 * lh,
                    width: run.line_w,
                    stops,
                });
            }
            if lines.is_empty() {
                lines.push(TextLine {
                    start: 0,
                    end: 0,
                    top: 0.0,
                    width: 0.0,
                    stops: vec![(0, 0.0)],
                });
            }
            if text.ends_with('\n') {
                let ls = text.len();
                lines.push(TextLine {
                    start: ls,
                    end: ls,
                    top: lines.len() as f32 * lh,
                    width: 0.0,
                    stops: vec![(ls, 0.0)],
                });
            }
            let height = lines.len() as f32 * lh;
            TextLayout {
                width,
                height,
                line_height: lh,
                lines,
            }
        };
        let layout = Arc::new(layout);
        if eng.layout_count >= MAX_SHAPE_CACHE {
            eng.layout_cache.clear();
            eng.layout_count = 0;
        }
        eng.layout_cache
            .entry(bucket_key)
            .or_default()
            .insert(text.to_string(), Arc::clone(&layout));
        eng.layout_count += 1;
        layout
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_and_shapes_latin_text() {
        let (w, h) = measure_text("Apus UI", 16.0, None);
        assert!(w > 20.0 && w < 200.0, "unexpected width {w}");
        assert_eq!(h, line_height(16.0));

        let shaped = shape_text("Apus UI", 16.0, None, TextAlign::Start);
        assert!(shaped.glyphs.len() >= 5);
        assert!(shaped
            .glyphs
            .iter()
            .any(|g| g.pixels.iter().any(|&a| a > 0 && a < 255)));

        let hidpi = shape_text_scaled("Apus UI", 16.0, None, TextAlign::Start, 2.0);
        assert!(hidpi.glyphs[0].height > shaped.glyphs[0].height);
    }

    #[test]
    fn wraps_and_rasterizes_mixed_chinese_and_english() {
        let sample = "Apus 原生中文渲染测试，支持中英文混排与自动换行";
        let (unwrapped_w, unwrapped_h) = measure_text(sample, 16.0, None);
        let (wrapped_w, wrapped_h) = measure_text(sample, 16.0, Some(120.0));
        assert!(unwrapped_w > 150.0);
        assert!(
            wrapped_w <= 125.0,
            "wrapped width {wrapped_w} exceeded constraint"
        );
        assert!(
            wrapped_h > unwrapped_h,
            "expected CJK text to wrap onto multiple lines"
        );

        let shaped = shape_text(sample, 16.0, Some(120.0), TextAlign::Start);
        assert!(shaped.line_count >= 2);
        assert!(shaped.glyphs.len() >= 15);
    }

    #[test]
    fn text_layout_maps_multiline_offsets_caret_and_selection() {
        let text = "hello world\nsecond";
        let layout = text_layout(text, 16.0, None);
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.lines[0].start, 0);
        assert_eq!(layout.lines[0].end, 11);
        assert_eq!(layout.lines[1].start, 12);
        assert_eq!(layout.lines[1].end, 18);
        assert_eq!(layout.caret_position(0).0, 0.0);
        assert_eq!(layout.caret_position(12).0, layout.line_height);
        let x_end = layout.caret_position(11).1;
        let x_next = layout.caret_position(12).1;
        assert!(x_end > x_next);
        let hit = layout.hit(layout.caret_position(7).1, 4.0);
        assert_eq!(hit, 7);
        let spans = layout.selection_spans(2, 14);
        assert_eq!(spans.len(), 2);
        assert!(spans[0].2 > spans[0].1);
        assert!(spans[1].2 > spans[1].1);
    }

    #[test]
    fn text_layout_hit_roundtrips_caret_positions() {
        let text = "hello world";
        let layout = text_layout(text, 14.0, None);
        let stops = format!("{:?}", layout.lines[0].stops);
        for off in 0..=text.len() {
            let x = layout.caret_position(off).1;
            assert_eq!(layout.hit(x, 1.0), off, "offset {off} x={x} stops={stops}");
        }
    }

    #[test]
    fn text_layout_hit_roundtrips_wrapped_line_edges() {
        let text = "Apus 原生中文渲染测试，支持中英文混排与自动换行";
        let layout = text_layout(text, 16.0, Some(120.0));
        assert!(layout.lines.len() >= 2);
        for line in &layout.lines {
            let y = line.top + layout.line_height * 0.5;
            assert_eq!(layout.hit(-10.0, y), line.start);
            assert_eq!(layout.hit(line.width + 100.0, y), line.end);
        }
    }

    #[test]
    fn text_layout_tracks_trailing_newline_and_wrapped_lines() {
        let layout = text_layout("abc\n", 14.0, None);
        assert_eq!(layout.lines.len(), 2);
        assert_eq!(layout.lines[1].start, 4);
        assert_eq!(layout.caret_position(4).0, layout.line_height);

        let wrapped = text_layout("Apus 原生中文渲染测试，支持中英文混排与自动换行", 16.0, Some(120.0));
        assert!(wrapped.lines.len() >= 2);
        assert_eq!(wrapped.lines.last().unwrap().end, "Apus 原生中文渲染测试，支持中英文混排与自动换行".len());
    }
}
