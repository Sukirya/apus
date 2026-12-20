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

struct TextEngine {
    font_system: FontSystem,
    swash_cache: SwashCache,
    bitmap_cache: HashMap<CacheKey, Option<CachedBitmap>>,
    measure_cache: HashMap<MeasureBucketKey, HashMap<String, (f32, f32)>>,
    measure_count: usize,
    shape_cache: HashMap<ShapeBucketKey, HashMap<String, Arc<ShapedText>>>,
    shape_count: usize,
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
}
