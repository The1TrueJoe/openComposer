//! A PDF's text as lines of cells: characters with their positions, grouped into lines by
//! height on the page and into cells where a gap is wider than a space, so a table's columns
//! come out as separate cells.
//!
//! What it is not: OCR. A scanned proposal has no text layer and is refused with that said.

use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::Serialize;

/// One character as the PDF draws it. `y` is measured down from the top of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct Glyph {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    /// Where the pen is after it.
    pub end: f64,
    /// The text size it's drawn at.
    pub size: f64,
    pub text: String,
}

/// A run of text with no wide gap in it: a table cell, or a whole line of prose.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cell {
    pub x: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Line {
    pub page: u32,
    pub y: f64,
    pub size: f64,
    pub cells: Vec<Cell>,
}

impl Line {
    /// The line's words, cells separated by a single space.
    pub fn text(&self) -> String {
        self.cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" ")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("openComposer couldn't read this PDF: {0}")]
    Unreadable(String),
    #[error("this PDF has no text to read, so it is probably a scan. Ask for the proposal as a PDF saved from the quoting tool rather than scanned.")]
    NoText,
}

/// A gap wider than this many times the text size starts a new cell.
const COLUMN_GAP: f64 = 0.9;
/// A gap wider than this is a space between words.
const WORD_GAP: f64 = 0.12;
/// This many space characters in a row also start a new cell (text laid out with spaces).
const COLUMN_SPACES: usize = 3;

/// Every page's lines, top to bottom. Encrypted files are opened with the empty password,
/// which is how most quoting tools protect them (against editing, not reading).
pub fn read_pdf(bytes: &[u8]) -> Result<Vec<Line>, ReadError> {
    // The PDF library can panic on a damaged file; that is an unreadable file, not a crash.
    let glyphs = catch_unwind(AssertUnwindSafe(|| glyphs(bytes)))
        .map_err(|_| ReadError::Unreadable("its text couldn't be decoded".into()))??;
    let lines = layout(glyphs);
    if lines.is_empty() {
        return Err(ReadError::NoText);
    }
    Ok(lines)
}

fn glyphs(bytes: &[u8]) -> Result<Vec<Glyph>, ReadError> {
    let mut doc = pdf_extract::Document::load_mem(bytes).map_err(|e| ReadError::Unreadable(e.to_string()))?;
    if doc.is_encrypted() {
        doc.decrypt("").map_err(|_| ReadError::Unreadable("it is protected with a password".into()))?;
    }
    let mut c = Collect { page: 0, height: 0.0, glyphs: Vec::new() };
    pdf_extract::output_doc(&doc, &mut c).map_err(|e| ReadError::Unreadable(format!("{e:?}")))?;
    Ok(c.glyphs)
}

struct Collect {
    page: u32,
    height: f64,
    glyphs: Vec<Glyph>,
}

impl pdf_extract::OutputDev for Collect {
    fn begin_page(&mut self, page_num: u32, media_box: &pdf_extract::MediaBox, _art_box: Option<(f64, f64, f64, f64)>) -> Result<(), pdf_extract::OutputError> {
        self.page = page_num;
        self.height = media_box.ury - media_box.lly;
        Ok(())
    }

    fn end_page(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }

    fn output_character(&mut self, trm: &pdf_extract::Transform, width: f64, _spacing: f64, font_size: f64, char: &str) -> Result<(), pdf_extract::OutputError> {
        // The size as drawn: the font size through the text matrix (a square of the same area).
        let sx = font_size * (trm.m11 + trm.m21);
        let sy = font_size * (trm.m12 + trm.m22);
        let size = (sx * sy).abs().sqrt();
        let size = if size.is_finite() && size > 0.0 { size } else { font_size.abs().max(1.0) };
        let x = trm.m31;
        self.glyphs.push(Glyph { page: self.page, x, y: self.height - trm.m32, end: x + width * size, size, text: char.to_string() });
        Ok(())
    }

    fn begin_word(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }

    fn end_word(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }

