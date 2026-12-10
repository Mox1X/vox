use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub struct Row {
    pub text: String,
    pub width: u16,
}

pub fn wrap(text: &str, width: u16) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut row = Row {
        text: String::new(),
        width: 0,
    };
    if width != 0 {
        for word in text.split_whitespace() {
            let word_width = word.width();
            let gap = usize::from(!row.text.is_empty());
            if usize::from(row.width) + gap + word_width > usize::from(width) {
                flush(&mut row, &mut rows);
            }
            if word_width <= usize::from(width) {
                if !row.text.is_empty() {
                    row.text.push(' ');
                    row.width += 1;
                }
                row.text.push_str(word);
                row.width += word_width as u16;
            } else {
                for glyph in word.graphemes(true) {
                    let (glyph, glyph_width) = if glyph.width() > usize::from(width) {
                        ("�", 1)
                    } else {
                        (glyph, glyph.width() as u16)
                    };
                    if glyph_width > width - row.width {
                        flush(&mut row, &mut rows);
                    }
                    row.text.push_str(glyph);
                    row.width += glyph_width;
                }
            }
        }
    }
    if rows.is_empty() || !row.text.is_empty() {
        rows.push(row);
    }
    rows
}

fn flush(row: &mut Row, rows: &mut Vec<Row>) {
    if !row.text.is_empty() {
        rows.push(Row {
            text: std::mem::take(&mut row.text),
            width: std::mem::take(&mut row.width),
        });
    }
}

pub fn shorten(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }
    if width == 0 {
        return Cow::Borrowed("");
    }
    let mut columns = 0;
    let mut end = 0;
    for (start, glyph) in text.grapheme_indices(true) {
        columns += glyph.width();
        if columns >= width {
            break;
        }
        end = start + glyph.len();
    }
    Cow::Owned(format!("{}…", text[..end].trim_end()))
}

pub fn clean(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_control) {
        text.chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect()
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_on_words_or_graphemes_and_preserves_blank_rows() {
        let rendered = |text, width| {
            wrap(text, width)
                .into_iter()
                .map(|row| row.text)
                .collect::<Vec<_>>()
        };
        assert_eq!(rendered("Море світла", 7), ["Море", "світла"]);
        assert_eq!(rendered("長い👩‍🚀e\u{301}f", 4), ["長い", "👩‍🚀e\u{301}f"]);
        assert_eq!(rendered("風", 1), ["�"]);
        assert_eq!(rendered("", 4), [""]);
        assert_eq!(shorten("e\u{301}👩‍🚀f", 3), "e\u{301}…");
    }
}
