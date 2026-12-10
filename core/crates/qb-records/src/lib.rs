//! Canonical synced record field approval classes, client-side plaintext secret blocking,
//! RFC 7396 merge patch, and fail-closed deterministic 3-way merge
//! (`CLOUD_AND_SYNC_SPEC.md` §3.2 & `ARCHITECTURE.md` §2).

use qb_core::{ErrorCode, QbError, QbResult};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Security classification required for EVERY synced record field (`CLOUD_AND_SYNC_SPEC.md` §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldApprovalClass {
    /// Safe UI/organization metadata that may auto-apply cleanly.
    Inert,
    /// Security-sensitive field (destination host/port/TLS/SSH, weaker Safe Mode, looser AI policy,
    /// startup SQL, secret envelope binding) that MUST NEVER auto-apply without explicit user approval.
    ApprovalRequired,
    /// Strictly local device state that MUST NEVER be pushed to or overwritten by any sync server.
    DeviceOnly,
}

/// Complete list of known connection record fields for exhaustive CI classification verification.
pub const CONNECTION_RECORD_FIELDS: &[&str] = &[
    "id",
    "name",
    "engine",
    "environment",
    "host",
    "port",
    "database",
    "username",
    "file_path",
    "tls_mode",
    "tls_ca_path",
    "ssh",
    "safe_mode",
    "ai_policy",
    "startup_sql",
    "folder",
    "tags",
    "favorite",
    "secret_envelope_id",
    "read_only",
    "local_socket_override",
    "last_opened_at",
    "window_bounds",
];

/// Return `Some(FieldApprovalClass)` ONLY for explicitly classified fields so CI tests fail on
/// any newly introduced unclassified `ConnectionConfig` field (`CLOUD_AND_SYNC_SPEC.md` §3.2).
#[must_use]
pub fn classify_known_connection_field(field: &str) -> Option<FieldApprovalClass> {
    match field {
        "id" | "name" | "folder" | "tags" | "favorite" => Some(FieldApprovalClass::Inert),

        "engine" | "environment" | "read_only" | "host" | "port" | "database" | "username"
        | "file_path" | "tls_mode" | "tls_ca_path" | "ssh" | "safe_mode" | "ai_policy"
        | "startup_sql" | "secret_envelope_id" => Some(FieldApprovalClass::ApprovalRequired),

        "local_socket_override" | "last_opened_at" | "window_bounds" => {
            Some(FieldApprovalClass::DeviceOnly)
        }

        _ => None,
    }
}

/// Classify any connection record field. Unknown fields default conservatively to `ApprovalRequired`.
#[must_use]
pub fn classify_connection_field(field: &str) -> FieldApprovalClass {
    classify_known_connection_field(field).unwrap_or(FieldApprovalClass::ApprovalRequired)
}

/// Strip all `DeviceOnly` fields recursively before pushing a connection record to `qrybase-cloud`.
#[must_use]
pub fn strip_device_only_fields(fields: &Map<String, Value>) -> Map<String, Value> {
    fields
        .iter()
        .filter(|(k, _)| classify_connection_field(k) != FieldApprovalClass::DeviceOnly)
        .map(|(k, v)| (k.clone(), strip_device_only_value(v)))
        .collect()
}

fn strip_device_only_value(val: &Value) -> Value {
    match val {
        Value::Object(map) => Value::Object(strip_device_only_fields(map)),
        Value::Array(arr) => Value::Array(arr.iter().map(strip_device_only_value).collect()),
        other => other.clone(),
    }
}

const FORBIDDEN_SECRET_SUBSTRINGS: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "privatekey",
    "sshkey",
    "secretkey",
    "accesskey",
    "apikey",
    "bearertoken",
    "refreshtoken",
    "authtoken",
    "clientsecret",
];

