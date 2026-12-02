//! Director versions and the protocol differences between them.
//!
//! Everything version-specific goes through [`Dialect`] so the rest of the code can
//! ask "how does *this* Director do X" instead of comparing version numbers inline.
//! Verified so far: 3.3.0 and 3.3.3 (real EA-1 and the Windows Virtual Director), and 4.3.0
//! (a headless Windows Virtual Director — connect + `GetVersionInfo` reports 4.3.0.766019).
//! On 4.3.0 the project-mutation writes were exercised live and re-read to confirm they land.
//! A full project was built *from scratch* on an empty bare Director — `AddLocation` (site,
//! building, floor), `AddRoom`, `AddDevice`, then `RemoveItem` — and each item read back at the
//! same type codes as 3.x (site 2, building 3, floor 4, room 8, device 6). The blank-project
//! `FALLBACK_*` bodies in `ops.rs` are accepted as-is, and `AddItem` returns the bare new id.
//! So the create/mutate path needs no 4.3-specific dialect handling. See the `os4_scratch_build`
//! example (empty project) and `os4_write_probe` (a populated project loaded from an older set).
//! 2.x Directors are recognised but untested.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub build: u32,
}

impl Version {
    /// Parses `3.3.3.660628-res` (and anything shorter, missing parts become 0).
    pub fn parse(s: &str) -> Option<Self> {
        let core = s.split(['-', ' ']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u32>().ok());
        let major = parts.next()??;
        let mut next = || parts.next().flatten().unwrap_or(0);
        Some(Self { major, minor: next(), patch: next(), build: next() })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}.{}", self.major, self.minor, self.patch, self.build)
    }
}

/// How a controller is taken over, by OS era. See [`Dialect::takeover_era`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TakeoverEra {
    /// OS ≤ 3.0: factory root password, single OpenVPN CA chain.
    Legacy,
    /// OS 3.1 – 4.1: MAC-derived root password over SSH, single OpenVPN CA chain.
    Derived,
    /// OS 4.2+: password SSH off (REST bootstrap for root), three CA chains, MQTT JWT bus.
    Modern,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Dialect {
    pub version: Version,
    /// Whether this version has been exercised against real hardware or a Virtual Director.
    pub verified: bool,
    /// `flags` for `Upload` when taking a backup. Composer 3.x sends 32.
    pub upload_flags: i64,
}

impl Dialect {
    pub fn for_version(version: Version) -> Self {
        // Exercised against real hardware or a Virtual Director: the 3.3 line (EA-1 + Windows VD)
        // and 4.3 (a headless Windows VD — see `min_client_key_bits`). Minor-level, since built-in
        // behaviour is stable within a minor line.
        let verified = matches!((version.major, version.minor), (3, 3) | (4, 3));
        // ponytail: 2.x and 3.0–3.2 use the 3.3 behaviour until we can test them; the
        // Virtual Directors for 2.5.3 and 2.10.2 on the test PC are the upgrade path.
        Self { version, verified, upload_flags: 32 }
    }

    /// Which takeover era this controller is in — how root is reached and which cert
    /// chains exist. Kept here, with the rest of the version-specific knowledge, rather
    /// than as inline version checks in the takeover code.
    pub fn takeover_era(&self) -> TakeoverEra {
        match (self.version.major, self.version.minor) {
            // OS 4.2 moved certs under /opt/control4/etc/ssl, turned off password SSH, and
            // added the mosquitto JWT bus. Treat 4.2+ (and anything newer) as modern.
            (m, _) if m >= 5 => TakeoverEra::Modern,
            (4, n) if n >= 2 => TakeoverEra::Modern,
            // 3.1 removed the fixed root password in favour of the MAC-derived one; it and
            // early 4.x still accept password SSH.
            (4, _) => TakeoverEra::Derived,
            (3, n) if n >= 1 => TakeoverEra::Derived,
            // 3.0 and earlier still accept the factory password.
            _ => TakeoverEra::Legacy,
        }
    }


    /// Does this controller authenticate the MQTT bus with the `mosquitto-jwt-auth` plugin
    /// (OS 4.2+), i.e. is the `api.pem` patch + forged JWT relevant?
    pub fn has_mqtt_jwt_auth(&self) -> bool {
        self.takeover_era() == TakeoverEra::Modern
    }

