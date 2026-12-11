//! Destination-bound `AES-256-GCM` secret envelopes with ISO/IEC 7816-4 bucket padding
//! and backward-chaining Key Ring wrapping (`CLOUD_AND_SYNC_SPEC.md` §3).

use crate::{KeyBytes32, append_lp, hkdf_info, hkdf_sha256_32};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

/// ISO/IEC 7816-4 bucket sizes preventing secret-length leakage (`64..4096` bytes).
const BUCKET_SIZES: &[usize] = &[64, 128, 256, 512, 1024, 2048, 4096];

/// Connection destination bound cryptographically inside every `secret_envelope`.
///
/// If a hostile sync server alters `host`, `port`, `tls`, or `ssh_route` on the
/// parent connection record, `open_secret_envelope` detects the mismatch and
/// refuses to release the credential (`CLOUD_AND_SYNC_SPEC.md` §3.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretDestination {
    pub engine: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub database: String,
    pub tls: String,
    pub ssh_route: String,
}

/// Immutable AAD context binding a `secret_envelope` to its exact origin, scope, and record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvelopeContext<'a> {
    pub origin: &'a str,
    pub scope: &'a str,
    pub parent_kind: &'a str,
    pub record_id: &'a str,
    pub secret_kind: &'a str,
    pub kv: u64,
}

impl EnvelopeContext<'_> {
    fn validate(&self) -> QbResult<()> {
        if self.origin.is_empty()
            || self.scope.is_empty()
            || self.parent_kind.is_empty()
            || self.record_id.is_empty()
            || self.secret_kind.is_empty()
            || self.kv == 0
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "envelope context fields must be non-empty and kv >= 1",
            ));
        }
        Ok(())
    }

    fn to_aad_bytes(&self) -> QbResult<Vec<u8>> {
        self.validate()?;
        let mut aad = Vec::with_capacity(144);
        append_lp(&mut aad, b"qrybase/v1/secret_envelope")?;
        append_lp(&mut aad, crate::SUITE_ID.as_bytes())?;
        append_lp(&mut aad, self.origin.as_bytes())?;
        append_lp(&mut aad, self.scope.as_bytes())?;
        append_lp(&mut aad, self.parent_kind.as_bytes())?;
        append_lp(&mut aad, self.record_id.as_bytes())?;
        append_lp(&mut aad, self.secret_kind.as_bytes())?;
        aad.extend_from_slice(&self.kv.to_be_bytes());
        Ok(aad)
    }
}

/// Derive a dedicated AES-256-GCM subkey for `secret_envelope` sealing (cryptographically
/// separated from `key_ring` wrapping subkeys).
fn derive_envelope_subkey(
    scope_key: &KeyBytes32,
    ctx: &EnvelopeContext<'_>,
) -> QbResult<KeyBytes32> {
    ctx.validate()?;
    let mut info = hkdf_info("secret_envelope_key", ctx.origin)?;
    append_lp(&mut info, ctx.scope.as_bytes())?;
    info.extend_from_slice(&ctx.kv.to_be_bytes());
    hkdf_sha256_32(b"", scope_key.expose(), &info)
}

/// Derive a dedicated AES-256-GCM subkey for Key Ring wrapping (cryptographically separated
/// from `secret_envelope` sealing subkeys).
fn derive_keyring_subkey(
    next_key: &KeyBytes32,
    origin: &str,
    scope: &str,
    next_kv: u64,
) -> QbResult<KeyBytes32> {
    if origin.is_empty() || scope.is_empty() || next_kv < 2 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "key ring link requires non-empty origin/scope and next_kv >= 2",
        ));
    }
    let mut info = hkdf_info("key_ring_key", origin)?;
    append_lp(&mut info, scope.as_bytes())?;
    info.extend_from_slice(&next_kv.to_be_bytes());
    hkdf_sha256_32(b"", next_key.expose(), &info)
}

/// Wire representation stored inside a synced `secret_envelope` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SealedSecretEnvelope {
    pub suite: String,
    pub kv: u64,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Serialize, Deserialize)]
struct SecretEnvelopePlaintext {
    v: u8,
    secret: String,
    dest: SecretDestination,
}

