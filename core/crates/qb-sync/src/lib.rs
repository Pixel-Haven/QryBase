//! Zero-knowledge Suite `qb1` E2EE Sync engine (`CLOUD_AND_SYNC_SPEC.md`).
//!
//! Combines `qb-keys` (destination-bound `secret_envelope` + Ed25519 DPoP),
//! `qb-records` (client-side plaintext secret blocking + `DeviceOnly` stripping + fail-closed 3-way merge),
//! and `qb-cloud-api` (`/v2/sync/scopes` + `/changes`).

use aws_lc_rs::signature::Ed25519KeyPair;
use qb_cloud_api::{
    CloudClient, SyncChangeInput, SyncPullResponse, SyncPushRequest, SyncPushResponse,
    SyncRecordWire, SyncScopesResponse,
};
use qb_core::{ErrorCode, QbError, QbResult};
use qb_keys::KeyBytes32;
use qb_keys::envelope::{
    EnvelopeContext, SealedSecretEnvelope, SecretDestination, open_secret_envelope,
    seal_secret_envelope,
};
use qb_keys::jws::sign_dpop;
use qb_records::{
    contains_device_only_fields, reject_plaintext_secret_fields, strip_device_only_fields,
};
use serde_json::{Map, Value};
use uuid::Uuid;
use zeroize::Zeroizing;

/// Pre-sealed, idempotently retryable sync push batch (`Idempotency-Key` + sealed body remain
/// stable across retries while each HTTP attempt signs a fresh DPoP proof `jti`/`iat`).
/// Fields are immutable after construction through validated `prepare_*` builders.
#[derive(Debug, Clone)]
pub struct PreparedSyncPush {
    scope: String,
    idempotency_key: String,
    request: SyncPushRequest,
}

impl PreparedSyncPush {
    #[must_use]
    pub fn scope(&self) -> &str {
        &self.scope
    }

    #[must_use]
    pub fn idempotency_key(&self) -> &str {
        &self.idempotency_key
    }

    #[must_use]
    pub fn request(&self) -> &SyncPushRequest {
        &self.request
    }
}

/// Sync engine bound to an origin (`https://api.qrybase.dev` or self-hosted) and device `DSK`.
pub struct SyncEngine {
    client: CloudClient,
    dsk: Ed25519KeyPair,
}

impl std::fmt::Debug for SyncEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncEngine")
            .field("origin", self.client.origin())
            .finish_non_exhaustive()
    }
}

fn validate_canonical_scope(scope: &str) -> QbResult<()> {
    if scope == "personal" || scope == "history" {
        return Ok(());
    }
    if let Some(raw_uuid) = scope
        .strip_prefix("team:")
        .or_else(|| scope.strip_prefix("org:"))
        && raw_uuid.len() == 36
        && raw_uuid == raw_uuid.to_ascii_lowercase()
        && Uuid::parse_str(raw_uuid).is_ok()
    {
        return Ok(());
    }
    Err(QbError::new(
        ErrorCode::InvalidArgument,
        "sync scope must be 'personal', 'history', or canonical lowercase 'team:<uuid>' / 'org:<uuid>'",
    ))
}

fn validate_record_token(val: &str, label: &str) -> QbResult<()> {
    if val.is_empty()
        || val.len() > 128
        || val.contains(':')
        || val
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!("{label} must be 1..=128 non-whitespace chars without ':'"),
        ));
    }
    Ok(())
}

