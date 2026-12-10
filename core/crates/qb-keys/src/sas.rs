//! SAS Commit-then-Reveal device approval and Teammate Verification fingerprints (`QBF1:` QR).

use crate::append_lp;
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{ErrorCode, QbError, QbResult};

/// Clean-room 256-word high-distinctness phonetic wordlist for SAS phrases and fingerprints.
const WORDLIST: [&str; 256] = [
    "acorn",
    "alder",
    "amber",
    "anchor",
    "anvil",
    "apex",
    "apricot",
    "arbor",
    "arrow",
    "aspen",
    "atlas",
    "aurora",
    "autumn",
    "badge",
    "bamboo",
    "banyan",
    "barley",
    "basalt",
    "beacon",
    "belfry",
    "birch",
    "bison",
    "blaze",
    "bloom",
    "boulder",
    "bramble",
    "breeze",
    "bridge",
    "bronze",
    "brook",
    "cactus",
    "cairn",
    "canopy",
    "canyon",
    "caribou",
    "cascade",
    "cedar",
    "chalice",
    "chisel",
    "cinder",
    "citadel",
    "clover",
    "cobalt",
    "comet",
    "compass",
    "condor",
    "copper",
    "coral",
    "crane",
    "crest",
    "cricket",
    "crimson",
    "crown",
    "crystal",
    "cypress",
    "dagger",
    "dahlia",
    "delta",
    "desert",
    "dolphin",
    "dragon",
    "drift",
    "dune",
    "eagle",
    "echo",
    "eclipse",
    "elder",
    "elm",
    "ember",
    "emerald",
    "falcon",
    "fennel",
    "fern",
    "fjord",
    "flint",
    "forest",
    "forge",
    "fossil",
    "fountain",
    "foxglove",
    "frost",
    "galaxy",
    "garnet",
    "geyser",
    "glacier",
    "granite",
    "griffin",
    "grove",
    "harbor",
    "harvest",
    "hawk",
    "hazel",
    "hearth",
    "heather",
    "helium",
    "heron",
    "hickory",
    "horizon",
    "ibex",
    "icicle",
    "indigo",
    "iris",
    "island",
    "ivory",
    "jackal",
    "jade",
    "jaguar",
    "jasper",
    "juniper",
    "kestrel",
    "keystone",
    "kingdom",
    "lagoon",
    "lantern",
    "larch",
    "laurel",
    "lavender",
    "ledger",
    "leopard",
    "lichen",
    "linden",
    "lotus",
    "lynx",
    "magnet",
    "magpie",
    "maple",
    "marble",
    "marigold",
    "marrow",
    "meadow",
    "mercury",
    "mesa",
    "meteor",
    "mica",
    "millet",
    "mirage",
    "monarch",
    "monolith",
    "moon",
    "moss",
    "mulberry",
    "nebula",
    "nectar",
    "nettle",
    "nickel",
    "nimbus",
    "north",
    "nutmeg",
    "oak",
    "oasis",
    "obsidian",
    "ochre",
    "olive",
    "onyx",
    "opal",
    "orbit",
    "orchid",
    "oriole",
    "osprey",
    "otter",
    "owl",
    "palm",
    "panther",
    "papyrus",
    "pebble",
    "pelican",
    "peony",
    "pepper",
    "perch",
    "petrel",
    "pewter",
    "phoenix",
    "pillar",
    "pine",
    "plover",
    "plum",
    "polar",
    "poplar",
    "prairie",
    "prism",
    "puffin",
    "pulse",
    "puma",
    "quartz",
    "quasar",
    "quiver",
    "rabbit",
    "radish",
    "raven",
    "redwood",
    "reef",
    "ridge",
    "river",
    "robin",
    "rowan",
    "ruby",
    "saffron",
    "sage",
    "salmon",
    "sandal",
    "sapphire",
    "saturn",
    "scarlet",
    "sequoia",
    "shadow",
    "shale",
    "shield",
    "shimmer",
    "sierra",
    "silver",
    "slate",
    "solstice",
    "sorrel",
    "sparrow",
    "spruce",
    "starling",
    "steel",
    "stone",
    "storm",
    "summit",
    "sundial",
    "swift",
    "sycamore",
    "tamarack",
    "tangerine",
    "tempest",
    "thistle",
    "thrush",
    "thunder",
    "tiger",
    "timber",
    "topaz",
    "torch",
    "trident",
    "tundra",
    "tulip",
    "turquoise",
    "umber",
    "valley",
    "velvet",
    "verbena",
    "vertex",
    "violet",
    "walnut",
    "willow",
    "wren",
    "zephyr",
    "zircon",
    "agate",
    "brisk",
    "citrine",
    "dusk",
    "fable",
    "gale",
    "lumen",
    "zenith",
];

