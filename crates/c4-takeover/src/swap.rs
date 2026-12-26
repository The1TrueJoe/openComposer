//! Planning and carrying out the client-CA chain swap on a controller.
//!
//! The swap appends the owner's CA ([`super::ca`]) to each client-CA trust chain the
//! controller has, so openComposer's client certificate is trusted. Planning is pure and
//! tested here; the execution is a thin, blocking driver over an [`super::ssh::Ssh`] that
//! the caller runs deliberately (through the app's confirmation), against a controller the
//! owner has OK'd — a reboot follows, so it is never automatic.
//!
//! The plan is always computed from the chain contents read off the controller, so a
//! missing chain is skipped and an already-patched one is a no-op (no needless reboot).
//! Before overwriting a chain the controller keeps a timestamped `.backup` beside it, and
//! the caller also keeps the original locally (see the app's takeover storage), so the
//! change is reversible.

use super::certchain;
use super::ssh::{Ssh, SshError};

/// What the swap will do to one chain file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// The file is not on this controller (its era does not have it).
    Missing,
    /// The CA is already present and newest — nothing to do.
    AlreadyPatched,
    /// Replace the chain with `new_content`, keeping `backup` of the original first.
    Patch { backup: String, old_content: String, new_content: String },
}

/// The plan for one chain file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainPlan {
    pub path: String,
    pub action: Action,
}

impl ChainPlan {
    pub fn changes(&self) -> bool {
        matches!(self.action, Action::Patch { .. })
    }
}

/// `<file>.<stamp>.backup` beside the original (same directory).
pub fn backup_path(path: &str, stamp: &str) -> String {
    match path.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/{file}.{stamp}.backup"),
        None => format!("{path}.{stamp}.backup"),
    }
}

/// Plan the swap from chain contents already read off the controller. Each entry is
/// `(path, Some(contents))` when the file exists, or `(path, None)` when it is absent.
/// `stamp` names the backups (one timestamp for the whole run).
pub fn plan(chains: &[(String, Option<String>)], ca_pem: &str, stamp: &str) -> Vec<ChainPlan> {
    chains
        .iter()
        .map(|(path, contents)| {
            let action = match contents {
                None => Action::Missing,
                Some(current) => {
                    let merged = certchain::merge(current, ca_pem);
                    if merged.changed {
                        Action::Patch {
                            backup: backup_path(path, stamp),
                            old_content: current.clone(),
                            new_content: merged.chain,
                        }
                    } else {
                        Action::AlreadyPatched
                    }
                }
            };
            ChainPlan { path: path.clone(), action }
        })
        .collect()
}

/// Plan the reverse: take our CA back out of each chain. Same shape as [`plan`] — a
/// `Patch` whose `new_content` is the chain without our CA — so [`apply`] runs it unchanged,
/// and a chain that never had our CA is left alone.
///
/// `originals` are earlier copies of each chain, `(path, contents)`, best first: the backups
/// the takeover kept on the controller and here. When one holds exactly the chain minus our
/// CA, its bytes go back as they were (see [`original_among`]); otherwise our CA is stripped.
pub fn plan_revert(chains: &[(String, Option<String>)], originals: &[(String, String)], ca_pem: &str, stamp: &str) -> Vec<ChainPlan> {
    chains
        .iter()
        .map(|(path, contents)| {
            let action = match contents {
                None => Action::Missing,
                Some(current) => {
                    let stripped = certchain::strip(current, ca_pem);
                    if stripped.changed {
                        let candidates: Vec<&str> = originals.iter().filter(|(p, _)| p == path).map(|(_, c)| c.as_str()).collect();
                        let new_content = original_among(current, &candidates, ca_pem).map(str::to_string).unwrap_or(stripped.chain);
                        Action::Patch { backup: backup_path(path, stamp), old_content: current.clone(), new_content }
                    } else {
                        Action::AlreadyPatched
                    }
                }
            };
            ChainPlan { path: path.clone(), action }
        })
        .collect()
}

/// The first of `candidates` that is `current` with our CA taken out: same certificates, same
/// order, none of ours. Its exact bytes put the file back as it was before the takeover. A
/// backup from before some other change to the chain doesn't match, so that change is kept.
pub fn original_among<'a>(current: &str, candidates: &[&'a str], ca_pem: &str) -> Option<&'a str> {
    let target = certchain::strip(current, ca_pem).chain;
    candidates
        .iter()
        .copied()
        .find(|c| !certchain::strip(c, ca_pem).changed && certchain::same_certs(c, &target))
}

/// Read the `<path>.<stamp>.backup` copies beside a chain on the controller, newest first
/// (at most 20). Blocking.
pub fn read_backups(ssh: &Ssh, path: &str) -> Vec<String> {
    let listed = ssh.run(&format!("ls -t {path}.*.backup 2>/dev/null | head -n 20"), false).unwrap_or_default();
    listed.lines().map(str::trim).filter(|l| !l.is_empty()).filter_map(|f| ssh.read_file(f)).collect()
}

