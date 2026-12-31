<div align="center">

<img src="app/icons/icon.svg" alt="" width="96" height="96">

# openComposer

**Your Control4 project, on every computer.**

openComposer does what Composer Pro does with a project, and keeps going.<br>It runs on Mac, Windows and Linux, and nothing reaches the controller until you approve it.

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

<picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/design-dark.webp"><img alt="openComposer showing a project's rooms and devices, with a TV's driver properties open" src="site/public/screens/design-light.webp"></picture>

</div>

## Why I built it

Looking after my own Control4 system meant waiting on a dealer for small changes or working blind, and Composer only runs on Windows. I wanted an app that works on whatever computer I'm sitting at, shows me exactly what will change before it changes, and tells me when something on the controller is going wrong. openComposer talks straight to your controller on your network. There's no account and no cloud.

## Everything Composer Pro does, and more

Rooms, devices, drivers, properties and driver actions. Connections, with a wiring chart of the whole house. Programming with events, conditionals, variables, timers, macros and keypad buttons. Advanced Lighting, Media Sessions and Scenes, Communication, Custom Buttons, Access and Identity. Navigators, remotes, Zigbee and Z-Wave, reports with your logo, backups and moving a project to a new controller. It's all there, on Mac, Windows and Linux.

Then the parts Composer never had: a health check for the controller, driver memory over time, a driver test bench, network tools, a room's touch screen on your desk, a command palette, and an assistant that knows your project.

## You approve every change

Edit a binding, load a backup, or let an assistant write some programming: it all lands in one queue as a readable diff, and nothing reaches the controller until you approve it. Every change has an undo, and the Activity page shows who asked for what.

The built-in agent works with Claude Code or Codex, and any MCP client can connect. They use the same tools you do and their changes wait in the same queue.

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/approvals-dark.webp"><img alt="The approvals drawer with a diff of pending changes" src="site/public/screens/approvals-light.webp"></picture></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/agent-dark.webp"><img alt="The agent chat answering a question about the project" src="site/public/screens/agent-light.webp"></picture></td>
  </tr>
</table>

## Compare any backup with the live project

Pick a backup and click Compare with live. You get what was added, removed and changed, counted by type, device and room, with search and a filter. Compare any two projects the same way, live or saved.

<picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/backups-compare-dark.webp"><img alt="Backups: a saved backup compared with the live project" src="site/public/screens/backups-compare-light.webp"></picture>

## Doctor and driver memory

Doctor runs every health check in one click: whether the controller answers, its OS, certificate expiry, clock drift, storage and memory, driver updates, offline devices, Zigbee nodes, how old your last backup is. Each result is pass, warning or problem in plain words, with a button to the page that fixes it.

Driver memory reads the controller's logs and charts each driver's daily low for up to 14 days, by category or by room, and flags steady growth.

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/system-doctor-dark.webp"><img alt="Doctor: health checks with pass, warning and problem results" src="site/public/screens/system-doctor-light.webp"></picture></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/doctor-memory-dark.webp"><img alt="Driver memory by category, as a stacked chart over 14 days" src="site/public/screens/doctor-memory-light.webp"></picture></td>
  </tr>
</table>

## Build, test and bench drivers

