# c4-demo

A pretend Director for a house that doesn't exist: the Juniper House sample project, and a
c4soap server that answers for it over an in-memory stream. A client connects to it the way
it connects to a controller (TLS, then `GetVersionInfo`, `Upload`, `GetItems`…), so everything
built on the Director protocol runs against it unchanged, with nothing on the network.

What it is not: a Director. It answers reads from the sample project and keeps a few live
values (light levels, a thermostat's setpoints) that commands change. Project changes
(`AddItem`, `SetItemName`, `AddCodeItem`…) are answered with success and not stored: a client
that wants edits to stick keeps its own copy of the project (openComposer predicts every change
onto its copy).

```rust,no_run
# async fn demo() {
let stream = c4_demo::Demo::new().open();
// Hand `stream` to c4_soap::soap::Connection::connect_over with any client identity,
// e.g. c4_demo::client_identity().
# }
```

Every name, address and driver in the sample house is made up.
