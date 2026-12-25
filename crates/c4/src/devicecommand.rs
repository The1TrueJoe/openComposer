//! The `<devicecommand>` wire format agents and proxies take over `SendToDevice`, and the small
//! pieces that read its replies.
//!
//! ponytail: superseded by `control4_soap::devicecommand` (same bytes, tests pin both). The
//! callers left here (ops, director, agents, agent_ops, program, driver_update, the app's agent
//! views) switch in crate split stage B, and this module goes.

use crate::xml::escape;

/// A `<devicecommand>` as the agents and proxies take it. `params` are (name, type, value);
/// values are text, so XML payloads (`ENTRY_XML`) travel escaped.
pub fn device_command(command: &str, params: &[(&str, &str, &str)]) -> String {
    let ps: String = params
        .iter()
        .map(|(n, t, v)| format!(r#"<param><name>{}</name><value type="{}"><static>{}</static></value></param>"#, escape(n), escape(t), escape(v)))
        .collect();
    format!(r#"<devicecommand owneridtype="" owneriditem="-1"><command>{}</command><params>{ps}</params></devicecommand>"#, escape(command))
}

/// Commands that only read: what may be sent without an approval.
pub fn is_read_command(command: &str) -> bool {
    let c = command.to_ascii_uppercase();
    // The Timer agent names its list read without the underscore, the Communication agent its
    // gateway reads; the Access agent asks for a user's settings with QUERY_.
    c.starts_with("GET_")
        || c.starts_with("IS_")
        || matches!(c.as_str(), "GETTIMERS" | "GETGATEWAYSTATUS" | "GETGATEWAYTLS" | "GETGATEWAYSRTP" | "GETSIPPROXYIP" | "QUERY_CURRENT_SETTINGS")
}

/// The reason an agent gave for refusing a command, if it did. Agents answer `<success/>`,
/// `<failure>why</failure>` (Advanced Lighting) or `<fail>why</fail>` (Announcements); an
/// empty `<failure/>` beside a `<success>` (ADD_MEMBERS) is not a refusal.
pub fn reply_failure(xml: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    let n = doc.descendants().find(|n| (n.has_tag_name("failure") || n.has_tag_name("fail")) && n.has_children())?;
    let why: Vec<&str> = n.descendants().filter(|t| t.is_text()).filter_map(|t| t.text()).map(str::trim).filter(|t| !t.is_empty()).collect();
    (!why.is_empty()).then(|| why.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_gate_allows_gets_and_refuses_mutations() {
        // device_read / agent_read send a command only if this says it reads. Media browse
        // (GET_AUDIO_MEDIA) and queries must pass; anything that acts must not.
        assert!(is_read_command("GET_AUDIO_MEDIA"));
        assert!(is_read_command("is_muted"));
        assert!(is_read_command("GetTimers"));
        assert!(is_read_command("getSipProxyIP") && is_read_command("GetGatewayStatus"));
        assert!(!is_read_command("GatewayChanged") && !is_read_command("QUERY_ACCESS_CODE"));
        assert!(!is_read_command("SELECT_AUDIO_DEVICE"));
        assert!(!is_read_command("SET_VOLUME_LEVEL"));
    }

    #[test]
    fn agent_refusals_are_read() {
        assert_eq!(reply_failure("<failure>Name in use</failure>").as_deref(), Some("Name in use"));
        assert_eq!(reply_failure("<added_members><success><MEMBER_ID>1</MEMBER_ID></success><failure/></added_members>"), None);
        assert_eq!(reply_failure("<added_members><success/><failure><MEMBER_ID>14</MEMBER_ID></failure></added_members>").as_deref(), Some("14"));
        assert_eq!(reply_failure("<fail>No such announcement</fail>").as_deref(), Some("No such announcement"));
        assert_eq!(reply_failure("<success/>"), None);
    }
}
