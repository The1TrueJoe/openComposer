//! Renaming many items at once: the room's name added to the front of each name or taken off
//! it, or text found and replaced, over chosen items or every device in a room. One call shows
//! the old and new names (`preview`); the same call without it proposes them as one change of
//! `rename_item` ops, so one approval covers the lot and one undo takes it back.
//!
//! What it is not: renaming one item (that's `rename_item` in a `change`), or moving items.

use std::sync::Arc;

use c4_ops::Op;
use c4_project::{ItemKind, Project};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{actions::outcome, approvals, state::{App, AppError, AppResult}};

/// What to do to each name.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RenameRule {
    /// Put the item's room name in front ("Kitchen" + "Pendant" = "Kitchen Pendant"), unless
    /// the name starts with it already.
    AddRoom,
    /// Take the item's room name off the front, with the space, dash or colon after it.
    RemoveRoom,
    /// Replace every `find` in the name with `with` (empty `with` deletes it).
    Replace {
        find: String,
        #[serde(default)]
        with: String,
        /// Only where the letters' case matches too.
        #[serde(default)]
        match_case: bool,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenameManyArgs {
    /// Director id, name or host. Omit for the active Director.
    #[serde(default)]
    pub director: Option<String>,
    /// Items to rename, by id (a device or its only proxy, a room, a floor). Leave empty and
    /// give `room` for every device in a room.
    #[serde(default)]
    pub items: Vec<u32>,
    /// Every device in this room (added to `items`).
    #[serde(default)]
    pub room: Option<u32>,
    pub rule: RenameRule,
    /// Only say what the names would become; propose nothing.
    #[serde(default)]
    pub preview: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// One item's old and new name. `id` is the item that holds the name (a device's only proxy).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Rename {
    pub item: u32,
    pub id: u32,
    pub room: Option<String>,
    pub old: String,
    pub new: String,
    /// Why it's left as it is, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

/// Separators that may sit between a room's name and the rest.
const SEPARATORS: &[char] = &[' ', '-', '–', ':', '_', '·', '|', ','];

/// `name` with the room's name and the separators after it taken off the front (case ignored);
/// None when it doesn't start with the room's name as a whole word.
fn strip_room<'a>(name: &'a str, room: &str) -> Option<&'a str> {
    let room = room.trim();
    if room.is_empty() || name.len() < room.len() || !name.is_char_boundary(room.len()) {
        return None;
    }
    let (head, rest) = name.split_at(room.len());
    if head.to_lowercase() != room.to_lowercase() {
        return None;
    }
    // "Kitchenette Light" doesn't start with the room "Kitchen".
    if !(rest.is_empty() || rest.starts_with(SEPARATORS)) {
        return None;
    }
    Some(rest.trim_start_matches(SEPARATORS))
}

/// Replace every `find` in `s`, case ignored unless `match_case`.
fn replace(s: &str, find: &str, with: &str, match_case: bool) -> String {
    if find.is_empty() {
        return s.to_string();
    }
    if match_case {
        return s.replace(find, with);
    }
    let (lower, needle) = (s.to_lowercase(), find.to_lowercase());
    // Lower-casing can change byte lengths outside ASCII: fall back to an exact match there.
    if lower.len() != s.len() || needle.len() != find.len() {
        return s.replace(find, with);
    }
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    while let Some(i) = lower[at..].find(&needle) {
        out.push_str(&s[at..at + i]);
        out.push_str(with);
        at += i + needle.len();
    }
    out.push_str(&s[at..]);
    out
}