/// Compute a SHA-256 SAS commitment for new device `N` (`key.request`).
pub fn sas_commitment(
    origin: &str,
    device_n_id: &str,
    dsk_n_pub: &[u8; 32],
    dek_n_pub: &[u8; 32],
    nonce_n: &[u8; 32],
) -> QbResult<[u8; 32]> {
    let mut buf = Vec::with_capacity(160);
    append_lp(&mut buf, b"qrybase/v1/sas_commit")?;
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

/// Derive 5 human-comparable SAS words from both devices' revealed nonces and public keys.
pub fn sas_five_words(
    origin: &str,
    dsk_a_pub: &[u8; 32],
    dsk_n_pub: &[u8; 32],
    nonce_a: &[u8; 32],
    nonce_n: &[u8; 32],
) -> QbResult<[&'static str; 5]> {
    let mut buf = Vec::with_capacity(192);
    append_lp(&mut buf, b"qrybase/v1/sas_words")?;
    append_lp(&mut buf, origin.as_bytes())?;
    buf.extend_from_slice(dsk_a_pub);
    buf.extend_from_slice(dsk_n_pub);
    buf.extend_from_slice(nonce_a);
    buf.extend_from_slice(nonce_n);

    let d = digest(&SHA256, &buf);
    let b = d.as_ref();
    Ok([
        WORDLIST[usize::from(b[0])],
        WORDLIST[usize::from(b[1])],
        WORDLIST[usize::from(b[2])],
        WORDLIST[usize::from(b[3])],
        WORDLIST[usize::from(b[4])],
    ])
}

/// Derive a 6-word teammate identity fingerprint from `(origin, account_id, ik_pub)`.
pub fn teammate_fingerprint_six_words(
    origin: &str,
    account_id: &str,
    ik_pub: &[u8; 32],
) -> QbResult<[&'static str; 6]> {
    let mut buf = Vec::with_capacity(128);
    append_lp(&mut buf, b"qrybase/v1/teammate_fp")?;
    append_lp(&mut buf, origin.as_bytes())?;
    append_lp(&mut buf, account_id.as_bytes())?;
    buf.extend_from_slice(ik_pub);

    let d = digest(&SHA256, &buf);
    let b = d.as_ref();
    Ok([
        WORDLIST[usize::from(b[0])],
        WORDLIST[usize::from(b[1])],
        WORDLIST[usize::from(b[2])],
        WORDLIST[usize::from(b[3])],
        WORDLIST[usize::from(b[4])],
        WORDLIST[usize::from(b[5])],
    ])
}

/// Format a scannable `QBF1:` teammate verification QR payload.
#[must_use]
pub fn format_qbf1_qr(account_id: &str, ik_pub: &[u8; 32]) -> String {
    format!("QBF1:{account_id}:{}", URL_SAFE_NO_PAD.encode(ik_pub))
}

/// Parse a `QBF1:` teammate verification QR payload.
pub fn parse_qbf1_qr(raw: &str) -> QbResult<(String, [u8; 32])> {
    let rest = raw
        .strip_prefix("QBF1:")
        .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "QR must start with QBF1:"))?;
    let (account_id, key_b64) = rest
        .split_once(':')
        .ok_or_else(|| QbError::new(ErrorCode::InvalidArgument, "malformed QBF1 QR payload"))?;
    if account_id.trim().is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "QBF1 account_id must not be empty",
        ));
    }
    let bytes = URL_SAFE_NO_PAD
        .decode(key_b64)
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "invalid QBF1 public key"))?;
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|_| QbError::new(ErrorCode::InvalidArgument, "QBF1 key must be 32 bytes"))?;
    Ok((account_id.to_owned(), key))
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
            &[10u8; 32],
            &[1u8; 32],
            &[20u8; 32],
            &[3u8; 32],
        )
        .unwrap();
        assert_eq!(words.len(), 5);

        let qr = format_qbf1_qr("acct-42", &[9u8; 32]);
        let (acct, pub_key) = parse_qbf1_qr(&qr).unwrap();
        assert_eq!(acct, "acct-42");
        assert_eq!(pub_key, [9u8; 32]);
    }

    #[test]
    fn sas_wordlist_has_256_unique_entries() {
        let unique: std::collections::HashSet<&str> = WORDLIST.iter().copied().collect();
        assert_eq!(unique.len(), 256);
    }
}
