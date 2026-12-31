<div align="center">

<img src="app/icons/icon.svg" alt="" width="96" height="96">

# openComposer

**Your Control4 project, on every computer.**

Browse and program the project, watch the controller's health, back it up,<br>and let AI assistants help. Nothing changes until you approve it.

[![Latest release](https://img.shields.io/github/v/release/The1TrueJoe/openComposer?label=release&color=2563eb)](https://github.com/The1TrueJoe/openComposer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/The1TrueJoe/openComposer/total?color=0ca678)](https://github.com/The1TrueJoe/openComposer/releases)
[![CI](https://github.com/The1TrueJoe/openComposer/actions/workflows/ci.yml/badge.svg)](https://github.com/The1TrueJoe/openComposer/actions/workflows/ci.yml)
[![Platforms](https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-555)](https://github.com/The1TrueJoe/openComposer/releases/latest)
[![License: PolyForm Noncommercial](https://img.shields.io/badge/license-PolyForm%20Noncommercial-8b5cf6)](LICENSE)

[**Website**](https://telaak.dev/openComposer/) ·
[**Download**](https://github.com/The1TrueJoe/openComposer/releases/latest) ·
[**Changelog**](CHANGELOG.md) ·
[**Report a bug**](https://github.com/The1TrueJoe/openComposer/issues/new/choose)

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/design-dark.png">
  <img alt="openComposer showing a project's rooms and devices, with a TV's driver properties open" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/design-light.png">
</picture>

</div>

## Why

Looking after your own Control4 system usually means waiting on a dealer for small changes, or working blind. openComposer is an independent desktop app that talks straight to your controller on your network, shows you everything in the project, and lets you change it safely. Every change is shown as a plain-language diff and applied only after you approve it, whether it came from you, an MCP client or the built-in agent.

## Features

- **Approve every change.** Each change is a readable diff with an undo history. Nothing reaches the controller until you say so.
- **The whole project.** Rooms, devices, drivers, properties, driver actions and connections, with search everywhere.
- **Programming.** Events, conditionals with AND/OR, variables, timers, macros and keypad buttons. Move code around and switch lines off while you test.
- **Agents.** Advanced Lighting, Media Sessions and Scenes, Communication, Custom Buttons, Access and Identity, with the settings Composer has for each.
- **Reports.** Connections with a wiring chart of the whole house, programming, lighting with keycap engraving, and the system, ready to print or save as PDF with your logo on top.
- **Virtual remotes.** Control any room from an SR-250, SR-260, Halo or Neeo Remote drawn on screen, and change the room's own remotes.
- **Network, Zigbee and Z-Wave.** IP devices and bindings, devices found on the network, the Zigbee mesh and Z-Wave nodes.
- **Controller health.** Memory, CPU and storage live, every process and service, and the controller's logs as they're written.
- **AI assistants.** Claude Code, Codex and other MCP clients read the project and propose changes. There's an agent chat built in too.
- **Automation server.** Run it in a container with no window, so agents and a ticketing system can work on client controllers over MCP.
- **Open C4 Drivers.** Driver search covers the [Open C4 Drivers](https://github.com/openc4drivers) registry next to Control4's own database, and a community driver goes into your project with one approval.
- **Backups and controller moves.** Full backups to your computer, and moving a project onto a new controller with the whole plan shown first.
- **Your own relay.** Enrolled controllers dial out to a relay you run, so the server reaches them with no port forward.
- **Make it yours.** Light or dark, an accent colour, density, text size and connection colours.
- **Local only.** No account, no cloud, no telemetry. Updates come from GitHub releases.

### X4 routine settings

In System Design, select a routine under Routines and open Properties. Expand a setting, edit it and choose Apply. Filter long device lists by name or ID. Reset edits discards an unsaved change. Apply one setting at a time and review the refreshed options when changing modes.

MCP clients read `get_item` with the routine device ID. For an entry in `routine`, call `set_routine_field` with the device `id`, the entry ID as `field`, its exact current `value` as `expected`, and the new `value` as a string. Lists require the complete comma-separated selection of choice values. Times use four digits in 24-hour HHMM format. Whole numbers follow the advertised bounds and step. Normal text fields accept one line up to 1,024 characters.

Both paths use Director's visible setting definitions and the normal approval policy. They recheck the setting before dispatch and read back the saved value. If confirmation times out, reload before retrying. Hidden fields, unsupported controls and test buttons are excluded. Editing settings can change future automation behavior. Device commands have no automatic undo. Record the original value before applying a change.

## Screenshots

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/approvals-dark.png"><img alt="Approvals: a diff of pending changes" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/approvals-light.png"></picture><p align="center"><b>Approvals</b></p></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/programming-dark.png"><img alt="Programming: events and the code under them" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/programming-light.png"></picture><p align="center"><b>Programming</b></p></td>
  </tr>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/remote-dark.png"><img alt="A room's SR-260 remote, with the Watch list on its screen" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/remote-light.png"></picture><p align="center"><b>Room remotes</b></p></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/connections-graph-dark.png"><img alt="The Connections graph: a receiver wired to its sources and displays" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/connections-graph-light.png"></picture><p align="center"><b>Connections graph</b></p></td>
  </tr>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/system-dark.png"><img alt="The System page: memory, load, storage and processes" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/system-light.png"></picture><p align="center"><b>Controller health</b></p></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/agent-dark.png"><img alt="The agent chat answering a question about the project" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/agent-light.png"></picture><p align="center"><b>Agent</b></p></td>
  </tr>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/network-dark.png"><img alt="The Network page listing IP devices" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/network-light.png"></picture><p align="center"><b>Network</b></p></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="https://github.com/The1TrueJoe/openComposer/releases/latest/download/connect-dark.png"><img alt="The connect screen listing controllers on the network" src="https://github.com/The1TrueJoe/openComposer/releases/latest/download/connect-light.png"></picture><p align="center"><b>Connect</b></p></td>
  </tr>
</table>

<sub>Screenshots use built-in example data, not a real house. They're taken automatically for every release.</sub>

## Get started

1. **Download** the installer for your computer from the [latest release](https://github.com/The1TrueJoe/openComposer/releases/latest): macOS `.dmg` (Apple silicon and Intel), Windows installer, or Linux `.AppImage` / `.deb` / `.rpm` for x86_64 and ARM64.
2. **Connect.** openComposer finds controllers on your network. Pick yours and give it a client certificate the controller trusts; the wizard walks you through it.
3. **Back up** the project before you change anything.
4. **Explore.** Browse, program, watch the controller, or ask the agent.

openComposer updates itself (Settings → Updates). Builds of every commit to `main` are on the [dev release](https://github.com/The1TrueJoe/openComposer/releases/tag/dev).

<details>
<summary>Platform notes</summary>

- **macOS:** the app isn't notarized yet. The first time, right-click it in Applications and choose Open.
- **Windows:** the installer isn't code-signed yet, so SmartScreen may warn. Choose More info, then Run anyway.
- **Linux:** the certificate's key lives in the desktop's Secret Service keyring (GNOME Keyring or KWallet), so one has to be running and unlocked.

</details>

## Use it from an AI assistant

openComposer runs an MCP server while it's open. Settings → MCP server shows its address and the clients you've allowed, like Claude Code or Codex. Assistants get the same tools the UI uses: read the project, devices, programming, logs and the controller's health, and propose changes. Proposals land in the approvals drawer like any other change, and every call shows up on the Activity page.

## Run it as a server

`ghcr.io/the1truejoe/opencomposer-server` is openComposer with no window: the MCP server and a list of controllers from a sites file, for agents, ticketing systems and other automation. See the [setup guide](https://telaak.dev/openComposer/docs/server/) and [`server/`](server/).

## Building from source

Needs Rust (stable) and Node 22. On Linux, also the WebKitGTK development packages; on Debian/Ubuntu:

```bash
sudo apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libssl-dev
```

Windows 10/11 needs the MSVC build tools (Visual Studio "Desktop development with C++") and the WebView2 runtime, which current Windows already has.

```bash
npm ci --prefix ui
npx @tauri-apps/cli@2.12.3 dev --config app/tauri.conf.json
```

`npm --prefix ui run dev` alone runs the UI in a browser on built-in example data, with no controller needed.

| Path | What's there |
|---|---|
| `app/` | The Tauri app: the window and its commands, desktop updates |
| `crates/opencomposer-core/` | The backend: state, approvals, the tools, the agent, reports |
| `crates/opencomposer-mcp/` | The MCP server and its browser sign-in |
| `crates/opencomposer-server/` | The container server: no window, sites from a file |
| `crates/c4-director/` | The Director client: the session, live events, discovery, finding Composer's remote-support relay |
| `crates/c4-ops/` | Changes to a project, built-in agents, programming, diffs and undo |
| `crates/c4-project/` | The project model, `.c4p` backups and driver definitions |
| `crates/c4-migrate/` | Planning a move to another controller |
| `crates/c4-proposal/` | Reading a proposal PDF into a draft plan: rooms, equipment, driver matches, suggested connections |
| `crates/c4-dialect/` | Director versions and what differs between them |
| `crates/c4-relay/` | openComposer's own relay: server config and controller scripts |
| `crates/c4-drivers/` | Finding drivers: Control4's database, the Open C4 Drivers registry, driver docs |
| `crates/c4-updates/` | Controller OS updates and driver updates on the controller |
| `crates/c4-takeover/` | Taking ownership of your own controller, and root SSH for backups |
| `crates/c4-sysman/` | The controller's system manager: log levels, health, services |
| `crates/c4-webapi/` | The controller's web API: driver files, log snapshots, wallpapers |
| `crates/c4-zigbee/` | Reading Zigbee meshes, with the network keys taken out |
| `crates/c4-mgmt-package/` | Reading driver packages |
| `ui/` | The React interface |
| `site/` | The website (Astro) |

## Contributing

Bug reports, ideas and pull requests are welcome. Please [open an issue](https://github.com/The1TrueJoe/openComposer/issues/new/choose) first for anything big. Read [CLAUDE.md](CLAUDE.md) for how the code fits together and the rules it follows: writes go through approvals, and everything is learned clean-room from what controllers send and store.

## License

openComposer is free for homeowners. Use it on your own system, change it, and share it with other DIYers.

It's meant to help homeowners look after their own systems. I want it to stay that way, not become something a big company builds a business on.

Because it's licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE), commercial use needs my permission. That's mostly there for the edge cases: I don't want a large dealer or company turning it into a paid product or service without asking.

**Small dealers and independent integrators:** you're welcome to use it. Just email me at [joseph@telaak.dev](mailto:joseph@telaak.dev) and tell me a little about what you do. The answer will almost certainly be yes, free of charge. I'd just like to know who's using it.

**Larger dealers and companies:** please get in touch before using it commercially.

Contributions are accepted under the same license, and contributors agree that I may also offer them under a commercial license. These terms cover every version of openComposer back to the first commit.

Copyright © 2024–2026 Joseph Telaak.

---

<sub>**Not affiliated with or endorsed by Control4 or Snap One.** "Control4" and "Composer" are their trademarks, used here only to describe what this software works with. openComposer ships no Control4 software, certificates, keys or drivers. You supply your own, for controllers you own or are authorised to manage.</sub>
