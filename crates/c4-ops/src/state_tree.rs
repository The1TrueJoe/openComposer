//! A stored XML document (an agent's `<state>`) as a plain tree for people to read, with
//! secrets masked: PINs, passwords, codes and tokens never leave as written.
//!
//! For agents whose format openComposer doesn't model yet (Identity, Access, Media Scenes):
//! showing what the agent keeps beats showing nothing, as long as nothing secret goes along.
//! Masking happens here, at parse time, so views, logs, MCP answers and bug reports only ever
//! see the mask. Depends on roxmltree and serde only; nothing Control4-specific beyond the
//! secret names.

use serde::{Deserialize, Serialize};

/// What a masked value is replaced with.
pub const MASK: &str = "••••";

/// Elements and attributes kept by more than this many are cut, so a huge state stays readable.
pub const MAX_NODES: usize = 2000;

/// One element: its name, attributes, own text and children, in document order.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StateNode {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attrs: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<StateNode>,
    /// Set on the root when the document had more than [`MAX_NODES`] elements.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

/// Whether an element or attribute name holds a secret. Matched on whole words of the name
/// (`user_pin`, `PinCode`, `password`), so `pinned` or `zipcode` stay readable.
pub fn is_secret_name(name: &str) -> bool {
    const WORDS: [&str; 9] = ["pin", "pincode", "passcode", "password", "passwd", "pwd", "secret", "token", "usercode"];
    let words = split_words(name);
    // A bare `code` is the Access agent's PIN.
    if words == ["code"] {
        return true;
    }
    if words.iter().any(|w| WORDS.contains(&w.as_str())) {
        return true;
    }
    // "user code", "access code", "pin code", "pass code": a code next to who or what it opens.
    words.windows(2).any(|p| p[1] == "code" && matches!(p[0].as_str(), "user" | "access" | "pin" | "pass" | "door" | "alarm" | "security"))
}

/// `userPinCode` / `user_pin_code` / `USER-PIN` → ["user", "pin", "code"].
fn split_words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        if !ch.is_alphanumeric() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower && !cur.is_empty() {
            words.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        cur.extend(ch.to_lowercase());
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

fn masked(name: &str, value: &str) -> String {
    if is_secret_name(name) && !value.trim().is_empty() { MASK.to_string() } else { value.to_string() }
}

/// Parse `xml` into a tree, masking secrets. `None` when it isn't XML.
pub fn parse(xml: &str) -> Option<StateNode> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(xml, opts).ok()?;
    let (mut budget, mut cut) = (MAX_NODES, false);
    let mut root = build(doc.root_element(), false, &mut budget, &mut cut);
    root.truncated = cut;
    Some(root)
}

fn build(n: roxmltree::Node<'_, '_>, secret_parent: bool, budget: &mut usize, cut: &mut bool) -> StateNode {
    *budget = budget.saturating_sub(1);
    let name = n.tag_name().name().to_string();
    // A secret element's children are secret too (`<pin><value>1234</value></pin>`).
    let secret = secret_parent || is_secret_name(&name);
    let attrs = n
        .attributes()
        .map(|a| {
            let v = if secret { masked("pin", a.value()) } else { masked(a.name(), a.value()) };
            (a.name().to_string(), v)
        })
        .collect();
    let own: String = n.children().filter(|c| c.is_text()).filter_map(|c| c.text()).collect::<String>().trim().to_string();
    let text = (!own.is_empty()).then(|| if secret { MASK.to_string() } else { own });
    let mut children = Vec::new();
    for c in n.children().filter(|c| c.is_element()) {
        if *budget == 0 {
            *cut = true;
            break;
        }
        children.push(build(c, secret, budget, cut));
    }
    StateNode { name, attrs, text, children, truncated: false }
}

impl StateNode {
    /// How many elements the tree holds, itself included.
    pub fn len(&self) -> usize {
        1 + self.children.iter().map(StateNode::len).sum::<usize>()
    }

    /// Whether it is a lone empty element (`<state/>`).
    pub fn is_empty(&self) -> bool {
        self.attrs.is_empty() && self.text.is_none() && self.children.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_names() {
        for s in ["pin", "PIN", "user_pin", "PinCode", "pin_code", "userCode", "access_code", "password", "Passcode", "api_token", "code"] {
            assert!(is_secret_name(s), "{s}");
        }
        for s in ["pinned", "zipcode", "spinner", "name", "color_code", "country_code", "upper_volume_threshold"] {
            assert!(!is_secret_name(s), "{s}");
        }
    }

    #[test]
    fn masks_secrets_and_keeps_the_rest() {
        let xml = r#"<users><user id="3" pin="4821"><name>Sam</name><pin>1234</pin><codes><user_code><digits>9876</digits></user_code></codes></user></users>"#;
        let t = parse(xml).unwrap();
        let s = serde_json::to_string(&t).unwrap();
        for secret in ["4821", "1234", "9876"] {
            assert!(!s.contains(secret), "{s}");
        }
        assert!(s.contains("Sam") && s.contains(r#"["id","3"]"#), "{s}");
        assert_eq!(t.len(), 7);
        assert!(parse("not xml").is_none());
        assert!(parse("<state/>").unwrap().is_empty());
    }

    #[test]
    fn big_documents_are_cut() {
        let xml = format!("<a>{}</a>", "<b/>".repeat(MAX_NODES + 10));
        let t = parse(&xml).unwrap();
        assert!(t.truncated);
        assert!(t.len() <= MAX_NODES);
    }
}