/// Serialize a canonical `SshConfig` JSON value (`connection_fields["ssh"]`) into the deterministic
/// `SecretDestination.ssh_route` format (`""` when null/disabled, otherwise `[user@]host:port[ via jump]`).
pub fn canonical_ssh_route_from_value(v: &Value) -> QbResult<String> {
    match v {
        Value::Null => Ok(String::new()),
        Value::Object(map) => {
            let enabled = match map.get("enabled") {
                Some(Value::Bool(b)) => *b,
                None => false,
                _ => {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.ssh.enabled must be a boolean",
                    ));
                }
            };
            if !enabled {
                return Ok(String::new());
            }
            let host = map
                .get("host")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.ssh.host must be a non-empty string when enabled",
                    )
                })?;
            let port = map
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|&p| p > 0)
                .ok_or_else(|| {
                    QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.ssh.port must be a valid port (1..=65535) when enabled",
                    )
                })?;
            let user = match map.get("username") {
                None | Some(Value::Null) => "",
                Some(Value::String(u)) => u.trim(),
                _ => {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.ssh.username must be a string",
                    ));
                }
            };
            let jump = match map.get("jump_host") {
                None | Some(Value::Null) => "",
                Some(Value::String(j)) => j.trim(),
                _ => {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.ssh.jump_host must be a string",
                    ));
                }
            };
            let host_has_illegal_colon = host.contains(':')
                && !(host.starts_with('[')
                    && host.ends_with(']')
                    && host.len() > 2
                    && !host[1..host.len() - 1].contains(['[', ']']));
            if host
                .chars()
                .any(|c| c.is_ascii_whitespace() || c.is_control() || c == '@')
                || host_has_illegal_colon
            {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "connection_fields.ssh.host contains invalid whitespace, control, or delimiter characters",
                ));
            }
            if user
                .chars()
                .any(|c| c.is_ascii_whitespace() || c.is_control() || c == '@')
            {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "connection_fields.ssh.username contains invalid whitespace, control, or '@' characters",
                ));
            }
            if jump
                .chars()
                .any(|c| c.is_ascii_whitespace() || c.is_control())
            {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "connection_fields.ssh.jump_host contains invalid whitespace or control characters",
                ));
            }
            let mut route = if user.is_empty() {
                format!("{host}:{port}")
            } else {
                format!("{user}@{host}:{port}")
            };
            if !jump.is_empty() {
                route.push_str(" via ");
                route.push_str(jump);
            }
            Ok(route)
        }
        _ => Err(QbError::new(
            ErrorCode::InvalidArgument,
            "connection_fields.ssh must be an object or null",
        )),
    }
}

fn validate_push_batch(scope: &str, req: &SyncPushRequest) -> QbResult<()> {
    validate_canonical_scope(scope)?;
    if req.epoch < 1 || req.changes.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "sync push requires epoch >= 1 and at least one change",
        ));
    }
    for ch in &req.changes {
        if !matches!(ch.op.as_str(), "patch" | "delete") || ch.base_version < 0 {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "sync change must have op 'patch'|'delete' and base_version >= 0",
            ));
        }
        if ch.op == "delete" && ch.patch.is_some() {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "delete sync change must not include a patch payload",
            ));
        }
        if let Some(patch) = &ch.patch {
            // Unconditionally enforce zero-knowledge secret-key blocking on EVERY patch
            // (a valid SealedSecretEnvelope only has keys {"suite", "kv", "nonce", "ciphertext"}).
            reject_plaintext_secret_fields(patch)?;
            if ch.kind == "connection" && contains_device_only_fields(patch) {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "refused to push connection record containing DeviceOnly fields",
                ));
            }
            if ch.kind == "secret_envelope" {
                let env: SealedSecretEnvelope =
                    serde_json::from_value(Value::Object(patch.clone())).map_err(|e| {
                        QbError::new(
                            ErrorCode::CryptoFailed,
                            format!(
                                "secret_envelope patch must be a sealed Suite qb1 envelope: {e}"
                            ),
                        )
                    })?;
                if patch.len() != 4
                    || env.suite != "qb1"
                    || env.kv < 1
                    || env.nonce.trim().is_empty()
                    || env.ciphertext.trim().is_empty()
                {
                    return Err(QbError::new(
                        ErrorCode::CryptoFailed,
                        "secret_envelope patch failed strict Suite qb1 envelope validation",
                    ));
                }
            }
        } else if ch.kind == "secret_envelope" && ch.op == "patch" {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "secret_envelope patch change requires a sealed Suite qb1 payload",
            ));
        }
    }
    Ok(())
}

impl SyncEngine {
    #[must_use]
    pub fn new(client: CloudClient, dsk: Ed25519KeyPair) -> Self {
        Self { client, dsk }
    }

    /// Build a validated, retryable [`PreparedSyncPush`] for non-secret records (`folder`,
    /// `saved_query`, `setting`, or metadata-only `connection` patches) and `secret_envelope`
    /// tombstones (`op == "delete"`). Secrets MUST be sealed via [`Self::prepare_connection_push`].
    pub fn prepare_push(
        &self,
        scope: &str,
        epoch: i64,
        changes: Vec<SyncChangeInput>,
    ) -> QbResult<PreparedSyncPush> {
        let mut sanitized = Vec::with_capacity(changes.len());
        for mut ch in changes {
            if ch.kind == "secret_envelope" && ch.op != "delete" {
                return Err(QbError::new(
                    ErrorCode::CryptoFailed,
                    "secret_envelope patches must be sealed via prepare_connection_push",
                ));
            }
            if ch.kind == "connection"
                && let Some(patch) = ch.patch
            {
                ch.patch = Some(strip_device_only_fields(&patch));
            }
            sanitized.push(ch);
        }
        let request = SyncPushRequest {
            epoch,
            changes: sanitized,
        };
        validate_push_batch(scope, &request)?;
        Ok(PreparedSyncPush {
            scope: scope.to_owned(),
            idempotency_key: format!("qb-sync-{}", Uuid::now_v7()),
            request,
        })
    }

