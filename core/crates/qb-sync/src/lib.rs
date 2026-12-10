//! Zero-knowledge Suite `qb1` E2EE Sync engine (`CLOUD_AND_SYNC_SPEC.md`).
//!
//! Combines `qb-keys` (destination-bound `secret_envelope` + Ed25519 DPoP),
//! `qb-records` (field approval stripping + 3-way conflict resolution), and
//! `qb-cloud-api` (`/v2/sync/scopes` + `/changes`).

use aws_lc_rs::signature::Ed25519KeyPair;
use qb_cloud_api::{
    CloudClient, SyncChangeInput, SyncPullResponse, SyncPushRequest, SyncPushResponse,
};
use qb_core::{ErrorCode, QbError, QbResult};
use qb_keys::KeyBytes32;
use qb_keys::envelope::{
    EnvelopeContext, SealedSecretEnvelope, SecretDestination, open_secret_envelope,
    seal_secret_envelope,
};
use qb_keys::jws::sign_dpop;
use qb_records::strip_device_only_fields;
use serde_json::{Map, Value};
use uuid::Uuid;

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

    /// Push a connection record (with `DeviceOnly` fields stripped) plus its destination-bound
    /// Suite `qb1` encrypted `secret_envelope` atomically with DPoP + `Idempotency-Key`.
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
        let mut clean_fields = strip_device_only_fields(connection_fields);
        let env_id = format!("env:{connection_id}:db_password");
        clean_fields.insert(
            "secret_envelope_id".to_owned(),
            Value::String(env_id.clone()),
        );

        let ctx = EnvelopeContext {
            origin: self.client.origin().as_str(),
            scope,
            parent_kind: "connection",
            record_id: connection_id,
            secret_kind: "db_password",
            kv,
        };
        let sealed = seal_secret_envelope(scope_key, &ctx, plaintext_password, dest)?;
        let env_patch = match serde_json::to_value(&sealed) {
            Ok(Value::Object(map)) => map,
            _ => {
                return Err(QbError::new(
                    ErrorCode::Internal,
                    "failed to serialize secret_envelope map",
                ));
            }
        };

        let req = SyncPushRequest {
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

        let htu = format!(
            "{}/v2/sync/scopes/{scope}/changes",
            self.client.origin().as_str()
        );
        let jti = Uuid::now_v7().to_string();
        let idempotency_key = format!("qb-sync-{}", Uuid::now_v7());
        let dpop = sign_dpop(&self.dsk, "POST", &htu, bearer, &jti, now_unix)?;

        self.client
            .push_sync_changes(bearer, scope, &idempotency_key, &dpop, &req)
            .await
    }

    /// Pull snapshot or delta changes for `scope`.
    pub async fn pull(
        &self,
        bearer: &str,
        scope: &str,
        cursor: Option<&str>,
        limit: usize,
    ) -> QbResult<SyncPullResponse> {
        self.client
            .pull_sync_changes(bearer, scope, cursor, limit)
            .await
    }

    /// Decrypt a pulled `secret_envelope` record, enforcing exact destination binding.
    pub fn open_pulled_secret(
        &self,
        scope: &str,
        connection_id: &str,
        scope_key: &KeyBytes32,
        kv: u64,
        fields: &Map<String, Value>,
        expected_dest: &SecretDestination,
    ) -> QbResult<String> {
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
            secret_kind: "db_password",
            kv,
        };
        open_secret_envelope(scope_key, &ctx, &envelope, expected_dest)
    }
}