/// Pad `plaintext` using ISO/IEC 7816-4 (`0x80` followed by `0x00`s) to the next bucket boundary.
pub fn pad_iso7816_bucket(plaintext: &[u8]) -> QbResult<Vec<u8>> {
    let min_len = plaintext.len() + 1;
    let target = BUCKET_SIZES
        .iter()
        .copied()
        .find(|&b| b >= min_len)
        .unwrap_or_else(|| min_len.div_ceil(4096) * 4096);
    // Reserve room for the 16-byte AES-256-GCM tag up front so sealing never reallocates.
    let mut padded = Vec::with_capacity(target.saturating_add(AES_256_GCM.tag_len()));
    padded.extend_from_slice(plaintext);
    padded.push(0x80);
    padded.resize(target, 0x00);
    Ok(padded)
}

/// Remove ISO/IEC 7816-4 padding, failing on malformed padding.
pub fn unpad_iso7816_bucket(padded: &[u8]) -> QbResult<Vec<u8>> {
    let pos = padded
        .iter()
        .rposition(|&b| b != 0x00)
        .ok_or_else(|| QbError::new(ErrorCode::CryptoFailed, "invalid ISO 7816-4 padding"))?;
    if padded[pos] != 0x80 {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "missing 0x80 marker in ISO 7816-4 padding",
        ));
    }
    Ok(padded[..pos].to_vec())
}

/// Encrypt a secret bound to `dest` and `ctx` under `scope_key` using `AES-256-GCM`.
pub fn seal_secret_envelope(
    scope_key: &KeyBytes32,
    ctx: &EnvelopeContext<'_>,
    secret: &str,
    dest: &SecretDestination,
) -> QbResult<SealedSecretEnvelope> {
    let mut payload = SecretEnvelopePlaintext {
        v: 1,
        secret: secret.to_owned(),
        dest: dest.clone(),
    };
    // Pre-allocate worst-case escaped JSON capacity so serde_json never reallocates
    // and abandons an unzeroized heap copy of `payload.secret`.
    let est_cap = 256usize
        .saturating_add(secret.len().saturating_mul(6))
        .saturating_add(
            dest.engine
                .len()
                .saturating_add(dest.host.len())
                .saturating_add(dest.user.len())
                .saturating_add(dest.database.len())
                .saturating_add(dest.tls.len())
                .saturating_add(dest.ssh_route.len())
                .saturating_mul(6),
        );
    let mut plain_json = Zeroizing::new(Vec::with_capacity(est_cap));
    let json_res = serde_json::to_writer(&mut *plain_json, &payload);
    payload.secret.zeroize();
    json_res
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "failed to encode envelope payload"))?;
    let pad_res = pad_iso7816_bucket(&plain_json);
    drop(plain_json);
    let mut padded = pad_res?;

    let mut nonce_bytes = [0u8; 12];
    if aws_lc_rs::rand::fill(&mut nonce_bytes).is_err() {
        padded.zeroize();
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "CSPRNG failure generating nonce",
        ));
    }
    let aad = match ctx.to_aad_bytes() {
        Ok(a) => a,
        Err(e) => {
            padded.zeroize();
            return Err(e);
        }
    };

    let env_subkey = match derive_envelope_subkey(scope_key, ctx) {
        Ok(k) => k,
        Err(e) => {
            padded.zeroize();
            return Err(e);
        }
    };
    let unbound = match UnboundKey::new(&AES_256_GCM, env_subkey.expose()) {
        Ok(k) => k,
        Err(_) => {
            padded.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "AES-256-GCM key init failed",
            ));
        }
    };
    let key = LessSafeKey::new(unbound);
    let tag = match key.seal_in_place_separate_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(&aad),
        &mut padded,
    ) {
        Ok(t) => t,
        Err(_) => {
            padded.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "envelope AES-256-GCM seal failed",
            ));
        }
    };
    padded.extend_from_slice(tag.as_ref());

    Ok(SealedSecretEnvelope {
        suite: crate::SUITE_ID.to_owned(),
        kv: ctx.kv,
        nonce: URL_SAFE_NO_PAD.encode(nonce_bytes),
        ciphertext: URL_SAFE_NO_PAD.encode(&padded),
    })
}

