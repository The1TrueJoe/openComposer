//! A printable report as plain data: facts, tables and indented scripts in sections, rendered
//! to Markdown and CSV here and to HTML by the UI (which prints it).
//!
//! Knows nothing about Control4 or the project model, so it could be its own crate. It doesn't
//! decide what goes in a report; `kinds.rs` does.

use serde::Serialize;

/// Who prepared the report, shown in its header.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Branding {
    pub dealer: Option<String>,
    /// A line under the dealer's name: phone, email, website.
    pub contact: Option<String>,
    /// A `data:` URL, so the report needs nothing else to render or print.
    pub logo: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub kind: String,
    pub title: String,
    /// What it is about (the project's name).
    pub subject: String,
    pub generated: String,
    pub branding: Branding,
    pub facts: Vec<Fact>,
    pub sections: Vec<Section>,
    /// What couldn't be read, in words.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

pub fn fact(label: &str, value: impl ToString) -> Fact {
    Fact { label: label.into(), value: value.to_string() }
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub intro: Option<String>,
    pub blocks: Vec<Block>,
    /// One room's section: printed on a page of its own when each room starts a new page.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub room: bool,
}

impl Section {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), intro: None, blocks: vec![], room: false }
    }
    pub fn intro(mut self, text: impl Into<String>) -> Self {
        self.intro = Some(text.into());
        self
    }
    pub fn room(mut self) -> Self {
        self.room = true;
        self
    }
    pub fn block(mut self, b: Block) -> Self {
        self.blocks.push(b);
        self
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Table(Table),
    Script(Script),
    Facts { facts: Vec<Fact> },
}

#[derive(Clone, Debug, Serialize)]
pub struct Column {
    pub name: String,
    /// Values are six-digit RGB colours, shown with a swatch.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub color: bool,
    /// Share of the table's width, relative to the other columns; `None` sizes it to fit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u16>,
}

/// Rows under named columns. With `group_by`, rows sharing that column's value are shown
/// together under it as a heading (rows must already be sorted that way); CSV keeps the column.
#[derive(Clone, Debug, Serialize)]
pub struct Table {
    /// Stable name for picking one table to export (`engraving`, `connections`…).
    pub id: String,
    pub title: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_by: Option<usize>,
    /// What to say when there are no rows.
    pub empty: String,
}

impl Table {
    pub fn new(id: &str, title: &str, columns: &[&str]) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            columns: columns.iter().map(|c| Column { name: (*c).into(), color: false, width: None }).collect(),
            rows: vec![],
            group_by: None,
            empty: "Nothing to list.".into(),
        }
    }
    pub fn colors(mut self, cols: &[usize]) -> Self {
        for &i in cols {
            self.columns[i].color = true;
        }
        self
    }
    /// Fixed column shares, one per column, so long names don't squeeze a column into breaking.
    pub fn widths(mut self, w: &[u16]) -> Self {
        for (c, &w) in self.columns.iter_mut().zip(w) {
            c.width = Some(w);
        }
        self
    }
    pub fn group_by(mut self, col: usize) -> Self {
        self.group_by = Some(col);
        self
    }
    pub fn empty(mut self, text: &str) -> Self {
        self.empty = text.into();
        self
    }
    pub fn push(&mut self, row: Vec<String>) {
        debug_assert_eq!(row.len(), self.columns.len());
        self.rows.push(row);
    }

    /// The table as CSV (RFC 4180), header first.
    pub fn to_csv(&self) -> String {
        let mut w = csv::Writer::from_writer(Vec::new());
        // Writing to memory only fails on a ragged row, which `push` rules out.
        let _ = w.write_record(self.columns.iter().map(|c| c.name.as_str()));
        for r in &self.rows {
            let _ = w.write_record(r);
        }
        String::from_utf8(w.into_inner().unwrap_or_default()).unwrap_or_default()
    }

    fn markdown(&self, out: &mut String) {
        if self.rows.is_empty() {
            out.push_str(&format!("_{}_\n\n", self.empty));
            return;
        }
        let shown: Vec<usize> = (0..self.columns.len()).filter(|i| Some(*i) != self.group_by).collect();
        let header = |out: &mut String| {
            out.push_str(&format!("| {} |\n", shown.iter().map(|&i| md_cell(&self.columns[i].name)).collect::<Vec<_>>().join(" | ")));
            out.push_str(&format!("|{}\n", " --- |".repeat(shown.len())));
        };
        let mut group: Option<&str> = None;
        for (n, r) in self.rows.iter().enumerate() {
            if let Some(g) = self.group_by {
                if group != Some(r[g].as_str()) {
                    if n > 0 {
                        out.push('\n');
                    }
                    group = Some(r[g].as_str());
                    out.push_str(&format!("**{}**\n\n", md_cell(&r[g])));
                    header(out);
                }
            } else if n == 0 {
                header(out);
            }
            out.push_str(&format!("| {} |\n", shown.iter().map(|&i| md_cell(&r[i])).collect::<Vec<_>>().join(" | ")));
        }
        out.push('\n');
    }
}

