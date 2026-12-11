//! Out-of-process Tier-2 Driver Plugin ABI (`PluginProtocol v1`) and offline
//! Ed25519 registry manifest + SHA-256 binary verification (`ARCHITECTURE.md` §6).

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Protocol version spoken over private Unix sockets / Windows named pipes.
pub const PLUGIN_PROTOCOL_VERSION: u32 = 1;

/// Required `schema_version` for signed plugin registry manifests (`plugins/v3.json`).
pub const PLUGIN_MANIFEST_SCHEMA_VERSION: u32 = 3;

/// Domain-separation prefix prepended to raw manifest bytes before Ed25519 signing/verification.
pub const MANIFEST_SIGNATURE_DOMAIN: &[u8] = b"qrybase/v1/plugin_manifest\0";

/// Maximum single length-prefixed RPC frame size (16 MiB).
pub const MAX_RPC_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Entry inside `updates.qrybase.dev/plugins/v3.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRegistryEntry {
    pub id: String,
    pub display_name: String,
    pub version: String,
    pub engine: String,
    pub target_triple: String,
    pub download_url: String,
    pub sha256_hex: String,
}

/// Signed Tier-2 driver plugin catalog (`plugins/v3.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRegistryManifest {
    pub schema_version: u32,
    pub published_at: String,
    pub plugins: Vec<PluginRegistryEntry>,
}

/// Build the domain-separated byte vector signed by `plugins/v3.json.sig`.
#[must_use]
pub fn manifest_signing_payload(manifest_bytes: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(MANIFEST_SIGNATURE_DOMAIN.len() + manifest_bytes.len());
    payload.extend_from_slice(MANIFEST_SIGNATURE_DOMAIN);
    payload.extend_from_slice(manifest_bytes);
    payload
}

fn validate_safe_token(value: &str, field: &str) -> QbResult<()> {
    if value.is_empty() || value.len() > 128 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("plugin manifest field '{field}' must be 1..=128 characters"),
        ));
    }
    if value == "."
        || value.starts_with(['.', '-'])
        || value.ends_with('.')
        || value.contains("..")
        || !value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("plugin manifest field '{field}' contains unsafe characters"),
        ));
    }
    Ok(())
}

fn validate_manifest(manifest: &PluginRegistryManifest) -> QbResult<()> {
    if manifest.schema_version != PLUGIN_MANIFEST_SCHEMA_VERSION {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!(
                "unsupported plugin manifest schema_version {} (expected {PLUGIN_MANIFEST_SCHEMA_VERSION})",
                manifest.schema_version
            ),
        ));
    }
    if manifest.published_at.trim().is_empty()
        || manifest.published_at.chars().any(|c| c.is_control())
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "plugin manifest published_at is empty or invalid",
        ));
    }
    let mut seen: HashSet<(String, String)> = HashSet::with_capacity(manifest.plugins.len());
    for entry in &manifest.plugins {
        validate_safe_token(&entry.id, "id")?;
        validate_safe_token(&entry.version, "version")?;
        validate_safe_token(&entry.engine, "engine")?;
        validate_safe_token(&entry.target_triple, "target_triple")?;
        if entry.display_name.trim().is_empty()
            || entry.display_name.len() > 128
            || entry.display_name.chars().any(|c| c.is_control())
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "plugin manifest display_name is invalid",
            ));
        }
        let Some(after_scheme) = entry.download_url.strip_prefix("https://") else {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!("plugin '{}' download_url must use https://", entry.id),
            ));
        };
        let authority = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
        let host = authority.split(':').next().unwrap_or("");
        if host.is_empty()
            || authority.contains('@')
            || entry.download_url.contains('\\')
            || entry
                .download_url
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "plugin '{}' download_url must have a valid https:// host",
                    entry.id
                ),
            ));
        }
        let hex = entry.sha256_hex.trim();
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!("plugin '{}' has invalid sha256_hex", entry.id),
            ));
        }
        if !seen.insert((
            entry.id.to_ascii_lowercase(),
            entry.target_triple.to_ascii_lowercase(),
        )) {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "duplicate plugin entry for ({}, {})",
                    entry.id, entry.target_triple
                ),
            ));
        }
    }
    Ok(())
}

