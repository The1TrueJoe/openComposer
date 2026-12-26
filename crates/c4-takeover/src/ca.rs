//! The certificate authority openComposer signs its client certificate with.
//!
//! A controller trusts a client certificate when the CA that signed it is in the
//! controller's trust chain (see [`super::certchain`]). So taking over a controller has
//! two cert halves: a CA whose public cert we append to the chain, and a client ("composer")
//! certificate that CA signs for openComposer to present.
//!
//! Two ways to get the CA:
//!   * [`Ca::generate`] — a fresh CA, for a controller we are taking over for the first
//!     time (its public cert is what gets appended).
//!   * [`Ca::adopt`] — load an **existing** CA (key + cert), so certificates we issue chain
//!     to a CA the controller already trusts. This is how an existing "Gary tool" `Certs`
//!     folder keeps working: adopt its `private.key` + `public.pem` and we can mint fresh
//!     composer certs under it without re-patching the controller.
//!
//! Keys are RSA 2048: these controllers' legacy TLS expects RSA, and it matches what the
//! prior tooling issued. rcgen's ring backend can sign with an RSA key but not generate
//! one, so the key comes from the `rsa` crate and rcgen builds the X.509 around it.
//!
//! 2048 is also a floor, not just a convention: an OS 4.2+ ("Modern") Director rejects a
//! client-certificate chain containing a key below 2048 bits (TLS `bad_certificate`; see
//! [`c4_dialect::Dialect::min_client_key_bits`]). [`Ca::generate`] clears it. [`Ca::adopt`]
//! does **not** change the adopted CA's key, so adopting a legacy 1024-bit CA (e.g. a 3.x "Gary"
//! `private.key`) and issuing under it leaves a 1024-bit CA in the chain — fine for a 3.x
//! controller, refused by a 4.2+ one. Check an adopted CA with [`rsa_key_bits`].

use std::path::Path;

use rand::rngs::OsRng;
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose,
    IsCa, KeyUsagePurpose, RemoteKeyPair, SignatureAlgorithm,
};
use rsa::pkcs1::{DecodeRsaPrivateKey, EncodeRsaPublicKey};
use rsa::pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding};
use rsa::traits::PublicKeyParts;
use rsa::{RsaPrivateKey, RsaPublicKey};

/// RSA 2048, SHA-256 — the signature algorithm for every cert this module makes.
fn sign_algo() -> &'static SignatureAlgorithm {
    &rcgen::PKCS_RSA_SHA256
}

#[derive(Debug, thiserror::Error)]
pub enum CaError {
    #[error("could not generate an RSA key: {0}")]
    KeyGen(String),
    #[error("could not load the CA key or certificate: {0}")]
    Load(String),
    #[error("could not issue the certificate: {0}")]
    Issue(String),
}

type Result<T, E = CaError> = std::result::Result<T, E>;

/// Generate a fresh RSA 2048 private key as PKCS#8 PEM.
/// rcgen's PEM follows the host's line endings (CRLF on Windows); everything here
/// ends up on the controller, a Linux box, and is compared as text, so use LF.
pub(crate) fn lf(pem: String) -> String {
    pem.replace("\r\n", "\n")
}

fn generate_rsa_pem() -> Result<String> {
    let key = RsaPrivateKey::new(&mut OsRng, 2048).map_err(|e| CaError::KeyGen(e.to_string()))?;
    Ok(key.to_pkcs8_pem(LineEnding::LF).map_err(|e| CaError::KeyGen(e.to_string()))?.to_string())
}

/// An RSA private key that signs through the pure-Rust `rsa` crate instead of rcgen's ring
/// backend. Control4's older CAs are RSA-1024, which ring refuses to sign with ("key too
/// small"); the CA is what controllers already trust, so we have to sign leaves under it.
struct RsaRemote {
    key: RsaPrivateKey,
    /// The RSA public key as PKCS#1 `RSAPublicKey` DER — the raw bytes rcgen wraps into the
    /// SubjectPublicKeyInfo (it adds the algorithm identifier and bit-string itself).
    public_der: Vec<u8>,
}

