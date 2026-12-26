//! Prove the in-process SSH transport against a real controller — no sshpass/plink.
//!
//! Derives the MAC-based root password (or takes one), logs in, and runs a read-only
//! command. Nothing is written or rebooted.
//!
//!   cargo run -p c4-takeover --example ssh_live -- <host> <mac|-> [password]
//!
//! e.g. cargo run -p c4-takeover --example ssh_live -- 192.168.1.50 00:0F:FF:00:00:01

use c4_takeover::{authderive, ssh};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let host = args.first().cloned().unwrap_or_else(|| "192.168.1.50".into());
    let mac = args.get(1).filter(|m| *m != "-").cloned();
    let explicit_pw = args.get(2).cloned();

    let pw = explicit_pw
        .or_else(|| mac.as_deref().and_then(authderive::derive_root_pw))
        .expect("need a MAC to derive from, or an explicit password");

    let s = ssh::Ssh::new(&host, "root", ssh::Auth::Password(pw));
    println!("connecting to {host} (in-process russh, no helper)…");
    match s.run("id; uname -sr; echo chain:; ls -1 /etc/openvpn/clientca-prod.pem /opt/control4/etc/ssl/clientca-prod.pem 2>/dev/null; true", true) {
        Ok(out) => {
            println!("--- OK ---\n{out}");
        }
        Err(e) => {
            eprintln!("FAILED: {e}");
            std::process::exit(1);
        }
    }
}
