//! C ABI bridge for Personal, Organization (`org:<uuid>`), and Team (`team:<uuid>`)
//! zero-knowledge Suite `qb1` E2EE Sync and workspace management (`qrybase-cloud` `/v2`).

use super::{
    c_str_to_rust, clear_last_error, ffi_guard_ptr, json_err, json_ok, qb_error_code_str, runtime,
    unix_now_secs,
};
use aws_lc_rs::rand as aws_rand;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64_STD, URL_SAFE_NO_PAD as B64_URL};
use qb_cloud_api::{CloudClient, RegisterDeviceBody, ServerOrigin, SyncChangeInput};
use qb_keys::envelope::SecretDestination;
use qb_keys::{KeyBytes32, hkdf_info, hkdf_sha256_32};
use qb_sync::SyncEngine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::ffi::c_char;
use uuid::Uuid;
use zeroize::Zeroizing;

fn decode_dsk(dsk_pkcs8_b64: &str) -> Result<Ed25519KeyPair, String> {
    let trimmed = dsk_pkcs8_b64.trim();
    if trimmed.is_empty() {
        return Err("dsk_pkcs8_b64 is required".to_owned());
    }
    let pkcs8 = Zeroizing::new(
        B64_STD
            .decode(trimmed)
            .or_else(|_| B64_URL.decode(trimmed))
            .map_err(|e| format!("invalid base64 DSK key: {e}"))?,
    );
    Ed25519KeyPair::from_pkcs8(&pkcs8).map_err(|e| format!("invalid Ed25519 PKCS#8 key: {e}"))
}

fn decode_scope_key(scope_key_b64: &str) -> Result<KeyBytes32, String> {
    let trimmed = scope_key_b64.trim();
    let decoded = Zeroizing::new(
        B64_STD
            .decode(trimmed)
            .or_else(|_| B64_URL.decode(trimmed))
            .map_err(|e| format!("invalid base64 scope key: {e}"))?,
    );
    if decoded.len() != 32 {
        return Err("scope key must decode to exactly 32 bytes".to_owned());
    }
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&decoded);
    Ok(KeyBytes32::from_mut(&mut raw))
}

fn derive_scope_key_internal(
    origin: &str,
    scope: &str,
    passphrase: &str,
) -> Result<Zeroizing<String>, String> {
    let parsed_origin = ServerOrigin::parse(origin).map_err(|e| e.to_string())?;
    let trimmed_scope = scope.trim();
    if trimmed_scope.is_empty() {
        return Err("scope must be non-empty".to_owned());
    }
    if passphrase.is_empty() {
        return Err("passphrase must be non-empty".to_owned());
    }
    let label = format!("scope-key/{trimmed_scope}");
    let info = hkdf_info(&label, parsed_origin.as_str()).map_err(|e| e.to_string())?;
    let salt = format!("qrybase:qb1:{}:{trimmed_scope}", parsed_origin.as_str());
    let key =
        hkdf_sha256_32(salt.as_bytes(), passphrase.as_bytes(), &info).map_err(|e| e.to_string())?;
    Ok(Zeroizing::new(B64_STD.encode(key.expose())))
}

#[derive(Serialize)]
struct GeneratedDeviceKeys {
    dsk_pkcs8_b64: String,
    dsk_public_b64url: String,
    dek_public_b64url: String,
    key_device_id: String,
    install_id: String,
}

/// Generate a fresh Ed25519 DSK (PKCS#8) + public key + random X25519 DEK public key + UUIDs.
/// Caller MUST store `dsk_pkcs8_b64` strictly inside OS Keychain / Credential Manager.
#[unsafe(no_mangle)]
pub extern "C" fn qb_sync_generate_device_keys_json() -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let pkcs8 = match Ed25519KeyPair::generate_pkcs8(&aws_rand::SystemRandom::new()) {
            Ok(doc) => doc,
            Err(_) => return json_err("crypto_failed", "failed to generate Ed25519 keypair"),
        };
        let kp = match Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()) {
            Ok(k) => k,
            Err(_) => {
                return json_err("crypto_failed", "failed to parse generated Ed25519 keypair");
            }
        };
        let mut dek_pub = [0u8; 32];
        if aws_rand::fill(&mut dek_pub).is_err() {
            return json_err("crypto_failed", "failed to generate DEK key material");
        }
        let payload = GeneratedDeviceKeys {
            dsk_pkcs8_b64: B64_STD.encode(pkcs8.as_ref()),
            dsk_public_b64url: B64_URL.encode(kp.public_key().as_ref()),
            dek_public_b64url: B64_URL.encode(dek_pub),
            key_device_id: Uuid::now_v7().to_string(),
            install_id: Uuid::now_v7().to_string(),
        };
        json_ok(&payload)
    })
}

