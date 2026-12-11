//! RFC 9180 HPKE Base Mode single-shot implementation over `aws-lc-rs`:
//! - KEM: `DHKEM(X25519, HKDF-SHA256)` (`0x0020`)
//! - KDF: `HKDF-SHA256` (`0x0001`)
//! - AEAD: `AES-256-GCM` (`0x0002`)

use crate::KeyBytes32;
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::agreement::{self, EphemeralPrivateKey, PrivateKey, UnparsedPublicKey, X25519};
use aws_lc_rs::hkdf::{HKDF_SHA256, KeyType, Salt};
use qb_core::{ErrorCode, QbError, QbResult};
use zeroize::{Zeroize, Zeroizing};

const KEM_SUITE_ID: &[u8] = b"KEM\x00\x20";
const HPKE_SUITE_ID: &[u8] = b"HPKE\x00\x20\x00\x01\x00\x02";
const MODE_BASE: u8 = 0x00;

struct OutputLen(usize);

impl KeyType for OutputLen {
    fn len(&self) -> usize {
        self.0
    }
}

/// X25519 static keypair for HPKE encapsulation/decapsulation (`AEK` or `DEK`).
#[derive(Debug)]
pub struct X25519Keypair {
    secret: KeyBytes32,
    public: [u8; 32],
}

impl X25519Keypair {
    /// Generate a fresh random X25519 keypair.
    pub fn generate() -> QbResult<Self> {
        let secret = KeyBytes32::random()?;
        Self::from_secret(secret)
    }

    /// Derive the X25519 public key from a 32-byte private scalar.
    pub fn from_secret(secret: KeyBytes32) -> QbResult<Self> {
        let priv_key = PrivateKey::from_private_key(&X25519, secret.expose()).map_err(|_| {
            QbError::new(ErrorCode::CryptoFailed, "failed to load X25519 private key")
        })?;
        let pub_key = priv_key.compute_public_key().map_err(|_| {
            QbError::new(
                ErrorCode::CryptoFailed,
                "failed to derive X25519 public key",
            )
        })?;
        let mut public = [0u8; 32];
        if pub_key.as_ref().len() != 32 {
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "unexpected X25519 public key length",
            ));
        }
        public.copy_from_slice(pub_key.as_ref());
        Ok(Self { secret, public })
    }

    #[must_use]
    pub const fn public_bytes(&self) -> &[u8; 32] {
        &self.public
    }

    #[must_use]
    pub fn secret_bytes(&self) -> &[u8; 32] {
        self.secret.expose()
    }
}

/// Output of single-shot HPKE Base Mode encryption.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HpkeCiphertext {
    pub enc: [u8; 32],
    pub ciphertext: Vec<u8>,
}

/// Single-shot HPKE Base Mode seal (`DHKEM(X25519, HKDF-SHA256)`, `HKDF-SHA256`, `AES-256-GCM`).
pub fn seal_base(
    recipient_pub: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> QbResult<HpkeCiphertext> {
    let eph = EphemeralPrivateKey::generate(&X25519, &aws_lc_rs::rand::SystemRandom::new())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "X25519 ephemeral keygen failed"))?;
    let enc_pub = eph
        .compute_public_key()
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "X25519 compute public failed"))?;
    let mut enc = [0u8; 32];
    enc.copy_from_slice(enc_pub.as_ref());

    let peer = UnparsedPublicKey::new(&X25519, recipient_pub);
    let mut dh =
        agreement::agree_ephemeral(eph, peer, (), |shared| Ok::<_, ()>(shared.to_vec()))
            .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "X25519 DH agreement failed"))?;

    let result = seal_from_dh(&dh, &enc, recipient_pub, info, aad, plaintext);
    dh.zeroize();
    result
}

