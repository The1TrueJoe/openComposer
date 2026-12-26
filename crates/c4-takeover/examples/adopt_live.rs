//! Prove a CA folder yields a client identity a real controller accepts.
//!
//!   cargo run -p c4-takeover --example adopt_live -- <ca-folder> <host>
//!
//! Finds the CA in the folder (by content), issues a Composer client cert under it, and
//! makes a read-only connection to the controller — the same thing the app's "Adopt a CA
//! folder" does, minus storing the identity. Writes nothing to the controller. It only
//! succeeds if the controller already trusts that CA.

use c4_takeover::ca::Ca;
use c4_director::Director;
use control4_soap::soap::Identity;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().ok_or("usage: adopt_live <ca-folder> <host>")?;
    let host = args.next().ok_or("usage: adopt_live <ca-folder> <host>")?;

    let ca = Ca::from_dir(std::path::Path::new(&folder))?;
    println!("found CA: {}", ca.common_name());
    let issued = ca.issue_composer("Composer_openComposer")?;
    // Debug aid: OC_DUMP=/tmp/leaf writes the minted cert/key so the TLS handshake can be
    // checked with openssl s_client independently of the app stack.
    if let Ok(prefix) = std::env::var("OC_DUMP") {
        std::fs::write(format!("{prefix}.cert.pem"), &issued.cert_pem)?;
        std::fs::write(format!("{prefix}.key.pem"), &issued.key_pem)?;
        println!("wrote {prefix}.cert.pem / {prefix}.key.pem");
    }
    let id = Identity::from_pem(issued.cert_pem.as_bytes(), issued.key_pem.as_bytes())?;

    let t = std::time::Instant::now();
    let d = Director::connect(&host, &id, None).await?;
    println!(
        "connected to {host}: {} {} (dialect {}) fp {}… in {:?}",
        d.info.name,
        d.info.version,
        d.info.verified_version,
        &d.info.server_fingerprint[..16],
        t.elapsed()
    );
    let s = c4_ops::snapshot::Snapshot::read(&d).await?;
    println!("read-only snapshot: {} items, {} connections", s.project.items.len(), s.project.bindings.len());
    println!("OK: the controller accepts a client certificate minted from this folder's CA");
    Ok(())
}