/// Deterministically derive a 32-byte Suite `qb1` HKDF-SHA256 vault scope key from a passphrase.
/// Never transmits the passphrase or derived key; returns `{ "scope_key_b64": "..." }`.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_derive_scope_key_json(
    origin: *const c_char,
    scope: *const c_char,
    passphrase: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let scope_s = c_str_to_rust(scope);
        let pass_s = Zeroizing::new(c_str_to_rust(passphrase));
        match derive_scope_key_internal(&origin_s, &scope_s, &pass_s) {
            Ok(encoded) => json_ok(&serde_json::json!({ "scope_key_b64": encoded.as_str() })),
            Err(msg) => json_err("crypto_failed", &msg),
        }
    })
}

/// Register or update this device + its Suite `qb1` Ed25519 DSK/DEK public keys on `origin/v2/devices`.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_register_device_json(
    origin: *const c_char,
    bearer: *const c_char,
    body_json: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let body_s = c_str_to_rust(body_json);
        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let body: RegisterDeviceBody = match serde_json::from_str(&body_s) {
            Ok(b) => b,
            Err(e) => {
                return json_err(
                    "invalid_argument",
                    &format!("invalid register device JSON: {e}"),
                );
            }
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };
        match rt.block_on(client.register_device(&bearer_s, &body)) {
            Ok(resp) => json_ok(&resp),
            Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
        }
    })
}

/// Fetch signed-in account profile, organizations, teams, incoming invitations, and E2EE sync scopes
/// in a single coordinated background Rust call.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings (`dsk_pkcs8_b64` may be empty).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_fetch_workspace_json(
    origin: *const c_char,
    bearer: *const c_char,
    dsk_pkcs8_b64: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let dsk_s = Zeroizing::new(c_str_to_rust(dsk_pkcs8_b64));

        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let dsk_opt = if dsk_s.trim().is_empty() {
            None
        } else {
            match decode_dsk(&dsk_s) {
                Ok(kp) => Some(kp),
                Err(msg) => return json_err("crypto_failed", &msg),
            }
        };
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };

        let result = rt.block_on(async {
            let me = client.get_me(&bearer_s).await?;
            let orgs = client
                .list_organizations(&bearer_s)
                .await
                .map(|r| r.organizations)
                .unwrap_or_default();
            let teams = client
                .list_teams(&bearer_s)
                .await
                .map(|r| r.teams)
                .unwrap_or_default();
            let invitations = client
                .list_incoming_invitations(&bearer_s)
                .await
                .map(|r| r.invitations)
                .unwrap_or_default();
            let mut dpop_reauth_needed = false;
            let scopes = if let Some(kp) = dsk_opt {
                let engine = SyncEngine::new(client.clone(), kp);
                match engine.list_scopes(&bearer_s, None, unix_now_secs()).await {
                    Ok(Some((s, _))) => Some(s),
                    Ok(None) => None,
                    Err(_) => {
                        dpop_reauth_needed = true;
                        client
                            .list_sync_scopes(&bearer_s, None)
                            .await
                            .ok()
                            .flatten()
                            .map(|(s, _)| s)
                    }
                }
            } else {
                client
                    .list_sync_scopes(&bearer_s, None)
                    .await
                    .ok()
                    .flatten()
                    .map(|(s, _)| s)
            };
            Ok::<Value, qb_core::QbError>(serde_json::json!({
                "me": me,
                "organizations": orgs,
                "teams": teams,
                "invitations": invitations,
                "sync": scopes,
                "dpop_reauth_needed": dpop_reauth_needed,
            }))
        });

        match result {
            Ok(val) => json_ok(&val),
            Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
        }
    })
}

/// Create a new organization (`POST /v2/orgs`) with an `org:<uuid>` E2EE sync scope.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_create_org_json(
    origin: *const c_char,
    bearer: *const c_char,
    name: *const c_char,
    slug: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let name_s = c_str_to_rust(name);
        let slug_s = c_str_to_rust(slug);
        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };
        match rt.block_on(client.create_organization(&bearer_s, &name_s, &slug_s)) {
            Ok(org) => json_ok(&org),
            Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
        }
    })
}