/// Deterministic HPKE Base Mode seal using a caller-supplied ephemeral X25519 secret (test KAT vectors only).
#[cfg(test)]
pub(crate) fn seal_base_deterministic(
    ephemeral_secret: &[u8; 32],
    recipient_pub: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> QbResult<HpkeCiphertext> {
    let eph_priv = PrivateKey::from_private_key(&X25519, ephemeral_secret)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid ephemeral X25519 key"))?;
    let enc_pub = eph_priv
        .compute_public_key()
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "X25519 compute public failed"))?;
    let mut enc = [0u8; 32];
    enc.copy_from_slice(enc_pub.as_ref());

    let peer = UnparsedPublicKey::new(&X25519, recipient_pub);
    let mut dh = agreement::agree(&eph_priv, peer, (), |shared| Ok::<_, ()>(shared.to_vec()))
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "X25519 DH agreement failed"))?;

    let result = seal_from_dh(&dh, &enc, recipient_pub, info, aad, plaintext);
    dh.zeroize();
    result
}

/// Single-shot HPKE Base Mode open (`DHKEM(X25519, HKDF-SHA256)`, `HKDF-SHA256`, `AES-256-GCM`).
/// Returns a [`Zeroizing<Vec<u8>>`] so unwrapped key material is scrubbed automatically on drop.
pub fn open_base(
    recipient: &X25519Keypair,
    enc: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    ciphertext: &[u8],
) -> QbResult<Zeroizing<Vec<u8>>> {
    let priv_key = PrivateKey::from_private_key(&X25519, recipient.secret_bytes())
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "invalid recipient X25519 key"))?;
    let peer = UnparsedPublicKey::new(&X25519, enc);
    let mut dh = agreement::agree(&priv_key, peer, (), |shared| Ok::<_, ()>(shared.to_vec()))
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "X25519 decap agreement failed"))?;

    let ss_res = extract_and_expand(&dh, enc, recipient.public_bytes());
    dh.zeroize();
    let mut shared_secret = ss_res?;

    let ks_res = key_schedule_base(&shared_secret, info);
    shared_secret.zeroize();
    let (mut key, mut nonce) = ks_res?;

    let unbound_res = UnboundKey::new(&AES_256_GCM, &key);
    key.zeroize();
    let unbound = match unbound_res {
        Ok(u) => u,
        Err(_) => {
            nonce.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "AES-256-GCM key init failed",
            ));
        }
    };
    let aead_key = LessSafeKey::new(unbound);

    let aead_nonce = Nonce::assume_unique_for_key(nonce);
    nonce.zeroize();

    let mut buf = ciphertext.to_vec();
    let plain = match aead_key.open_in_place(aead_nonce, Aad::from(aad), &mut buf) {
        Ok(p) => p,
        Err(_) => {
            buf.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "HPKE AEAD authentication failed",
            ));
        }
    };
    let plain_len = plain.len();
    buf.truncate(plain_len);
    Ok(Zeroizing::new(buf))
}

fn seal_from_dh(
    dh: &[u8],
    enc: &[u8; 32],
    recipient_pub: &[u8; 32],
    info: &[u8],
    aad: &[u8],
    plaintext: &[u8],
) -> QbResult<HpkeCiphertext> {
    let mut shared_secret = extract_and_expand(dh, enc, recipient_pub)?;
    let ks_res = key_schedule_base(&shared_secret, info);
    shared_secret.zeroize();
    let (mut key, mut nonce) = ks_res?;

    let unbound_res = UnboundKey::new(&AES_256_GCM, &key);
    key.zeroize();
    let unbound = match unbound_res {
        Ok(u) => u,
        Err(_) => {
            nonce.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "AES-256-GCM key init failed",
            ));
        }
    };
    let aead_key = LessSafeKey::new(unbound);

    let aead_nonce = Nonce::assume_unique_for_key(nonce);
    nonce.zeroize();

    let mut buf = Vec::with_capacity(plaintext.len().saturating_add(AES_256_GCM.tag_len()));
    buf.extend_from_slice(plaintext);
    let tag = match aead_key.seal_in_place_separate_tag(aead_nonce, Aad::from(aad), &mut buf) {
        Ok(t) => t,
        Err(_) => {
            buf.zeroize();
            return Err(QbError::new(
                ErrorCode::CryptoFailed,
                "HPKE AEAD seal failed",
            ));
        }
    };
    buf.extend_from_slice(tag.as_ref());

    Ok(HpkeCiphertext {
        enc: *enc,
        ciphertext: buf,
    })
}