Start a driver from Finite Labs' template, build it into a .c4z, and install it on the controller, or move the devices already on it to the new build and reload them. The test bench sends any of the driver's commands and shows its events, variables and Lua output as they arrive. Save tests next to the driver and run them all with one click. When a fix is ready for an [Open C4 Drivers](https://github.com/openc4drivers) driver, commit it on a branch and the app opens the pull request for you to send.

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/drivers-bench-dark.webp"><img alt="The driver test bench with a device's events and Lua output" src="site/public/screens/drivers-bench-light.webp"></picture></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/drivers-library-dark.webp"><img alt="The driver library browsing Control4's database and the Open C4 Drivers registry" src="site/public/screens/drivers-library-light.webp"></picture></td>
  </tr>
</table>

## Update drivers in bulk

The driver library browses Control4's database and the Open C4 Drivers registry by maker, category and model, and downloads one driver, a few or a whole search into your library. When drivers on the controller have newer versions, Update all shows the whole batch first and goes on one approval, with a restore point taken before it starts.

<picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/driver-updates-dark.webp"><img alt="Driver updates: every driver with a newer version, with Update all" src="site/public/screens/driver-updates-light.webp"></picture>

## Several controllers

Keep every controller you look after in one app, each with its own access: approve each write, or read only. Switch between them from the top bar or the command palette. A controller at a second house can be reached through a SOCKS5 proxy, such as an SSH tunnel.

## Cameras, touch screens and the network

Camera settings and stream URLs, with a test, as Composer has them. Open any room's touch screen on your computer and tap through its Watch, Listen, Lights and Comfort menus, in practice or live, and set the navigators' wallpapers, favorites, menu order and Custom Buttons. The Network page lists IP devices and bindings, scans your network for everything on it, runs a speed test from your computer to the controller, shows nearby Wi-Fi against the controller's Zigbee channels, and opens SSH or telnet to any device on the LAN. On a controller you've taken over, there's a root terminal and a file browser too.

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/network-wifi-dark.webp"><img alt="Nearby Wi-Fi networks against the controller's Zigbee channels" src="site/public/screens/network-wifi-light.webp"></picture></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/network-speed-dark.webp"><img alt="A speed test from this computer to the controller" src="site/public/screens/network-speed-light.webp"></picture></td>
  </tr>
</table>

## Plan a project from a proposal PDF

Open a proposal or quote PDF and openComposer reads it into a draft: rooms, equipment with maker, model and count, a driver matched to each item with a confidence, and suggested connections. Check it, fix what it got wrong, and load it into the project through approvals. No AI is needed for this.

<picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/proposal-plan-dark.webp"><img alt="A proposal PDF read into rooms and devices, each with a matched driver" src="site/public/screens/proposal-plan-light.webp"></picture>

## And the everyday things

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/programming-dark.webp"><img alt="Programming: events on the left, the code under the selected event on the right" src="site/public/screens/programming-light.webp"></picture></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/connections-graph-dark.webp"><img alt="The Connections graph: a receiver wired to its sources and displays" src="site/public/screens/connections-graph-light.webp"></picture></td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/remote-dark.webp"><img alt="A room's SR-260 remote with the Watch list on its screen" src="site/public/screens/remote-light.webp"></picture></td>
    <td width="50%"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/system-dark.webp"><img alt="The System page with memory, load, storage and the busiest processes" src="site/public/screens/system-light.webp"></picture></td>
  </tr>
</table>

<sub>Screenshots use built-in example data, not a real house.</sub>

## Getting started

1. **Download** the installer from the [latest release](https://github.com/The1TrueJoe/openComposer/releases/latest): macOS `.dmg` (Apple silicon and Intel), Windows installer, or Linux `.AppImage`, `.deb` or `.rpm` for x86_64 and ARM64.
2. **Connect.** openComposer finds controllers on your network. Pick yours and give it a client certificate the controller trusts; the wizard walks you through it.
3. **Back up** the project from the Backups page before you change anything.
4. **Run Doctor** under System to see how the controller is doing.
5. **Make a change**, or ask the agent to, and approve it.

openComposer updates itself (Settings › Updates). Builds of every commit to `main` are on the [dev release](https://github.com/The1TrueJoe/openComposer/releases/tag/dev).

<details>
<summary>Platform notes</summary>

- **macOS:** the app isn't notarized yet. The first time, right-click it in Applications and choose Open.
- **Windows:** the installer isn't code-signed yet, so SmartScreen may warn. Choose More info, then Run anyway.
- **Linux:** the certificate's key lives in the desktop's Secret Service keyring (GNOME Keyring or KWallet), so one has to be running and unlocked.

</details>

## Clean-room code

Everything openComposer knows about controllers was learned clean-room, from what controllers send and store. It ships no Control4 software, certificates, keys or drivers, and it doesn't bundle the driver SDK. You supply your own, for controllers you own or are allowed to manage.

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
