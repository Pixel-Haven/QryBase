//! Short Authentication Strings (SAS) for new-device approval (65-bit entropy: 5 × 13-bit
//! clean-room word-pairs) and 78-bit teammate identity fingerprints (6 × 13-bit word-pairs)
//! + origin-bound `QBF1:` QR payloads (`CLOUD_AND_SYNC_SPEC.md` §3.3).

use crate::{SUITE_ID, append_lp};
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, QbError, QbResult};

/// 64 distinct crisp prefixes (6 bits). Combined with 128 nouns (`7 bits`), produces
/// `64 × 128 = 8,192` (`2^13`) unambiguous human-readable word-pairs with ZERO modulo bias:
/// - 5 pairs = **65 bits** of SAS entropy (exceeding spec's ~64-bit target)
/// - 6 pairs = **78 bits** of teammate fingerprint entropy (exceeding spec's ~77-bit target)
const PREFIXES: [&str; 64] = [
    "amber", "arctic", "ash", "astral", "autumn", "azure", "basalt", "birch", "blazing", "bold",
    "brass", "bright", "brisk", "bronze", "calm", "cedar", "cinder", "citrus", "clear", "cobalt",
    "copper", "coral", "crisp", "crimson", "crystal", "dappled", "dawn", "deep", "dusk", "eager",
    "ebony", "emerald", "faint", "fierce", "flint", "frost", "gentle", "gilded", "glacial",
    "golden", "granite", "harbor", "hazel", "hollow", "ivory", "jade", "keen", "lunar", "maple",
    "marble", "misty", "mossy", "noble", "ochre", "olive", "opal", "pale", "pebble", "pine",
    "polar", "quartz", "quiet", "rapid", "solar",
];

/// 128 distinct crisp nouns (7 bits), completely disjoint from `PREFIXES`.
const NOUNS: [&str; 128] = [
    "acorn",
    "albatross",
    "alder",
    "anchor",
    "antelope",
    "anvil",
    "arch",
    "arrow",
    "aspen",
    "atlas",
    "badger",
    "bamboo",
    "banjo",
    "barge",
    "barley",
    "beacon",
    "beaver",
    "belfry",
    "berry",
    "bison",
    "blossom",
    "boulder",
    "bramble",
    "breeze",
    "bridge",
    "brook",
    "buck",
    "cabin",
    "cactus",
    "cairn",
    "canary",
    "canyon",
    "caribou",
    "cascade",
    "castle",
    "cavern",
    "chamois",
    "clover",
    "comet",
    "compass",
    "condor",
    "cougar",
    "crane",
    "creek",
    "crest",
    "cricket",
    "crocus",
    "crown",
    "cypress",
    "dagger",
    "delta",
    "dolphin",
    "dove",
    "dragon",
    "dune",
    "eagle",
    "eclipse",
    "eddy",
    "egret",
    "elk",
    "ember",
    "falcon",
    "fawn",
    "fern",
    "fiddle",
    "finch",
    "fjord",
    "flame",
    "fleece",
    "flora",
    "flute",
    "forest",
    "forge",
    "fossil",
    "fountain",
    "fox",
    "gale",
    "garden",
    "garnet",
    "gazelle",
    "gecko",
    "geyser",
    "glacier",
    "glade",
    "globe",
    "gopher",
    "grove",
    "gull",
    "hammer",
    "harrier",
    "haven",
    "hawk",
    "heather",
    "helmet",
    "heron",
    "hill",
    "horizon",
    "hornet",
    "husky",
    "ibex",
    "igloo",
    "impala",
    "indigo",
    "inlet",
    "island",
    "jackal",
    "jaguar",
    "jasper",
    "jay",
    "juniper",
    "kayak",
    "kestrel",
    "kettle",
    "kinglet",
    "kite",
    "koala",
    "lagoon",
    "lantern",
    "larch",
    "lark",
    "laurel",
    "lemur",
    "leopard",
    "lichen",
    "lighthouse",
    "lilac",
    "linden",
    "lynx",
];

