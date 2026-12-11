//! OAuth2 PKCE (`S256`) state generator + RFC 9207 `iss` callback validator, runtime
//! QryBase Cloud / Self-Host switcher, and offline Ed25519 entitlement gate (`PRD.md` §3 & §5.2).

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_cloud_api::{CloudClient, ServerOrigin};
use qb_core::{ErrorCode, FeatureCode, QbError, QbResult};
use qb_keys::jws::{
    EntitlementClaims, MAX_OFFLINE_LEASE_SECS, MAX_ONLINE_LEASE_SECS, verify_entitlement_jwt,
};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Generated OAuth2 PKCE `S256` challenge bundle for native browser login.
/// Redacts `code_verifier` and `state` in `Debug` output and zeroizes them on drop (`AGENTS.md` §6).
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PkceLoginRequest {
    pub state: String,
    pub code_verifier: String,
    pub code_challenge: String,
    pub redirect_uri: String,
    pub authorize_url: String,
}

impl std::fmt::Debug for PkceLoginRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PkceLoginRequest")
            .field("state", &"[REDACTED]")
            .field("code_verifier", &"[REDACTED]")
            .field("code_challenge", &self.code_challenge)
            .field("redirect_uri", &self.redirect_uri)
            .finish()
    }
}

fn is_allowed_native_redirect_uri(redirect_uri: &str) -> bool {
    if redirect_uri.is_empty()
        || redirect_uri.trim() != redirect_uri
        || redirect_uri.contains('#')
        || redirect_uri.contains('?')
        || redirect_uri.contains('\\')
        || redirect_uri
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return false;
    }
    if matches!(
        redirect_uri,
        "dev.qrybase:/oauth/callback" | "qrybase://oauth/callback"
    ) {
        return true;
    }
    let lower = redirect_uri.to_ascii_lowercase();
    if lower.starts_with("http://127.0.0.1:") || lower.starts_with("http://[::1]:") {
        // Require pure-digit numeric port in 1..=65535 followed by `/` path.
        let after_scheme = &redirect_uri["http://".len()..];
        let port_start = if after_scheme.starts_with("[::1]:") {
            "[::1]:".len()
        } else {
            "127.0.0.1:".len()
        };
        let rest = &after_scheme[port_start..];
        if let Some((port_str, path)) = rest.split_once('/') {
            return !port_str.is_empty()
                && port_str.bytes().all(|b| b.is_ascii_digit())
                && port_str.parse::<u16>().is_ok_and(|p| p > 0)
                && !path.is_empty();
        }
    }
    false
}

/// Generate a fresh RFC 7636 PKCE `S256` authorization URL for `origin`.
pub fn build_pkce_authorize_request(
    origin: &ServerOrigin,
    client_id: &str,
    redirect_uri: &str,
) -> QbResult<PkceLoginRequest> {
    if client_id.is_empty()
        || client_id.trim() != client_id
        || client_id
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "OAuth client_id must be non-empty without whitespace or control characters",
        ));
    }
    if !is_allowed_native_redirect_uri(redirect_uri) {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "OAuth redirect_uri must be a registered native custom scheme or loopback callback",
        ));
    }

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
        redirect_uri: redirect_uri.to_owned(),
        authorize_url,
    })
}

