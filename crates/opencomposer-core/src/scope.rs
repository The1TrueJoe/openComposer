//! One site at a time: a front end that shows a single site (opencomposer-server's
//! `/sites/<id>/`) runs each command inside [`pinned`]. Everything that picks a site then sees
//! that one alone: no site named means it, another site is unknown, and what belongs to the
//! whole server (the site list, the certificate, the MCP settings, the assistant, this
//! computer's files, network and relay) is refused with a sentence that says so.
//!
//! What it is not: a sign-in. The token still decides who may call at all; pinning decides
//! what a call made under one site's address can reach.

use std::future::Future;

use serde_json::Value;

tokio::task_local! {
    static PINNED: String;
}

/// Run `f` with `site` as the only site it can reach.
pub async fn pinned<F: Future>(site: &str, f: F) -> F::Output {
    PINNED.scope(site.to_string(), f).await
}

/// Run blocking work (big files, big parses) off the async runtime, still pinned to the
/// running command's site.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let site = current();
    let run = move || match site {
        Some(s) => PINNED.sync_scope(s, f),
        None => f(),
    };
    tokio::task::spawn_blocking(run).await.unwrap_or_else(|e| std::panic::resume_unwind(e.into_panic()))
}

/// The site the running command is pinned to, if any.
pub fn current() -> Option<String> {
    PINNED.try_with(Clone::clone).ok()
}

/// Commands about the server rather than a site.
const SERVER_COMMANDS: &[&str] = &[
    "import_identity_pem",
    "import_identity_p12",
    "import_identity_files",
    "discover_certs",
    "add_director",
    "remove_director",
    "set_active_director",
    "discover_controllers",
    "finish_setup",
    "update_agent",
    "agent_providers",
    "agent_list",
    "agent_new",
    "agent_configure",
    "agent_send",
    "agent_stop",
    "agent_delete",
    "mcp_grants",
    "mcp_revoke",
    "mcp_auth_pending",
    "mcp_auth_decide",
    "adopt_gary_ca",
    "set_driver_auto_update",
    "set_install_on_quit",
    "set_service_status",
    "set_appearance",
    "set_report_branding",
    "get_logs",
    "bug_report",
];

/// Actions that work on one site. An action in neither list is refused under a pin, so a new
/// one stays closed until it is put in one (the test below checks every action is).
const SITE_ACTIONS: &[&str] = &[
    "director_info",
    "project_overview",
    "project_tree",
    "find_items",
    "get_item",
    "list_connections",
    "get_programming",
    "get_variables",
    "network_status",
    "check_reach",
    "zigbee",
    "zigbee_overview",
    "search_drivers",
    "service_status",
    "registry_driver",
    "list_backups",
    "backup_project",
    "zwave",
    "zwave_control",
    "zwave_bind",
    "diagnostics_ignore",
    "reset_zigbee_counters",
    "compare_projects",
    "director_read",
    "propose_changes",
    "load_backup",
    "undo_change",
    "export_scenes",
    "import_scenes",
    "plan_driver_swap",
    "apply_driver_swap",
    "match_plan",
    "load_plan",
    "clear_project",
    "plan_migration",
    "apply_migration",
    "driver_status",
    "install_driver",
    "update_driver",
    "check_driver_updates",
    "update_drivers",
    "lua_output",
    "keypad_buttons",
    "watch_variables",
    "controller_drivers",
    "download_logs",
    "os_updates",
    "start_os_update",
    "os_update_check",
    "cancel_os_update",
    "os_update_status",
    "log_sources",
    "media_channels",
    "media_scan_settings",
    "log_level",
    "project_report",
    "controller_system",
    "controller_action",
    "controller_net_test",
    "list_controller_files",
    "read_controller_file",
    "change_controller_file",
    "controller_shell",
    "controller_shell_session",
    "mqtt_watch",
    "mqtt_snapshot",
    "mqtt_subscribe",
    "mqtt_publish",
    "takeover_health",
    "trust_broker",
    "doctor",
    "speed_test",
    "speed_test_history",
    "add_driver",
    // The server's driver library: shared driver files, no site's data.
    "library_drivers",
    "browse_drivers",
    "driver_icons",
    "send_command",
    "device_state",
    "driver_tabs",
    "driver_docs",
    "refresh_project",
    "agent_view",
    "agent_catalog",
    "room_navigator",
    "room_wallpaper",
    "room_live_menus",
    "room_touch_screen",
    "list_source_content",
    "source_artwork",
    "play_source_content",
    "room_remote_info",
    "copy_room_navigator",
    "refresh_navigators",
    "favorites",
    "update_favorites",
    "reset_favorites",
    "clear_user_favorites",
    "custom_buttons",
    "wallpapers",
    "wallpaper_image",
    "set_room_wallpaper",
    "add_wallpaper",
    "remove_wallpaper",
    "history",
    "camera",
    "camera_url",
    "camera_snapshot",
    "cameras",
    "camera_live",
    "camera_live_stop",
    "camera_check",
    "camera_login",
    "camera_forget_login",
    "set_keypad_leds",
    "set_light_leds",
    "set_camera",
];

