//! Ed25519 DPoP proof signing (`dpop+jwt`), RFC 7638 JWK thumbprints, and
//! offline `qrybase-entitlement+jwt` verification — wire-compatible with `qrybase-cloud`.

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, FeatureCode, QbError, QbResult};
use serde::{Deserialize, Serialize};

/// RFC 7517 Ed25519 public JWK matching `GET /v2/entitlement-keys`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ed25519Jwk {
    pub kty: String,
    pub crv: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#use: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kid: Option<String>,
    pub x: String,
}

/// Maximum validity window for standard online entitlements (`CLOUD_AND_SYNC_SPEC.md` §2).
pub const MAX_ONLINE_LEASE_SECS: i64 = 14 * 86_400;

/// Maximum validity window for explicit offline lease entitlements (`CLOUD_AND_SYNC_SPEC.md` §2).
pub const MAX_OFFLINE_LEASE_SECS: i64 = 366 * 86_400;

/// Verified claims extracted from `qrybase-entitlement+jwt`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntitlementClaims {
    pub iss: String,
    pub aud: String,
    pub sub: String,
    pub did: String,
    pub mid: String,
    pub profile: String,
    pub iat: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nbf: Option<i64>,
    pub exp: i64,
    pub features: Vec<FeatureCode>,
}

#[derive(Serialize, Deserialize)]
struct JwsHeader {
    alg: String,
    typ: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    jwk: Option<Ed25519Jwk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crit: Option<Vec<String>>,
}

#[derive(Serialize)]
struct DPoPClaims<'a> {
    jti: &'a str,
    htm: &'a str,
    htu: &'a str,
    iat: i64,
    ath: String,
}

/// Compute RFC 7638 SHA-256 JWK thumbprint (`kid`) for an Ed25519 public key.
#[must_use]
pub fn jwk_thumbprint(pub_key: &[u8; 32]) -> String {
    let x = URL_SAFE_NO_PAD.encode(pub_key);
    let canonical = format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#);
    URL_SAFE_NO_PAD.encode(digest(&SHA256, canonical.as_bytes()).as_ref())
}

fn validate_dpop_htu(htu: &str) -> QbResult<()> {
    if htu.is_empty()
        || htu
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
        || htu.contains('?')
        || htu.contains('#')
        || htu.contains('\\')
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "RFC 9449 DPoP htu must omit query, fragment, whitespace, and control characters",
        ));
    }
    let (scheme, rest) = htu.split_once("://").ok_or_else(|| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "DPoP htu must include https:// or loopback http:// scheme",
        )
    })?;
    let scheme_lc = scheme.to_ascii_lowercase();
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "DPoP htu must have a non-empty host without userinfo",
        ));
    }
    let (host, port_opt) = if let Some(after_open) = authority.strip_prefix('[') {
        let (ipv6, after_close) = after_open.split_once(']').ok_or_else(|| {
            QbError::new(
                ErrorCode::InvalidArgument,
                "malformed IPv6 host in DPoP htu",
            )
        })?;
        if ipv6.is_empty()
            || !ipv6
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
        {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "invalid IPv6 literal in DPoP htu",
            ));
        }
        let port_opt = if after_close.is_empty() {
            None
        } else if let Some(p) = after_close.strip_prefix(':') {
            Some(p)
        } else {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "invalid port syntax in DPoP htu",
            ));
        };
        (format!("[{}]", ipv6.to_ascii_lowercase()), port_opt)
    } else {
        let (h, port_opt) = match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_ascii_lowercase(), Some(p)),
            None => (authority.to_ascii_lowercase(), None),
        };
        if h.contains(':') || h.contains('[') || h.contains(']') {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "invalid host syntax in DPoP htu",
            ));
        }
        (h, port_opt)
    };
    if host.is_empty() || host == "." {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "DPoP htu host must be non-empty",
        ));
    }
    if let Some(p) = port_opt {
        let valid = !p.is_empty()
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().is_ok_and(|n| n > 0);
        if !valid {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "DPoP htu port must be in 1..=65535",
            ));
        }
    }
    let is_loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
    if scheme_lc != "https" && !(scheme_lc == "http" && is_loopback) {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "DPoP htu must use https:// or loopback http://",
        ));
    }
    Ok(())
}

