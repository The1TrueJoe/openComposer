//! Drive the app's REAL takeover against a controller headlessly — the exact code path
//! behind the "Set up access" button — then verify the result. A test harness, not a
//! shipped feature; every controller detail comes from the arguments.
//!
//!   cargo run -p opencomposer --example do_takeover -- login    <host> <mac>
//!   cargo run -p opencomposer --example do_takeover -- takeover <host> <mac>
//!   # (box reboots; wait for it to come back)
//!   cargo run -p opencomposer --example do_takeover -- verify   <host>
//!
//! `login` exercises `root_login` read-only (no account, no writes): proves SSH and root.
//! `takeover` loads the app's stored CA, appends it to the controller's client-CA chain over
//! in-process SSH, reboots, mints a client cert under that CA and stores it as the app
//! identity. `verify` mints a fresh cert under the same CA and makes a read-only connection —
//! proving the controller now trusts openComposer-signed certs, i.e. the app will connect.

use c4::{Director, Identity};
use opencomposer::{config, state, takeover};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let host = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: do_takeover <login|takeover|verify> <host> [mac]"))?;

    let app = state::App::new(config::Paths::resolve()?);

    match mode.as_str() {
        "takeover" => {
            let mac = args
                .next()
                .ok_or_else(|| anyhow::anyhow!("takeover needs the controller MAC: do_takeover takeover <host> <mac>"))?;
            let p = takeover::Params {
                host: host.clone(),
                os_version: "3.3.0".into(), // OS 3.x -> Derived era (MAC-derived SSH)
                account_email: None,
                account_password: None,
                dealer_password: None,
                mac: Some(mac),
                reboot: true,
                mqtt: false,
            };
            println!("running real takeover against {host} (appends the app CA, reboots)…");
            let r = takeover::run(&app, p)
                .await
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("TAKEOVER REPORT:\n{r:#?}");
        }
        "verify" => {
            let ca = takeover::load_or_generate_ca(&app)
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("app CA: {}", ca.common_name());
            let issued = ca
                .issue_composer("Composer_openComposerVerify")
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let id = Identity::from_pem(issued.cert_pem.as_bytes(), issued.key_pem.as_bytes())?;
            let d = Director::connect(&host, &id, None).await?;
            println!(
                "CONNECTED to {host}: {} {} (dialect {}) fp {}…",
                d.info.name,
                d.info.version,
                d.info.verified_version,
                &d.info.server_fingerprint[..16.min(d.info.server_fingerprint.len())]
            );
            let s = d.snapshot().await?;
            println!(
                "read-only snapshot: {} items, {} connections",
                s.project.items.len(),
                s.project.bindings.len()
            );
            println!("OK: the controller trusts openComposer-minted certs — the app will connect.");
        }
        "login" => {
            // Read-only: exercise the real `root_login` (login-first, no account) and run a
            // harmless command. Proves SSH is reachable and root works — no writes, no reboot.
            let mac = args.next();
            let session = takeover::root_login(
                &host,
                c4::dialect::TakeoverEra::Derived,
                None,
                mac,
                &None,
                &None,
            )
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let out = tokio::task::spawn_blocking(move || session.run("id; uname -sr", true))
                .await?
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("ROOT LOGIN OK (no Control4 account used):\n{out}");
        }
        other => anyhow::bail!("mode must be `takeover`, `verify` or `login`, got `{other}`"),
    }
    Ok(())
}