/// Create a standalone team (`org_id == ""`) or a team nested inside an organization (`org_id != ""`).
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_create_team_json(
    origin: *const c_char,
    bearer: *const c_char,
    name: *const c_char,
    slug: *const c_char,
    org_id: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let name_s = c_str_to_rust(name);
        let slug_s = c_str_to_rust(slug);
        let org_id_s = c_str_to_rust(org_id);
        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };
        let res = if org_id_s.trim().is_empty() {
            rt.block_on(client.create_team(&bearer_s, &name_s, &slug_s))
        } else {
            rt.block_on(client.create_org_team(&bearer_s, org_id_s.trim(), &name_s, &slug_s))
        };
        match res {
            Ok(team) => json_ok(&team),
            Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
        }
    })
}

/// Invite a teammate by email into an organization (`kind == "org"`) or team (`kind == "team"`).
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_invite_member_json(
    origin: *const c_char,
    bearer: *const c_char,
    kind: *const c_char,
    target_id: *const c_char,
    email: *const c_char,
    role: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let kind_s = c_str_to_rust(kind);
        let target_s = c_str_to_rust(target_id);
        let email_s = c_str_to_rust(email);
        let role_s = c_str_to_rust(role);

        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };
        match kind_s.trim() {
            "org" => match rt.block_on(client.invite_org_member(
                &bearer_s,
                target_s.trim(),
                &email_s,
                &role_s,
            )) {
                Ok(inv) => json_ok(&inv),
                Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
            },
            "team" => match rt.block_on(client.invite_team_member(
                &bearer_s,
                target_s.trim(),
                &email_s,
                &role_s,
            )) {
                Ok(inv) => json_ok(&inv),
                Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
            },
            _ => json_err("invalid_argument", "kind must be 'org' or 'team'"),
        }
    })
}

/// Accept (`action == "accept"`) or decline (`action == "decline"`) an incoming org/team invitation.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_respond_invitation_json(
    origin: *const c_char,
    bearer: *const c_char,
    kind: *const c_char,
    invitation_id: *const c_char,
    action: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let kind_s = c_str_to_rust(kind);
        let inv_s = c_str_to_rust(invitation_id);
        let action_s = c_str_to_rust(action);

        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };
        match action_s.trim() {
            "accept" => {
                match rt.block_on(client.accept_invitation(&bearer_s, kind_s.trim(), inv_s.trim()))
                {
                    Ok(val) => json_ok(&val),
                    Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
                }
            }
            "decline" => {
                match rt.block_on(client.decline_invitation(&bearer_s, kind_s.trim(), inv_s.trim()))
                {
                    Ok(()) => json_ok(&serde_json::json!({ "declined": true })),
                    Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
                }
            }
            _ => json_err("invalid_argument", "action must be 'accept' or 'decline'"),
        }
    })
}

#[derive(Deserialize)]
struct PushConnectionRequest {
    scope: String,
    epoch: i64,
    connection_id: String,
    #[serde(default)]
    base_version: i64,
    #[serde(default)]
    secret_base_version: i64,
    fields: Map<String, Value>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    scope_key_b64: Option<String>,
    #[serde(default)]
    delete: bool,
}

fn destination_from_fields(fields: &Map<String, Value>) -> SecretDestination {
    let str_field = |k: &str| {
        fields
            .get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned()
    };
    let port = fields
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .unwrap_or(0);
    let ssh_route = fields
        .get("ssh_route")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    SecretDestination {
        engine: str_field("engine"),
        host: str_field("host"),
        port,
        user: str_field("username"),
        database: str_field("database"),
        tls: str_field("tls_mode"),
        ssh_route,
    }
}