fn extract_13bit_word_pair(digest_bytes: &[u8], index: usize) -> String {
    let bit_offset = index * 13;
    let mut val: u16 = 0;
    for b in 0..13 {
        let pos = bit_offset + b;
        let byte = digest_bytes[pos / 8];
        let bit = (byte >> (7 - (pos % 8))) & 1;
        val = (val << 1) | u16::from(bit);
    }
    let prefix_idx = usize::from((val >> 7) & 0x3F);
    let noun_idx = usize::from(val & 0x7F);
    format!("{}-{}", PREFIXES[prefix_idx], NOUNS[noun_idx])
}

/// Compute a SHA-256 SAS commitment for new device `N` (`key.request`), binding `SUITE_ID`.
pub fn sas_commitment(
    origin: &str,
    device_n_id: &str,
    dsk_n_pub: &[u8; 32],
    dek_n_pub: &[u8; 32],
    nonce_n: &[u8; 32],
) -> QbResult<[u8; 32]> {
    if origin.is_empty() || device_n_id.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "SAS commitment requires non-empty origin and device_n_id",
        ));
    }
    let mut buf = Vec::with_capacity(176);
    append_lp(&mut buf, b"qrybase/v1/sas_commit")?;
    append_lp(&mut buf, SUITE_ID.as_bytes())?;
    append_lp(&mut buf, origin.as_bytes())?;
    append_lp(&mut buf, device_n_id.as_bytes())?;
    buf.extend_from_slice(dsk_n_pub);
    buf.extend_from_slice(dek_n_pub);
    buf.extend_from_slice(nonce_n);

    let d = digest(&SHA256, &buf);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    Ok(out)
}

/// Derive 5 human-comparable SAS word-pairs (**65 bits of entropy**) binding both devices'
/// revealed nonces, signing keys, AND `device_n_id` + `dek_n_pub` (preventing DEK substitution).
#[allow(clippy::too_many_arguments)]
pub fn sas_five_words(
    origin: &str,
    device_n_id: &str,
    dsk_a_pub: &[u8; 32],
    dsk_n_pub: &[u8; 32],
    dek_n_pub: &[u8; 32],
    nonce_a: &[u8; 32],
    nonce_n: &[u8; 32],
) -> QbResult<[String; 5]> {
    if origin.is_empty() || device_n_id.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "SAS words require non-empty origin and device_n_id",
        ));
    }
    let mut buf = Vec::with_capacity(256);
    append_lp(&mut buf, b"qrybase/v1/sas_words")?;
    append_lp(&mut buf, SUITE_ID.as_bytes())?;
    append_lp(&mut buf, origin.as_bytes())?;
    append_lp(&mut buf, device_n_id.as_bytes())?;
    buf.extend_from_slice(dsk_a_pub);
    buf.extend_from_slice(dsk_n_pub);
    buf.extend_from_slice(dek_n_pub);
    buf.extend_from_slice(nonce_a);
    buf.extend_from_slice(nonce_n);

    let d = digest(&SHA256, &buf);
    let b = d.as_ref();
    Ok([
        extract_13bit_word_pair(b, 0),
        extract_13bit_word_pair(b, 1),
        extract_13bit_word_pair(b, 2),
        extract_13bit_word_pair(b, 3),
        extract_13bit_word_pair(b, 4),
    ])
}

/// Derive a 6-word-pair teammate identity fingerprint (**78 bits of entropy**)
/// from `(SUITE_ID, origin, account_id, ik_pub)`.
pub fn teammate_fingerprint_six_words(
    origin: &str,
    account_id: &str,
    ik_pub: &[u8; 32],
) -> QbResult<[String; 6]> {
    if origin.is_empty() || account_id.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "teammate fingerprint requires non-empty origin and account_id",
        ));
    }
    let mut buf = Vec::with_capacity(144);
    append_lp(&mut buf, b"qrybase/v1/teammate_fp")?;
    append_lp(&mut buf, SUITE_ID.as_bytes())?;
    append_lp(&mut buf, origin.as_bytes())?;
    append_lp(&mut buf, account_id.as_bytes())?;
    buf.extend_from_slice(ik_pub);

    let d = digest(&SHA256, &buf);
    let b = d.as_ref();
    Ok([
        extract_13bit_word_pair(b, 0),
        extract_13bit_word_pair(b, 1),
        extract_13bit_word_pair(b, 2),
        extract_13bit_word_pair(b, 3),
        extract_13bit_word_pair(b, 4),
        extract_13bit_word_pair(b, 5),
    ])
}

