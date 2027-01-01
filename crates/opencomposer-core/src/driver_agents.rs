//! DriverWorks agent packages share the device file library and installation path.
//! Only files that declare themselves to be agents belong in the project-level picker.

use std::collections::BTreeMap;
use std::sync::Arc;

use c4_drivers::LocalDriver;
use c4_ops::{Op, is_agent_file_name, snapshot::Snapshot};
use c4_project::{ItemKind, Project};
use serde_json::{Value, json};

use crate::library::LibraryDriver;
use crate::state::{App, AppError, AppResult, Session};

pub(crate) fn in_room(driver: &str) -> AppError {
    AppError::Other(format!("{driver} is an agent. Use Add agent or agent_catalog and add_driver_agent to add it at the project level."))
}

fn installed_agent(info: &Value, driver: &str) -> bool {
    let Some(proxy) = info["primaryProxy"].as_str().filter(|s| !s.trim().is_empty()) else { return false };
    let Some([one]) = info["proxies"].as_array().map(Vec::as_slice) else { return false };
    let name = one.as_str().or_else(|| one["proxy"].as_str()).or_else(|| one["name"].as_str());
    info["filename"].as_str() == Some(driver) && info["isAgent"] == true
        && info["isProxy"] == false && info["isCombo"] == true && is_agent_file_name(driver)
        && name == Some(proxy)
}

fn entries<'a>(p: &Project, files: &[Value], local: impl IntoIterator<Item = &'a LibraryDriver>) -> (Vec<Value>, Vec<String>) {
    // A controller file reserves its name even if it isn't an eligible agent.
    let mut candidates = BTreeMap::new();
    for info in files {
        let Some(file) = info["filename"].as_str() else { continue };
        let agent = installed_agent(info, file).then(|| (file, info["name"].as_str().unwrap_or_default(), "controller"));
        candidates.insert(file.to_ascii_lowercase(), agent);
    }
    let mut conflicts = Vec::new();
    for d in local {
        let file = d.meta.filename.as_str();
        if !d.meta.has_agent_proxy || !is_agent_file_name(file) {
            continue;
        }
        let choice = candidates.entry(file.to_ascii_lowercase()).or_insert_with(|| Some((file, &d.meta.name, d.source)));
        if choice.is_none() {
            conflicts.push(format!("The controller already has an incompatible file named {file}. Check the controller copy before adding the library agent."));
        }
    }
    let mut rows = Vec::new();
    for (file, label, source) in candidates.into_values().flatten() {
        let title = if label.trim().is_empty() { file } else { label.trim() };
        let id = p.root.and_then(|root| added_id(p, root, file, &[]));
        if id.is_none() && p.devices_running(file).next().is_some() {
            conflicts.push(format!("Check project items for {file}. Expected one agent at the project root."));
            continue;
        }
        rows.push(json!({
            "driver": file, "title": title, "source": source, "from_library": source != "controller", "id": id
        }));
    }
    (rows, conflicts)
}

async fn inventories(app: &Arc<App>, broker: &c4_webapi::Broker) -> AppResult<(Vec<Value>, BTreeMap<String, LibraryDriver>)> {
    let app = app.clone();
    let (controller, local) = tokio::join!(broker.list_drivers(), crate::scope::blocking(move || crate::library::index(&app)));
    Ok((controller.map_err(|e| AppError::Other(e.to_string()))?, local))
}

pub(crate) async fn catalog(app: &Arc<App>, s: &Session, p: &Project) -> AppResult<(Vec<Value>, Vec<String>)> {
    let broker = app.broker(s).await?;
    let (files, local) = inventories(app, &broker).await?;
    Ok(entries(p, &files, local.values()))
}

// The same package is never both a driver in a room and an agent. Check the
// bytes behind the cached library row again before putting them on the card.
fn library_install(driver: &str, bytes: Vec<u8>, source: &str) -> AppResult<Op> {
    if !is_agent_file_name(driver) || !LocalDriver::read(driver, &bytes).is_some_and(|d| d.has_agent_proxy) {
        return Err(AppError::Other(format!("{driver} must be a DriverWorks agent with a single self proxy. Check the driver library.")));
    }
    Ok(Op::InstallDriver { filename: driver.into(), source: source.into(), bytes })
}

