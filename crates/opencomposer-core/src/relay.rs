//! The app side of openComposer's own relay ([`c4_relay`]): the relay folder (its CA, the
//! server's keys and config, who is enrolled), and enrolling or unenrolling a controller,
//! which an approved `Op::RelayEnrol` / `Op::RelayUnenrol` runs.
//!
//! The relay folder is `OC_RELAY_DIR`, or `relay` under openComposer's data folder. The relay
//! server container mounts the same folder (see `server/compose.relay.yaml`). It holds the
//! dealer's own keys, generated here: they're never committed, and a client's key leaves it
//! only onto its own controller.
//!
//! What this is not: a way into Control4's remote access. Nothing here talks to Control4's
//! cloud or uses its certificates; enrolling needs openComposer's own SSH key on the controller
//! (installed by Set up access) and the owner's approval of the change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use c4_relay::Endpoint;
use c4_takeover::ca::{Ca, LeafRole};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::SavedDirector;
use crate::state::{App, AppError, AppResult};

/// The relay folder in use.
pub fn dir(app: &App) -> PathBuf {
    dir_for(&app.paths)
}

/// The relay folder for a data folder: `OC_RELAY_DIR`, or `relay` under it.
pub fn dir_for(paths: &crate::config::Paths) -> PathBuf {
    match std::env::var_os("OC_RELAY_DIR") {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => paths.data.join("relay"),
    }
}

/// `relay.json`: where controllers dial, and which client name each enrolled Director has.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct RelayFile {
    endpoint: Option<Endpoint>,
    /// Saved Director id → its current client certificate name.
    #[serde(default)]
    enrolled: BTreeMap<String, String>,
}

fn read_info(dir: &Path) -> AppResult<RelayFile> {
    let path = dir.join("relay.json");
    let text = std::fs::read_to_string(&path).map_err(|_| {
        AppError::Other(format!(
            "no relay set up in {} yet: run `opencomposer-server relay-init <public host>` (or the relay_init tool) first",
            dir.display()
        ))
    })?;
    serde_json::from_str(&text).map_err(|e| AppError::Other(format!("{} is damaged: {e}", path.display())))
}

fn write_info(dir: &Path, info: &RelayFile) -> AppResult<()> {
    let text = serde_json::to_string_pretty(info).map_err(|e| AppError::Other(e.to_string()))?;
    write_private(&dir.join("relay.json"), &text)
}

/// Write a file only its owner can read (keys, and the folder's own records).
fn write_private(path: &Path, text: &str) -> AppResult<()> {
    let err = |e: std::io::Error| AppError::Other(format!("couldn't write {}: {e}", path.display()));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path).map_err(err)?;
        f.write_all(text.as_bytes()).map_err(err)
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, text).map_err(err)
    }
}

fn write_public(path: &Path, text: &str) -> AppResult<()> {
    std::fs::write(path, text).map_err(|e| AppError::Other(format!("couldn't write {}: {e}", path.display())))
}

fn create_dir_private(path: &Path) -> AppResult<()> {
    let err = |e: std::io::Error| AppError::Other(format!("couldn't create {}: {e}", path.display()));
    std::fs::create_dir_all(path).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).map_err(err)?;
    }
    Ok(())
}

fn load_ca(dir: &Path) -> AppResult<Ca> {
    let read = |n: &str| {
        std::fs::read_to_string(dir.join(n)).map_err(|e| AppError::Other(format!("couldn't read {}: {e}", dir.join(n).display())))
    };
    Ca::adopt(&read("ca.crt")?, &read("ca.key")?).map_err(|e| AppError::Other(format!("the relay CA in {} won't load: {e}", dir.display())))
}

