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

/// Sign an RFC 9449 Ed25519 DPoP proof bound to HTTP method, URL, and access token hash.
pub fn sign_dpop(
    dsk: &Ed25519KeyPair,
    method: &str,
    htu: &str,
    access_token: &str,
    jti: &str,
    iat_unix: i64,
) -> QbResult<String> {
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

/// Verify an Ed25519 `qrybase-entitlement+jwt` token offline against server JWKS.
pub fn verify_entitlement_jwt(
    token: &str,
    jwks: &[Ed25519Jwk],
    expected_iss: &str,
    expected_mid: &str,
    now_unix: i64,
) -> QbResult<EntitlementClaims> {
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
    let hdr: JwsHeader = serde_json::from_slice(&hdr_bytes)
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
        .find(|k| k.kid.as_deref() == Some(kid) && k.kty == "OKP" && k.crv == "Ed25519")
        .ok_or_else(|| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "no matching Ed25519 JWK found for entitlement kid",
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

    if claims.iss != expected_iss || claims.aud != "qrybase-app" || claims.mid != expected_mid {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT issuer, audience, or machine ID mismatch",
        ));
    }
    if claims.exp <= claims.iat {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT has invalid validity window",
        ));
    }
    if claims.iat > now_unix + 300 {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT iat is too far in the future",
        ));
    }
    if now_unix >= claims.exp {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT has expired",
        ));
    }
    if claims.exp - claims.iat > 366 * 86_400 {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "entitlement JWT exceeds 366-day maximum offline lease",
        ));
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
            };
            let claims = EntitlementClaims {
                iss: "https://api.qrybase.dev".to_owned(),
                aud: "qrybase-app".to_owned(),
                sub: "acct-1".to_owned(),
                did: "dev-1".to_owned(),
                mid: "mid-1".to_owned(),
                profile: "selfhosted".to_owned(),
                iat,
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
                "mid-1",
                1_700_000_000
            )
            .is_err()
        );

        let inverted_tok = sign_claims(1_700_000_000, 1_700_000_000);
        assert!(
            verify_entitlement_jwt(
                &inverted_tok,
                &[jwk],
                "https://api.qrybase.dev",
                "mid-1",
                1_699_999_999
            )
            .is_err()
        );
    }
}