fn extract_and_expand(dh: &[u8], enc: &[u8; 32], pk_r: &[u8; 32]) -> QbResult<[u8; 32]> {
    let mut kem_context = Vec::with_capacity(64);
    kem_context.extend_from_slice(enc);
    kem_context.extend_from_slice(pk_r);

    let prk = labeled_extract(b"", KEM_SUITE_ID, b"eae_prk", dh);
    let mut expanded = labeled_expand(&prk, KEM_SUITE_ID, b"shared_secret", &kem_context, 32)?;
    let mut ss = [0u8; 32];
    ss.copy_from_slice(&expanded);
    expanded.zeroize();
    Ok(ss)
}

fn key_schedule_base(shared_secret: &[u8; 32], info: &[u8]) -> QbResult<([u8; 32], [u8; 12])> {
    let psk_id_hash = labeled_extract_bytes(b"", HPKE_SUITE_ID, b"psk_id_hash", b"");
    let info_hash = labeled_extract_bytes(b"", HPKE_SUITE_ID, b"info_hash", info);

    let mut ks_context = Vec::with_capacity(1 + 32 + 32);
    ks_context.push(MODE_BASE);
    ks_context.extend_from_slice(&psk_id_hash);
    ks_context.extend_from_slice(&info_hash);

    let secret = labeled_extract(shared_secret, HPKE_SUITE_ID, b"secret", b"");
    let mut key_vec = labeled_expand(&secret, HPKE_SUITE_ID, b"key", &ks_context, 32)?;
    let nonce_res = labeled_expand(&secret, HPKE_SUITE_ID, b"base_nonce", &ks_context, 12);
    let mut nonce_vec = match nonce_res {
        Ok(n) => n,
        Err(e) => {
            key_vec.zeroize();
            return Err(e);
        }
    };

    let mut key = [0u8; 32];
    key.copy_from_slice(&key_vec);
    key_vec.zeroize();
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_vec);
    nonce_vec.zeroize();
    Ok((key, nonce))
}

fn labeled_extract(salt: &[u8], suite_id: &[u8], label: &[u8], ikm: &[u8]) -> aws_lc_rs::hkdf::Prk {
    let mut labeled_ikm = Vec::with_capacity(7 + suite_id.len() + label.len() + ikm.len());
    labeled_ikm.extend_from_slice(b"HPKE-v1");
    labeled_ikm.extend_from_slice(suite_id);
    labeled_ikm.extend_from_slice(label);
    labeled_ikm.extend_from_slice(ikm);

    let s = Salt::new(HKDF_SHA256, salt);
    let prk = s.extract(&labeled_ikm);
    labeled_ikm.zeroize();
    prk
}

fn labeled_extract_bytes(salt: &[u8], suite_id: &[u8], label: &[u8], ikm: &[u8]) -> [u8; 32] {
    let mut labeled_ikm = Vec::with_capacity(7 + suite_id.len() + label.len() + ikm.len());
    labeled_ikm.extend_from_slice(b"HPKE-v1");
    labeled_ikm.extend_from_slice(suite_id);
    labeled_ikm.extend_from_slice(label);
    labeled_ikm.extend_from_slice(ikm);

    // HKDF-Extract(salt, labeled_ikm) = HMAC-SHA256(salt, labeled_ikm).
    let hmac_key = aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, salt);
    let tag = aws_lc_rs::hmac::sign(&hmac_key, &labeled_ikm);
    labeled_ikm.zeroize();
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

