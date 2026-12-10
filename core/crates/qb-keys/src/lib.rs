//! Zero-I/O Suite `qb1` E2EE cryptographic engine (`CLOUD_AND_SYNC_SPEC.md` §3).
//!
//! Architectural invariant (`ARCHITECTURE.md` §3): `qb-keys` performs ZERO I/O—
//! no async runtime, no sockets, no filesystem, no database—and routes 100% of
//! cryptography through `aws-lc-rs`.

pub mod envelope;
pub mod hpke;
pub mod jws;
pub mod recovery;
pub mod sas;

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
    /// Wrap a 32-byte key buffer in a zeroizing secret container, zeroizing the caller's slice in place.
    #[must_use]
    pub fn from_mut(raw: &mut [u8; 32]) -> Self {
        let secret = SecretBox::init_with_mut(|dst: &mut [u8; 32]| {
            dst.copy_from_slice(raw);
        });
        raw.zeroize();
        Self { inner: secret }
    }

    /// Wrap a 32-byte key buffer in a zeroizing secret container.
    #[must_use]
    pub fn new(mut raw: [u8; 32]) -> Self {
        Self::from_mut(&mut raw)
    }

    /// Initialize a 32-byte key directly inside heap-allocated zeroizing storage without
    /// leaving an unzeroized copy on the caller's stack.
    pub fn try_init_with<F>(fill: F) -> QbResult<Self>
    where
        F: FnOnce(&mut [u8; 32]) -> QbResult<()>,
    {
        let mut init_err: Option<QbError> = None;
        let secret = SecretBox::init_with_mut(|dst: &mut [u8; 32]| {
            if let Err(e) = fill(dst) {
                dst.zeroize();
                init_err = Some(e);
            }
        });
        if let Some(err) = init_err {
            return Err(err);
        }
        Ok(Self { inner: secret })
    }

    /// Generate 32 cryptographically random bytes via `aws-lc-rs`.
    pub fn random() -> QbResult<Self> {
        Self::try_init_with(|dst| {
            aws_lc_rs::rand::fill(dst).map_err(|_| {
                QbError::new(
                    ErrorCode::CryptoFailed,
                    "CSPRNG failure generating 32-byte key",
                )
            })
        })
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

/// Append a 4-byte big-endian length-prefixed slice to `buf`.
pub fn append_lp(buf: &mut Vec<u8>, bytes: &[u8]) -> QbResult<()> {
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

/// Derive a 32-byte subkey using HKDF-SHA256 (`RFC 5869`) via `aws-lc-rs`.
pub fn hkdf_sha256_32(salt: &[u8], ikm: &[u8], info: &[u8]) -> QbResult<KeyBytes32> {
    let s = aws_lc_rs::hkdf::Salt::new(aws_lc_rs::hkdf::HKDF_SHA256, salt);
    let prk = s.extract(ikm);
    let info_slices = [info];
    let okm = prk
        .expand(&info_slices, aws_lc_rs::hkdf::HKDF_SHA256)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "HKDF expand failed"))?;
    KeyBytes32::try_init_with(|dst| {
        okm.fill(dst)
            .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "HKDF output fill failed"))
    })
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
    fn key_bytes_redacts_debug_output() {
        let key = KeyBytes32::new([0xAB; 32]);
        assert_eq!(format!("{key:?}"), "KeyBytes32([REDACTED])");
        assert_eq!(key.expose(), &[0xAB; 32]);
    }
}
