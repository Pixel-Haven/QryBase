//! Destination-bound `AES-256-GCM` secret envelopes with ISO/IEC 7816-4 bucket padding
//! and backward-chaining Key Ring wrapping (`CLOUD_AND_SYNC_SPEC.md` §3).

use crate::{KeyBytes32, append_lp, hkdf_sha256_32};
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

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
    fn to_aad_bytes(&self) -> QbResult<Vec<u8>> {
        let mut aad = Vec::with_capacity(128);
        append_lp(&mut aad, b"qrybase/v1/secret_envelope")?;
        append_lp(&mut aad, self.origin.as_bytes())?;
        append_lp(&mut aad, self.scope.as_bytes())?;
        append_lp(&mut aad, self.parent_kind.as_bytes())?;
        append_lp(&mut aad, self.record_id.as_bytes())?;
        append_lp(&mut aad, self.secret_kind.as_bytes())?;
        aad.extend_from_slice(&self.kv.to_be_bytes());
        Ok(aad)
    }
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
    let mut padded = Vec::with_capacity(target);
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
    let json_res = serde_json::to_vec(&payload);
    payload.secret.zeroize();
    let mut plain_json = json_res
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "failed to encode envelope payload"))?;
    let pad_res = pad_iso7816_bucket(&plain_json);
    plain_json.zeroize();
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

    let unbound = match UnboundKey::new(&AES_256_GCM, scope_key.expose()) {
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
    if key
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(&aad),
            &mut padded,
        )
        .is_err()
    {
        padded.zeroize();
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "envelope AES-256-GCM seal failed",
        ));
    }

    Ok(SealedSecretEnvelope {
        suite: crate::SUITE_ID.to_owned(),
        kv: ctx.kv,
        nonce: URL_SAFE_NO_PAD.encode(nonce_bytes),
        ciphertext: URL_SAFE_NO_PAD.encode(&padded),
    })
}

/// Decrypt a `secret_envelope`, verifying AAD context AND exact destination binding.
pub fn open_secret_envelope(
    scope_key: &KeyBytes32,
    ctx: &EnvelopeContext<'_>,
    envelope: &SealedSecretEnvelope,
    expected_dest: &SecretDestination,
) -> QbResult<String> {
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

    let unbound = UnboundKey::new(&AES_256_GCM, scope_key.expose())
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

    Ok(parsed.secret)
}

/// Backward-chaining Key Ring link encrypting `prev_key` (`K_(v-1)`) under `next_key` (`K_v`).
pub fn wrap_key_ring_link(
    next_key: &KeyBytes32,
    prev_key: &KeyBytes32,
    origin: &str,
    scope: &str,
    next_kv: u64,
) -> QbResult<Vec<u8>> {
    let mut aad = Vec::new();
    append_lp(&mut aad, b"qrybase/v1/key_ring")?;
    append_lp(&mut aad, origin.as_bytes())?;
    append_lp(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&next_kv.to_be_bytes());

    let nonce_key = hkdf_sha256_32(&next_kv.to_be_bytes(), next_key.expose(), &aad)?;
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&nonce_key.expose()[..12]);

    let unbound = UnboundKey::new(&AES_256_GCM, next_key.expose())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "key ring AES init failed"))?;
    let key = LessSafeKey::new(unbound);

    let mut buf = prev_key.expose().to_vec();
    if key
        .seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce_bytes),
            Aad::from(&aad),
            &mut buf,
        )
        .is_err()
    {
        buf.zeroize();
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "key ring wrap failed",
        ));
    }
    Ok(buf)
}

/// Unwrap a backward-chaining Key Ring link recovering `K_(v-1)` from `K_v`.
pub fn unwrap_key_ring_link(
    next_key: &KeyBytes32,
    wrapped: &[u8],
    origin: &str,
    scope: &str,
    next_kv: u64,
) -> QbResult<KeyBytes32> {
    let mut aad = Vec::new();
    append_lp(&mut aad, b"qrybase/v1/key_ring")?;
    append_lp(&mut aad, origin.as_bytes())?;
    append_lp(&mut aad, scope.as_bytes())?;
    aad.extend_from_slice(&next_kv.to_be_bytes());

    let nonce_key = hkdf_sha256_32(&next_kv.to_be_bytes(), next_key.expose(), &aad)?;
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&nonce_key.expose()[..12]);

    let unbound = UnboundKey::new(&AES_256_GCM, next_key.expose())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "key ring AES init failed"))?;
    let key = LessSafeKey::new(unbound);

    let mut buf = wrapped.to_vec();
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
    let raw = raw_res
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid unwrapped key length"))?;
    Ok(KeyBytes32::new(raw))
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
        assert_eq!(opened, "super-secret-pw");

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