/// Decrypt a `secret_envelope`, verifying AAD context AND exact destination binding.
/// Returns a [`Zeroizing<String>`] so decrypted credentials are automatically scrubbed on drop.
pub fn open_secret_envelope(
    scope_key: &KeyBytes32,
    ctx: &EnvelopeContext<'_>,
    envelope: &SealedSecretEnvelope,
    expected_dest: &SecretDestination,
) -> QbResult<Zeroizing<String>> {
    if envelope.suite != crate::SUITE_ID {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "unsupported secret envelope suite",
        ));
    }
    if envelope.kv != ctx.kv {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "secret envelope key version mismatch",
        ));
    }
    let nonce_vec = URL_SAFE_NO_PAD
        .decode(&envelope.nonce)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid envelope nonce encoding"))?;
    let nonce_bytes: [u8; 12] = nonce_vec
        .try_into()
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid envelope nonce length"))?;
    let mut ct = URL_SAFE_NO_PAD
        .decode(&envelope.ciphertext)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid envelope ciphertext"))?;
    let aad = ctx.to_aad_bytes()?;

    let env_subkey = derive_envelope_subkey(scope_key, ctx)?;
    let unbound = UnboundKey::new(&AES_256_GCM, env_subkey.expose())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "AES-256-GCM key init failed"))?;
    let key = LessSafeKey::new(unbound);
    let decrypted = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(&aad),
            &mut ct,
        )
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "envelope authentication failed"))?;

    let unpadded_res = unpad_iso7816_bucket(decrypted);
    ct.zeroize();
    let mut unpadded = unpadded_res?;
    let parsed_res: Result<SecretEnvelopePlaintext, _> = serde_json::from_slice(&unpadded);
    unpadded.zeroize();
    let mut parsed = parsed_res
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "malformed envelope plaintext"))?;

    if parsed.v != 1 {
        parsed.secret.zeroize();
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "unsupported envelope plaintext version",
        ));
    }
    if &parsed.dest != expected_dest {
        parsed.secret.zeroize();
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "destination mismatch: secret blocked from releasing to altered target",
        ));
    }

    Ok(Zeroizing::new(parsed.secret))
}

/// Backward-chaining Key Ring link encrypting `prev_key` (`K_(v-1)`) under a domain-separated
/// subkey derived from `next_key` (`K_v`) with a fresh random 96-bit CSPRNG nonce
/// (`nonce[12] || ciphertext[32] || tag[16]`, 60 bytes total — eliminating nonce-reuse exposure).
pub fn wrap_key_ring_link(
    next_key: &KeyBytes32,
    prev_key: &KeyBytes32,
    origin: &str,
    scope: &str,
    next_kv: u64,
) -> QbResult<Vec<u8>> {
    let ring_subkey = derive_keyring_subkey(next_key, origin, scope, next_kv)?;

    let mut aad = Vec::new();
    append_lp(&mut aad, b"qrybase/v1/key_ring")?;
    append_lp(&mut aad, crate::SUITE_ID.as_bytes())?;
    append_lp(&mut aad, origin.as_bytes())?;
    append_lp(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&next_kv.to_be_bytes());

    let mut nonce_bytes = [0u8; 12];
    aws_lc_rs::rand::fill(&mut nonce_bytes).map_err(|_| {
        QbError::new(
            ErrorCode::CryptoFailed,
            "CSPRNG failure generating key ring nonce",
        )
    })?;

    let unbound = UnboundKey::new(&AES_256_GCM, ring_subkey.expose())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "key ring AES init failed"))?;
    let key = LessSafeKey::new(unbound);

    let mut buf = Vec::with_capacity(32 + AES_256_GCM.tag_len());
    buf.extend_from_slice(prev_key.expose());
    let tag = match key.seal_in_place_separate_tag(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(&aad),
        &mut buf,
    ) {
        Ok(t) => t,
        Err(_) => {
            buf.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "key ring wrap failed",
            ));
        }
    };
    buf.extend_from_slice(tag.as_ref());
    let mut out = Vec::with_capacity(12 + buf.len());
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&buf);
    buf.zeroize();
    Ok(out)
}