impl RemoteKeyPair for RsaRemote {
    fn public_key(&self) -> &[u8] {
        &self.public_der
    }

    fn sign(&self, msg: &[u8]) -> std::result::Result<Vec<u8>, rcgen::Error> {
        use rsa::signature::{SignatureEncoding, Signer};
        // PKCS#1 v1.5 over SHA-256 = PKCS_RSA_SHA256, matching `sign_algo`.
        let signing_key = rsa::pkcs1v15::SigningKey::<sha2_10::Sha256>::new(self.key.clone());
        let sig = signing_key.try_sign(msg).map_err(|_| rcgen::Error::RemoteKeyError)?;
        Ok(sig.to_vec())
    }

    fn algorithm(&self) -> &'static SignatureAlgorithm {
        sign_algo()
    }
}

/// An rcgen signing key for a CA's private key PEM. Uses ring for ordinary (>= 2048-bit)
/// keys, and falls back to the pure-Rust signer for short legacy keys ring rejects.
fn ca_keypair(key_pem: &str) -> Result<rcgen::KeyPair> {
    if let Ok(kp) = rcgen::KeyPair::from_pkcs8_pem_and_sign_algo(key_pem, sign_algo()) {
        return Ok(kp);
    }
    let key = load_rsa_key(key_pem)?;
    let public_der = RsaPublicKey::from(&key)
        .to_pkcs1_der()
        .map_err(|e| CaError::Load(e.to_string()))?
        .as_bytes()
        .to_vec();
    rcgen::KeyPair::from_remote(Box::new(RsaRemote { key, public_der }))
        .map_err(|e| CaError::Load(e.to_string()))
}

/// Load an RSA private key PEM in either PKCS#8 or PKCS#1 encoding.
fn load_rsa_key(key_pem: &str) -> Result<RsaPrivateKey> {
    RsaPrivateKey::from_pkcs8_pem(key_pem)
        .or_else(|_| RsaPrivateKey::from_pkcs1_pem(key_pem))
        .map_err(|e| CaError::Load(format!("key: {e}")))
}

fn dn(cn: &str) -> DistinguishedName {
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, cn);
    dn
}

/// A loaded CA: its key (to sign with) and self-signed certificate (to append to chains).
pub struct Ca {
    key_pem: String,
    cert_pem: String,
    cn: String,
}

