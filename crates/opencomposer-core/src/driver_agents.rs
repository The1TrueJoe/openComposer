//! DriverWorks agent packages share the device file library and installation path.
//! Only files that declare themselves to be agents belong in the project-level picker.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use c4_drivers::LocalDriver;
use c4_ops::{Op, is_agent_file_name};
use c4_project::{ItemKind, Project};
use serde_json::{Value, json};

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

fn entries(p: &Project, files: &[Value], local: &[LocalDriver]) -> (Vec<Value>, Vec<String>) {
    let mut rows = BTreeMap::new();
    let mut conflicts = Vec::new();
    let mut on_controller = HashSet::new();
    let mut add = |file: &str, label: &str, from_library: bool| {
        let title = if label.trim().is_empty() { file } else { label.trim() };
        let id = p.root.and_then(|root| added_id(p, root, file, &[]));
        if id.is_none() && p.devices_running(file).next().is_some() {
            conflicts.push(file.to_string());
            return;
        }
        rows.entry(file.to_ascii_lowercase()).or_insert_with(|| json!({
            "driver": file, "title": title, "from_library": from_library, "id": id
        }));
    };
    for info in files {
        let Some(file) = info["filename"].as_str() else { continue };
        on_controller.insert(file.to_ascii_lowercase());
        if installed_agent(info, file) {
            add(file, info["name"].as_str().unwrap_or_default(), false);
        }
    }
    // Never offer to overwrite a file already in the controller library.
    for d in local {
        if d.has_agent_proxy && is_agent_file_name(&d.filename) && !on_controller.contains(&d.filename.to_ascii_lowercase()) {
            add(&d.filename, &d.name, true);
        }
    }
    (rows.into_values().collect(), conflicts)
}

pub(crate) async fn catalog(app: &Arc<App>, s: &Session, p: &Project) -> AppResult<(Vec<Value>, Vec<String>)> {
    let files = app.broker(s).await?.list_drivers().await.map_err(|e| AppError::Other(e.to_string()))?;
    let app = app.clone();
    let local = crate::scope::blocking(move || {
        crate::library::list(&app).into_iter().filter(|d| d.meta.is_agent).map(|d| d.meta).collect::<Vec<_>>()
    }).await;
    Ok(entries(p, &files, &local))
}

// The same package is never both a driver in a room and an agent. Check the
// bytes behind the cached library row again before putting them on the card.
fn library_install(driver: &str, bytes: Vec<u8>) -> AppResult<Op> {
    if !is_agent_file_name(driver) || !LocalDriver::read(driver, &bytes).is_some_and(|d| d.has_agent_proxy) {
        return Err(AppError::Other(format!("{driver} must be a DriverWorks agent with a single self proxy. Check the driver library.")));
    }
    Ok(Op::InstallDriver { filename: driver.into(), source: "the driver library".into(), bytes })
}

fn check_file(driver: &str, from_library: bool, info: Option<&Value>) -> AppResult<()> {
    if !is_agent_file_name(driver) {
        return Err(AppError::Other(c4_ops::OpError::BadDriverFile(driver.into()).to_string()));
    }
    match (from_library, info) {
        (true, None) => Ok(()),
        (true, Some(_)) => Err(AppError::Other(format!("{driver} is already on the controller. Refresh the agent list before adding it."))),
        (false, Some(v)) if installed_agent(v, driver) => Ok(()),
        (false, Some(_)) => Err(AppError::Other(format!("The controller does not list {driver} as an agent. Check agent_catalog for the exact filename."))),
        (false, None) => Err(AppError::Other(format!("{driver} is missing. Import it into the library or install it first, then refresh agent_catalog."))),
    }
}

/// Compare the controller's file identifier across the approval. Driver version
/// numbers alone do not distinguish same-version development builds.
pub(crate) type AgentFiles = BTreeMap<String, String>;

fn file_id(info: &Value) -> Option<&str> {
    info["md5sum"].as_str().filter(|id| !id.is_empty())
}

