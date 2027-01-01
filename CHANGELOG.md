# Changelog

What changed in each openComposer release. Every release gets a section here before it is tagged: the section becomes the release's notes on GitHub, the update window shows it before you update, and the "What's new" window shows it after. Write for the person using the app, one change per line, and keep the lines unwrapped.

`## Unreleased` collects changes on `main` since the last release; dev builds show it. When releasing, rename it to `## X.Y.Z — YYYY-MM-DD` and start a new empty `## Unreleased` above it.

## Unreleased

### Agents
- In Design, right-click the project and choose **Add agent** for built-in agents and DriverWorks `.c4z` packages. Import a package in Drivers first or use one already on the controller. MCP clients can use `agent_catalog` and `propose_changes` with `add_driver_agent`.

### Speed
- Pages, menus, popovers, dialogs, the command palette, the approvals drawer and toasts move on one shared, quick rhythm: things ease in as they appear and leave faster. With reduced motion on, they only fade.
- Buttons answer a press at once, and numbers in tables line up.
- Going back to a page keeps where you'd scrolled to, Design reopens on the item you had selected for each controller, and the app window reopens at its last size and place.
- The project tree takes Home, End, Page Up and Page Down; Right steps into an open room and Left goes up to its parent. Right-click menus work from the keyboard: arrows move, Enter picks, Esc or Tab closes.
- Pointing at or tabbing to a page's tab starts loading it, so it opens without a wait.
- Connection graphs and report figures lay themselves out in the background, so the window keeps responding while a big one is drawn, and the app downloads the layout engine only when a graph is first shown.
- A project with thousands of rooms and devices scrolls its tree smoothly: only the rows in view are drawn.
- Panes that are still reading show the outline of what's coming, and only if the answer takes longer than a moment.
- Saving a backup, listing backups and drivers, and reading a big project no longer hold up everything else openComposer is doing at that moment.
- In a web browser against opencomposer-server, a page asks for everything it needs in one request and each answer shows as soon as it is ready. Everything the server sends is compressed, and a reload doesn't download the app again.
- Everything that shows live state now updates the moment it changes instead of checking every few seconds: device control panels, remotes, a room's touch screen, a driver's Lua output, the test bench, a driver build's output, the MQTT page, an OS update in progress and a controller restart in Maintenance.
- The System page's live readings come from one reader per controller that every open window shares, rather than one per window.
- In a web browser, when the connection to the server drops, the status bar says "Reconnecting". Once it is back, the window catches up on what changed in between.
- Pages and items you've already opened show at once when you go back to them, and refresh behind the scenes.
- Switches and choices in Settings › Directors and Driver updates change as soon as you click them, and go back if the save fails.

### Server and remote controllers
- opencomposer-server can now serve the whole openComposer window to a web browser: set `OC_UI_PORT` (and `OC_UI_DIR` for the built UI) and open it from any computer on your network. It signs in with the server's MCP token and stays on this machine only unless you set `OC_UI_LISTEN=all`. File pickers ask for a path on the server, and dropping files isn't available there. Servers without these settings work exactly as before.
- Manage a controller that isn't on your network, such as the one at a second house: in Settings › Directors, give a site a SOCKS5 proxy (`socks5://user:password@host:port`), for example an SSH tunnel's. Everything openComposer does with that controller then goes through the proxy: Director, the system manager, MQTT, the terminal and files, backups, the web API, takeover and driver web pages.
- A site can also give its controller's own address and MAC when the controller sits behind a forwarded port or the network can't be scanned from here. Takeover uses that MAC, and the network scan lists any neighbours you add in the sites file. A proxy's password never appears in logs or bug reports.
- Finding controllers on your own network works as before and is still the default.
- Each site now has a page of its own on the server's browser UI, at `/sites/<id>/`. It shows that one site: its project, approvals, activity, backups and live updates, and it can't reach another site or the server's own settings, files, network scan or relay. Give someone a site's page and that site is all they can work on.
- A site's page works inside a frame on another web page and behind a proxy that serves it under a path of its own. A proxy can add the server's token for the page, so the token never reaches the browser.
- Changes on `approve` sites on the server can now be approved in its browser UI, on the site's page or the whole server's.
- The server image now includes the browser UI: set `OC_UI_PORT` to use it.
- opencomposer-server's sites can now be changed while it runs: `PUT /sites/<id>` adds or replaces one (a sites file entry), `DELETE /sites/<id>` takes it away and `GET /sites` lists them, on the MCP port with its token. A change to where a controller is, or to its proxy, reconnects it the new way. With no sites file, the server starts with the sites it kept.

