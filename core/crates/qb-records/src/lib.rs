//! Canonical synced record field approval classes and deterministic 3-way merge
//! (`CLOUD_AND_SYNC_SPEC.md` §3.2 & `ARCHITECTURE.md` §2).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Security classification required for EVERY synced record field (`CLOUD_AND_SYNC_SPEC.md` §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldApprovalClass {
    /// Safe UI/organization metadata that may auto-apply cleanly.
    Inert,
    /// Security-sensitive field (destination host/port/TLS/SSH, weaker Safe Mode, looser AI policy, startup SQL)
    /// that requires explicit user review when modified remotely.
    ApprovalRequired,
    /// Strictly local device state that MUST NEVER be pushed to any sync server.
    DeviceOnly,
}

/// Complete list of known connection record fields for exhaustive CI classification verification.
pub const CONNECTION_RECORD_FIELDS: &[&str] = &[
    "name",
    "engine",
    "environment",
    "host",
    "port",
    "database",
    "username",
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

/// Classify any connection record field. Unknown fields default conservatively to `ApprovalRequired`.
#[must_use]
pub fn classify_connection_field(field: &str) -> FieldApprovalClass {
    match field {
        "name" | "folder" | "tags" | "favorite" | "secret_envelope_id" => FieldApprovalClass::Inert,

        "engine" | "environment" | "read_only" | "host" | "port" | "database" | "username"
        | "tls_mode" | "tls_ca_path" | "ssh" | "safe_mode" | "ai_policy" | "startup_sql" => {
            FieldApprovalClass::ApprovalRequired
        }

        "local_socket_override" | "last_opened_at" | "window_bounds" => {
            FieldApprovalClass::DeviceOnly
        }

        _ => FieldApprovalClass::ApprovalRequired,
    }
}

/// Strip all `DeviceOnly` fields before pushing a connection record to `qrybase-cloud`.
#[must_use]
pub fn strip_device_only_fields(fields: &Map<String, Value>) -> Map<String, Value> {
    fields
        .iter()
        .filter(|(k, _)| classify_connection_field(k) != FieldApprovalClass::DeviceOnly)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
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

/// Outcome of a deterministic 3-way record merge (`base`, `local`, `remote`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThreeWayMergeResult {
    pub merged: Map<String, Value>,
    pub conflicts: Vec<FieldConflict>,
    pub approval_required_remote_fields: Vec<String>,
}

/// Perform field-level 3-way merge between `base`, `local`, and `remote`.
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
                approval_required_remote_fields.push(key.to_owned());
            }
            if let Some(val) = r {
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
        approval_required_remote_fields,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_known_connection_field_is_explicitly_classified() {
        for &field in CONNECTION_RECORD_FIELDS {
            let class = classify_connection_field(field);
            if field == "host" || field == "ssh" || field == "safe_mode" {
                assert_eq!(class, FieldApprovalClass::ApprovalRequired);
            }
            if field == "window_bounds" {
                assert_eq!(class, FieldApprovalClass::DeviceOnly);
            }
        }
    }

    #[test]
    fn three_way_merge_auto_merges_disjoint_fields_and_flags_host_approval() {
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

        let res = three_way_merge(&base, &local, &remote);
        assert!(res.conflicts.is_empty());
        assert_eq!(res.merged["favorite"], json!(true));
        assert_eq!(res.merged["name"], json!("Prod Billing"));
        assert_eq!(res.approval_required_remote_fields, vec!["host"]);
    }

    #[test]
    fn guards_read_only_environment_device_only_and_conflict_local_preference() {
        assert_eq!(
            classify_connection_field("read_only"),
            FieldApprovalClass::ApprovalRequired
        );
        assert_eq!(
            classify_connection_field("environment"),
            FieldApprovalClass::ApprovalRequired
        );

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
        // Remote DeviceOnly injection is ignored; local value is kept.
        assert_eq!(
            res.merged["local_socket_override"],
            json!("/var/run/pg.sock")
        );
        // Conflict preserves local host until user explicitly picks KeepTheirs.
        assert_eq!(res.merged["host"], json!("db-primary.internal"));
        assert_eq!(res.conflicts.len(), 1);
        assert_eq!(res.conflicts[0].field, "host");
        // Remote read_only downgrade requires explicit approval.
        assert_eq!(res.approval_required_remote_fields, vec!["read_only"]);
    }
}
