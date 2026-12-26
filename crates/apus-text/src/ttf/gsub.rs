use super::{u16_at, Font};

impl Font {
    /// Match one complete emoji cluster using direct ccmp ligatures (Segoe UI Emoji).
    pub(crate) fn emoji_ligature(&self, text: &str) -> Option<u16> {
        let table = self.data.get(self.gsub.clone()?)?;
        let mut glyphs = [0; 16];
        let mut len = 0;
        // This font omits the emoji presentation selector from ligature components.
        for ch in text.chars().filter(|&ch| ch != '\u{fe0f}') {
            let id = self.glyph_index(ch);
            if id == 0 || id >= self.num_glyphs {
                return None;
            }
            *glyphs.get_mut(len)? = id;
            len += 1;
        }
        if len < 2 {
            return None;
        }
        let id = ligature(table, &glyphs[..len])?;
        (id != 0 && id < self.num_glyphs).then_some(id)
    }
}

// Offsets are relative to the containing table. Keep every read inside GSUB.
fn child(table: &[u8], field: usize) -> Option<&[u8]> {
    let offset = u16_at(table, field)? as usize;
    (offset != 0).then_some(())?;
    table.get(offset..)
}

fn records(table: &[u8], field: usize, size: usize) -> Option<std::slice::ChunksExact<'_, u8>> {
    let count = u16_at(table, field)? as usize;
    Some(table.get(field + 2..)?.get(..count * size)?.chunks_exact(size))
}

fn ligature(table: &[u8], glyphs: &[u16]) -> Option<u16> {
    if u16_at(table, 0)? != 1 {
        return None;
    }
    let features = child(table, 6)?;
    let lookups = child(table, 8)?;
    let record = records(features, 0, 6)?.find(|r| r.starts_with(b"ccmp"))?;
    let feature = features.get(u16_at(record, 4)? as usize..)?;
    // Bound repeated traversal even if many offsets alias the same records.
    let mut remaining = 64usize;
    for index in records(feature, 2, 2)?.take(64) {
        let i = u16_at(index, 0)?;
        if i >= u16_at(lookups, 0)? {
            return None;
        }
        let lookup = child(lookups, 2 + i as usize * 2)?;
        if u16_at(lookup, 0)? != 4 || u16_at(lookup, 2)? != 0 {
            continue;
        }
        for j in 0..u16_at(lookup, 4)? as usize {
            remaining = remaining.checked_sub(1)?;
            let sub = child(lookup, 6 + j * 2)?;
            if let Some(id) = match_set(sub, glyphs) {
                return Some(id);
            }
        }
    }
    None
}

fn match_set(sub: &[u8], glyphs: &[u16]) -> Option<u16> {
    let coverage = child(sub, 2)?;
    if u16_at(sub, 0)? != 1 || u16_at(coverage, 0)? != 1 {
        return None;
    }
    let first = glyphs.first()?.to_be_bytes();
    let index = records(coverage, 2, 2)?.position(|id| id == first)?;
    if index >= u16_at(sub, 4)? as usize {
        return None;
    }
    let set = child(sub, 6 + index * 2)?;
    for i in 0..u16_at(set, 0)? as usize {
        let lig = child(set, 2 + i * 2)?;
        if u16_at(lig, 2)? as usize == glyphs.len()
            && glyphs[1..].iter().enumerate().all(|(j, &id)| u16_at(lig, 4 + j * 2) == Some(id))
        {
            return u16_at(lig, 0);
        }
    }
    None
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn segoe_emoji_ligatures_have_outlines() {
        let root = std::env::var_os("WINDIR").unwrap();
        let path = std::path::PathBuf::from(root).join("Fonts/seguiemj.ttf");
        if !path.is_file() {
            return;
        }
        let data = std::fs::read(path).unwrap();
        let mut font = Font::parse(data.into(), 0).unwrap();
        let mut ids = Vec::new();
        for text in ["👩‍💻", "👨‍💻", "👩🏽‍💻", "❤️‍🔥"] {
            let id = font.emoji_ligature(text).expect(text);
            assert!(!ids.contains(&id));
            assert!(text.chars().all(|ch| font.glyph_index(ch) != id));
            assert!(font.outline(id).unwrap().contours.iter().any(|c| !c.is_empty()), "{text}");
            ids.push(id);
        }
        for text in ["", "👩", "👩‍", "👩💻", "👩‍💻x", "👩‍💻\u{10ffff}"] {
            assert_eq!(font.emoji_ligature(text), None, "{text}");
        }
        assert_eq!(font.emoji_ligature(&"👩".repeat(17)), None);
        let range = font.gsub.as_mut().unwrap();
        range.end = range.start + 10;
        assert_eq!(font.emoji_ligature("👩‍💻"), None);
    }
}