// An exact lookup includes proxies. The inventory also catches case variants.
fn check_absent(driver: &str, info: Option<&Value>, files: &[Value]) -> AppResult<()> {
    if info.is_some() || files.iter().any(|v| v["filename"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(driver))) {
        return Err(AppError::Other(format!("{driver} is already on the controller. Refresh the agent list before adding it.")));
    }
    Ok(())
}

fn installed_id<'a>(driver: &str, info: Option<&'a Value>, expected: Option<&str>) -> AppResult<&'a str> {
    let info = info.ok_or_else(|| AppError::Other(format!("{driver} is missing. Import it into the library or install it first, then refresh agent_catalog.")))?;
    if !installed_agent(info, driver) {
        return Err(AppError::Other(format!("The controller does not list {driver} as an agent. Check agent_catalog for the exact filename.")));
    }
    let id = info["md5sum"].as_str().filter(|id| !id.is_empty()).ok_or_else(|| AppError::Other(format!(
        "Couldn't verify the controller's file identifier for {driver}. Refresh the agent list."
    )))?;
    if expected.is_some_and(|e| !id.eq_ignore_ascii_case(e)) {
        return Err(AppError::Other(format!("The controller's copy of {driver} does not match the approval. Check the file and refresh the agent list.")));
    }
    Ok(id)
}

/// Compare the controller's file identifier across the approval. Driver version
/// numbers alone do not distinguish same-version development builds.
#[derive(Default)]
pub(crate) struct AgentFiles {
    project_uuid: Option<String>,
    digests: BTreeMap<String, String>,
    undo_agents: BTreeMap<u32, String>,
}

impl AgentFiles {
    fn for_batch(before: &Snapshot, undo: Option<&Snapshot>, ops: &[Op]) -> AppResult<Self> {
        let mut files = Self::default();
        if let Some(after) = undo {
            for op in ops {
                let Op::RemoveItem { id } = op else { continue };
                if let Some(item) = after.project.item(*id)
                    && item.kind == ItemKind::Agent
                    && let Some(driver) = item.driver.as_deref().filter(|d| is_agent_file_name(d))
                {
                    files.undo_agents.insert(*id, driver.to_owned());
                }
            }
        }
        if !files.undo_agents.is_empty() || ops.iter().any(|op| matches!(op, Op::AddDriverAgent { .. })) {
            files.project_uuid = crate::project_settings::root_value(&undo.unwrap_or(before).xml, "uuid");
            files.check_project(before)?;
            files.check_removals(&before.project, None)?;
        }
        Ok(files)
    }

    fn check_project(&self, snap: &Snapshot) -> AppResult<()> {
        if self.project_uuid.as_deref().is_none_or(|id| id.trim().is_empty()) {
            return Err(AppError::Other("The project has no identifier to verify this agent change. Refresh the project and try again.".into()));
        }
        if self.project_uuid != crate::project_settings::root_value(&snap.xml, "uuid") {
            return Err(AppError::Other("The project changed since approval. Refresh the project and review the agent again.".into()));
        }
        Ok(())
    }

    // IDs can be reused. Check every removal before the first write and the
    // particular one again just before deleting it later in a mixed batch.
    fn check_removals(&self, p: &Project, only: Option<u32>) -> AppResult<()> {
        for (&id, file) in &self.undo_agents {
            if only.is_none_or(|one| one == id) && p.root.and_then(|root| added_id(p, root, file, &[id])).is_none() {
                return Err(AppError::Other(format!("Project item #{id} no longer matches the {file} agent. Refresh the project before undoing.")));
            }
        }
        Ok(())
    }
}

fn check_batch(driver: &str, ops: &[Op]) -> AppResult<()> {
    if !is_agent_file_name(driver) {
        return Err(AppError::Other(c4_ops::OpError::BadDriverFile(driver.into()).to_string()));
    }
    let mut adding = false;
    for op in ops {
        match op {
            Op::AddDriverAgent { driver: file, .. } if file.eq_ignore_ascii_case(driver) => {
                if adding {
                    return Err(AppError::Other(format!("Add {driver} only once per change. Removing an agent leaves its package installed.")));
                }
                adding = true;
            }
            Op::AddDevice { driver: file, .. } if file.eq_ignore_ascii_case(driver) => return Err(in_room(driver)),
            Op::RemoveDriverFile { filename } | Op::InstallDriver { filename, .. } | Op::UpdateDriver { filename, .. }
                if filename.eq_ignore_ascii_case(driver) => return Err(AppError::Other(format!(
                    "Can't change {driver} separately while adding it as an agent."
                ))),
            _ => {}
        }
    }
    Ok(())
}