/// Unwrap a backward-chaining Key Ring link recovering `K_(v-1)` from `K_v`.
pub fn unwrap_key_ring_link(
    next_key: &KeyBytes32,
    wrapped: &[u8],
    origin: &str,
    scope: &str,
    next_kv: u64,
) -> QbResult<KeyBytes32> {
    // Expected wire format: 12-byte random nonce + 32-byte ciphertext + 16-byte GCM tag = 60 bytes.
    if wrapped.len() != 60 {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "invalid wrapped key ring link length",
        ));
    }
    let ring_subkey = derive_keyring_subkey(next_key, origin, scope, next_kv)?;

    let mut aad = Vec::new();
    append_lp(&mut aad, b"qrybase/v1/key_ring")?;
    append_lp(&mut aad, crate::SUITE_ID.as_bytes())?;
    append_lp(&mut aad, origin.as_bytes())?;
    append_lp(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&next_kv.to_be_bytes());

    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&wrapped[..12]);

    let unbound = UnboundKey::new(&AES_256_GCM, ring_subkey.expose())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "key ring AES init failed"))?;
    let key = LessSafeKey::new(unbound);

    let mut buf = wrapped[12..].to_vec();
    let plain = match key.open_in_place(
        Nonce::assume_unique_for_key(nonce_bytes),
        Aad::from(&aad),
        &mut buf,
    ) {
        Ok(p) => p,
        Err(_) => {
            buf.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "key ring authentication failed",
            ));
        }
    };
    let raw_res: Result<[u8; 32], _> = plain.try_into();
    buf.zeroize();
    let mut raw = raw_res
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid unwrapped key length"))?;
    Ok(KeyBytes32::from_mut(&mut raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destination_bound_secret_envelope_blocks_exfiltration() {
        let scope_key = KeyBytes32::random().unwrap();
        let ctx = EnvelopeContext {
            origin: "https://api.qrybase.dev",
            scope: "personal",
            parent_kind: "connection",
            record_id: "conn-prod-1",
            secret_kind: "db_password",
            kv: 1,
        };
        let dest = SecretDestination {
            engine: "postgres".to_owned(),
            host: "10.0.4.12".to_owned(),
            port: 5432,
            user: "billing".to_owned(),
            database: "billing".to_owned(),
            tls: "verify_full".to_owned(),
            ssh_route: "bastion-prod:22".to_owned(),
        };

        let sealed = seal_secret_envelope(&scope_key, &ctx, "super-secret-pw", &dest).unwrap();
        let opened = open_secret_envelope(&scope_key, &ctx, &sealed, &dest).unwrap();
        assert_eq!(opened.as_str(), "super-secret-pw");

        // Simulate hostile server rewriting host to attacker endpoint -> MUST block!
        let mut hijacked = dest.clone();
        hijacked.host = "evil.attacker.invalid".to_owned();
        let err = open_secret_envelope(&scope_key, &ctx, &sealed, &hijacked).unwrap_err();
        assert_eq!(err.code(), ErrorCode::CryptoFailed);
    }

    #[test]
    fn key_ring_backward_chaining_recovers_previous_keys() {
        let k1 = KeyBytes32::random().unwrap();
        let k2 = KeyBytes32::random().unwrap();
        let k3 = KeyBytes32::random().unwrap();

        let link2 = wrap_key_ring_link(&k2, &k1, "https://api.qrybase.dev", "team:1", 2).unwrap();
        let link3 = wrap_key_ring_link(&k3, &k2, "https://api.qrybase.dev", "team:1", 3).unwrap();

        let rec_k2 =
            unwrap_key_ring_link(&k3, &link3, "https://api.qrybase.dev", "team:1", 3).unwrap();
        let rec_k1 =
            unwrap_key_ring_link(&rec_k2, &link2, "https://api.qrybase.dev", "team:1", 2).unwrap();
        assert_eq!(rec_k1.expose(), k1.expose());
    }
}