/// Verify an Ed25519 detached signature (`plugins/v3.json.sig`) over domain-separated
/// manifest bytes using PixelHaven's pinned public key (`QryBasePluginRegistryPublicEDKey`)
/// or an enterprise self-hosted mirror public key, and validate all manifest invariants.
pub fn verify_manifest_signature(
    manifest_bytes: &[u8],
    signature_b64url: &str,
    registry_pub_key: &[u8; 32],
) -> QbResult<PluginRegistryManifest> {
    let sig = URL_SAFE_NO_PAD
        .decode(signature_b64url.trim())
        .map_err(|_| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "invalid base64url manifest signature",
            )
        })?;
    let payload = manifest_signing_payload(manifest_bytes);
    UnparsedPublicKey::new(&ED25519, registry_pub_key)
        .verify(&payload, &sig)
        .map_err(|_| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "plugin registry Ed25519 signature verification failed",
            )
        })?;
    let manifest: PluginRegistryManifest = serde_json::from_slice(manifest_bytes).map_err(|e| {
        QbError::new(
            ErrorCode::InvalidArgument,
            format!("invalid plugin registry JSON: {e}"),
        )
    })?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

/// Verify a downloaded plugin binary matches its signed SHA-256 digest before execution.
pub fn verify_binary_sha256(binary_bytes: &[u8], expected_hex: &str) -> QbResult<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "invalid expected SHA-256 hex digest",
        ));
    }
    let sum = digest(&SHA256, binary_bytes);
    let mut actual = String::with_capacity(64);
    for &b in sum.as_ref() {
        use core::fmt::Write;
        let _ = write!(&mut actual, "{b:02x}");
    }
    if verify_slices_are_equal(actual.as_bytes(), expected.as_bytes()).is_err() {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "plugin binary SHA-256 checksum mismatch",
        ));
    }
    Ok(())
}

/// Validate a plugin handshake protocol version before dispatching RPC requests.
pub fn validate_handshake(protocol_version: u32) -> QbResult<()> {
    if protocol_version != PLUGIN_PROTOCOL_VERSION {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!(
                "incompatible plugin protocol version {protocol_version} (expected {PLUGIN_PROTOCOL_VERSION})"
            ),
        ));
    }
    Ok(())
}

/// RPC message envelope exchanged between `qrybase-core` and an isolated Tier-2 driver process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PluginRpcMessage {
    Handshake {
        protocol_version: u32,
        engine: String,
    },
    ExecuteQuery {
        request_id: u64,
        sql: String,
        max_rows: Option<u64>,
    },
    CancelQuery {
        request_id: u64,
    },
    Ok {
        request_id: u64,
        payload_json: String,
    },
    Error {
        request_id: u64,
        code: String,
        message: String,
    },
}