fn check_batch(driver: &str, ops: &[Op]) -> AppResult<()> {
    if !is_agent_file_name(driver) {
        return Err(AppError::Other(c4_ops::OpError::BadDriverFile(driver.into()).to_string()));
    }
    for op in ops {
        match op {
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

fn check_approved(driver: &str, expected: &str, info: Option<&Value>) -> AppResult<()> {
    if info.and_then(file_id).is_some_and(|id| id.eq_ignore_ascii_case(expected)) {
        return Ok(());
    }
    Err(AppError::Other(format!("The controller's copy of {driver} does not match the approval. Check the file and refresh the agent list.")))
}

async fn check_absent(broker: &c4_webapi::Broker, file: &str) -> AppResult<()> {
    // Director compares filenames without case, even on a case-sensitive file store.
    let files = broker.list_drivers().await.map_err(|e| AppError::Other(e.to_string()))?;
    let collision = files.iter().find(|v| v["filename"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(file)));
    check_file(file, true, collision)
}

/// Expand library choices before preview so the upload appears on the same approval.
pub(crate) async fn prepare(app: &Arc<App>, s: &Session, ops: &mut Vec<Op>) -> AppResult<AgentFiles> {
    let mut files = AgentFiles::new();
    if !ops.iter().any(|o| matches!(o, Op::AddDriverAgent { .. })) {
        return Ok(files);
    }
    let broker = app.broker(s).await?;
    let mut installs = Vec::new();
    for (at, op) in ops.iter().enumerate() {
        let Op::AddDriverAgent { driver, from_library, .. } = op else { continue };
        check_batch(driver, ops)?;
        let info = broker.driver_info(driver).await.map_err(|e| AppError::Other(e.to_string()))?;
        check_file(driver, *from_library, info.as_ref())?;
        if *from_library {
            check_absent(&broker, driver).await?;
            let (app, file) = (app.clone(), driver.clone());
            let (digest, install) = crate::scope::blocking(move || -> AppResult<_> {
                let (bytes, _) = crate::library::find(&app, &file).filter(|(_, d)| d.meta.filename == file)
                    .ok_or_else(|| AppError::Other(format!("Couldn't find {file} in the library. Refresh the agent list.")))?;
                Ok((format!("{:x}", md5::compute(&bytes)), library_install(&file, bytes)?))
            }).await?;
            files.insert(driver.clone(), digest);
            installs.push((at, install));
        } else {
            let id = info.as_ref().and_then(file_id).ok_or_else(|| AppError::Other(format!(
                "Couldn't verify the controller's file identifier for {driver}. Refresh the agent list."
            )))?;
            files.insert(driver.clone(), id.to_owned());
        }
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
pub(crate) async fn before_apply(app: &Arc<App>, s: &Session, op: &Op, next: Option<&Op>, files: &AgentFiles) -> AppResult<()> {
    let (op, driver, before_upload) = match (op, next) {
        (Op::AddDriverAgent { driver, .. }, _) => (op, driver, false),
        (Op::InstallDriver { filename, .. }, Some(add @ Op::AddDriverAgent { driver, from_library: true, .. })) if driver == filename => (add, driver, true),
        _ => return Ok(()),
    };
    let snap = s.snapshot(true).await?;
    op.predict(&mut snap.project.clone(), &mut Default::default()).map_err(|e| AppError::Other(e.to_string()))?;
    let broker = app.broker(s).await?;
    let info = broker.driver_info(driver).await.map_err(|e| AppError::Other(e.to_string()))?;
    check_file(driver, before_upload, info.as_ref())?;
    if before_upload {
        check_absent(&broker, driver).await?;
    } else {
        let expected = files.get(driver).ok_or_else(|| AppError::Other(format!("Missing file approval for {driver}.")))?;
        check_approved(driver, expected, info.as_ref())?;
    }
    Ok(())
}

fn added_id(p: &Project, root: u32, driver: &str, created: &[u32]) -> Option<u32> {
    let mut matches = p.devices_running(driver);
    let agent = matches.next()?;
    (p.root == Some(root) && agent.kind == ItemKind::Agent && agent.parent == Some(root)
        && matches.next().is_none() && (created.is_empty() || created == [agent.id])).then_some(agent.id)
}

/// Verify the actual item before pointing subsequent changes at a new id.
pub(crate) async fn verify_added(s: &Session, root: u32, driver: &str, created: &[u32]) -> AppResult<u32> {
    let snap = s.snapshot(true).await?;
    added_id(&snap.project, root, driver, created).ok_or_else(|| AppError::Other(format!(
        "Director did not confirm a single project agent for {driver}. Refresh the project and check Agents before trying again."
    )))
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
        let local = ["SERVICE.c4z", "room.c4z", "library.c4z", "control4_agent_timer.c4z"].map(|name| LocalDriver::read(name, &bytes).unwrap());
        let (rows, conflicts) = entries(&project(SERVICE), &[live, room, unnamed], &local);
        assert!(conflicts.is_empty());
        assert_eq!(rows, vec![
            json!({"driver":"library.c4z", "title":"Library service", "from_library":true, "id":null}),
            json!({"driver":"other.c4z", "title":"other.c4z", "from_library":false, "id":null}),
            json!({"driver":"service.c4z", "title":"Controller service", "from_library":false, "id":49}),
        ]);
    }

    #[test]
    fn only_an_agent_with_a_single_proxy_is_installed_from_the_selected_bytes() {
        let bytes = package(AGENT);
        let op = library_install("service.c4z", bytes.clone()).unwrap();
        assert!(matches!(op, Op::InstallDriver { filename, bytes: data, .. } if filename == "service.c4z" && data == bytes));
        for body in [
            "<agent>true</agent>",
            "<agent>true</agent><combo>true</combo><proxies><proxy/></proxies>",
            "<agent>true</agent><combo>true</combo><proxies><proxy>a</proxy><proxy>a</proxy></proxies>",
            "<combo>true</combo><proxies><proxy>service</proxy></proxies>",
            "<agent>true</agent><combo>true</combo><config><proxies><proxy>nested</proxy></proxies></config>",
        ] {
            assert!(library_install("service.c4z", package(body)).is_err(), "{body}");
        }
        assert!(library_install("service.c4z", vec![]).is_err());
    }

    #[test]
    fn uploads_precede_their_own_agent_on_the_approval() {
        let add = |file: &str, from_library| Op::AddDriverAgent {
            driver: file.into(), name: file.into(), project: 0, from_library,
        };
        let mut ops = vec![add("a.c4z", true), add("b.c4z", false), add("c.c4z", true)];
        let upload = |file: &str| library_install(file, package(AGENT)).unwrap();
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
        assert!(check_file(file, true, None).is_ok());
        assert!(check_file(file, true, Some(&info)).is_err());
        assert!(check_file(file, false, None).is_err());
        assert!(check_file(file, false, Some(&info)).is_ok());
        for proxies in [json!(["service"]), json!([{"name":"service"}])] {
            let mut variant = info.clone();
            variant["proxies"] = proxies;
            assert!(check_file(file, false, Some(&variant)).is_ok());
        }
        for (field, value) in [
            ("isAgent", json!(false)), ("isProxy", json!(true)), ("isCombo", json!(false)),
            ("primaryProxy", json!("")), ("proxies", json!([])), ("filename", json!("other.c4z")),
        ] {
            let mut changed = info.clone();
            changed[field] = value;
            assert!(check_file(file, false, Some(&changed)).is_err(), "{field}");
        }
        assert!(check_approved(file, "A1B2", Some(&info)).is_ok());
        assert!(check_approved(file, "ABCD", Some(&info)).is_err());
        assert!(check_approved(file, "A1B2", None).is_err());
    }

    #[test]
    fn same_package_cannot_be_added_to_a_room_or_removed_in_the_batch() {
        let device = Op::AddDevice { room: 2, driver: "SERVICE.c4z".into(), name: "Light".into() };
        assert!(check_batch("service.c4z", std::slice::from_ref(&device)).is_err());
        assert!(check_batch("other.c4z", &[device]).is_ok());
        assert!(check_batch("service.c4z", &[Op::RemoveDriverFile { filename: "Service.c4z".into() }]).is_err());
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
            assert_eq!(entries(&p, &[installed(file)], &[]), (vec![], vec![file.to_string()]));
        }
    }
}
