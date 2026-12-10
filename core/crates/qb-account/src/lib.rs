//! OAuth2 PKCE (`S256`) state generator, runtime QryBase Cloud / Self-Host switcher,
//! and verified Ed25519 entitlement gate (`PRD.md` §3 & §5.2).

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_cloud_api::{CloudClient, ServerOrigin};
use qb_core::{ErrorCode, FeatureCode, QbError, QbResult};
use qb_keys::jws::{EntitlementClaims, verify_entitlement_jwt};
use zeroize::Zeroize;

/// Generated OAuth2 PKCE `S256` challenge bundle for native browser login.
#[derive(Debug, Clone)]
pub struct PkceLoginRequest {
    pub state: String,
    pub code_verifier: String,
    pub code_challenge: String,
    pub authorize_url: String,
}

/// Generate a fresh RFC 7636 PKCE `S256` authorization URL for `origin`.
pub fn build_pkce_authorize_request(
    origin: &ServerOrigin,
    client_id: &str,
    redirect_uri: &str,
) -> QbResult<PkceLoginRequest> {
    let mut verifier_bytes = [0u8; 48];
    let mut state_bytes = [0u8; 24];
    aws_lc_rs::rand::fill(&mut verifier_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "CSPRNG failure"))?;
    aws_lc_rs::rand::fill(&mut state_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "CSPRNG failure"))?;

    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    verifier_bytes.zeroize();
    let state = URL_SAFE_NO_PAD.encode(state_bytes);
    state_bytes.zeroize();
    let challenge_digest = digest(&SHA256, code_verifier.as_bytes());
    let code_challenge = URL_SAFE_NO_PAD.encode(challenge_digest.as_ref());

    let authorize_url = format!(
        "{}/oauth/authorize?response_type=code&client_id={}&redirect_uri={}&scope=openid%20email%20offline_access%20app&state={}&code_challenge={}&code_challenge_method=S256",
        origin.as_str(),
        url_encode_minimal(client_id),
        url_encode_minimal(redirect_uri),
        state,
        code_challenge,
    );

    Ok(PkceLoginRequest {
        state,
        code_verifier,
        code_challenge,
        authorize_url,
    })
}

/// Evaluate whether a verified entitlement token unlocks `feature`.
#[must_use]
pub fn has_feature(claims: &EntitlementClaims, feature: FeatureCode) -> bool {
    claims.features.contains(&feature)
}

/// Fetch JWKS + device entitlement from `client` and cryptographically verify it offline.
pub async fn fetch_and_verify_entitlement(
    client: &CloudClient,
    bearer: &str,
    device_id: &str,
    machine_id_hash: &str,
    offline_requested: bool,
    now_unix: i64,
) -> QbResult<EntitlementClaims> {
    let jwks = client.get_entitlement_keys().await?;
    let ent = client
        .issue_entitlement(bearer, device_id, offline_requested)
        .await?;
    verify_entitlement_jwt(
        &ent.token,
        &jwks.keys,
        client.origin().as_str(),
        machine_id_hash,
        now_unix,
    )
}

fn url_encode_minimal(raw: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_authorize_url_uses_s256_and_custom_selfhost_origin() {
        let origin = ServerOrigin::parse("https://qrybase.acme.internal").unwrap();
        let req =
            build_pkce_authorize_request(&origin, "qrybase-macos", "dev.qrybase:/oauth/callback")
                .unwrap();
        assert!(
            req.authorize_url
                .starts_with("https://qrybase.acme.internal/oauth/authorize?")
        );
        assert!(req.authorize_url.contains("code_challenge_method=S256"));
        assert!(req.code_verifier.len() >= 43);
    }
}
