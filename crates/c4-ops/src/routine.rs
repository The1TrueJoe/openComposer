//! X4 routine settings from Director's saved Objects. Only the driver supplies
//! commands and choices. Test buttons and hidden settings are never dispatched.
use crate::{CodeParam, Op};
use c4_project::is_sensitive_property;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Choice {
    pub value: String,
    pub text: String,
}
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub value: String,
    pub incomplete: bool,
    pub choices: Vec<Choice>,
    pub min: i64,
    pub max: i64,
    pub step: i64,
    #[serde(skip)]
    command: String,
}

fn scalar(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::to_owned)
        .or_else(|| v.as_i64().map(|n| n.to_string()))
}
fn valid_time(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) && &s[..2] < "24" && &s[2..] < "60"
}
fn field(id: &str, v: &Value) -> Option<Field> {
    if v["id"] != id || v["hidden"] != false || v["readonly"] != false {
        return None;
    }
    let label = v["label"].as_str()?;
    if [id, label]
        .iter()
        .any(|key| is_sensitive_property(&key.replace(['_', '-'], " ")))
    {
        return None;
    }
    let kind = v["type"].as_str()?;
    let cmd = v["command"].as_str()?;
    if ![id, cmd].iter().all(|s| {
        !s.is_empty() && s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }) || !(cmd.starts_with("Change") || cmd.ends_with("Changed"))
    {
        return None;
    }
    let mut choices = vec![];
    let (min, max, step) = match kind {
        "list" => {
            let mut entries: Vec<_> = v["listSetup"].as_object()?.iter().collect();
            entries.sort_by_key(|(k, _)| {
                k.strip_prefix(":index:")
                    .and_then(|s| s.parse::<usize>().ok())
            });
            let mut seen = BTreeSet::new();
            for (_, opt) in entries {
                let value = scalar(&opt["value"])?;
                if value.is_empty() || value.contains(',') || !seen.insert(value.clone()) {
                    return None;
                }
                choices.push(Choice {
                    value,
                    text: opt["text"].as_str()?.to_owned(),
                });
            }
            let min = v["minSelections"].as_i64()?;
            if min < 0 {
                return None;
            }
            (min, v["maxSelections"].as_i64()?, 1)
        }
        "time" if valid_time(v["value"].as_str()?) => (0, 2359, 1),
        "textfield" if v["mode"] == "normal" && v["value"].is_string() => (0, 1024, 1),
        "number" => (
            v["min"].as_i64()?,
            v["max"].as_i64()?,
            v["resolution"].as_i64()?,
        ),
        _ => return None,
    };
    if max < min || step <= 0 {
        return None;
    }
    Some(Field {
        id: id.into(),
        label: label.into(),
        kind: kind.into(),
        value: scalar(&v["value"])?,
        incomplete: v["incomplete"] == true,
        choices,
        min,
        max,
        step,
        command: cmd.into(),
    })
}

pub fn fields(snapshot: &crate::snapshot::Snapshot, device: u32) -> Option<Vec<Field>> {
    let driver = snapshot.project.item(device)?.driver.as_deref()?;
    if !driver.starts_with("routine-") || !driver.ends_with(".c4z") {
        return None;
    }
    let objects = snapshot.agents.routine_objects.get(&device)?;
    let data: Value = serde_json::from_str(objects).ok()?;
    Some(
        data.as_object()?
            .iter()
            .filter_map(|(id, v)| field(id, v))
            .collect(),
    )
}

