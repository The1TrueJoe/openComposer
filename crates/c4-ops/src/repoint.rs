//! Re-pointing programming: every line that acts on one device (its commands, its If and While
//! tests, the AND/OR parts that test it, lines that set or test its variables) changed in place
//! to act on another device of the same type, so the commands and tests still fit.
//!
//! Each line keeps its id, place, what's inside it and whether it's enabled: one `EditCode` per
//! line, sent as one approval, undone line by line like any edit. The events of the old device
//! keep their scripts. Not a driver swap ([`crate::swap`] moves wiring and settings between
//! different drivers); nothing here talks to a Director.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use c4_project::catalog::Catalog;
use c4_project::{CodeItem, ItemKind, Project};

use crate::Op;
use crate::program::{self, LineSpec, kind};

/// One line that names the old device, and what happens to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RepointLine {
    /// The event's owner and the event the line sits under.
    pub device: u32,
    pub event: u32,
    /// "Kitchen Keypad", "Button 1 pressed", for the person reading the plan.
    pub owner: String,
    pub event_name: String,
    pub id: u32,
    /// An AND/OR part of an If's test rather than a line of its own.
    pub part: bool,
    /// `command`, `if`, `while`, `variable`… ([`program::role`]).
    pub role: String,
    pub before: String,
    /// The line as it will read; `None` when it is left as it is.
    pub after: Option<String>,
    /// Why the line is left as it is.
    pub skipped: Option<String>,
    /// What the line becomes: kind, device, text, `cmdcond`.
    #[serde(skip)]
    new: Option<(u32, u32, String, String)>,
}

/// An item of the old device (itself or one of its proxies) and where its lines go.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pair {
    pub from: u32,
    pub to: u32,
    /// The driver or proxy file both run.
    pub driver: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RepointPlan {
    pub from: u32,
    pub to: u32,
    pub from_name: String,
    pub to_name: String,
    pub pairs: Vec<Pair>,
    pub lines: Vec<RepointLine>,
    /// Lines that change.
    pub moved: usize,
    pub skipped: usize,
    /// Things to know that aren't a line (the old device's own events stay on it).
    pub notes: Vec<String>,
}

/// The device and its proxies, with the file each runs.
fn family(p: &Project, id: u32) -> Vec<(u32, String)> {
    let Some(it) = p.items.get(&id) else { return vec![] };
    let mut out = vec![(id, it.driver.clone().unwrap_or_default())];
    if it.kind == ItemKind::Device {
        for c in &it.children {
            if let Some(ch) = p.items.get(c).filter(|c| c.kind == ItemKind::Proxy) {
                out.push((ch.id, ch.driver.clone().unwrap_or_default()));
            }
        }
    }
    out
}

/// Each item of `from`'s family to the item of `to`'s that runs the same file, in order when
/// a device has several proxies of one type.
fn pair_up(from: &[(u32, String)], to: &[(u32, String)]) -> Vec<Pair> {
    let mut used = Vec::new();
    let mut out = Vec::new();
    for (a, drv) in from {
        if drv.is_empty() {
            continue;
        }
        if let Some((b, _)) = to.iter().find(|(b, d)| d.eq_ignore_ascii_case(drv) && !used.contains(b)) {
            used.push(*b);
            out.push(Pair { from: *a, to: *b, driver: drv.clone() });
        }
    }
    out
}

fn kind_ok(k: &ItemKind) -> bool {
    matches!(k, ItemKind::Device | ItemKind::Proxy)
}

