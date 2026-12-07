//! Byte layout of a Tamtry launch authorization.
//!
//! `canonical_message` is the only encoder of the preimage. The ed25519
//! precompile signs [`authorization_hash`] of those bytes: 32 bytes, domain
//! separated. The Solana program rebuilds the preimage from the instruction
//! arguments and accounts, hashes it the same way, and requires the precompile
//! instruction to carry that hash. The program passes one cluster chain id:
//! `solana-mainnet`, `solana-devnet`, or `solana-localnet`.

#![forbid(unsafe_code)]

/// ASCII domain that opens every authorization message.
pub const DOMAIN: &[u8] = b"Tamtry Launchpad";

/// Bumped only when the canonical preimage layout changes.
pub const MESSAGE_VERSION: u8 = 2;

/// Domain separator prepended to the preimage before SHA-256.
///
/// The signed payload is `SHA-256(prefix || 0x00 || canonical_message)`.
/// A signature over the raw preimage does not authorize a launch.
pub const AUTHORIZATION_HASH_PREFIX: &[u8] = b"Tamtry Launchpad authorization-hash v2";

/// Byte between the hash prefix and the canonical preimage.
pub const AUTHORIZATION_HASH_SEPARATOR: u8 = 0;

/// ed25519 precompile data for one signature over a 32-byte hash.
///
/// Layout, fixed: count `1`, padding `0`, one 14-byte offset record, then the
/// 64-byte signature, the 32-byte public key, and the 32-byte hash.
/// Every instruction index is `u16::MAX`, which means this instruction.
pub const ED25519_HASH_DATA_LEN: usize = 144;
pub const ED25519_SIGNATURE_OFFSET: u16 = 16;
pub const ED25519_PUBKEY_OFFSET: u16 = 80;
pub const ED25519_MESSAGE_OFFSET: u16 = 112;
pub const ED25519_HASH_LEN: u16 = 32;

/// Solana chain ids. A signature for one cluster does not authorize another.
/// Each cluster's program is built with exactly one of these, and each cluster
/// must use its own operator key.
pub const SOLANA_MAINNET_CHAIN_ID: &str = "solana-mainnet";
pub const SOLANA_DEVNET_CHAIN_ID: &str = "solana-devnet";
pub const SOLANA_LOCALNET_CHAIN_ID: &str = "solana-localnet";

pub fn is_solana_chain_id(chain_id: &str) -> bool {
    matches!(
        chain_id,
        SOLANA_MAINNET_CHAIN_ID | SOLANA_DEVNET_CHAIN_ID | SOLANA_LOCALNET_CHAIN_ID
    )
}

/// Longest operator authorization the chain will accept, in seconds.
/// The server issues a 10-minute signature. The extra 5 minutes is clock skew.
pub const MAX_AUTH_TTL_SECS: i64 = 900;

pub const MAX_URI_LEN: usize = 200;

/// `https://` or `ipfs://`, with a non-empty remainder.
///
/// Userinfo (`@`), whitespace, and `"`, `<`, `>`, `\`, `` ` `` are rejected.
/// Those characters can hide a different host or break out of a URI.
pub fn metadata_uri_allowed(uri: &str) -> bool {
    let rest = if let Some(rest) = uri.strip_prefix("https://") {
        rest
    } else if let Some(rest) = uri.strip_prefix("ipfs://") {
        rest
    } else {
        return false;
    };
    !rest.is_empty()
        && uri.len() <= MAX_URI_LEN
        && uri.bytes().all(|b| {
            (0x21..=0x7e).contains(&b) && !matches!(b, b'@' | b'"' | b'<' | b'>' | b'\\' | b'`')
        })
}