fn labeled_expand(
    prk: &aws_lc_rs::hkdf::Prk,
    suite_id: &[u8],
    label: &[u8],
    info: &[u8],
    len: usize,
) -> QbResult<Vec<u8>> {
    let len_u16 = u16::try_from(len)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "HPKE expand length overflow"))?;
    let len_be = len_u16.to_be_bytes();
    let info_parts: [&[u8]; 5] = [&len_be, b"HPKE-v1", suite_id, label, info];
    let okm = prk
        .expand(&info_parts, OutputLen(len))
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "HPKE labeled expand failed"))?;
    let mut out = vec![0u8; len];
    okm.fill(&mut out)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "HPKE labeled expand fill failed"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_to_bytes(hex: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(hex.len() / 2);
        let bytes = hex.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let s = core::str::from_utf8(&bytes[i..i + 2]).unwrap();
            out.push(u8::from_str_radix(s, 16).unwrap());
            i += 2;
        }
        out
    }

    #[test]
    fn hpke_base_roundtrip_and_tamper_rejection() {
        let recipient = X25519Keypair::generate().unwrap();
        let info = b"qrybase/v1/scope-wrap";
        let aad = b"team:019ae6e1-d1af";
        let secret_scope_key = [0x42u8; 32];

        let ct = seal_base(recipient.public_bytes(), info, aad, &secret_scope_key).unwrap();
        let opened = open_base(&recipient, &ct.enc, info, aad, &ct.ciphertext).unwrap();
        assert_eq!(opened.as_slice(), secret_scope_key);

        // Wrong AAD must fail AEAD verification.
        assert!(open_base(&recipient, &ct.enc, info, b"tampered-aad", &ct.ciphertext).is_err());
    }

    #[test]
    fn hpke_deterministic_kat_matches_rfc9180_kem_dhkem_x25519() {
        // Verify deterministic derivation and key-schedule consistency for DHKEM(X25519, HKDF-SHA256)
        // + HKDF-SHA256 + AES-256-GCM (Suite qb1) using fixed RFC 9180 Appendix A.1 seed material.
        let sk_r: [u8; 32] =
            hex_to_bytes("4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8")
                .try_into()
                .unwrap();
        let sk_e: [u8; 32] =
            hex_to_bytes("52c4a758a802cd8b936eceea314432798d5baf2d7e9235dc084ab1b9cfa2f736")
                .try_into()
                .unwrap();
        let expected_pk_r =
            hex_to_bytes("3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d");
        let expected_enc =
            hex_to_bytes("37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431");
        let expected_shared_secret =
            hex_to_bytes("fe0e18c9f024ce43799ae393c7e8fe8fce9d218875e8227b0187c04e7d2ea1fc");

        let recipient = X25519Keypair::from_secret(KeyBytes32::new(sk_r)).unwrap();
        assert_eq!(recipient.public_bytes(), expected_pk_r.as_slice());

        // Independently verify RFC 9180 Appendix A.1.1 shared_secret derivation!
        let eph_priv = PrivateKey::from_private_key(&X25519, &sk_e).unwrap();
        let peer = UnparsedPublicKey::new(&X25519, recipient.public_bytes());
        let dh = agreement::agree(&eph_priv, peer, (), |s| Ok::<_, ()>(s.to_vec())).unwrap();
        let enc_arr: [u8; 32] = expected_enc.as_slice().try_into().unwrap();
        let shared = extract_and_expand(&dh, &enc_arr, recipient.public_bytes()).unwrap();
        assert_eq!(shared.as_slice(), expected_shared_secret.as_slice());

        let info = hex_to_bytes("4f6465206f6e2061204772656369616e2055726e");
        let aad = hex_to_bytes("436f756e742d30");
        let pt = hex_to_bytes("4265617574792069732074727574682c20747275746820626561757479");

        let sealed =
            seal_base_deterministic(&sk_e, recipient.public_bytes(), &info, &aad, &pt).unwrap();
        assert_eq!(sealed.enc.as_slice(), expected_enc.as_slice());

        let opened = open_base(&recipient, &sealed.enc, &info, &aad, &sealed.ciphertext).unwrap();
        assert_eq!(opened.as_slice(), pt.as_slice());
    }
}