/// Push a connection record (with optional Suite `qb1` E2EE `secret_envelope` for the password)
/// to `personal`, `org:<uuid>`, or `team:<uuid>` using a fresh Ed25519 DPoP proof.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_push_connection_json(
    origin: *const c_char,
    bearer: *const c_char,
    dsk_pkcs8_b64: *const c_char,
    req_json: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let dsk_s = Zeroizing::new(c_str_to_rust(dsk_pkcs8_b64));
        let req_s = Zeroizing::new(c_str_to_rust(req_json));

        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let dsk = match decode_dsk(&dsk_s) {
            Ok(k) => k,
            Err(msg) => return json_err("crypto_failed", &msg),
        };
        let req: PushConnectionRequest = match serde_json::from_str(&req_s) {
            Ok(r) => r,
            Err(e) => {
                return json_err(
                    "invalid_argument",
                    &format!("invalid push connection JSON: {e}"),
                );
            }
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let engine = SyncEngine::new(client, dsk);
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };

        let prepared = if req.delete {
            engine.prepare_push(
                &req.scope,
                req.epoch,
                vec![SyncChangeInput {
                    kind: "connection".to_owned(),
                    record_id: req.connection_id.clone(),
                    op: "delete".to_owned(),
                    base_version: req.base_version,
                    patch: None,
                }],
            )
        } else if let (Some(pw), Some(sk_b64)) = (
            req.password.as_deref().filter(|s| !s.is_empty()),
            req.scope_key_b64
                .as_deref()
                .filter(|s| !s.trim().is_empty()),
        ) {
            let scope_key = match decode_scope_key(sk_b64) {
                Ok(k) => k,
                Err(msg) => return json_err("crypto_failed", &msg),
            };
            let dest = destination_from_fields(&req.fields);
            engine.prepare_connection_push(
                &req.scope,
                req.epoch,
                &req.connection_id,
                &req.fields,
                req.base_version,
                &scope_key,
                1,
                "db_password",
                pw,
                &dest,
                req.secret_base_version,
            )
        } else {
            engine.prepare_push(
                &req.scope,
                req.epoch,
                vec![SyncChangeInput {
                    kind: "connection".to_owned(),
                    record_id: req.connection_id.clone(),
                    op: "patch".to_owned(),
                    base_version: req.base_version,
                    patch: Some(req.fields),
                }],
            )
        };

        let prepared = match prepared {
            Ok(p) => p,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };

        match rt.block_on(engine.execute_prepared_push(&bearer_s, &prepared, unix_now_secs())) {
            Ok(resp) => json_ok(&resp),
            Err(e) => json_err(qb_error_code_str(e.code()), &e.to_string()),
        }
    })
}