/// What a completed swap did, for the caller to report and to decide on a reboot.
#[derive(Debug, Clone, Default)]
pub struct Applied {
    /// Chains that were patched (path + the local copy of the original, to keep).
    pub patched: Vec<(String, String)>,
    /// Chains found already patched.
    pub already: Vec<String>,
    /// Chains not present on this controller.
    pub missing: Vec<String>,
}

impl Applied {
    /// A reboot is needed when a chain other than the MQTT broker's changed.
    pub fn reboot_needed(&self) -> bool {
        self.patched.iter().any(|(p, _)| !crate::is_broker_chain(p))
    }

    /// The MQTT broker's chain changed: restart the broker ([`crate::mqtt::restart_broker_cmd`])
    /// unless the controller reboots anyway.
    pub fn broker_changed(&self) -> bool {
        self.patched.iter().any(|(p, _)| crate::is_broker_chain(p))
    }
}

/// Read a controller's chains, returning `(path, Some(contents)|None)` per candidate.
/// Blocking (SSH shells out); run it off the async executor.
pub fn read_chains(ssh: &Ssh, paths: &[&str]) -> Vec<(String, Option<String>)> {
    paths
        .iter()
        .map(|p| {
            let contents = if ssh.exists(p) { ssh.read_file(p) } else { None };
            (p.to_string(), contents)
        })
        .collect()
}

/// Carry out a plan over SSH: for each `Patch`, copy the original to its backup on the
/// controller, then overwrite the chain. Blocking. Returns what was done; the caller
/// reboots if [`Applied::reboot_needed`].
///
/// Errors leave earlier chains patched (each with its backup on the controller), so a
/// failure is recoverable from the backups rather than losing a chain.
pub fn apply(ssh: &Ssh, plan: &[ChainPlan]) -> Result<Applied, SwapError> {
    let mut done = Applied::default();
    for item in plan {
        match &item.action {
            Action::Missing => done.missing.push(item.path.clone()),
            Action::AlreadyPatched => done.already.push(item.path.clone()),
            Action::Patch { backup, old_content, new_content } => {
                // Back up the current file on the controller before touching it.
                ssh.run(&format!("cp -p {} {}", item.path, backup), true)
                    .map_err(|source| SwapError::Backup { path: item.path.clone(), source })?;
                ssh.put_stream(new_content.as_bytes(), &format!("cat > {}", item.path))
                    .map_err(|source| SwapError::Write { path: item.path.clone(), source })?;
                done.patched.push((item.path.clone(), old_content.clone()));
            }
        }
    }
    Ok(done)
}

/// Ask the controller to reboot (so a changed chain takes effect). Deliberately separate
/// from [`apply`] so the caller decides and confirms.
pub fn reboot(ssh: &Ssh) -> Result<(), SshError> {
    // Detach so the command returns before SSH drops with the box.
    ssh.run("(sleep 1; reboot) >/dev/null 2>&1 &", false).map(|_| ())
}

#[derive(Debug, thiserror::Error)]
pub enum SwapError {
    #[error("could not back up {path} before changing it: {source}")]
    Backup { path: String, source: SshError },
    #[error("backed up {path} but could not write the new chain: {source}")]
    Write { path: String, source: SshError },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn self_signed(cn: &str) -> String {
        let ca = crate::ca::Ca::generate(cn).unwrap();
        ca.cert_pem().to_string()
    }

    #[test]
    fn backup_path_sits_beside_the_file() {
        assert_eq!(
            backup_path("/etc/openvpn/clientca-prod.pem", "2026-21-10--12-00-00"),
            "/etc/openvpn/clientca-prod.pem.2026-21-10--12-00-00.backup"
        );
    }

    #[test]
    fn plan_skips_missing_patches_new_and_noops_present() {
        let ca = self_signed("openComposer CA");
        let other = self_signed("Something Else");
        let chains = vec![
            ("/a/missing.pem".to_string(), None),
            ("/b/fresh.pem".to_string(), Some(other.clone())),
            ("/c/done.pem".to_string(), Some(format!("{other}\n{ca}"))),
        ];
        let p = plan(&chains, &ca, "STAMP");

        assert_eq!(p[0].action, Action::Missing);
        assert!(matches!(p[1].action, Action::Patch { .. }));
        assert_eq!(p[2].action, Action::AlreadyPatched);

        // Only the fresh chain counts as a change (→ reboot).
        assert_eq!(p.iter().filter(|c| c.changes()).count(), 1);
        if let Action::Patch { backup, new_content, .. } = &p[1].action {
            assert_eq!(backup, "/b/fresh.pem.STAMP.backup");
            assert!(new_content.contains(&ca));
            assert!(new_content.contains(&other));
        }
    }