impl Field {
    pub fn matches(&self, value: &str) -> bool {
        if self.kind != "list" {
            return self.value == value;
        }
        let mut a: Vec<_> = self.value.split(',').collect();
        let mut b: Vec<_> = value.split(',').collect();
        a.sort_unstable();
        b.sort_unstable();
        a == b
    }
    pub fn change(&self, device: u32, expected: &str, value: &str) -> Result<Op, String> {
        if self.value != expected {
            return Err("This setting changed. Reload the routine before editing it.".into());
        }
        if self.kind == "list" {
            let allowed: BTreeSet<_> = self.choices.iter().map(|o| o.value.as_str()).collect();
            let mut seen = BTreeSet::new();
            if !value.is_empty() {
                for entry in value.split(',') {
                    if !seen.insert(entry) || !allowed.contains(entry) {
                        return Err("Select each listed option at most once.".into());
                    }
                }
            }
            if !(self.min..=self.max).contains(&(seen.len() as i64)) {
                return Err(format!(
                    "Select between {} and {} entries.",
                    self.min, self.max
                ));
            }
        } else if self.kind == "time" {
            if !valid_time(value) {
                return Err("Use a 24-hour time in HHMM format.".into());
            }
        } else if self.kind == "textfield" {
            if value.chars().any(char::is_control) || value.chars().count() > self.max as usize {
                return Err("Enter a single line up to 1024 characters.".into());
            }
        } else {
            let n = value.parse::<i64>().map_err(|_| "Enter a whole number.")?;
            if n.to_string() != value
                || !(self.min..=self.max).contains(&n)
                || n.abs_diff(self.min) % self.step as u64 != 0
            {
                return Err(format!(
                    "Use {} through {} in steps of {}.",
                    self.min, self.max, self.step
                ));
            }
        }
        let params = [
            ("id", self.id.as_str()),
            ("command", self.command.as_str()),
            ("value", value),
        ]
        .into_iter()
        .map(|(name, value)| CodeParam {
            name: name.into(),
            r#type: "STRING".into(),
            value: value.into(),
        })
        .collect();
        Ok(Op::SendCommand {
            device,
            command: "SnapletCommand".into(),
            params,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn fields(xml: &str, device: u32) -> Option<Vec<Field>> {
        let snapshot = crate::snapshot::Snapshot {
            project: c4_project::Project::parse(xml).ok()?,
            agents: crate::agents::AgentState::parse(xml),
            xml: xml.to_owned(),
        };
        super::fields(&snapshot, device)
    }
    fn xml(data: &Value) -> String {
        format!(
            r#"<currentstate><systemitems><item><id>1</id><subitems><item><id>42</id><c4i>routine-demo.c4z</c4i><state_values><value name="Objects"><![CDATA[{data}]]></value></state_values></item></subitems></item></systemitems></currentstate>"#
        )
    }
    fn object(kind: &str) -> Value {
        json!({"id":"Setting","label":"Setting","command":"ChangeSetting","hidden":false,"readonly":false,"type":kind,"value":"1","minSelections":1,"maxSelections":2,"listSetup":{":index:1":{"text":"A","value":1},":index:2":{"text":"B","value":"2"}},"min":-3,"max":3,"resolution":2})
    }
    #[test]
    fn only_visible_declared_settings() {
        for (key, value) in [
            ("hidden", json!(true)),
            ("label", json!("API Key")),
            ("readonly", json!(true)),
            ("type", json!("button")),
            ("command", json!("Test")),
            ("id", json!("Other")),
            ("type", json!("textfield")),
        ] {
            let mut v = object("list");
            v[key] = value;
            assert!(field("Setting", &v).is_none());
        }
        let doc = xml(&json!({"Setting":object("list")}));
        assert!(fields(&doc, 41).is_none());
        assert!(fields(&doc.replace("routine-", "other-"), 42).is_none());
        // The installed copy (c4i) decides, not the original name an edit leaves in itemdata.
        let edited = doc.replace(
            "<c4i>routine-demo.c4z</c4i>",
            "<c4i>other.c4z</c4i><itemdata><config_data_file>routine-demo.c4z</config_data_file></itemdata>",
        );
        assert!(fields(&edited, 42).is_none());
        assert!(fields(&doc.replace("systemitems", "unrelated"), 42).is_none());
        let f = fields(&doc, 42).unwrap().remove(0);
        for bad in ["", "1,1", "2,3", "1,", "1,2,1"] {
            assert!(f.change(42, "1", bad).is_err())
        }
        assert!(f.change(42, "2", "1").is_err());
        let Op::SendCommand {
            device,
            command,
            params,
        } = f.change(42, "1", "2,1").unwrap()
        else {
            panic!()
        };
        assert_eq!(device, 42);
        assert_eq!(command, "SnapletCommand");
        assert_eq!(
            params
                .iter()
                .map(|p| (p.name.as_str(), p.value.as_str()))
                .collect::<Vec<_>>(),
            [
                ("id", "Setting"),
                ("command", "ChangeSetting"),
                ("value", "2,1")
            ]
        );
        assert!(params.iter().all(|p| p.r#type == "STRING"));
    }
    #[test]
    fn limits_and_format() {
        let f = field("Setting", &object("number")).unwrap();
        for bad in ["0", "-4", "5", "01", "1.0"] {
            assert!(f.change(42, "1", bad).is_err())
        }
        assert!(f.change(42, "1", "-3").is_ok());
        for bad in ["235", "0060", "2400", "1:20", "😀"] {
            assert!(!valid_time(bad))
        }
        assert!(valid_time("0000") && valid_time("2359"));
        let mut time = object("time");
        time["value"] = json!("0600");
        let f = field("Setting", &time).unwrap();
        assert!(f.change(42, "0600", "1230").is_ok());
        assert!(f.change(42, "0600", "2460").is_err());
        let mut t = object("textfield");
        t["mode"] = json!("normal");
        let f = field("Setting", &t).unwrap();
        assert!(f.change(42, "1", "A & B").is_ok());
        assert!(f.change(42, "1", "a\nb").is_err());
    }

    #[test]
    fn list_readback_accepts_reordering_only() {
        let mut obj = object("list");
        obj["value"] = json!("2,1");
        obj["minSelections"] = json!(0);
        let f = field("Setting", &obj).unwrap();
        assert!(f.matches("1,2"));
        assert!(!f.matches("1,1"));
        assert!(f.change(42, "2,1", "").is_ok());
        obj["listSetup"][":index:2"]["value"] = json!("1");
        assert!(field("Setting", &obj).is_none());
    }
}
