//! Recovery Key (`R`), ephemeral Ed25519 Identity Key (`IK`), and Account Keys (`ASK`, `AEK`).
//!
//! `CLOUD_AND_SYNC_SPEC.md` §3.1:
//! - Recovery Key: 256 random bits + 24-bit SHA-256 checksum = 280 bits = 56 Crockford Base32 chars
//!   formatted in 14 groups of 4.
//! - Identity Key (`IK`): derived ephemerally from `R` via HKDF (`qrybase/v1/identity`).

use crate::{KeyBytes32, hkdf_info, hkdf_sha256_32};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use qb_core::{ErrorCode, QbError, QbResult};
use zeroize::{Zeroize, Zeroizing};

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 256-bit zero-knowledge Recovery Key (`R`).
#[derive(Debug)]
pub struct RecoveryKey {
    secret: KeyBytes32,
}

impl RecoveryKey {
    /// Generate a fresh random 256-bit Recovery Key.
    pub fn generate() -> QbResult<Self> {
        Ok(Self {
            secret: KeyBytes32::random()?,
        })
    }

    /// Wrap an existing 32-byte Recovery Key seed.
    #[must_use]
    pub fn from_bytes(raw: [u8; 32]) -> Self {
        Self {
            secret: KeyBytes32::new(raw),
        }
    }

    /// Encode as 56 Crockford Base32 characters separated into 14 groups of 4 (`XXXX-XXXX-...`).
    #[must_use]
    pub fn format_crockford(&self) -> Zeroizing<String> {
        let raw = self.secret.expose();
        let sum = digest(&SHA256, raw);
        let mut payload = [0u8; 35];
        payload[..32].copy_from_slice(raw);
        payload[32..35].copy_from_slice(&sum.as_ref()[..3]);

        // 35 bytes = 280 bits = 56 exact 5-bit Base32 symbols.
        let mut chars = Vec::with_capacity(56);
        let mut bit_buf: u32 = 0;
        let mut bits: u8 = 0;
        for byte in payload {
            bit_buf = (bit_buf << 8) | u32::from(byte);
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                let idx = ((bit_buf >> bits) & 0x1F) as usize;
                chars.push(CROCKFORD[idx] as char);
            }
        }
        payload.zeroize();

        let mut grouped = String::with_capacity(56 + 13);
        for (i, ch) in chars.iter().enumerate() {
            if i > 0 && i % 4 == 0 {
                grouped.push('-');
            }
            grouped.push(*ch);
        }
        chars.zeroize();
        Zeroizing::new(grouped)
    }

    /// Parse a Crockford Base32 Recovery Key string (ignoring hyphens/spaces) and verify its 24-bit checksum.
    pub fn parse_crockford(input: &str) -> QbResult<Self> {
        let mut symbols = [0u8; 56];
        let mut count = 0usize;
        for ch in input.chars() {
            if ch == '-' || ch.is_ascii_whitespace() {
                continue;
            }
            let Some(val) = decode_crockford_char(ch) else {
                symbols.zeroize();
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "invalid Crockford Base32 character in Recovery Key",
                ));
            };
            if count >= symbols.len() {
                symbols.zeroize();
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "Recovery Key must contain exactly 56 Crockford Base32 characters",
                ));
            }
            symbols[count] = val;
            count += 1;
        }
        if count != symbols.len() {
            symbols.zeroize();
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "Recovery Key must contain exactly 56 Crockford Base32 characters",
            ));
        }

        let mut payload = [0u8; 35];
        let mut bit_buf: u32 = 0;
        let mut bits: u8 = 0;
        let mut out_idx = 0usize;
        for &sym in &symbols {
            bit_buf = (bit_buf << 5) | u32::from(sym);
            bits += 5;
            if bits >= 8 {
                bits -= 8;
                payload[out_idx] = ((bit_buf >> bits) & 0xFF) as u8;
                out_idx += 1;
            }
        }
        symbols.zeroize();

        let sum = digest(&SHA256, &payload[..32]);
        let checksum_ok = payload[32] == sum.as_ref()[0]
            && payload[33] == sum.as_ref()[1]
            && payload[34] == sum.as_ref()[2];
        if !checksum_ok {
            payload.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "Recovery Key checksum verification failed",
            ));
        }

        let mut raw = [0u8; 32];
        raw.copy_from_slice(&payload[..32]);
        payload.zeroize();
        Ok(Self {
            secret: KeyBytes32::from_mut(&mut raw),
        })
    }

    /// Ephemerally derive the Ed25519 Identity Key (`IK`) seed for a specific server origin.
    pub fn derive_identity_keypair(&self, origin: &str) -> QbResult<Ed25519KeyPair> {
        let info = hkdf_info("identity", origin)?;
        let seed = hkdf_sha256_32(b"", self.secret.expose(), &info)?;
        Ed25519KeyPair::from_seed_unchecked(seed.expose())
            .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "failed to derive Ed25519 IK"))
    }

    /// Derive the 256-bit key used to seal the Recovery Blob containing `(ASK, AEK)`.
    pub fn derive_recovery_blob_key(&self, origin: &str) -> QbResult<KeyBytes32> {
        let info = hkdf_info("recovery-blob", origin)?;
        hkdf_sha256_32(b"", self.secret.expose(), &info)
    }

    /// Return the raw 32-byte public key of the derived Identity Key (`IK`).
    pub fn identity_public_key(&self, origin: &str) -> QbResult<[u8; 32]> {
        let kp = self.derive_identity_keypair(origin)?;
        let mut out = [0u8; 32];
        out.copy_from_slice(kp.public_key().as_ref());
        Ok(out)
    }
}

fn decode_crockford_char(ch: char) -> Option<u8> {
    let up = ch.to_ascii_uppercase();
    let normalized = match up {
        'O' => '0',
        'I' | 'L' => '1',
        other => other,
    };
    CROCKFORD
        .iter()
        .position(|&c| c as char == normalized)
        .map(|pos| pos as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_key_crockford_roundtrip_and_checksum() {
        let rk = RecoveryKey::generate().unwrap();
        let formatted = rk.format_crockford();
        // 56 chars + 13 hyphens = 69 chars, 14 groups of 4.
        assert_eq!(formatted.len(), 69);
        assert_eq!(formatted.split('-').count(), 14);

        let parsed = RecoveryKey::parse_crockford(&formatted.to_lowercase()).unwrap();
        assert_eq!(parsed.secret.expose(), rk.secret.expose());

        // Flip one character -> checksum MUST fail.
        let mut tampered = formatted.as_str().to_owned();
        let replacement = if tampered.starts_with('0') { "1" } else { "0" };
        tampered.replace_range(0..1, replacement);
        assert_eq!(
            RecoveryKey::parse_crockford(&tampered).unwrap_err().code(),
            ErrorCode::CryptoFailed
        );

        // Ephemeral IK derivation is deterministic per origin and distinct across origins.
        let ik_cloud = rk.identity_public_key("https://api.qrybase.dev").unwrap();
        let ik_cloud2 = parsed
            .identity_public_key("https://api.qrybase.dev")
            .unwrap();
        let ik_self = rk
            .identity_public_key("https://qrybase.acme.internal")
            .unwrap();
        assert_eq!(ik_cloud, ik_cloud2);
        assert_ne!(ik_cloud, ik_self);
    }
}
