//! openComposer's backend, with no window and no MCP transport: the connected sessions and
//! their state, the actions every front end calls, approvals, the views the UI and the tools
//! read, backups, certificates, the in-app agent, takeover, reports and the rest. The desktop
//! app, the MCP server and the container server are front ends over this.

pub mod actions;
pub mod agent;
pub mod agent_views;
mod driver_agents;
pub mod approvals;
pub mod backups;
pub mod bridge;
pub mod bugreport;
pub mod camera_live;
pub mod crash;
pub mod cameras;
pub mod certs;
pub mod commands;
pub mod config;
pub mod copy_settings;
pub mod doctor;
pub mod driver_dev;
pub mod driver_library;
pub mod driver_updates;
pub mod event_feed;
pub mod events;
pub mod fmp4;
pub mod files;
pub mod handover;
pub mod keypad_leds;
pub mod lan_terminal;
pub mod media_grid;
pub mod library;
pub mod lighting_defaults;
pub mod light_leds;
pub mod routines;
pub mod mcp_status;
mod maintenance;
pub mod migration;
pub mod mqtt;
pub mod netscan;
pub mod navigators;
pub mod os_update;
pub mod proc;
pub mod project_settings;
pub mod proposal;
pub mod relay;
pub mod remotes;
pub mod rename;
pub mod shell;
pub mod sources;
pub mod speedtest;
pub mod reports;
pub mod registry;
pub mod run_programming;
pub mod scene_fill;
pub mod scope;
pub mod service_status;
pub mod state;
mod driver_memory;
pub mod system;
pub mod takeover;
pub mod telnet;
pub mod terminal;
pub mod touch_screen;
pub mod views;
pub mod webui;
pub mod wifi;
pub mod zigbee_status;

use tracing_subscriber::prelude::*;

/// How openComposer identifies itself to a controller's HTTP services (the web API broker and
/// driver web tabs): the honest product name and version. It deliberately does not impersonate
/// Composer.
pub const USER_AGENT: &str = concat!("openComposer/", env!("CARGO_PKG_VERSION"));

/// Send logs to stderr (for a terminal launch) and to a rolling daily file under the data
/// dir, so a packaged build still keeps a log the UI can hand back for support. Returns the
/// writer guard, which must stay alive for the file to keep flushing.
pub fn init_logging(paths: &config::Paths) -> tracing_appender::non_blocking::WorkerGuard {
    let filter = tracing_subscriber::EnvFilter::try_from_env("OPENCOMPOSER_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let (file_writer, guard) =
        tracing_appender::non_blocking(tracing_appender::rolling::daily(paths.logs(), "openComposer.log"));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(file_writer))
        .init();
    // Panics into the log too: the Windows app has no console for stderr.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        tracing::error!(thread = thread.name().unwrap_or("unnamed"), "panic: {info}");
        default_hook(info);
    }));
    // And into a crash record the next launch offers to report.
    crash::install(paths);
    guard
}
