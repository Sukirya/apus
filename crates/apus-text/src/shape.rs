use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ttf::Font;
use crate::{FontFamily, FontStyle, FontWeight, TextAlign};

pub(crate) struct FontFace {
    pub font: Arc<Font>,
    pub id: u64,
    pub units_per_em: f32,
}

impl Clone for FontFace {
    fn clone(&self) -> Self {
        Self { font: Arc::clone(&self.font), id: self.id, units_per_em: self.units_per_em }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FontRole {
    SansRegular = 0,
    SansBold = 1,
    CjkRegular = 2,
    CjkBold = 3,
    MonoRegular = 4,
    MonoBold = 5,
    SansMedium = 6,
    Emoji = 7,
}

const ROLE_COUNT: usize = 8;

#[cfg(windows)]
const WINDOWS_FONT_FILES: [(&str, FontRole); ROLE_COUNT] = [
    ("segoeui.ttf", FontRole::SansRegular),
    ("segoeuib.ttf", FontRole::SansBold),
    ("seguisb.ttf", FontRole::SansMedium),
    ("msyh.ttc", FontRole::CjkRegular),
    ("msyhbd.ttc", FontRole::CjkBold),
    ("consola.ttf", FontRole::MonoRegular),
    ("consolab.ttf", FontRole::MonoBold),
    ("seguiemj.ttf", FontRole::Emoji),
];

struct FontSlot {
    path: Option<PathBuf>,
    face: Option<FontFace>,
    tried: bool,
}

pub(crate) struct FontSet {
    slots: [FontSlot; ROLE_COUNT],
    sans: Vec<FontFace>,
    sans_medium: Vec<FontFace>,
    sans_bold: Vec<FontFace>,
    mono: Vec<FontFace>,
    mono_bold: Vec<FontFace>,
    fallback_cjk_regular: Option<FontFace>,
    fallback_cjk_bold: Option<FontFace>,
}

fn read_font(path: &Path, face: usize) -> Option<Arc<Font>> {
    Font::open(path, face).map(Arc::new)
}

fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        if let Ok(windir) = std::env::var("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        }
        let default = PathBuf::from(r"C:\Windows\Fonts");
        if !dirs.contains(&default) {
            dirs.push(default);
        }
    }
    #[cfg(target_os = "android")]
    dirs.push(PathBuf::from("/system/fonts"));
    #[cfg(not(any(windows, target_os = "android")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join(".fonts"));
            dirs.push(PathBuf::from(&home).join(".local/share/fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    dirs
}

fn scan_font_dirs(dirs: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pending: Vec<(PathBuf, u32)> = dirs.iter().filter(|d| d.is_dir()).map(|d| (d.clone(), 0)).collect();
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for path in entries.flatten().map(|e| e.path()) {
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            if meta.is_dir() {
                if depth < 6 {
                    pending.push((path, depth + 1));
                }
            } else if meta.is_file()
                && matches!(
                    path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
                    Some("ttf" | "ttc" | "otf")
                )
            {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

fn has_glyf_outline(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else { return false };
    let (mut head, mut sfnt) = ([0u8; 12], [0u8; 12]);
    if file.read_exact(&mut head).is_err() {
        return false;
    }
    let base = if &head[0..4] == b"ttcf" {
        if u32::from_be_bytes([head[8], head[9], head[10], head[11]]) == 0 {
            return false;
        }
        let mut off = [0u8; 4];
        if file.read_exact(&mut off).is_err() {
            return false;
        }
        u64::from(u32::from_be_bytes(off))
    } else if &head[0..4] == b"\x00\x01\x00\x00" || &head[0..4] == b"true" {
        0
    } else {
        return false;
    };
    let num_tables = {
        if file.seek(SeekFrom::Start(base)).is_err() || file.read_exact(&mut sfnt).is_err() {
            return false;
        }
        u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize
    };
    if num_tables == 0 || num_tables > 512 {
        return false;
    }
    let mut records = vec![0u8; num_tables * 16];
    if file.read_exact(&mut records).is_err() {
        return false;
    }
    let mut mask = 0u8;
    for rec in records.as_chunks::<16>().0 {
        mask |= match &rec[0..4] {
            b"head" => 1,
            b"maxp" => 2,
            b"hhea" => 4,
            b"hmtx" => 8,
            b"cmap" => 16,
            b"loca" => 32,
            b"glyf" => 64,
            _ => 0,
        };
    }
    mask == 127
}

const CJK_MARKERS: [&str; 39] = [
    "cjk",
    "msyh",
    "yahei",
    "simhei",
    "simsun",
    "heiti",
    "pingfang",
    "hiragino",
    "wqy",
    "wenquanyi",
    "droid sans fallback",
    "droidsansfallback",
    "sourcehan",
    "source han",
    "noto sans sc",
    "notosanssc",
    "noto sans tc",
    "notosanstc",
    "noto sans jp",
    "notosansjp",
    "noto sans kr",
    "notosanskr",
    "han sans",
    "hansans",
    "sarasa",
    "uming",
    "ukai",
    "arphic",
    "fandol",
    "songti",
    "stheit",
    "sthei",
    "mingliu",
    "meiryo",
    "yu gothic",
    "malgun",
    "batang",
    "gulim",
    "unifont",
];
const MONO_MARKERS: [&str; 15] = [
    "mono",
    "consol",
    "courier",
    "menlo",
    "monaco",
    "cascadia",
    "fixed",
    "inconsolata",
    "fira",
    "jetbrains",
    "hack",
    "sourcecode",
    "source code",
    "terminus",
    "anonymous",
];
const NON_WEIGHT_MARKERS: [&str; 10] =
    ["light", "thin", "medium", "semibold", "demibold", "black", "heavy", "condensed", "narrow", "extra"];

fn classify_candidate(path: &Path) -> Option<(FontRole, i32)> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let exact = [
        ("seguiemj.ttf", FontRole::Emoji, 100),
        ("notoemoji-regular.ttf", FontRole::Emoji, 90),
        ("segoeui.ttf", FontRole::SansRegular, 100),
        ("segoeuib.ttf", FontRole::SansBold, 100),
        ("seguisb.ttf", FontRole::SansMedium, 90),
        ("notosans-medium.ttf", FontRole::SansMedium, 100),
        ("roboto-medium.ttf", FontRole::SansMedium, 100),
        ("inter-medium.ttf", FontRole::SansMedium, 100),
        ("msyh.ttc", FontRole::CjkRegular, 100),
        ("msyhbd.ttc", FontRole::CjkBold, 100),
        ("consola.ttf", FontRole::MonoRegular, 100),
        ("consolab.ttf", FontRole::MonoBold, 100),
        ("arial.ttf", FontRole::SansRegular, 60),
        ("arialbd.ttf", FontRole::SansBold, 60),
        ("simsun.ttc", FontRole::CjkRegular, 50),
        ("simhei.ttf", FontRole::CjkRegular, 50),
        ("helvetica.ttc", FontRole::SansRegular, 70),
        ("helveticaneue.ttc", FontRole::SansRegular, 70),
        ("sfns.ttf", FontRole::SansRegular, 70),
        (".sfns.ttf", FontRole::SansRegular, 70),
        ("menlo.ttc", FontRole::MonoRegular, 70),
        ("sfnsmono.ttf", FontRole::MonoRegular, 70),
        (".sfnsmono.ttf", FontRole::MonoRegular, 70),
        ("pingfang.ttc", FontRole::CjkRegular, 70),
        ("hiragino sans gb.ttc", FontRole::CjkRegular, 70),
    ];
    if let Some(&(_, role, score)) = exact.iter().find(|&&(n, _, _)| n == name) {
        return Some((role, score));
    }
    let has = |markers: &[&str]| markers.iter().any(|m| name.contains(m));
    if name.contains("italic") || name.contains("oblique") || has(&NON_WEIGHT_MARKERS) {
        return None;
    }
    let bold = name.contains("bold")
        || name.contains("-bd")
        || name.contains("_bd")
        || name.ends_with("-b.ttf")
        || name.ends_with("_b.ttf");
    let regular = name.contains("regular") || name.ends_with("-r.ttf") || name.ends_with("_r.ttf");
    let bold_bonus = i32::from(bold) * 2;
    if has(&CJK_MARKERS) {
        let base = if name.contains("msyh") {
            100
        } else if name.contains("noto") || name.contains("sourcehan") {
            90
        } else if name.contains("pingfang") || name.contains("hiragino") {
            85
        } else if name.contains("wqy") || name.contains("wenquanyi") {
            80
        } else if name.contains("droidsansfallback") {
            75
        } else {
            60
        };
        return Some((if bold { FontRole::CjkBold } else { FontRole::CjkRegular }, base + bold_bonus));
    }
    if has(&MONO_MARKERS) {
        let preferred = ["consol", "dejavusansmono", "liberationmono", "notosansmono", "menlo", "sfnsmono"];
        let base = if has(&preferred) { 90 } else { 60 };
        return Some((if bold { FontRole::MonoBold } else { FontRole::MonoRegular }, base + bold_bonus));
    }
    let base = if name.contains("dejavusans") {
        90
    } else if name.contains("liberationsans") {
        85
    } else if name.contains("arial") || name.contains("helvetica") || name.contains("sfns") {
        80
    } else if has(&["roboto", "notosans", "open sans", "freesans", "ubuntu", "cantarell", "lato", "inter"]) {
        70
    } else {
        20
    };
    let role = if bold { FontRole::SansBold } else { FontRole::SansRegular };
    Some((role, base + if regular { 5 } else { 0 } + bold_bonus))
}

fn discover_fonts() -> [Option<PathBuf>; ROLE_COUNT] {
    let dirs = font_dirs();
    let mut selected: [Option<PathBuf>; ROLE_COUNT] = std::array::from_fn(|_| None);
    #[cfg(windows)]
    for (name, role) in WINDOWS_FONT_FILES {
        if let Some(path) = dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()) {
            selected[role as usize] = Some(path);
        }
    }
    if selected.iter().any(|p| p.is_none()) {
        let scanned = scan_font_dirs(&dirs);
        let mut candidates: [Vec<(i32, PathBuf)>; ROLE_COUNT] = std::array::from_fn(|_| Vec::new());
        for path in &scanned {
            if let Some((role, score)) = classify_candidate(path) {
                candidates[role as usize].push((score, path.clone()));
            }
        }
        for (idx, list) in candidates.iter_mut().enumerate() {
            if selected[idx].is_some() {
                continue;
            }
            list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            selected[idx] = list.iter().find(|(_, p)| has_glyf_outline(p)).map(|(_, p)| p.clone());
        }
        let sr = FontRole::SansRegular as usize;
        if selected[sr].is_none() {
            selected[sr] = selected[FontRole::CjkRegular as usize]
                .clone()
                .or_else(|| selected[FontRole::MonoRegular as usize].clone())
                .or_else(|| scanned.iter().find(|p| has_glyf_outline(p)).cloned());
        }
    }
    let regular = selected[FontRole::SansRegular as usize].clone();
    let fallback = |sel: &mut [Option<PathBuf>; ROLE_COUNT], role: FontRole, src: &Option<PathBuf>| {
        if sel[role as usize].is_none() {
            sel[role as usize] = src.clone();
        }
    };
    fallback(&mut selected, FontRole::SansBold, &regular);
    fallback(&mut selected, FontRole::MonoRegular, &regular);
    let mono = selected[FontRole::MonoRegular as usize].clone();
    fallback(&mut selected, FontRole::MonoBold, &mono);
    selected
}

impl FontSet {
    pub fn load() -> Self {
        let candidates = discover_fonts();
        let mut set = Self {
            slots: std::array::from_fn(|i| FontSlot { path: candidates[i].clone(), face: None, tried: false }),
            sans: Vec::new(),
            sans_medium: Vec::new(),
            sans_bold: Vec::new(),
            mono: Vec::new(),
            mono_bold: Vec::new(),
            fallback_cjk_regular: None,
            fallback_cjk_bold: None,
        };
        set.ensure_role(FontRole::SansRegular);
        set.refresh();
        set
    }

    fn ensure_role(&mut self, role: FontRole) -> bool {
        let idx = role as usize;
        if std::mem::replace(&mut self.slots[idx].tried, true) {
            return false;
        }
        let Some(path) = self.slots[idx].path.clone() else { return false };
        let Some(font) = read_font(&path, 0) else { return false };
        let units_per_em = font.units_per_em();
        self.slots[idx].face = Some(FontFace { font, id: idx as u64 + 1, units_per_em });
        true
    }

    fn refresh(&mut self) {
        let face = |role: FontRole| self.slots[role as usize].face.clone();
        let (sans, sans_bold, cjk, cjk_bold, mono, mono_bold) = (
            face(FontRole::SansRegular),
            face(FontRole::SansBold),
            face(FontRole::CjkRegular),
            face(FontRole::CjkBold),
            face(FontRole::MonoRegular),
            face(FontRole::MonoBold),
        );
        self.fallback_cjk_regular = cjk.clone();
        self.fallback_cjk_bold = cjk_bold.clone().or_else(|| cjk.clone());
        let stack = |first: Option<FontFace>, second: Option<FontFace>| {
            [first, second].into_iter().flatten().collect::<Vec<_>>()
        };
        self.sans_medium = stack(face(FontRole::SansMedium).or_else(|| sans.clone()), cjk.clone());
        self.sans = stack(sans, cjk.clone());
        self.sans_bold = stack(sans_bold, cjk_bold.clone().or_else(|| cjk.clone()));
        self.mono = stack(mono, cjk);
        self.mono_bold = stack(mono_bold, cjk_bold);
    }

    pub fn ensure(&mut self, style: FontStyle, text: &str) {
        let (primary, cjk_role) = match (style.family, style.weight) {
            (FontFamily::SansSerif, FontWeight::Normal) => (None, FontRole::CjkRegular),
            (FontFamily::SansSerif, FontWeight::Medium) => (Some(FontRole::SansMedium), FontRole::CjkRegular),
            (FontFamily::SansSerif, FontWeight::Bold) => (Some(FontRole::SansBold), FontRole::CjkBold),
            (FontFamily::Monospace, FontWeight::Normal | FontWeight::Medium) => {
                (Some(FontRole::MonoRegular), FontRole::CjkRegular)
            }
            (FontFamily::Monospace, FontWeight::Bold) => (Some(FontRole::MonoBold), FontRole::CjkBold),
        };
        if primary.is_some_and(|r| self.ensure_role(r)) {
            self.refresh();
        }
        if text.is_ascii() {
            return;
        }
        if !self.slots[FontRole::Emoji as usize].tried && text.chars().any(crate::grapheme::emoji_candidate) {
            self.ensure_role(FontRole::Emoji);
        }
        if self.slots[cjk_role as usize].tried {
            return;
        }
        let primary = self.stack(style).first();
        let emoji = self.slots[FontRole::Emoji as usize].face.as_ref();
        let missing = text.chars().any(|ch| {
            !ch.is_ascii()
                && !skip_component(ch)
                && !primary.is_some_and(|f| f.font.has_glyph(ch))
                && !emoji.is_some_and(|f| crate::grapheme::emoji_candidate(ch) && f.font.has_glyph(ch))
        });
        if !missing {
            return;
        }
        if self.ensure_role(cjk_role) || (cjk_role == FontRole::CjkBold && self.ensure_role(FontRole::CjkRegular)) {
            self.refresh();
        }
    }

    pub fn stack(&self, style: FontStyle) -> &[FontFace] {
        match (style.family, style.weight) {
            (FontFamily::SansSerif, FontWeight::Normal) => &self.sans,
            (FontFamily::SansSerif, FontWeight::Medium) => &self.sans_medium,
            (FontFamily::SansSerif, FontWeight::Bold) => &self.sans_bold,
            (FontFamily::Monospace, FontWeight::Normal | FontWeight::Medium) => &self.mono,
            (FontFamily::Monospace, FontWeight::Bold) => &self.mono_bold,
        }
    }

    pub fn resolve_face(&self, style: FontStyle, ch: char) -> Option<&FontFace> {
        let stack = self.stack(style);
        let extra = match style.weight {
            FontWeight::Normal | FontWeight::Medium => self.fallback_cjk_regular.as_ref(),
            FontWeight::Bold => self.fallback_cjk_bold.as_ref(),
        };
        stack.iter().chain(extra).find(|f| f.font.has_glyph(ch)).or_else(|| stack.first())
    }

    pub fn primary_metrics(&self, style: FontStyle) -> (f32, f32) {
        self.stack(style).first().map_or((0.8, 0.2), |f| (f.font.ascent(), f.font.descent()))
    }

    pub fn find_face(&self, font_id: u64, style: FontStyle) -> Option<&FontFace> {
        if font_id == FontRole::Emoji as u64 + 1 {
            return self.slots[FontRole::Emoji as usize].face.as_ref();
        }
        let fallback = [self.fallback_cjk_regular.as_ref(), self.fallback_cjk_bold.as_ref()];
        self.stack(style).iter().chain(fallback.into_iter().flatten()).find(|f| f.id == font_id)
    }
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct ShapedGlyph {
    pub font_id: u64,
    pub glyph_id: u16,
    pub start: usize,
    pub end: usize,
    pub x: f32,
    pub advance: f32,
}

#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct LayoutLineRaw {
    pub start: usize,
    pub end: usize,
    pub width: f32,
    pub glyphs: Vec<ShapedGlyph>,
}

fn is_cjk_char(ch: char) -> bool {
    matches!(ch as u32, 0x2E80..=0x9FFF | 0xA000..=0xA4CF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0xAC00..=0xD7A3 | 0x20000..=0x2FA1F)
}

fn is_no_start_punct(ch: char) -> bool {
    matches!(
        ch,
        '，' | '。'
            | '、'
            | '；'
            | '：'
            | '？'
            | '！'
            | '）'
            | '】'
            | '》'
            | '」'
            | '』'
            | '’'
            | '”'
            | ','
            | '.'
            | ';'
            | ':'
            | '?'
            | '!'
            | ')'
            | ']'
            | '}'
            | '%'
    )
}

fn is_no_end_open(ch: char) -> bool {
    matches!(ch, '(' | '[' | '{' | '（' | '【' | '《' | '「' | '『' | '‘' | '“')
}

struct Cluster {
    start: usize,
    end: usize,
    font_id: u64,
    glyph_id: u16,
    advance: f32,
}

#[derive(Default)]
pub(crate) struct StreamLayout {
    entries: Vec<StreamEntry>,
    scratch: Vec<LayoutLineRaw>,
}

struct StreamEntry {
    key: crate::LayoutBucketKey,
    text: String,
    lines: Vec<LayoutLineRaw>,
    stable: usize,
}

impl StreamLayout {
    pub fn layout(
        &mut self,
        fonts: &mut FontSet,
        text: &str,
        fs: f32,
        width: Option<f32>,
        align: TextAlign,
        style: FontStyle,
    ) -> &[LayoutLineRaw] {
        if style.typography.truncate || !(128..=128 * 1024).contains(&text.len()) {
            self.scratch = layout_clusters(fonts, text, fs, width, align, style);
            return &self.scratch;
        }
        let key = crate::LayoutBucketKey {
            font_size_bits: fs.to_bits(),
            max_width_bits: width.map(f32::to_bits),
            align,
            style,
        };
        fonts.ensure(style, text);
        let hit = self.entries.iter().rposition(|e| e.key == key && text.starts_with(&e.text));
        let mut entry = if let Some(i) = hit {
            self.entries.remove(i)
        } else {
            StreamEntry { key, text: String::new(), lines: Vec::new(), stable: 0 }
        };
        if entry.text.len() != text.len() {
            let start = entry.lines.get(entry.stable).map_or(0, |l| l.start);
            entry.lines.truncate(entry.stable);
            entry.stable = append_paragraphs(fonts, text, start, fs, (width, align), style, &mut entry.lines);
            entry.text.push_str(&text[entry.text.len()..]);
        }
        let mut bytes = self.entries.iter().map(|e| e.text.len()).sum::<usize>() + text.len();
        while self.entries.len() >= 8 || bytes > 256 * 1024 {
            bytes -= self.entries.remove(0).text.len();
        }
        self.entries.push(entry);
        &self.entries.last().unwrap().lines
    }
}

fn layout_clusters(
    font_set: &mut FontSet,
    text: &str,
    font_size: f32,
    max_width: Option<f32>,
    align: TextAlign,
    style: FontStyle,
) -> Vec<LayoutLineRaw> {
    font_set.ensure(style, text);
    let mut lines = Vec::new();
    if style.typography.truncate {
        let segment = text.split('\n').next().unwrap_or_default();
        let mut clusters = shape_paragraph(font_set, segment, 0, font_size, style);
        let mut width = clusters.iter().map(|c| c.advance).sum::<f32>();
        let limit = max_width.unwrap_or(f32::INFINITY);
        if width > limit || segment.len() < text.len() {
            let mark = "\u{2026}";
            font_set.ensure(style, mark);
            let mut suffix = shape_paragraph(font_set, mark, 0, font_size, style);
            let mark_width = suffix.iter().map(|c| c.advance).sum::<f32>();
            while width + mark_width > limit && !clusters.is_empty() {
                let start = clusters.last().unwrap().start;
                while clusters.last().is_some_and(|c| c.start == start) {
                    width -= clusters.pop().unwrap().advance;
                }
            }
            if mark_width <= limit {
                for glyph in &mut suffix {
                    glyph.start = clusters.last().map_or(0, |c| c.end);
                    glyph.end = text.len();
                }
                clusters.extend(suffix);
            }
        }
        wrap_clusters(&clusters, segment, 0, max_width, align, &mut lines);
        return lines;
    }
    append_paragraphs(font_set, text, 0, font_size, (max_width, align), style, &mut lines);
    lines
}

fn append_paragraphs(
    fonts: &FontSet,
    text: &str,
    mut start: usize,
    fs: f32,
    (width, align): (Option<f32>, TextAlign),
    style: FontStyle,
    lines: &mut Vec<LayoutLineRaw>,
) -> usize {
    let mut stable = lines.len();
    for segment in text[start..].split('\n') {
        let clusters = shape_paragraph(fonts, segment, start, fs, style);
        stable = wrap_clusters(&clusters, segment, start, width, align, lines);
        start += segment.len() + 1;
    }
    stable
}

fn skip_component(ch: char) -> bool {
    matches!(ch, '\r' | '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{e0020}'..='\u{e007f}')
}

fn shape_paragraph(
    font_set: &FontSet,
    segment: &str,
    seg_offset: usize,
    font_size: f32,
    style: FontStyle,
) -> Vec<Cluster> {
    let mut out: Vec<Cluster> = Vec::with_capacity(segment.chars().count());
    let mut prev: Option<(&FontFace, u16)> = None;
    for (rel, grapheme) in crate::grapheme::indices(segment) {
        let emoji = font_set.slots[FontRole::Emoji as usize]
            .face
            .as_ref()
            .filter(|_| !grapheme.is_ascii() && grapheme.chars().any(crate::grapheme::emoji_candidate));
        let ligature = emoji.and_then(|face| face.font.emoji_ligature(grapheme).map(|id| (face, id)));
        let prefer_emoji = emoji.is_some() && grapheme.contains('\u{fe0f}');
        let components = if ligature.is_some() { "" } else { grapheme };
        let components = components.chars().filter_map(|ch| {
            if skip_component(ch) {
                return None;
            }
            let normal = font_set.resolve_face(style, ch);
            let face = emoji
                .filter(|f| f.font.has_glyph(ch) && (prefer_emoji || normal.is_none_or(|n| !n.font.has_glyph(ch))))
                .or(normal)?;
            Some((face, face.font.glyph_index(ch)))
        });
        for (face, glyph_id) in ligature.into_iter().chain(components) {
            let kern = match prev {
                Some((pf, pgid)) if pf.id == face.id => face.font.kerning(pgid, glyph_id) * font_size,
                _ => 0.0,
            };
            if let Some(last) = out.last_mut() {
                if kern.abs() > 0.001 {
                    last.advance += kern;
                }
            }
            prev = Some((face, glyph_id));
            out.push(Cluster {
                start: seg_offset + rel,
                end: seg_offset + rel + grapheme.len(),
                font_id: face.id,
                glyph_id,
                advance: face.font.advance_width(glyph_id) * font_size,
            });
        }
        if let Some(last) = out.last_mut().filter(|g| g.start == seg_offset + rel) {
            last.advance = (last.advance + f32::from_bits(style.typography.letter_spacing_bits)).max(0.0);
        }
    }
    out
}

fn segment_char(segment: &str, seg_start: usize, c: &Cluster) -> char {
    segment.get(c.start - seg_start..c.end - seg_start).and_then(|s| s.chars().next()).unwrap_or(' ')
}

fn wrap_clusters(
    clusters: &[Cluster],
    segment: &str,
    seg_start: usize,
    max_width: Option<f32>,
    align: TextAlign,
    out: &mut Vec<LayoutLineRaw>,
) -> usize {
    let mut stable = out.len();
    if clusters.is_empty() {
        out.push(LayoutLineRaw { start: seg_start, end: seg_start, width: 0.0, glyphs: Vec::new() });
        return stable;
    }
    let limit = max_width.map(|w| w.max(1.0));
    let mut i = 0usize;
    while i < clusters.len() {
        let line_start_idx = i;
        let mut x = 0.0f32;
        let mut last_break: Option<usize> = None;
        while i < clusters.len() {
            let c = &clusters[i];
            let mut end = i + 1;
            let mut next_x = x + c.advance;
            while end < clusters.len() && clusters[end].start == c.start {
                next_x += clusters[end].advance;
                end += 1;
            }
            if limit.is_some_and(|lim| next_x > lim + 0.01 && i > line_start_idx) {
                break;
            }
            x = next_x;
            i = end;
            let ch = segment_char(segment, seg_start, c);
            if (is_cjk_char(ch) && !is_no_end_open(ch)) || ch.is_whitespace() {
                let next_ch = clusters.get(i).map_or(' ', |nc| segment_char(segment, seg_start, nc));
                if !is_no_start_punct(next_ch) {
                    last_break = Some(i);
                }
            }
        }
        if i < clusters.len() {
            if clusters[i].start < clusters.last().unwrap().start {
                stable = out.len() + 1;
            }
            if let Some(brk) = last_break.filter(|&b| b > line_start_idx) {
                i = brk;
            } else if is_no_start_punct(segment_char(segment, seg_start, &clusters[i])) && i > line_start_idx + 1 {
                let start = clusters[i - 1].start;
                let previous = clusters[line_start_idx..i].partition_point(|g| g.start < start);
                if previous > 0 {
                    i = line_start_idx + previous;
                }
            }
        }
        let slice = &clusters[line_start_idx..i];
        let width: f32 = slice.iter().map(|c| c.advance).sum();
        let align_shift = match (align, limit) {
            (TextAlign::Start, _) | (_, None) => 0.0,
            (TextAlign::Center, Some(lim)) => ((lim - width) * 0.5).max(0.0),
            (TextAlign::End, Some(lim)) => (lim - width).max(0.0),
        };
        let mut run_x = align_shift;
        let glyphs = slice
            .iter()
            .map(|c| {
                let g = ShapedGlyph {
                    font_id: c.font_id,
                    glyph_id: c.glyph_id,
                    start: c.start,
                    end: c.end,
                    x: run_x,
                    advance: c.advance,
                };
                run_x += c.advance;
                g
            })
            .collect();
        let first_off = slice.first().map_or(seg_start, |c| c.start);
        let last_off = slice.last().map_or(seg_start, |c| c.end);
        out.push(LayoutLineRaw { start: first_off.min(last_off), end: last_off.max(first_off), width, glyphs });
    }
    stable
}

#[cfg(test)]
mod fallback_tests {
    use super::*;

    #[test]
    fn covered_text_keeps_cjk_lazy() {
        let mut fonts = FontSet::load();
        for family in [FontFamily::SansSerif, FontFamily::Monospace] {
            for weight in [FontWeight::Normal, FontWeight::Medium, FontWeight::Bold] {
                let style = FontStyle { family, weight, ..Default::default() };
                fonts.ensure(style, "Daybook · 2026");
                assert!(fonts.stack(style)[0].font.has_glyph('·'));
                assert!(!fonts.slots[FontRole::Emoji as usize].tried);
                assert!(!fonts.slots[FontRole::CjkRegular as usize].tried);
                assert!(!fonts.slots[FontRole::CjkBold as usize].tried);
            }
        }
    }

    #[test]
    fn missing_bold_glyph_tries_regular_fallback_when_bold_is_unavailable() {
        let mut fonts = FontSet::load();
        fonts.slots[FontRole::CjkBold as usize].path = None;
        let style = FontStyle { weight: FontWeight::Bold, ..Default::default() };
        // A noncharacter exercises the coverage check outside CJK ranges.
        fonts.ensure(style, "A\u{10ffff}");
        assert!(fonts.slots[FontRole::CjkBold as usize].tried);
        assert!(fonts.slots[FontRole::CjkRegular as usize].tried);
    }

    #[cfg(windows)]
    #[test]
    fn emoji_then_mixed_text_loads_fallbacks_independently() {
        let mut fonts = FontSet::load();
        let style = FontStyle::default();
        if fonts.slots[FontRole::Emoji as usize].path.is_none() {
            return;
        }
        fonts.ensure(style, "👩‍💻 ❤️");
        assert!(fonts.slots[FontRole::Emoji as usize].tried);
        assert!(!fonts.slots[FontRole::CjkRegular as usize].tried);

        let text = "A·中👩‍💻";
        let primary = fonts.stack(style)[0].clone();
        fonts.ensure(style, text);
        let cjk = &fonts.slots[FontRole::CjkRegular as usize];
        assert_eq!(cjk.tried, !primary.font.has_glyph('中'));
        let glyphs = shape_paragraph(&fonts, text, 0, 16., style);
        assert_eq!(glyphs[1].font_id, primary.id);
        if let Some(face) = &cjk.face {
            assert_eq!(glyphs[2].font_id, face.id);
            assert_ne!(glyphs[2].glyph_id, 0);
        }
        assert_eq!(glyphs[3].font_id, FontRole::Emoji as u64 + 1);
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    #[test]
    fn multiline_append_reuses_completed_paragraphs_with_bounded_history() {
        let mut fonts = FontSet::load();
        let mut cache = StreamLayout::default();
        let style = FontStyle::default();
        let mut text = "AV long words\r\n".repeat(2300);
        let mut first = None;
        for delta in ["", "\n", "e", "\u{301}\r", "\n\n", "\u{4e2d}a"] {
            text.push_str(delta);
            let expected = layout_clusters(&mut fonts, &text, 16., Some(92.), TextAlign::End, style);
            let actual = cache.layout(&mut fonts, &text, 16., Some(92.), TextAlign::End, style);
            assert_eq!(actual.len(), expected.len());
            for (a, b) in actual.iter().zip(expected) {
                assert_eq!(*a, b);
            }
            let ptr = actual[0].glyphs.as_ptr();
            assert_eq!(*first.get_or_insert(ptr), ptr);
            assert!(cache.entries.last().unwrap().stable >= text.matches('\n').count());
        }
        for width in 100..110 {
            cache.layout(&mut fonts, &text, 16., Some(width as f32), TextAlign::Start, style);
            assert!(cache.entries.iter().map(|e| e.text.len()).sum::<usize>() <= 256 * 1024);
        }
    }

    #[test]
    fn streamed_layout_matches_cold_layout() {
        let mut fonts = FontSet::load();
        let mut cache = StreamLayout::default();
        let mut text = "AV long_token_and_words ".repeat(12);
        let style = FontStyle { typography: crate::Typography::new(None, 0.35, false), ..Default::default() };
        let mut first = None;
        for ch in "AV e\u{301} 你好，👩‍💻 more_long_unbroken_tokens".chars() {
            text.push(ch);
            for width in [71.5, 124.25] {
                let expected = layout_clusters(&mut fonts, &text, 16., Some(width), TextAlign::Center, style);
                let actual = cache.layout(&mut fonts, &text, 16., Some(width), TextAlign::Center, style);
                assert_eq!(actual, expected);
                if width == 71.5 {
                    let ptr = actual[0].glyphs.as_ptr();
                    assert_eq!(*first.get_or_insert(ptr), ptr);
                    assert!(cache.entries.last().unwrap().stable > 0);
                }
            }
        }
    }
}
