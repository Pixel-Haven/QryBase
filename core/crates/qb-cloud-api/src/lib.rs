//! Canonical `/v2` HTTPS client anchored to `core/openapi/v2.openapi.json`.
//!
//! Native apps default out-of-the-box to [`DEFAULT_CLOUD_API_ORIGIN`] (`https://api.qrybase.dev`)
//! while allowing runtime switching to any self-hosted `qrybase-cloud` HTTPS origin without
//! binary recompilation (`AGENTS.md` §5).

use qb_core::{ErrorCode, FeatureCode, QbError, QbResult};
use qb_keys::jws::Ed25519Jwk;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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
        let Some((scheme, rest)) = trimmed.split_once("://") else {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must use https:// (or http:// on loopback for local development)",
            ));
        };
        if rest.is_empty()
            || rest.contains('/')
            || rest.contains('?')
            || rest.contains('#')
            || rest.contains('@')
            || rest.chars().any(char::is_whitespace)
        {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must contain only scheme, host, and optional port",
            ));
        }

        let scheme_low = scheme.to_ascii_lowercase();
        let host_low = rest.to_ascii_lowercase();
        let is_loopback_host = host_low == "localhost"
            || host_low.starts_with("localhost:")
            || host_low == "127.0.0.1"
            || host_low.starts_with("127.0.0.1:")
            || host_low == "[::1]"
            || host_low.starts_with("[::1]:");

        if scheme_low != "https" && !(scheme_low == "http" && is_loopback_host) {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must use https:// (or http:// on loopback for local development)",
            ));
        }

        Ok(Self(format!("{scheme_low}://{rest}")))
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JwkSetResponse {
    pub keys: Vec<Ed25519Jwk>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterDeviceBody {
    pub machine_id_hash: String,
    pub install_id: String,
    pub platform: String,
    pub name: String,
    pub app_version: String,
    pub os_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dsk_public_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dek_public_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceResponse {
    pub device_id: String,
    pub machine_id_hash: String,
    pub install_id: String,
    pub platform: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EntitlementTokenResponse {
    pub token: String,
    pub kid: String,
    pub issued_at: String,
    pub expires_at: String,
    pub features: Vec<FeatureCode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncScopeDescriptor {
    pub scope: String,
    pub scope_type: String,
    pub role: String,
    pub epoch: i64,
    pub horizon: i64,
    pub stopped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncScopesResponse {
    pub scopes: Vec<SyncScopeDescriptor>,
    pub poll_interval_seconds: i64,
    pub idempotency_retention_seconds: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncRecordWire {
    pub kind: String,
    pub record_id: String,
    pub version: i64,
    pub revision: i64,
    pub fields: Map<String, Value>,
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPullResponse {
    pub scope: String,
    pub epoch: i64,
    pub high_water_revision: i64,
    pub next_cursor: String,
    pub has_more: bool,
    pub changes: Vec<SyncRecordWire>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncChangeInput {
    pub kind: String,
    pub record_id: String,
    pub op: String,
    pub base_version: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patch: Option<Map<String, Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPushRequest {
    pub epoch: i64,
    pub changes: Vec<SyncChangeInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncChangeResult {
    pub kind: String,
    pub record_id: String,
    pub status: String,
    pub version: Option<i64>,
    pub revision: Option<i64>,
    pub server_record: Option<SyncRecordWire>,
    pub reject_reason: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPushResponse {
    pub scope: String,
    pub epoch: i64,
    pub horizon: i64,
    pub results: Vec<SyncChangeResult>,
}

/// Async `/v2` HTTP client talking to PixelHaven QryBase Cloud or any self-hosted origin.
#[derive(Debug, Clone)]
pub struct CloudClient {
    origin: ServerOrigin,
    http: reqwest::Client,
}

impl CloudClient {
    /// Construct a client targeting `origin` (uses `rustls` + `aws-lc-rs`, zero OpenSSL/ring).
    pub fn new(origin: ServerOrigin) -> QbResult<Self> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let http = reqwest::Client::builder()
            .user_agent("QryBase/0.1.0")
            .connect_timeout(std::time::Duration::from_secs(10))
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        Ok(Self { origin, http })
    }

    #[must_use]
    pub fn origin(&self) -> &ServerOrigin {
        &self.origin
    }

    pub async fn get_entitlement_keys(&self) -> QbResult<JwkSetResponse> {
        let url = format!("{}/v2/entitlement-keys", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn register_device(
        &self,
        bearer: &str,
        body: &RegisterDeviceBody,
    ) -> QbResult<DeviceResponse> {
        let url = format!("{}/v2/devices", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(body)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn issue_entitlement(
        &self,
        bearer: &str,
        device_id: &str,
        offline_requested: bool,
    ) -> QbResult<EntitlementTokenResponse> {
        validate_path_segment(device_id, "device_id")?;
        let url = format!(
            "{}/v2/devices/{device_id}/entitlement",
            self.origin.as_str()
        );
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "offline_requested": offline_requested }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    /// Fetch readable scopes, returning `Ok(None)` on `304 Not Modified`.
    pub async fn list_sync_scopes(
        &self,
        bearer: &str,
        if_none_match: Option<&str>,
    ) -> QbResult<Option<(SyncScopesResponse, Option<String>)>> {
        let url = format!("{}/v2/sync/scopes", self.origin.as_str());
        let mut req = self.http.get(url).bearer_auth(bearer);
        if let Some(etag) = if_none_match {
            req = req.header("If-None-Match", etag);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        if resp.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(None);
        }
        let etag = resp
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let payload: SyncScopesResponse = decode_or_problem(resp).await?;
        Ok(Some((payload, etag)))
    }

    pub async fn pull_sync_changes(
        &self,
        bearer: &str,
        scope: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> QbResult<SyncPullResponse> {
        validate_path_segment(scope, "scope")?;
        let mut url = format!(
            "{}/v2/sync/scopes/{scope}/changes?limit={limit}",
            self.origin.as_str()
        );
        if let Some(cur) = cursor {
            url.push_str("&cursor=");
            url.push_str(&percent_encode_query(cur));
        }
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn push_sync_changes(
        &self,
        bearer: &str,
        scope: &str,
        idempotency_key: &str,
        dpop_proof: &str,
        req: &SyncPushRequest,
    ) -> QbResult<SyncPushResponse> {
        validate_path_segment(scope, "scope")?;
        let url = format!("{}/v2/sync/scopes/{scope}/changes", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .header("Idempotency-Key", idempotency_key)
            .header("DPoP", dpop_proof)
            .json(req)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }
}

fn validate_path_segment(seg: &str, label: &str) -> QbResult<()> {
    if seg.is_empty()
        || seg == "."
        || seg == ".."
        || seg.contains('/')
        || seg.contains('\\')
        || seg.contains('?')
        || seg.contains('#')
        || seg.contains('%')
        || seg.chars().any(char::is_whitespace)
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("invalid {label} path segment"),
        ));
    }
    Ok(())
}

fn percent_encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use core::fmt::Write;
            let _ = write!(&mut out, "%{b:02X}");
        }
    }
    out
}

async fn decode_or_problem<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> QbResult<T> {
    let status = resp.status();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;

    if status.is_success() {
        return serde_json::from_slice(&bytes)
            .map_err(|e| QbError::new(ErrorCode::Internal, format!("decode response JSON: {e}")));
    }

    let problem = ProblemDetails::from_json_slice(&bytes).ok();
    let code = match (status.as_u16(), problem.as_ref().map(|p| p.code.as_str())) {
        (401, _) => ErrorCode::AuthenticationFailed,
        (403, _) => ErrorCode::PermissionDenied,
        (404, _) => ErrorCode::NotFound,
        (409, _) => ErrorCode::Conflict,
        (422, Some("cursor_expired")) => ErrorCode::CursorExpired,
        (429, _) => ErrorCode::RateLimited,
        _ => ErrorCode::Internal,
    };
    let mut detail = problem.map_or_else(
        || format!("HTTP {status}"),
        |p| format!("{}: {}", p.code, p.detail),
    );
    if let Some(ra) = retry_after {
        detail.push_str(&format!(" (Retry-After: {ra}s)"));
    }
    Err(QbError::new(code, detail))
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
        // Must reject look-alike loopback prefixes like http://localhost.evil.com
        assert_eq!(
            ServerOrigin::parse("http://localhost.evil.com")
                .unwrap_err()
                .code(),
            ErrorCode::InvalidOrigin
        );
        assert_eq!(
            ServerOrigin::parse("http://127.0.0.1.evil.com:8080")
                .unwrap_err()
                .code(),
            ErrorCode::InvalidOrigin
        );
        assert_eq!(
            ServerOrigin::parse("https://user:pass@api.qrybase.dev")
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

    #[test]
    fn validates_path_segments_and_encodes_query_cursors() {
        assert!(validate_path_segment("personal", "scope").is_ok());
        assert!(validate_path_segment("team:019ae6e1-d1af", "scope").is_ok());
        assert!(validate_path_segment("../admin", "scope").is_err());
        assert!(validate_path_segment("personal?evil=1", "scope").is_err());
        assert_eq!(percent_encode_query("a+b=c&d=1"), "a%2Bb%3Dc%26d%3D1");
    }
}
