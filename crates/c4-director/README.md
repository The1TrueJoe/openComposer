# c4-director

A client for a Control4 controller's Director, over the same c4soap protocol and mutual TLS
as Composer: connect, read the project, follow the events Director pushes, and send calls.
It knows the project model (`c4-project`) but nothing of openComposer's changes, approvals or
agents.

You need a client certificate the controller trusts. The controller's own certificate is pinned
by SHA-256: pass `None` the first time, then keep `director.info.server_fingerprint` and pass it
on every later connect.

## Features

All on by default. For the client alone:

```toml
c4-director = { git = "https://github.com/The1TrueJoe/openComposer", default-features = false }
```

- `discovery`: SDDP discovery of devices on the network.
- `reach`: which of a controller's services answer from here.
- `updates`: the Driver Update and Update Manager agents' calls (adds an HTTP client and zip).
- `zwave`: the Z-Wave agent's calls and pushes.

## Use

```rust,no_run
use c4_director::Director;
use c4_project::{ItemKind, Project};
use control4_soap::devicecommand::DeviceCommand;
use control4_soap::soap::{Call, Identity};

async fn example(cert: &[u8], key: &[u8], pin: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    // Connect. Keep the fingerprint to pin it next time.
    let identity = Identity::from_pem(cert, key)?;
    let director = Director::connect("192.168.1.50", &identity, pin).await?;
    println!("{} on {}, pin {}", director.info.name, director.info.version, director.info.server_fingerprint);

    // List the devices, by the names Composer shows.
    let project = Project::parse(&director.upload().await?)?;
    for item in project.items.values().filter(|i| i.kind == ItemKind::Device) {
        println!("{:>5}  {}", item.id, project.name_of(item.id));
    }

    // Follow what Director pushes (variable changes, driver UI messages, Zigbee answers).
    let mut events = director.conn.events();
    tokio::spawn(async move {
        while let Ok(e) = events.recv().await {
            if e.name == "OnVariableChanged" {
                println!("{} {:?}", e.name, e.param("iddevice"));
            }
        }
    });

    // Send a command a light's proxy knows. This changes the house: send only what you mean to.
    let light = 42;
    director
        .send_calls(vec![Call::new("SendToDevice").num("iddevice", light).xml("data", DeviceCommand::new("ON"))])
        .await?;
    Ok(())
}
```

Reads that change nothing have their own methods (`catalog`, `item_state`, `live_variables`,
`agent_read`, `device_read` and others). Every change goes through `send_calls`; a caller that
acts for someone else should have them approve it first.

`c4-site` holds a controller's address, pins and access mode, and connects it.