### Driver development
- A new Drivers page for writing your own drivers: keep a list of driver projects (folders on this computer), build each into a .c4z, and see the build output as it runs.
- New driver starts a project from the Control4 driver template by Finite Labs, using your own copier (or uvx copier). It shows the exact command and the licence first: the template is AGPL-3.0, and so is a driver made from it. If copier isn't installed, it says how to get it. Template projects build with their own make package.
- A folder with no build of its own (a driver that ships plain source) is packed by openComposer into a plain, unencrypted .c4z. Encrypted drivers aren't supported.
- Install on controller puts the driver on the controller, or moves the devices already running it onto the new build and reloads them. Turn on Rebuild and push on save to do that every time you save a file. Each push is an approval on controllers set to Approve.
- The test bench sends a device any of its driver's commands and shows the events it fires, its variable changes and its Lua output as they come, next to its properties. Director doesn't report fired events, so Show events adds a small tap inside the driver that prints them.
- Saved tests live in the project folder (opencomposer-tests.json): send a command, wait for an event or a variable value, check the Lua output, pause. Run all shows pass or fail for every step.
- Work on this driver, on an Open C4 Drivers driver's documentation tab, forks and clones it (with GitHub CLI, or a plain git clone without it) so you can fix it here. When it works, commit it on a new branch and click Open a pull request: the pull request form opens in your browser, and you send it from there.
- Assistants can do all of this over MCP: driver_projects, new_driver_project, build_driver, push_driver, watch_driver, driver_event_tap, driver_bench, driver_tests, add_driver_test_step, run_driver_tests, work_on_registry_driver and prepare_driver_pull_request. Writes still go through approvals, and an assistant only prepares a pull request; opening it is your click.

### Updates
- New versions download in the background while you keep working. The update window and Settings show the download's progress, and once it's done, Restart to update installs it straight away with no wait.
- Quit as usual and a downloaded update installs on the way out, so openComposer opens on the new version next time. Turn this off in Settings with "Install downloaded updates when I quit".
- openComposer never restarts on its own. Restarting to update asks first when changes are waiting for approval.
- With automatic checks off, nothing is downloaded until you click, and a version you skip is never downloaded. If a background download fails, Settings says why and Restart to update downloads it again.

### Controller terminal and files
- A new Terminal tab on the System page opens a root shell on a controller you've taken over, over openComposer's own SSH key. Open several shells in tabs, copy and paste, and the colours follow your light or dark appearance. A banner says which controller you're on, and on controllers set to Approve openComposer asks once before the first shell, since what you type skips approvals and undo. The activity log notes when each shell opens and closes, not what you type.
- A new Files tab on the System page browses the controller's files: read text files, and download a file, or a whole folder as a .tar.gz.
- Upload, edit, rename, delete and new folders on the Files tab go through approvals like any change. openComposer keeps a copy of whatever a change replaces or deletes in its backups folder, so Undo puts it back. Devices, the kernel's folders, what the controller starts from and its SSH keys can't be changed, and the reason is shown.
- Assistants can run shell commands on a taken-over controller with the new `controller_shell` tool (output, errors and exit code, with a timeout and an output limit), or keep a shell open between commands. Commands that only read (`ls`, `cat`, `df`, `ps` and the like) run at once; anything else asks for approval on controllers set to Approve, and every command and its exit code is in the activity log. Commands that would write to the controller's flash or eMMC are refused.
- Assistants can also list, read, download, upload, edit, rename and delete controller files with new tools, with the same approvals and undo as the Files tab.

### Doctor
- A new Doctor tab under System runs every health check in one click: whether the controller answers, its OS version, when your certificates expire, clock drift, storage and memory, driver updates, offline or unidentified devices, Zigbee nodes that need attention, how old your newest backup is, changes waiting for approval, the MCP port and whether openComposer is up to date. Each one says pass, warning or problem in plain words, with a button to the page that fixes it.
- Print the results or save them as PDF in the Reports layout, or save them as Markdown or JSON.
- Assistants can run the same checks, all or just the ones they name, with the new `doctor` tool, and save the report to a file with `doctor_export`.