/// Format an origin-bound scannable `QBF1:` teammate verification QR payload
/// (`QBF1:<origin_b64url>:<account_id_b64url>:<ik_pub_b64url>`).
pub fn format_qbf1_qr(origin: &str, account_id: &str, ik_pub: &[u8; 32]) -> QbResult<String> {
    if origin.trim().is_empty() || account_id.trim().is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "QBF1 origin and account_id must not be empty",
        ));
    }
    Ok(format!(
        "QBF1:{}:{}:{}",
        URL_SAFE_NO_PAD.encode(origin.as_bytes()),
        URL_SAFE_NO_PAD.encode(account_id.as_bytes()),
        URL_SAFE_NO_PAD.encode(ik_pub)
    ))
}

/// Parse an origin-bound `QBF1:` teammate verification QR payload, returning `(origin, account_id, ik_pub)`.
pub fn parse_qbf1_qr(raw: &str) -> QbResult<(String, String, [u8; 32])> {
    let rest = raw
        .strip_prefix("QBF1:")
        .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "QR must start with QBF1:"))?;
    let mut parts = rest.split(':');
    let origin_b64 = parts
        .next()
        .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "malformed QBF1 QR payload"))?;
    let acct_b64 = parts
        .next()
        .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "malformed QBF1 QR payload"))?;
    let key_b64 = parts
        .next()
        .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "malformed QBF1 QR payload"))?;
    if parts.next().is_some() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "malformed QBF1 QR payload",
        ));
    }

    let origin_bytes = URL_SAFE_NO_PAD
        .decode(origin_b64)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "invalid QBF1 origin encoding"))?;
    let origin = String::from_utf8(origin_bytes)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "invalid QBF1 origin UTF-8"))?;
    let acct_bytes = URL_SAFE_NO_PAD
        .decode(acct_b64)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "invalid QBF1 account encoding"))?;
    let account_id = String::from_utf8(acct_bytes)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "invalid QBF1 account UTF-8"))?;
    if origin.trim().is_empty() || account_id.trim().is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "QBF1 origin and account_id must not be empty",
        ));
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(key_b64)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "invalid QBF1 public key"))?;
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "QBF1 key must be 32 bytes"))?;
    Ok((origin, account_id, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sas_commit_words_and_qbf1_roundtrip() {
        let c1 = sas_commitment(
            "https://api.qrybase.dev",
            "dev-n",
            &[1u8; 32],
            &[2u8; 32],
            &[3u8; 32],
        )
        .unwrap();
        let c2 = sas_commitment(
            "https://api.qrybase.dev",
            "dev-n",
            &[1u8; 32],
            &[2u8; 32],
            &[3u8; 32],
        )
        .unwrap();
        assert_eq!(c1, c2);

        let words = sas_five_words(
            "https://api.qrybase.dev",
            "dev-n",
            &[10u8; 32],
            &[1u8; 32],
            &[2u8; 32],
            &[20u8; 32],
            &[3u8; 32],
        )
        .unwrap();
        assert_eq!(words.len(), 5);

        // Altering dek_n_pub MUST change the SAS words (prevents DEK substitution attack!).
        let words_alt_dek = sas_five_words(
            "https://api.qrybase.dev",
            "dev-n",
            &[10u8; 32],
            &[1u8; 32],
            &[99u8; 32],
            &[20u8; 32],
            &[3u8; 32],
        )
        .unwrap();
        assert_ne!(words, words_alt_dek);

        let qr = format_qbf1_qr("https://api.qrybase.dev", "org:acct:42", &[9u8; 32]).unwrap();
        let (orig, acct, pub_key) = parse_qbf1_qr(&qr).unwrap();
        assert_eq!(orig, "https://api.qrybase.dev");
        assert_eq!(acct, "org:acct:42");
        assert_eq!(pub_key, [9u8; 32]);
    }

    #[test]
    fn sas_dictionary_yields_8192_unique_pairs_for_65bit_sas_and_78bit_fp() {
        let p_set: std::collections::HashSet<&str> = PREFIXES.iter().copied().collect();
        let n_set: std::collections::HashSet<&str> = NOUNS.iter().copied().collect();
        assert_eq!(p_set.len(), 64);
        assert_eq!(n_set.len(), 128);
        assert!(p_set.is_disjoint(&n_set));
    }
}
