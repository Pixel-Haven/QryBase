//! Out-of-process Tier-2 Driver Plugin ABI (`PluginProtocol v1`) and offline
//! Ed25519 registry manifest + SHA-256 binary verification (`ARCHITECTURE.md` §6).

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};

/// Protocol version spoken over private Unix sockets / Windows named pipes.
pub const PLUGIN_PROTOCOL_VERSION: u32 = 1;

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

/// Verify an Ed25519 detached signature (`plugins/v3.json.sig`) over raw manifest bytes
/// using PixelHaven's pinned public key (`QryBasePluginRegistryPublicEDKey`) or an
/// enterprise self-hosted mirror public key.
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
    UnparsedPublicKey::new(&ED25519, registry_pub_key)
        .verify(manifest_bytes, &sig)
        .map_err(|_| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "plugin registry Ed25519 signature verification failed",
            )
        })?;
    serde_json::from_slice(manifest_bytes).map_err(|e| {
        QbError::new(
            ErrorCode::InvalidArgument,
            format!("invalid plugin registry JSON: {e}"),
        )
    })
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
        max_rows: Option<usize>,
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
        let sig = kp.sign(&raw);
        let sig_b64 = URL_SAFE_NO_PAD.encode(sig.as_ref());

        let verified = verify_manifest_signature(&raw, &sig_b64, &pub_arr)?;
        assert_eq!(verified.plugins[0].id, "oracle");
        assert!(verify_manifest_signature(b"{}", &sig_b64, &pub_arr).is_err());

        verify_binary_sha256(fake_bin, &hex)?;
        assert!(verify_binary_sha256(b"tampered", &hex).is_err());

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