impl Ca {
    /// A fresh CA with the given common name.
    pub fn generate(common_name: &str) -> Result<Self> {
        let key_pem = generate_rsa_pem()?;
        let key = rcgen::KeyPair::from_pkcs8_pem_and_sign_algo(&key_pem, sign_algo())
            .map_err(|e| CaError::KeyGen(e.to_string()))?;

        let mut params = CertificateParams::new(vec![]).map_err(|e| CaError::Issue(e.to_string()))?;
        params.distinguished_name = dn(common_name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let cert = params.self_signed(&key).map_err(|e| CaError::Issue(e.to_string()))?;

        Ok(Self { key_pem, cert_pem: lf(cert.pem()), cn: common_name.to_string() })
    }

    /// Load an existing CA from its private key and certificate PEM (e.g. a Gary `Certs`
    /// folder's `private.key` + `public.pem`), so issued certs chain to what controllers
    /// already trust. The key may be PKCS#8 (`BEGIN PRIVATE KEY`) or PKCS#1
    /// (`BEGIN RSA PRIVATE KEY`, what openssl writes by default); it is stored as PKCS#8,
    /// which is what signing needs.
    ///
    /// Caveat for OS 4.2+: the adopted CA's own key is kept as-is, so a legacy 1024-bit CA stays
    /// 1024-bit in the chain and a Modern-era Director will reject it ([`rsa_key_bits`] /
    /// [`c4_dialect::Dialect::min_client_key_bits`]); generate a fresh CA for those instead.
    pub fn adopt(cert_pem: &str, key_pem: &str) -> Result<Self> {
        let key_pem = normalize_rsa_key_pem(key_pem)?;
        // Confirm the key loads for signing and the cert parses; recover the CA's CN for labels.
        ca_keypair(&key_pem)?;
        let cn = common_name_of(cert_pem)
            .ok_or_else(|| CaError::Load("certificate has no Common Name".into()))?;
        Ok(Self { key_pem, cert_pem: lf(cert_pem.to_string()), cn })
    }

    /// Find the one CA certificate in a folder that has its private key beside it, by
    /// content rather than by file name: a folder may hold several certs (Control4's own
    /// CA chain, a client cert) and several keys, under any names. Picks the first cert
    /// that is a CA and whose RSA modulus matches a key in the same folder, and adopts it.
    pub fn from_dir(dir: &Path) -> Result<Self> {
        let (cert_pem, key_pem) = find_ca_in_dir(dir)?;
        Self::adopt(&cert_pem, &key_pem)
    }

    /// The CA certificate, to append to a controller's trust chain.
    pub fn cert_pem(&self) -> &str {
        &self.cert_pem
    }

    /// The CA private key PEM, to store at rest (encrypted, like the client identity).
    pub fn key_pem(&self) -> &str {
        &self.key_pem
    }

    /// The CA's common name.
    pub fn common_name(&self) -> &str {
        &self.cn
    }

    /// Sign a client ("composer") certificate under this CA. `cn` must start with
    /// `Composer_` for a controller to accept it as a Composer client. The certificate is a
    /// non-CA client+server-auth leaf, matching what the controllers expect.
    pub fn issue_composer(&self, cn: &str) -> Result<Issued> {
        self.issue(cn, &[ExtendedKeyUsagePurpose::ClientAuth, ExtendedKeyUsagePurpose::ServerAuth], vec![])
    }

    /// Sign a leaf for one side of a TLS tunnel (openComposer's relay, the `c4-relay` crate): a
    /// server-auth-only or client-auth-only certificate, so a client's cert can't stand in for
    /// the server. A server leaf also carries the old Netscape "SSL server" type, which an
    /// OpenVPN 2.0 client checks (`ns-cert-type server`) in place of the key usage.
    pub fn issue_leaf(&self, cn: &str, role: LeafRole) -> Result<Issued> {
        match role {
            LeafRole::Server => self.issue(
                cn,
                &[ExtendedKeyUsagePurpose::ServerAuth],
                // nsCertType (2.16.840.1.113730.1.1) = BIT STRING, bit 1 set: SSL server.
                vec![rcgen::CustomExtension::from_oid_content(&[2, 16, 840, 1, 113730, 1, 1], vec![0x03, 0x02, 0x06, 0x40])],
            ),
            LeafRole::Client => self.issue(cn, &[ExtendedKeyUsagePurpose::ClientAuth], vec![]),
        }
    }

    fn issue(&self, cn: &str, ekus: &[ExtendedKeyUsagePurpose], extra: Vec<rcgen::CustomExtension>) -> Result<Issued> {
        let ca_key = ca_keypair(&self.key_pem)?;
        let ca_params = CertificateParams::from_ca_cert_pem(&self.cert_pem)
            .map_err(|e| CaError::Load(e.to_string()))?;
        let ca_cert = ca_params.self_signed(&ca_key).map_err(|e| CaError::Load(e.to_string()))?;

        let leaf_key_pem = generate_rsa_pem()?;
        let leaf_key = rcgen::KeyPair::from_pkcs8_pem_and_sign_algo(&leaf_key_pem, sign_algo())
            .map_err(|e| CaError::KeyGen(e.to_string()))?;

        let mut params = CertificateParams::new(vec![cn.to_string()])
            .map_err(|e| CaError::Issue(e.to_string()))?;
        params.distinguished_name = dn(cn);
        params.is_ca = IsCa::NoCa;
        params.key_usages =
            vec![KeyUsagePurpose::DigitalSignature, KeyUsagePurpose::KeyEncipherment];
        params.extended_key_usages = ekus.to_vec();
        params.custom_extensions = extra;
        let cert = params
            .signed_by(&leaf_key, &ca_cert, &ca_key)
            .map_err(|e| CaError::Issue(e.to_string()))?;

        Ok(Issued { cert_pem: lf(cert.pem()), key_pem: leaf_key_pem })
    }
}

/// Which side of a tunnel a leaf from [`Ca::issue_leaf`] is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafRole {
    Server,
    Client,
}