/// Actions about this computer or the whole server: its network, relay, driver library and
/// driver projects, and files it writes.
#[cfg(test)]
const SERVER_ACTIONS: &[&str] = &[
    "discover_sddp",
    "detect_sidecar",
    "relay_status",
    "relay_init",
    "relay_enrol",
    "relay_unenrol",
    "network_scan",
    "network_scan_stop",
    "speed_test_settings",
    "wifi_channels",
    "lan_terminal_open",
    "lan_terminal_input",
    "lan_terminal_resize",
    "lan_terminal_close",
    "lan_logins",
    "forget_lan_login",
    "forget_host_key",
    "import_driver",
    "download_drivers",
    "driver_downloads",
    "doctor_export",
    "download_controller_file",
    // A proposal PDF on the server, and a plan written next to it.
    "plan_from_proposal",
    "export_plan",
    "driver_projects",
    "driver_dev_tools",
    "new_driver_project",
    "add_driver_project",
    "remove_driver_project",
    "build_driver",
    "driver_build_log",
    "push_driver",
    "watch_driver",
    "driver_event_tap",
    "driver_bench",
    "driver_tests",
    "add_driver_test_step",
    "save_driver_tests",
    "run_driver_tests",
    "work_on_registry_driver",
    "prepare_driver_pull_request",
    "open_driver_pull_request",
];

/// Arguments of site actions that name a file on the server, or an address it would dial
/// directly: under a pin they must be left out.
const SERVER_ARGS: &[(&str, &str)] = &[
    ("check_reach", "host"),
    ("export_scenes", "path"),
    ("import_scenes", "path"),
    ("download_logs", "path"),
    ("add_wallpaper", "file"),
];

/// What changing a site's own settings can't touch under a pin: where its controller is and
/// how it is reached are the server's to set.
const SERVER_FIELDS: &[&str] = &["host", "proxy", "address", "mac", "webApiAddr"];

fn whole_server(what: &str) -> String {
    format!("{what} is about the whole server, not this site, so this site's page can't do it")
}

/// Lists of the server's own that a site's page reads as it opens (the assistant's
/// conversations, MCP sign-ins, certificates found on this computer): under a pin they are
/// empty rather than refused, so the page has nothing to show instead of an error.
pub fn empty_answer(cmd: &str) -> Option<Value> {
    matches!(
        cmd,
        "agent_list" | "agent_providers" | "mcp_grants" | "mcp_auth_pending" | "discover_certs"
    )
    .then(|| Value::Array(vec![]))
}

/// Why `cmd` with `args` isn't allowed on `app` when pinned to `site`, or `None` when it is.
pub fn refusal(app: &crate::state::App, site: &str, cmd: &str, args: &Value) -> Option<String> {
    let hosts: Vec<String> = app
        .config
        .read()
        .unwrap()
        .directors
        .iter()
        .filter(|d| d.id == site)
        .flat_map(|d| {
            let host = c4_soap::soap::split_addr(&d.host, 0).0;
            std::iter::once(host).chain(d.controller_host())
        })
        .collect();
    refusal_for(site, &hosts, cmd, args)
}