/// Set up a relay folder: a fresh CA (the relay's own, separate from the one controllers trust
/// for Director clients), the server's certificate and key, the DH group, `server.conf` and an
/// empty `ccd/`. Refuses if the folder already has a relay.
pub fn init(dir: &Path, endpoint: &Endpoint) -> AppResult<Value> {
    if dir.join("relay.json").exists() {
        return Err(AppError::Other(format!("{} already has a relay; remove the folder first to start over", dir.display())));
    }
    create_dir_private(dir)?;
    create_dir_private(&dir.join("ccd"))?;
    let ca = Ca::generate("openComposer relay CA").map_err(|e| AppError::Other(e.to_string()))?;
    let server = ca.issue_leaf("ocrelay-server", LeafRole::Server).map_err(|e| AppError::Other(e.to_string()))?;
    write_public(&dir.join("ca.crt"), ca.cert_pem())?;
    write_private(&dir.join("ca.key"), ca.key_pem())?;
    write_public(&dir.join("server.crt"), &server.cert_pem)?;
    write_private(&dir.join("server.key"), &server.key_pem)?;
    write_public(&dir.join("dh.pem"), c4_relay::DH_FFDHE2048)?;
    write_public(&dir.join("server.conf"), &c4_relay::server_conf(endpoint.port))?;
    write_info(dir, &RelayFile { endpoint: Some(endpoint.clone()), enrolled: BTreeMap::new() })?;
    Ok(json!({
        "dir": dir.display().to_string(),
        "endpoint": endpoint.to_string(),
        "note": format!(
            "Relay set up. Start the relay server with server/compose.relay.yaml (it mounts this folder), make TCP {} \
             on {} reach it, then enrol controllers with relay_enrol. Keep this folder private: it holds the relay's keys.",
            endpoint.port, endpoint.host
        ),
    }))
}

/// The relay: where it is, which saved Directors are enrolled, who is connected now and at what
/// tunnel address (what to connect openComposer to). Reads the folder only.
pub fn status(app: &App) -> AppResult<Value> {
    let dir = dir(app);
    let info = read_info(&dir)?;
    let connected = std::fs::read_to_string(dir.join("status.log")).map(|t| c4_relay::parse_status(&t)).unwrap_or_default();
    let assigned = std::fs::read_to_string(dir.join("ipp.txt")).map(|t| c4_relay::parse_ipp(&t)).unwrap_or_default();
    let config = app.config.read().unwrap();
    let enrolled: Vec<Value> = info
        .enrolled
        .iter()
        .map(|(id, cn)| {
            let live = connected.iter().find(|c| &c.common_name == cn);
            let address = live.map(|c| c.address.clone()).or_else(|| assigned.iter().find(|(n, _)| n == cn).map(|(_, ip)| ip.to_string()));
            json!({
                "director": config.director(id).map(|d| d.name.clone()),
                "director_id": id,
                "common_name": cn,
                "connected": live.is_some(),
                "address": address,
                "from": live.map(|c| c.real_address.clone()),
                "since": live.map(|c| c.connected_since.clone()),
            })
        })
        .collect();
    let unknown: Vec<&c4_relay::Connected> = connected.iter().filter(|c| !info.enrolled.values().any(|cn| cn == &c.common_name)).collect();
    Ok(json!({
        "dir": dir.display().to_string(),
        "endpoint": info.endpoint.as_ref().map(|e| e.to_string()),
        "enrolled": enrolled,
        "connected_not_enrolled_here": unknown,
        "note": "Connect openComposer to an enrolled controller at its address (add it as a Director, or set the \
                 site's host to it). The relay server writes status.log every 10 seconds.",
    }))
}

/// The relay endpoint, to show on an enrol approval card.
pub fn endpoint(app: &App) -> AppResult<Endpoint> {
    read_info(&dir(app))?.endpoint.ok_or_else(|| AppError::Other("relay.json has no endpoint; run relay-init again".into()))
}

fn ssh_host(saved: &SavedDirector) -> String {
    control4_soap::soap::split_addr(&saved.host, 0).0
}