/// Validate an OAuth2 authorization callback URL:
/// 1. Verifies callback base URI matches `req.redirect_uri` (strip `#` fragment before `?` query).
/// 2. Rejects duplicate OAuth parameters (RFC 6749 §3.1 / RFC 9207 §2.4) and malformed `%XX`.
/// 3. Rejects OAuth error responses (`error` / `error_description`).
/// 4. Enforces RFC 9207 `iss == expected_origin` (defends against Authorization Server Mix-Up).
/// 5. Constant-time verifies `state == req.state` (defends against CSRF).
/// 6. Returns the extracted authorization `code`.
pub fn verify_pkce_callback(
    expected_origin: &ServerOrigin,
    req: &PkceLoginRequest,
    callback_url: &str,
) -> QbResult<String> {
    if req.state.is_empty() || !is_allowed_native_redirect_uri(&req.redirect_uri) {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "PkceLoginRequest must have a non-empty state and valid redirect_uri",
        ));
    }
    // Strip fragment FIRST so `#frag?code=...` can never smuggle query parameters.
    let before_frag = callback_url.split('#').next().unwrap_or("");
    let (base, query) = before_frag.split_once('?').ok_or_else(|| {
        QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth callback URL missing query parameters",
        )
    })?;
    if base != req.redirect_uri {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth callback URI does not match registered redirect_uri",
        ));
    }

    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut iss: Option<String> = None;
    let mut oauth_err: Option<String> = None;
    let mut oauth_err_desc: Option<String> = None;

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let val = percent_decode(v)?;
        let slot = match k {
            "code" => Some(&mut code),
            "state" => Some(&mut state),
            "iss" => Some(&mut iss),
            "error" => Some(&mut oauth_err),
            "error_description" => Some(&mut oauth_err_desc),
            _ => None,
        };
        if let Some(target) = slot {
            if target.is_some() {
                return Err(QbError::new(
                    ErrorCode::AuthenticationFailed,
                    format!("OAuth callback contains duplicate '{k}' parameter"),
                ));
            }
            *target = Some(val);
        }
    }

    if let Some(err) = oauth_err {
        let desc = oauth_err_desc.unwrap_or_default();
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            format!("OAuth provider returned error '{err}': {desc}"),
        ));
    }

    let got_state = state.ok_or_else(|| {
        QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth callback missing state parameter",
        )
    })?;
    if verify_slices_are_equal(got_state.as_bytes(), req.state.as_bytes()).is_err() {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth state mismatch (CSRF protection)",
        ));
    }

    let got_iss = iss.ok_or_else(|| {
        QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth callback missing RFC 9207 iss parameter",
        )
    })?;
    let canonical_iss = ServerOrigin::parse(&got_iss).map_err(|_| {
        QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth callback RFC 9207 iss is not a valid origin",
        )
    })?;
    if canonical_iss != *expected_origin {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth RFC 9207 issuer mismatch (mix-up protection)",
        ));
    }

    let got_code = code.filter(|c| !c.is_empty()).ok_or_else(|| {
        QbError::new(
            ErrorCode::AuthenticationFailed,
            "OAuth callback missing authorization code",
        )
    })?;
    Ok(got_code)
}

/// Evaluate whether a verified entitlement token unlocks `feature`.
#[must_use]
pub fn has_feature(claims: &EntitlementClaims, feature: FeatureCode) -> bool {
    claims.features.contains(&feature)
}

/// Fetch JWKS + device entitlement from `client` and cryptographically verify it offline,
/// binding `iss`, `did` (`device_id`), `mid` (`machine_id_hash`), and online/offline max lease.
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
    let max_lease = if offline_requested {
        MAX_OFFLINE_LEASE_SECS
    } else {
        MAX_ONLINE_LEASE_SECS
    };
    verify_entitlement_jwt(
        &ent.token,
        &jwks.keys,
        client.origin().as_str(),
        device_id,
        machine_id_hash,
        max_lease,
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

fn percent_decode(raw: &str) -> QbResult<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(QbError::new(
                    ErrorCode::AuthenticationFailed,
                    "malformed percent-encoding in OAuth callback",
                ));
            }
            let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) else {
                return Err(QbError::new(
                    ErrorCode::AuthenticationFailed,
                    "malformed percent-encoding in OAuth callback",
                ));
            };
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        QbError::new(
            ErrorCode::AuthenticationFailed,
            "invalid UTF-8 in OAuth callback parameter",
        )
    })
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_authorize_url_uses_s256_redacts_debug_and_verifies_rfc9207_callback() {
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
        let dbg = format!("{req:?}");
        assert!(!dbg.contains(&req.code_verifier));
        assert!(!dbg.contains(&req.state));

        // Reject arbitrary remote redirect_uri.
        assert!(
            build_pkce_authorize_request(&origin, "qrybase-macos", "https://evil.invalid/cb")
                .is_err()
        );

        // Verify RFC 9207 callback succeeds on matching state+iss and rejects mix-up iss.
        let ok_cb = format!(
            "dev.qrybase:/oauth/callback?code=authcode123&state={}&iss=https%3A%2F%2Fqrybase.acme.internal",
            req.state
        );
        assert_eq!(
            verify_pkce_callback(&origin, &req, &ok_cb).unwrap(),
            "authcode123"
        );

        let mixup_cb = format!(
            "dev.qrybase:/oauth/callback?code=authcode123&state={}&iss=https%3A%2F%2Fevil.invalid",
            req.state
        );
        assert!(verify_pkce_callback(&origin, &req, &mixup_cb).is_err());
    }
}
