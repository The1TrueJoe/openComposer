# Contributing

Bug reports, ideas and pull requests are welcome. Please [open an issue](https://github.com/The1TrueJoe/openComposer/issues/new/choose) first for anything big. [CLAUDE.md](CLAUDE.md) explains how the code fits together and the rules it follows.

## Adding an action

An action is anything the app's pages or an MCP client can ask for: a read, a change, a check. Each one is defined once, in `register` in [`crates/opencomposer-core/src/registry.rs`](crates/opencomposer-core/src/registry.rs). Write the function that does the work (in `actions.rs` or the module it belongs to), then add one entry:

```rust
r.add(
    Def::<FindArgs>::new("find_items")
        .ui(Site)
        .tool(ReadOnly, "Find items by name, driver file name or room name.")
        .summary(|a| format!("“{}”", a.query)),
    run!(|app, a, _via| actions::find_items(&app, a).await),
);
```

- **Arguments:** the type in `Def::<T>`. A tool's arguments derive `Deserialize` and `JsonSchema`, and their doc comments are what the model reads. Use `Def::bare` for an action without arguments.
- **The app:** `.ui(Site)` if a page pinned to one site may call it, `.ui(Server)` if it is about this computer or the whole server. Use `.ui_defaults(..)` when no arguments mean the defaults, `.logged()` when it changes something or writes a file, and `.server_args(&["path"])` for arguments a site's page must leave out.
- **MCP:** `.tool(hints, description)`, where hints is `ReadOnly`, `Writes` or `Destructive`. `.summary` is the activity log's line for a call. Leave `.tool` out, and use `r.add_ui`, for an action only the app offers, and say what it does with `.does(ReadOnly | Writes | Destructive)` instead. Every action says it in one of the two places, and a test fails if one doesn't; when in doubt, it `Writes`, since menus grey out writes on a read-only controller.
- **The handler:** `run!(|app, a, via| …)` is an async body that returns `AppResult<Value>`. Pass `via.source()` to anything that proposes a change, so the approval card names who asked. Check `via.is_mcp()` for what an MCP client must not get, such as a file path or a password.

That is all the registration there is: the app's `action` command, the scope checks and the MCP tools come from the entry. Two generated files have to agree with it, and tests on CI say so when they don't:

- `ui/src/api/actions.gen.ts`, the names `action()` and the mock are typed against, and `ACTION_INFO`: each action's scope, whether it is logged, what it does (read, write or destructive) and whether it is an MCP tool, for menus that grey out what a page may not do.
- `crates/opencomposer-mcp/snapshots/tools.json`, the tool list every MCP client sees. A new tool, or a changed description or argument, changes it on purpose.

Rewrite both with `OC_UPDATE_SNAPSHOT=1 cargo test -p opencomposer-core -p opencomposer-mcp` and commit them. Then add the action to the browser mock's `act` in `ui/src/lib/mock.ts`, so `npm run dev` can show it.
