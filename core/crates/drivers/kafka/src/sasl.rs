//! Pure-Rust Kafka SASL authentication (`PLAIN`, `SCRAM-SHA-256`, `SCRAM-SHA-512`)
//! backed strictly by `aws-lc-rs` (RFC 5802 / RFC 7677).

use aws_lc_rs::{constant_time, digest, hmac, pbkdf2, rand::SecureRandom, rand::SystemRandom};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use qb_core::{ErrorCode, QbError, QbResult};
use std::num::NonZeroU32;
use zeroize::Zeroizing;

const MIN_SCRAM_ITERATIONS: u32 = 4096;
const MAX_SCRAM_ITERATIONS: u32 = 1_000_000;

/// Supported Kafka SASL authentication mechanisms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SaslMechanism {
    #[default]
    None,
    Plain,
    ScramSha256,
    ScramSha512,
}

impl SaslMechanism {
    #[must_use]
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Plain => "PLAIN",
            Self::ScramSha256 => "SCRAM-SHA-256",
            Self::ScramSha512 => "SCRAM-SHA-512",
        }
    }

    pub fn parse(raw: &str) -> QbResult<Self> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "" | "NONE" | "NOAUTH" => Ok(Self::None),
            "PLAIN" => Ok(Self::Plain),
            "SCRAM-SHA-256" | "SCRAM_SHA_256" | "SCRAM256" => Ok(Self::ScramSha256),
            "SCRAM-SHA-512" | "SCRAM_SHA_512" | "SCRAM512" => Ok(Self::ScramSha512),
            other => Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "unsupported Kafka SASL mechanism '{other}' (expected NONE, PLAIN, SCRAM-SHA-256, or SCRAM-SHA-512)"
                ),
            )),
        }
    }
}

/// Build a Kafka `SASL/PLAIN` payload (`\0<username>\0<password>`).
#[must_use]
pub fn build_plain_payload(username: &str, password: &str) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::with_capacity(username.len() + password.len() + 2));
    out.push(0);
    out.extend_from_slice(username.as_bytes());
    out.push(0);
    out.extend_from_slice(password.as_bytes());
    out
}

/// Escape RFC 5802 SASL username (`=` -> `=3D`, `,` -> `=2C`).
fn scram_escape_username(user: &str) -> String {
    user.replace('=', "=3D").replace(',', "=2C")
}

/// Client-side SCRAM-SHA-256 / SCRAM-SHA-512 handshake state machine.
#[derive(Debug)]
pub struct ScramClient {
    mechanism: SaslMechanism,
    client_nonce: String,
    client_first_bare: String,
    password: Zeroizing<String>,
    expected_server_sig: Option<Zeroizing<Vec<u8>>>,
}

