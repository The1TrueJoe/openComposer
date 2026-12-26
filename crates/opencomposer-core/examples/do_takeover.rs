//! Drive the app's REAL takeover against a controller headlessly — the exact code path
//! behind the "Set up access" button — then verify the result. A test harness, not a
//! shipped feature; every controller detail comes from the arguments.
//!
//!   cargo run -p opencomposer-core --example do_takeover -- login    <host> <mac>
//!   cargo run -p opencomposer-core --example do_takeover -- takeover <host> <mac>
//!   # (box reboots; wait for it to come back)
//!   cargo run -p opencomposer-core --example do_takeover -- verify   <host>
//!
//! `login` exercises `root_login` read-only (no account, no writes): proves SSH and root.
//! `takeover` loads the app's stored CA, appends it to the controller's client-CA chain over
//! in-process SSH, reboots, mints a client cert under that CA and stores it as the app
//! identity. `verify` mints a fresh cert under the same CA and makes a read-only connection —
//! proving the controller now trusts openComposer-signed certs, i.e. the app will connect.

use c4_director::Director;
use control4_soap::soap::Identity;
use opencomposer_core::{config, state, takeover};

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
            let s = c4_ops::snapshot::Snapshot::read(&d).await?;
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
                &takeover::Prog::new(&app, &host),
                &host,
                c4_dialect::TakeoverEra::Derived,
                None,
                mac,
                &None,
                &None,
                None,
            )
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let out = tokio::task::spawn_blocking(move || session.run("id; uname -sr", true))
                .await?
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("ROOT LOGIN OK (no Control4 account used):\n{out}");
        }
        "keytest" => {
            // Prove durable key access end to end on real hardware, then clean up: generate a
            // key, log in with a password, install the pubkey, log in again with ONLY the key,
            // and remove the test key. Leaves the controller as found.
            use c4_takeover::ssh;
            let mac = args.next();
            let (priv_pem, pub_line) =
                ssh::generate_keypair("openComposer-keytest").map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("generated {}", pub_line.split_whitespace().take(2).collect::<Vec<_>>().join(" "));
            let session = takeover::root_login(
                &takeover::Prog::new(&app, &host),
                &host,
                c4_dialect::TakeoverEra::Derived,
                None,
                mac,
                &None,
                &None,
                None,
            )
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            {
                let (s, pk) = (session.clone(), pub_line.clone());
                tokio::task::spawn_blocking(move || ssh::install_authorized_key(&s, &pk))
                    .await?
                    .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            }
            println!("installed pubkey into $HOME/.ssh/authorized_keys");
            let keyout = {
                let host = host.clone();
                tokio::task::spawn_blocking(move || {
                    ssh::Ssh::new(&host, "root", ssh::Auth::KeyPem(priv_pem)).run("id", true)
                })
                .await?
                .map_err(|e| anyhow::anyhow!(e.to_string()))?
            };
            println!("KEY LOGIN OK (no password used):\n{keyout}");
            tokio::task::spawn_blocking(move || {
                session.run(
                    "for f in \"$HOME/.ssh/authorized_keys\" /etc/.ssh/authorized_keys; do \
                       [ -f \"$f\" ] && sed -i '/openComposer-keytest/d' \"$f\"; done; true",
                    true,
                )
            })
            .await?
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("cleaned up the test key — controller left as found");
        }
        other => {
            anyhow::bail!("mode must be `login`, `keytest`, `takeover` or `verify`, got `{other}`")
        }
    }
    Ok(())
}
