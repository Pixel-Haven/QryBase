//! Canonical `/v2` HTTP API contract types anchored to `core/openapi/v2.openapi.json`.
//!
//! Native apps default out-of-the-box to [`DEFAULT_CLOUD_API_ORIGIN`] (`https://api.qrybase.dev`)
//! while allowing runtime switching to any self-hosted `qrybase-cloud` HTTPS origin without
//! binary recompilation (`AGENTS.md` §5).

use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};

/// PixelHaven hosted QryBase Cloud API default origin.
pub const DEFAULT_CLOUD_API_ORIGIN: &str = "https://api.qrybase.dev";

/// PixelHaven hosted QryBase Cloud Account portal default origin.
pub const DEFAULT_CLOUD_ACCOUNT_ORIGIN: &str = "https://account.qrybase.dev";

/// Maximum changes permitted in a single `POST /v2/sync/scopes/{scope}/changes` batch.
pub const SYNC_MAX_CHANGES_PER_PUSH: usize = 500;

/// Maximum serialized size of a single synced record (256 KiB).
pub const SYNC_MAX_RECORD_BYTES: usize = 262_144;

/// Maximum HTTP request body size for a sync push (4 MiB).
pub const SYNC_MAX_BODY_BYTES: usize = 4_194_304;

/// Maximum hosted share snapshot size (8 MiB).
pub const SHARE_MAX_SNAPSHOT_BYTES: usize = 8_388_608;

/// Maximum hosted share snapshot columns.
pub const SHARE_MAX_COLUMNS: usize = 100;

/// Validated server origin supporting PixelHaven Cloud and self-hosted deployments.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ServerOrigin(String);

impl ServerOrigin {
    /// Default PixelHaven hosted QryBase Cloud origin.
    #[must_use]
    pub fn default_cloud() -> Self {
        Self(DEFAULT_CLOUD_API_ORIGIN.to_owned())
    }

    /// Parse and normalize an API origin.
    ///
    /// Permits `https://` for all hosts, and `http://` only for loopback testing
    /// (`localhost` or `127.0.0.1`). Strips trailing slashes.
    pub fn parse(raw: &str) -> QbResult<Self> {
        let trimmed = raw.trim().trim_end_matches('/');
        let is_https = trimmed.starts_with("https://");
        let is_local_http = trimmed.starts_with("http://localhost")
            || trimmed.starts_with("http://127.0.0.1")
            || trimmed.starts_with("http://[::1]");

        if !is_https && !is_local_http {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must use https:// (or http:// on loopback for local development)",
            ));
        }

        let rest = trimmed
            .split_once("://")
            .map(|(_, host_and_path)| host_and_path)
            .unwrap_or_default();
        if rest.is_empty() || rest.contains('/') || rest.contains('?') || rest.contains('#') {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must contain only scheme, host, and optional port",
            ));
        }

        Ok(Self(trimmed.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// RFC 9457 Problem Details error payload (`core/openapi/v2.openapi.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemDetails {
    #[serde(rename = "type")]
    pub problem_type: String,
    pub title: String,
    pub status: u16,
    pub detail: String,
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
}

impl ProblemDetails {
    /// Parse an RFC 9457 Problem Details payload from JSON bytes.
    pub fn from_json_slice(bytes: &[u8]) -> QbResult<Self> {
        serde_json::from_slice(bytes).map_err(|err| {
            QbError::new(
                ErrorCode::InvalidArgument,
                format!("invalid RFC 9457 problem payload: {err}"),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qb_core::FeatureCode;

    const OPENAPI_SPEC: &str = include_str!("../../../openapi/v2.openapi.json");

    #[test]
    fn server_origin_enforces_https_or_loopback() {
        assert_eq!(
            ServerOrigin::parse("https://qrybase.acme.internal/")
                .unwrap()
                .as_str(),
            "https://qrybase.acme.internal"
        );
        assert_eq!(
            ServerOrigin::parse("http://127.0.0.1:8080")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            ServerOrigin::parse("http://qrybase.acme.internal")
                .unwrap_err()
                .code(),
            ErrorCode::InvalidOrigin
        );
        assert_eq!(
            ServerOrigin::parse("https://api.qrybase.dev/v2")
                .unwrap_err()
                .code(),
            ErrorCode::InvalidOrigin
        );
    }

    #[test]
    fn rust_feature_codes_match_canonical_openapi_spec() {
        let doc: serde_json::Value = serde_json::from_str(OPENAPI_SPEC).unwrap();
        let enum_vals = doc["components"]["schemas"]["FeatureCode"]["enum"]
            .as_array()
            .unwrap();
        let spec_codes: Vec<&str> = enum_vals.iter().filter_map(|v| v.as_str()).collect();
        let rust_codes: Vec<&str> = FeatureCode::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(rust_codes, spec_codes);
    }
}
