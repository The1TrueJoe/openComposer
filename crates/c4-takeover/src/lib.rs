//! Taking ownership of a controller you own, so openComposer's client certificate is
//! trusted and it can speak to the Director without a dealer account.
//!
//! Two eras, picked by the controller's OS version (see [`c4_dialect`]):
//!
//!   * **Older firmware** (the "Gary tool" path) — root over SSH with a password
//!     (`t0talc0ntr0l4!` up to OS 3.0, then the MAC-derived default from OS 3.1,
//!     see [`authderive`]), and the client-CA chain at `/etc/openvpn/clientca-prod.pem`
//!     to append our CA to, plus the MQTT broker's chain where the controller has one.
//!   * **OS 4.2+** — password SSH is off, so root is reached by a REST bootstrap
//!     (the owner's Control4 account authorises a driver command that re-enables
//!     `sshd` password auth), there are three CA chains to patch, and the MQTT bus
//!     wants a forged signing cert. Those pieces land in later modules; this one
//!     carries the version policy and the parts that are pure and testable offline.
//!
//! What this module is **not**: it does not itself write to a controller. The actual
//! swap + reboot is an op the app proposes through its approval flow, against a
//! controller the owner has explicitly OK'd — never automatically, and never against the
//! read-only EA-1 unless the owner says so. Everything here is either a pure transform
//! (chain merge, password derivation) or a transport the caller drives deliberately.
//!
//! [`controller_files`] reads the parts of a full backup Director doesn't carry over the
//! takeover's root SSH login.

pub mod authderive;
pub mod bootstrap;
pub mod ca;
pub mod certchain;
pub mod controller_files;
pub mod mqtt;
pub mod ssh;
pub mod swap;

/// Well-known controller file paths touched by the CA swap. Which of these actually exist
/// depends on the OS, so the swap probes each and skips the missing ones rather than
/// trusting the version — but [`c4_dialect::Dialect`] says which to *expect*.
pub mod paths {
    /// The OpenVPN client-CA chain. Present on every era; the only one on older firmware.
    pub const OPENVPN_CLIENT_CA: &str = "/etc/openvpn/clientca-prod.pem";
    /// The client-CA chain under Control4's SSL dir (OS 4.2 moved certs here).
    pub const SSL_CLIENT_CA: &str = "/opt/control4/etc/ssl/certs/clientca-prod.pem";
    /// The chain mosquitto validates MQTT client certs against (OS 3.x and 4.2+). mosquitto
    /// reads it only at start, so a change needs a broker restart, not a reboot.
    pub const MOSQUITTO_CA_CHAIN: &str = "/etc/mosquitto/certs/ca-chain.pem";
    /// The bundle the `mosquitto-jwt-auth` plugin reads (OS 4.2+); patched for the MQTT JWT.
    pub const API_PEM: &str = "/opt/control4/etc/ssl/certs/api.pem";
}

/// The client-CA chain files a controller of this era is expected to have, newest-layout first.
/// The swap still probes each for existence — this only sets expectation and labels. Keyed off
/// the version era [`c4_dialect`] reports; the path strings live in [`paths`]. This lives here,
/// not on `Dialect`, so the dialect (version/protocol policy) carries no controller-filesystem
/// knowledge and stays free of `takeover`.
pub fn client_ca_chains(era: c4_dialect::TakeoverEra) -> &'static [&'static str] {
    use c4_dialect::TakeoverEra;
    use paths::*;
    match era {
        TakeoverEra::Modern => &[SSL_CLIENT_CA, OPENVPN_CLIENT_CA, MOSQUITTO_CA_CHAIN],
        // Older brokers check client certs against their own chain too (seen on OS 3.3).
        _ => &[OPENVPN_CLIENT_CA, MOSQUITTO_CA_CHAIN],
    }
}

/// Is `path` the MQTT broker's chain? A change there takes a broker restart
/// ([`mqtt::restart_broker_cmd`]), not a reboot.
pub fn is_broker_chain(path: &str) -> bool {
    path == paths::MOSQUITTO_CA_CHAIN
}

#[cfg(test)]
mod tests {
    use c4_dialect::TakeoverEra;

    #[test]
    fn chain_lists_by_era() {
        let older = ["/etc/openvpn/clientca-prod.pem", "/etc/mosquitto/certs/ca-chain.pem"];
        assert_eq!(super::client_ca_chains(TakeoverEra::Legacy), &older);
        assert_eq!(super::client_ca_chains(TakeoverEra::Derived), &older);
        assert_eq!(super::client_ca_chains(TakeoverEra::Modern).len(), 3);
    }

    #[test]
    fn every_era_patches_the_broker_chain() {
        for era in [TakeoverEra::Legacy, TakeoverEra::Derived, TakeoverEra::Modern] {
            assert_eq!(super::client_ca_chains(era).iter().filter(|p| super::is_broker_chain(p)).count(), 1, "{era:?}");
        }
        assert!(!super::is_broker_chain(super::paths::OPENVPN_CLIENT_CA));
    }
}