/// Plan moving every line that acts on `from` (or one of its proxies) onto `to`. Refused when
/// the two share no type. `p` should carry both devices' live variables, which the project
/// file leaves out.
pub fn plan(p: &Project, cat: &Catalog, from: u32, to: u32) -> Result<RepointPlan, String> {
    if from == to {
        return Err("pick two different devices: the lines already use this one".into());
    }
    for id in [from, to] {
        match p.item(id) {
            None => return Err(format!("#{id} isn't in this project")),
            Some(it) if !kind_ok(&it.kind) => return Err(format!("“{}” is a {}, not a device: only a device's programming can be re-pointed", it.name, it.kind.label())),
            Some(_) => {}
        }
    }
    let (fa, fb) = (family(p, from), family(p, to));
    let pairs = pair_up(&fa, &fb);
    let (an, bn) = (p.name_of(from), p.name_of(to));
    if pairs.is_empty() {
        let files = |f: &[(u32, String)]| f.iter().map(|(_, d)| d.as_str()).filter(|d| !d.is_empty()).collect::<Vec<_>>().join(", ");
        return Err(format!(
            "“{an}” ({}) and “{bn}” ({}) aren't the same type of device, so its commands and tests wouldn't fit. \
             Pick a device that runs the same driver or proxy, or swap the driver instead.",
            files(fa.as_slice()),
            files(fb.as_slice())
        ));
    }
    let map: BTreeMap<u32, u32> = pairs.iter().map(|x| (x.from, x.to)).collect();
    let names = cat.names();
    let mut lines = Vec::new();
    let mut own_events = 0;
    for (key, code) in &p.programming {
        let Some((d, e)) = key.split_once(':') else { continue };
        let (Ok(d), Ok(e)) = (d.parse::<u32>(), e.parse::<u32>()) else { continue };
        if fa.iter().any(|(x, _)| *x == d) && !code.is_empty() {
            own_events += 1;
        }
        let owner = if d == program::VARIABLES_AGENT && p.item(d).is_none() { "Variables".to_string() } else { p.name_of(d) };
        let event_name = names
            .event(d, e)
            .map(str::to_string)
            .or_else(|| program::variable_event_name(p, d, e))
            .unwrap_or_else(|| format!("event {e}"));
        let mut walk = Walk { p, cat, fa: &fa, map: &map, to_name: &bn, d, e, owner: &owner, event_name: &event_name, out: &mut lines };
        walk.lines(code);
    }
    let mut notes = Vec::new();
    if own_events > 0 {
        let (what, verb) = if own_events == 1 { ("one event".to_string(), "it stays") } else { (format!("{own_events} events"), "they stay") };
        notes.push(format!("“{an}” has programming under {what} of its own; {verb} on “{an}”. Copy it to “{bn}” separately if that should do the same."));
    }
    let unpaired: Vec<String> = fa.iter().filter(|(a, _)| !map.contains_key(a)).map(|(a, d)| format!("{} ({d})", p.name_of(*a))).collect();
    if !unpaired.is_empty() && lines.iter().any(|l| l.skipped.is_some()) {
        notes.push(format!("“{bn}” has nothing of the same type as {}.", unpaired.join(", ")));
    }
    let moved = lines.iter().filter(|l| l.new.is_some()).count();
    let skipped = lines.len() - moved;
    if lines.is_empty() {
        notes.push(format!("No programming acts on “{an}”: there is nothing to re-point."));
    }
    Ok(RepointPlan { from, to, from_name: an, to_name: bn, pairs, lines, moved, skipped, notes })
}

/// A device programming could move to: it shares a type with the old one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    pub id: u32,
    pub name: String,
    pub room: Option<String>,
    /// The file both run (the driver, or the proxy type when the drivers differ).
    pub driver: String,
    /// Runs the same driver as well, not only the same proxy.
    pub same_driver: bool,
}

/// Every device or proxy (not already inside `from`) that shares a type with `from`: the
/// same driver first, then the same proxy, each by room and name.
pub fn candidates(p: &Project, from: u32) -> Vec<Candidate> {
    let fa = family(p, from);
    let mine: Vec<u32> = fa.iter().map(|(x, _)| *x).collect();
    let top = fa.first().map(|(_, d)| d.clone()).unwrap_or_default();
    let mut out: Vec<Candidate> = p
        .items
        .values()
        .filter(|it| kind_ok(&it.kind))
        // A proxy folded into its device is offered as the device.
        .filter(|it| !(it.kind == ItemKind::Proxy && it.parent.is_some_and(|d| p.sole_proxy(d).is_some_and(|x| x.id == it.id))))
        .filter_map(|it| {
            let theirs = family(p, it.id);
            // Not the old device, its proxies, or the device the old proxy belongs to.
            if theirs.iter().any(|(x, _)| mine.contains(x)) {
                return None;
            }
            let pairs = pair_up(&fa, &theirs);
            let first = pairs.first()?;
            let same_driver = it.driver.as_deref().is_some_and(|d| !top.is_empty() && d.eq_ignore_ascii_case(&top));
            Some(Candidate {
                id: it.id,
                name: p.name_of(it.id),
                room: p.room_of(it.id).map(|r| r.name.clone()),
                driver: if same_driver { top.clone() } else { first.driver.clone() },
                same_driver,
            })
        })
        .collect();
    out.sort_by(|a, b| b.same_driver.cmp(&a.same_driver).then_with(|| a.room.cmp(&b.room)).then_with(|| a.name.cmp(&b.name)));
    out
}