/// Encode a length-prefixed binary RPC frame (`[u32 big-endian length][UTF-8 JSON]`).
pub fn encode_rpc_frame(msg: &PluginRpcMessage) -> QbResult<Vec<u8>> {
    let payload = serde_json::to_vec(msg)
        .map_err(|e| QbError::new(ErrorCode::Internal, format!("encode RPC message: {e}")))?;
    if payload.len() > MAX_RPC_FRAME_BYTES {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "RPC frame exceeds 16 MiB limit",
        ));
    }
    let len = u32::try_from(payload.len())
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "RPC frame overflow"))?;
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&len.to_be_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Decode a single length-prefixed RPC frame.
pub fn decode_rpc_frame(frame: &[u8]) -> QbResult<PluginRpcMessage> {
    if frame.len() < 4 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "truncated RPC frame header",
        ));
    }
    let len = u32::from_be_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
    if len > MAX_RPC_FRAME_BYTES || frame.len() != 4 + len {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "invalid RPC frame length",
        ));
    }
    serde_json::from_slice(&frame[4..]).map_err(|e| {
        QbError::new(
            ErrorCode::InvalidArgument,
            format!("invalid RPC payload JSON: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

    fn sign_manifest(kp: &Ed25519KeyPair, raw: &[u8]) -> String {
        let payload = manifest_signing_payload(raw);
        let sig = kp.sign(&payload);
        URL_SAFE_NO_PAD.encode(sig.as_ref())
    }

    #[test]
    fn verifies_signed_plugin_manifest_sha256_and_rpc_frames()
    -> Result<(), Box<dyn std::error::Error>> {
        let kp = Ed25519KeyPair::from_seed_unchecked(&[7u8; 32])
            .map_err(|_| "failed to construct test Ed25519 keypair")?;
        let pub_arr: [u8; 32] = kp
            .public_key()
            .as_ref()
            .try_into()
            .map_err(|_| "invalid pubkey length")?;

        let fake_bin = b"qrybase-oracle-plugin-elf-binary";
        let bin_sum = digest(&SHA256, fake_bin);
        let mut hex = String::new();
        for &b in bin_sum.as_ref() {
            use core::fmt::Write;
            let _ = write!(&mut hex, "{b:02x}");
        }

        let manifest = PluginRegistryManifest {
            schema_version: 3,
            published_at: "2026-12-10T00:00:00Z".to_owned(),
            plugins: vec![PluginRegistryEntry {
                id: "oracle".to_owned(),
                display_name: "Oracle Database".to_owned(),
                version: "1.0.0".to_owned(),
                engine: "oracle".to_owned(),
                target_triple: "aarch64-apple-darwin".to_owned(),
                download_url: "https://updates.qrybase.dev/plugins/oracle-1.0.0-arm64.tar.gz"
                    .to_owned(),
                sha256_hex: hex.clone(),
            }],
        };

        let raw = serde_json::to_vec(&manifest)?;
        let sig_b64 = sign_manifest(&kp, &raw);

        let verified = verify_manifest_signature(&raw, &sig_b64, &pub_arr)?;
        assert_eq!(verified.plugins[0].id, "oracle");
        assert!(verify_manifest_signature(b"{}", &sig_b64, &pub_arr).is_err());

        // Raw non-domain-separated signature MUST fail verification.
        let raw_sig = URL_SAFE_NO_PAD.encode(kp.sign(&raw).as_ref());
        assert!(verify_manifest_signature(&raw, &raw_sig, &pub_arr).is_err());

        // Reject path-traversal ID, http:// download URL, wrong schema_version, duplicate entry.
        let mut bad_id = manifest.clone();
        bad_id.plugins[0].id = "../../evil".to_owned();
        let bad_id_raw = serde_json::to_vec(&bad_id)?;
        assert!(
            verify_manifest_signature(&bad_id_raw, &sign_manifest(&kp, &bad_id_raw), &pub_arr)
                .is_err()
        );

        let mut bad_url = manifest.clone();
        bad_url.plugins[0].download_url = "http://evil.example/plugin.tar.gz".to_owned();
        let bad_url_raw = serde_json::to_vec(&bad_url)?;
        assert!(
            verify_manifest_signature(&bad_url_raw, &sign_manifest(&kp, &bad_url_raw), &pub_arr)
                .is_err()
        );

        let mut dup = manifest.clone();
        dup.plugins.push(manifest.plugins[0].clone());
        let dup_raw = serde_json::to_vec(&dup)?;
        assert!(
            verify_manifest_signature(&dup_raw, &sign_manifest(&kp, &dup_raw), &pub_arr).is_err()
        );

        verify_binary_sha256(fake_bin, &hex)?;
        assert!(verify_binary_sha256(b"tampered", &hex).is_err());

        validate_handshake(PLUGIN_PROTOCOL_VERSION)?;
        assert!(validate_handshake(99).is_err());

        let msg = PluginRpcMessage::Handshake {
            protocol_version: PLUGIN_PROTOCOL_VERSION,
            engine: "snowflake".to_owned(),
        };
        let encoded = encode_rpc_frame(&msg)?;
        assert_eq!(decode_rpc_frame(&encoded)?, msg);
        assert!(decode_rpc_frame(&[0, 0]).is_err());
        Ok(())
    }
}