/// Runs of spaces left by a replacement become one, and the ends are trimmed.
fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The new name for `name` in `room` under `rule`, or why it stays.
fn apply(rule: &RenameRule, name: &str, room: Option<&str>, kind: ItemKind) -> Result<String, String> {
    match rule {
        RenameRule::AddRoom | RenameRule::RemoveRoom if kind != ItemKind::Device => {
            Err("Only devices take their room's name".into())
        }
        RenameRule::AddRoom => {
            let room = room.ok_or("Not in a room")?.trim();
            if strip_room(name, room).is_some() {
                return Err("Starts with the room's name already".into());
            }
            Ok(tidy(&format!("{room} {name}")))
        }
        RenameRule::RemoveRoom => {
            let room = room.ok_or("Not in a room")?;
            match strip_room(name, room) {
                None => Err("Doesn't start with the room's name".into()),
                Some(rest) if rest.trim().is_empty() => Err("Nothing would be left of the name".into()),
                Some(rest) => Ok(tidy(rest)),
            }
        }
        RenameRule::Replace { find, with, match_case } => {
            if find.is_empty() {
                return Err("Say what to find".into());
            }
            let new = tidy(&replace(name, find, with, *match_case));
            if new.is_empty() { Err("Nothing would be left of the name".into()) } else { Ok(new) }
        }
    }
}

