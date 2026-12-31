//! Finding rooms and equipment in a proposal's lines, without any AI.
//!
//! Two layouts are read, and a document may mix them:
//! - tables, found by their column headings (Room, Manufacturer, Model, Qty, Description…),
//!   with rooms either in a column or as heading rows between the items;
//! - lines: a room heading followed by its items, or `Room: item; item` on one line.
//!
//! Anything that looks like equipment but comes before any room goes in an "Unassigned" room
//! for the person to sort out.

use crate::layout::Line;
use crate::model::{Item, Kind, Plan, Room};
use crate::words;

/// One item as found, before it is classified.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub room: Option<String>,
    pub manufacturer: String,
    pub model: String,
    pub description: String,
    pub quantity: Option<u32>,
    pub buttons: Option<u32>,
    pub page: u32,
    pub line: String,
}

pub const UNASSIGNED: &str = "Unassigned";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Col {
    Room,
    Maker,
    Model,
    Qty,
    Desc,
    /// Prices, notes and other columns that don't describe the item.
    Other,
}

fn heading_role(t: &str) -> Option<Col> {
    let t = t.trim().trim_end_matches([':', '.']).to_lowercase();
    Some(match t.as_str() {
        "room" | "location" | "area" | "zone" | "room / area" | "room/area" | "space" | "room name" => Col::Room,
        "manufacturer" | "brand" | "make" | "mfr" | "mfg" | "vendor" | "maker" => Col::Maker,
        "model" | "model #" | "model no" | "model number" | "part" | "part #" | "part number" | "part no" | "sku" | "item #" | "mpn" => Col::Model,
        "qty" | "quantity" | "count" | "units" | "qty." => Col::Qty,
        "description" | "item" | "product" | "equipment" | "item description" | "product description" | "device" => Col::Desc,
        "price" | "unit price" | "each" | "unit" | "ext" | "ext." | "extended" | "total" | "amount" | "cost" | "msrp" | "line total"
        | "subtotal" | "notes" | "category" | "type" | "sell" | "retail" => Col::Other,
        _ => return None,
    })
}

/// A table's columns: each one's role and where it sits.
struct Table {
    cols: Vec<(Col, f64, f64)>,
}

impl Table {
    /// The line's column headings, if it is a table's heading row.
    fn from_heading(l: &Line) -> Option<Table> {
        if l.cells.len() < 2 {
            return None;
        }
        let roles: Vec<Option<Col>> = l.cells.iter().map(|c| heading_role(&c.text)).collect();
        let describing = roles.iter().filter(|r| matches!(r, Some(c) if *c != Col::Other)).count();
        let known = roles.iter().filter(|r| r.is_some()).count();
        if describing < 2 || known * 10 < l.cells.len() * 6 {
            return None;
        }
        Some(Table { cols: l.cells.iter().zip(roles).map(|(c, r)| (r.unwrap_or(Col::Other), c.x, c.end)).collect() })
    }

    /// The column a cell starting at `x` belongs to: halfway between headings is the border.
    fn column(&self, x: f64) -> Col {
        for k in 0..self.cols.len() - 1 {
            let border = (self.cols[k].2 + self.cols[k + 1].1) / 2.0;
            if x < border {
                return self.cols[k].0;
            }
        }
        self.cols[self.cols.len() - 1].0
    }

    fn has(&self, c: Col) -> bool {
        self.cols.iter().any(|(r, _, _)| *r == c)
    }
}

#[derive(Default)]
struct Row {
    room: String,
    maker: String,
    model: String,
    qty: String,
    desc: String,
    other: usize,
}

fn push(s: &mut String, t: &str) {
    if !s.is_empty() {
        s.push(' ');
    }
    s.push_str(t);
}

/// Every item in the lines, in order, and how they were found (`tables` or `lines`).
pub fn find(lines: &[Line]) -> (Vec<Found>, &'static str) {
    let mut out: Vec<Found> = Vec::new();
    let mut room: Option<String> = None;
    let mut table: Option<Table> = None;
    let mut tables = 0usize;
    // Where the last item was drawn, to tell a wrapped description from a new heading.
    let mut last_y: Option<(u32, f64)> = None;
    for l in lines {
        if let Some(t) = Table::from_heading(l) {
            table = Some(t);
            tables += 1;
            continue;
        }
        let text = l.text();
        if words::is_total(&text) || text.chars().all(|c| !c.is_alphanumeric()) {
            continue;
        }
        if let Some(t) = &table {
            // A line of prose under a table (terms, a signature) ends it.
            if l.cells.len() == 1 && l.cells[0].text.split_whitespace().count() > 12 {
                table = None;
            } else {
                table_row(t, l, &mut room, &mut out, &mut last_y);
                continue;
            }
        }
        line_row(l, &text, &mut room, &mut out);
        last_y = None;
    }
    (out, if tables > 0 { "tables" } else { "lines" })
}