/// Enrol: issue the controller a client certificate under the relay CA and install the
/// controller side over openComposer's SSH key. Runs from an approved `Op::RelayEnrol`.
pub async fn enrol(app: &Arc<App>, saved: &SavedDirector, relay_at: &str) -> AppResult<Vec<String>> {
    let dir = dir(app);
    let mut info = read_info(&dir)?;
    let endpoint = Endpoint::parse(relay_at).map_err(|e| AppError::Other(e.to_string()))?;
    let ca = load_ca(&dir)?;
    let tag = uuid::Uuid::new_v4().simple().to_string();
    let cn = c4_relay::client_cn(&saved.id, &tag[..8]);
    let leaf = ca.issue_leaf(&cn, LeafRole::Client).map_err(|e| AppError::Other(e.to_string()))?;
    let script = c4_relay::install_script(&endpoint, ca.cert_pem(), &leaf.cert_pem, &leaf.key_pem);

    let ssh = crate::takeover::key_login(app, &ssh_host(saved)).await?;
    let out = tokio::task::spawn_blocking(move || ssh.put_stream(script.as_bytes(), "sh -s"))
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(format!("the controller side didn't install: {e}")))?;
    let report = c4_relay::parse_install(&out).map_err(|why| AppError::Other(format!("the controller side didn't install, nothing was left on it: {why}")))?;

    // A controller enrolled before keeps its old client out.
    if let Some(old) = info.enrolled.insert(saved.id.clone(), cn.clone()) {
        disable(&dir, &old)?;
    }
    write_info(&dir, &info)?;
    Ok(vec![
        format!("{} now dials the relay at {endpoint} as {cn} (its OpenVPN {})", saved.name, report.openvpn),
        format!("starts at boot from {}", report.runlevels.join(", ")),
        "relay_status shows its tunnel address once it connects".into(),
    ])
}

/// Unenrol: remove the controller side (if the controller can be reached) and shut the client's
/// certificate out at the relay either way. Runs from an approved `Op::RelayUnenrol`.
pub async fn unenrol(app: &Arc<App>, saved: &SavedDirector) -> AppResult<Vec<String>> {
    let dir = dir(app);
    let mut info = read_info(&dir)?;
    let Some(cn) = info.enrolled.get(&saved.id).cloned() else {
        return Err(AppError::Other(format!("{} isn't enrolled in the relay in {}", saved.name, dir.display())));
    };
    let mut notes = Vec::new();
    match crate::takeover::key_login(app, &ssh_host(saved)).await {
        Ok(ssh) => {
            let script = c4_relay::uninstall_script();
            let out = tokio::task::spawn_blocking(move || ssh.put_stream(script.as_bytes(), "sh -s")).await.map_err(|e| AppError::Other(e.to_string()))?;
            match out {
                Ok(o) if o.contains("OCRELAY_REMOVED") => notes.push(format!("removed the relay client from {}", saved.name)),
                Ok(o) => notes.push(format!("the controller didn't confirm the removal: {}", o.trim().lines().last().unwrap_or(""))),
                Err(e) => notes.push(format!("couldn't remove the relay client from {}: {e}", saved.name)),
            }
        }
        Err(e) => notes.push(format!("couldn't reach {} to remove its relay client ({e}); the relay refuses it anyway", saved.name)),
    }
    disable(&dir, &cn)?;
    info.enrolled.remove(&saved.id);
    write_info(&dir, &info)?;
    notes.push(format!("the relay now refuses {cn}"));
    Ok(notes)
}

/// Shut a client out at the relay: a `ccd/<name>` holding `disable`, which the server reads at
/// each connection.
fn disable(dir: &Path, cn: &str) -> AppResult<()> {
    c4_relay::check_cn(cn).map_err(|e| AppError::Other(e.to_string()))?;
    create_dir_private(&dir.join("ccd"))?;
    write_public(&dir.join("ccd").join(cn), "disable\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_writes_a_complete_private_relay_folder_once() {
        let tmp = std::env::temp_dir().join(format!("oc-relay-test-{}", uuid::Uuid::new_v4().simple()));
        let ep = Endpoint::parse("relay.example.net:1194").unwrap();
        init(&tmp, &ep).unwrap();
        for f in ["ca.crt", "ca.key", "server.crt", "server.key", "dh.pem", "server.conf", "relay.json"] {
            assert!(tmp.join(f).exists(), "{f}");
        }
        assert!(tmp.join("ccd").is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(tmp.join("ca.key")).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&tmp).unwrap().permissions().mode() & 0o777, 0o700);
        }
        // The CA loads back and isn't the takeover CA's name.
        assert_eq!(load_ca(&tmp).unwrap().common_name(), "openComposer relay CA");
        assert!(init(&tmp, &ep).is_err());

        disable(&tmp, "ocrelay-abc-12345678").unwrap();
        assert_eq!(std::fs::read_to_string(tmp.join("ccd/ocrelay-abc-12345678")).unwrap(), "disable\n");
        assert!(disable(&tmp, "../../etc/passwd").is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