/// The items `a` names, in project order, each once: what it says, and the devices of `room`.
fn targets(p: &Project, items: &[u32], room: Option<u32>) -> AppResult<Vec<u32>> {
    let mut ids: Vec<u32> = Vec::new();
    for &id in items {
        let it = p.item(id).ok_or_else(|| AppError::Other(format!("There's no item #{id} in the project.")))?;
        // A proxy that holds its device's name stands for the device.
        let id = match (it.kind, it.parent) {
            (ItemKind::Proxy, Some(dev)) if p.sole_proxy(dev).is_some_and(|x| x.id == id) => dev,
            _ => id,
        };
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if let Some(r) = room {
        let it = p.item(r).ok_or_else(|| AppError::Other(format!("There's no item #{r} in the project.")))?;
        if it.kind != ItemKind::Room {
            return Err(AppError::Other(format!("“{}” isn't a room.", p.name_of(r))));
        }
        for &c in &it.children {
            if p.item(c).is_some_and(|i| i.kind == ItemKind::Device) && !ids.contains(&c) {
                ids.push(c);
            }
        }
    }
    if ids.is_empty() {
        return Err(AppError::Other("Choose the items to rename, or a room.".into()));
    }
    Ok(ids)
}

/// Every item's old and new name. An item whose name doesn't change is left out of the change
/// with the reason.
pub fn plan(p: &Project, items: &[u32], room: Option<u32>, rule: &RenameRule) -> AppResult<Vec<Rename>> {
    Ok(targets(p, items, room)?
        .into_iter()
        .map(|item| {
            let it = &p.items[&item];
            let holder = p.sole_proxy(item).map_or(item, |x| x.id);
            let old = p.name_of(item);
            let room = p.room_of(item).filter(|r| r.id != item).map(|r| r.name.clone());
            let (new, skipped) = match apply(rule, &old, room.as_deref(), it.kind) {
                Ok(n) if n == old => (old.clone(), Some("Stays the same".into())),
                Ok(n) => (n, None),
                Err(why) => (old.clone(), Some(why)),
            };
            Rename { item, id: holder, room, old, new, skipped }
        })
        .collect())
}

pub async fn rename_many(app: &Arc<App>, a: RenameManyArgs, source: &str) -> AppResult<Value> {
    let s = app.session(a.director.as_deref()).await?;
    let snap = s.snapshot(false).await?;
    let renames = plan(&snap.project, &a.items, a.room, &a.rule)?;
    let changing = renames.iter().filter(|r| r.skipped.is_none()).count();
    if a.preview {
        return Ok(json!({ "renames": renames, "changing": changing }));
    }
    if changing == 0 {
        return Ok(json!({ "status": "unchanged", "message": "None of the names would change.", "renames": renames }));
    }
    app.ensure_writable(&app.resolve_director(Some(&s.id))?)?;
    let ops: Vec<Op> = renames.iter().filter(|r| r.skipped.is_none()).map(|r| Op::RenameItem { id: r.id, name: r.new.clone() }).collect();
    let reason = a.reason.or_else(|| Some(format!("Rename {changing} {}", if changing == 1 { "item" } else { "items" })));
    let approval = approvals::propose(app, Some(&s.id), ops, reason, source).await?;
    let mut out = outcome(&approval);
    out["renames"] = json!(renames);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Project {
        // Kitchen (room 3) holds a light named on its proxy, a device named on itself, one
        // already prefixed; Kitchenette (room 4) a light.
        Project::parse(r#"<currentstate><systemitems>
          <item><id>1</id><name>House</name><type>1</type><subitems>
            <item><id>3</id><name>Kitchen</name><type>8</type><subitems>
              <item><id>10</id><name>Lutron Dimmer</name><type>6</type><subitems>
                <item><id>11</id><name>Pendant</name><type>7</type><c4i>light_v2.c4i</c4i></item>
              </subitems></item>
              <item><id>12</id><name>Fridge Sensor</name><type>6</type></item>
              <item><id>13</id><name>kitchen - Cans</name><type>6</type></item>
            </subitems></item>
            <item><id>4</id><name>Kitchenette</name><type>8</type><subitems>
              <item><id>20</id><name>Kitchenette Light</name><type>6</type></item>
            </subitems></item>
          </subitems></item>
        </systemitems></currentstate>"#)
        .unwrap()
    }

    fn names(r: &[Rename]) -> Vec<(u32, &str, bool)> {
        r.iter().map(|x| (x.id, x.new.as_str(), x.skipped.is_none())).collect()
    }

    #[test]
    fn adds_the_room_once_and_renames_the_proxy() {
        let p = fixture();
        let r = plan(&p, &[], Some(3), &RenameRule::AddRoom).unwrap();
        assert_eq!(names(&r), vec![(11, "Kitchen Pendant", true), (12, "Kitchen Fridge Sensor", true), (13, "kitchen - Cans", false)]);
        assert_eq!(r[0].item, 10);
        assert_eq!(r[2].skipped.as_deref(), Some("Starts with the room's name already"));
    }

    #[test]
    fn removes_the_room_with_its_separator_but_not_a_longer_word() {
        let p = fixture();
        let r = plan(&p, &[13, 11, 20], None, &RenameRule::RemoveRoom).unwrap();
        assert_eq!(names(&r), vec![(13, "Cans", true), (11, "Pendant", false), (20, "Light", true)]);
        // Kitchenette's light, against the room "Kitchen": not a prefix.
        assert_eq!(strip_room("Kitchenette Light", "Kitchen"), None);
    }

    #[test]
    fn replaces_ignoring_case_and_tidies_spaces() {
        let p = fixture();
        let rule = RenameRule::Replace { find: "SENSOR".into(), with: "".into(), match_case: false };
        let r = plan(&p, &[12, 11], None, &rule).unwrap();
        assert_eq!(names(&r), vec![(12, "Fridge", true), (11, "Pendant", false)]);
        let exact = RenameRule::Replace { find: "SENSOR".into(), with: "x".into(), match_case: true };
        assert!(plan(&p, &[12], None, &exact).unwrap()[0].skipped.is_some());
        assert_eq!(replace("Fan fan FAN", "fan", "Light", false), "Light Light Light");
    }

    #[test]
    fn a_proxy_id_stands_for_its_device_and_rooms_take_no_prefix() {
        let p = fixture();
        let r = plan(&p, &[11, 10, 3], None, &RenameRule::AddRoom).unwrap();
        assert_eq!(r.len(), 2);
        assert_eq!(r[1].skipped.as_deref(), Some("Only devices take their room's name"));
        assert!(plan(&p, &[], None, &RenameRule::AddRoom).is_err());
        assert!(plan(&p, &[], Some(10), &RenameRule::AddRoom).is_err());
    }
}