fn table_row(t: &Table, l: &Line, room: &mut Option<String>, out: &mut Vec<Found>, last_y: &mut Option<(u32, f64)>) {
    let mut r = Row::default();
    for c in &l.cells {
        match t.column(c.x) {
            Col::Room => push(&mut r.room, &c.text),
            Col::Maker => push(&mut r.maker, &c.text),
            Col::Model => push(&mut r.model, &c.text),
            Col::Qty => push(&mut r.qty, &c.text),
            Col::Desc => push(&mut r.desc, &c.text),
            Col::Other => r.other += 1,
        }
    }
    let text = l.text();
    if !r.room.is_empty() {
        *room = Some(r.room.trim_end_matches(':').trim().to_string());
    }
    let qty = words::quantity_cell(&r.qty);
    let only_one = l.cells.len() == 1;
    // A heading row between items: one cell, no quantity, and it reads as a room.
    if only_one && qty.is_none() && r.room.is_empty() {
        let gap = last_y.is_some_and(|(p, y)| p != l.page || l.y - y > 1.7 * l.size);
        if let Some(name) = words::room_heading(&text) {
            if gap || last_y.is_none() || title_like(&text) {
                *room = Some(name);
                *last_y = None;
                return;
            }
        }
        if !looks_like_equipment(&text) {
            // A description that wrapped onto a second line.
            let close = last_y.is_some() && !gap;
            if let Some(prev) = out.last_mut().filter(|_| close) {
                push(&mut prev.description, &words::without_prices(&text));
                prev.line = format!("{} {}", prev.line, text);
                *last_y = Some((l.page, l.y));
            }
            return;
        }
    }
    if r.maker.is_empty() && r.model.is_empty() && r.desc.is_empty() {
        // Only a room (and maybe money) on this row.
        return;
    }
    let desc = words::without_prices(&r.desc);
    let (qty, desc) = match qty {
        Some(q) => (Some(q), desc),
        None if !t.has(Col::Qty) => words::take_quantity(&desc),
        None => (None, desc),
    };
    let mut maker = r.maker.trim().to_string();
    let mut model = r.model.trim().to_string();
    let all = format!("{maker} {model} {desc}");
    if maker.is_empty() {
        maker = words::maker_in(&all).map(|m| m.0.to_string()).or_else(|| words::maker_of_model(&model).map(String::from)).unwrap_or_default();
    } else if let Some(shown) = words::known_maker(&maker) {
        maker = shown.to_string();
    }
    if model.is_empty() {
        let after = words::maker_in(&desc).map(|m| m.2).unwrap_or(0);
        model = words::model_in(&desc, after).unwrap_or_default();
    }
    out.push(Found {
        room: room.clone(),
        manufacturer: maker,
        model,
        description: desc.clone(),
        quantity: qty,
        buttons: words::buttons_in(&all),
        page: l.page,
        line: text,
    });
    *last_y = Some((l.page, l.y));
}

fn line_row(l: &Line, text: &str, room: &mut Option<String>, out: &mut Vec<Found>) {
    let bullet = text.trim_start().starts_with(['•', '-', '*', '·', '▪', '–', '◦', '○']);
    let body = text.trim_start().trim_start_matches(['•', '-', '*', '·', '▪', '–', '◦', '○']).trim();
    // "Living Room: Sony TV; Apple TV 4K"
    if !bullet {
        if let Some((left, right)) = body.split_once(':') {
            let right = right.trim();
            if !right.is_empty() && !words::is_label(left) {
                if let Some(name) = words::room_heading(&format!("{left}:")) {
                    *room = Some(name);
                    for part in split_items(right) {
                        if let Some(f) = item(&part, room, l, text) {
                            out.push(f);
                        }
                    }
                    return;
                }
            }
        }
    }
    if !bullet && !looks_like_equipment(body) {
        if let Some(name) = words::room_heading(body) {
            *room = Some(name);
            return;
        }
        // Under a room, a short line naming a kind of device is an item too ("In-ceiling
        // speakers (pair)"); a sentence is not.
        let short = body.split_whitespace().count() <= 10 && !body.ends_with('.');
        if !(room.is_some() && short && words::kind_of("", "", body) != Kind::Other) {
            return;
        }
    }
    if words::is_label(body.split(':').next().unwrap_or_default()) && body.contains(':') {
        return;
    }
    if let Some(f) = item(body, room, l, text) {
        out.push(f);
    }
}

