//! MQTT topic names and filters (MQTT 3.1.1 §4.7).

/// Largest payload we publish: brokers' defaults are far higher, but a hand-typed message
/// past this is almost certainly a mistake.
pub const MAX_PAYLOAD: usize = 256 * 1024;

/// Whether `topic` (a name, no wildcards) matches `filter` (may hold `+` and a trailing `#`).
/// Topics starting with `$` only match filters that start with `$` too.
pub fn matches(filter: &str, topic: &str) -> bool {
    if topic.starts_with('$') && !filter.starts_with('$') {
        return false;
    }
    let mut f = filter.split('/');
    let mut t = topic.split('/');
    loop {
        match (f.next(), t.next()) {
            (Some("#"), _) => return true,
            (Some("+"), Some(_)) => {}
            (Some(a), Some(b)) if a == b => {}
            (None, None) => return true,
            _ => return false,
        }
    }
}

/// A subscription filter: non-empty, `#` only as the last level, `+` and `#` only alone in
/// their level.
pub fn check_filter(filter: &str) -> Result<(), String> {
    common(filter, "filter")?;
    let levels: Vec<&str> = filter.split('/').collect();
    for (i, l) in levels.iter().enumerate() {
        if l.contains('#') && (*l != "#" || i != levels.len() - 1) {
            return Err(format!("“{filter}”: # must be the whole last level"));
        }
        if l.contains('+') && *l != "+" {
            return Err(format!("“{filter}”: + must be a whole level"));
        }
    }
    Ok(())
}

/// A topic to publish to: non-empty, no wildcards.
pub fn check_topic(topic: &str) -> Result<(), String> {
    common(topic, "topic")?;
    if topic.contains(['+', '#']) {
        return Err(format!("“{topic}”: a topic to publish to can't contain + or #"));
    }
    Ok(())
}

/// A payload to publish: at most [`MAX_PAYLOAD`] bytes.
pub fn check_payload(payload: &[u8]) -> Result<(), String> {
    if payload.len() > MAX_PAYLOAD {
        return Err(format!(
            "the message is {} bytes; the most openComposer sends is {MAX_PAYLOAD}",
            payload.len()
        ));
    }
    Ok(())
}

fn common(s: &str, what: &str) -> Result<(), String> {
    if s.is_empty() {
        return Err(format!("the {what} is empty"));
    }
    if s.len() > 65_535 {
        return Err(format!("the {what} is longer than MQTT allows"));
    }
    if s.contains('\0') {
        return Err(format!("the {what} contains a NUL character"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_match_as_the_spec_says() {
        assert!(matches("#", "a/b/c"));
        assert!(matches("a/#", "a"));
        assert!(matches("a/#", "a/b/c"));
        assert!(matches("a/+/c", "a/b/c"));
        assert!(!matches("a/+/c", "a/b/d"));
        assert!(!matches("a/+", "a/b/c"));
        assert!(matches("a/b", "a/b"));
        assert!(!matches("a/b", "a/b/c"));
        assert!(matches("+/+", "/x"));
        assert!(!matches("#", "$SYS/broker/uptime"));
        assert!(matches("$SYS/#", "$SYS/broker/uptime"));
    }

    #[test]
    fn filters_and_topics_are_checked() {
        assert!(check_filter("#").is_ok());
        assert!(check_filter("a/+/c/#").is_ok());
        assert!(check_filter("a/#/c").is_err());
        assert!(check_filter("a/b#").is_err());
        assert!(check_filter("a/b+").is_err());
        assert!(check_filter("").is_err());
        assert!(check_topic("director/state").is_ok());
        assert!(check_topic("a/+").is_err());
        assert!(check_topic("a/#").is_err());
        assert!(check_topic("a\0b").is_err());
        assert!(check_payload(&vec![0; MAX_PAYLOAD]).is_ok());
        assert!(check_payload(&vec![0; MAX_PAYLOAD + 1]).is_err());
    }
}