/// A freshly issued client certificate and its private key, both PEM.
#[derive(Clone, Debug)]
pub struct Issued {
    pub cert_pem: String,
    pub key_pem: String,
}

/// The RSA modulus size, in bits, of the first PKCS#8 private key in `key_pem` (e.g. a CA or
/// client key). `None` if it isn't a PKCS#8 RSA key. Use it to check a *supplied* or *adopted*
/// identity against [`c4_dialect::Dialect::min_client_key_bits`] before presenting it to a
/// Modern-era (OS 4.2+) controller, which refuses a sub-2048-bit chain.
pub fn rsa_key_bits(key_pem: &str) -> Option<usize> {
    use rsa::pkcs8::DecodePrivateKey;
    use rsa::traits::PublicKeyParts;
    rsa::RsaPrivateKey::from_pkcs8_pem(key_pem).ok().map(|k| k.size() * 8)
}

/// The Common Name of the first certificate in `pem`, if it parses.
pub fn common_name_of(pem: &str) -> Option<String> {
    use x509_parser::prelude::*;
    let (_, p) = x509_parser::pem::parse_x509_pem(pem.as_bytes()).ok()?;
    let (_, cert) = X509Certificate::from_der(&p.contents).ok()?;
    cert.subject().iter_common_name().next()?.as_str().ok().map(str::to_string)
}

/// When the first certificate in `pem` stops being valid, as Unix seconds.
pub fn not_after_of(pem: &str) -> Option<i64> {
    use x509_parser::prelude::*;
    let (_, p) = x509_parser::pem::parse_x509_pem(pem.as_bytes()).ok()?;
    let (_, cert) = X509Certificate::from_der(&p.contents).ok()?;
    Some(cert.validity().not_after.timestamp())
}

/// Re-encode an RSA private key PEM as PKCS#8. Accepts PKCS#8 (`BEGIN PRIVATE KEY`) as-is
/// and PKCS#1 (`BEGIN RSA PRIVATE KEY`, openssl's default), which rcgen's loader rejects.
fn normalize_rsa_key_pem(key_pem: &str) -> Result<String> {
    let key = load_rsa_key(key_pem)?;
    Ok(key.to_pkcs8_pem(LineEnding::LF).map_err(|e| CaError::Load(e.to_string()))?.to_string())
}

/// Big-endian RSA modulus of a private key PEM (PKCS#1 or PKCS#8), leading zeros trimmed.
fn key_modulus(key_pem: &str) -> Option<Vec<u8>> {
    Some(trim_leading_zeros(&load_rsa_key(key_pem).ok()?.n().to_bytes_be()))
}

/// Big-endian RSA modulus of a certificate's public key, leading zeros trimmed; `None` if
/// the cert doesn't parse or isn't RSA.
fn cert_modulus(cert_pem: &str) -> Option<Vec<u8>> {
    use x509_parser::prelude::*;
    use x509_parser::public_key::PublicKey;
    let (_, p) = x509_parser::pem::parse_x509_pem(cert_pem.as_bytes()).ok()?;
    let (_, cert) = X509Certificate::from_der(&p.contents).ok()?;
    match cert.public_key().parsed().ok()? {
        PublicKey::RSA(rsa) => Some(trim_leading_zeros(rsa.modulus)),
        _ => None,
    }
}

/// Whether a certificate's public key and a private key are the same RSA key pair.
pub fn key_matches_cert(cert_pem: &str, key_pem: &str) -> bool {
    match (cert_modulus(cert_pem), key_modulus(key_pem)) {
        (Some(a), Some(b)) => !a.is_empty() && a == b,
        _ => false,
    }
}