pub fn uri_hash(uri: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(uri.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Robinhood login chain id, ASCII decimal digits. Other EVM chains use
/// `eip155:<id>` in the login message. Do not accept both spellings for one chain.
///
/// The Solana program never emits this. A canonical preimage can carry it,
/// but `TamtryFactory` does not verify that preimage. An EVM authorization is
/// the EIP-712 digest from the `eip712` feature. That digest uses
/// `Eip712Launch.chain_id` and that chain's factory. `EIP712_CHAIN_ID` is only
/// the Robinhood constant for existing vectors. There is no default of 4663.
pub const ROBINHOOD_CHAIN_ID: &str = "4663";

#[cfg(feature = "eip712")]
mod eip712;
#[cfg(feature = "eip712")]
pub use eip712::{
    eip712_digest, eip712_parts, parse_uint256_decimal, uint256_decimal, uint256_from_u64,
    uint256_is_zero, Eip712Launch, Eip712Parts, EIP712_CHAIN_ID, EIP712_NAME, EIP712_VERSION,
    LAUNCH_TYPEHASH_HEX, LAUNCH_TYPE_STRING,
};

/// Minimum gap between successful launches of one normalized name and ticker.
pub const COOLDOWN_SECS: i64 = 3600;

/// Operator signatures and the matching name reservation last this long.
pub const SIGNATURE_TTL_SECS: i64 = 600;

/// Build the authorization message.
///
/// Layout, in order:
/// domain, a `0` byte, version, chain-id length as `u16` le, chain id,
/// program (32), creator (32), coin (32), pair asset (32),
/// name length as `u16` le, name, ticker length as `u16` le, ticker,
/// SHA-256 of the metadata URI (32), supply `u64` le, deposit `u64` le,
/// expiry `i64` le, nonce (32).
///
/// Lengths use the same `as u16` cast the original program used. Callers must
/// pass short chain ids, names, and tickers (the server rejects anything that
/// would not fit).
#[allow(clippy::too_many_arguments)]
pub fn canonical_message(
    chain_id: &str,
    program_id: &[u8; 32],
    creator: &[u8; 32],
    coin: &[u8; 32],
    pair_asset: &[u8; 32],
    name: &str,
    ticker: &str,
    uri: &str,
    supply_whole: u64,
    pair_deposit: u64,
    expiry: i64,
    nonce: &[u8; 32],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(128 + name.len() + ticker.len());
    out.extend_from_slice(DOMAIN);
    out.push(0);
    out.push(MESSAGE_VERSION);
    let chain = chain_id.as_bytes();
    out.extend_from_slice(&(chain.len() as u16).to_le_bytes());
    out.extend_from_slice(chain);
    out.extend_from_slice(program_id);
    out.extend_from_slice(creator);
    out.extend_from_slice(coin);
    out.extend_from_slice(pair_asset);
    out.extend_from_slice(&(name.len() as u16).to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(&(ticker.len() as u16).to_le_bytes());
    out.extend_from_slice(ticker.as_bytes());
    out.extend_from_slice(&uri_hash(uri));
    out.extend_from_slice(&supply_whole.to_le_bytes());
    out.extend_from_slice(&pair_deposit.to_le_bytes());
    out.extend_from_slice(&expiry.to_le_bytes());
    out.extend_from_slice(nonce);
    out
}

/// 32-byte payload the operator signs and the ed25519 precompile verifies.
pub fn authorization_hash(canonical: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(AUTHORIZATION_HASH_PREFIX);
    hasher.update([AUTHORIZATION_HASH_SEPARATOR]);
    hasher.update(canonical);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Why a single ed25519 instruction does not authorize this hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ed25519HashFault {
    /// Count, padding, length, or offsets are not the fixed layout.
    Layout,
    /// The public key is not the expected operator.
    Signer,
    /// The 32-byte message is not the expected hash.
    Hash,
}

/// Pack the one layout [`ed25519_hash_instruction`] accepts.
pub fn pack_ed25519_hash(pubkey: &[u8; 32], signature: &[u8; 64], hash: &[u8; 32]) -> Vec<u8> {
    let mut data = vec![0u8; ED25519_HASH_DATA_LEN];
    data[0] = 1;
    write_u16(&mut data, 2, ED25519_SIGNATURE_OFFSET);
    write_u16(&mut data, 4, u16::MAX);
    write_u16(&mut data, 6, ED25519_PUBKEY_OFFSET);
    write_u16(&mut data, 8, u16::MAX);
    write_u16(&mut data, 10, ED25519_MESSAGE_OFFSET);
    write_u16(&mut data, 12, ED25519_HASH_LEN);
    write_u16(&mut data, 14, u16::MAX);
    data[16..80].copy_from_slice(signature);
    data[80..112].copy_from_slice(pubkey);
    data[112..144].copy_from_slice(hash);
    data
}

/// Accept only the fixed one-signature layout over `hash` by `operator`.
///
/// Offsets must name this instruction (`u16::MAX`) and the canonical regions.
/// A second signature, a shorter message, or an offset into another
/// instruction is `Layout`. The signature bytes themselves are not checked
/// here; the ed25519 precompile does that before `create_coin` runs.
pub fn ed25519_hash_instruction(
    data: &[u8],
    operator: &[u8; 32],
    hash: &[u8; 32],
) -> Result<(), Ed25519HashFault> {
    if data.len() != ED25519_HASH_DATA_LEN || data[0] != 1 || data[1] != 0 {
        return Err(Ed25519HashFault::Layout);
    }
    let sig_off = read_u16(data, 2);
    let sig_ix = read_u16(data, 4);
    let pk_off = read_u16(data, 6);
    let pk_ix = read_u16(data, 8);
    let msg_off = read_u16(data, 10);
    let msg_len = read_u16(data, 12);
    let msg_ix = read_u16(data, 14);
    if sig_off != ED25519_SIGNATURE_OFFSET
        || pk_off != ED25519_PUBKEY_OFFSET
        || msg_off != ED25519_MESSAGE_OFFSET
        || msg_len != ED25519_HASH_LEN
        || sig_ix != u16::MAX
        || pk_ix != u16::MAX
        || msg_ix != u16::MAX
    {
        return Err(Ed25519HashFault::Layout);
    }
    if !eq32(&data[80..112], operator) {
        return Err(Ed25519HashFault::Signer);
    }
    if !eq32(&data[112..144], hash) {
        return Err(Ed25519HashFault::Hash);
    }
    Ok(())
}

fn write_u16(data: &mut [u8], at: usize, value: u16) {
    data[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn read_u16(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn eq32(left: &[u8], right: &[u8]) -> bool {
    if left.len() != 32 || right.len() != 32 {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= left[i] ^ right[i];
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solana_layout_matches_the_field_order() {
        let program = [7u8; 32];
        let creator = [1u8; 32];
        let coin = [2u8; 32];
        let pair = [3u8; 32];
        let nonce = [9u8; 32];
        let msg = canonical_message(
            SOLANA_LOCALNET_CHAIN_ID,
            &program,
            &creator,
            &coin,
            &pair,
            "doge",
            "DOGE",
            "https://launch.example.invalid/m",
            1_000_000,
            50,
            99,
            &nonce,
        );
        assert_eq!(&msg[..16], b"Tamtry Launchpad");
        assert_eq!(msg[16], 0);
        assert_eq!(msg[17], MESSAGE_VERSION);
        assert_eq!(&msg[18..20], &15u16.to_le_bytes());
        assert_eq!(&msg[20..35], b"solana-localnet");
        let mut at = 35;
        assert_eq!(&msg[at..at + 32], &program);
        at += 32;
        assert_eq!(&msg[at..at + 32], &creator);
        at += 32;
        assert_eq!(&msg[at..at + 32], &coin);
        at += 32;
        assert_eq!(&msg[at..at + 32], &pair);
        at += 32;
        assert_eq!(&msg[at..at + 2], &4u16.to_le_bytes());
        at += 2;
        assert_eq!(&msg[at..at + 4], b"doge");
        at += 4;
        assert_eq!(&msg[at..at + 2], &4u16.to_le_bytes());
        at += 2;
        assert_eq!(&msg[at..at + 4], b"DOGE");
        at += 4;
        let hashed = uri_hash("https://launch.example.invalid/m");
        assert_eq!(&msg[at..at + 32], &hashed);
        at += 32;
        assert_eq!(&msg[at..at + 8], &1_000_000u64.to_le_bytes());
        at += 8;
        assert_eq!(&msg[at..at + 8], &50u64.to_le_bytes());
        at += 8;
        assert_eq!(&msg[at..at + 8], &99i64.to_le_bytes());
        at += 8;
        assert_eq!(&msg[at..at + 32], &nonce);
        at += 32;
        assert_eq!(at, msg.len());
    }

    #[test]
    fn robinhood_chain_id_changes_the_bytes() {
        let zeros = [0u8; 32];
        let sol = canonical_message(
            SOLANA_LOCALNET_CHAIN_ID,
            &zeros,
            &zeros,
            &zeros,
            &zeros,
            "a",
            "A",
            "ipfs://cid",
            1,
            1,
            1,
            &zeros,
        );
        let rh = canonical_message(
            ROBINHOOD_CHAIN_ID,
            &zeros,
            &zeros,
            &zeros,
            &zeros,
            "a",
            "A",
            "ipfs://cid",
            1,
            1,
            1,
            &zeros,
        );
        assert_ne!(sol, rh);
        assert!(rh.windows(4).any(|w| w == b"4663"));
        assert!(!sol.windows(4).any(|w| w == b"4663"));
        let mainnet = canonical_message(
            SOLANA_MAINNET_CHAIN_ID,
            &zeros,
            &zeros,
            &zeros,
            &zeros,
            "a",
            "A",
            "ipfs://cid",
            1,
            1,
            1,
            &zeros,
        );
        let devnet = canonical_message(
            SOLANA_DEVNET_CHAIN_ID,
            &zeros,
            &zeros,
            &zeros,
            &zeros,
            "a",
            "A",
            "ipfs://cid",
            1,
            1,
            1,
            &zeros,
        );
        assert_ne!(sol, mainnet);
        assert_ne!(sol, devnet);
        assert_ne!(mainnet, devnet);
    }

    #[test]
    fn metadata_uri_schemes() {
        assert!(metadata_uri_allowed("https://launch.example.invalid/m"));
        assert!(metadata_uri_allowed("ipfs://cid"));
        assert!(!metadata_uri_allowed("http://launch.example.invalid/m"));
        assert!(!metadata_uri_allowed("https://"));
        assert!(!metadata_uri_allowed("ipfs://"));
        assert!(!metadata_uri_allowed(
            "https://user@launch.example.invalid/m"
        ));
        assert!(!metadata_uri_allowed("https://launch.example.invalid/a b"));
        assert!(!metadata_uri_allowed("https://launch.example.invalid/a<b"));
        assert!(!metadata_uri_allowed("https://launch.example.invalid/a>b"));
        assert!(!metadata_uri_allowed("https://launch.example.invalid/a`b"));
        assert!(!metadata_uri_allowed("https://launch.example.invalid/a\"b"));
        assert!(!metadata_uri_allowed("https://launch.example.invalid/a\\b"));
        assert!(!is_solana_chain_id("solana"));
        assert!(is_solana_chain_id(SOLANA_MAINNET_CHAIN_ID));
    }

    #[test]
    fn shared_vectors_match_the_hash_and_the_ed25519_layout() {
        let doc: serde_json::Value = serde_json::from_str(include_str!("../vectors.json")).unwrap();
        assert_eq!(
            doc["hash_prefix_ascii"].as_str().unwrap().as_bytes(),
            AUTHORIZATION_HASH_PREFIX
        );
        assert_eq!(doc["hash_separator"].as_u64(), Some(0));
        let cases = doc["cases"].as_array().unwrap();
        assert!(cases.len() >= 3);
        let mut payloads = Vec::new();
        for case in cases {
            let canonical = hex_bytes(case["canonical_hex"].as_str().unwrap());
            let built = canonical_message(
                case["chain_id"].as_str().unwrap(),
                &arr32(&hex_bytes(case["program_hex"].as_str().unwrap())),
                &arr32(&hex_bytes(case["creator_hex"].as_str().unwrap())),
                &arr32(&hex_bytes(case["coin_hex"].as_str().unwrap())),
                &arr32(&hex_bytes(case["pair_hex"].as_str().unwrap())),
                case["stored_name"].as_str().unwrap(),
                case["ticker"].as_str().unwrap(),
                case["metadata_uri"].as_str().unwrap(),
                case["supply"].as_u64().unwrap(),
                case["deposit"].as_u64().unwrap(),
                case["expiry"].as_i64().unwrap(),
                &arr32(&hex_bytes(case["nonce_hex"].as_str().unwrap())),
            );
            assert_eq!(built, canonical);
            let hash = authorization_hash(&built);
            assert_eq!(hex_encode(&hash), case["payload_hex"].as_str().unwrap());
            assert_ne!(&hash[..], &built[..32]);
            payloads.push(hash);
        }
        assert_ne!(payloads[0], payloads[1]);
        assert_ne!(payloads[0], payloads[2]);

        let ed = &doc["ed25519"];
        let operator = arr32(&hex_bytes(ed["operator_hex"].as_str().unwrap()));
        let signature = arr64(&hex_bytes(ed["signature_hex"].as_str().unwrap()));
        let payload = arr32(&hex_bytes(ed["payload_hex"].as_str().unwrap()));
        let packed = pack_ed25519_hash(&operator, &signature, &payload);
        assert_eq!(hex_encode(&packed), ed["instruction_hex"].as_str().unwrap());
        assert_eq!(packed.len(), ED25519_HASH_DATA_LEN);
        assert!(ed25519_hash_instruction(&packed, &operator, &payload).is_ok());

        let uris = &doc["metadata_uris"];
        for uri in uris["allowed"].as_array().unwrap() {
            assert!(metadata_uri_allowed(uri.as_str().unwrap()));
        }
        for uri in uris["rejected"].as_array().unwrap() {
            assert!(!metadata_uri_allowed(uri.as_str().unwrap()));
        }
    }

    #[test]
    fn hash_changes_when_any_bound_field_changes() {
        let program = [7u8; 32];
        let creator = [1u8; 32];
        let coin = [2u8; 32];
        let pair = [3u8; 32];
        let nonce = [9u8; 32];
        let base = canonical_message(
            SOLANA_LOCALNET_CHAIN_ID,
            &program,
            &creator,
            &coin,
            &pair,
            "doge",
            "DOGE",
            "https://launch.example.invalid/m",
            1_000_000,
            50,
            99,
            &nonce,
        );
        let hash = authorization_hash(&base);
        let mut other_creator = creator;
        other_creator[0] ^= 1;
        let variants = [
            canonical_message(
                ROBINHOOD_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &[8u8; 32],
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &other_creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &[4u8; 32],
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &[5u8; 32],
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge2",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE2",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_001,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                51,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                100,
                &nonce,
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &[6u8; 32],
            ),
            canonical_message(
                SOLANA_LOCALNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "ipfs://other",
                1_000_000,
                50,
                99,
                &nonce,
            ),
            canonical_message(
                SOLANA_MAINNET_CHAIN_ID,
                &program,
                &creator,
                &coin,
                &pair,
                "doge",
                "DOGE",
                "https://launch.example.invalid/m",
                1_000_000,
                50,
                99,
                &nonce,
            ),
        ];
        for variant in variants {
            assert_ne!(authorization_hash(&variant), hash);
        }
        let raw = {
            use sha2::{Digest, Sha256};
            let digest = Sha256::digest(&base);
            let mut out = [0u8; 32];
            out.copy_from_slice(&digest);
            out
        };
        assert_ne!(raw, hash);
    }

    #[test]
    fn ed25519_layout_rejects_offset_tricks_and_extra_signatures() {
        let operator = [4u8; 32];
        let hash = [9u8; 32];
        let signature = [0xab_u8; 64];
        let packed = pack_ed25519_hash(&operator, &signature, &hash);
        assert!(ed25519_hash_instruction(&packed, &operator, &hash).is_ok());
        assert_eq!(
            ed25519_hash_instruction(&packed, &[5u8; 32], &hash),
            Err(Ed25519HashFault::Signer)
        );
        let mut other_hash = hash;
        other_hash[31] ^= 1;
        assert_eq!(
            ed25519_hash_instruction(&packed, &operator, &other_hash),
            Err(Ed25519HashFault::Hash)
        );

        let mut two = packed.clone();
        two[0] = 2;
        assert_eq!(
            ed25519_hash_instruction(&two, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );
        let mut zero = packed.clone();
        zero[0] = 0;
        assert_eq!(
            ed25519_hash_instruction(&zero, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );
        let mut padded = packed.clone();
        padded[1] = 1;
        assert_eq!(
            ed25519_hash_instruction(&padded, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );
        let mut longer = packed.clone();
        longer.push(0);
        assert_eq!(
            ed25519_hash_instruction(&longer, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );

        // Point the message at another instruction. The old checker skipped
        // any record whose index was not u16::MAX; this one rejects it.
        for at in [4usize, 8, 14] {
            let mut redirected = packed.clone();
            redirected[at] = 0;
            redirected[at + 1] = 0;
            assert_eq!(
                ed25519_hash_instruction(&redirected, &operator, &hash),
                Err(Ed25519HashFault::Layout),
                "offset {at}"
            );
        }

        // Overlap the message with the public key, and with the header.
        let mut overlap = packed.clone();
        overlap[10] = 80;
        overlap[11] = 0;
        assert_eq!(
            ed25519_hash_instruction(&overlap, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );
        let mut header = packed.clone();
        header[10] = 0;
        header[11] = 0;
        header[12] = 32;
        header[13] = 0;
        assert_eq!(
            ed25519_hash_instruction(&header, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );
        let mut short = packed.clone();
        short[12] = 31;
        short[13] = 0;
        assert_eq!(
            ed25519_hash_instruction(&short, &operator, &hash),
            Err(Ed25519HashFault::Layout)
        );
    }

    fn hex_bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    fn hex_encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn arr32(bytes: &[u8]) -> [u8; 32] {
        bytes.try_into().unwrap()
    }

    fn arr64(bytes: &[u8]) -> [u8; 64] {
        bytes.try_into().unwrap()
    }
}