    fn end_line(&mut self) -> Result<(), pdf_extract::OutputError> {
        Ok(())
    }
}

/// Characters into lines and cells. Pure, so it is tested without a PDF.
pub fn layout(mut glyphs: Vec<Glyph>) -> Vec<Line> {
    glyphs.retain(|g| g.x.is_finite() && g.y.is_finite() && g.end.is_finite());
    glyphs.sort_by(|a, b| a.page.cmp(&b.page).then(a.y.total_cmp(&b.y)).then(a.x.total_cmp(&b.x)));
    let mut rows: Vec<Vec<Glyph>> = Vec::new();
    for g in glyphs {
        let same = rows
            .last()
            .and_then(|r| r.first())
            .is_some_and(|f| f.page == g.page && (g.y - f.y).abs() <= 0.45 * f.size.max(g.size));
        match rows.last_mut() {
            Some(r) if same => r.push(g),
            _ => rows.push(vec![g]),
        }
    }
    rows.into_iter().filter_map(row_line).collect()
}

fn row_line(mut row: Vec<Glyph>) -> Option<Line> {
    row.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut sizes: Vec<f64> = row.iter().map(|g| g.size).collect();
    sizes.sort_by(f64::total_cmp);
    let size = sizes.get(sizes.len() / 2).copied().unwrap_or(10.0).max(1.0);
    let (page, y) = (row.first()?.page, row.first()?.y);
    let mut cells: Vec<Cell> = Vec::new();
    let mut cur: Option<Cell> = None;
    let mut blanks = 0usize;
    for g in &row {
        if g.text.trim().is_empty() {
            if let Some(c) = cur.as_mut() {
                blanks += 1;
                // A space still moves the pen: on its own it mustn't look like a column gap.
                c.end = c.end.max(g.end);
            }
            continue;
        }
        match cur.as_mut() {
            Some(c) => {
                let gap = g.x - c.end;
                if gap > COLUMN_GAP * size || blanks >= COLUMN_SPACES {
                    cells.extend(cur.take());
                    cur = Some(Cell { x: g.x, end: g.end, text: g.text.clone() });
                } else {
                    if blanks > 0 || gap > WORD_GAP * size {
                        c.text.push(' ');
                    }
                    c.text.push_str(&g.text);
                    c.end = c.end.max(g.end);
                }
            }
            None => cur = Some(Cell { x: g.x, end: g.end, text: g.text.clone() }),
        }
        blanks = 0;
    }
    cells.extend(cur);
    for c in &mut cells {
        c.text = c.text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    cells.retain(|c| !c.text.is_empty());
    (!cells.is_empty()).then_some(Line { page, y, size, cells })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A word drawn at `x` on line `y`, 10 pt, each character half an em wide.
    fn word(out: &mut Vec<Glyph>, x: f64, y: f64, s: &str) {
        let mut at = x;
        for ch in s.chars() {
            out.push(Glyph { page: 1, x: at, y, end: at + 5.0, size: 10.0, text: ch.to_string() });
            at += 5.0;
        }
    }

    #[test]
    fn columns_become_cells_and_spaces_stay_words() {
        let mut g = Vec::new();
        word(&mut g, 50.0, 100.0, "Sony");
        word(&mut g, 72.0, 100.0, "TV"); // 2 pt gap: a space
        word(&mut g, 200.0, 100.2, "XBR-65"); // a column away, a hair lower
        word(&mut g, 50.0, 115.0, "Next");
        let lines = layout(g);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["Sony TV", "XBR-65"]);
        assert_eq!(lines[1].text(), "Next");
    }

    #[test]
    fn runs_of_spaces_split_columns() {
        let mut g = Vec::new();
        word(&mut g, 50.0, 100.0, "Den    2");
        let lines = layout(g);
        assert_eq!(lines[0].cells.len(), 2);
    }

    #[test]
    fn rubbish_is_refused_not_a_crash() {
        assert!(matches!(read_pdf(b"not a pdf at all"), Err(ReadError::Unreadable(_))));
    }
}