### Network scan
- A new Network scan tab under Network finds what is on your network beyond SDDP: it tries a few common ports on each address, reads this computer's neighbour table and browses Bonjour, then lists each device's address, MAC, name, maker, open ports and what it looks like (Control4 controller, Sonos speaker, Apple TV, receiver, TV and so on). Control4 gear is marked, and a device the project already uses links straight to it in Design.
- The scan stays gentle: private networks only, a limited rate, connections closed at once and no logins. Leaving the tab stops it.
- Assistants can scan with the new `network_scan` tool and choose the subnets, ports and whether to browse Bonjour.

### MQTT
- A new MQTT tab under Network shows the controller's message broker live: every topic as a tree with its latest message, how many arrived and when, JSON laid out to read. Pause the view, filter topics, subscribe to a narrower filter and copy a topic or a message.
- Publish a message from the same tab. It goes out only after you approve it, and the approval says plainly that a sent message can't be taken back.
- Assistants can read the broker with the new `mqtt_snapshot` and `mqtt_subscribe` tools, and publish with `mqtt_publish`, which asks for approval the same way.
- The takeover now adds openComposer to the controller's MQTT broker too, so the MQTT tab connects on OS 3 controllers once the controller restarts. It keeps a copy of the broker's original list of trusted authorities, and undoing the takeover puts that exact file back.
- A new Takeover card in Settings checks a controller taken over before this. If it says "MQTT doesn't trust openComposer yet", click Fix: one approval adds openComposer to the broker, and you can undo it. The change takes effect when the controller next restarts, so the card then offers Restart controller now, which asks for its own approval.

### Routines
- Change an X4 routine's settings in System Design: select the routine, open Properties, edit a setting and choose Apply. openComposer checks that nothing changed in the meantime, and reads the saved value back. A sent change has no undo, so note the old value first.
- Assistants can read a routine's settings with `get_item` and change one at a time with the new `set_routine_field` tool. Changes go through approvals as usual.

### Fixed
- Backups now include the installed copy of an edited driver, check conflicting capitalizations against the controller and flag items with unusable driver filenames.
- Stop and Restart in System › Services now really stop and restart a service. Before, they only paused it, so a stopped service sat frozen instead of stopping, and Restart paused it and let it carry on.
- A stopped service stays stopped, after a controller restart too, until you start it again. That's how the controller works, so the separate Boot switch is gone: each service now shows On or Off.
- Pause and Continue are their own buttons now, for the rare case you want a service frozen in place, or need to unfreeze one an earlier version paused. Pausing Director or the MQTT broker hangs the controller, so the confirm says so.
- Restarting Director, the MQTT broker, the web API or a Zigbee service says what it interrupts before you approve it. Restarting the broker drops Zigbee and other clients, which may not reconnect until the controller restarts.

### Zigbee
- Pair a device on the Zigbee page now opens the mesh for new devices (tested on OS 3.4.3; the controller used to refuse it). You still press the pairing buttons on the device itself. Assistants can open it for up to 254 seconds.

## 0.4.1 — 2026-12-28

### Fixed
- openComposer no longer quits a second or two after opening on Windows. In 0.4.0 it closed itself as soon as the window loaded, before you could do anything, and left nothing in the log.
- When something inside openComposer fails unexpectedly, the details now go in its log file, so a bug report shows what happened.

## 0.4.0 — 2026-12-25

The biggest release yet: printable reports with a whole-house wiring chart, virtual room remotes, moving a project to a new controller, AND/OR programming, the rest of the agents, tuner channel lists, favorites, a System update tab for every device, Z-Wave, your own relay, and colours and themes you can set.