/// Sign an RFC 9449 Ed25519 DPoP proof bound to HTTP method, URL (without query/fragment), and access token hash.
pub fn sign_dpop(
    dsk: &Ed25519KeyPair,
    method: &str,
    htu: &str,
    access_token: &str,
    jti: &str,
    iat_unix: i64,
) -> QbResult<String> {
    if method.is_empty()
        || !method.bytes().all(|b| b.is_ascii_alphabetic())
        || access_token.is_empty()
        || jti.is_empty()
        || jti
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "DPoP method must be ASCII alphabetic, and access_token/jti must be non-empty without whitespace",
        ));
    }
    validate_dpop_htu(htu)?;

    let pub_b64 = URL_SAFE_NO_PAD.encode(dsk.public_key().as_ref());
    let hdr = JwsHeader {
        alg: "EdDSA".to_owned(),
        typ: "dpop+jwt".to_owned(),
        kid: None,
        jwk: Some(Ed25519Jwk {
            kty: "OKP".to_owned(),
            crv: "Ed25519".to_owned(),
            r#use: None,
            alg: None,
            kid: None,
            x: pub_b64,
        }),
        crit: None,
    };
    let ath = URL_SAFE_NO_PAD.encode(digest(&SHA256, access_token.as_bytes()).as_ref());
    let claims = DPoPClaims {
        jti,
        htm: &method.to_ascii_uppercase(),
        htu,
        iat: iat_unix,
        ath,
    };

    let hdr_b64 =
        URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&hdr).map_err(|_| {
                QbError::new(ErrorCode::CryptoFailed, "marshal DPoP header failed")
            })?);
    let payload_b64 =
        URL_SAFE_NO_PAD
            .encode(serde_json::to_vec(&claims).map_err(|_| {
                QbError::new(ErrorCode::CryptoFailed, "marshal DPoP claims failed")
            })?);
    let signing_input = format!("{hdr_b64}.{payload_b64}");
    let sig = dsk.sign(signing_input.as_bytes());
    Ok(format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(sig.as_ref())
    ))
}

/// Verify an Ed25519 `qrybase-entitlement+jwt` token offline against server JWKS,
/// binding `iss`, `aud`, `did` (device ID), `mid` (machine hash), `crit`/`nbf`/`use`/`alg`,
/// and overflow-safe lease bounds (`MAX_ONLINE_LEASE_SECS` or `MAX_OFFLINE_LEASE_SECS`).
pub fn verify_entitlement_jwt(
    token: &str,
    jwks: &[Ed25519Jwk],
    expected_iss: &str,
    expected_did: &str,
    expected_mid: &str,
    max_lease_seconds: i64,
    now_unix: i64,
) -> QbResult<EntitlementClaims> {
    verify_entitlement_jwt_for_subject(
        token,
        jwks,
        expected_iss,
        None,
        expected_did,
        expected_mid,
        max_lease_seconds,
        now_unix,
    )
}