/// The approval: one in-place edit per line that changes.
pub fn ops(plan: &RepointPlan) -> Vec<Op> {
    plan.lines
        .iter()
        .filter_map(|l| {
            let (kind, device, display, cmdcond) = l.new.clone()?;
            Some(Op::EditCode { device: l.device, event: l.event, id: l.id, line: LineSpec::Stored { kind, device, display, cmdcond } })
        })
        .collect()
}

struct Walk<'a> {
    p: &'a Project,
    cat: &'a Catalog,
    fa: &'a [(u32, String)],
    map: &'a BTreeMap<u32, u32>,
    to_name: &'a str,
    d: u32,
    e: u32,
    owner: &'a str,
    event_name: &'a str,
    out: &'a mut Vec<RepointLine>,
}

impl Walk<'_> {
    fn lines(&mut self, code: &[CodeItem]) {
        for c in code {
            self.one(c, false);
            for part in &c.expression {
                self.one(part, true);
            }
            self.lines(&c.children);
        }
    }

    fn in_family(&self, id: u32) -> bool {
        self.fa.iter().any(|(x, _)| *x == id)
    }

    fn one(&mut self, c: &CodeItem, part: bool) {
        if c.kind == kind::OPERATOR || c.kind == kind::ELSE {
            return;
        }
        let acts = self.in_family(c.device);
        let names_var = var_refs(&c.display).iter().any(|(d, _)| self.in_family(*d)) || other_var(c).is_some_and(|(d, _)| self.in_family(d));
        let names_dev = dev_refs(&c.display).iter().any(|d| self.in_family(*d)) || device_params(c).iter().any(|d| self.in_family(*d));
        if !acts && !names_var && !names_dev {
            return;
        }
        let before = program::render(&c.display, c.device, self.p);
        let (new, skipped) = match self.change(c, acts, names_dev) {
            Ok(n) => (Some(n), None),
            Err(why) => (None, Some(why)),
        };
        let after = new.as_ref().map(|(_, dev, display, _)| program::render(display, *dev, self.p));
        self.out.push(RepointLine {
            device: self.d,
            event: self.e,
            owner: self.owner.to_string(),
            event_name: self.event_name.to_string(),
            id: c.id,
            part,
            role: program::role(c).to_string(),
            before,
            after,
            skipped,
            new,
        });
    }

    /// What line `c` becomes, or why it stays.
    fn change(&self, c: &CodeItem, acts: bool, names_dev: bool) -> Result<(u32, u32, String, String), String> {
        let gone = |a: u32| {
            let drv = self.fa.iter().find(|(x, _)| *x == a).map(|(_, d)| d.as_str()).unwrap_or("its driver");
            format!("“{}” doesn't run {drv}, which this line needs", self.to_name)
        };
        if names_dev && !acts {
            return Err(format!(
                "names “{}” as a value (which device to pick or show), not as the device it acts on: change it by hand",
                self.p.name_of(self.fa[0].0)
            ));
        }
        let mut device = c.device;
        let mut cmdcond = c.cmdcond.clone();
        let variable_line = c.cmdcond.contains(r#"owneridtype="variable""#);
        if acts {
            device = *self.map.get(&c.device).ok_or_else(|| gone(c.device))?;
            if variable_line {
                // The line sets or tests one of the device's variables: the same-named one on the new device.
                let old = owner_item(&c.cmdcond).ok_or("its variable couldn't be read from the line")?;
                let new = self.same_variable(c.device, old, device)?;
                cmdcond = cmdcond.replacen(&format!(r#"owneriditem="{old}""#), &format!(r#"owneriditem="{new}""#), 1);
            } else {
                self.fits(c, device)?;
            }
        }
        if let Some((d, v)) = other_var(c).filter(|(d, _)| self.in_family(*d)) {
            let to = *self.map.get(&d).ok_or_else(|| gone(d))?;
            let nv = self.same_variable(d, v, to)?;
            cmdcond = set_other_var(&cmdcond, to, nv).ok_or("its second variable couldn't be read from the line")?;
        }
        let mut display = c.display.clone();
        for (d, v) in var_refs(&c.display) {
            if self.in_family(d) {
                let to = *self.map.get(&d).ok_or_else(|| gone(d))?;
                let nv = self.same_variable(d, v, to)?;
                display = display.replace(&format!("VNAME:{d},{v}\""), &format!("VNAME:{to},{nv}\"")).replace(&format!("VAR:{d},{v}\""), &format!("VAR:{to},{nv}\""));
            }
        }
        Ok((c.kind, device, display, cmdcond))
    }

    /// The new device has the command or test this line uses, as far as its driver says.
    fn fits(&self, c: &CodeItem, to: u32) -> Result<(), String> {
        let Some(info) = self.cat.devices.get(&to) else { return Ok(()) };
        let who = self.p.name_of(to);
        if matches!(c.kind, kind::CONDITIONAL | kind::LOOP) {
            if let Some(program::Condition::Device { name, .. }) = program::parse_condition(c) {
                let builtin = program::builtin_conditionals(info);
                let mut all = info.conditionals.iter().chain(&builtin);
                if !info.conditionals.is_empty() && !all.any(|x| x.name == name) {
                    return Err(format!("“{who}” has no test {name}"));
                }
            }
        } else if let Some((name, _)) = program::code_command(c) {
            if !info.commands.is_empty() && !info.commands.iter().any(|x| x.name == name) {
                return Err(format!("“{who}” has no command {name}"));
            }
        }
        Ok(())
    }

    /// The variable of `to` named like variable `id` of `from`.
    fn same_variable(&self, from: u32, id: u32, to: u32) -> Result<u32, String> {
        let name = self
            .p
            .variables
            .iter()
            .find(|v| v.device == from && v.id == id)
            .map(|v| v.name.clone())
            .ok_or_else(|| format!("its variable #{id} of “{}” isn't known (Director didn't list it)", self.p.name_of(from)))?;
        self.p
            .variables
            .iter()
            .find(|v| v.device == to && v.name == name)
            .map(|v| v.id)
            .ok_or_else(|| format!("“{}” has no variable {name}", self.p.name_of(to)))
    }
}

/// `VNAME:dev,var` and `VAR:dev,var` in a `#!` template.
fn var_refs(display: &str) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for tag in ["VNAME:", "VAR:"] {
        for (i, _) in display.match_indices(tag) {
            let rest = &display[i + tag.len()..];
            let mut it = rest.splitn(2, ',');
            let d = it.next().and_then(|s| s.parse::<u32>().ok());
            let v = it.next().map(|s| s.chars().take_while(char::is_ascii_digit).collect::<String>()).and_then(|s| s.parse::<u32>().ok());
            if let (Some(d), Some(v)) = (d, v) {
                out.push((d, v));
            }
        }
    }
    out
}

/// `DEV:id,…` in a `#!` template: devices the line names as values.
fn dev_refs(display: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for (i, _) in display.match_indices("DEV:") {
        let rest = &display[i + 4..];
        let end = rest.find('"').unwrap_or(rest.len());
        out.extend(rest[..end].split(',').filter_map(|x| x.trim().parse::<u32>().ok()));
    }
    out
}

/// Device-typed parameters' values (a room's "pick this device" commands).
fn device_params(c: &CodeItem) -> Vec<u32> {
    let Ok(doc) = roxmltree::Document::parse(&c.cmdcond) else { return vec![] };
    doc.descendants()
        .filter(|n| n.has_tag_name("value") && n.attribute("type").is_some_and(|t| t.to_ascii_uppercase().contains("DEVICE")))
        .filter_map(|v| c4_soap::xml::child_text(v, "static")?.trim().parse().ok())
        .collect()
}

/// A variable line's own variable (`owneriditem`).
fn owner_item(cmdcond: &str) -> Option<u32> {
    let doc = roxmltree::Document::parse(cmdcond).ok()?;
    let n = doc.descendants().find(|n| n.attribute("owneridtype") == Some("variable"))?;
    n.attribute("owneriditem")?.parse().ok()
}

fn named_param<'a, 'i>(doc: &'a roxmltree::Document<'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    doc.descendants().find(|n| n.has_tag_name("param") && n.attribute("name") == Some(name))
}

/// The second variable a line names (copied from, compared with): `deviceid` and `variableid`.
fn other_var(c: &CodeItem) -> Option<(u32, u32)> {
    let doc = roxmltree::Document::parse(&c.cmdcond).ok()?;
    let d = named_param(&doc, "deviceid")?.text()?.trim().parse().ok()?;
    let v = named_param(&doc, "variableid")?.text()?.trim().parse().ok()?;
    Some((d, v))
}

/// `cmdcond` with its `deviceid` and `variableid` set, the rest as stored.
fn set_other_var(cmdcond: &str, device: u32, var: u32) -> Option<String> {
    let doc = roxmltree::Document::parse(cmdcond).ok()?;
    let mut spans = Vec::new();
    for (name, value) in [("deviceid", device), ("variableid", var)] {
        let text = named_param(&doc, name)?.first_child().filter(|t| t.is_text())?;
        spans.push((text.range(), value.to_string()));
    }
    spans.sort_by_key(|(r, _)| std::cmp::Reverse(r.start));
    let mut out = cmdcond.to_string();
    for (r, v) in spans {
        out.replace_range(r, &v);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use c4_project::catalog::{CommandDef, ConditionalDef, DeviceInfo};
    use c4_project::{Item, Variable};

    fn item(id: u32, name: &str, kind: ItemKind, parent: Option<u32>, children: &[u32], driver: &str) -> Item {
        Item { id, name: name.into(), kind, parent, children: children.to_vec(), driver: Some(driver.into()), properties: Default::default() }
    }

    fn line(id: u32, kind: u32, device: u32, display: &str, cmdcond: &str) -> CodeItem {
        CodeItem { id, kind, device, display: display.into(), enabled: true, cmdcond: cmdcond.into(), children: vec![], expression: vec![] }
    }

    fn var(device: u32, id: u32, name: &str) -> Variable {
        Variable { device, id, name: name.into(), var_type: 2, readonly: false, hidden: false, description: String::new(), value: "0".into() }
    }

    const ON: &str = "<devicecommand><command>ON</command><params></params></devicecommand>";
    const LOAD_ON: &str = r#"<deviceconditional owneridtype="" owneriditem="-1"><name>LOAD_ON</name></deviceconditional>"#;

    /// Two dimmers (10 → proxy 11, 20 → proxy 21), a relay (30 → 31) and a keypad (40) whose
    /// button press runs lines on them.
    fn house() -> (Project, Catalog) {
        let mut p = Project::default();
        for it in [
            item(1, "Kitchen", ItemKind::Room, None, &[10, 20, 30, 40], "roomdevice.c4i"),
            item(10, "Island Dimmer", ItemKind::Device, Some(1), &[11], "dimmer.c4i"),
            item(11, "Island", ItemKind::Proxy, Some(10), &[], "light_v2.c4i"),
            item(20, "Pendant Dimmer", ItemKind::Device, Some(1), &[21], "dimmer.c4i"),
            item(21, "Pendant", ItemKind::Proxy, Some(20), &[], "light_v2.c4i"),
            item(30, "Fan Relay", ItemKind::Device, Some(1), &[31], "relay.c4i"),
            item(31, "Fan", ItemKind::Proxy, Some(30), &[], "relay_proxy.c4i"),
            item(40, "Keypad", ItemKind::Device, Some(1), &[], "keypad.c4i"),
        ] {
            p.items.insert(it.id, it);
        }
        p.variables = vec![var(11, 1001, "LIGHT_LEVEL"), var(21, 1005, "LIGHT_LEVEL"), var(program::VARIABLES_AGENT, 7, "Party")];
        let mut test = line(2, kind::CONDITIONAL, 11, "If NAME is on", LOAD_ON);
        test.children.push(line(3, kind::COMMAND, 31, "Turn on NAME", ON));
        test.expression = vec![line(4, kind::OPERATOR, program::SYSTEM_DEVICE, "AND", ""), line(5, kind::CONDITIONAL, 11, "NAME is on", LOAD_ON)];
        let set_level = r#"<devicecommand owneridtype="variable" owneriditem="1001" name="="><param name="value" type="NUMBER">50</param></devicecommand>"#;
        let copy = r#"<devicecommand owneridtype="variable" owneriditem="7" name="="><param name="variable" type="NUMBER" /><param name="deviceid" type="int">11</param><param name="variableid" type="int">1001</param></devicecommand>"#;
        p.programming.insert(
            "40:1".into(),
            vec![
                line(1, kind::COMMAND, 11, "Turn on NAME", ON),
                test,
                line(6, kind::COMMAND, 11, r#"#!"{VNAME} = 50";VNAME="VNAME:11,1001""#, set_level),
                line(7, kind::COMMAND, program::VARIABLES_AGENT, r#"#!"Set {VNAME} to the value of {SRC_VNAME}";VNAME="VNAME:100001,7";SRC_VNAME="VNAME:11,1001""#, copy),
                line(8, kind::COMMAND, 21, "Turn on NAME", ON),
            ],
        );
        p.programming.insert("11:1".into(), vec![line(1, kind::COMMAND, 31, "Turn on NAME", ON)]);
        let mut cat = Catalog::default();
        let light = DeviceInfo {
            commands: vec![CommandDef { name: "ON".into(), description: "Turn on NAME".into(), params: vec![] }],
            conditionals: vec![ConditionalDef { name: "LOAD_ON".into(), description: "NAME is on".into(), ..Default::default() }],
            events: [(1, "Load on".to_string())].into(),
            ..Default::default()
        };
        cat.devices.insert(11, light.clone());
        cat.devices.insert(21, light);
        cat.devices.insert(40, DeviceInfo { events: [(1, "Button 1 pressed".to_string())].into(), ..Default::default() });
        (p, cat)
    }

    #[test]
    fn every_line_on_the_old_device_moves_to_the_proxy_of_the_same_type() {
        let (p, cat) = house();
        let plan = plan(&p, &cat, 10, 20).unwrap();
        assert_eq!(
            plan.pairs,
            [Pair { from: 10, to: 20, driver: "dimmer.c4i".into() }, Pair { from: 11, to: 21, driver: "light_v2.c4i".into() }]
        );
        let moved: Vec<(u32, &str)> = plan.lines.iter().filter(|l| l.skipped.is_none()).map(|l| (l.id, l.after.as_deref().unwrap())).collect();
        assert_eq!(
            moved,
            [
                (1, "Turn on Pendant"),
                (2, "If Pendant is on"),
                (5, "Pendant is on"),
                (6, "Pendant->LIGHT_LEVEL = 50"),
                (7, "Set Party to the value of Pendant->LIGHT_LEVEL"),
            ]
        );
        assert_eq!((plan.moved, plan.skipped), (5, 0));
        assert!(plan.lines.iter().all(|l| l.owner == "Keypad" && l.event_name == "Button 1 pressed"));
        assert!(plan.lines.iter().any(|l| l.id == 5 && l.part));
        assert!(plan.notes.iter().any(|n| n.contains("one event") && n.contains("stays on “Island”")), "{:?}", plan.notes);
    }

    #[test]
    fn the_ops_change_lines_in_place_and_predict_cleanly() {
        let (mut p, cat) = house();
        let plan = plan(&p, &cat, 11, 21).unwrap();
        let ops = ops(&plan);
        assert_eq!(ops.len(), 5);
        for op in &ops {
            op.predict(&mut p, &mut crate::agents::AgentState::default()).unwrap();
        }
        let code = &p.programming["40:1"];
        assert_eq!(code[0].device, 21);
        assert_eq!(code[1].device, 21);
        assert_eq!(code[1].children[0].device, 31, "the relay line stays");
        assert_eq!(code[1].expression[1].device, 21);
        assert_eq!(code[2].device, 21);
        assert!(code[2].cmdcond.contains(r#"owneriditem="1005""#), "{}", code[2].cmdcond);
        assert!(code[2].display.contains("VNAME:21,1005"));
        assert_eq!(code[3].device, program::VARIABLES_AGENT);
        assert!(code[3].cmdcond.contains(r#"<param name="deviceid" type="int">21</param><param name="variableid" type="int">1005</param>"#), "{}", code[3].cmdcond);
        assert!(code[3].display.contains("SRC_VNAME=\"VNAME:21,1005\"") && code[3].display.contains("VNAME:100001,7"));
        assert!(super::plan(&p, &cat, 11, 21).unwrap().lines.is_empty(), "nothing left on the old device");
    }

    #[test]
    fn the_card_names_each_line_alone() {
        let (p, cat) = house();
        let ops = ops(&plan(&p, &cat, 11, 21).unwrap());
        let said: Vec<String> = ops.iter().map(|o| o.describe(&p, &crate::agents::AgentState::default())).collect();
        assert!(said.iter().any(|s| s.starts_with("Change “If Island is on” to “If Pendant is on”")), "{said:?}");
        assert!(said.iter().any(|s| s.starts_with("Change “Island is on” to “Pendant is on”")), "the AND part by its own text: {said:?}");
        // The prediction reads the new device's variables, as Director's project will name them.
        assert!(ops.iter().any(|o| program::variable_devices(o) == [21]));
    }

    #[test]
    fn undo_puts_every_line_back() {
        let (p, cat) = house();
        let plan = plan(&p, &cat, 10, 20).unwrap();
        let mut after = p.clone();
        let ops = ops(&plan);
        for op in &ops {
            op.predict(&mut after, &mut crate::agents::AgentState::default()).unwrap();
        }
        let agents = crate::agents::AgentState::default();
        let back = crate::undo::plan(&ops, crate::undo::State { project: &p, agents: &agents }, crate::undo::State { project: &after, agents: &agents });
        assert!(back.not_undone.is_empty(), "{:?}", back.not_undone);
        assert_eq!(back.ops.len(), ops.len());
        let mut q = after.clone();
        for op in &back.ops {
            op.predict(&mut q, &mut crate::agents::AgentState::default()).unwrap();
        }
        assert_eq!(q.programming, p.programming);
    }

    #[test]
    fn candidates_share_a_type() {
        let (p, _) = house();
        let c = candidates(&p, 10);
        assert_eq!(c.iter().map(|c| (c.id, c.same_driver)).collect::<Vec<_>>(), [(20, true)]);
        assert_eq!(c[0].room.as_deref(), Some("Kitchen"));
        assert_eq!(candidates(&p, 11).iter().map(|c| c.id).collect::<Vec<_>>(), [20], "a proxy is offered the devices whose proxy fits");
    }

    #[test]
    fn devices_of_different_types_are_refused() {
        let (p, cat) = house();
        let e = plan(&p, &cat, 10, 30).unwrap_err();
        assert!(e.contains("aren't the same type") && e.contains("light_v2.c4i") && e.contains("relay_proxy.c4i"), "{e}");
        assert!(plan(&p, &cat, 10, 10).unwrap_err().contains("two different"));
        assert!(plan(&p, &cat, 10, 1).unwrap_err().contains("not a device"));
    }

    #[test]
    fn a_line_the_new_device_cant_take_is_left_with_the_reason() {
        let (mut p, mut cat) = house();
        cat.devices.get_mut(&21).unwrap().commands = vec![CommandDef { name: "OFF".into(), ..Default::default() }];
        p.variables.retain(|v| !(v.device == 21));
        let plan = plan(&p, &cat, 11, 21).unwrap();
        let why = |id: u32| plan.lines.iter().find(|l| l.id == id && !l.part).and_then(|l| l.skipped.clone()).unwrap_or_default();
        assert_eq!(why(1), "“Pendant” has no command ON");
        assert_eq!(why(6), "“Pendant” has no variable LIGHT_LEVEL");
        assert_eq!(why(2), "", "the test still fits");
        assert_eq!(ops(&plan).len(), plan.moved);
    }

    #[test]
    fn a_device_named_as_a_value_is_flagged_not_changed() {
        let (mut p, cat) = house();
        let pick = r#"<devicecommand><command>SELECT_VIDEO_DEVICE</command><params><param><name>deviceid</name><value type="DEVICE"><static>11</static></value></param></params></devicecommand>"#;
        p.programming.get_mut("40:1").unwrap().push(line(9, kind::COMMAND, 1, r#"#!"Watch {DEV}";DEV="DEV:11""#, pick));
        let plan = plan(&p, &cat, 10, 20).unwrap();
        let l = plan.lines.iter().find(|l| l.id == 9).unwrap();
        assert!(l.skipped.as_deref().unwrap().contains("by hand"), "{l:?}");
    }
}