    #[test]
    fn applied_reboot_logic() {
        let a = Applied { patched: vec![("/x".into(), "old".into())], ..Default::default() };
        assert!(a.reboot_needed());
        assert!(!a.broker_changed());
        let b = Applied { already: vec!["/y".into()], ..Default::default() };
        assert!(!b.reboot_needed());
        // The broker's chain alone takes a broker restart, not a reboot.
        let c = Applied { patched: vec![(crate::paths::MOSQUITTO_CA_CHAIN.into(), "old".into())], ..Default::default() };
        assert!(!c.reboot_needed());
        assert!(c.broker_changed());
    }

    #[test]
    fn legacy_takeover_patches_the_broker_chain() {
        let ca = self_signed("openComposer CA");
        let mqtt = self_signed("MQTT CA");
        let paths = crate::client_ca_chains(c4_dialect::TakeoverEra::Derived);
        let chains: Vec<(String, Option<String>)> = paths.iter().map(|p| (p.to_string(), Some(mqtt.clone()))).collect();
        let p = plan(&chains, &ca, "S");
        let broker = p.iter().find(|c| c.path == crate::paths::MOSQUITTO_CA_CHAIN).expect("broker chain planned");
        match &broker.action {
            Action::Patch { backup, new_content, .. } => {
                assert_eq!(backup, "/etc/mosquitto/certs/ca-chain.pem.S.backup");
                assert!(certchain::contains(new_content, &ca) && certchain::contains(new_content, &mqtt));
            }
            other => panic!("expected a patch, got {other:?}"),
        }
        // A second run finds it done.
        let again: Vec<(String, Option<String>)> = p
            .iter()
            .map(|c| match &c.action {
                Action::Patch { new_content, .. } => (c.path.clone(), Some(new_content.clone())),
                _ => (c.path.clone(), None),
            })
            .collect();
        assert!(plan(&again, &ca, "S2").iter().all(|c| c.action == Action::AlreadyPatched));
    }

    #[test]
    fn revert_puts_the_original_bytes_back() {
        let ca = self_signed("openComposer CA");
        let (mqtt, other) = (self_signed("MQTT CA"), self_signed("Someone Else CA"));
        let path = crate::paths::MOSQUITTO_CA_CHAIN.to_string();
        // An original with its own formatting, which a strip alone wouldn't reproduce.
        let original = format!("{mqtt}\n\n{other}\n\n");
        let patched = certchain::merge(&original, &ca).chain;
        // An older backup from before `other` was added doesn't match and is passed over.
        let older = format!("{mqtt}\n");
        let originals = vec![(path.clone(), older), (path.clone(), original.clone())];
        let p = plan_revert(&[(path.clone(), Some(patched.clone()))], &originals, &ca, "R");
        match &p[0].action {
            Action::Patch { new_content, old_content, backup } => {
                assert_eq!(new_content, &original, "exact original bytes");
                assert_eq!(old_content, &patched);
                assert_eq!(backup, &format!("{path}.R.backup"));
            }
            other => panic!("expected a patch, got {other:?}"),
        }
    }

    #[test]
    fn revert_strips_when_no_backup_matches() {
        let ca = self_signed("openComposer CA");
        let (mqtt, later) = (self_signed("MQTT CA"), self_signed("Added Later CA"));
        let path = crate::paths::MOSQUITTO_CA_CHAIN.to_string();
        // Someone added a CA after the takeover: the backup predates it, so it isn't restored.
        let backup = format!("{mqtt}\n");
        let current = format!("{mqtt}\n{ca}\n{later}\n");
        let p = plan_revert(&[(path.clone(), Some(current))], &[(path.clone(), backup)], &ca, "R");
        match &p[0].action {
            Action::Patch { new_content, .. } => {
                assert!(!certchain::contains(new_content, &ca));
                assert!(certchain::contains(new_content, &later), "the later change is kept");
            }
            other => panic!("expected a patch, got {other:?}"),
        }
        // A chain without our CA is left alone, backups or not.
        let p = plan_revert(&[(path.clone(), Some(format!("{mqtt}\n")))], &[], &ca, "R");
        assert_eq!(p[0].action, Action::AlreadyPatched);
    }

    #[test]
    fn original_among_skips_backups_holding_our_ca() {
        let ca = self_signed("openComposer CA");
        let mqtt = self_signed("MQTT CA");
        let current = format!("{mqtt}\n{ca}\n");
        // A backup taken after a takeover still holds our CA: never a revert target.
        let after = current.clone();
        let before = format!("{mqtt}\n");
        assert_eq!(original_among(&current, &[after.as_str(), before.as_str()], &ca), Some(before.as_str()));
        assert_eq!(original_among(&current, &[after.as_str()], &ca), None);
    }
}
