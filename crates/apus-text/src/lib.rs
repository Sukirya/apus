#![forbid(unsafe_code)]

mod cache;
mod grapheme;
mod raster;
mod shape;
mod ttf;

pub use grapheme::{clamp_caret, next_grapheme, prev_grapheme};

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock};

use cache::{BoundedCache, BucketCache};
use raster::{rasterize_outline, Bitmap};
use shape::FontSet;

const MAX_MEASURE_CACHE: usize = 4096;
const MAX_SHAPE_CACHE: usize = 2048;
const MAX_BITMAP_CACHE: usize = 32_768;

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
    Medium,
    Bold,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontStyle {
    pub family: FontFamily,
    pub weight: FontWeight,
    pub typography: Typography,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Typography {
    line_height_bits: Option<u32>,
    letter_spacing_bits: u32,
    truncate: bool,
}

impl Typography {
    pub fn new(line_height: Option<f32>, letter_spacing: f32, truncate: bool) -> Self {
        Self {
            line_height_bits: line_height.map(f32::to_bits),
            letter_spacing_bits: letter_spacing.to_bits(),
            truncate,
        }
    }

    fn height(self, fs: f32) -> f32 {
        self.line_height_bits.map(f32::from_bits).unwrap_or_else(|| line_height(fs))
    }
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

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct BitmapKey {
    font_id: u64,
    glyph_id: u16,
    px_bits: u32,
}

struct TextEngine {
    font_set: FontSet,
    stream: shape::StreamLayout,
    bitmap_cache: BoundedCache<BitmapKey, Option<Arc<Bitmap>>>,
    measure_cache: BucketCache<MeasureBucketKey, (f32, f32)>,
    shape_cache: BucketCache<ShapeBucketKey, Arc<ShapedText>>,
    layout_cache: BucketCache<LayoutBucketKey, Arc<TextLayout>>,
}

impl TextEngine {
    fn new() -> Self {
        let font_set = FontSet::load();
        Self {
            font_set,
            stream: shape::StreamLayout::default(),
            bitmap_cache: BoundedCache::new(MAX_BITMAP_CACHE),
            measure_cache: BucketCache::new(MAX_MEASURE_CACHE),
            shape_cache: BucketCache::new(MAX_SHAPE_CACHE),
            layout_cache: BucketCache::new(MAX_SHAPE_CACHE),
        }
    }

    fn glyph_bitmap(
        &mut self,
        face_font: &Arc<ttf::Font>,
        font_id: u64,
        glyph_id: u16,
        px_size: f32,
    ) -> Option<&Arc<Bitmap>> {
        let key = BitmapKey { font_id, glyph_id, px_bits: px_size.to_bits() };
        if self.bitmap_cache.get(&key).is_none() {
            let scale = px_size / face_font.units_per_em();
            let bmp = face_font.outline(glyph_id).and_then(|o| rasterize_outline(&o, scale));
            self.bitmap_cache.insert(key, bmp.map(Arc::new));
        }
        self.bitmap_cache.get(&key).and_then(|o| o.as_ref())
    }
}

static ENGINE: OnceLock<Mutex<TextEngine>> = OnceLock::new();

fn with_engine<R>(f: impl FnOnce(&mut TextEngine) -> R) -> R {
    let lock = ENGINE.get_or_init(|| Mutex::new(TextEngine::new()));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

pub fn line_height(font_size: f32) -> f32 {
    (font_size.max(6.0) * 1.35).ceil()
}

fn baseline_in_line(fs: f32, lh: f32, ascent_em: f32, descent_em: f32) -> f32 {
    let glyph_h = (ascent_em - descent_em).max(0.5) * fs;
    (lh - glyph_h) * 0.5 + ascent_em * fs
}

pub fn measure_text(text: &str, font_size: f32, max_width: Option<f32>) -> (f32, f32) {
    measure_text_styled(text, font_size, max_width, FontStyle::default())
}

pub fn measure_text_styled(text: &str, font_size: f32, max_width: Option<f32>, style: FontStyle) -> (f32, f32) {
    let fs = font_size.max(6.0);
    let lh = style.typography.height(fs);
    if text.is_empty() {
        return (0.0, lh);
    }
    let bucket_key = MeasureBucketKey {
        font_size_bits: fs.to_bits(),
        max_width_bits: max_width.map(|w| w.max(1.0).to_bits()),
        style,
    };
    with_engine(|eng| {
        if let Some(hit) = eng.measure_cache.get(&bucket_key, text) {
            return *hit;
        }
        let lines = eng.stream.layout(&mut eng.font_set, text, fs, max_width, TextAlign::Start, style);
        let width = lines.iter().fold(0.0f32, |acc, l| acc.max(l.width)).ceil();
        let height = (lines.len().max(1) as f32) * lh;
        let out = (width, height);
        eng.measure_cache.insert(bucket_key, Arc::from(text), out);
        out
    })
}

fn shape_text_in_engine(
    eng: &mut TextEngine,
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    scale: f32,
    style: FontStyle,
) -> Arc<ShapedText> {
    let fs = font_size.max(6.0);
    let lh = style.typography.height(fs);
    let scale = scale.clamp(0.5, 4.0);
    if text.is_empty() {
        return Arc::new(ShapedText { width: 0.0, height: lh, line_count: 1, glyphs: Vec::new() });
    }

    let bucket_key = ShapeBucketKey {
        font_size_bits: fs.to_bits(),
        max_width_bits: max_width.map(|w| w.max(1.0).to_bits()),
        align,
        scale_bits: scale.to_bits(),
        style,
    };
    if let Some(hit) = eng.shape_cache.get(&bucket_key, text) {
        return Arc::clone(hit);
    }

    let lines = eng.stream.layout(&mut eng.font_set, text, fs, max_width, align, style);
    let mut width = 0.0f32;
    let line_count = lines.len().max(1);
    let mut pending = Vec::new();

    for (line_idx, line) in lines.iter().enumerate() {
        width = width.max(line.width);
        let (ascent_em, descent_em) = eng.font_set.primary_metrics(style);
        let line_baseline = (line_idx as f32) * lh + baseline_in_line(fs, lh, ascent_em, descent_em);
        for g in &line.glyphs {
            let Some(face) = eng.font_set.find_face(g.font_id, style) else { continue };
            let mut hasher = DefaultHasher::new();
            face.id.hash(&mut hasher);
            let font_key = hasher.finish();
            pending.push((font_key, Arc::clone(&face.font), face.id, g.glyph_id, g.x * scale, line_baseline * scale));
        }
    }

    let mut glyphs = Vec::with_capacity(pending.len());
    for (font_key, face_font, face_id, glyph_id, px, baseline_y) in pending {
        let py = baseline_y.trunc();
        if let Some(bmp) = eng.glyph_bitmap(&face_font, face_id, glyph_id, fs * scale) {
            glyphs.push(PositionedGlyph {
                key: GlyphKey { font_id: font_key, glyph_id, font_size_bits: (fs * scale).to_bits() },
                x: px + bmp.left as f32,
                y: py - bmp.top as f32,
                width: bmp.width,
                height: bmp.height,
                pixels: Arc::clone(&bmp.pixels),
            });
        }
    }

    let shaped = Arc::new(ShapedText { width: width.ceil(), height: line_count as f32 * lh, line_count, glyphs });
    eng.shape_cache.insert(bucket_key, Arc::from(text), Arc::clone(&shaped));
    shaped
}

pub fn shape_text(text: &str, font_size: f32, max_width: Option<f32>, align: TextAlign) -> Arc<ShapedText> {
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
    with_engine(|eng| shape_text_in_engine(eng, text, font_size, max_width, align, scale, style))
}

pub struct ShapeBatchScope<'a>(&'a mut TextEngine);

impl ShapeBatchScope<'_> {
    pub fn shape_styled(
        &mut self,
        text: &str,
        font_size: f32,
        max_width: Option<f32>,
        align: TextAlign,
        scale: f32,
        style: FontStyle,
    ) -> Arc<ShapedText> {
        shape_text_in_engine(self.0, text, font_size, max_width, align, scale, style)
    }
}

pub fn with_shape_batch<R>(f: impl FnOnce(&mut ShapeBatchScope<'_>) -> R) -> R {
    with_engine(|eng| {
        let mut scope = ShapeBatchScope(eng);
        f(&mut scope)
    })
}

pub fn text_layout(text: &str, font_size: f32, max_width: Option<f32>) -> Arc<TextLayout> {
    text_layout_styled(text, font_size, max_width, TextAlign::Start, FontStyle::default())
}

pub fn text_layout_styled(
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    style: FontStyle,
) -> Arc<TextLayout> {
    let fs = font_size.max(6.0);
    let lh = style.typography.height(fs);
    let bucket_key = LayoutBucketKey {
        font_size_bits: fs.to_bits(),
        max_width_bits: max_width.map(|w| w.max(1.0).to_bits()),
        align,
        style,
    };

    with_engine(|eng| {
        if let Some(hit) = eng.layout_cache.get(&bucket_key, text) {
            return Arc::clone(hit);
        }

        let raw_lines = eng.stream.layout(&mut eng.font_set, text, fs, max_width, align, style);
        let limit = max_width.map(|w| w.max(1.0));
        let mut lines: Vec<TextLine> = Vec::with_capacity(raw_lines.len().max(1));
        let mut width = 0.0f32;

        for (i, rl) in raw_lines.iter().enumerate() {
            let start = rl.start;
            let end = rl.end;
            let mut stops: Vec<(usize, f32)> = Vec::with_capacity(rl.glyphs.len() + 1);
            let left_x = rl.glyphs.first().map_or_else(
                || match (align, limit) {
                    (TextAlign::Start, _) | (_, None) => 0.0,
                    (TextAlign::Center, Some(lim)) => ((lim) * 0.5).max(0.0),
                    (TextAlign::End, Some(lim)) => lim.max(0.0),
                },
                |g| g.x,
            );
            stops.push((start, left_x));
            for group in rl.glyphs.chunk_by(|a, b| a.start == b.start) {
                let last = &group[group.len() - 1];
                stops.push((last.end, last.x + last.advance));
            }
            width = width.max(rl.width);
            lines.push(TextLine { start, end, top: i as f32 * lh, width: rl.width, stops });
        }
        if lines.is_empty() {
            lines.push(TextLine { start: 0, end: 0, top: 0.0, width: 0.0, stops: vec![(0, 0.0)] });
        }

        let layout = Arc::new(TextLayout { width, height: lines.len() as f32 * lh, line_height: lh, lines });
        eng.layout_cache.insert(bucket_key, Arc::from(text), Arc::clone(&layout));
        layout
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typography_keeps_measurement_shaping_and_hits_consistent() {
        let mut style = FontStyle { typography: Typography::new(Some(30.0), 1.0, false), ..Default::default() };
        let plain = measure_text("ABCDE", 16., None);
        let spaced = measure_text_styled("ABCDE", 16., None, style);
        assert_eq!(spaced, (plain.0 + 5.0, 30.0));
        let text = "ABCDE ABCDE";
        let limit = Some(54.0);
        assert!(measure_text_styled(text, 16., limit, style).1 >= 60.0);
        style.typography = Typography::new(Some(30.0), 1.0, true);
        let layout = text_layout_styled(text, 16., limit, TextAlign::Start, style);
        let shaped = shape_text_styled(text, 16., limit, TextAlign::Start, 1.0, style);
        assert_eq!(layout.height, 30.0);
        assert_eq!(layout.lines[0].end, text.len());
        assert!(shaped.width <= 54.0);
        assert_eq!((shaped.width, shaped.height), measure_text_styled(text, 16., limit, style));
        assert_eq!(shaped.line_count, 1);
    }

    #[test]
    fn wrapping_and_hits_do_not_split_a_grapheme() {
        let text = "e\u{301}";
        let layout = text_layout(text, 16., Some(1.));
        assert_eq!(layout.lines.len(), 1);
        for x in 0..30 {
            let hit = layout.hit(x as f32, 0.);
            assert!(hit == 0 || hit == text.len());
        }
        assert_eq!(clamp_caret(text, 1), 0);
    }

    #[test]
    fn fractional_widths_keep_measurement_shaping_and_carets_in_sync() {
        let width = text_layout("MM", 16., None).lines[0].width;
        for (limit, lines) in [(width - 0.08, 2.), (width + 0.08, 1.)] {
            let expected = line_height(16.) * lines;
            assert_eq!(measure_text("MM", 16., Some(limit)).1, expected);
            assert_eq!(shape_text("MM", 16., Some(limit), TextAlign::Start).height, expected);
            assert_eq!(text_layout("MM", 16., Some(limit)).height, expected);
        }
    }

    #[test]
    #[cfg(windows)]
    fn emoji_ligature_has_one_visible_glyph_and_two_caret_stops() {
        let Some(root) = std::env::var_os("WINDIR") else { return };
        if !std::path::PathBuf::from(root).join("Fonts/seguiemj.ttf").is_file() {
            return;
        }
        let text = "👩‍💻";
        let shaped = shape_text(text, 32., None, TextAlign::Start);
        assert_eq!(shaped.glyphs.len(), 1);
        let glyph = &shaped.glyphs[0];
        assert_ne!(glyph.key.glyph_id, 0);
        assert!(glyph.pixels.iter().any(|&alpha| alpha > 0));
        let layout = text_layout(text, 32., None);
        assert_eq!(layout.lines[0].stops.len(), 2);
        assert_eq!(layout.lines[0].stops[1].0, text.len());
        assert_eq!(measure_text(text, 32., None).0, shaped.width);
    }

    #[test]
    fn measures_and_shapes_latin_text() {
        let (w, h) = measure_text("Apus UI", 16.0, None);
        assert!(w > 20.0 && w < 200.0, "unexpected width {w}");
        assert_eq!(h, line_height(16.0));

        let shaped = shape_text("Apus UI", 16.0, None, TextAlign::Start);
        assert!(shaped.glyphs.len() >= 5);
        assert!(shaped.glyphs.iter().any(|g| g.pixels.iter().any(|&a| a > 0 && a < 255)));

        let hidpi = shape_text_scaled("Apus UI", 16.0, None, TextAlign::Start, 2.0);
        assert!(hidpi.glyphs[0].height > shaped.glyphs[0].height);
    }

    #[test]
    fn wraps_and_rasterizes_mixed_chinese_and_english() {
        let sample = "Apus 原生中文渲染测试，支持中英文混排与自动换行";
        let (unwrapped_w, unwrapped_h) = measure_text(sample, 16.0, None);
        let (wrapped_w, wrapped_h) = measure_text(sample, 16.0, Some(120.0));
        assert!(unwrapped_w > 150.0);
        assert!(wrapped_w <= 125.0, "wrapped width {wrapped_w} exceeded constraint");
        assert!(wrapped_h > unwrapped_h, "expected CJK text to wrap onto multiple lines");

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

    #[test]
    fn hard_wraps_long_unbroken_latin_token() {
        let text = "supercalifragilisticexpialidocious_without_spaces_1234567890";
        let (w_unwrap, h_unwrap) = measure_text(text, 14.0, None);
        let (w_wrap, h_wrap) = measure_text(text, 14.0, Some(90.0));
        assert!(w_unwrap > 90.0);
        assert!(w_wrap <= 92.0, "hard-wrap width {w_wrap} exceeded 90px");
        assert!(h_wrap > h_unwrap);
    }

    #[test]
    fn avoids_kinsoku_punctuation_at_line_start() {
        let text = "一二三四五六，七八九十";
        let layout = text_layout(text, 16.0, Some(16.0 * 6.0));
        for line in &layout.lines {
            let line_text = &text[line.start..line.end];
            if !line_text.is_empty() {
                let first = line_text.chars().next().unwrap();
                assert!(!is_forbidden_line_start(first), "line starts with forbidden punctuation: {line_text:?}");
            }
        }
    }

    fn is_forbidden_line_start(c: char) -> bool {
        matches!(c, '，' | '。' | '、' | '；' | '：' | '？' | '！')
    }

    #[test]
    fn centers_text_within_max_width() {
        let layout = text_layout_styled("Hi", 16.0, Some(200.0), TextAlign::Center, FontStyle::default());
        let (_, cx) = layout.caret_position(0);
        assert!((cx - 100.0).abs() < layout.width * 0.5 + 4.0, "centered caret x {cx}");
    }
}

#[cfg(test)]
mod font_lazy_tests {
    use super::*;

    #[test]
    fn loads_regular_sans_eagerly_and_other_faces_on_demand() {
        let mut set = shape::FontSet::load();
        assert!(!set.stack(FontStyle::default()).is_empty(), "regular sans must be available on load");
        #[cfg(windows)]
        {
            use crate::{FontFamily, FontWeight};
            let bold = FontStyle { family: FontFamily::SansSerif, weight: FontWeight::Bold, ..Default::default() };
            let mono = FontStyle { family: FontFamily::Monospace, weight: FontWeight::Normal, ..Default::default() };
            assert!(set.stack(bold).is_empty(), "bold sans must load lazily");
            assert!(set.stack(mono).is_empty(), "mono must load lazily");
            set.ensure(bold, "Apus");
            assert!(!set.stack(bold).is_empty(), "bold sans loads on first bold text");
            assert!(set.stack(mono).is_empty(), "mono stays lazy after latin bold");
            set.ensure(mono, "Apus");
            assert!(!set.stack(mono).is_empty(), "mono loads on first mono text");
        }
    }
}