    /// The smallest RSA client-identity key (in bits) this Director accepts for the mutual-TLS
    /// handshake on :5021. OS 4.2+ ("Modern") bundles a newer OpenSSL whose security level rejects
    /// a client-certificate chain containing a key below 2048 bits: the handshake fails with a TLS
    /// `bad_certificate` alert before any SOAP is exchanged. Older (3.x) Directors still accept the
    /// legacy 1024-bit Composer certificates — which is why the 1024-bit "Gary" identity works
    /// against a 3.3 EA-1 but not a 4.3.0 Director.
    ///
    /// Verified live against a 4.3.0 Virtual Director: a 1024-bit client cert is refused at both
    /// TLS 1.2 and 1.3; a 2048-bit one connects. openComposer mints 2048-bit identities
    /// ([`crate::takeover::ca`]), so this is a floor to check a *supplied* or *adopted* identity
    /// against — in particular, don't reuse a 3.x 1024-bit cert or adopt a 1024-bit CA for a 4.2+
    /// controller ([`crate::takeover::ca::rsa_key_bits`]).
    pub fn min_client_key_bits(&self) -> u32 {
        match self.takeover_era() {
            TakeoverEra::Modern => 2048,
            TakeoverEra::Derived | TakeoverEra::Legacy => 1024,
        }
    }

    /// Whether a loaded management package describes *this* Director's version, i.e. may be used
    /// to name its built-in proxies' events/conditionals/commands
    /// ([`crate::director::Catalog::name_proxy_events`]).
    ///
    /// Policy: the package must match on major and minor (a 3.3.x package for a 3.3.x Director).
    /// Built-in proxy interfaces are stable within a minor line, so patch/build need not match;
    /// requiring the minor avoids naming events from a mismatched OS. A package whose version
    /// couldn't be parsed from its folder name doesn't apply. The *mechanics* of the merge stay
    /// in `director.rs`; only this yes/no lives with the rest of the version knowledge.
    pub fn package_applies(&self, package: &crate::package::MgmtPackage) -> bool {
        matches!(package.version, Some(v) if v.major == self.version.major && v.minor == self.version.minor)
    }

    /// The `Director` entry of a `GetVersionInfo` reply.
    pub fn from_version_info(xml: &str) -> Option<Self> {
        let doc = roxmltree::Document::parse(xml).ok()?;
        let v = doc
            .descendants()
            .find(|n| n.has_tag_name("version") && n.attribute("name") == Some("Director"))?
            .attribute("version")?;
        Version::parse(v).map(Self::for_version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_director_versions() {
        assert_eq!(Version::parse("3.3.3.660628-res").unwrap().to_string(), "3.3.3.660628");
        assert_eq!(Version::parse("2.10.2").unwrap().build, 0);
        assert!(Version::parse("3.3.0.1") < Version::parse("3.3.3.1"));
    }

    fn era(v: &str) -> TakeoverEra {
        Dialect::for_version(Version::parse(v).unwrap()).takeover_era()
    }

    #[test]
    fn takeover_eras() {
        assert_eq!(era("2.10.2"), TakeoverEra::Legacy);
        assert_eq!(era("3.0.5"), TakeoverEra::Legacy);
        assert_eq!(era("3.1.0"), TakeoverEra::Derived);
        assert_eq!(era("3.3.3.660628"), TakeoverEra::Derived);
        assert_eq!(era("4.1.9"), TakeoverEra::Derived);
        assert_eq!(era("4.2.1.758346"), TakeoverEra::Modern);
        assert_eq!(era("5.0.0"), TakeoverEra::Modern);
    }

    #[test]
    fn mqtt_jwt_by_era() {
        assert!(!Dialect::for_version(Version::parse("3.3.3").unwrap()).has_mqtt_jwt_auth());
        assert!(Dialect::for_version(Version::parse("4.2.1").unwrap()).has_mqtt_jwt_auth());
    }

    #[test]
    fn verified_versions() {
        // The two lines exercised against a Director: 3.3 and 4.3.
        assert!(Dialect::for_version(Version::parse("3.3.3.660628").unwrap()).verified);
        assert!(Dialect::for_version(Version::parse("4.3.0.766019").unwrap()).verified);
        // Recognised but not yet exercised.
        assert!(!Dialect::for_version(Version::parse("4.2.1.758346").unwrap()).verified);
        assert!(!Dialect::for_version(Version::parse("2.10.2").unwrap()).verified);
    }

    #[test]
    fn client_key_floor_by_era() {
        // 3.x accepts the legacy 1024-bit Composer cert; 4.2+ requires >= 2048.
        assert_eq!(Dialect::for_version(Version::parse("3.3.3").unwrap()).min_client_key_bits(), 1024);
        assert_eq!(Dialect::for_version(Version::parse("4.2.1.758346").unwrap()).min_client_key_bits(), 2048);
        assert_eq!(Dialect::for_version(Version::parse("4.3.0.766019").unwrap()).min_client_key_bits(), 2048);
    }
}