/// [`refusal`], given the addresses the site's controller has.
fn refusal_for(site: &str, hosts: &[String], cmd: &str, args: &Value) -> Option<String> {
    if SERVER_COMMANDS.contains(&cmd) {
        return Some(whole_server(&format!("“{cmd}”")));
    }
    let own = |key: &str| match args.get(key).and_then(Value::as_str) {
        Some(id) if id != site => Some(format!("this page is for site “{site}” alone, not “{id}”")),
        _ => None,
    };
    match cmd {
        "update_director" => {
            if let Some(why) = own("id") {
                return Some(why);
            }
            SERVER_FIELDS
                .iter()
                .find(|f| args.get(**f).is_some_and(|v| !v.is_null()))
                .map(|f| whole_server(&format!("Changing the site's “{f}”")))
        }
        "connect_director" | "disconnect_director" | "forget_fingerprint" => own("id"),
        // These name the controller by its address.
        "mac_for_host" | "take_over_controller" | "revert_takeover" => {
            let host = args
                .get("host")
                .or_else(|| args.get("params").and_then(|p| p.get("host")))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            (!hosts.iter().any(|h| h.eq_ignore_ascii_case(host)))
                .then(|| format!("“{host}” isn't this site's controller"))
        }
        "action" => {
            let name = args.get("name").and_then(Value::as_str).unwrap_or_default();
            if !SITE_ACTIONS.contains(&name) {
                return Some(whole_server(&format!("“{name}”")));
            }
            let a = args.get("args").unwrap_or(&Value::Null);
            if let Some((_, key)) = SERVER_ARGS
                .iter()
                .find(|(n, k)| *n == name && a.get(*k).is_some_and(|v| !v.is_null() && v != ""))
            {
                return Some(whole_server(&format!("“{key}” on {name}")));
            }
            names_a_server_file(a).then(|| whole_server("A file on the server"))
        }
        _ => None,
    }
}

/// What a pinned page is shown of the settings: its own site, without its proxy's password,
/// and none of the server's secrets or folders.
pub fn config_for(mut c: crate::config::Config, site: &str) -> crate::config::Config {
    c.directors.retain(|d| d.id == site);
    for d in &mut c.directors {
        d.proxy = d.proxy.as_deref().map(without_password);
    }
    c.active_director = c.directors.first().map(|d| d.id.clone());
    c.mcp.token = String::new();
    c.mcp.grants.clear();
    c.driver_projects.clear();
    c
}

/// `socks5://user:secret@host:port` → `socks5://user@host:port`.
fn without_password(proxy: &str) -> String {
    match proxy.rsplit_once('@') {
        Some((login, at)) => match login.split_once("://") {
            Some((scheme, cred)) => {
                let user = cred.split_once(':').map_or(cred, |(u, _)| u);
                format!("{scheme}://{user}@{at}")
            }
            None => at.to_string(),
        },
        None => proxy.to_string(),
    }
}

