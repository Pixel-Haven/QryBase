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
/// Deserialization routes through [`ServerOrigin::parse`] so untrusted JSON cannot bypass validation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
pub struct ServerOrigin(String);

impl<'de> Deserialize<'de> for ServerOrigin {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

impl ServerOrigin {
    /// Default PixelHaven hosted QryBase Cloud origin.
    #[must_use]
    pub fn default_cloud() -> Self {
        Self(DEFAULT_CLOUD_API_ORIGIN.to_owned())
    }

    /// Parse and canonicalize an API origin (`scheme://lowercase-host[:non-default-port]`).
    ///
    /// Permits `https://` for all hosts, and `http://` only for loopback testing
    /// (`localhost`, `127.0.0.1`, or `[::1]`). Rejects paths, query/fragment, userinfo,
    /// backslashes, control characters, and invalid ports.
    pub fn parse(raw: &str) -> QbResult<Self> {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty()
            || trimmed.contains('\\')
            || trimmed.bytes().any(|b| b.is_ascii_control())
        {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin contains invalid characters",
            ));
        }
        let parsed = reqwest::Url::parse(trimmed).map_err(|_| {
            QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must be a valid https:// (or loopback http://) URL",
            )
        })?;
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || (parsed.path() != "/" && !parsed.path().is_empty())
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || trimmed.contains('?')
            || trimmed.contains('#')
        {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must contain only scheme, host, and optional port",
            ));
        }
        let scheme_low = parsed.scheme().to_ascii_lowercase();
        let Some(host_str) = parsed.host_str() else {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must include a host",
            ));
        };
        let host_low = host_str.to_ascii_lowercase();
        if host_low.is_empty() || host_low == "." {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin host is invalid",
            ));
        }
        let is_loopback_host = matches!(host_low.as_str(), "localhost" | "127.0.0.1" | "[::1]");
        if scheme_low != "https" && !(scheme_low == "http" && is_loopback_host) {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin must use https:// (or http:// on loopback for local development)",
            ));
        }
        if parsed.port() == Some(0) {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "server origin port must be in 1..=65535",
            ));
        }
        let canonical = match parsed.port() {
            Some(port) => format!("{scheme_low}://{host_low}:{port}"),
            None => format!("{scheme_low}://{host_low}"),
        };
        Ok(Self(canonical))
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
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub os_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dsk_public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dek_public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    pub role: String,
    pub epoch: i64,
    pub horizon: i64,
    pub stopped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncLimits {
    #[serde(default)]
    pub max_changes_per_push: i64,
    #[serde(default)]
    pub max_record_bytes: i64,
    #[serde(default)]
    pub max_body_bytes: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncPolicies {
    #[serde(default)]
    pub password_sync: bool,
    #[serde(default)]
    pub history_sync: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncScopesResponse {
    pub scopes: Vec<SyncScopeDescriptor>,
    pub poll_interval_seconds: i64,
    pub idempotency_retention_seconds: i64,
    #[serde(default)]
    pub limits: SyncLimits,
    #[serde(default)]
    pub policies: SyncPolicies,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncRecordWire {
    pub kind: String,
    pub record_id: String,
    pub version: i64,
    pub revision: i64,
    pub fields: Map<String, Value>,
    pub deleted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MeAccountResponse {
    pub account_id: String,
    pub email: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub capabilities: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationSummary {
    pub organization_id: String,
    pub name: String,
    pub slug: String,
    pub role: String,
    pub sync_scope: String,
    #[serde(default)]
    pub seat_limit: Option<i64>,
    #[serde(default)]
    pub password_sync_enabled: bool,
    #[serde(default)]
    pub member_count: i64,
    #[serde(default)]
    pub team_count: i64,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationListResponse {
    #[serde(default)]
    pub organizations: Vec<OrganizationSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationMemberDto {
    pub member_id: String,
    pub organization_id: String,
    pub account_id: String,
    pub email: String,
    #[serde(default)]
    pub display_name: String,
    pub role: String,
    #[serde(default)]
    pub joined_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationInvitationDto {
    pub invitation_id: String,
    pub organization_id: String,
    pub email: String,
    pub role: String,
    #[serde(default)]
    pub expires_at: String,
    #[serde(default)]
    pub accepted_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgTeamSummaryDto {
    pub team_id: String,
    #[serde(default)]
    pub organization_id: Option<String>,
    pub name: String,
    pub slug: String,
    pub sync_scope: String,
    #[serde(default)]
    pub member_count: i64,
    #[serde(default)]
    pub password_sync_enabled: bool,
    #[serde(default)]
    pub is_member: bool,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrganizationDetailResponse {
    pub organization: OrganizationSummary,
    #[serde(default)]
    pub members: Vec<OrganizationMemberDto>,
    #[serde(default)]
    pub teams: Vec<OrgTeamSummaryDto>,
    #[serde(default)]
    pub invitations: Vec<OrganizationInvitationDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSummaryDto {
    pub team_id: String,
    pub name: String,
    pub slug: String,
    #[serde(default)]
    pub seat_limit: Option<i64>,
    #[serde(default)]
    pub password_sync_enabled: bool,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamListResponse {
    #[serde(default)]
    pub teams: Vec<TeamSummaryDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMemberDto {
    pub member_id: String,
    pub team_id: String,
    pub account_id: String,
    pub email: String,
    #[serde(default)]
    pub display_name: String,
    pub role: String,
    #[serde(default)]
    pub has_seat: bool,
    #[serde(default)]
    pub joined_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamDetailResponse {
    pub team: TeamSummaryDto,
    #[serde(default)]
    pub seats: Value,
    #[serde(default)]
    pub members: Vec<TeamMemberDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamInvitationDto {
    pub invitation_id: String,
    pub team_id: String,
    pub email: String,
    pub role: String,
    #[serde(default)]
    pub expires_at: String,
    #[serde(default)]
    pub accepted_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingInvitationDto {
    pub kind: String,
    pub invitation_id: String,
    pub target_id: String,
    pub target_name: String,
    pub target_slug: String,
    pub email: String,
    pub role: String,
    #[serde(default)]
    pub invited_by_email: Option<String>,
    #[serde(default)]
    pub expires_at: String,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingInvitationListResponse {
    #[serde(default)]
    pub invitations: Vec<IncomingInvitationDto>,
}

/// Async `/v2` HTTP client talking to PixelHaven QryBase Cloud or any self-hosted origin.
#[derive(Debug, Clone)]
pub struct CloudClient {
    origin: ServerOrigin,
    http: reqwest::Client,
}

impl CloudClient {
    /// Construct a client targeting `origin` (uses `rustls` + `aws-lc-rs`, disables automatic
    /// redirects so `DPoP`/`Idempotency-Key`/`Authorization` never leak cross-origin, and enforces
    /// `https_only(true)` for non-loopback `https://` origins).
    pub fn new(origin: ServerOrigin) -> QbResult<Self> {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let https_only = origin.as_str().starts_with("https://");
        let http = reqwest::Client::builder()
            .user_agent("QryBase/0.1.0")
            .redirect(reqwest::redirect::Policy::none())
            .https_only(https_only)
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
        self.list_sync_scopes_with_dpop(bearer, None, if_none_match)
            .await
    }

    /// Fetch readable scopes with optional Ed25519 DPoP proof so per-device `stopped` status
    /// is scoped accurately to the calling device, returning `Ok(None)` on `304 Not Modified`.
    pub async fn list_sync_scopes_with_dpop(
        &self,
        bearer: &str,
        dpop_proof: Option<&str>,
        if_none_match: Option<&str>,
    ) -> QbResult<Option<(SyncScopesResponse, Option<String>)>> {
        let url = format!("{}/v2/sync/scopes", self.origin.as_str());
        let mut req = self.http.get(url).bearer_auth(bearer);
        if let Some(dpop) = dpop_proof {
            req = req.header("DPoP", dpop);
        }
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
        decode_or_problem_capped(resp, MAX_SYNC_RESPONSE_BYTES).await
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
        if !(8..=128).contains(&idempotency_key.len())
            || idempotency_key.bytes().any(|b| b.is_ascii_control())
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "Idempotency-Key must be 8..=128 printable bytes",
            ));
        }
        if req.changes.is_empty() || req.changes.len() > SYNC_MAX_CHANGES_PER_PUSH {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!("sync push batch must contain 1..={SYNC_MAX_CHANGES_PER_PUSH} changes"),
            ));
        }
        for ch in &req.changes {
            if let Some(patch) = &ch.patch {
                let rec_bytes = serde_json::to_vec(patch).map_err(|e| {
                    QbError::new(ErrorCode::InvalidArgument, format!("serialize record: {e}"))
                })?;
                if rec_bytes.len() > SYNC_MAX_RECORD_BYTES {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "sync record exceeds 256 KiB limit",
                    ));
                }
            }
        }
        let body_bytes = serde_json::to_vec(req).map_err(|e| {
            QbError::new(
                ErrorCode::InvalidArgument,
                format!("serialize push body: {e}"),
            )
        })?;
        if body_bytes.len() > SYNC_MAX_BODY_BYTES {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "sync push request body exceeds 4 MiB limit",
            ));
        }
        let url = format!("{}/v2/sync/scopes/{scope}/changes", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .header("Content-Type", "application/json")
            .header("Idempotency-Key", idempotency_key)
            .header("DPoP", dpop_proof)
            .body(body_bytes)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem_capped(resp, MAX_SYNC_RESPONSE_BYTES).await
    }

    /// Record a key-verification stop state for the current device on `team_id`.
    pub async fn set_team_stopped(
        &self,
        bearer: &str,
        dpop_proof: &str,
        team_id: &str,
        reason: &str,
    ) -> QbResult<()> {
        validate_path_segment(team_id, "team_id")?;
        let url = format!("{}/v2/sync/scopes/{team_id}/stopped", self.origin.as_str());
        let resp = self
            .http
            .put(url)
            .bearer_auth(bearer)
            .header("DPoP", dpop_proof)
            .json(&serde_json::json!({ "reason": reason }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        ensure_success_or_problem(resp).await
    }

    /// Clear the current device's key-verification stop state on `team_id`.
    pub async fn clear_team_stopped(
        &self,
        bearer: &str,
        dpop_proof: &str,
        team_id: &str,
    ) -> QbResult<()> {
        validate_path_segment(team_id, "team_id")?;
        let url = format!("{}/v2/sync/scopes/{team_id}/stopped", self.origin.as_str());
        let resp = self
            .http
            .delete(url)
            .bearer_auth(bearer)
            .header("DPoP", dpop_proof)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        ensure_success_or_problem(resp).await
    }

    /// Revoke the current DPoP-authenticated device's E2EE sync key-device binding.
    pub async fn revoke_key_device(&self, bearer: &str, dpop_proof: &str) -> QbResult<()> {
        let url = format!("{}/v2/sync/key-device", self.origin.as_str());
        let resp = self
            .http
            .delete(url)
            .bearer_auth(bearer)
            .header("DPoP", dpop_proof)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        ensure_success_or_problem(resp).await
    }

    pub async fn get_me(&self, bearer: &str) -> QbResult<MeAccountResponse> {
        let url = format!("{}/v2/me", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn list_organizations(&self, bearer: &str) -> QbResult<OrganizationListResponse> {
        let url = format!("{}/v2/orgs", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn create_organization(
        &self,
        bearer: &str,
        name: &str,
        slug: &str,
    ) -> QbResult<OrganizationSummary> {
        let url = format!("{}/v2/orgs", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "name": name, "slug": slug }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn get_organization(
        &self,
        bearer: &str,
        org_id: &str,
    ) -> QbResult<OrganizationDetailResponse> {
        validate_path_segment(org_id, "org_id")?;
        let url = format!("{}/v2/orgs/{org_id}", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn create_org_team(
        &self,
        bearer: &str,
        org_id: &str,
        name: &str,
        slug: &str,
    ) -> QbResult<TeamSummaryDto> {
        validate_path_segment(org_id, "org_id")?;
        let url = format!("{}/v2/orgs/{org_id}/teams", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "name": name, "slug": slug }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn invite_org_member(
        &self,
        bearer: &str,
        org_id: &str,
        email: &str,
        role: &str,
    ) -> QbResult<OrganizationInvitationDto> {
        validate_path_segment(org_id, "org_id")?;
        let url = format!("{}/v2/orgs/{org_id}/invitations", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "email": email, "role": role }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn list_teams(&self, bearer: &str) -> QbResult<TeamListResponse> {
        let url = format!("{}/v2/teams", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn create_team(
        &self,
        bearer: &str,
        name: &str,
        slug: &str,
    ) -> QbResult<TeamSummaryDto> {
        let url = format!("{}/v2/teams", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "name": name, "slug": slug }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn get_team(&self, bearer: &str, team_id: &str) -> QbResult<TeamDetailResponse> {
        validate_path_segment(team_id, "team_id")?;
        let url = format!("{}/v2/teams/{team_id}", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn invite_team_member(
        &self,
        bearer: &str,
        team_id: &str,
        email: &str,
        role: &str,
    ) -> QbResult<TeamInvitationDto> {
        validate_path_segment(team_id, "team_id")?;
        let url = format!("{}/v2/teams/{team_id}/invitations", self.origin.as_str());
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .json(&serde_json::json!({ "email": email, "role": role }))
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn list_incoming_invitations(
        &self,
        bearer: &str,
    ) -> QbResult<IncomingInvitationListResponse> {
        let url = format!("{}/v2/invitations", self.origin.as_str());
        let resp = self
            .http
            .get(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn accept_invitation(
        &self,
        bearer: &str,
        kind: &str,
        invitation_id: &str,
    ) -> QbResult<Value> {
        validate_path_segment(kind, "kind")?;
        validate_path_segment(invitation_id, "invitation_id")?;
        let url = format!(
            "{}/v2/invitations/{kind}/{invitation_id}/accept",
            self.origin.as_str()
        );
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        decode_or_problem(resp).await
    }

    pub async fn decline_invitation(
        &self,
        bearer: &str,
        kind: &str,
        invitation_id: &str,
    ) -> QbResult<()> {
        validate_path_segment(kind, "kind")?;
        validate_path_segment(invitation_id, "invitation_id")?;
        let url = format!(
            "{}/v2/invitations/{kind}/{invitation_id}/decline",
            self.origin.as_str()
        );
        let resp = self
            .http
            .post(url)
            .bearer_auth(bearer)
            .send()
            .await
            .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?;
        ensure_success_or_problem(resp).await
    }
}

const MAX_DEFAULT_RESPONSE_BYTES: usize = 1024 * 1024;
const MAX_SYNC_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

fn validate_path_segment(seg: &str, label: &str) -> QbResult<()> {
    if seg.is_empty()
        || seg == "."
        || seg == ".."
        || seg.contains('/')
        || seg.contains('\\')
        || seg.contains('?')
        || seg.contains('#')
        || seg.contains('%')
        || seg.bytes().any(|b| b.is_ascii_control())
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

async fn read_bounded_body(mut resp: reqwest::Response, max_bytes: usize) -> QbResult<Vec<u8>> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(QbError::new(
            ErrorCode::TransportFailed,
            format!("server response exceeds {max_bytes}-byte cap"),
        ));
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| QbError::new(ErrorCode::TransportFailed, e.to_string()))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(QbError::new(
                ErrorCode::TransportFailed,
                format!("server response exceeds {max_bytes}-byte cap"),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

async fn decode_or_problem<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> QbResult<T> {
    decode_or_problem_capped(resp, MAX_DEFAULT_RESPONSE_BYTES).await
}

async fn decode_or_problem_capped<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> QbResult<T> {
    let status = resp.status();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = read_bounded_body(resp, max_bytes).await?;

    if status.is_success() {
        return serde_json::from_slice(&bytes)
            .map_err(|e| QbError::new(ErrorCode::Internal, format!("decode response JSON: {e}")));
    }

    Err(problem_to_error(status, &bytes, retry_after.as_deref()))
}

async fn ensure_success_or_problem(resp: reqwest::Response) -> QbResult<()> {
    let status = resp.status();
    let retry_after = resp
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = read_bounded_body(resp, MAX_DEFAULT_RESPONSE_BYTES).await?;
    if status.is_success() {
        return Ok(());
    }
    Err(problem_to_error(status, &bytes, retry_after.as_deref()))
}

fn problem_to_error(
    status: reqwest::StatusCode,
    bytes: &[u8],
    retry_after: Option<&str>,
) -> QbError {
    let problem = ProblemDetails::from_json_slice(bytes).ok();
    let code = match (status.as_u16(), problem.as_ref().map(|p| p.code.as_str())) {
        (400 | 413, _) => ErrorCode::InvalidArgument,
        (401, _) => ErrorCode::AuthenticationFailed,
        (403, _) => ErrorCode::PermissionDenied,
        (404, _) => ErrorCode::NotFound,
        (409, _) => ErrorCode::Conflict,
        (422, Some("cursor_expired")) => ErrorCode::CursorExpired,
        (422, Some("epoch_mismatch")) => ErrorCode::Conflict,
        (429, _) => ErrorCode::RateLimited,
        _ => ErrorCode::Internal,
    };
    let mut detail = problem.map_or_else(
        || format!("HTTP {status}"),
        |p| format!("{}: {}", p.code, p.detail),
    );
    if let Some(ra) = retry_after {
        if ra.trim().chars().all(|c| c.is_ascii_digit()) {
            detail.push_str(&format!(" (Retry-After: {}s)", ra.trim()));
        } else {
            detail.push_str(&format!(" (Retry-After: {})", ra.trim()));
        }
    }
    QbError::new(code, detail)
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
