# Driver swap wizard (design)

Replace one device with a device that runs a different driver, and carry over what pointed at
the old one: connections, room placement and name, properties, programming and agent
references. Show the mapping before anything is sent, and let the owner fix it.

`update_driver` can't do this: it swaps the file for every device that uses the *same* driver,
through the Driver Update agent. A swap moves one device to a *different* driver: an IR `.c4i` to
an IP `.c4z`, one manufacturer's driver to another's, or a community driver to a certified one.
Director gives the new device a new id, new proxies and its own connection ids.

## Worked case: Sony STR-DN840, `receiver_Sony_DN840.c4i` to `sony_strdn840.c4z`

The new driver's README says its connections were ported from the `.c4i`. Most ids do match, but
mapping by id would still be wrong for two of them:

| id | old (`.c4i`) | new (`.c4z`) | mapping |
|---|---|---|---|
| 1 | IR Sensor (IR_OUT) | none | **drop**: an IP driver has no IR input. Free the controller's IR port. |
| 1000-1003 | BD, DVD, GAME, SAT/CATV | same | same id |
| 1004 | **CD** (HDMI) | **VIDEO** | old 1004 to new **1005** (by name) |
| 1005 | **VIDEO** | **SA-CD/CD** | old 1005 to new **1004** (by name) |
| 2000 | TV Out | Main Zone Video Out | same id (one HDMI output on each side) |
| 3003-3008 | audio ins, AM/FM antenna | same (names differ: CD/SA-CD/CD, AM/AM Antenna) | same id |
| 7000 | TV Out Video End-Point (VIDEO_SELECTION) | Main Zone Room Selection (+AUDIO_SELECTION, AUDIO_VOLUME) | same id. The new one also selects audio, so the room's audio path changes. |
| none | | 4000 audio out, 3009-3011 hidden source inputs, 5002-5004 proxies | new: auto-bound or not needed |

So the matcher works by meaning, not by id:

1. Same id, same role (consumer/provider), overlapping classes, and a similar name: confident.
2. Otherwise, same normalised name ("SA-CD/CD" ~ "CD", "AM Antenna" ~ "AM") with the same role
   and an overlapping class: suggested, and shown as a suggestion.
3. Same role and class, and only one candidate: weak, shown as a question.
4. Nothing: listed as "will be dropped" with what is on the other end.

## What carries over, and what openComposer can already do

| Thing | Where it lives | Op today | Gap |
|---|---|---|---|
| Room, position, name | item parent, proxy name (`name_of`/`sole_proxy`) | `AddDevice`, `MoveItem`, `RenameItem` | The new proxies only exist after Director creates them. |
| Connections | `Project.bindings` and `Catalog` `ConnectionDef` | `RemoveConnection`, `AddConnection` | `check_connections` needs the new device in the catalog, so this has to happen after a re-read. |
| Properties | `Item.properties`, catalog schema | `SetProperty` | Map by name; usually nothing to carry from IR to IP. The wizard asks for the new required ones, e.g. Receiver IP Address. |
| Network identity | `network_bindings` | `AddNetworkBinding` (`device: 0` chains) | Fine. |
| Events *on* the old device | programming key `device:event` | `AddCode` on the new key, `RemoveCode` | No edit or move across keys: re-add every line, keeping enabled state and comments. |
| Commands and conditionals *to* the old device | `CodeItem.device` anywhere | `RemoveCode` + `AddCode`/`AddConditional` | Same. Map command names through the proxy: receiver proxy commands (ON, SET_INPUT, PULSE_VOL_UP...) are standard across drivers. SET_INPUT parameters carry binding ids, so they go through the connection map. |
| Variables used in conditionals | `Project.variables` | via `AddConditional` | Map by name and type; flag the ones that don't match. |
| Agent references | Wake/Sleep `WakeMedia.source`, push `Attachment.owner`, announcement targets | `agent_ops` modify ops | `RemoveItem`'s predict doesn't clean these up today either. |
| Room Watch/Listen lists, hidden lists | web API (`broker.room_media`), read-only | none | Show them as "check after the swap". Director rebuilds the media lists from the connections. |

## Applying it

New device ids, proxies and connection definitions only exist once Director has added the
device, so this can't be a single approval. Instead it is a *plan* run in phases, each phase an
ordinary approval with its own restore point:

1. **Add**: install the driver if needed, then `AddDevice` in the old device's room, plus network
   identity and required properties. Re-read.
2. **Rewire**: resolve the plan against the re-read catalog. One approval holds: remove the old
   bindings, add the mapped ones, move the programming (remove + re-add), update agent
   references, rename the new proxy to the old one's dealer name, and rename the old device to
   "<name> (old)".
3. **Retire** (separate, optional): `RemoveItem` the old device once the owner has checked the
   new one. Until then the old device stays in the project, disconnected and renamed, so going
   back is phase 2's restore point, not a rebuild.

The plan is a pure function in `crates/c4` (`swap::plan(project, catalog, old, new_defs) ->
SwapPlan`), unit-tested the way `scenes.rs` is. The app turns each phase into ops. New code
needed:

- `SwapPlan { connections: Vec<Mapping>, properties, code: Vec<CodeMove>, agents, dropped,
  questions }`, where every `Mapping` has a confidence and a reason.
- A way to resume a plan after phase 1: keep the plan in the session keyed by the new device id,
  and have phase 2 resolve against `snapshot(true)`. This is the general "later change" step that
  new-If lines also need (CLAUDE.md, Programming).
- Re-adding a code line exactly: `views::code_lines` already parses lines back to commands; it
  also needs to keep the enabled state, comments and nested blocks, in order.

## Seeing it

One screen, built from the existing pieces:

- **Mapping board**: old device's connections on the left, new device's on the right, and what
  each one connects to on the outside (TV, Apple TV, room). Lines between them are coloured by
  confidence; a dropped connection ends in a red stub; a suggestion is dashed until accepted.
  Drag to remap. Built on `DiffGraph.tsx`'s SVG layout and `lib/connections.ts`'s `candidates`
  (which already knows compatible endpoints by role, class and free input).
- **Programming list**: every line that moves, old to new, using `DiffView`'s `CodeDiff`, with
  unmappable commands highlighted.
- **Checks**: what can't be carried (room lists, IR port freed, new required properties).
- Then the normal approval cards per phase, so the semantic diff and restore points work as they
  do for any other change.

MCP gets the same thing as tools: `plan_driver_swap` (read-only, returns the plan) and
`apply_driver_swap` (proposes the next phase). The agent can then build or adjust a plan, and the
owner still approves each phase on a diff.

## Open questions

- Should "retire" keep the old device in the project as an inert placeholder by default, or
  remove it once phase 2 is approved?
- Combo drivers that repeat their proxies' connection ids (CLAUDE.md, Known gaps): map at proxy
  level.
- Composer's own "Identify" / SDDP flow for the new device: add the network binding in phase 1,
  or prompt after phase 2?