/// Expand library choices before preview so the upload appears on the same approval.
pub(crate) async fn prepare(app: &Arc<App>, s: &Session, before: &Snapshot, undo: Option<&Snapshot>, ops: &mut Vec<Op>) -> AppResult<AgentFiles> {
    let mut files = AgentFiles::for_batch(before, undo, ops)?;
    if !ops.iter().any(|o| matches!(o, Op::AddDriverAgent { .. })) {
        return Ok(files);
    }
    let broker = app.broker(s).await?;
    // One scan per proposal, even when adding several files. Recheck each
    // destination immediately before upload in case the approval waited.
    let (controller, local) = if ops.iter().any(|op| matches!(op, Op::AddDriverAgent { from_library: true, .. })) {
        inventories(app, &broker).await?
    } else {
        Default::default()
    };
    let mut installs = Vec::new();
    for (at, op) in ops.iter().enumerate() {
        let Op::AddDriverAgent { driver, from_library, .. } = op else { continue };
        check_batch(driver, ops)?;
        let info = broker.driver_info(driver).await.map_err(|e| AppError::Other(e.to_string()))?;
        let digest = if *from_library {
            check_absent(driver, info.as_ref(), &controller)?;
            let entry = local.get(&driver.to_ascii_lowercase()).filter(|d| d.meta.filename == *driver).cloned()
                .ok_or_else(|| AppError::Other(format!("Couldn't find {driver} in the library. Refresh the agent list.")))?;
            let (digest, install) = crate::scope::blocking(move || -> AppResult<_> {
                let file = &entry.meta.filename;
                let bytes = std::fs::read(&entry.path).map_err(|e| AppError::Other(format!("Couldn't read {file} from the library. {e}")))?;
                Ok((format!("{:x}", md5::compute(&bytes)), library_install(file, bytes, entry.source_label())?))
            }).await?;
            installs.push((at, install));
            digest
        } else {
            installed_id(driver, info.as_ref(), None)?.to_owned()
        };
        files.digests.insert(driver.clone(), digest);
    }
    insert_installs(ops, installs);
    Ok(files)
}

// Keep each approved upload immediately before the addition whose file it supplies.
fn insert_installs(ops: &mut Vec<Op>, installs: Vec<(usize, Op)>) {
    for (at, install) in installs.into_iter().rev() {
        ops.insert(at, install);
    }
}

/// The card may be open while someone else changes the project or its files.
/// Never reinstall over a new file or create a second copy of a project agent.
pub(crate) async fn before_apply(app: &Arc<App>, s: &Session, ops: &[Op], at: usize, files: &AgentFiles) -> AppResult<()> {
    if files.digests.is_empty() && files.undo_agents.is_empty() {
        return Ok(());
    }
    let current = &ops[at];
    let pending = match (current, ops.get(at + 1)) {
        (Op::AddDriverAgent { driver, project, .. }, _) => Some((driver, *project, false)),
        (Op::InstallDriver { filename, .. }, Some(Op::AddDriverAgent { driver, project, from_library: true, .. }))
            if driver == filename => Some((driver, *project, true)),
        _ => None,
    };
    let removal = match current {
        Op::RemoveItem { id } if files.undo_agents.contains_key(id) => Some(*id),
        _ => None,
    };
    if at != 0 && pending.is_none() && removal.is_none() {
        return Ok(());
    }
    let snap = s.snapshot(true).await?;
    files.check_project(&snap)?;
    if at == 0 || removal.is_some() {
        files.check_removals(&snap.project, if at == 0 { None } else { removal })?;
    }
    let Some((driver, project, before_upload)) = pending else { return Ok(()) };
    c4_ops::agent_ops::driver_agent_root(&snap.project, project, driver).map_err(|e| AppError::Other(e.to_string()))?;
    let broker = app.broker(s).await?;
    let info = broker.driver_info(driver).await.map_err(|e| AppError::Other(e.to_string()))?;
    if before_upload {
        let inventory = broker.list_drivers().await.map_err(|e| AppError::Other(e.to_string()))?;
        check_absent(driver, info.as_ref(), &inventory)?;
    } else {
        let expected = files.digests.get(driver).ok_or_else(|| AppError::Other(format!("Missing file approval for {driver}.")))?;
        installed_id(driver, info.as_ref(), Some(expected))?;
    }
    Ok(())
}