/// An event's lines of code, nested as written.
#[derive(Clone, Debug, Serialize)]
pub struct Script {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Line {
    pub depth: usize,
    pub text: String,
    pub enabled: bool,
}

/// A table cell's text can't break the row: pipes escaped, line breaks flattened.
fn md_cell(s: &str) -> String {
    s.replace('\\', "\\\\").replace('|', "\\|").replace(['\r', '\n'], " ")
}

impl Report {
    pub fn tables(&self) -> impl Iterator<Item = &Table> {
        self.sections.iter().flat_map(|s| &s.blocks).filter_map(|b| match b {
            Block::Table(t) => Some(t),
            _ => None,
        })
    }

    pub fn table(&self, id: &str) -> Option<&Table> {
        self.tables().find(|t| t.id.eq_ignore_ascii_case(id))
    }

    pub fn to_markdown(&self) -> String {
        let mut out = format!("# {}: {}\n\n", self.title, md_cell(&self.subject));
        let mut by = vec![format!("Generated {}", self.generated)];
        if let Some(d) = self.branding.dealer.as_deref().filter(|d| !d.is_empty()) {
            by.insert(0, format!("Prepared by {d}"));
        }
        if let Some(c) = self.branding.contact.as_deref().filter(|c| !c.is_empty()) {
            by.push(c.to_string());
        }
        out.push_str(&format!("{}\n\n", by.join(" · ")));
        facts_md(&self.facts, &mut out);
        for s in &self.sections {
            out.push_str(&format!("## {}\n\n", s.title));
            if let Some(i) = &s.intro {
                out.push_str(&format!("{i}\n\n"));
            }
            for b in &s.blocks {
                match b {
                    Block::Table(t) => t.markdown(&mut out),
                    Block::Facts { facts } => facts_md(facts, &mut out),
                    Block::Script(sc) => {
                        match &sc.subtitle {
                            Some(sub) => out.push_str(&format!("### {} ({})\n\n", sc.title, sub)),
                            None => out.push_str(&format!("### {}\n\n", sc.title)),
                        }
                        if sc.lines.is_empty() {
                            out.push_str("_No lines._\n");
                        }
                        for l in &sc.lines {
                            let text = l.text.replace(['\r', '\n'], " ");
                            let text = if l.enabled { text } else { format!("~~{text}~~ (disabled)") };
                            out.push_str(&format!("{}- {}\n", "  ".repeat(l.depth), text));
                        }
                        out.push('\n');
                    }
                }
            }
        }
        if !self.notes.is_empty() {
            out.push_str("## Notes\n\n");
            for n in &self.notes {
                out.push_str(&format!("- {n}\n"));
            }
            out.push('\n');
        }
        out
    }
}

fn facts_md(facts: &[Fact], out: &mut String) {
    if facts.is_empty() {
        return;
    }
    for f in facts {
        out.push_str(&format!("- **{}:** {}\n", f.label, f.value));
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Report {
        let mut t = Table::new("wiring", "Wiring", &["Room", "Device", "Note"]).group_by(0);
        t.push(vec!["Den".into(), "TV".into(), "a | b".into()]);
        t.push(vec!["Den".into(), "Receiver".into(), "line\nbreak".into()]);
        t.push(vec!["Kitchen".into(), "Speaker".into(), "say \"hi\", ok".into()]);
        Report {
            kind: "connections".into(), title: "Connections report".into(), subject: "Home".into(), generated: "2026-12-25 10:00".into(),
            branding: Branding { dealer: Some("Acme AV".into()), ..Default::default() },
            facts: vec![fact("Rooms", 2)],
            sections: vec![
                Section::new("Wiring").block(Block::Table(t)),
                Section::new("Den").block(Block::Script(Script {
                    title: "When pressed".into(), subtitle: Some("Keypad".into()),
                    lines: vec![Line { depth: 0, text: "If x".into(), enabled: true }, Line { depth: 1, text: "Do y".into(), enabled: false }],
                })),
            ],
            notes: vec!["One keypad didn't answer.".into()],
        }
    }

    #[test]
    fn csv_quotes_what_needs_it_and_keeps_the_group_column() {
        let r = sample();
        let csv = r.table("WIRING").unwrap().to_csv();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines[0], "Room,Device,Note");
        assert_eq!(lines[1], "Den,TV,a | b");
        assert!(csv.contains("\"line\nbreak\""));
        assert!(csv.contains("\"say \"\"hi\"\", ok\""));
    }

    #[test]
    fn markdown_groups_rows_and_escapes_cells() {
        let md = sample().to_markdown();
        assert!(md.starts_with("# Connections report: Home\n\nPrepared by Acme AV · Generated 2026-12-25 10:00"));
        assert!(md.contains("**Den**\n\n| Device | Note |"));
        assert!(md.contains("| TV | a \\| b |"));
        assert!(md.contains("| Receiver | line break |"));
        assert!(md.contains("**Kitchen**"));
        assert!(md.contains("### When pressed (Keypad)\n\n- If x\n  - ~~Do y~~ (disabled)"));
        assert!(md.contains("## Notes\n\n- One keypad didn't answer."));
    }
}
