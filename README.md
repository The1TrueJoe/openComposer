<div align="center">

<img src="app/icons/icon.svg" alt="" width="112" height="112">

# openComposer

**Everything Composer Pro does with a Control4 project, and more.**<br>
On Mac, Windows and Linux. Nothing reaches the controller until you approve it.

<br>

[![Latest release](https://img.shields.io/github/v/release/The1TrueJoe/openComposer?label=release&color=2563eb)](https://github.com/The1TrueJoe/openComposer/releases/latest)
[![Platforms](https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-555)](https://github.com/The1TrueJoe/openComposer/releases/latest)
[![License: PolyForm Noncommercial](https://img.shields.io/badge/license-PolyForm%20Noncommercial-8b5cf6)](LICENSE)
[![CI](https://github.com/The1TrueJoe/openComposer/actions/workflows/ci.yml/badge.svg)](https://github.com/The1TrueJoe/openComposer/actions/workflows/ci.yml)

**[Download](https://github.com/The1TrueJoe/openComposer/releases/latest)** &nbsp;·&nbsp;
**[Website](https://telaak.dev/openComposer/)** &nbsp;·&nbsp;
**[Server docs](https://telaak.dev/openComposer/docs/server/)** &nbsp;·&nbsp;
**[Changelog](CHANGELOG.md)**

<br>

<picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/design-dark.webp"><img alt="openComposer showing a project's rooms and devices, with a TV's driver properties open" src="site/public/screens/design-light.webp"></picture>

</div>

<br>

<table>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/approvals-dark.webp"><img alt="The approvals drawer with a diff of pending changes" src="site/public/screens/approvals-light.webp"></picture><p align="center"><b>Approve every change</b></p></td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/backups-compare-dark.webp"><img alt="A saved backup compared with the live project" src="site/public/screens/backups-compare-light.webp"></picture><p align="center"><b>Compare a backup with live</b></p></td>
  </tr>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/system-doctor-dark.webp"><img alt="Doctor: health checks with pass, warning and problem results" src="site/public/screens/system-doctor-light.webp"></picture><p align="center"><b>Doctor</b></p></td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/touch-screen-dark.webp"><img alt="A room's touch screen, worked by tapping it" src="site/public/screens/touch-screen-light.webp"></picture><p align="center"><b>A room's touch screen</b></p></td>
  </tr>
  <tr>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/drivers-bench-dark.webp"><img alt="The driver test bench with events and Lua output" src="site/public/screens/drivers-bench-light.webp"></picture><p align="center"><b>Driver test bench</b></p></td>
    <td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="site/public/screens/proposal-plan-dark.webp"><img alt="A proposal PDF read into rooms and devices with matched drivers" src="site/public/screens/proposal-plan-light.webp"></picture><p align="center"><b>Plan from a proposal PDF</b></p></td>
  </tr>
</table>

## What's in it

- **All of Composer Pro, on any computer.** Rooms, drivers, connections, programming, agents, navigators, Zigbee, Z-Wave, reports and backups, on Mac, Windows and Linux.
- **You approve every change.** Yours, the built-in agent's or any MCP client's, each shown as a readable diff with an undo.
- **Compare any backup with the live project,** counted by type, device and room.
- **Doctor** checks the whole controller in one click and charts each driver's memory over time.
- **A full driver toolchain.** Build, install, test and bench your own drivers, and update the rest in bulk on one approval.
- **Several controllers** in one app, each read only or approve each write.
- **Cameras, touch screens and network tools:** a live view of every camera, a room's touch screen on your desk, a network scan, a speed test, Wi-Fi against Zigbee channels, and SSH or telnet to the LAN.
- **Plan a project from a proposal PDF,** with a driver matched to each item.

More on the [website](https://telaak.dev/openComposer/).

## Getting started

1. **[Download](https://github.com/The1TrueJoe/openComposer/releases/latest)** the installer for macOS, Windows or Linux (x86_64 and ARM64).
2. **Open it.** A short first-run setup finds controllers on your network and uses the certificate Composer already keeps on this computer, if there is one.
3. **Back up.** The setup takes a first backup before you change anything.
4. **Run Doctor** under System to see how the controller is doing.
5. **Make a change,** or ask the agent to, and approve it.

The installers aren't signed. On a Mac, right-click the app and choose Open the first time; on Windows, choose More info, then Run anyway. On Linux, a Secret Service keyring (GNOME Keyring or KWallet) has to be running. Builds of every commit to `main` are on the [dev release](https://github.com/The1TrueJoe/openComposer/releases/tag/dev).

## Clean-room, with a clear license

Everything openComposer knows about controllers was learned clean-room, from what controllers send and store. It ships no Control4 software, certificates, keys or drivers.

It's free for homeowners under the [PolyForm Noncommercial License 1.0.0](LICENSE). I want it to help people look after their own systems, not become something a big company builds a business on. **Small dealers and independent integrators** are welcome to use it too: email me at [joseph@telaak.dev](mailto:joseph@telaak.dev) and tell me a little about what you do. The answer will almost certainly be yes, free of charge. **Larger dealers and companies,** please get in touch before using it commercially.

Contributions are welcome and accepted under the same license, and contributors agree that I may also offer them under a commercial license. These terms cover every version of openComposer back to the first commit. Copyright © 2024–2026 Joseph Telaak.

<details>
<summary><b>Building from source</b></summary>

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

Read [CLAUDE.md](CLAUDE.md) for how the code fits together and the rules it follows. Please [open an issue](https://github.com/The1TrueJoe/openComposer/issues/new/choose) first for anything big. [CONTRIBUTING.md](CONTRIBUTING.md) says how to add an action.

</details>

---

<sub>**Not affiliated with or endorsed by Control4 or Snap One.** "Control4" and "Composer" are their trademarks, used here only to describe what this software works with. openComposer ships no Control4 software, certificates, keys or drivers. You supply your own, for controllers you own or are authorised to manage.</sub>