fn added_id(p: &Project, root: u32, driver: &str, created: &[u32]) -> Option<u32> {
    let mut matches = p.devices_running(driver);
    let agent = matches.next()?;
    (p.root == Some(root) && agent.kind == ItemKind::Agent && agent.parent == Some(root)
        && matches.next().is_none() && (created.is_empty() || created == [agent.id])).then_some(agent.id)
}

/// Clear the reported ID first. Failed readback must never publish an
/// unconfirmed ID alongside earlier successful changes in the same batch.
pub(crate) fn confirm_added(
    files: &AgentFiles, root: u32, driver: &str, applied: &mut c4_director::Applied, readback: AppResult<Arc<Snapshot>>,
) -> AppResult<()> {
    let reported = std::mem::take(&mut applied.created);
    let snap = readback?;
    files.check_project(&snap)?;
    let id = added_id(&snap.project, root, driver, &reported).ok_or_else(|| AppError::Other(format!(
        "Director did not confirm a single project agent for {driver}. Refresh the project and check Agents before trying again."
    )))?;
    applied.created.push(id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn package(body: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("driver.xml", zip::write::SimpleFileOptions::default()).unwrap();
        write!(zip, "<devicedata><name>Library service</name>{body}</devicedata>").unwrap();
        zip.finish().unwrap().into_inner()
    }

    const AGENT: &str = r#"<agent>true</agent><combo>true</combo><proxies><proxy name="Service">service</proxy></proxies>"#;

    fn installed(file: &str) -> Value {
        json!({ "filename": file, "name": "Controller service", "isAgent": true, "isProxy": false, "isCombo": true,
            "primaryProxy": "service", "proxies": [{"proxy": "service"}], "md5sum": "a1b2" })
    }

    fn project(items: &str) -> Project {
        Project::parse(&format!("<currentstate><systemitems><item><id>1</id><type>1</type><name>Sample</name>
            <subitems>{items}</subitems></item></systemitems></currentstate>")).unwrap()
    }

    const SERVICE: &str = "<item><id>49</id><name>Service</name><type>9</type><c4i>Service.c4z</c4i></item>";

    #[test]
    fn catalog_prefers_controller_files_and_reports_existing_items() {
        let live = installed("service.c4z");
        let mut room = installed("room.c4z");
        room["isAgent"] = json!(false);
        let mut unnamed = installed("other.c4z");
        unnamed["name"] = json!("  ");
        let bytes = package(AGENT);
        let local = ["SERVICE.c4z", "Room.c4z", "library.c4z", "control4_agent_timer.c4z"].map(|name| LibraryDriver {
            meta: LocalDriver::read(name, &bytes).unwrap(), path: String::new(), source: "composer",
        });
        assert!(check_absent("Room.c4z", None, std::slice::from_ref(&room)).is_err());
        assert!(check_absent("library.c4z", None, std::slice::from_ref(&room)).is_ok());
        let (rows, conflicts) = entries(&project(SERVICE), &[live, room, unnamed], &local);
        assert_eq!(conflicts.len(), 1);
        assert!(conflicts[0].contains("incompatible file named Room.c4z"));
        assert_eq!(rows, vec![
            json!({"driver":"library.c4z", "title":"Library service", "source":"composer", "from_library":true, "id":null}),
            json!({"driver":"other.c4z", "title":"other.c4z", "source":"controller", "from_library":false, "id":null}),
            json!({"driver":"service.c4z", "title":"Controller service", "source":"controller", "from_library":false, "id":49}),
        ]);
    }

    #[test]
    fn an_approval_does_not_follow_a_replacement_project_with_the_same_root_id() {
        let snap = |id: &str| Snapshot::from_xml(format!("<currentstate><systemitems><item><id>1</id><type>1</type>
            <itemdata><uuid>{id}</uuid></itemdata></item></systemitems></currentstate>")).unwrap();
        let ops = [Op::RenameItem { id: 40, name: "Lounge".into() },
            Op::AddDriverAgent { driver: "service.c4z".into(), name: "Service".into(), project: 0, from_library: false }];
        let files = AgentFiles::for_batch(&snap("first"), None, &ops).unwrap();
        assert!(files.check_project(&snap("first")).is_ok());
        assert!(files.check_project(&snap("second")).is_err());
        assert!(AgentFiles::for_batch(&snap("  "), None, &ops).is_err());
        let mut missing = snap("first");
        missing.xml = missing.xml.replace("<uuid>first</uuid>", "");
        assert!(AgentFiles::for_batch(&missing, None, &ops).is_err());
        assert!(AgentFiles::for_batch(&missing, None, &ops[..1]).is_ok());
    }

    #[test]
    fn only_an_agent_with_a_single_proxy_is_installed_from_the_selected_bytes() {
        let bytes = package(AGENT);
        let install = |data| library_install("service.c4z", data, "Composer's driver folder");
        let op = install(bytes.clone()).unwrap();
        assert!(matches!(op, Op::InstallDriver { filename, bytes: data, source } if filename == "service.c4z" && data == bytes && source == "Composer's driver folder"));
        for body in [
            "<agent>true</agent>",
            "<agent>true</agent><combo>false</combo><proxies><proxy>service</proxy></proxies>",
            "<agent>true</agent><combo>true</combo><proxies><proxy/></proxies>",
            "<agent>true</agent><combo>true</combo><proxies><proxy>a</proxy><proxy>a</proxy></proxies>",
            "<combo>true</combo><proxies><proxy>service</proxy></proxies>",
            "<agent>true</agent><combo>true</combo><config><proxies><proxy>nested</proxy></proxies></config>",
        ] {
            assert!(install(package(body)).is_err(), "{body}");
        }
        assert!(install(vec![]).is_err());
    }

    #[test]
    fn uploads_precede_their_own_agent_on_the_approval() {
        let add = |file: &str, from_library| Op::AddDriverAgent {
            driver: file.into(), name: file.into(), project: 0, from_library,
        };
        let mut ops = vec![add("a.c4z", true), add("b.c4z", false), add("c.c4z", true)];
        let upload = |file: &str| library_install(file, package(AGENT), "the driver library").unwrap();
        insert_installs(&mut ops, vec![(0, upload("a.c4z")), (2, upload("c.c4z"))]);
        let order: Vec<_> = ops.iter().map(|op| match op {
            Op::InstallDriver { filename, .. } => ("install", filename.as_str()),
            Op::AddDriverAgent { driver, .. } => ("add", driver.as_str()),
            _ => unreachable!(),
        }).collect();
        assert_eq!(order, [("install", "a.c4z"), ("add", "a.c4z"), ("add", "b.c4z"), ("install", "c.c4z"), ("add", "c.c4z")]);
    }

    #[test]
    fn recheck_rejects_replacement_uploads_and_changed_controller_files() {
        let file = "service.c4z";
        let info = installed(file);
        assert!(check_absent(file, None, &[]).is_ok());
        assert!(check_absent(file, Some(&info), &[]).is_err());
        assert!(installed_id(file, None, None).is_err());
        assert_eq!(installed_id(file, Some(&info), None).unwrap(), "a1b2");
        for proxies in [json!(["service"]), json!([{"name":"service"}])] {
            let mut variant = info.clone();
            variant["proxies"] = proxies;
            assert!(installed_id(file, Some(&variant), None).is_ok());
        }
        for (field, value) in [
            ("isAgent", json!(false)), ("isProxy", json!(true)), ("isCombo", json!(false)),
            ("primaryProxy", json!("")), ("proxies", json!([])), ("filename", json!("other.c4z")), ("md5sum", json!("")),
            ("proxies", json!(["other"])), ("proxies", json!(["service", "other"])),
        ] {
            let mut changed = info.clone();
            changed[field] = value;
            assert!(installed_id(file, Some(&changed), None).is_err(), "{field}");
        }
        assert!(installed_id(file, Some(&info), Some("A1B2")).is_ok());
        assert!(installed_id(file, Some(&info), Some("ABCD")).is_err());
        assert!(installed_id(file, None, Some("A1B2")).is_err());
    }

    #[test]
    fn same_package_cannot_be_added_to_a_room_or_removed_in_the_batch() {
        let device = Op::AddDevice { room: 2, driver: "SERVICE.c4z".into(), name: "Light".into() };
        assert!(check_batch("service.c4z", std::slice::from_ref(&device)).is_err());
        assert!(check_batch("other.c4z", &[device]).is_ok());
        assert!(check_batch("service.c4z", &[Op::RemoveDriverFile { filename: "Service.c4z".into() }]).is_err());
        let add = |driver: &str| Op::AddDriverAgent { driver: driver.into(), name: "Service".into(), from_library: true, project: 0 };
        let repeated = [add("service.c4z"), Op::RemoveItem { id: 42 }, add("Service.c4z")];
        assert!(check_batch("service.c4z", &repeated).is_err());
    }

    #[test]
    fn undo_checks_the_live_package_before_removing_an_agent_id() {
        let snap = |item: &str| Snapshot::from_xml(format!("<currentstate><systemitems><item><id>1</id><type>1</type>
            <name>Sample</name><itemdata><uuid>first</uuid></itemdata><subitems>{item}</subitems></item></systemitems></currentstate>")).unwrap();
        let after = snap(SERVICE);
        let ops = [Op::RemoveItem { id: 49 }];
        let guard = AgentFiles::for_batch(&after, Some(&after), &ops).unwrap();
        assert!(guard.check_removals(&after.project, Some(49)).is_ok());
        for item in [SERVICE.replace("Service.c4z", "other.c4z"), SERVICE.replace("<type>9", "<type>8")] {
            let now = snap(&item);
            assert!(AgentFiles::for_batch(&now, Some(&after), &ops).is_err());
            assert!(guard.check_removals(&now.project, Some(49)).is_err());
        }
    }

    #[test]
    fn failed_readback_withholds_the_unconfirmed_agent_id() {
        let files = AgentFiles { project_uuid: Some("first".into()), ..Default::default() };
        let snap = Arc::new(Snapshot::from_xml(format!("<currentstate><systemitems><item><id>1</id><type>1</type>
            <itemdata><uuid>first</uuid></itemdata><subitems>{SERVICE}</subitems></item></systemitems></currentstate>")).unwrap());
        for (reported, read) in [(49, Err(AppError::Other("disconnected".into()))), (51, Ok(snap.clone()))] {
            let mut result = c4_director::Applied { created: vec![reported], ..Default::default() };
            assert!(confirm_added(&files, 1, "Service.c4z", &mut result, read).is_err());
            assert!(result.created.is_empty());
        }
        let mut result = c4_director::Applied::default();
        confirm_added(&files, 1, "Service.c4z", &mut result, Ok(snap)).unwrap();
        assert_eq!(result.created, [49]);
    }

    #[test]
    fn readback_requires_a_unique_agent_at_the_expected_root() {
        let file = "service.c4z";
        let p = project(SERVICE);
        assert_eq!(added_id(&p, 1, file, &[]), Some(49));
        assert_eq!(added_id(&p, 1, file, &[49]), Some(49));
        assert_eq!(added_id(&p, 1, file, &[51]), None);
        assert_eq!(added_id(&p, 2, file, &[]), None);
        assert_eq!(added_id(&p, 1, "other.c4z", &[]), None);
        let duplicate = format!("{SERVICE}{}", SERVICE.replace("49", "50"));
        let nested = format!("<item><id>2</id><type>2</type><name>Home</name><subitems>{SERVICE}</subitems></item>");
        for items in [SERVICE.replace("<type>9", "<type>7"), duplicate, nested] {
            let p = project(&items);
            assert_eq!(added_id(&p, 1, file, &[49]), None);
            let (rows, conflicts) = entries(&p, &[installed(file)], &[]);
            assert!(rows.is_empty());
            assert!(conflicts[0].contains("Expected one agent at the project root"));
        }
    }
}
