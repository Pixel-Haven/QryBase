//! Live end-to-end Rust `qb-sync` + `qb-keys` + `qb-account` round-trip test
//! against a running M1 `qrybase-cloud` + PostgreSQL 18 instance (`TEST_CLOUD_ORIGIN`).

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_account::{
    build_pkce_authorize_request, fetch_and_verify_entitlement, has_feature, verify_pkce_callback,
};
use qb_cloud_api::{CloudClient, RegisterDeviceBody, ServerOrigin};
use qb_core::{ErrorCode, FeatureCode};
use qb_keys::KeyBytes32;
use qb_keys::envelope::SecretDestination;
use qb_sync::SyncEngine;
use serde_json::{Map, Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

#[tokio::test]
async fn live_rust_to_go_e2ee_sync_and_entitlement_roundtrip() {
    let Ok(origin_raw) = std::env::var("TEST_CLOUD_ORIGIN") else {
        return;
    };
    let origin = ServerOrigin::parse(&origin_raw).unwrap();
    let client = CloudClient::new(origin.clone()).unwrap();

    // 1. OAuth2 PKCE S256 login against live Go qrybase-cloud (ALLOW_DEV_AUTH=true)
    let pkce = build_pkce_authorize_request(&origin, "qrybase-macos", "http://127.0.0.1:49152/cb")
        .unwrap();
    let no_redirect = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let auth_resp = no_redirect
        .get(format!(
            "{}&login_hint=rust-e2e@pixelhaven.dev",
            pkce.authorize_url
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(auth_resp.status(), reqwest::StatusCode::FOUND);
    let loc = auth_resp
        .headers()
        .get("location")
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let code = verify_pkce_callback(&origin, &pkce, &loc).unwrap();

    let tok_json: Value = no_redirect
        .post(format!("{}/oauth/token", origin.as_str()))
        .form(&[
            ("grant_type", "authorization_code"),
            ("client_id", "qrybase-macos"),
            ("code", code.as_str()),
            ("redirect_uri", "http://127.0.0.1:49152/cb"),
            ("code_verifier", pkce.code_verifier.as_str()),
        ])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let bearer = tok_json["access_token"].as_str().unwrap();

    // 2. Register Rust device with Ed25519 DSK public key
    let dsk_seed = KeyBytes32::random().unwrap();
    let dsk = Ed25519KeyPair::from_seed_unchecked(dsk_seed.expose()).unwrap();
    let dsk_pub_b64 = URL_SAFE_NO_PAD.encode(dsk.public_key().as_ref());
    let machine_id_hash = "hmac-rust-core-e2e-machine-0123456789";

    let dev = client
        .register_device(
            bearer,
            &RegisterDeviceBody {
                machine_id_hash: machine_id_hash.to_owned(),
                install_id: Uuid::new_v4().to_string(),
                platform: "macos".to_owned(),
                name: "Rust Core E2E".to_owned(),
                app_version: "0.1.0".to_owned(),
                os_version: "macOS 15".to_owned(),
                key_device_id: Some(Uuid::new_v4().to_string()),
                dsk_public_key: Some(dsk_pub_b64),
                dek_public_key: None,
            },
        )
        .await
        .unwrap();

    // 3. Verify Go-signed Ed25519 qrybase-entitlement+jwt offline in Rust!
    let now_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let claims = fetch_and_verify_entitlement(
        &client,
        bearer,
        &dev.device_id,
        machine_id_hash,
        true,
        now_unix,
    )
    .await
    .unwrap();
    assert!(has_feature(&claims, FeatureCode::ServiceSync));
    assert!(has_feature(&claims, FeatureCode::CompareSync));
    assert_eq!(claims.features.len(), 12);

    // 4. Push Suite qb1 destination-bound secret_envelope + connection record with Ed25519 DPoP!
    let sync = SyncEngine::new(client.clone(), dsk);
    let scope_key = KeyBytes32::random().unwrap();
    let dest = SecretDestination {
        engine: "postgres".to_owned(),
        host: "10.0.4.12".to_owned(),
        port: 5432,
        user: "billing".to_owned(),
        database: "billing".to_owned(),
        tls: "verify_full".to_owned(),
        ssh_route: "bastion:22".to_owned(),
    };
    let conn_fields: Map<String, Value> = serde_json::from_value(json!({
        "name": "PixelHaven Prod",
        "host": "10.0.4.12",
        "port": 5432,
        "window_bounds": "stripped-device-only"
    }))
    .unwrap();

    let push = sync
        .push_connection_with_secret(
            bearer,
            "personal",
            1,
            "conn-prod-1",
            &conn_fields,
            0,
            &scope_key,
            1,
            "ultra-secret-db-pass",
            &dest,
            0,
            now_unix,
        )
        .await
        .unwrap();
    assert_eq!(push.results.len(), 2);
    assert_eq!(push.results[0].status, "applied");
    assert_eq!(push.results[1].status, "applied");

    // 5. Pull snapshot back, verify DeviceOnly field was stripped, decrypt secret_envelope,
    //    and confirm tampered destination blocks secret release!
    let pulled = sync.pull(bearer, "personal", None, 100).await.unwrap();
    let conn_rec = pulled
        .changes
        .iter()
        .find(|r| r.kind == "connection")
        .unwrap();
    assert!(!conn_rec.fields.contains_key("window_bounds"));

    let env_rec = pulled
        .changes
        .iter()
        .find(|r| r.kind == "secret_envelope")
        .unwrap();
    let decrypted = sync
        .open_pulled_secret_record(
            "personal",
            "conn-prod-1",
            "db_password",
            &scope_key,
            1,
            env_rec,
            &dest,
        )
        .unwrap();
    assert_eq!(decrypted.as_str(), "ultra-secret-db-pass");

    let mut hijacked = dest.clone();
    hijacked.host = "attacker.evil.invalid".to_owned();
    let blocked = sync
        .open_pulled_secret(
            "personal",
            "conn-prod-1",
            &scope_key,
            1,
            &env_rec.fields,
            &hijacked,
        )
        .unwrap_err();
    assert_eq!(blocked.code(), ErrorCode::CryptoFailed);
}