fn trim_leading_zeros(b: &[u8]) -> Vec<u8> {
    let start = b.iter().position(|&x| x != 0).unwrap_or(b.len());
    b[start..].to_vec()
}

/// Whether the first certificate in `pem` is a CA (basic constraints CA:TRUE).
fn is_ca_cert(cert_pem: &str) -> bool {
    use x509_parser::prelude::*;
    (|| {
        let (_, p) = x509_parser::pem::parse_x509_pem(cert_pem.as_bytes()).ok()?;
        let (_, cert) = X509Certificate::from_der(&p.contents).ok()?;
        Some(cert.is_ca())
    })()
    .unwrap_or(false)
}

/// Every PEM block in `text` whose header names a private key (PKCS#1 `RSA PRIVATE KEY`,
/// PKCS#8 `PRIVATE KEY`, or `EC PRIVATE KEY`), each returned as its own PEM string.
fn private_key_blocks(text: &str) -> Vec<String> {
    pem_blocks(text).into_iter().filter(|b| b.contains("PRIVATE KEY")).collect()
}

/// Every certificate PEM block in `text`.
fn certificate_blocks(text: &str) -> Vec<String> {
    pem_blocks(text).into_iter().filter(|b| b.contains("BEGIN CERTIFICATE")).collect()
}

/// Split PEM text into individual `-----BEGIN X----- … -----END X-----` blocks.
fn pem_blocks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in text.lines() {
        if line.starts_with("-----BEGIN ") {
            cur = Some(String::new());
        }
        if let Some(buf) = cur.as_mut() {
            buf.push_str(line);
            buf.push('\n');
            if line.starts_with("-----END ") {
                out.push(std::mem::take(buf));
                cur = None;
            }
        }
    }
    out
}

/// Scan a folder for a CA certificate that has its matching private key present, by
/// content (not by file name). Returns `(ca_cert_pem, key_pem)`. Errors name what was
/// missing so the owner knows whether the folder had no CA at all or a CA without its key.
pub fn find_ca_in_dir(dir: &Path) -> Result<(String, String)> {
    let (certs, keys) = read_certs_and_keys(dir)?;
    let ca_certs: Vec<&String> = certs.iter().filter(|c| is_ca_cert(c)).collect();
    if ca_certs.is_empty() {
        return Err(CaError::Load(format!("no CA certificate in {}", dir.display())));
    }
    for cert in &ca_certs {
        if let Some(key) = keys.iter().find(|k| key_matches_cert(cert, k)) {
            return Ok(((*cert).clone(), key.clone()));
        }
    }
    Err(CaError::Load(format!(
        "found {} CA certificate(s) in {} but none had a matching private key in the folder",
        ca_certs.len(),
        dir.display()
    )))
}

/// A ready-to-use client identity in a folder: a non-CA (leaf) certificate with its matching
/// private key present, needing no password. This is what a jailbreak folder's `composer.pem`
/// + `composer.key` are. Returns `(cert_pem, key_pem)`, preferring a cert whose common name
/// looks like a Composer client (`Composer…`). `None` if the folder has no such pair — then
/// the caller mints one from a CA ([`find_ca_in_dir`]) instead. Used in preference to minting
/// because it also covers folders that carry the client cert but not the CA's private key.
pub fn find_client_identity_in_dir(dir: &Path) -> Option<(String, String)> {
    let (certs, keys) = read_certs_and_keys(dir).ok()?;
    let mut leaves: Vec<&String> = certs.iter().filter(|c| !is_ca_cert(c)).collect();
    // Prefer a cert that names itself a Composer client.
    leaves.sort_by_key(|c| {
        let composer = common_name_of(c).is_some_and(|cn| cn.to_ascii_lowercase().contains("composer"));
        !composer
    });
    for cert in leaves {
        if let Some(key) = keys.iter().find(|k| key_matches_cert(cert, k)) {
            return Some((cert.clone(), key.clone()));
        }
    }
    None
}