/// Verify an Ed25519 `qrybase-entitlement+jwt` token with optional `expected_sub` account binding.
#[allow(clippy::too_many_arguments)]
pub fn verify_entitlement_jwt_for_subject(
    token: &str,
    jwks: &[Ed25519Jwk],
    expected_iss: &str,
    expected_sub: Option<&str>,
    expected_did: &str,
    expected_mid: &str,
    max_lease_seconds: i64,
    now_unix: i64,
) -> QbResult<EntitlementClaims> {
    if expected_iss.is_empty()
        || expected_did.is_empty()
        || expected_mid.is_empty()
        || now_unix <= 0
        || max_lease_seconds <= 0
        || max_lease_seconds > MAX_OFFLINE_LEASE_SECS
        || expected_sub.is_some_and(|s| s.trim().is_empty())
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "entitlement verification requires non-empty iss/did/mid, positive now_unix, and valid max lease",
        ));
    }

    let mut parts = token.split('.');
    let hdr_b64 = parts
        .next()
        .ok_or_else(|| QbError::new(ErrorCode::CryptoFailed, "malformed entitlement JWT"))?;
    let payload_b64 = parts
        .next()
        .ok_or_else(|| QbError::new(ErrorCode::CryptoFailed, "malformed entitlement JWT"))?;
    let sig_b64 = parts
        .next()
        .ok_or_else(|| QbError::new(ErrorCode::CryptoFailed, "malformed entitlement JWT"))?;
    if parts.next().is_some() {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "malformed entitlement JWT",
        ));
    }

    let hdr_bytes = URL_SAFE_NO_PAD
        .decode(hdr_b64)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid JWT header base64url"))?;
    let hdr_raw: serde_json::Value = serde_json::from_slice(&hdr_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid JWT header JSON"))?;
    // RFC 7515 §4.1.11: reject ANY presence of `crit` (including empty array `[]` or `null`).
    if hdr_raw.as_object().is_none_or(|m| m.contains_key("crit")) {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "entitlement JWT contains unsupported or malformed RFC 7515 crit header",
        ));
    }
    let hdr: JwsHeader = serde_json::from_value(hdr_raw)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid JWT header JSON"))?;
    if hdr.alg != "EdDSA" || hdr.typ != "qrybase-entitlement+jwt" {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "entitlement JWT must use alg=EdDSA and typ=qrybase-entitlement+jwt",
        ));
    }

    let kid = hdr
        .kid
        .as_deref()
        .ok_or_else(|| QbError::new(ErrorCode::CryptoFailed, "entitlement JWT missing kid"))?;
    let jwk = jwks
        .iter()
        .find(|k| {
            k.kid.as_deref() == Some(kid)
                && k.kty == "OKP"
                && k.crv == "Ed25519"
                && k.r#use.as_deref().is_none_or(|u| u == "sig")
                && k.alg.as_deref().is_none_or(|a| a == "EdDSA")
        })
        .ok_or_else(|| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "no matching Ed25519 signature JWK found for entitlement kid",
            )
        })?;

    let pub_bytes = URL_SAFE_NO_PAD
        .decode(&jwk.x)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid JWK x parameter"))?;
    let pub_arr: [u8; 32] = pub_bytes
        .clone()
        .try_into()
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "JWK x must be 32 bytes"))?;
    if jwk_thumbprint(&pub_arr) != kid {
        return Err(QbError::new(
            ErrorCode::CryptoFailed,
            "JWK kid does not match RFC 7638 thumbprint",
        ));
    }

    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid JWT signature base64url"))?;
    let signing_input = format!("{hdr_b64}.{payload_b64}");
    UnparsedPublicKey::new(&ED25519, &pub_bytes)
        .verify(signing_input.as_bytes(), &sig_bytes)
        .map_err(|_| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "entitlement JWT Ed25519 signature invalid",
            )
        })?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid JWT payload base64url"))?;
    let claims: EntitlementClaims = serde_json::from_slice(&payload_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid entitlement claims JSON"))?;

    if claims.iss != expected_iss
        || claims.aud != "qrybase-app"
        || claims.sub.trim().is_empty()
        || expected_sub.is_some_and(|sub| claims.sub != sub)
        || claims.did != expected_did
        || claims.mid != expected_mid
    {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT issuer, audience, subject, device ID, or machine ID mismatch",
        ));
    }
    if claims.iat <= 0 {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT iat must be a positive Unix timestamp",
        ));
    }
    let max_skew_now = now_unix.saturating_add(300);
    if claims.iat > max_skew_now {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT iat is too far in the future",
        ));
    }
    if let Some(nbf) = claims.nbf
        && (nbf <= 0 || nbf > max_skew_now || nbf >= claims.exp)
    {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT nbf is invalid or not yet valid",
        ));
    }
    if now_unix >= claims.exp {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT has expired",
        ));
    }
    match claims.exp.checked_sub(claims.iat) {
        Some(span) if span > 0 && span <= max_lease_seconds => {}
        _ => {
            return Err(QbError::new(
                ErrorCode::AuthenticationFailed,
                "entitlement JWT validity window is invalid or exceeds maximum lease",
            ));
        }
    }

    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jwk_thumbprint_matches_go_cloud_server_vector() {
        // Matches our Docker Compose smoke test output from qrybase-cloud for zero-seed Ed25519 key!
        let seed = [0u8; 32];
        let kp = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
        let pub_arr: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        assert_eq!(
            URL_SAFE_NO_PAD.encode(pub_arr),
            "O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik"
        );
        assert_eq!(
            jwk_thumbprint(&pub_arr),
            "9ZP03Nu8GrXPAUkbKNxHOKBzxPX83SShgFkRNK-f2lw"
        );
    }

    #[test]
    fn rejects_future_dated_or_inverted_entitlement_jwt() {
        let seed = [7u8; 32];
        let kp = Ed25519KeyPair::from_seed_unchecked(&seed).unwrap();
        let pub_arr: [u8; 32] = kp.public_key().as_ref().try_into().unwrap();
        let kid = jwk_thumbprint(&pub_arr);
        let jwk = Ed25519Jwk {
            kty: "OKP".to_owned(),
            crv: "Ed25519".to_owned(),
            r#use: Some("sig".to_owned()),
            alg: Some("EdDSA".to_owned()),
            kid: Some(kid.clone()),
            x: URL_SAFE_NO_PAD.encode(pub_arr),
        };
        let sign_claims = |iat: i64, exp: i64| -> String {
            let hdr = JwsHeader {
                alg: "EdDSA".to_owned(),
                typ: "qrybase-entitlement+jwt".to_owned(),
                kid: Some(kid.clone()),
                jwk: None,
                crit: None,
            };
            let claims = EntitlementClaims {
                iss: "https://api.qrybase.dev".to_owned(),
                aud: "qrybase-app".to_owned(),
                sub: "acct-1".to_owned(),
                did: "dev-1".to_owned(),
                mid: "mid-1".to_owned(),
                profile: "selfhosted".to_owned(),
                iat,
                nbf: None,
                exp,
                features: vec![],
            };
            let h = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&hdr).unwrap());
            let p = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims).unwrap());
            let input = format!("{h}.{p}");
            let sig = kp.sign(input.as_bytes());
            format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()))
        };

        let future_tok = sign_claims(1_700_000_600, 1_700_086_400);
        assert!(
            verify_entitlement_jwt(
                &future_tok,
                std::slice::from_ref(&jwk),
                "https://api.qrybase.dev",
                "dev-1",
                "mid-1",
                MAX_ONLINE_LEASE_SECS,
                1_700_000_000
            )
            .is_err()
        );

        let inverted_tok = sign_claims(1_700_000_000, 1_700_000_000);
        assert!(
            verify_entitlement_jwt(
                &inverted_tok,
                std::slice::from_ref(&jwk),
                "https://api.qrybase.dev",
                "dev-1",
                "mid-1",
                MAX_ONLINE_LEASE_SECS,
                1_699_999_999
            )
            .is_err()
        );

        // Overflowing iat/exp span (`exp - iat` would wrap in release builds) MUST be rejected!
        let overflow_tok = sign_claims(-5_000_000_000_000_000_000, 5_000_000_000_000_000_000);
        assert!(
            verify_entitlement_jwt(
                &overflow_tok,
                std::slice::from_ref(&jwk),
                "https://api.qrybase.dev",
                "dev-1",
                "mid-1",
                MAX_OFFLINE_LEASE_SECS,
                1_700_000_000
            )
            .is_err()
        );

        // Wrong device_id MUST be rejected even with matching machine_id_hash!
        let valid_tok = sign_claims(1_700_000_000, 1_700_086_400);
        assert!(
            verify_entitlement_jwt(
                &valid_tok,
                &[jwk],
                "https://api.qrybase.dev",
                "dev-other",
                "mid-1",
                MAX_ONLINE_LEASE_SECS,
                1_700_000_010
            )
            .is_err()
        );
    }
}
