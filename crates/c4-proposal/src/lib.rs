//! A draft project plan from an installer's proposal or quote PDF.
//!
//! - [`layout`] turns the PDF's text into lines of cells (table columns stay apart).
//! - [`read`] finds rooms and equipment in those lines without any AI: tables by their column
//!   headings, and room headings or `Room: item` lines.
//! - [`words`] reads one item: quantity, maker, model, keypad buttons, kind of device.
//! - [`matching`] scores drivers against an item; the caller does the searching.
//! - [`suggest`] offers the connections such equipment usually has, never accepted by itself.
//!
//! What it is not: a project writer. Loading a plan into a project is the caller's, through
//! its own change and approval path.

pub mod layout;
pub mod matching;
pub mod model;
pub mod read;
pub mod suggest;
pub mod words;

/// Read a proposal PDF into a plan with no drivers picked yet.
pub fn draft(pdf: &[u8], source: &str) -> Result<model::Plan, layout::ReadError> {
    let lines = layout::read_pdf(pdf)?;
    let (found, read_by) = read::find(&lines);
    Ok(read::plan(found, source, read_by))
}

/// A proposal's text, a line per line with cells apart, for a reader that isn't [`read`]
/// (the in-app agent). Page breaks are marked.
pub fn text(pdf: &[u8]) -> Result<String, layout::ReadError> {
    let lines = layout::read_pdf(pdf)?;
    let mut out = String::new();
    let mut page = 0;
    for l in &lines {
        if l.page != page {
            page = l.page;
            out.push_str(&format!("--- page {page} ---\n"));
        }
        out.push_str(&l.cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join(" | "));
        out.push('\n');
    }
    Ok(out)
}
