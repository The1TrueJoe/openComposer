# c4-site

The controllers a program may reach, and how: each site's address, pinned certificates and
access mode, the sites file they come from, and connecting to a site's Director and web API.
openComposer's app and its container server both use it; a separate program can too.

A site's certificate is pinned the first time it connects; after that a different certificate
is refused. Save the site when a pin was learned (`Site::learn_pin` returns true, or the
fingerprint changed after `Sessions::get`).

The access mode is recorded here, not enforced: `read_only`, `approve`, `auto` or `bypass`.
Check `AccessMode::allows_writes` before sending a change.

System Manager (port 5810) uses the Director pin by default. If it serves a separate
certificate, verify its SHA-256 fingerprint independently and set `sysman_fingerprint`
on that site in the sites file or local config while the app is stopped. Use 64 lowercase
hex digits without separators. A mismatch fails the connection. Remove the field to
use the Director pin again. This setting covers both diagnostics and maintenance.

## Sites file

```json
{
  "sites": [
    { "id": "smith", "name": "Smith residence", "host": "10.20.0.11", "mode": "bypass" },
    { "id": "lake-cabin", "name": "Lake cabin", "host": "cabin-core3.vpn.example", "mode": "read_only" }
  ]
}
```

Optional per site: `fingerprint` (the controller's certificate SHA-256), `web_api` (default
true) and `web_api_addr` (when the web API isn't on port 443 of `host`).

## Use

```rust,no_run
use c4_site::{Sessions, Site, file};
use c4_soap::soap::Identity;

async fn example(sites_json: &str, cert: &[u8], key: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let identity = Identity::from_pem(cert, key)?;
    let mut sites: Vec<Site> = file::parse(sites_json)?.iter().map(|e| e.to_site(&[])).collect();

    let sessions = Sessions::default();
    let site = &mut sites[0];
    let director = sessions.get(site, &identity).await?;
    println!("{} runs Director {}", director.info.name, director.info.version);
    if site.mode.allows_writes() {
        // Send changes here.
    }
    // site.fingerprint now holds the pin: save it with the rest of your settings.
    Ok(())
}
```

`c4-director` is the client the connection hands back; see its README for reads, events and
commands.