/// Every longer word starts with a capital, as a heading's do.
fn title_like(t: &str) -> bool {
    t.split_whitespace().filter(|w| w.len() > 3).all(|w| w.chars().next().is_some_and(|c| c.is_uppercase()))
}

/// Words a line of equipment has: a count, a maker we know or a model number.
fn looks_like_equipment(t: &str) -> bool {
    let (q, rest) = words::take_quantity(t);
    q.is_some() || words::maker_in(&rest).is_some() || rest.split_whitespace().any(words::is_model)
}

/// One line's items: `;` always separates them; `,` does when every part names equipment.
fn split_items(t: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for semi in t.split(';') {
        let commas: Vec<&str> = semi.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
        if commas.len() > 1 && commas.iter().all(|c| looks_like_equipment(c)) {
            parts.extend(commas.into_iter().map(String::from));
        } else if !semi.trim().is_empty() {
            parts.push(semi.trim().to_string());
        }
    }
    parts
}

fn item(t: &str, room: &Option<String>, l: &Line, line: &str) -> Option<Found> {
    let t = words::without_prices(t);
    let (qty, rest) = words::take_quantity(&t);
    if rest.trim().is_empty() {
        return None;
    }
    let maker = words::maker_in(&rest);
    let model = words::model_in(&rest, maker.map(|m| m.2).unwrap_or(0)).unwrap_or_default();
    let manufacturer = maker.map(|m| m.0.to_string()).or_else(|| words::maker_of_model(&model).map(String::from)).unwrap_or_default();
    Some(Found {
        room: room.clone(),
        manufacturer,
        model,
        description: rest.trim().to_string(),
        quantity: qty,
        buttons: words::buttons_in(&rest),
        page: l.page,
        line: line.to_string(),
    })
}

/// Found items into a plan's rooms, classified and named. Ids follow reading order.
pub fn plan(found: Vec<Found>, source: &str, read_by: &str) -> Plan {
    let mut rooms: Vec<Room> = Vec::new();
    for (n, f) in found.into_iter().enumerate() {
        let room_name = f.room.clone().filter(|r| !r.trim().is_empty()).unwrap_or_else(|| UNASSIGNED.to_string());
        let kind = words::kind_of(&f.manufacturer, &f.model, &f.description);
        let buttons = f.buttons.filter(|_| kind == Kind::Keypad);
        let it = Item {
            id: format!("i{}", n + 1),
            name: words::default_name(&f.manufacturer, &f.model, &f.description, kind, buttons),
            manufacturer: f.manufacturer,
            model: f.model,
            description: f.description,
            quantity: f.quantity.unwrap_or(1),
            kind,
            buttons,
            skip: kind.needs_no_driver(),
            page: f.page,
            line: f.line,
            ..Default::default()
        };
        // Rooms by name, case aside: a room that comes back later in the document is the same room.
        match rooms.iter_mut().find(|r| r.name.eq_ignore_ascii_case(&room_name)) {
            Some(r) => r.items.push(it),
            None => rooms.push(Room { name: room_name, items: vec![it] }),
        }
    }
    let mut notes = Vec::new();
    if let Some(r) = rooms.iter().find(|r| r.name == UNASSIGNED) {
        notes.push(format!("{} item{} came before any room heading; pick a room for them.", r.items.len(), if r.items.len() == 1 { "" } else { "s" }));
    }
    let controllers = rooms.iter().flat_map(|r| &r.items).filter(|i| i.kind == Kind::Controller).count();
    if controllers > 0 {
        notes.push("Controllers are listed but not added: the project already has its controller.".into());
    }
    let mut p = Plan { source: source.to_string(), read_by: read_by.to_string(), rooms, connections: Vec::new(), notes };
    for i in p.rooms.iter_mut().flat_map(|r| r.items.iter_mut()) {
        if i.kind == Kind::Controller {
            i.skip = true;
        }
    }
    p.connections = crate::suggest::suggest(&p);
    p
}