### Reports
- A new Reports page with four reports, each laid out for paper: Connections (every device's inputs and outputs and what each is wired to, by room, with network addresses), Programming (every programmed event with its script), Lighting (loads, keypad buttons with their names and LED colours, scenes) and System (controllers, OS version, devices and drivers with versions, Zigbee and agents).
- The Connections report opens with a flowchart of the whole house: every device wired by video, audio or control, in its room, coloured by connector. Each diagram prints on a page of its own, landscape when it is wide, and a house too big for one page gets an overview page of the whole house followed by a page per floor or per room, large enough to read.
- Print any report or save it as PDF. Each section starts on a new page, table headings repeat on every page, rows never split across pages, and you can start each room on its own page.
- Export any table as CSV, including the keycap engraving list from the Lighting report for ordering engraved buttons, or save a whole report as Markdown.
- Put your company name, a contact line and your logo at the top of every report. Printed pages carry a small openComposer mark in a corner.
- Assistants can produce the same reports with the new `project_report` tool, as Markdown or CSV.

### Design
- The Connections graph's whole-project view groups devices into their rooms, and floors when there is more than one.
- Print the Connections graph or save it as PDF from its toolbar.

### Agents
- A new Macros tab lists the project's macros: add and remove them, run one now, and open a macro's steps in Programming. Programming can run a macro too.
- Advanced Lighting scenes have settings: keypad LED colours while active and inactive, hold rates, the toggle scene and scene tracking. Each light in a scene can flash, ignore the ramp and set its tracking.
- New tabs for Media Sessions (set the upper volume threshold and make room groups), Media Scenes, Access and Identity show what those agents keep. Access codes and PINs are never shown or sent to assistants.
- Room groups are read back after every change, and openComposer tells you if the controller kept different rooms than you asked for.
- A new Communication tab shows the intercom agent's groups and devices, and adds or removes groups. SIP passwords are never shown.
- Add a missing agent to a project from the project's right-click menu: Add agent.
- Bug reports also take out codes and PINs that agents store.
- Adding an agent works the way Composer does it, which fixes "Unable to load driver" for agents such as Communication and Custom Buttons. Removing an agent warns that its programming goes with it.
- Communication: rename intercom groups, choose a group's devices and the order they ring in, ring every device at once or one after another, and set how long a call rings (10 to 120 s). Each device's Do Not Disturb and Monitor Mode are shown but not changed, since they're set on the device.
- Communication Server mode, its address, controllers and events, the Advanced settings, gateway reconnect and external devices can be changed too. These match what Composer sends but haven't been tried on a controller yet, and are marked untested.
- Room groups only offer rooms that can be grouped (ones that play Control4 digital media). Other rooms show greyed out, and a change that names one is refused instead of the controller dropping it without a word. A group needs a name.
- Media Scenes: add, rename and remove scenes, pick their rooms with each room's volume and what follows the scene, and set always active and the starting volume.
- Access: change the access code, whether it's on, hidden digits, the lock timeout and whether each feature is open, needs the code or is hidden, for the main user. Changes for other users are marked untested.
- Identity: add and remove users, set a password, and clear a user's preferences or favorites. Marked untested: the Virtual Director keeps no users.
- Touch screens: choose who a touch screen signs in as, when it goes back to home, and its screensaver and when it starts, from the Identity tab. Marked untested, since it needs a touch screen.
- Advanced Lighting tracking options are in words now (for example "light is at a level"), a light can track a specific colour, and scene settings say whether the scene is active when any light or every light matches.
- The Macros agent has no rename; the macro's page says how to make a renamed copy.

### Relay (preview)
- Run your own relay next to the openComposer server: enrolled controllers dial out to it, so the server reaches them with no port forward and no box at the site. Enrolling and unenrolling a controller are changes you approve. See the new Relay guide.
- The relay is plain OpenVPN with keys openComposer makes for you, and it leaves Control4's own remote access alone.

### Automation
- openComposer runs as a server too: a container image (`ghcr.io/the1truejoe/opencomposer-server`, amd64 and arm64) with the MCP server and no window, set up from a sites file and environment variables, for agents and ticketing systems to drive. The setup guide is on the website.
- A new Bypass access mode applies every change without an approval, including undo, driver swaps and scene imports, for unattended automation. Every tool call and change is logged.
- Settings > Automation server exports the certificate and key for the server.
- Assistants can check which of a controller's services answer over a VPN, tunnel or port forward to its site (Director, the web API and the system manager) before connecting, and get told what won't work if a port isn't forwarded.

### Remotes
- Control a room from a virtual SR-250, SR-260, Halo or Neeo Remote: Remote on a room (in its inspector or right-click menu) opens one, drawn key for key, and it starts on the remote the room has. Each press goes straight to the room and is logged with the controller's reply.
- Watch, Listen, Room Off, volume and mute work the room; the d-pad, playback, channel, numbers and menu keys go through the room to whatever it's playing, and keys that source doesn't list are dimmed. The colour keys and Custom 1 to 3 fire the room's events for its programming.
- The SR remotes' screens list the room's menus and Watch and Listen sources as the remote does (or pick the last source, as the remote is set). The Halo and Neeo screens show the room's navigator with its favorites, Custom Buttons screens and a Neeo's own buttons. The Halo's screen is modelled on the Neeo's.
- Keyboard: arrows, Enter, Backspace for Back, + and - for volume, M for mute, digits.
- Change the settings of a room's own remotes from the same window, each through an approval: an SR remote's Watch and Listen behaviour, home room, volume bar, wake on motion, backlight and timeouts, and a Neeo's or Halo's driver settings.
- Pressing a Custom Buttons button sends PRESS_BUTTON and RELEASE_BUTTON to the agent; that hasn't been checked on a controller yet.
- Assistants get room_remote, to press a remote button for a room by its name.

### Navigators
- Apply a room's menus to other rooms: pick the menus and the rooms (or whole floors), and every device both rooms list is shown or hidden there as it is in this room, in one approval.
- Refresh navigators from a room's Navigator tab, so touch screens, remotes, on-screen menus and apps pick up changes at once.
- See the order each menu lists its devices in, and change it. Hidden devices go after the shown ones. Apply To can copy the order too.
- See each room's favorites (devices, menus, wake up and good night, lighting scenes) in order, and arrange, add and remove them. Saving them is not possible: Composer has no per-room favorites edit, since the navigators save their own.
- Custom buttons: add, change and remove menus of up to six buttons for a room or every room, up to four per room. Each button has a Press and a Release event that programming can use; removing a button takes its programming with it.
- Refresh navigators asks Director first, the way Composer does, and falls back to the controller's web API.
- Assistants get copy_room_navigator, refresh_navigators and custom_buttons, and favorites now lists each favorite's name, room and device.
- The Favorites window has an "Every room" section with what Composer does for favorites: add experience favorites (Watch, Listen, Lights and the rest, picked from a checklist) to every room they apply to, clear one user's favorites, or reset every user's favorites to each room's default icons. Each goes through an approval. Clearing and resetting can't be undone, and the window says so before you confirm.
- Assistants can do the same with the new `update_favorites`, `reset_favorites` and `clear_user_favorites` tools, and `favorites` now lists which users have favorites.
- One room's favorites list stays read-only: Composer has no per-room edit, and the list isn't kept where a room's other settings are, so there's no known way to write it. These favorites actions were accepted by the Virtual Director, which keeps no favorites, so their effect on a real controller is unverified.

### Backups
- Backups are now full backups: besides the project and driver files they hold the media database, the identity database, the controller's images (cover art) and announcement sounds, and your custom wallpapers. The databases and images are copied over SSH, so they need openComposer's key from taking over the controller (or, on OS 4.1 and older, the controller's own root login). The backup list shows what each one holds, and a backup that left something out says why.
- Loading a backup puts your custom wallpapers back in the same approval. The media and identity databases, images and announcements stay in the file for now; the result lists them.
- Clear Project empties the whole project on one approval card, with a restore point.
- Back up now can have the controller save its Z-Wave memory first, as Composer's full backup does (the Z-Wave switch, one approval). The memory stays on the controller. Untested.

### Moving to a new controller
- Move a project to another controller, for an upgrade (say an HC-800 to an EA-5 or CORE) or a replacement: Backups, Move to a controller. Start from the connected controller or a saved backup and pick the new controller from your Directors.
- The move shows its whole plan before anything is written: the OS check (it refuses a controller on an older OS than the project, and says what changes on an upgrade), where every IR, serial, relay, contact, audio and HDMI connection goes on the new controller with a suggestion for any that don't fit, the controller's network identity, custom drivers to upload and channel lists to copy.
- It also lists what a move can't do by itself: the Zigbee mesh, driver licences tied to the old controller, 4Sight and account registration, remote access, and touch screens and remotes (untested).
- Moving backs up the new controller first, uploads the custom drivers, loads the project, adds the new controller device and moves the wiring and identity onto it, copies the tuners' channel lists and refreshes navigators. One approval covers the whole move. It stops at the first step that fails, and Undo the move loads the backup taken first.
- A controller that already has a project asks you to type its name before it's replaced.
- Print the move's summary or save it as PDF, in the same layout as Reports.
- Assistants can plan a move with `plan_migration` (read only) and run it with `apply_migration`, and clear a project with `clear_project`.

### Drivers
- Backups > Driver updates checks every driver your devices run against Control4's driver database and the Open C4 Drivers registry, lists the ones with a newer version next to the installed one, and updates the ones you pick together in one approval, through the controller's Driver Update agent.
- Settings > Driver updates can check on a schedule (every day, week or 30 days) and propose the updates; on a Director set to apply writes at once they are applied. Off unless you turn it on. The server takes `OC_DRIVER_UPDATES` (hours between checks).
- Assistants can do the same with the new check_driver_updates and update_drivers tools.
- Driver search labels results from the Open C4 Drivers registry as "registry" instead of "online", and adding one installs it from the registry. The count of matches is right again.
- A device's new Documentation tab shows its driver's own documentation, read from the driver file (HTML, Markdown, RTF or PDF, with its pictures). For a driver from Open C4 Drivers it links the driver's code, issues page and releases.
- A device's new Lua tab follows what its driver prints, live, with filter, pause, clear and copy, a switch for the driver's Debug Mode, and a console that runs Lua in the driver. A run doesn't re-read the project, so it answers at once; when the Lua may have changed the project, Refresh project re-reads it.
- Running Lua now needs your approval on a controller in Approve mode, from the Lua tab or an assistant alike. Auto and Bypass run it at once. Other device commands still go straight through.
- Assistants can read a driver's documentation with the new driver_docs tool, re-read the project after Lua with refresh_project, follow Lua output with `after`, and get each Open C4 Drivers result's repository, issues and releases links. They are told to look in Open C4 Drivers first, then Control4's database, and otherwise help write a driver, and where the DriverWorks documentation is.

### Programming
- Change a line in place: a command's values, what an If or While tests, a delay's length or a comment's text. Press the pencil on the line, double-click it or press Enter. What's inside an If or While stays inside it.
- Copy and paste lines, with what's inside them, within an event or into any other device's event. Copy a line (or the whole event when none is picked) with the Copy button or ⌘C, then Paste or ⌘V where the marker is. The paste is one change to approve.
- Assistants can do the same with the new edit_code and copy_code changes.
- A changed line keeps its place and number, and stays disabled if it was. An Else has nothing to change, and a line keeps its kind: an If stays an If, a command a command.
- Join more tests on to an If with AND or OR: press the AND/OR button on the If, then pick a conditional in Actions. Each part shows under its If, where you can flip AND and OR, change the test or take the part out.
- Lines with AND/OR parts can now be changed, copied, moved and removed like any other, and copies bring their parts. Removing a line takes its parts out first, in the same change, so nothing is left behind. New parts go on an If, not a While.
- Undo puts a removed programming line back where it was, with what was inside it, its Else and its AND/OR parts.
- Assistants can add and remove AND/OR parts too (add_condition_part, remove_condition_part), and undo puts them back.

### Z-Wave
- Network › Z-Wave shows the Z-Wave agent's controllers (status, whether Z-Wave is on, the mesh id and node count) and the devices bound to Z-Wave nodes.
- Add and remove Z-Wave devices, cancel add or remove mode, enter an S2 device's PIN when asked (it's never shown or logged), remove a failed node, ask a node to update its neighbours, and save the controller's Z-Wave memory. Each is one approval, and openComposer makes Composer's checks first.
- Assistants get the zwave, zwave_control and zwave_bind tools; zwave_bind ties a joined node to its project device.
- All of Z-Wave is untested: none of our controllers has a Z-Wave module.

### Network and Zigbee
- Leave a device out of Composer's diagnostics pages, or put it back, from Network › In the project. The list is the same one Composer uses (tested on the Virtual Director). Assistants use diagnostics_ignore, and network_status and zigbee_overview show the list.
- Reset a Zigbee mesh's node health counters (reboots and route failures) from the Zigbee page, as Composer's Zigbee Health page does. Untested on a controller.

### Media
- Tuners (AM, FM, cable, satellite and UHF/VHF) get a Channels tab: see every station or channel the controller keeps for that tuner, and add, change or delete them. Each change is one approval and can be undone. A name and number the tuner already has is refused, as Composer does.
- openComposer refuses to send any media-database request that is missing something it needs, so a half-filled request can't stop Director.
- Assistants can read a tuner's list with the new media_channels tool and change it with the media_channel change.
- Assistants can read the controller's digital-media scan settings (media_scan_settings) and propose new settings, Scan Now or Stop (the media_scan change). Untested: no controller we have answers these yet.

### Device logs
- Download logs can fetch another controller's or a touch screen's logs too, through the controller, as Composer's Device Logs does. Pick the device from the button. Untested on a touch screen.
- Assistants get a log_sources tool listing those devices, and download_logs takes a device.

### Updates
- Before an OS update, assistants can ask the controller whether the system can move to a release (os_update_check): the checks it runs and any driver the release won't allow, with its device. Untested on a controller.
- An OS update waiting to start can be cancelled (cancel_os_update, one approval). Untested on a controller.

### System update
- A new System update tab under Backups lists every device the controller's Update Manager updates (controllers, touch screens and remotes) by name, with its version and state, and follows the progress of each device while an update runs. Touch screen and remote firmware comes with the system update; there's no separate install.
- From the same tab, pick a release, ask the controller whether it can move to it (with the drivers that would block it), start the update or cancel one waiting to start. Starting and cancelling go through an approval.
- Assistants can follow an update with the new `os_update_status` tool. The device list was read from a controller while idle; progress during an update is untested, and a Virtual Director answers the Update Manager with nothing.

### Appearance
- Settings > Appearance: choose light or dark mode, or keep following the system.
- Pick an accent colour from the presets or any colour you like. Hover, selection and text shades are made from it, and openComposer uses a lighter or darker shade where the colour itself would be hard to read, and tells you when it does.
- Compact density fits more rows on screen, and the text size can be smaller or larger.
- Recolour each kind of connection (HDMI, IR, Zigbee and the rest) in the connections table and graph, with a warning for a colour that is hard to see, and reset them to the defaults in one click.
- Changes show as you make them, with no restart. They are saved with your other settings, and the app opens in your chosen mode without a flash of the other one.

### Help
- Report a bug from the bug button in the top bar or Settings > Help: openComposer gathers its version, your system, the controllers' OS versions, recent activity and its log, takes out names, addresses, hardware ids, emails, keys and passwords, and lets you read it, save it and open a GitHub issue with the details filled in.

### System
- A new System page shows how the controller itself is doing: memory, load and CPU with live charts, storage, the busiest processes, its network and who it's talking to, installed software and the kernel's messages.
- See every process with its memory, CPU, user, state and command line, updated every few seconds.
- See every service on the controller, whether it's running and whether it starts at boot, and start, stop, restart or turn it on or off at boot.
- Follow any of the controller's log files live, with filtering, error and warning highlighting, pause and copy, and change log levels in the same place.
- Ask the controller whether it can reach a host and port, sync its clock, change its time zone or restart it.
- Assistants can read the controller's health with the new controller_system tool and ask for the same actions with controller_action (each one needs your approval). Live logs stay in the window.

## 0.3.13 — 2026-12-25

### Connecting
- After adopting a CA folder, openComposer connects to the chosen controller without a restart.

### Agent tab
- Settings > Agent and the agent picker check again for Claude Code and Codex when the window regains focus or you click Refresh, so a CLI installed while openComposer is open is picked up without a restart.

### Design
- A device you add from a driver that is only on the controller gets the driver's name instead of its file name.

### Agents
- Add, change and remove timers in the Timer agent, start, stop, restart, reset, pause and resume them, and use their events and commands in Programming.

### Keypads
- Program presses, releases and single, double and triple taps on the Control4 LSZ-3W1, KPZ-3B1 and KPZ-6B1 keypads.
- A driver's keypad lists Pressed, Released, Single Tap, Double Tap and Triple Tap for each of its buttons, and you can add programming under them.

### Lighting
- Assistants can read and change the button LEDs on Control4's older keypads: on color, off color and Follow Bound Color.
- Light V2 paddles list Top Single Tap and Bottom Single Tap with their other events, so you can program single taps.

## 0.3.12 — 2026-12-22

### Connecting
- openComposer no longer offers Composer's own certificate for reuse. It is locked with a password Windows keeps, so it can't be opened; set up access over SSH instead and openComposer installs its own certificate.

### Lighting
- In Properties, change the four paddle LED colors independently on compatible legacy lights and switches. LED attachment is a separate choice.

### Updates
- openComposer checks for a new version when it opens, before you connect, and asks whether to update now, later, or skip that version.
- After an update, a "What's new" window lists the changes in each version you skipped past.
- Links in release notes and in the assistant's replies open in your browser instead of inside the app.

### Programming
- Events a driver adds while running now appear in Design and Programming. You can see their saved actions and add new ones.
- A lock's events (Locked, Unlocked, Locked/Unlocked Manually, Locked/Unlocked Proxy, Fault, Battery Normal/Warning/Critical) are listed and named on the lock, as in Composer, and you can add programming under them.
- Show missing button press, release and level change names on legacy lights and switches.
- Edit single, double and triple taps on the top and bottom paddles of legacy lights and switches with multi-tap support.
- Light V2 paddles list their push, release, double and triple tap events, so you can program them.
- Opening an event from Design scrolls its entry into view in Programming, even in a short window.

### Cameras
- A camera's Properties now start with its camera settings, as in Composer: address, HTTP, HTTPS and RTSP ports, snapshot refresh, publicly accessible, HTTPS, authentication and aspect ratio. The driver's own properties follow under "Advanced properties".
- A live snapshot from the camera, fetched from your computer, so you can see right away whether it's reachable.
- **Stream URLs:** the snapshot, MJPEG and H.264 URLs the camera's driver gives, at the size and frame rate you pick, with copy and open-in-browser. Logins in the URLs are masked until you choose to show them.
- **Edit a camera's settings:** address, ports, snapshot refresh, publicly accessible, HTTPS, authentication (type, username, password) and aspect ratio, with **Load defaults** from the camera's driver. One approval for everything you change, and undo puts the old values back (except a password).
- Snapshots work with cameras that use Digest login, not just Basic.

### Variables
- **Add and remove project variables** (Boolean, Color, Device, Float, Number, String), as in Composer's Variables view. A new variable's value is checked against its type, and a Number, Float or Boolean starts at 0. A variable that programming still uses can't be removed. Undo works both ways.
- Programming lists "When the variable … changes" events under Variables with the variable's name, and you can add lines to them.

### Logging
- The assistant can read a controller's log levels, as Composer's controller Logging tab shows them, and set one, such as Director's log from trace back to debug. Setting one needs your approval and is read back from the controller.

### macOS
- macOS now recognises openComposer as an app: the Local Network setting shows its icon and name instead of a blank program, and everything it starts (such as the assistant's CLI) is counted as openComposer's.

### Connections
- Devices in the same room now each show their own matching ports, including relay outputs, contact inputs and keypad links.

### Takeover
- Takeover tries the project's Lua drivers to turn SSH on for Control4 OS 4.3 controllers, where the built-in agents no longer apply the SSH edit.

## 0.3.11 — 2026-12-13

### Rooms
- New **Navigator** tab for rooms: each navigator menu (Watch, Listen, Lights, Comfort and the rest) with a switch per device to show or hide it there. Sources with no audio or video path to the room are folded away.
- The room preview now draws the room the way a navigator does: its wallpaper, the menus the controller hands out, and each menu's devices. Click a tile to jump to that menu.
- **Wallpapers:** pick one of Control4's wallpapers or your own images, add a new image (cropped to 1920×1080 for you), preview the room with it, and delete images you no longer need. Every change goes through approvals and can be undone.
- Rooms without properties no longer show an empty Properties tab.

### Zigbee
- **Network → Zigbee** now covers every Zigbee mesh in the project, not just the primary controller's.
- A mesh and node tree with a health summary, signal bars, and the reasons a node looks unhealthy.
- Nodes are matched to their devices, and devices whose Zigbee address no mesh reports are listed separately.
- Zigbee network keys are never shown or sent to the assistant.
- Pairing, removing a node, identifying an access point and access point settings are available, but haven't been tested on a real mesh yet.

## 0.3.10 — 2026-12-09

### Connections
- Connecting, disconnecting and moving a connection shows the result immediately, while the change is still being applied.
- Drag a connection pill (instead of the whole row) onto an open binding to move just that connection.
- Edits no longer wait for the restore point to be saved first.
- A device whose subdrivers repeat the same physical port, such as one HDMI output, now shows it once.