/// Pull snapshot or delta records from `personal`, `org:<uuid>`, or `team:<uuid>`,
/// opening any matching Suite `qb1` `secret_envelope` records in-memory when `scope_key_b64` is supplied.
///
/// # Safety
/// All C string parameters must be valid NUL-terminated UTF-8 strings (`cursor` and `scope_key_b64` may be empty).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn qb_sync_pull_scope_json(
    origin: *const c_char,
    bearer: *const c_char,
    dsk_pkcs8_b64: *const c_char,
    scope: *const c_char,
    cursor: *const c_char,
    scope_key_b64: *const c_char,
) -> *mut c_char {
    ffi_guard_ptr(|| {
        clear_last_error();
        let origin_s = c_str_to_rust(origin);
        let bearer_s = Zeroizing::new(c_str_to_rust(bearer));
        let dsk_s = Zeroizing::new(c_str_to_rust(dsk_pkcs8_b64));
        let scope_s = c_str_to_rust(scope);
        let cursor_s = c_str_to_rust(cursor);
        let sk_s = Zeroizing::new(c_str_to_rust(scope_key_b64));

        let parsed_origin = match ServerOrigin::parse(&origin_s) {
            Ok(o) => o,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let dsk = match decode_dsk(&dsk_s) {
            Ok(k) => k,
            Err(msg) => return json_err("crypto_failed", &msg),
        };
        let scope_key = if sk_s.trim().is_empty() {
            None
        } else {
            match decode_scope_key(&sk_s) {
                Ok(k) => Some(k),
                Err(msg) => return json_err("crypto_failed", &msg),
            }
        };
        let client = match CloudClient::new(parsed_origin) {
            Ok(c) => c,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };
        let engine = SyncEngine::new(client, dsk);
        let Some(rt) = runtime() else {
            return json_err("internal", "async runtime unavailable");
        };

        let cur_opt = if cursor_s.trim().is_empty() {
            None
        } else {
            Some(cursor_s.trim())
        };
        let pulled = match rt.block_on(engine.pull(&bearer_s, scope_s.trim(), cur_opt, 250)) {
            Ok(p) => p,
            Err(e) => return json_err(qb_error_code_str(e.code()), &e.to_string()),
        };

        let mut decrypted_secrets: BTreeMap<String, String> = BTreeMap::new();
        let mut secret_versions: BTreeMap<String, i64> = BTreeMap::new();
        if let Some(ref sk) = scope_key {
            let mut conn_dests: BTreeMap<String, SecretDestination> = BTreeMap::new();
            for rec in &pulled.changes {
                if rec.kind == "connection" && !rec.deleted {
                    conn_dests.insert(rec.record_id.clone(), destination_from_fields(&rec.fields));
                }
            }
            for rec in &pulled.changes {
                if rec.kind == "secret_envelope"
                    && !rec.deleted
                    && let Some(rest) = rec.record_id.strip_prefix("env:")
                    && let Some((conn_id, secret_kind)) = rest.rsplit_once(':')
                {
                    secret_versions.insert(conn_id.to_owned(), rec.version);
                    if let Some(dest) = conn_dests.get(conn_id)
                        && let Ok(opened) = engine.open_pulled_secret_record(
                            scope_s.trim(),
                            conn_id,
                            secret_kind,
                            sk,
                            1,
                            rec,
                            dest,
                        )
                    {
                        decrypted_secrets.insert(conn_id.to_owned(), opened.to_string());
                    }
                }
            }
        }

        json_ok(&serde_json::json!({
            "scope": pulled.scope,
            "epoch": pulled.epoch,
            "high_water_revision": pulled.high_water_revision,
            "next_cursor": pulled.next_cursor,
            "has_more": pulled.has_more,
            "changes": pulled.changes,
            "decrypted_secrets": decrypted_secrets,
            "secret_versions": secret_versions,
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_key_derivation_is_deterministic_and_scope_isolated() {
        let org_scope = format!("org:{}", Uuid::now_v7());
        let team_scope = format!("team:{}", Uuid::now_v7());
        let k1 = derive_scope_key_internal("https://api.qrybase.dev", &org_scope, "vault-pass-123");
        let k2 = derive_scope_key_internal("https://api.qrybase.dev", &org_scope, "vault-pass-123");
        let k3 =
            derive_scope_key_internal("https://api.qrybase.dev", &team_scope, "vault-pass-123");
        assert!(k1.is_ok());
        assert_eq!(k1.as_deref().ok(), k2.as_deref().ok());
        assert_ne!(k1.as_deref().ok(), k3.as_deref().ok());
        assert!(decode_scope_key(k1.as_deref().map_or("", String::as_str)).is_ok());
    }

    #[test]
    fn org_scope_seals_and_opens_secret_envelope_cleanly() {
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&aws_rand::SystemRandom::new());
        assert!(pkcs8.is_ok());
        let kp = pkcs8
            .ok()
            .and_then(|d| Ed25519KeyPair::from_pkcs8(d.as_ref()).ok());
        assert!(kp.is_some());
        let origin = ServerOrigin::parse("https://api.qrybase.dev").ok();
        let client = origin.and_then(|o| CloudClient::new(o).ok());
        let (Some(kp), Some(client)) = (kp, client) else {
            return;
        };
        let engine = SyncEngine::new(client, kp);
        let org_scope = format!("org:{}", Uuid::now_v7());
        let sk_b64 = derive_scope_key_internal("https://api.qrybase.dev", &org_scope, "org-secret")
            .unwrap_or_default();
        let sk = decode_scope_key(&sk_b64).ok();
        assert!(sk.is_some());
        let Some(sk) = sk else { return };

        let mut fields = Map::new();
        fields.insert("name".into(), Value::String("Org Prod PG".into()));
        fields.insert("engine".into(), Value::String("postgres".into()));
        fields.insert("host".into(), Value::String("db.org.internal".into()));
        fields.insert("port".into(), Value::from(5432));
        fields.insert("username".into(), Value::String("analyst".into()));
        fields.insert("database".into(), Value::String("analytics".into()));
        fields.insert("tls_mode".into(), Value::String("require".into()));
        fields.insert("ssh_route".into(), Value::String(String::new()));
        let dest = destination_from_fields(&fields);

        let prepared = engine.prepare_connection_push(
            &org_scope,
            1,
            "conn-org-42",
            &fields,
            0,
            &sk,
            1,
            "db_password",
            "super-secret-org-pw",
            &dest,
            0,
        );
        assert!(prepared.is_ok());
        if let Ok(prep) = prepared {
            let env_patch = prep.request().changes[1].patch.as_ref();
            assert!(env_patch.is_some());
            if let Some(patch) = env_patch {
                let opened =
                    engine.open_pulled_secret(&org_scope, "conn-org-42", &sk, 1, patch, &dest);
                assert_eq!(
                    opened.ok().as_deref().map(String::as_str),
                    Some("super-secret-org-pw")
                );
            }
        }
    }
}
