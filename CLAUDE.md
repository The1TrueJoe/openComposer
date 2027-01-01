# openComposer — working notes

## Ground rules
- Commit on `main`; never force-push. No `Co-Authored-By`, `Claude-Session` or other attribution trailers in
  commits or PR text (`.claude/settings.json` turns Claude Code's off). Squash-merge outside PRs
  with an explicit message so their trailers don't reach `main`.
- **Never write to a real controller without the owner's explicit OK.** Develop and test
  writes against the Windows Virtual Director (`vd.local`, OS 3.3.3). The real EA-1
  (`192.168.1.50`) is read-only unless the owner says otherwise.
- Never commit certificates, keys, project data or Control4's code/logs. `poc/out*`,
  `*.pem`, `*.key`, `*.p12` are ignored; keep it that way.
- Before you say it works, run it, and say what you could not verify.
- **Clean-room only.** Learn how Control4 behaves from what Director and the controller's web
  API send and store on controllers we own or are authorised to manage, and from Control4's
  public documentation. Don't decompile, disassemble or read the code of Composer, its plugins
  or Control4 firmware, and don't name their internal classes in code or comments. Never ship
  Control4's certificates, keys, drivers or firmware, or explain how to extract them.
- openComposer isn't affiliated with Control4 / Snap One. Keep the disclaimer in the README and
  Settings; use "Control4" and "Composer" only to say what it works with, never their logos.

## Code
- Comments explain *why*. Module headers say what the module is for and what it is not.
- Errors are written for the person reading them: what happened and what to do.
- One registry per concept: every action (a project read or change, as the UI and MCP clients call it) is
  one entry in `crates/opencomposer-core/src/registry.rs`, with its typed function in `actions.rs` or its own
  module. The UI's `action` command (`commands.rs`, which the app's Tauri commands and the server's browser
  API both call), the scope checks, `ui/src/api/actions.gen.ts` and the MCP tools (`crates/opencomposer-mcp`)
  all come from it, so add a capability there, once (CONTRIBUTING.md).
- The app is four crates: `crates/opencomposer-core` (state, actions, approvals, views, the agent,
  everything without a window or an MCP transport), `crates/opencomposer-mcp` (the MCP server and
  its OAuth sign-in), `crates/opencomposer-server` (the container binary, and with `OC_UI_PORT` the
  UI's commands over HTTP for a browser: `ui.rs`) and `app` (the Tauri window: `commands.rs`,
  `updates.rs`).
- Crates: `crates/c4-ops` (every change as an `Op`, agents, programming, diffs, undo, driver
  swap, the project snapshot), `crates/c4-director` (the Director client: session, event readers,
  SDDP discovery, reach checks, the sidecar relay finder), `crates/c4-migrate` (project move
  planning), `crates/c4-dialect` (Director versions and per-version behaviour), `crates/c4-project` (project
  model, `.c4p`, navigator lists, remotes, the catalog of driver definitions), `crates/c4-relay`
  (the own relay's config and scripts), `crates/c4-drivers` (driver database, Open C4 Drivers
  registry, driver files and docs, the update comparison), `crates/c4-updates` (OS update catalog,
  Update Manager and Driver Update agents' calls), `crates/c4-takeover` (the takeover: CA, chain
  swap, root SSH, bootstrap, MQTT, backup files over SSH), `crates/c4-sysman` (system manager on 5810, `sysinfo` parsers), `crates/c4-webapi` (the web
  API broker), `crates/c4-zigbee` (reading Zigbee meshes, key redaction), `crates/c4-zwave`, `crates/c4-media`,
  `crates/c4-mgmt-package`, `crates/c4-site` (sites: address, pins, access mode, the sites file,
  connecting a site's Director and web API; core's saved Directors are `c4_site::Site`),
  `crates/c4-net` (the one way connections to a controller are opened: direct or a site's SOCKS5
  proxy, TCP, HTTP clients and a local forward; no crate dials a controller itself)
  (driver packages), `crates/c4-driver-pack` (plain .c4z packing for folders with no build),
  `crates/c4-driver-dev` (driver projects: template command, tool detection, build plans,
  saved tests and their runner, git/gh fork and pull request commands). The c4soap wire protocol is the separate `c4-soap` library, pinned
  once in `[workspace.dependencies]`. A split-out crate is a standalone library: its own docs,
  no openComposer app types, and consumers depend on it directly (no re-exports).
- Every change to a Director is an `Op` (`crates/c4-ops/src/lib.rs`) with `predict` (applies to a
  model, validates) and `calls` (what Composer would send). Writes go through
  `approvals::propose`; nothing else calls `Director::apply`.
- Version differences go in `crates/c4-dialect`, not inline.
- `ponytail:` marks a deliberate shortcut, with its limit and the upgrade path.

## Checks
```bash
cargo test --workspace
npm --prefix ui run build
```
Live, read-only smoke test (needs a client cert the controller trusts):
```bash
C4_CERT=client.pem C4_KEY=client.key cargo run -p opencomposer --example live -- vd.local 192.168.1.50
```
Headless MCP server for end-to-end tests (auto-approves writes on the first host only —
point it at the Virtual Director). It listens on loopback only and writes its token and web UI
key to `mcp-token` and `webui-key` (mode 0600) in `OPENCOMPOSER_DATA`. `C4_P12`/`C4_P12_PASSWORD`
replace the PEM pair, `OC_WRITES=read-only` makes every host read-only, and pinned fingerprints
are kept between runs:
```bash
OPENCOMPOSER_DATA=/tmp/oc C4_CERT=… C4_KEY=… cargo run -p opencomposer --example headless -- vd.local 192.168.1.50
```

## Known gaps
- Virtual remotes (`crates/c4-project/src/remote.rs`, `crates/opencomposer-core/src/remotes.rs`, `ui/src/lib/remotes.ts`,
  `RemoteControl.tsx`): every key is a room command, verified on the Virtual Director (the room
  passes PLAY, UP, ENTER… to its selected source with `ROOM_ID`; `SELECT_LAST_WATCH` picks the
  last source; `PROGRAM_A`, `CUSTOM_1` only fire room events). An SR remote's settings are commands
  to the remote (`SET_BUTTON_BEHAVIOR` with the name, e.g. `SelectMRU`); a Neeo's are driver
  properties. Unverified: Custom Buttons `PRESS_BUTTON`/`RELEASE_BUTTON`, the Neeo and Halo driver
  file names (matched on `neeo`/`halo`), and the Halo's screen (drawn like the Neeo's).