/// A `path:` source (a driver or scene file read from the server's disk), anywhere in the
/// arguments.
fn names_a_server_file(v: &Value) -> bool {
    match v {
        Value::String(s) => s.starts_with("path:"),
        Value::Array(a) => a.iter().any(names_a_server_file),
        Value::Object(o) => o.values().any(names_a_server_file),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn pins_and_unpins() {
        assert_eq!(current(), None);
        pinned("a", async { assert_eq!(current().as_deref(), Some("a")) }).await;
        assert_eq!(current(), None);
    }

    #[test]
    fn every_action_is_a_site_or_a_server_one() {
        // A Windows checkout has CRLF line ends.
        let src = include_str!("commands.rs").replace("\r\n", "\n");
        let body = src.split("async fn run_action").nth(1).unwrap();
        let body = &body[..body.find("\n}\n").unwrap()];
        let names: Vec<&str> = body
            .lines()
            .filter_map(|l| l.trim().strip_prefix('"')?.split('"').next())
            .filter(|n| {
                !n.is_empty()
                    && n.chars()
                        .all(|c| c.is_ascii_lowercase() || c == '_' || c.is_ascii_digit())
            })
            .collect();
        assert!(names.len() > 100, "found {} actions", names.len());
        for n in names {
            let site = SITE_ACTIONS.contains(&n);
            let server = SERVER_ACTIONS.contains(&n);
            assert!(
                site != server,
                "{n}: put it in exactly one of SITE_ACTIONS and SERVER_ACTIONS"
            );
        }
    }

    fn refusal(site: &str, cmd: &str, args: &Value) -> Option<String> {
        refusal_for(site, &["10.0.0.5".to_string()], cmd, args)
    }

    #[test]
    fn refuses_what_belongs_to_the_server() {
        assert!(refusal("a", "add_director", &json!({})).is_some());
        assert!(refusal("a", "agent_send", &json!({})).is_some());
        assert!(refusal("a", "approvals", &json!({})).is_none());
        assert_eq!(empty_answer("agent_list"), Some(json!([])));
        assert_eq!(empty_answer("approvals"), None);
        assert!(refusal("a", "action", &json!({ "name": "project_overview" })).is_none());
        assert!(refusal("a", "action", &json!({ "name": "network_scan" })).is_some());
        assert!(refusal("a", "action", &json!({ "name": "no_such_action" })).is_some());
        assert!(
            refusal(
                "a",
                "action",
                &json!({ "name": "check_reach", "args": { "host": "10.0.0.1" } })
            )
            .is_some()
        );
        assert!(refusal("a", "action", &json!({ "name": "check_reach", "args": {} })).is_none());
        let from_disk = json!({ "name": "install_driver", "args": { "filename": "x.c4z", "from": "path:/etc/x" } });
        assert!(refusal("a", "action", &from_disk).is_some());
        let online =
            json!({ "name": "install_driver", "args": { "filename": "x.c4z", "from": "online" } });
        assert!(refusal("a", "action", &online).is_none());
    }

    #[test]
    fn shows_a_pinned_page_its_own_site_alone() {
        let mut c = crate::config::Config::default();
        let site = |id: &str, proxy: Option<&str>| {
            let mut s: c4_site::Site = serde_json::from_value(json!({
                "id": id, "name": id, "host": "10.0.0.5", "fingerprint": null, "mode": "read_only"
            }))
            .unwrap();
            s.proxy = proxy.map(str::to_string);
            s
        };
        c.directors = vec![
            site("a", None),
            site("b", Some("socks5://u:secret@proxy.example:1080")),
        ];
        c.mcp.token = "server-token".into();
        let shown = config_for(c, "b");
        assert_eq!(shown.directors.len(), 1);
        assert_eq!(
            shown.directors[0].proxy.as_deref(),
            Some("socks5://u@proxy.example:1080")
        );
        assert_eq!(shown.active_director.as_deref(), Some("b"));
        assert!(shown.mcp.token.is_empty());
        assert_eq!(
            without_password("socks5://proxy.example:1080"),
            "socks5://proxy.example:1080"
        );
    }

    #[test]
    fn a_site_changes_only_its_own_settings() {
        assert!(
            refusal(
                "a",
                "update_director",
                &json!({ "id": "a", "name": "Home" })
            )
            .is_none()
        );
        assert!(
            refusal(
                "a",
                "update_director",
                &json!({ "id": "b", "name": "Home" })
            )
            .is_some()
        );
        assert!(
            refusal(
                "a",
                "update_director",
                &json!({ "id": "a", "proxy": "socks5://x:1" })
            )
            .is_some()
        );
        assert!(refusal("a", "connect_director", &json!({ "id": "b" })).is_some());
        assert!(refusal("a", "connect_director", &json!({ "id": "a" })).is_none());
        assert!(refusal("a", "mac_for_host", &json!({ "host": "10.0.0.5" })).is_none());
        assert!(refusal("a", "mac_for_host", &json!({ "host": "10.0.0.9" })).is_some());
        assert!(
            refusal(
                "a",
                "take_over_controller",
                &json!({ "params": { "host": "10.0.0.9" }, "confirm": true })
            )
            .is_some()
        );
    }
}