impl ScramClient {
    pub fn start(
        mechanism: SaslMechanism,
        username: &str,
        password: &str,
    ) -> QbResult<(Self, Vec<u8>)> {
        if !matches!(
            mechanism,
            SaslMechanism::ScramSha256 | SaslMechanism::ScramSha512
        ) {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "ScramClient requires SCRAM-SHA-256 or SCRAM-SHA-512",
            ));
        }
        let mut nonce_raw = [0u8; 24];
        SystemRandom::new()
            .fill(&mut nonce_raw)
            .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "failed to generate SCRAM nonce"))?;
        let client_nonce = B64.encode(nonce_raw);
        let client_first_bare = format!("n={},r={client_nonce}", scram_escape_username(username));
        let client_first_msg = format!("n,,{client_first_bare}");
        Ok((
            Self {
                mechanism,
                client_nonce,
                client_first_bare,
                password: Zeroizing::new(password.to_owned()),
                expected_server_sig: None,
            },
            client_first_msg.into_bytes(),
        ))
    }

    pub fn step_server_first(&mut self, server_first_bytes: &[u8]) -> QbResult<Vec<u8>> {
        let server_first = std::str::from_utf8(server_first_bytes).map_err(|_| {
            QbError::new(
                ErrorCode::AuthenticationFailed,
                "invalid UTF-8 in SCRAM server-first-message",
            )
        })?;

        let mut server_nonce: Option<&str> = None;
        let mut salt_b64: Option<&str> = None;
        let mut iter_str: Option<&str> = None;
        for part in server_first.split(',') {
            if let Some(v) = part.strip_prefix("r=") {
                server_nonce = Some(v);
            } else if let Some(v) = part.strip_prefix("s=") {
                salt_b64 = Some(v);
            } else if let Some(v) = part.strip_prefix("i=") {
                iter_str = Some(v);
            }
        }

        let r = server_nonce.ok_or_else(|| {
            QbError::new(
                ErrorCode::AuthenticationFailed,
                "SCRAM server missing nonce",
            )
        })?;
        if !r.starts_with(&self.client_nonce) || r.len() <= self.client_nonce.len() {
            return Err(QbError::new(
                ErrorCode::AuthenticationFailed,
                "SCRAM server nonce does not extend client nonce",
            ));
        }

        let salt = B64
            .decode(salt_b64.ok_or_else(|| {
                QbError::new(ErrorCode::AuthenticationFailed, "SCRAM server missing salt")
            })?)
            .map_err(|_| {
                QbError::new(ErrorCode::AuthenticationFailed, "SCRAM invalid base64 salt")
            })?;

        let iterations: u32 = iter_str
            .ok_or_else(|| {
                QbError::new(
                    ErrorCode::AuthenticationFailed,
                    "SCRAM server missing iteration count",
                )
            })?
            .parse()
            .map_err(|_| {
                QbError::new(
                    ErrorCode::AuthenticationFailed,
                    "SCRAM invalid iteration count",
                )
            })?;
        if !(MIN_SCRAM_ITERATIONS..=MAX_SCRAM_ITERATIONS).contains(&iterations) {
            return Err(QbError::new(
                ErrorCode::AuthenticationFailed,
                format!("SCRAM iteration count {iterations} outside safe bounds"),
            ));
        }
        let nz_iter = NonZeroU32::new(iterations).ok_or_else(|| {
            QbError::new(ErrorCode::AuthenticationFailed, "zero SCRAM iterations")
        })?;

        let (pbkdf2_alg, hmac_alg, digest_alg, hash_len) = match self.mechanism {
            SaslMechanism::ScramSha256 => (
                pbkdf2::PBKDF2_HMAC_SHA256,
                hmac::HMAC_SHA256,
                &digest::SHA256,
                32usize,
            ),
            SaslMechanism::ScramSha512 => (
                pbkdf2::PBKDF2_HMAC_SHA512,
                hmac::HMAC_SHA512,
                &digest::SHA512,
                64usize,
            ),
            _ => {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "invalid SCRAM mechanism",
                ));
            }
        };

        let mut salted_password = Zeroizing::new(vec![0u8; hash_len]);
        pbkdf2::derive(
            pbkdf2_alg,
            nz_iter,
            &salt,
            self.password.as_bytes(),
            &mut salted_password,
        );

        let sp_key = hmac::Key::new(hmac_alg, &salted_password);
        let client_key = Zeroizing::new(hmac::sign(&sp_key, b"Client Key").as_ref().to_vec());
        let server_key = Zeroizing::new(hmac::sign(&sp_key, b"Server Key").as_ref().to_vec());
        let stored_key = digest::digest(digest_alg, &client_key);

        let client_final_without_proof = format!("c=biws,r={r}");
        let auth_message = format!(
            "{},{server_first},{client_final_without_proof}",
            self.client_first_bare
        );

        let stored_hmac_key = hmac::Key::new(hmac_alg, stored_key.as_ref());
        let client_sig = hmac::sign(&stored_hmac_key, auth_message.as_bytes());
        let client_sig_bytes = client_sig.as_ref();

        let mut proof = Zeroizing::new(vec![0u8; hash_len]);
        for i in 0..hash_len {
            proof[i] = client_key[i] ^ client_sig_bytes[i];
        }

        let server_hmac_key = hmac::Key::new(hmac_alg, &server_key);
        let expected_server_sig = Zeroizing::new(
            hmac::sign(&server_hmac_key, auth_message.as_bytes())
                .as_ref()
                .to_vec(),
        );
        self.expected_server_sig = Some(expected_server_sig);

        let client_final = format!("{client_final_without_proof},p={}", B64.encode(&proof));
        Ok(client_final.into_bytes())
    }

    pub fn verify_server_final(&self, server_final_bytes: &[u8]) -> QbResult<()> {
        let server_final = std::str::from_utf8(server_final_bytes).map_err(|_| {
            QbError::new(
                ErrorCode::AuthenticationFailed,
                "invalid UTF-8 in SCRAM server-final-message",
            )
        })?;
        for part in server_final.split(',') {
            if let Some(err_val) = part.strip_prefix("e=") {
                return Err(QbError::new(
                    ErrorCode::AuthenticationFailed,
                    format!("SCRAM server rejected authentication: {err_val}"),
                ));
            }
            if let Some(v_b64) = part.strip_prefix("v=") {
                let server_sig = B64.decode(v_b64).map_err(|_| {
                    QbError::new(
                        ErrorCode::AuthenticationFailed,
                        "invalid base64 in SCRAM server signature",
                    )
                })?;
                let expected = self.expected_server_sig.as_ref().ok_or_else(|| {
                    QbError::new(
                        ErrorCode::AuthenticationFailed,
                        "SCRAM handshake out of order",
                    )
                })?;
                constant_time::verify_slices_are_equal(expected, &server_sig).map_err(|_| {
                    QbError::new(
                        ErrorCode::AuthenticationFailed,
                        "SCRAM server signature verification failed",
                    )
                })?;
                return Ok(());
            }
        }
        Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "SCRAM server-final-message missing verifier",
        ))
    }
}
