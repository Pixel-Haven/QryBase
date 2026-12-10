//! Zero-I/O Suite `qb1` E2EE cryptographic boundary (`CLOUD_AND_SYNC_SPEC.md` §3).
//!
//! Architectural invariant (`ARCHITECTURE.md` §3): `qb-keys` MUST NEVER depend on
//! networking, async runtimes, filesystems, or databases. Full HPKE (`X25519` +
//! `HKDF-SHA256` + `AES-256-GCM`), Ed25519 certificates, recovery keys, key rings,
//! DPoP proofs, and SAS commit-then-reveal flows are implemented in Milestone 2.

use core::fmt;
use qb_core::{ErrorCode, QbError, QbResult};
use secrecy::{ExposeSecret, SecretBox};
use zeroize::Zeroize;

/// Cryptographic suite identifier (`CLOUD_AND_SYNC_SPEC.md` §3).
pub const SUITE_ID: &str = "qb1";

/// Domain-separation prefix for HKDF-SHA256 `info` strings.
pub const DOMAIN_PREFIX: &str = "qrybase/v1/";

/// Fixed-size 256-bit key material zeroized automatically on drop and redacted from `Debug`.
pub struct KeyBytes32 {
    inner: SecretBox<[u8; 32]>,
}

impl KeyBytes32 {
    /// Wrap a 32-byte key buffer in a zeroizing secret container.
    #[must_use]
    pub fn new(mut raw: [u8; 32]) -> Self {
        let secret = SecretBox::init_with_mut(|dst: &mut [u8; 32]| {
            dst.copy_from_slice(&raw);
        });
        raw.zeroize();
        Self { inner: secret }
    }

    /// Borrow the raw 32-byte key material inside tightly scoped cryptographic operations.
    #[must_use]
    pub fn expose(&self) -> &[u8; 32] {
        self.inner.expose_secret()
    }
}

impl fmt::Debug for KeyBytes32 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeyBytes32([REDACTED])")
    }
}

/// Build a length-prefixed domain-separated HKDF `info` buffer:
/// `LP("qrybase/v1/<label>") || LP("qb1") || LP(origin)`.
pub fn hkdf_info(label: &str, origin: &str) -> QbResult<Vec<u8>> {
    if label.is_empty() || origin.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "HKDF label and origin must be non-empty",
        ));
    }

    let full_label = format!("{DOMAIN_PREFIX}{label}");
    let mut out =
        Vec::with_capacity((4 + full_label.len()) + (4 + SUITE_ID.len()) + (4 + origin.len()));
    append_lp(&mut out, full_label.as_bytes())?;
    append_lp(&mut out, SUITE_ID.as_bytes())?;
    append_lp(&mut out, origin.as_bytes())?;
    Ok(out)
}

fn append_lp(buf: &mut Vec<u8>, bytes: &[u8]) -> QbResult<()> {
    let len = u32::try_from(bytes.len()).map_err(|_| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "length-prefixed component exceeds u32::MAX",
        )
    })?;
    buf.extend_from_slice(&len.to_be_bytes());
    buf.extend_from_slice(bytes);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hkdf_info_uses_big_endian_length_prefixes() {
        let info = hkdf_info("identity", "https://api.qrybase.dev").unwrap();
        let expected_label = b"qrybase/v1/identity";
        let expected_suite = b"qb1";
        let expected_origin = b"https://api.qrybase.dev";

        let mut expected = Vec::new();
        expected.extend_from_slice(&(expected_label.len() as u32).to_be_bytes());
        expected.extend_from_slice(expected_label);
        expected.extend_from_slice(&(expected_suite.len() as u32).to_be_bytes());
        expected.extend_from_slice(expected_suite);
        expected.extend_from_slice(&(expected_origin.len() as u32).to_be_bytes());
        expected.extend_from_slice(expected_origin);

        assert_eq!(info, expected);
    }

    #[test]
    fn hkdf_info_rejects_empty_inputs() {
        assert_eq!(
            hkdf_info("", "https://api.qrybase.dev").unwrap_err().code(),
            ErrorCode::InvalidArgument
        );
        assert_eq!(
            hkdf_info("identity", "").unwrap_err().code(),
            ErrorCode::InvalidArgument
        );
    }

    #[test]
    fn key_bytes_redacts_debug_output() {
        let key = KeyBytes32::new([0xAB; 32]);
        assert_eq!(format!("{key:?}"), "KeyBytes32([REDACTED])");
        assert_eq!(key.expose(), &[0xAB; 32]);
    }
}