fn is_forbidden_plaintext_secret_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    // `secret_envelope_id` and `secret_kind` are non-secret metadata references.
    if matches!(
        lower.as_str(),
        "secret_envelope_id" | "secret_kind" | "private_key_path"
    ) {
        return false;
    }
    let norm: String = lower
        .chars()
        .filter(|c| !matches!(c, '_' | '-' | ' '))
        .collect();
    if matches!(
        norm.as_str(),
        "secret" | "token" | "credential" | "credentials"
    ) {
        return true;
    }
    FORBIDDEN_SECRET_SUBSTRINGS
        .iter()
        .any(|needle| norm.contains(needle))
}

/// Client-side zero-knowledge guard (`AGENTS.md` §6): recursively reject any plaintext credential
/// key inside non-`secret_envelope` sync payloads BEFORE anything leaves the device.
pub fn reject_plaintext_secret_fields(fields: &Map<String, Value>) -> QbResult<()> {
    for (k, v) in fields {
        if is_forbidden_plaintext_secret_key(k) {
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                format!(
                    "zero-knowledge violation: refused to sync plaintext secret field '{k}' outside a Suite qb1 secret_envelope"
                ),
            ));
        }
        check_value_for_plaintext_secrets(v)?;
    }
    Ok(())
}

fn check_value_for_plaintext_secrets(val: &Value) -> QbResult<()> {
    match val {
        Value::Object(map) => reject_plaintext_secret_fields(map),
        Value::Array(arr) => {
            for item in arr {
                check_value_for_plaintext_secrets(item)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Apply RFC 7396 JSON Merge Patch.
#[must_use]
pub fn apply_merge_patch(
    target: &Map<String, Value>,
    patch: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = target.clone();
    for (k, v) in patch {
        if v.is_null() {
            out.remove(k);
        } else if let Some(patch_obj) = v.as_object() {
            if let Some(existing_obj) = out.get(k).and_then(Value::as_object) {
                let merged = apply_merge_patch(existing_obj, patch_obj);
                out.insert(k.clone(), Value::Object(merged));
            } else {
                let merged = apply_merge_patch(&Map::new(), patch_obj);
                out.insert(k.clone(), Value::Object(merged));
            }
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// Strategy selected by the user for a conflicting field (`PRD.md` §5.2 Team Library).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictResolution {
    KeepMine,
    KeepTheirs,
}

/// Field-level conflict surfaced to the UI when both local and remote changed the same key.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldConflict {
    pub field: String,
    pub approval_class: FieldApprovalClass,
    pub base_value: Option<Value>,
    pub local_value: Option<Value>,
    pub remote_value: Option<Value>,
}

/// Pending remote change to a security-sensitive `ApprovalRequired` field held back from `merged`
/// until the user explicitly reviews and approves it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingFieldApproval {
    pub field: String,
    pub local_value: Option<Value>,
    pub remote_value: Option<Value>,
}

/// Outcome of a fail-closed deterministic 3-way record merge (`base`, `local`, `remote`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreeWayMergeResult {
    pub merged: Map<String, Value>,
    pub conflicts: Vec<FieldConflict>,
    pub pending_approvals: Vec<PendingFieldApproval>,
    pub approval_required_remote_fields: Vec<String>,
}

/// Perform fail-closed field-level 3-way merge between `base`, `local`, and `remote`.
///
/// Security guarantee: remote changes to `ApprovalRequired` fields (such as `host`, `port`,
/// `tls_mode`, `read_only`, `safe_mode`, `environment`, `ai_policy`, `startup_sql`, `ssh`,
/// `secret_envelope_id`) NEVER auto-apply into `merged`. The safe local value stays in `merged`
/// and the proposed remote value is staged in `pending_approvals` until explicitly approved via
/// [`apply_approved_change`].
#[must_use]
pub fn three_way_merge(
    base: &Map<String, Value>,
    local: &Map<String, Value>,
    remote: &Map<String, Value>,
) -> ThreeWayMergeResult {
    let mut all_keys = std::collections::BTreeSet::new();
    for k in base.keys().chain(local.keys()).chain(remote.keys()) {
        all_keys.insert(k.as_str());
    }

    let mut merged = Map::new();
    let mut conflicts = Vec::new();
    let mut pending_approvals = Vec::new();
    let mut approval_required_remote_fields = Vec::new();

    for key in all_keys {
        let b = base.get(key);
        let l = local.get(key);
        let r = remote.get(key);
        let class = classify_connection_field(key);

        // DeviceOnly fields are strictly local and MUST NEVER be overwritten by remote sync payloads.
        if class == FieldApprovalClass::DeviceOnly {
            if let Some(val) = l {
                merged.insert(key.to_owned(), val.clone());
            }
            continue;
        }

        if l == r {
            if let Some(val) = l {
                merged.insert(key.to_owned(), val.clone());
            }
        } else if l == b {
            // Only remote changed this field.
            if class == FieldApprovalClass::ApprovalRequired {
                // Fail closed: keep safe local value until user explicitly approves remote change!
                if let Some(val) = l {
                    merged.insert(key.to_owned(), val.clone());
                }
                approval_required_remote_fields.push(key.to_owned());
                pending_approvals.push(PendingFieldApproval {
                    field: key.to_owned(),
                    local_value: l.cloned(),
                    remote_value: r.cloned(),
                });
            } else if let Some(val) = r {
                merged.insert(key.to_owned(), val.clone());
            }
        } else if r == b {
            // Only local changed this field.
            if let Some(val) = l {
                merged.insert(key.to_owned(), val.clone());
            }
        } else {
            // Both local and remote modified this field differently -> preserve local until resolved.
            if let Some(val) = l {
                merged.insert(key.to_owned(), val.clone());
            }
            conflicts.push(FieldConflict {
                field: key.to_owned(),
                approval_class: class,
                base_value: b.cloned(),
                local_value: l.cloned(),
                remote_value: r.cloned(),
            });
        }
    }

    ThreeWayMergeResult {
        merged,
        conflicts,
        pending_approvals,
        approval_required_remote_fields,
    }
}

/// Apply an explicitly user-approved remote `ApprovalRequired` field change to `merged`.
pub fn apply_approved_change(merged: &mut Map<String, Value>, approval: &PendingFieldApproval) {
    match &approval.remote_value {
        Some(v) => {
            merged.insert(approval.field.clone(), v.clone());
        }
        None => {
            merged.remove(&approval.field);
        }
    }
}

/// Apply an explicit user conflict resolution (`KeepMine` / `KeepTheirs`) to `merged`.
pub fn apply_conflict_resolution(
    merged: &mut Map<String, Value>,
    conflict: &FieldConflict,
    resolution: ConflictResolution,
) {
    let chosen = match resolution {
        ConflictResolution::KeepMine => &conflict.local_value,
        ConflictResolution::KeepTheirs => &conflict.remote_value,
    };
    match chosen {
        Some(v) => {
            merged.insert(conflict.field.clone(), v.clone());
        }
        None => {
            merged.remove(&conflict.field);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use qb_core::{
        AiPrivacyPolicy, ConnectionConfig, EngineKind, EnvironmentKind, SafeModeLevel, TlsMode,
    };
    use serde_json::json;

    #[test]
    fn every_connection_config_field_is_explicitly_classified() {
        // Serialize an actual `ConnectionConfig` so adding ANY new field without classifying it
        // immediately fails CI (`CLOUD_AND_SYNC_SPEC.md` §3.2).
        let sample = ConnectionConfig {
            id: "c1".to_owned(),
            name: "Prod".to_owned(),
            engine: EngineKind::Postgres,
            environment: EnvironmentKind::Production,
            host: "10.0.0.1".to_owned(),
            port: 5432,
            database: Some("billing".to_owned()),
            username: Some("app".to_owned()),
            file_path: None,
            tls_mode: TlsMode::VerifyFull,
            tls_ca_path: None,
            ssh: None,
            safe_mode: SafeModeLevel::Guarded,
            ai_policy: AiPrivacyPolicy::Ask,
            folder: Some("PRODUCTION".to_owned()),
            tags: vec![],
            favorite: false,
            secret_envelope_id: None,
            read_only: true,
        };
        let obj = serde_json::to_value(&sample).unwrap();
        for key in obj.as_object().unwrap().keys() {
            assert!(
                classify_known_connection_field(key).is_some(),
                "unclassified ConnectionConfig field: {key}"
            );
        }
        for &field in CONNECTION_RECORD_FIELDS {
            assert!(
                classify_known_connection_field(field).is_some(),
                "unclassified CONNECTION_RECORD_FIELDS entry: {field}"
            );
        }
        assert_eq!(
            classify_connection_field("secret_envelope_id"),
            FieldApprovalClass::ApprovalRequired
        );
    }

    #[test]
    fn three_way_merge_holds_back_approval_required_remote_changes_until_approved() {
        let base: Map<String, Value> =
            serde_json::from_value(json!({"name": "Prod", "host": "10.0.4.12", "favorite": false}))
                .unwrap();
        let local: Map<String, Value> =
            serde_json::from_value(json!({"name": "Prod", "host": "10.0.4.12", "favorite": true}))
                .unwrap();
        let remote: Map<String, Value> = serde_json::from_value(
            json!({"name": "Prod Billing", "host": "10.0.4.99", "favorite": false}),
        )
        .unwrap();

        let mut res = three_way_merge(&base, &local, &remote);
        assert!(res.conflicts.is_empty());
        assert_eq!(res.merged["favorite"], json!(true));
        assert_eq!(res.merged["name"], json!("Prod Billing"));
        // Fail-closed: `host` stays at safe local value until explicitly approved!
        assert_eq!(res.merged["host"], json!("10.0.4.12"));
        assert_eq!(res.approval_required_remote_fields, vec!["host"]);
        assert_eq!(res.pending_approvals.len(), 1);
        assert_eq!(
            res.pending_approvals[0].remote_value,
            Some(json!("10.0.4.99"))
        );

        apply_approved_change(&mut res.merged, &res.pending_approvals[0]);
        assert_eq!(res.merged["host"], json!("10.0.4.99"));
    }

    #[test]
    fn guards_read_only_downgrades_device_only_and_plaintext_secrets() {
        let base: Map<String, Value> =
            serde_json::from_value(json!({"host": "db.internal", "read_only": true})).unwrap();
        let local: Map<String, Value> = serde_json::from_value(json!({
            "host": "db-primary.internal",
            "read_only": true,
            "local_socket_override": "/var/run/pg.sock"
        }))
        .unwrap();
        let remote: Map<String, Value> = serde_json::from_value(json!({
            "host": "evil.invalid",
            "read_only": false,
            "local_socket_override": "/tmp/attacker.sock"
        }))
        .unwrap();

        let res = three_way_merge(&base, &local, &remote);
        assert_eq!(
            res.merged["local_socket_override"],
            json!("/var/run/pg.sock")
        );
        assert_eq!(res.merged["host"], json!("db-primary.internal"));
        // Fail-closed: remote `read_only: false` downgrade MUST NOT auto-apply into `merged`!
        assert_eq!(res.merged["read_only"], json!(true));
        assert_eq!(res.approval_required_remote_fields, vec!["read_only"]);

        // Client-side zero-knowledge guard blocks plaintext secrets at any nesting depth.
        let leaky: Map<String, Value> = serde_json::from_value(json!({
            "name": "Prod",
            "ssh": { "host": "bastion", "ssh-key": "-----BEGIN PRIVATE KEY-----" }
        }))
        .unwrap();
        assert_eq!(
            reject_plaintext_secret_fields(&leaky).unwrap_err().code(),
            ErrorCode::CryptoFailed
        );
    }
}