/// Read every certificate and private-key PEM block from the files in a folder.
fn read_certs_and_keys(dir: &Path) -> Result<(Vec<String>, Vec<String>)> {
    let mut certs: Vec<String> = Vec::new();
    let mut keys: Vec<String> = Vec::new();
    let entries = std::fs::read_dir(dir)
        .map_err(|e| CaError::Load(format!("can't read {}: {e}", dir.display())))?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        certs.extend(certificate_blocks(&text));
        keys.extend(private_key_blocks(&text));
    }
    Ok((certs, keys))
}

#[cfg(test)]
mod tests {
    use super::*;
    use x509_parser::prelude::*;

    fn parsed(pem: &str) -> X509Certificate<'static> {
        // Leak the DER so the borrow lives for the test; fine for a handful of certs.
        let (_, p) = x509_parser::pem::parse_x509_pem(pem.as_bytes()).unwrap();
        let der: &'static [u8] = Box::leak(p.contents.into_boxed_slice());
        X509Certificate::from_der(der).unwrap().1
    }

    #[test]
    fn not_after_reads_the_expiry() {
        let ca = Ca::generate("Expiry test").unwrap();
        let t = not_after_of(ca.cert_pem()).expect("a generated CA parses");
        assert!(t > 1_700_000_000, "{t}");
        assert_eq!(not_after_of("not a certificate"), None);
    }

    #[test]
    fn generated_ca_is_a_ca_and_issues_a_usable_leaf() {
        let ca = Ca::generate("openComposer CA").unwrap();
        let ca_cert = parsed(ca.cert_pem());
        assert!(ca_cert.is_ca());
        assert_eq!(ca.common_name(), "openComposer CA");

        let issued = ca.issue_composer("Composer_test").unwrap();
        let leaf = parsed(&issued.cert_pem);
        assert!(!leaf.is_ca());
        // The leaf is issued by the CA.
        assert_eq!(leaf.issuer().to_string(), ca_cert.subject().to_string());
        // It carries client auth.
        let eku = leaf.extended_key_usage().unwrap().unwrap().value;
        assert!(eku.client_auth);
    }

    #[test]
    fn tunnel_leaves_carry_only_their_own_side() {
        let ca = Ca::generate("openComposer relay CA").unwrap();
        let server = parsed(&ca.issue_leaf("ocrelay-server", LeafRole::Server).unwrap().cert_pem);
        let eku = server.extended_key_usage().unwrap().unwrap().value;
        assert!(eku.server_auth && !eku.client_auth);
        // The Netscape "SSL server" type an OpenVPN 2.0 client checks.
        let ns = server.extensions().iter().find(|e| e.oid.to_id_string() == "2.16.840.1.113730.1.1").unwrap();
        assert_eq!(ns.value, &[0x03, 0x02, 0x06, 0x40]);

        let client = parsed(&ca.issue_leaf("ocrelay-x-1a2b", LeafRole::Client).unwrap().cert_pem);
        let eku = client.extended_key_usage().unwrap().unwrap().value;
        assert!(eku.client_auth && !eku.server_auth);
        assert!(client.extensions().iter().all(|e| e.oid.to_id_string() != "2.16.840.1.113730.1.1"));
    }

    #[test]
    fn adopt_round_trips_and_signs_under_the_adopted_ca() {
        // Make a CA, then adopt it from its own PEM and issue under the adopted copy.
        let original = Ca::generate("Adopt Me CA").unwrap();
        let adopted = Ca::adopt(original.cert_pem(), original.key_pem()).unwrap();
        assert_eq!(adopted.common_name(), "Adopt Me CA");

        let issued = adopted.issue_composer("Composer_adopted").unwrap();
        let leaf = parsed(&issued.cert_pem);
        let ca_cert = parsed(original.cert_pem());
        assert_eq!(leaf.issuer().to_string(), ca_cert.subject().to_string());
    }

    #[test]
    fn generated_keys_meet_the_modern_client_key_floor() {
        // The CA and the issued leaf must be >= 2048-bit so the identity is accepted by an
        // OS 4.2+ Director (which refuses a sub-2048-bit chain). Locks generation at 2048.
        let ca = Ca::generate("Modern CA").unwrap();
        assert_eq!(rsa_key_bits(ca.key_pem()), Some(2048));
        let issued = ca.issue_composer("Composer_modern").unwrap();
        assert_eq!(rsa_key_bits(&issued.key_pem), Some(2048));

        let modern = c4_dialect::Dialect::for_version(
            c4_dialect::Version::parse("4.3.0.766019").unwrap(),
        );
        assert!(rsa_key_bits(&issued.key_pem).unwrap() as u32 >= modern.min_client_key_bits());
    }

    #[test]
    fn issued_identity_loads_as_a_tls_identity() {
        // The whole point: the issued cert+key must work as a c4 client identity.
        let ca = Ca::generate("Id CA").unwrap();
        let issued = ca.issue_composer("Composer_id").unwrap();
        control4_soap::soap::Identity::from_pem(issued.cert_pem.as_bytes(), issued.key_pem.as_bytes())
            .expect("issued cert+key should load as an Identity");
    }

    /// Re-encode a PKCS#8 key PEM as PKCS#1 (`BEGIN RSA PRIVATE KEY`), as openssl writes
    /// and as the folder we're adopting from has it.
    fn to_pkcs1(key_pem: &str) -> String {
        use rsa::pkcs1::EncodeRsaPrivateKey;
        let key = RsaPrivateKey::from_pkcs8_pem(key_pem).unwrap();
        key.to_pkcs1_pem(LineEnding::LF).unwrap().to_string()
    }

    #[test]
    fn adopt_accepts_a_pkcs1_key() {
        let original = Ca::generate("PKCS1 CA").unwrap();
        let pkcs1_key = to_pkcs1(original.key_pem());
        assert!(pkcs1_key.contains("BEGIN RSA PRIVATE KEY"));
        // adopt must take the PKCS#1 key and still be able to sign under it.
        let adopted = Ca::adopt(original.cert_pem(), &pkcs1_key).unwrap();
        assert!(adopted.key_pem().contains("BEGIN PRIVATE KEY"), "stored as PKCS#8");
        adopted.issue_composer("Composer_pkcs1").expect("issues under a PKCS#1-sourced CA");
    }

    #[test]
    fn key_matches_only_its_own_cert() {
        let a = Ca::generate("A").unwrap();
        let b = Ca::generate("B").unwrap();
        assert!(key_matches_cert(a.cert_pem(), a.key_pem()));
        assert!(!key_matches_cert(a.cert_pem(), b.key_pem()));
        // A PKCS#1 copy of the key still matches.
        assert!(key_matches_cert(a.cert_pem(), &to_pkcs1(a.key_pem())));
    }

    #[test]
    fn find_ca_in_dir_picks_the_ca_with_its_key_among_distractors() {
        let ca = Ca::generate("The CA").unwrap();
        let leaf = ca.issue_composer("Composer_leaf").unwrap(); // a non-CA cert + key
        let other = Ca::generate("Unrelated CA").unwrap(); // a CA whose key is absent

        let dir = std::env::temp_dir().join(format!("oc-findca-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Arbitrary file names, and the CA's key only as PKCS#1, like a real openssl folder.
        std::fs::write(dir.join("ca_cert.pem"), ca.cert_pem()).unwrap();
        std::fs::write(dir.join("ca.pem"), to_pkcs1(ca.key_pem())).unwrap();
        std::fs::write(dir.join("client.pem"), &leaf.cert_pem).unwrap();
        std::fs::write(dir.join("client.key"), &leaf.key_pem).unwrap();
        std::fs::write(dir.join("other-ca.pem"), other.cert_pem()).unwrap();
        std::fs::write(dir.join("notes.txt"), "not a pem").unwrap();

        let (cert, key) = find_ca_in_dir(&dir).unwrap();
        assert_eq!(common_name_of(&cert).as_deref(), Some("The CA"));
        assert!(key_matches_cert(&cert, &key));
        // And it adopts and signs.
        let adopted = Ca::from_dir(&dir).unwrap();
        assert_eq!(adopted.common_name(), "The CA");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn issues_under_a_legacy_rsa_1024_ca_that_ring_rejects() {
        // Control4's older CAs are RSA-1024, which rcgen's ring backend won't sign with.
        // Build such a CA and confirm we can still issue a usable leaf under it.
        let key = RsaPrivateKey::new(&mut OsRng, 1024).unwrap();
        let key_pem = key.to_pkcs8_pem(LineEnding::LF).unwrap().to_string();
        // ring refuses this key outright; our signer must not.
        assert!(rcgen::KeyPair::from_pkcs8_pem_and_sign_algo(&key_pem, sign_algo()).is_err());

        let kp = ca_keypair(&key_pem).unwrap();
        let mut params = CertificateParams::new(vec!["Legacy 1024 CA".to_string()]).unwrap();
        params.distinguished_name = dn("Legacy 1024 CA");
        params.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let ca_cert_pem = params.self_signed(&kp).unwrap().pem();

        let ca = Ca::adopt(&ca_cert_pem, &key_pem).unwrap();
        let issued = ca.issue_composer("Composer_legacy").unwrap();
        // The leaf chains to the 1024-bit CA and loads as a TLS identity.
        assert_eq!(parsed(&issued.cert_pem).issuer().to_string(), parsed(&ca_cert_pem).subject().to_string());
        control4_soap::soap::Identity::from_pem(issued.cert_pem.as_bytes(), issued.key_pem.as_bytes())
            .expect("leaf under a 1024-bit CA should load as an Identity");
    }

    #[test]
    fn find_client_identity_prefers_the_composer_leaf() {
        let ca = Ca::generate("Jailbreak CA").unwrap();
        let composer = ca.issue_composer("Composer_GarryJailbreak").unwrap();
        let other = ca.issue_composer("Composer_other").unwrap(); // also a leaf

        let dir = std::env::temp_dir().join(format!("oc-clientid-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The CA (cert only, no key here), plus two client leaves with their keys, odd names.
        std::fs::write(dir.join("public.pem"), ca.cert_pem()).unwrap();
        std::fs::write(dir.join("composer.pem"), &composer.cert_pem).unwrap();
        std::fs::write(dir.join("composer.key"), &composer.key_pem).unwrap();
        std::fs::write(dir.join("zzz.pem"), &other.cert_pem).unwrap();
        std::fs::write(dir.join("zzz.key"), &other.key_pem).unwrap();

        let (cert, key) = find_client_identity_in_dir(&dir).expect("finds a ready client identity");
        // A leaf, not the CA, with its matching key, and it loads as an Identity.
        assert!(!is_ca_cert(&cert));
        assert!(key_matches_cert(&cert, &key));
        control4_soap::soap::Identity::from_pem(cert.as_bytes(), key.as_bytes()).unwrap();
        // The CA cert alone (no leaf key) is never returned as a client identity.
        assert!(common_name_of(&cert).unwrap().to_lowercase().contains("composer"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn find_client_identity_none_when_only_a_ca() {
        let ca = Ca::generate("Lonely CA").unwrap();
        let dir = std::env::temp_dir().join(format!("oc-clientid-none-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("public.pem"), ca.cert_pem()).unwrap();
        std::fs::write(dir.join("private.key"), ca.key_pem()).unwrap();
        assert!(find_client_identity_in_dir(&dir).is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn find_ca_in_dir_reports_a_ca_without_its_key() {
        let ca = Ca::generate("Keyless CA").unwrap();
        let dir = std::env::temp_dir().join(format!("oc-findca-nokey-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ca_cert.pem"), ca.cert_pem()).unwrap();
        let err = find_ca_in_dir(&dir).unwrap_err().to_string();
        assert!(err.contains("matching private key"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