    /// Seal a connection record + its destination-bound Suite `qb1` `secret_envelope` into a
    /// retryable [`PreparedSyncPush`]. Enforces zero-knowledge client-side secret blocking,
    /// `DeviceOnly` stripping, and destination consistency before any bytes leave the device.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_connection_push(
        &self,
        scope: &str,
        epoch: i64,
        connection_id: &str,
        connection_fields: &Map<String, Value>,
        connection_base_version: i64,
        scope_key: &KeyBytes32,
        kv: u64,
        secret_kind: &str,
        plaintext_secret: &str,
        dest: &SecretDestination,
        secret_base_version: i64,
    ) -> QbResult<PreparedSyncPush> {
        validate_canonical_scope(scope)?;
        validate_record_token(connection_id, "connection_id")?;
        validate_record_token(secret_kind, "secret_kind")?;
        if epoch < 1 || kv < 1 || connection_base_version < 0 || secret_base_version < 0 {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "invalid epoch, kv, or base_version",
            ));
        }
        let env_id = format!("env:{connection_id}:{secret_kind}");
        if env_id.len() > 128 {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "secret_envelope record_id exceeds 128-byte wire limit",
            ));
        }

        let mut clean_fields = strip_device_only_fields(connection_fields);
        // Zero-knowledge defense: block plaintext passwords/keys BEFORE transmitting anything.
        reject_plaintext_secret_fields(&clean_fields)?;

        // Strict destination consistency check (rejects both type confusion and value mismatch).
        if let Some(v) = clean_fields.get("host") {
            match v.as_str() {
                Some(h) if h == dest.host => {}
                _ => {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.host must be a string matching SecretDestination.host",
                    ));
                }
            }
        }
        if let Some(v) = clean_fields.get("port") {
            match v.as_u64() {
                Some(p) if p == u64::from(dest.port) => {}
                _ => {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.port must be an integer matching SecretDestination.port",
                    ));
                }
            }
        }
        if let Some(v) = clean_fields.get("engine") {
            match v.as_str() {
                Some(e) if e == dest.engine => {}
                _ => {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields.engine must match SecretDestination.engine",
                    ));
                }
            }
        }
        for key in ["username", "user"] {
            if let Some(v) = clean_fields.get(key) {
                let ok = match v {
                    Value::Null => dest.user.is_empty(),
                    Value::String(u) => u == &dest.user,
                    _ => false,
                };
                if !ok {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields user/username must match SecretDestination.user",
                    ));
                }
            }
        }
        if let Some(v) = clean_fields.get("database") {
            let ok = match v {
                Value::Null => dest.database.is_empty(),
                Value::String(db) => db == &dest.database,
                _ => false,
            };
            if !ok {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "connection_fields.database must match SecretDestination.database",
                ));
            }
        }
        for key in ["tls_mode", "tls"] {
            if let Some(v) = clean_fields.get(key) {
                let ok = match v {
                    Value::Null => dest.tls.is_empty(),
                    Value::String(tls) => tls == &dest.tls,
                    _ => false,
                };
                if !ok {
                    return Err(QbError::new(
                        ErrorCode::InvalidArgument,
                        "connection_fields tls/tls_mode must match SecretDestination.tls",
                    ));
                }
            }
        }
        let ssh_obj_route = match clean_fields.get("ssh") {
            Some(v) => Some(canonical_ssh_route_from_value(v)?),
            None => None,
        };
        let ssh_str_route = match clean_fields.get("ssh_route") {
            Some(Value::Null) => Some(String::new()),
            Some(Value::String(r)) => Some(r.clone()),
            Some(_) => {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "connection_fields.ssh_route must be a string or null",
                ));
            }
            None => None,
        };
        if let (Some(obj_r), Some(str_r)) = (&ssh_obj_route, &ssh_str_route)
            && obj_r != str_r
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "connection_fields contains conflicting ssh and ssh_route values",
            ));
        }
        if let Some(route) = ssh_obj_route.or(ssh_str_route)
            && route != dest.ssh_route
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "connection_fields ssh/ssh_route must match SecretDestination.ssh_route",
            ));
        }

        clean_fields.insert(
            "secret_envelope_id".to_owned(),
            Value::String(env_id.clone()),
        );

        let ctx = EnvelopeContext {
            origin: self.client.origin().as_str(),
            scope,
            parent_kind: "connection",
            record_id: connection_id,
            secret_kind,
            kv,
        };
        let sealed = seal_secret_envelope(scope_key, &ctx, plaintext_secret, dest)?;
        let env_patch = match serde_json::to_value(&sealed) {
            Ok(Value::Object(map)) => map,
            _ => {
                return Err(QbError::new(
                    ErrorCode::Internal,
                    "failed to serialize secret_envelope map",
                ));
            }
        };

        let request = SyncPushRequest {
            epoch,
            changes: vec![
                SyncChangeInput {
                    kind: "connection".to_owned(),
                    record_id: connection_id.to_owned(),
                    op: "patch".to_owned(),
                    base_version: connection_base_version,
                    patch: Some(clean_fields),
                },
                SyncChangeInput {
                    kind: "secret_envelope".to_owned(),
                    record_id: env_id,
                    op: "patch".to_owned(),
                    base_version: secret_base_version,
                    patch: Some(env_patch),
                },
            ],
        };

        Ok(PreparedSyncPush {
            scope: scope.to_owned(),
            idempotency_key: format!("qb-sync-{}", Uuid::now_v7()),
            request,
        })
    }

    /// Transmit a [`PreparedSyncPush`] with a fresh per-attempt Ed25519 DPoP proof (`jti`/`iat`),
    /// reusing the stable `Idempotency-Key` and sealed ciphertext across network retries.
    pub async fn execute_prepared_push(
        &self,
        bearer: &str,
        prepared: &PreparedSyncPush,
        now_unix: i64,
    ) -> QbResult<SyncPushResponse> {
        // Defense-in-depth: re-verify zero-knowledge & DeviceOnly invariants right before transmission.
        validate_push_batch(&prepared.scope, &prepared.request)?;
        let htu = format!(
            "{}/v2/sync/scopes/{}/changes",
            self.client.origin().as_str(),
            prepared.scope
        );
        let jti = Uuid::now_v7().to_string();
        let dpop = sign_dpop(&self.dsk, "POST", &htu, bearer, &jti, now_unix)?;

        let resp = self
            .client
            .push_sync_changes(
                bearer,
                &prepared.scope,
                &prepared.idempotency_key,
                &dpop,
                &prepared.request,
            )
            .await?;

        if resp.scope != prepared.scope || resp.epoch != prepared.request.epoch || resp.horizon < 0
        {
            return Err(QbError::new(
                ErrorCode::Internal,
                "sync push response scope, epoch, or horizon invalid",
            ));
        }
        Ok(resp)
    }

    /// Fetch readable sync scopes with a device-bound Ed25519 DPoP proof so `stopped` reflects
    /// this specific device rather than sibling devices.
    pub async fn list_scopes(
        &self,
        bearer: &str,
        if_none_match: Option<&str>,
        now_unix: i64,
    ) -> QbResult<Option<(SyncScopesResponse, Option<String>)>> {
        let htu = format!("{}/v2/sync/scopes", self.client.origin().as_str());
        let jti = Uuid::now_v7().to_string();
        let dpop = sign_dpop(&self.dsk, "GET", &htu, bearer, &jti, now_unix)?;
        self.client
            .list_sync_scopes_with_dpop(bearer, Some(&dpop), if_none_match)
            .await
    }

    /// Convenience helper to seal and push a connection record + its `db_password` `secret_envelope`.
    #[allow(clippy::too_many_arguments)]
    pub async fn push_connection_with_secret(
        &self,
        bearer: &str,
        scope: &str,
        epoch: i64,
        connection_id: &str,
        connection_fields: &Map<String, Value>,
        connection_base_version: i64,
        scope_key: &KeyBytes32,
        kv: u64,
        plaintext_password: &str,
        dest: &SecretDestination,
        secret_base_version: i64,
        now_unix: i64,
    ) -> QbResult<SyncPushResponse> {
        let prepared = self.prepare_connection_push(
            scope,
            epoch,
            connection_id,
            connection_fields,
            connection_base_version,
            scope_key,
            kv,
            "db_password",
            plaintext_password,
            dest,
            secret_base_version,
        )?;
        self.execute_prepared_push(bearer, &prepared, now_unix)
            .await
    }

    /// Pull snapshot or delta changes for `scope`, verifying response scope binding, monotonic epoch,
    /// and record version/revision bounds.
    pub async fn pull(
        &self,
        bearer: &str,
        scope: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> QbResult<SyncPullResponse> {
        self.pull_with_min_epoch(bearer, scope, cursor, limit, None)
            .await
    }

    /// Pull snapshot or delta changes for `scope`, rejecting any server response whose epoch is
    /// lower than `min_epoch` (prevents epoch rollback / downgrade attacks).
    pub async fn pull_with_min_epoch(
        &self,
        bearer: &str,
        scope: &str,
        cursor: Option<&str>,
        limit: usize,
        min_epoch: Option<i64>,
    ) -> QbResult<SyncPullResponse> {
        validate_canonical_scope(scope)?;
        let floor_epoch = min_epoch.unwrap_or(1).max(1);
        let resp = self
            .client
            .pull_sync_changes(bearer, scope, cursor, limit)
            .await?;
        if resp.scope != scope {
            return Err(QbError::new(
                ErrorCode::Internal,
                "sync pull response scope does not match requested scope",
            ));
        }
        if resp.epoch < floor_epoch {
            return Err(QbError::new(
                ErrorCode::Conflict,
                format!(
                    "sync pull response epoch {} is below minimum monotonic epoch {floor_epoch}",
                    resp.epoch
                ),
            ));
        }
        if resp.high_water_revision < 0 || resp.next_cursor.trim().is_empty() {
            return Err(QbError::new(
                ErrorCode::Internal,
                "sync pull response contained invalid high_water_revision or empty next_cursor",
            ));
        }
        for rec in &resp.changes {
            if rec.version < 1 || rec.revision < 1 || rec.revision > resp.high_water_revision {
                return Err(QbError::new(
                    ErrorCode::Internal,
                    "sync pull response contained record with out-of-range version or revision",
                ));
            }
        }
        Ok(resp)
    }

    /// Decrypt a pulled `secret_envelope` wire record, verifying `kind`, `!deleted`, `record_id`,
    /// Suite `qb1` AAD, and exact destination binding. Returns a [`Zeroizing<String>`].
    #[allow(clippy::too_many_arguments)]
    pub fn open_pulled_secret_record(
        &self,
        scope: &str,
        connection_id: &str,
        secret_kind: &str,
        scope_key: &KeyBytes32,
        kv: u64,
        record: &SyncRecordWire,
        expected_dest: &SecretDestination,
    ) -> QbResult<Zeroizing<String>> {
        validate_canonical_scope(scope)?;
        validate_record_token(connection_id, "connection_id")?;
        validate_record_token(secret_kind, "secret_kind")?;
        if record.kind != "secret_envelope" {
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "expected secret_envelope record kind",
            ));
        }
        if record.deleted {
            return Err(QbError::new(
                ErrorCode::NotFound,
                "secret_envelope record has been deleted",
            ));
        }
        let expected_id = format!("env:{connection_id}:{secret_kind}");
        if record.record_id != expected_id {
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "secret_envelope record_id does not match connection_id and secret_kind",
            ));
        }
        self.open_pulled_secret_kind(
            scope,
            connection_id,
            secret_kind,
            scope_key,
            kv,
            &record.fields,
            expected_dest,
        )
    }

    /// Decrypt a pulled `secret_envelope` field map for a given `secret_kind` (`db_password`,
    /// `ssh_private_key`, `ssh_passphrase`, etc.).
    #[allow(clippy::too_many_arguments)]
    pub fn open_pulled_secret_kind(
        &self,
        scope: &str,
        connection_id: &str,
        secret_kind: &str,
        scope_key: &KeyBytes32,
        kv: u64,
        fields: &Map<String, Value>,
        expected_dest: &SecretDestination,
    ) -> QbResult<Zeroizing<String>> {
        let envelope: SealedSecretEnvelope = serde_json::from_value(Value::Object(fields.clone()))
            .map_err(|e| {
                QbError::new(
                    ErrorCode::CryptoFailed,
                    format!("malformed secret_envelope record: {e}"),
                )
            })?;
        let ctx = EnvelopeContext {
            origin: self.client.origin().as_str(),
            scope,
            parent_kind: "connection",
            record_id: connection_id,
            secret_kind,
            kv,
        };
        open_secret_envelope(scope_key, &ctx, &envelope, expected_dest)
    }

    /// Convenience helper for decrypting a `db_password` `secret_envelope` map.
    pub fn open_pulled_secret(
        &self,
        scope: &str,
        connection_id: &str,
        scope_key: &KeyBytes32,
        kv: u64,
        fields: &Map<String, Value>,
        expected_dest: &SecretDestination,
    ) -> QbResult<Zeroizing<String>> {
        self.open_pulled_secret_kind(
            scope,
            connection_id,
            "db_password",
            scope_key,
            kv,
            fields,
            expected_dest,
        )
    }
}
