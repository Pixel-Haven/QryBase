//! Zero-knowledge Suite `qb1` E2EE Sync engine (`CLOUD_AND_SYNC_SPEC.md`).
//!
//! Combines `qb-keys` (destination-bound `secret_envelope` + Ed25519 DPoP),
//! `qb-records` (client-side plaintext secret blocking + `DeviceOnly` stripping + fail-closed 3-way merge),
//! and `qb-cloud-api` (`/v2/sync/scopes` + `/changes`).

use aws_lc_rs::signature::Ed25519KeyPair;
use qb_cloud_api::{
    CloudClient, SyncChangeInput, SyncPullResponse, SyncPushRequest, SyncPushResponse,
    SyncRecordWire,
};
use qb_core::{ErrorCode, QbError, QbResult};
use qb_keys::KeyBytes32;
use qb_keys::envelope::{
    EnvelopeContext, SealedSecretEnvelope, SecretDestination, open_secret_envelope,
    seal_secret_envelope,
};
use qb_keys::jws::sign_dpop;
use qb_records::{reject_plaintext_secret_fields, strip_device_only_fields};
use serde_json::{Map, Value};
use uuid::Uuid;
use zeroize::Zeroizing;

/// Pre-sealed, idempotently retryable sync push batch (`Idempotency-Key` + sealed body remain
/// stable across retries while each HTTP attempt signs a fresh DPoP proof `jti`/`iat`).
#[derive(Debug, Clone)]
pub struct PreparedSyncPush {
    pub scope: String,
    pub idempotency_key: String,
    pub request: SyncPushRequest,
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

impl SyncEngine {
    #[must_use]
    pub fn new(client: CloudClient, dsk: Ed25519KeyPair) -> Self {
        Self { client, dsk }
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
        if scope.trim().is_empty()
            || connection_id.trim().is_empty()
            || secret_kind.trim().is_empty()
            || epoch < 1
            || kv < 1
            || connection_base_version < 0
            || secret_base_version < 0
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "invalid scope, record ID, secret_kind, epoch, kv, or base_version",
            ));
        }

        let mut clean_fields = strip_device_only_fields(connection_fields);
        // Zero-knowledge defense: block plaintext passwords/keys BEFORE transmitting anything.
        reject_plaintext_secret_fields(&clean_fields)?;

        // Verify destination consistency between connection fields and bound secret envelope `dest`.
        if let Some(h) = clean_fields.get("host").and_then(Value::as_str)
            && h != dest.host
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "connection_fields.host does not match SecretDestination.host",
            ));
        }
        if let Some(p) = clean_fields.get("port").and_then(Value::as_u64)
            && p != u64::from(dest.port)
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "connection_fields.port does not match SecretDestination.port",
            ));
        }

        let env_id = format!("env:{connection_id}:{secret_kind}");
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

        if resp.scope != prepared.scope {
            return Err(QbError::new(
                ErrorCode::Internal,
                "sync push response scope mismatch",
            ));
        }
        Ok(resp)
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

    /// Pull snapshot or delta changes for `scope`, verifying response scope binding and monotonic epoch.
    pub async fn pull(
        &self,
        bearer: &str,
        scope: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> QbResult<SyncPullResponse> {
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
        if resp.epoch < 1 || resp.high_water_revision < 0 {
            return Err(QbError::new(
                ErrorCode::Internal,
                "sync pull response contained invalid epoch or high_water_revision",
            ));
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
