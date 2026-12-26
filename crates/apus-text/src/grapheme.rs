const TABLE: &[u8] = include_bytes!("../unicode/grapheme.bin");
const CLASS: u8 = 15;
const CR: u8 = 1;
const LF: u8 = 2;
const CONTROL: u8 = 3;
const L: u8 = 4;
const V: u8 = 5;
const T: u8 = 6;
const LV: u8 = 7;
const LVT: u8 = 8;
const EXTEND: u8 = 9;
const ZWJ: u8 = 10;
const SPACING_MARK: u8 = 11;
const PREPEND: u8 = 12;
const REGIONAL: u8 = 13;
const CONSONANT: u8 = 16;
const INDIC_EXTEND: u8 = 32;
const LINKER: u8 = 64;
const PICTOGRAPH: u8 = 128;

fn properties(ch: char) -> u8 {
    let code = ch as usize;
    let page = TABLE[code >> 8] as usize;
    TABLE[0x1100 + page * 256 + (code & 255)]
}

pub(crate) fn emoji_candidate(ch: char) -> bool {
    let p = properties(ch);
    p & PICTOGRAPH != 0 || p & CLASS == REGIONAL || matches!(ch, '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}')
}

fn boundary(text: &str, at: usize) -> bool {
    if at == 0 || at == text.len() {
        return true;
    }
    let mut prior = text[..at].chars().rev().map(properties);
    let left = prior.next().unwrap();
    let right = properties(text[at..].chars().next().unwrap());
    match (left & CLASS, right & CLASS) {
        (CR, LF) => false,
        (CR | LF | CONTROL, _) | (_, CR | LF | CONTROL) => true,
        (L, L | V | LV | LVT) | (LV | V, V | T) | (LVT | T, T) => false,
        (_, EXTEND | ZWJ | SPACING_MARK) | (PREPEND, _) => false,
        (_, _) if right & CONSONANT != 0 && left & (INDIC_EXTEND | LINKER) != 0 => {
            let mut linked = left & LINKER != 0;
            for p in prior {
                if p & (INDIC_EXTEND | LINKER) == 0 {
                    return !linked || p & CONSONANT == 0;
                }
                linked |= p & LINKER != 0;
            }
            true
        }
        (ZWJ, _) if right & PICTOGRAPH != 0 => prior.find(|p| p & CLASS != EXTEND).is_none_or(|p| p & PICTOGRAPH == 0),
        (REGIONAL, REGIONAL) => prior.take_while(|p| p & CLASS == REGIONAL).count() % 2 == 1,
        _ => true,
    }
}

pub fn clamp_caret(text: &str, offset: usize) -> usize {
    let at = text.floor_char_boundary(offset);
    if boundary(text, at) {
        at
    } else {
        prev_grapheme(text, at)
    }
}

pub fn prev_grapheme(text: &str, offset: usize) -> usize {
    text[..text.floor_char_boundary(offset)]
        .char_indices()
        .rev()
        .map(|(i, _)| i)
        .find(|&i| boundary(text, i))
        .unwrap_or(0)
}

pub fn next_grapheme(text: &str, offset: usize) -> usize {
    let at = text.floor_char_boundary(offset);
    text[at..].char_indices().skip(1).map(|(i, _)| at + i).find(|&i| boundary(text, i)).unwrap_or(text.len())
}

pub(crate) fn indices(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut start = 0;
    std::iter::from_fn(move || {
        let rest = &text[start..];
        if rest.is_empty() {
            return None;
        }
        let len = next_grapheme(rest, 0);
        let item = (start, &rest[..len]);
        start += len;
        Some(item)
    })
}

#[test]
fn unicode_grapheme_breaks() {
    for line in include_str!("../unicode/breaks.txt").lines() {
        let mut text = String::new();
        let mut expected = Vec::new();
        for token in line.split_whitespace() {
            match token {
                "\u{f7}" => expected.push(text.len()),
                "\u{d7}" => (),
                hex => text.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap()),
            }
        }
        let mut actual: Vec<_> = indices(&text).map(|(i, _)| i).collect();
        actual.push(text.len());
        assert_eq!(actual, expected, "{line}");
        for pair in expected.windows(2) {
            assert_eq!(prev_grapheme(&text, pair[1]), pair[0], "{line}");
            for i in pair[0]..pair[1] {
                assert_eq!(clamp_caret(&text, i), pair[0], "{line}");
                assert_eq!(next_grapheme(&text, i), pair[1], "{line}");
            }
        }
    }
}