- Director accepts `AddBinding` for a connection id the item doesn't own and silently does
  nothing (combo drivers repeat their proxies' connection ids). `approvals::check_connections`
  refuses those up front; views list each connection under the proxy that owns it. A driver can
  add connections at runtime (`C4:AddDynamicBinding`, e.g. a relay garage controller's relay
  input); `GetItems` doesn't list them, so proposals and `get_item` also read the device's
  `GetBindingsByDevice`.
- Unsigned dev builds make macOS ask for keychain access after every rebuild. The headless
  harness keeps the identity in memory (`App::use_identity`) to avoid that.
- Driver files go through the controller's web API (`crates/c4-webapi`): a token
  from `POST /api/v1/localjwt` over mutual TLS, then `/api/v1/drivers/files/<name>`.
  Verified on the Virtual Director (its API is loopback-only; the harness reaches it with
  `ssh -L 18443:127.0.0.1:8443 admin@vd.local` and `VIRTUAL_WEB_API=127.0.0.1:18443`).
  Not yet used against the real EA-1.
- Full backups (`crates/c4-takeover/src/controller_files.rs`, `actions::backup_now`): custom wallpapers
  come over the web API (`wallpaper/onscreen/custom/` in the .c4p); mm.db, identity.db and the
  `/media/images` and `/media/announcements` folders come over root SSH (`takeover::read_login`:
  openComposer's takeover key, else the stock logins on OS ≤4.1). The databases are found by
  name with `find` (network mounts pruned: an EA-1 mounts the other controllers' media over
  CIFS); on a 3.3 EA-1 they were `/mnt/internal/db/mm.db` and
  `/opt/control4/var/director/identity.db`, and `/media/<folder>` are symlinks into
  `/mnt/internal`, so the tar runs from inside each folder. Read-only: `find`, `stat`, `du`,
  `cat`, `tar -c`. ponytail: the databases are copied with `cat` while Director runs, not with
  sqlite's backup API (that would write a temp file on the controller). `load_backup` puts back
  custom wallpapers only; restoring the databases and media would need daemons stopped and isn't
  done.
- Driver updates (`crates/c4-drivers/src/updates.rs`, `check_driver_updates` / `update_drivers`,
  `crates/opencomposer-core/src/driver_updates.rs` for the schedule): installed versions are the catalog's per-device
  `<version>`, compared with Control4's Solr (`filename:"a" OR …`, checked live) and the registry's
  `driver_version`. A registry file name several drivers share (forks) is skipped. Several
  `UpdateDriver` ops for one agent in a row upload one by one, then go to the agent as one
  `UPDATE_DRIVERS` listing every file (`approvals::apply_all`). A file in that run that won't
  upload is left out with a note (`not_updated_note`) and the rest still go. "Update all" /
  "Update selected" (`BatchUpdate.tsx`) call `update_drivers` with `preview` first (fetch +
  `EVALUATE_DRIVER`, no change: versions, devices, flags `restart`/`newer_os`/`forced`), then
  without it; the reply's `report` reads each driver's devices back (`wait_secs`). `newer_os`
  compares the file's `<minimum_os_version>` (else Control4's `minimumOSVersion`) with the
  controller's version; unverified that every driver.xml carries that tag.
- Driver library downloads (`crates/c4-drivers/src/browse.rs`, `opencomposer-core/src/driver_library.rs`,
  tools `browse_drivers`/`download_drivers`/`driver_downloads`, Drivers › Library): Control4's Solr
  takes `fq`, `sort` and `facet.field` but not local params (`{!tag}` is a 400), so each filter
  list is its own `rows=0` query; `category` and `manufacturer` match in any case, `model:*x*`
  wildcards need the query syntax escaped. One job at a time, saved to `driver-downloads.json`;
  2 downloads at once per source, 400 ms apart, backoff on 429/5xx, at most 5000 per run.
- Programming (`crates/c4-ops/src/program.rs`): commands, If/While on a device conditional or a
  variable, Else, Delay/Stop/Break, comments, variable set/toggle/math, `move_code` and
  `set_code_enabled`. Checked on the Virtual Director (stored as predicted): If/While on
  light_v2 LOAD_ON/OFF and a Boolean variable, Else, Delay, Stop, comments, toggle, moves (an
  If takes its Else), enable/disable; variable set/copy/math/random are built
  but weren't sent. Lines inside a new If need its Director-assigned id, so they go in a
  later change, except in `copy_code`, whose calls run one at a time and name new lines by the
  ids Director returns. `edit_code` is one `UpdateCodeItemCommand` (`iddevice`, `idevent`,
  `idcodeitem`, `idcodeitemdevice`, `display`, `cmdcond`): the line keeps its id, insides,
  parts and enabled state (checked on the Virtual Director on an If, a command, a comment, a
  disabled Delay, a part's test and an AND flipped to OR). The call takes no kind, so a line
  keeps its own. AND/OR parts are type-6 operator items and type-2 tests (no "If" in the
  display) in the If's `<expression>` (`CodeItem::expression`), the If's own test first:
  `AddCodeItemToExpression` (`idexpressioncodeitem` = the If, `idbeforecodeitem` = an operator
  or 0, `type`, `idcmdconddevice`, `displayname`, `cmdcond`) adds one, an operator then its
  test; `RemoveCodeItem` takes a pair out. Director doesn't check the order, so
  `program::check_parts` does. A failed add still uses up an id (naming a part as the If
  returns no id), so lines and parts added in a change can't be named later in the same
  change (`ops::check_new_line_refs`); re-read instead. A While takes parts too, but removing
  one left its first part behind as a line, so new parts go on an If only, and `remove_code`
  removes the parts of the line and of everything it takes along first, in the same change
  (`RemoveCode.parts`, filled in `program::prepare`). Undo re-adds a removed line as a
  `copy_code` of what was there (new ids). `EnableCodeItem` on a part replies success and changes nothing, so it's
  refused. Moving an If keeps its parts; a copy adds the If, then its parts on the new id.
  Not done: enabling a whole event (id 0), Device/Room/Media/Color variables, and the value-taking conditionals of
  Control4's built-in proxies (light_v2 IS_BRIGHTNESS_CURRENT, id-only TV ones): listed but
  refused. Typed DriverWorks conditionals use `LOGIC`/`VALUE` per the SDK docs, unverified
  live (no such driver on the Virtual Director). Nothing has been *run* to check Director's
  evaluation. Proxy event names (e.g. a light's PUSH) come from Control4's built-in proxy
  definitions, which `GetItems` leaves unnamed. Some proxies' events aren't in `GetItems` at all (a lock.c4i proxy's
  1-10); `c4_project::catalog::builtin_proxy_events` lists them by driver file, measured on a controller, and
  `Director::catalog` adds them. Their names are the ones Composer shows (Director stores none). Measured on OS
  3.4 only, so a line under an id outside the table is still allowed (`events_partial`). Z-Wave edits not captured.
- Running programming now (`crates/opencomposer-core/src/run_programming.rs`, `run_programming`, Programming's
  Run now and a line's Run button): Director has no call that runs a script (FireEvent, ExecuteEvent, RunEvent,
  ExecuteCodeItem… are unknown methods on 3.3.3), so openComposer sends each command line as `SendToDevice` to
  its device in order (checked on the Virtual Director: a stored ON line turned the light proxy on), waits Delays,
  skips comments and switched-off lines, stops at Stop. If/While, variable lines, variable parameters and over
  120 s of delays are refused before anything is sent. `Op::RunScript` is the approval (no card for the window's
  own confirmed click; one for assistants on Approve).
- Project location (`set_project_settings`, `c4_ops::location`): `SetZipCode` {zipcode},
  `SetLatitude` {latitude}, `SetLongitude` {longitude}, `SetTimeZone` {timezone} and `SetCountry`
  {country_code, country_name}, read back by `GetZipCode` and friends and in the root item's
  `<itemdata>`. Checked on the 3.3.3 Virtual Director by raw calls. A call missing its parameter
  succeeds and blanks the value. No setter found for `city_name`, 24-hour clock, scale, LED
  colours or keycap finish (`SetCityName`, `SetUse24HourClock`, `SetTopLEDOn`, `SetItemData`
  and others are unknown), so the town is openComposer's own, with the owner, contact details
  and notes (`projects/<uuid>.json` in its data folder). Sunrise and sunset shown are our own
  sunrise-equation figures, not read from the Scheduler.
- Lighting defaults (`lighting_defaults.rs`): Director's project colours (`top_on`…`toggle_off`
  in the root item's data) have no setter, and on the 3.3.3 VD only newer dimmers (light_v2) got
  them when added; a legacy ldz-101 came in with empty paddle LEDs. Rate commands found by raw
  calls on throwaway devices there: `SET_{CLICK,HOLD}_RAMP_RATE_{UP,DOWN}` {RATE} (legacy) and
  `SET_{CLICK,HOLD}_RATE_{UP,DOWN}` {RATE} (light_v2 proxy). light_v2 button colours didn't hold
  without hardware, so they aren't sent. Offered only after `add_driver`, not after a device
  added by `propose_changes`, a swap or a migration.
- Project variables (`add_variable`/`remove_variable`): Director's `AddVariable` {name, type,
  value} answers with the new id; `RemoveVariable` {idvariable} (`DeleteVariable` is unknown).
  Checked on a 3.4.3 controller by raw calls. Director stores any `type` and an empty value, but
  Composer's Variables view crashes on a Number whose value isn't an integer, so the op checks
  values and never sends an empty Number/Float/Boolean. Removal is refused while programming uses
  the variable (what Director does to that programming is unknown). A variable's change event is
  device 100001, event = its id. Through the op path on that controller: a Number added with
  "5" (stored and backed up as 5, id returned), a comment under its change event, removal
  refused while that line existed, then removed. Not tried: Float/Boolean/String values sent as
  string params, Color/Device values (left unset).
  One check (`program::variable_value`) covers a new variable's value and the values lines set
  or test: Number a 32-bit integer, Float finite and stored in plain decimal (`1e3` → `1000`),
  Boolean 1/0 (true/on/yes taken). Open: whether Composer reads a Float as 32-bit (a value past
  ~3.4e38 would then fail in its view; not refused). Run-time arithmetic (`+`, `*`, Random) can
  still take a Number past 32 bits on the controller; that can't be checked up front.
  A variable added in a change can't be referred to in the same change (its id is predicted),
  nor one removed earlier in it: `ops::check_new_variable_refs` refuses both.
- Paddle LEDs (`crates/opencomposer-core/src/light_leds.rs`): colors are `SET_{TOP,BOTTOM}_LED_{ON,OFF}` and
  attachment `SET_LED_ATTACHED`, sent to the physical driver as `SendCommand`, so there's no
  undo. Seen on hardware: one switch color set and restored. Not tried: dimmer writes and
  `SET_LED_ATTACHED`.
- Older keypad LEDs (`crates/opencomposer-core/src/keypad_leds.rs`): read from the item's `<state>`, set with
  `SET_LED_ON`/`SET_LED_OFF` {COLOR, BUTTON_ID} and `SET_FOLLOW_BOUND_COLOR` {FOLLOW, BUTTON_ID},
  sent as `SendCommand`, so there's no undo. Read on real two-button keypads; changed only
  on one with no hardware. Not tried: the three- and six-button ones. There's no UI for it yet.
- Codex agent path is unverified (no Codex on the dev machine).
- Identify (`add_network_binding`) after `add_device` is accepted by Director but didn't bind
  the WB-300 in a test; unverified until checked against a real discovered device.
- Favorites: the UI Configuration agent (`control4_agent_uiconfiguration.c4i`) takes
  `UPDATE_FAVORITES {FILTER}` and `RESET_FAVORITES`, the Identity agent
  `CLEAR_LOCATION_FAVORITES {USERNAME}` (`Op::UiFavorites`, `IdentityUser`); the Virtual Director
  accepted all three (empty success) but keeps no favorites. One room's list isn't an Identity
  location preference: on the EA-1, `GET_LOCATION_PREFERENCES {USERNAME, LOCATION_ID, IDS
  favorites}` answers `<location_preferences/>` for rooms whose favorites the web API lists
  (wallpaper ids in the same read do answer), so `SetFavorites` stays refused.
- Never leave the headless harness running: it takes the MCP port from the real app.

## How things fit (added later)
- Snap One service status (`opencomposer-core/src/service_status.rs`): Statuspage's public
  `summary.json`, cached five minutes, nothing shown on failure, `config.service_status` turns it off.
  `area_of` says which actions lean on which components; the MCP's `run` appends notes to those
  tools' results and errors, the UI shows `ServiceNote` beside them instead. Tests use a fixture
  written by hand (`service_status_fixture.json`), never the live page.
- MCP auth: fixed bearer token, or OAuth sign-in (`opencomposer-mcp/src/oauth.rs`) approved in the app window.
- Driver web tabs (`opencomposer-core/src/webui.rs`): pages from driver packages with a shim that routes their
  `https://<apihost>` traffic through openComposer (controllers' certs are self-signed).
- Drivers come from, in order: the controller, the library (`library.rs`), other connected
  Directors, then `https://drivers.control4.com/<file>` (md5 from the search index checked).
- `.c4i` drivers are added with `c4i_name`, `.c4z` with `c4z_name`.
- Discovery: controllers answer SDDP `*` or their exact type only; only the primary runs a
  Director (`/api/v1/status` says `"director":"connected"`, secondaries `"disabled"`).
- A device with one proxy is named by the proxy (`Project::name_of` / `sole_proxy`): the device
  keeps the driver's generic name, the proxy holds the dealer's.
- New sites/buildings/floors/rooms copy an existing one's `<itemdata>` (`ops::template_for`)
  with a fresh `<tag>`.
- Built-in agents without a driver web tab are driven with `SendToDevice` and the
  agent's own commands (`crates/c4-ops/src/agents.rs`). Scheduler, Advanced Lighting (scenes,
  lights' steps), Announcements, Wake/Sleep room defaults and Push/Email notifications are
  read/write; their ops are in `crates/c4-ops/src/agent_ops.rs` (verified on the Virtual Director).
  Their data is the agent item's `<state>` in the project (`Project::agent_data`), so diffs and
  verification see it; `Op::prepare` fills what a call needs from the predicted project.
  Agents refuse with `<failure>`/`<fail>` replies, which `Director::apply` turns into errors.
  Announcement image URLs keep camera logins: the model masks them (`MASK`) and keeps the raw
  XML out of serde; a changed spec still containing the mask keeps the stored value.
  The Timer agent (`control4_agent_timer.c4i`) was seen from Composer on an OS 3 controller:
  `GetTimers` (its one read without `GET_`), `AddTimer`/`ModifyTimer` (`timeval` in ms),
  `DeleteTimer`, `StartTimer`…; a timer's event id is its own id plus 100000 (expired), 200000
  (started), 300000 (stopped), 400000 (reset), 500000 (paused) or 600000 (resumed). `GetItems`
  is stale until the next `Upload`, so states come from `GetTimers`.
  Agents use `AddItem` type 9 at the project root with `idagent=0`. For built-ins the
  3.3.3 Virtual Director (#86) takes item XML with `devicedata/control`. For a packaged
  DriverWorks agent, Composer on OS 4.3 sends an empty string for `data` and the filename
  in `c4z_name`. Uploading the package and adding the agent are separate operations.
  Advanced Lighting `EDIT_SCENE` takes one of
  `TOGGLE_ID` (65535 = none), `TRACK_MODE` 0/1, `HOLD_RATE_UP`/`HOLD_RATE_DOWN` (ms) or
  `BUTTON_ID` 0 top/1 bottom/2 toggle with `ACTIVE_COLOR`/`INACTIVE_COLOR` `rrggbb` (it answers
  `<success/>` even for names it ignores); `EDIT_MEMBER` takes lowercase `flash`, `ignore_ramp`
  (True/False), `track_level` 0-100, `track_level_tracking` 0-4, `track_color_tracking` 0-2.
  Macros (`control4_agent_macros.c4i`): `GET_MACROS`, `ADD_MACRO {name}` → `<id>`,
  `DELETE_MACRO {id}`, `EXECUTE_MACRO {id}`; a macro's steps are programming under event = its
  id; ids aren't reused (`last_event_id`). Media Sessions: `GET_AGENT_INFO`,
  `SET_UPPER_VOLUME_THRESHOLD {upper_volume_threshold}` (raised to the minimum). Media Scenes is
  `control4_agent_audioscenes.c4i` (`GET_SCENE_LIST`); Access keeps its code as `<code>` in
  `<state>` (masked at parse, `state_tree.rs`); Identity: `GET_USERS`, `GET_USER_PREFERENCES`.
  Media Sessions room groups: `GET_GROUPS`, `CREATE_GROUP {name, rooms "14,71"}` → `<group>`,
  `MODIFY_GROUP {group_id, name, rooms}`, `DELETE_GROUP {group_id}`, errors as
  `<media_groups_error>`; one `MODIFY_GROUP` dropped a room, so approvals read the group back
  (`room_group_landed`). Communication (`control4_agent_videointercom.c4i`): `GET_DEVICES`,
  `GET_DEVICE_LIST`, `GET_GROUPS`, `GET_TIMEOUT`, `CREATE_GROUP {name}`, `DELETE_GROUP {groupId}`;
  device entries hold SIP passwords (masked). `SET_GROUP_DEVICES` crashed the Virtual Director:
  never send it.
  Not done: renaming a macro (no command found), what the tracking codes mean, Media Scenes /
  Access / Identity writes, announcement audio file list (SMB only), notification variable
  encoding (`[Device:Var]`).
- Plan from a proposal (`opencomposer-core/src/proposal.rs`, parser in `crates/c4-proposal`):
  PDF text by position (pdf-extract) → table or "Room: item" reading → driver matching. Loading
  is reviewed cards: clear (new project only, after a backup), then rooms and devices in one
  batch, then ticked connections from the real ports. `approvals::apply_all` maps predicted
  item ids to the ids Director gave (proxies shift them), so one batch can add a room and its devices.
- The light colour wheel sends `SET_COLOR_TARGET` with light_v2's `LIGHT_COLOR_TARGET_*`
  params; not yet sent to a real light.
- The project lives in memory per session (`Session::snapshot`): writes re-read it (`snapshot(true)`).
  Headless sessions fetch on demand and reuse a copy for 30 s without background Uploads.
  Desktop reads use the cached copy. `Session::watch` re-reads every 30 s
  while the session was used in the last 5 min and emits `project-changed` when it differs,
  ignoring encrypted values (Director re-encrypts driver passwords on every Upload).
- Sidecar mode (`crates/c4-director/src/sidecar.rs`, `actions::detect_sidecar`, `detect_sidecar` tool,
  Connect screen): openComposer can run alongside real Composer Pro and reach the owner's own
  controller through Composer's open remote-support session, as another standard client — same
  dealer certificate, same protocol, nothing worked around. While a session is up Composer
  brings up a 10.123.x.y virtual adapter on the PC and relays the controller's ports there, so a
  compatible client on that PC (or via an SSH/port forward to it) reaches the controller at that
  local address. `candidates_from_ifaces` (pure, unit-tested) picks 10.123.x.y interfaces;
  `director_listening` is a plain TCP probe of `<addr>:5021` (read-only, no TLS, no cert). The
  action enumerates interfaces with `if-addrs` and returns candidate `director_addr`s; adding one
  as a Director uses the existing host:port support (c76682c). The web API is derived from the
  same host (`web_api_addr` unset → `split_addr(host)` on 443), as for any forwarded Director.
  Mac-side path: forward the PC's 10.123.x.y:5021 to a local port and add `127.0.0.1:<port>`;
  for the web API forward :443 too and set `web_api_addr` to that local address. Out of scope and
  not done: reading/decrypting Composer's key store or touching the cloud relay's own auth.
  Verified: the probe reaches a real Director through a host:port loopback relay, and detection
  classification by unit test; untestable here — live detection of an actual 10.123 adapter (no
  Composer remote session was available).
- Remote sites (`crates/c4-director/src/reach.rs`, `check_reach` tool): openComposer does not open Control4's
  own remote-access relay. Control4's my.control4.com terms forbid reaching its services "by
  means other than through the interface that is provided by Control4", and its dealer policies
  treat remote-access use as computer access under 18 U.S.C. § 1030. A controller off this LAN is
  reached through an open Composer session (sidecar) or the dealer's own path to the site (site
  VPN, a WireGuard or Tailscale subnet route, an SSH or port forward); a Director at a
  `host:port` and `web_api_addr` already work over any of these. `check_reach` reports which of
  Director (5021), the web API (443) and sysmand (5810) answer over the path, with plain TCP
  connects and no TLS. Verified by unit test (localhost listener) only; no real site path yet.
- Own relay (`crates/c4-relay`, `crates/opencomposer-core/src/relay.rs`, `server/compose.relay.yaml`, tools
  `relay_status`/`relay_enrol`/`relay_unenrol`, `opencomposer-server relay-init`, harness
  `app/examples/relay_live.rs`): an OpenVPN server the dealer runs, with its own CA
  (`Ca::issue_leaf`, server-only/client-only EKUs, never the takeover CA). Enrol (`Op::RelayEnrol`,
  approved) logs in with openComposer's SSH key only (`takeover::key_login`) and pipes
  `relay::install_script` to `sh -s`: a separate client under `/etc/opencomposer-relay` started by
  `/etc/init.d/opencomposer-relay`, linked as `/etc/rc.d/99opencomposer-relay` (Control4's rcS
  runs `/etc/rc.d/* start`; `S99` runlevel links elsewhere), using the controller's own `openvpn`
  (`/control4/bin/openvpn`, 2.0, on OS 3.3.3). Controller `sh` is busybox without `command`: use
  `which`. It never touches `/etc/openvpn`, the `openvpn` service, `raproxyd` or sysmand
  `setupvpnhost`, and uses no Control4 cert, key or service. Unenrol removes it and writes
  `ccd/<cn>` = `disable` (the relay answers AUTH_FAILED and the client exits). The server's
  cipher/TLS lines are pinned for OpenVPN 2.0 clients; see `server_conf` and the relay docs page.
  The client runs in the foreground under a supervisor loop in the init script, as
  `/etc/opencomposer-relay/ocrelay-openvpn` (a link to the controller's openvpn): on the EA-1
  something early in boot SIGTERMs a process named `openvpn` (not Control4's `openvpn stop`), so a
  plain `--daemon` client died at every boot. Verified live on the EA-1 (2026-12-25): install,
  tunnel, Director/sysman/web API/SSH over it, revoke, relay restart, a plain reboot (tunnel back
  by itself ~40 s after boot), uninstall back to the backup. Not yet: an OS update.
- Transport parity: the SOAP side already matches a standard client (`category="composer"`,
  mutual TLS with legacy RSA keys, pinned self-signed cert, NUL-terminated XML — unchanged). For
  the HTTP side, the broker and driver-web-tab clients and `App::http` all send
  `User-Agent: openComposer/<version>` (`opencomposer::USER_AGENT`): an honest identifier, not a
  Composer build string — controllers accept on the cert and route, so the minimal truthful UA is
  enough and we deliberately do not impersonate Composer.
- Certificate discovery (`certs::discover` / `discover_certs` command, Certificate form): offers
  the dealer identity Composer already keeps under its app-data folder
  (`<config_dir>/Control4/Composer/` — `%APPDATA%\Roaming` on Windows, `~/Library/Application
  Support` on macOS) so the owner reuses it instead of exporting by hand. Metadata only (name,
  kind, needs-password) by filename, no file is opened; a `.pem` needs its sibling `.key`. A
  `.p12` (what Composer stores, e.g. `composer.p12`) is password-protected — the owner enters its
  password through the existing NEEDS_PASSWORD flow; we never recover Composer's. Local/UI only,
  not an MCP tool. Most useful running on the same PC as Composer (sidecar).
- Self-update (`updates.rs`, Settings → Updates, `.github/scripts/`): tauri-plugin-updater with a
  minisign key (public half in `tauri.conf.json`, private in repo secrets
  `TAURI_SIGNING_PRIVATE_KEY[_PASSWORD]`; the owner keeps a copy). CI stamps main builds
  `X.Y.Z+<run number>` (dev channel, rolling `dev` release) and tags `X.Y.Z` (latest published
  release); the channel is read from the version, and dev builds compare by that number. The
  `updater-manifest` job writes `latest.json` after all builds. Local builds make no updater
  artifacts, so they need no key. The window checks at launch, before the connect screen (at
  most 5 s), then every 6 h. With `auto_check` on, a found version that isn't skipped downloads
  in the background (`Update::download`; the verified bytes and their version live in
  `updates::Pending`, whose transitions are unit-tested; a newer version replaces it). The
  dialog shows the download, then Restart to update, later or skip (Settings can still install
  a skipped one, downloading on click). A failed download is shown in Settings only. On a
  normal quit `RunEvent::Exit` installs downloaded bytes (`updates.install_on_quit`, on by
  default) with `restart_after_install(false)`, so Windows' NSIS runs without `/R` and doesn't
  relaunch. The app never restarts on its own.
- Cameras (`crates/opencomposer-core/src/cameras.rs`, `crates/c4-ops/src/camera.rs`; tools `camera`/`camera_url`/`set_camera`;
  Properties → Camera / Stream URLs): a camera device has a camera proxy (`camera.c4i`). Seen from
  Composer's Camera Properties and Camera Test on the EA-1:
  - `GET_PROPERTIES` to the proxy answers `<camera_properties>` (address, http/https/rtsp ports,
    use_https, auth required/type, username, password in clear, publicly_accessible,
    snapshot_refresh_rate, aspect ratio and list, dynamic-URL and PTZ flags).
  - `GET_SNAPSHOT_QUERY_STRING` (SIZE_X, SIZE_Y) and `GET_MJPEG_QUERY_STRING` (DELAY = ms between
    frames, SIZE_X, SIZE_Y), params STRING, are passed on to the driver, which answers with a path
    and query. Composer shows `http(s)://<address>:<port>/<that>`. The driver's `modes` capability
    (`SNAPSHOT, MJPEG`) decides whether Get Video URL and the RTSP port are offered.
  - Each Set button, checkbox and list sends one command to the proxy with one STRING param:
    `SET_ADDRESS ADDRESS`, `SET_HTTP_PORT`/`SET_HTTPS_PORT PORT`, `SET_SNAPSHOT_REFRESH_RATE RATE`,
    `SET_PUBLICLY_ACCESSIBLE PUBLICLY_ACCESSIBLE`, `SET_USE_HTTPS USE_HTTPS`,
    `SET_AUTHENTICATION_REQUIRED REQUIRED` (True/False), `SET_AUTHENTICATION_TYPE TYPE`
    (BASIC/DIGEST), `SET_USERNAME USERNAME`, `SET_ASPECT_RATIO RATIO`. Checkboxes and lists send
    as soon as they change. Not seen, named by the same pattern: `SET_RTSP_PORT PORT` (no H.264
    camera here) and `SET_PASSWORD PASSWORD` (needs the password typed).
  - `Op::SetCameraSetting` keeps `before` for undo, never for the password. The password stays in
    the backend; URLs to the assistant are masked and `device_read`/`camera` hide password fields.
- Release notes (`CHANGELOG.md`): **every release gets a `## X.Y.Z — YYYY-MM-DD` section before
  it's tagged**. Rename `## Unreleased` and start a new empty one. The tag's build refuses to run
  without notes (`.github/scripts/release-notes.sh`), and a test checks that the crate's version has
  a section. The section is the GitHub release body (plus the unsigned-build install footer), the
  update dialog's notes (`latest.json` `notes`, no footer), and, built into the app, the "What's
  new" dialog after an update, which lists every version skipped past. Dev builds show
  `Unreleased`. Write for the person using the app: one change per line, lines unwrapped, links
  allowed (they open in the browser).
- OS updates (`crates/c4-updates`, `os_updates`, `start_os_update`): the Update Manager
  agent (`control4_agent_updatemanager.c4i`) reports each device (`GET_DEVICES_STATUS` →
  `device_status` events) and installs a release (`START_UPDATE` with `VERSION` and the
  catalog's `URL`, async, an `Op` like any write) on every device not already on it, then
  reboots them; it answers in `<updateagent>` events, which `UiLog` keeps. Releases come from
  Control4's anonymous catalogs (`Updates2x` to 3.4.3, `Updates2x-experience` 4.0–4.3), asked
  with the controller's full version (`…-res`), as Composer does. Composer asks with the
  controller's identity and Control4 gates some releases; we don't, and the controller fetches
  the release itself. Seen from Composer: the agent refused `START_UPDATE` with "component
  operation in progress" until the controller was rebooted. Not yet sent by openComposer. Not
  done: 2026.x, listed only as `+Composer`.
  The agent's other reads and its events are `c4_updates::manager` (`os_update_status`,
  Backups › System update): read on the 3.3.3 EA-1 while idle, `GET_IS_WIN32` →
  `<runningwindows>0</runningwindows>`, `RESTRICTED_VERSION_CHECK` → `<version/>`, `agent_state`,
  `downloaded_packages`/`updated_packages`, one `device_status` per controller,
  `component_status` with the repository, `versions_available` (USB, none); `GET_UPDATE_INFO`
  pushed nothing while idle. The 3.3.3 Virtual Director's project has no Update Manager agent.
  Progress events during an update are unverified. `REFRESH_COMPONENT_STATUS` and
  `UPDATE_COMPONENTS` are built but not offered (they install on the controller). Touch screen
  firmware has no install of its own: it comes with `START_UPDATE`.
- Log levels (`crates/c4-sysman`, `log_level`): the controller's system manager (sysmand)
  answers one text command per line on TCP 5810, over mutual TLS. Use the site's separate
  System Manager pin when configured, otherwise Director's. Answers end in `OK` or `ERROR`. `log` lists loggers,
  `log <name> <level>` sets one (levels from its own `log help`). Composer's controller
  Logging tab sends the same commands (seen in sysmand's log on a controller we manage). A set
  is an `Op` (`SetLogLevel`, no restore point) read back afterwards; setting `director`
  changes only its program row, not its syslog row (OS 3.4). Not reachable for a Director
  behind a forwarded port. `log <name> add|remove` and sysmand's other commands (reboot,
  daemons) are deliberately not sent.
- System page (`crates/opencomposer-core/src/system.rs`, `crates/c4-sysman/src/sysinfo.rs`, `c4_sysman::SysmanAction`; tools
  `controller_system`/`controller_action`/`controller_net_test`; System tab): everything comes from
  sysmand on 5810 with the Director's identity and pin, no SSH. Read on a 3.3.3 EA-1: `help`,
  `status` (`NAME STATE`: enabled = kept running and started at boot), `procpoll` (`<load>`,
  `<memory>` meminfo, `<procs>` PID/name/RSS, `<cpu>` PID/name/%CPU), `sysinfo` (`<uname>`,
  `<diskfree>` df -k, `<mounts>`, `<memory>`, `<netstat>`, `<ifconfig>`, `<hosts>`, `<procs>` busybox
  ps, `<wireless>`, `<kernel>` dmesg, `<packages>` dpkg -l; entities escaped), `commonname`,
  `uuid`, `servicetag`, `systemversion`, `date`, `time`, `timezone`, `timezones`, `net real`,
  `net director`, `net iface <n> real`, `net test`, `locales`. `tail <file>` streams the file's
  last lines and then each new one until the connection closes; a missing file, or one outside
  `/var/log` (`/etc/...` too), answers `Usage: tail <file>` + `OK`. Services, seen on the 3.3.3
  EA-1 (2026-12-26, on crond): sysmand supervises every enabled daemon. `kill <svc>` = restart
  (its log: "Killing crond", "crond is not running.", "Started crond", new pid in ~4 s);
  `disable` stops it now and keeps it off, boot included; `enable` starts it now and at boot;
  `suspend`/`resume` only SIGSTOP/SIGCONT it (state T, same pid), despite `help` calling them
  stop/start. So Start/Stop/Restart = `enable`/`disable`/`kill`, Pause/Continue =
  `suspend`/`resume` (old `enable_service`/`disable_service` JSON still reads as start/stop);
  `run` then polls `procpoll` for the pid change. Not sent on purpose: `nice`, `shutdown`,
  `restart` (all daemons), `net` writes, `backup`, `snapshot`, `setupvpnhost`, `date`/`time` set.
  `ntpsync`, `timezone` and `reboot` haven't been sent to a controller yet; sysmand itself is refused.
  Only the primary controller (Director's host); secondaries would need their own pins.
- Doctor, network scan, MQTT (`crates/c4-doctor`, `c4-netscan`, `c4-mqtt`; core `doctor.rs`, `netscan.rs`,
  `mqtt.rs`; tools `doctor`/`doctor_export`, `network_scan`, `mqtt_snapshot`/`mqtt_subscribe`/`mqtt_publish`;
  System › Doctor, Network › Network scan / MQTT). Doctor rules are pure functions with unit tests; core
  gathers inputs (reach, sysman `date`/`time`/`timezone` for drift via chrono-tz, `sysinfo`, project,
  Zigbee, driver updates, backups' mtime, approvals, MCP, `latest.json`). The scan is RFC1918 only, at
  most a /22 each, rate-limited TCP connects closed at once, plus ARP and mDNS; vendors from `oui-data`.
  MQTT: the broker is mosquitto on 8883, TLS with `require_certificate`, `cafile`
  `/etc/mosquitto/certs/ca-chain.pem`. Every era's takeover appends our CA there too. mosquitto reads
  `cafile` only at start, and restarting the broker alone left the 3.3 EA-1's Zigbee services (zap,
  zserver2) off the bus until a reboot, so a chain change applies at the next controller restart:
  the takeover's reboot, or the controller restart op (`ControllerAction` reboot). Revert puts the
  original back from a matching backup. Controllers taken over earlier: Settings › Takeover
  (`takeover_health`, `trust_broker` → `Op::BrokerTrust`, then "Restart controller now";
  `mqtt::chain_pending_cmd` tells a chain newer than the running broker by its pid file). OS 4.2+ also wants a JWT (`takeover::stored_signing`), sent
  as the password with our cert's CN as username: unverified. A publish is `Op::MqttPublish`, no undo.
- Driver swap (`crates/c4-ops/src/swap.rs`, `plan_driver_swap`/`apply_driver_swap`, Design → device →
  Swap driver…): moves one device's wiring, same-named settings and name onto a device running a
  different driver. Two approvals: add the new device, then one card that unwires the old, wires
  the new and renames the old "(old)" (kept, not removed). Connections match by role, the class in
  use, name and id (a ported driver's ids can shift: the Sony STR-DN840's HDMI CD is 1004 → 1005).
  Not done: moving programming (listed only) and agent references. The planner's ops equal a
  hand-made swap of the real garage receiver (unit test); the wizard only seen in the UI preview.
- Re-point programming (`crates/c4-ops/src/repoint.rs`, `plan_repoint_programming`/`repoint_programming`,
  Design → device → Re-point programming…): every line acting on a device or its proxies moves to the
  item of another device running the same driver or proxy file (paired by file, in order). One
  `EditCode` per line with `LineSpec::Stored` (the stored `cmdcond` kept, only ids changed: the
  line's device, a variable line's `owneriditem` and `deviceid`/`variableid` mapped by variable
  name, `VNAME:`/`VAR:` in `#!` templates), so undo is the ordinary EditCode undo. Lines that only
  name the device as a value (`DEV:` templates, DEVICE-typed params) are listed, not changed.
- Zigbee (`crates/c4-zigbee` reads the answers, `crates/opencomposer-core/src/zigbee_status.rs` names devices, `zigbee_overview` / `zigbee` tools, Network → Zigbee):
  every controller running a Zigbee server owns a mesh; `GetZservers` lists their device ids and
  each async read (`GetZigbeeMeshInfo`, `GetZigbeeZaps`, `GetAllZigbeeNodes`,
  `GetZigbeeZserverInfo`) is answered by a broadcast `OnZigbee*Changed` event whose `id` param
  names the server, so `Director::zigbee_xml` filters on it. Node ids are the EUI-64 as a
  little-endian u64 in decimal; nodes match devices through their type-3 network bindings.
  Mesh and ZAP answers carry the network and trust-centre keys: `redact_json`/`redact_text`
  blank them before anything leaves the backend (the Hue driver's Lua output prints them too).
  Health verdicts are our own thresholds (`judge`), not Composer's score. Verified read-only on
  the real EA-1 (3 meshes). Permit-join is verified on a 3.4.3 controller (`AllowZigbeeJoin`,
  `timeout`). Remove node, identify AP and ENABLE/DISABLE_ZAP are built but unverified: the 3.3.3 Virtual Director has no Zigbee server.
- Website and screenshots: `site/` is the Astro site, deployed to GitHub Pages by `site.yml`
  (only when the repository variable `SITE_DEPLOY` is `true`). `screenshots.yml` builds the UI,
  serves it on its fixture data (`ui/src/lib/mock.ts`) and runs `.github/scripts/screenshots.mjs`
  (Playwright on macOS): each page in light and dark, framed as a macOS window, plus
  `social.png`. Pull requests that touch `ui/` get them as an artifact; a `v*` tag attaches them
  to the draft release. The README and the site use `releases/latest/download/<page>-<scheme>.png`,
  so they show what the latest published release looks like. A new page in the tour needs a shot
  in `SHOTS` and fixture data that looks real.
- Server: `crates/opencomposer-server` is the windowless build (`cargo build -p opencomposer-server`;
  it depends on opencomposer-core and opencomposer-mcp, never on Tauri). `server/Dockerfile` + `server-image.yml` publish it to GHCR. Sites come from
  `OC_SITES` (JSON); the guide is `site/src/pages/docs/server.astro`. `AccessMode::Bypass` skips every
  approval, `always_ask` batches included; `App::log` also writes each tool call to tracing
  (`opencomposer::activity`) as the server's audit trail.
- Events (`opencomposer-core/src/events.rs`, `App::events`): a typed stream of online/offline,
  Doctor results, Zigbee node and battery changes, sysman services, driver Lua errors and
  finished approvals, published where the data is already read (no polling). The server serves
  it as SSE at `/events` (`opencomposer_mcp::serve_events`); the window doesn't.
- Appearance (`config::Appearance`, Settings › Appearance, `ui/src/lib/appearance.ts` and `theme.ts`):
  the mode is `<html data-theme>`, set before the first paint by `ui/index.html` from
  `window.__OC_APPEARANCE__` (a plugin init script, `commands::appearance_init_script`). Dark
  tokens hang off `:root[data-theme="dark"]`, never `prefers-color-scheme`. Accent shades are
  derived per mode with colord (`theme.ts`, held at WCAG AA, checked by `theme.check.ts` in CI)
  and set inline on `:root`, as are connection colour overrides. Text size is the webview zoom
  (`commands::apply_appearance`); only the browser build uses CSS `zoom`.
- Driver development (`opencomposer-core/src/driver_dev.rs`, Drivers page): projects are folders in
  `config.driver_projects`. New ones only via the user's own `copier`/`uvx copier` and Finite Labs'
  template (AGPL-3.0; never vendored); a Makefile project builds with `make package`, a folder
  with no build is packed by `c4-driver-pack`. Push = `install_driver`, or `update_driver` with
  force when devices run it: on the 3.3.3 Virtual Director the Driver Update agent reloads a
  driver at an equal version (`EVALUATE_DRIVER` says "Versions are equal", `UPDATE_DRIVERS`
  restarts it). Replacing the file alone doesn't reload. Director tells clients nothing when a
  driver calls `C4:FireEvent`, so the event tap (`driver_event_tap`) wraps the driver's `C4`
  over LUA_COMMANDS and prints `[openComposer event] <name>`; it's gone when the driver reloads.
  The Virtual Director has no web API broker (8443 refused), so the upload step of an install
  can't run there. Pull requests: prepared here (branch, commit), opened by the user's click.
- Controller terminal and files (`crates/c4-files`, core `terminal.rs`, `files.rs`, `shell.rs`,
  `ui/src/pages/system/Terminal.tsx`, `Files.tsx`): all over the takeover key (`takeover::key_login`).
  The terminal is a russh PTY (`Ssh::open_shell`), bytes as base64 in `terminal-output` events;
  Approve controllers need `confirmed` once per app run (`CONFIRM_ROOT_SHELL:` error). Files use
  POSIX/BusyBox shell commands, not SFTP: OS 3.x controllers (the EA-1) have no `sftp-server`.
  Writes are `Op::ControllerFile` through `approvals::propose`; `c4_files::apply` keeps what it
  replaces in `backups/controller-files/<director>/` and fills `kept`, which undo restores
  (`FileChange::undo`, own copies only). `write_refusal` blocks /dev, /proc, /sys, /boot, SSH key
  folders and network mounts; links are resolved first. `controller_shell` is `Op::ControllerShell`
  via `approvals::propose_run` (`Ask::EvenFromUi`, like Lua); `c4_files::command::read_only` is the
  no-card allowlist and `refusal` blocks flash tools and block devices.
- Speed test (`crates/opencomposer-core/src/speedtest.rs`, `speed_test` tool, Network › Speed test, Settings ›
  Speed test): to the controller, latency is 10 timed TCP connects to Director's port over the site's route;
  throughput is `head -c 16M /dev/zero` down and `wc -c` up over the takeover key login (both pass
  `c4_files::command::read_only`), 10 s cap each way, latency only without the key. The internet: 4 parallel
  HTTP streams for 10 s each way (first second left out of the download) against `config.speed_test`
  (Cloudflare `__down`/`__up` by default, OVH download-only, or the person's own URLs). The last 30 runs per
  site are kept in `speedtests/<director id>.json` in the data folder. Not yet run against a real controller.
- Wi-Fi against Zigbee (`crates/c4-netscan/src/wifi.rs`, core `wifi.rs`, `wifi_channels` tool, Network › Wi-Fi):
  macOS `system_profiler SPAirPortDataType -json` (names come back `<redacted>` without Location access;
  channel, width and dBm are always there; checked on macOS 26), Windows `netsh wlan show networks
  mode=bssid` (parsed by shape, not labels; Windows 11 wants Location on), Linux `nmcli -t`, else `iw dev <if>
  scan dump`. Percentages become dBm as `p/2 - 100`. A 20 MHz network fills ±11 MHz; a 40 MHz one adds 20 MHz
  above (primaries 1-4), below (10-14) or both (5-9, the OS doesn't say which); Zigbee channel k is
  2405+5(k-11) ±1. "Overlaps" is inside that span, "next to" within 3 MHz past it and only said for networks at -60 dBm or stronger; under -85 dBm doesn't count.
  Zigbee channels come from `zigbee_overview_of`. Only the macOS path has been run on real air.
- LAN terminal (`crates/opencomposer-core/src/lan_terminal.rs`, `telnet.rs`, `ui/src/pages/network/LanTerminal.tsx`,
  actions `lan_terminal_*`, UI only): SSH with russh and `c4_takeover::ssh::preferred()`, host keys checked
  against `known_hosts.json` (SHA256 fingerprints; `HOST_KEY_UNKNOWN:`/`HOST_KEY_CHANGED:` errors carry JSON
  for the window's prompt), password then keyboard-interactive. Saved logins: password in the OS keyring
  (`openComposer` / `lan-login:<user>@<host>:<port>`), host and user in `lan_logins.json`. Telnet answers
  ECHO/SGA/BINARY/TTYPE/NAWS and echoes locally when the server doesn't. A host that is a saved site's
  controller goes through `terminal::root_shell_gate` and the takeover key, never telnet. Not yet run
  against a real device.
