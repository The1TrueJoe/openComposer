//! Exercise openComposer's relay against a real controller and a throwaway relay, step by step.
//! A test harness, not a shipped feature; every detail comes from the arguments.
//!
//!   relay_live init   <relay dir> <public host[:port]>   write a relay folder (relay::init)
//!   relay_live key    <host> <mac> <key file>             install a test SSH key with the app's
//!                                                         own root login (no password typed)
//!   relay_live script <relay dir> <director id> <out dir> issue a client cert and write
//!                                                         install.sh / uninstall.sh
//!   relay_live client <relay dir> <director id> <out dir> issue a client cert and write a plain
//!                                                         client folder (ca, cert, key, relay.conf)
//!   relay_live run    <host> <key file> <script>          pipe a script to `sh -s`, print its output
//!   relay_live exec   <host> <key file> <command>         run one command, print its output
//!   relay_live unkey  <host> <key file>                   remove the test key, log in again to check
//!
//! The scripts are what `Op::RelayEnrol` / `Op::RelayUnenrol` pipe to `sh -s`.

use std::path::Path;

use c4_relay::Endpoint;
use c4_takeover::ca::{Ca, LeafRole};
use c4_takeover::ssh;
use opencomposer_core::{config, state, takeover};

const KEY_TAG: &str = "openComposer-relaytest";

fn arg(args: &[String], i: usize, what: &str) -> anyhow::Result<String> {
    args.get(i).cloned().ok_or_else(|| anyhow::anyhow!("missing {what}"))
}

fn write_private(path: &Path, text: &str) -> anyhow::Result<()> {
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str).unwrap_or_default() {
        "init" => {
            let dir = arg(&args, 1, "relay dir")?;
            let endpoint = Endpoint::parse(&arg(&args, 2, "public host")?)?;
            let out = opencomposer_core::relay::init(Path::new(&dir), &endpoint).map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("{}", out["note"].as_str().unwrap_or_default());
        }
        "key" => {
            let host = arg(&args, 1, "host")?;
            let mac = arg(&args, 2, "mac")?;
            let keyfile = arg(&args, 3, "key file")?;
            let app = state::App::new(config::Paths::resolve()?);
            let session = takeover::root_login(
                &takeover::Prog::new(&app, &host),
                &host,
                c4_dialect::TakeoverEra::Derived,
                None,
                Some(mac),
                &None,
                &None,
                None,
            )
            .await
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let (private_pem, public_line) = ssh::generate_keypair(KEY_TAG).map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let (s, pk) = (session.clone(), public_line.clone());
            tokio::task::spawn_blocking(move || ssh::install_authorized_key(&s, &pk)).await?.map_err(|e| anyhow::anyhow!(e.to_string()))?;
            write_private(Path::new(&keyfile), &private_pem)?;
            let check = tokio::task::spawn_blocking(move || ssh::Ssh::new(host, "root", ssh::Auth::KeyPem(private_pem)).run("id", true))
                .await?
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            println!("test key installed and works: {}", check.trim());
        }
        "client" => {
            // A plain client folder (what the install script writes on a controller), for a test
            // client on any machine: `openvpn --cd <out dir> --config relay.conf`.
            let dir = Path::new(&arg(&args, 1, "relay dir")?).to_path_buf();
            let director = arg(&args, 2, "director id")?;
            let out = Path::new(&arg(&args, 3, "out dir")?).to_path_buf();
            let info: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("relay.json"))?)?;
            let endpoint: Endpoint = serde_json::from_value(info["endpoint"].clone())?;
            let ca = Ca::adopt(&std::fs::read_to_string(dir.join("ca.crt"))?, &std::fs::read_to_string(dir.join("ca.key"))?)?;
            let tag = uuid::Uuid::new_v4().simple().to_string();
            let cn = c4_relay::client_cn(&director, &tag[..8]);
            let leaf = ca.issue_leaf(&cn, LeafRole::Client)?;
            std::fs::create_dir_all(&out)?;
            std::fs::write(out.join("ca.crt"), ca.cert_pem())?;
            std::fs::write(out.join("client.crt"), &leaf.cert_pem)?;
            write_private(&out.join("client.key"), &leaf.key_pem)?;
            std::fs::write(out.join("relay.conf"), c4_relay::client_conf(&endpoint))?;
            println!("{cn}");
        }
        "script" => {
            let dir = Path::new(&arg(&args, 1, "relay dir")?).to_path_buf();
            let director = arg(&args, 2, "director id")?;
            let out = Path::new(&arg(&args, 3, "out dir")?).to_path_buf();
            let info: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("relay.json"))?)?;
            let endpoint: Endpoint = serde_json::from_value(info["endpoint"].clone())?;
            let ca = Ca::adopt(&std::fs::read_to_string(dir.join("ca.crt"))?, &std::fs::read_to_string(dir.join("ca.key"))?)?;
            let tag = uuid::Uuid::new_v4().simple().to_string();
            let cn = c4_relay::client_cn(&director, &tag[..8]);
            let leaf = ca.issue_leaf(&cn, LeafRole::Client)?;
            std::fs::create_dir_all(&out)?;
            write_private(&out.join("install.sh"), &c4_relay::install_script(&endpoint, ca.cert_pem(), &leaf.cert_pem, &leaf.key_pem))?;
            write_private(&out.join("uninstall.sh"), &c4_relay::uninstall_script())?;
            println!("{cn}");
        }
        "run" | "exec" => {
            let host = arg(&args, 1, "host")?;
            let pem = std::fs::read_to_string(arg(&args, 2, "key file")?)?;
            let what = arg(&args, 3, "script or command")?;
            let script = if args[0] == "run" { Some(std::fs::read(&what)?) } else { None };
            let out = tokio::task::spawn_blocking(move || {
                let s = ssh::Ssh::new(host, "root", ssh::Auth::KeyPem(pem));
                match script {
                    Some(bytes) => s.put_stream(&bytes, "sh -s"),
                    None => s.run(&what, false),
                }
            })
            .await?
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            print!("{out}");
        }
        "unkey" => {
            let host = arg(&args, 1, "host")?;
            let private_pem = std::fs::read_to_string(arg(&args, 2, "key file")?)?;
            let pem = private_pem.clone();
            let h = host.clone();
            tokio::task::spawn_blocking(move || {
                ssh::Ssh::new(h, "root", ssh::Auth::KeyPem(pem)).run(
                    &format!("for f in \"$HOME/.ssh/authorized_keys\" /etc/.ssh/authorized_keys; do [ -f \"$f\" ] && sed -i '/{KEY_TAG}/d' \"$f\"; done; true"),
                    true,
                )
            })
            .await?
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            let still = tokio::task::spawn_blocking(move || ssh::Ssh::new(host, "root", ssh::Auth::KeyPem(private_pem)).ok()).await?;
            anyhow::ensure!(!still, "the test key still logs in");
            println!("test key removed; it no longer logs in");
        }
        other => anyhow::bail!("mode must be init, key, client, script, run, exec or unkey, got `{other}`"),
    }
    Ok(())
}
