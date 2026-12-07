//! EIP-712 digest for `TamtryFactory.hashLaunch`.
//!
//! This module is the only builder of that digest. It is not the Solana
//! canonical preimage. `uri` is in the type string and is hashed as
//! `keccak256(bytes(uri))`. `salt` is not. The coin address is. Addresses are
//! 20 bytes, ABI-encoded as 32-byte words.
//!
//! The domain chain id is `Eip712Launch::chain_id`. Callers pass the numeric
//! id of the chain they are authorizing. There is no default of 4663.
//! [`EIP712_CHAIN_ID`] is only the Robinhood constant used by old vectors.

use sha3::{Digest, Keccak256};

pub const EIP712_NAME: &str = "Tamtry Launchpad";
pub const EIP712_VERSION: &str = "1";
/// Robinhood Chain. Kept so the original vectors stay addressed. Production
/// digest builders read [`Eip712Launch::chain_id`] instead of this constant.
pub const EIP712_CHAIN_ID: u64 = 4663;

pub const LAUNCH_TYPE_STRING: &str = "Launch(address creator,address coin,address pairAsset,string name,string ticker,string uri,uint256 supply,uint256 pairDeposit,uint256 expiry,bytes32 nonce)";

pub const LAUNCH_TYPEHASH_HEX: &str =
    "70f1574194c2c95e0d2737c6fc3503c28bcf30b2e56cae1d4418455c262dae32";

const DOMAIN_TYPE_STRING: &str =
    "EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)";

/// Known OpenZeppelin domain typehash for name, version, chainId, verifyingContract.
/// Tests compare the computed hash to this string. The lib build does not.
#[allow(dead_code)]
const DOMAIN_TYPEHASH_HEX: &str =
    "8b73c3c69bb8fe3d512ecc4cf759cc79239f7b179b0ffacaa9a75d522b39400f";

/// Fields inside `LAUNCH_TYPEHASH`, plus the domain chain id and factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eip712Launch {
    /// EIP-712 domain `chainId`. Not a field of the Launch type string.
    pub chain_id: u64,
    pub verifying_contract: [u8; 20],
    pub creator: [u8; 20],
    pub coin: [u8; 20],
    pub pair_asset: [u8; 20],
    pub name: String,
    pub ticker: String,
    pub uri: String,
    pub supply: [u8; 32],
    pub pair_deposit: [u8; 32],
    pub expiry: [u8; 32],
    pub nonce: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Eip712Parts {
    pub struct_hash: [u8; 32],
    pub domain_separator: [u8; 32],
    pub digest: [u8; 32],
}

/// Digest `TamtryFactory.hashLaunch` returns for `launch.chain_id`.
pub fn eip712_digest(launch: &Eip712Launch) -> [u8; 32] {
    eip712_parts(launch).digest
}

pub fn eip712_parts(launch: &Eip712Launch) -> Eip712Parts {
    parts_on_chain(launch.chain_id, launch)
}

fn parts_on_chain(chain_id: u64, launch: &Eip712Launch) -> Eip712Parts {
    let struct_hash = struct_hash(launch);
    let domain_separator = domain_separator(chain_id, &launch.verifying_contract);
    let mut packed = [0u8; 66];
    packed[0] = 0x19;
    packed[1] = 0x01;
    packed[2..34].copy_from_slice(&domain_separator);
    packed[34..66].copy_from_slice(&struct_hash);
    Eip712Parts {
        struct_hash,
        domain_separator,
        digest: keccak(&packed),
    }
}

fn struct_hash(launch: &Eip712Launch) -> [u8; 32] {
    // Field order is the Launch type string. `uri` is keccak256(bytes(uri)).
    let mut buf = [0u8; 32 * 11];
    write_word(&mut buf, 0, &keccak(LAUNCH_TYPE_STRING.as_bytes()));
    write_word(&mut buf, 1, &address_word(&launch.creator));
    write_word(&mut buf, 2, &address_word(&launch.coin));
    write_word(&mut buf, 3, &address_word(&launch.pair_asset));
    write_word(&mut buf, 4, &keccak(launch.name.as_bytes()));
    write_word(&mut buf, 5, &keccak(launch.ticker.as_bytes()));
    write_word(&mut buf, 6, &keccak(launch.uri.as_bytes()));
    write_word(&mut buf, 7, &launch.supply);
    write_word(&mut buf, 8, &launch.pair_deposit);
    write_word(&mut buf, 9, &launch.expiry);
    write_word(&mut buf, 10, &launch.nonce);
    keccak(&buf)
}

fn domain_separator(chain_id: u64, verifying: &[u8; 20]) -> [u8; 32] {
    let mut buf = [0u8; 32 * 5];
    write_word(&mut buf, 0, &keccak(DOMAIN_TYPE_STRING.as_bytes()));
    write_word(&mut buf, 1, &keccak(EIP712_NAME.as_bytes()));
    write_word(&mut buf, 2, &keccak(EIP712_VERSION.as_bytes()));
    write_word(&mut buf, 3, &uint256_from_u64(chain_id));
    write_word(&mut buf, 4, &address_word(verifying));
    keccak(&buf)
}

fn address_word(addr: &[u8; 20]) -> [u8; 32] {
    let mut word = [0u8; 32];
    word[12..].copy_from_slice(addr);
    word
}

fn write_word(buf: &mut [u8], index: usize, word: &[u8; 32]) {
    let at = index * 32;
    buf[at..at + 32].copy_from_slice(word);
}

fn keccak(data: &[u8]) -> [u8; 32] {
    let digest = Keccak256::digest(data);
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn uint256_is_zero(value: &[u8; 32]) -> bool {
    value.iter().all(|b| *b == 0)
}

pub fn uint256_from_u64(value: u64) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[24..].copy_from_slice(&value.to_be_bytes());
    out
}

/// Canonical decimal. No leading zeros except the value `0`. Rejects overflow.
pub fn parse_uint256_decimal(raw: &str) -> Option<[u8; 32]> {
    if raw.is_empty() || raw.len() > 78 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    let mut out = [0u8; 32];
    for byte in raw.bytes() {
        if !mul10_add(&mut out, byte - b'0') {
            return None;
        }
    }
    Some(out)
}

pub fn uint256_decimal(value: &[u8; 32]) -> String {
    if uint256_is_zero(value) {
        return "0".to_string();
    }
    let mut digits = Vec::new();
    let mut left = *value;
    while !uint256_is_zero(&left) {
        let (quot, rem) = divmod10(&left);
        digits.push(b'0' + rem);
        left = quot;
    }
    digits.reverse();
    String::from_utf8(digits).unwrap_or_else(|_| "0".to_string())
}

fn mul10_add(value: &mut [u8; 32], digit: u8) -> bool {
    let mut carry = u16::from(digit);
    for byte in value.iter_mut().rev() {
        let cur = u16::from(*byte) * 10 + carry;
        *byte = (cur & 0xff) as u8;
        carry = cur >> 8;
    }
    carry == 0
}

fn divmod10(value: &[u8; 32]) -> ([u8; 32], u8) {
    let mut out = [0u8; 32];
    let mut rem = 0u16;
    for (i, byte) in value.iter().enumerate() {
        let cur = (rem << 8) | u16::from(*byte);
        out[i] = (cur / 10) as u8;
        rem = cur % 10;
    }
    (out, rem as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typehashes_match_the_contract_and_openzeppelin() {
        assert_eq!(hex_encode(&keccak(LAUNCH_TYPE_STRING.as_bytes())), LAUNCH_TYPEHASH_HEX);
        assert_eq!(
            hex_encode(&keccak(DOMAIN_TYPE_STRING.as_bytes())),
            DOMAIN_TYPEHASH_HEX
        );
    }

    #[test]
    fn uint256_decimal_roundtrip_covers_values_past_u64() {
        assert_eq!(uint256_decimal(&uint256_from_u64(0)), "0");
        assert_eq!(uint256_decimal(&uint256_from_u64(10)), "10");
        assert!(parse_uint256_decimal("0").unwrap().iter().all(|b| *b == 0));
        assert!(parse_uint256_decimal("00").is_none());
        assert!(parse_uint256_decimal("01").is_none());
        assert!(parse_uint256_decimal("").is_none());
        assert!(parse_uint256_decimal("0x10").is_none());
        assert!(parse_uint256_decimal("-1").is_none());
        let twenty_ether = "20000000000000000000";
        let parsed = parse_uint256_decimal(twenty_ether).unwrap();
        assert!(parsed[..24].iter().any(|b| *b != 0));
        assert_eq!(uint256_decimal(&parsed), twenty_ether);
        let max = "115792089237316195423570985008687907853269984665640564039457584007913129639935";
        let edge = parse_uint256_decimal(max).unwrap();
        assert_eq!(uint256_decimal(&edge), max);
        assert!(parse_uint256_decimal(&format!("{max}0")).is_none());
        assert!(parse_uint256_decimal(&"9".repeat(78)).is_none());
    }

    #[test]
    fn shared_vector_matches_struct_hash_and_digest() {
        let doc: serde_json::Value =
            serde_json::from_str(include_str!("../eip712-vectors.json")).unwrap();
        assert_eq!(doc["launch_type"].as_str().unwrap(), LAUNCH_TYPE_STRING);
        assert_eq!(doc["launch_typehash"].as_str().unwrap(), LAUNCH_TYPEHASH_HEX);
        assert_eq!(doc["domain_typehash"].as_str().unwrap(), DOMAIN_TYPEHASH_HEX);
        assert_eq!(doc["domain"]["name"].as_str().unwrap(), EIP712_NAME);
        assert_eq!(doc["domain"]["version"].as_str().unwrap(), EIP712_VERSION);
        assert_eq!(doc["domain"]["chain_id"].as_u64(), Some(EIP712_CHAIN_ID));
        let cases = doc["cases"].as_array().unwrap();
        assert!(cases.len() >= 2);
        let mut digests = Vec::new();
        for case in cases {
            let launch = launch_from_case(&doc, case);
            let parts = eip712_parts(&launch);
            assert_eq!(hex_encode(&parts.struct_hash), case["struct_hash"].as_str().unwrap());
            assert_eq!(
                hex_encode(&parts.domain_separator),
                case["domain_separator"].as_str().unwrap()
            );
            assert_eq!(hex_encode(&parts.digest), case["digest"].as_str().unwrap());
            let other_uri = case["other_uri"].as_str().unwrap();
            assert_ne!(case["metadata_uri"].as_str().unwrap(), other_uri);
            assert_eq!(eip712_digest(&launch), parts.digest);
            let mut other = launch.clone();
            other.uri = other_uri.to_string();
            assert_ne!(eip712_digest(&other), parts.digest);
            digests.push(parts.digest);
        }
        assert_ne!(digests[0], digests[1]);

        let base = launch_from_case(&doc, &cases[0]);
        let base_digest = eip712_digest(&base);
        let mut chain_one = base.clone();
        chain_one.chain_id = 1;
        assert_ne!(eip712_digest(&chain_one), base_digest);
        let ids = [4663u64, 56, 97, 8453, 84532];
        let mut seen = Vec::new();
        for id in ids {
            let mut variant = base.clone();
            variant.chain_id = id;
            let digest = eip712_digest(&variant);
            assert!(!seen.contains(&digest), "{id}");
            seen.push(digest);
        }
        assert_eq!(seen[0], base_digest);
        let mut other_factory = base.clone();
        other_factory.verifying_contract[19] ^= 1;
        assert_ne!(eip712_digest(&other_factory), base_digest);
        let mut creator = base.clone();
        creator.creator[0] ^= 1;
        let mut coin = base.clone();
        coin.coin[0] ^= 1;
        let mut pair = base.clone();
        pair.pair_asset[0] ^= 1;
        let mut name = base.clone();
        name.name.push('x');
        let mut ticker = base.clone();
        ticker.ticker.push('X');
        let mut uri = base.clone();
        uri.uri = "ipfs://cid".to_string();
        let mut supply = base.clone();
        supply.supply = uint256_from_u64(1_000_001);
        let mut deposit = base.clone();
        deposit.pair_deposit = uint256_from_u64(11);
        let mut expiry = base.clone();
        expiry.expiry = uint256_from_u64(100);
        let mut nonce = base.clone();
        nonce.nonce[0] ^= 1;
        for variant in [creator, coin, pair, name, ticker, uri, supply, deposit, expiry, nonce] {
            assert_ne!(eip712_digest(&variant), base_digest);
        }
    }

    fn launch_from_case(doc: &serde_json::Value, case: &serde_json::Value) -> Eip712Launch {
        let chain_id = case["chain_id"]
            .as_u64()
            .or_else(|| doc["domain"]["chain_id"].as_u64())
            .unwrap();
        Eip712Launch {
            chain_id,
            verifying_contract: addr20(case["verifying_contract"].as_str().unwrap()),
            creator: addr20(case["creator"].as_str().unwrap()),
            coin: addr20(case["coin"].as_str().unwrap()),
            pair_asset: addr20(case["pair_asset"].as_str().unwrap()),
            name: case["stored_name"].as_str().unwrap().to_string(),
            ticker: case["ticker"].as_str().unwrap().to_string(),
            uri: case["metadata_uri"].as_str().unwrap().to_string(),
            supply: parse_uint256_decimal(case["supply"].as_str().unwrap()).unwrap(),
            pair_deposit: parse_uint256_decimal(case["pair_deposit"].as_str().unwrap()).unwrap(),
            expiry: parse_uint256_decimal(case["expiry"].as_str().unwrap()).unwrap(),
            nonce: arr32(&hex_bytes(case["nonce_hex"].as_str().unwrap())),
        }
    }

    fn addr20(hex: &str) -> [u8; 20] {
        let bytes = hex_bytes(hex.trim_start_matches("0x"));
        bytes.try_into().unwrap()
    }

    fn arr32(bytes: &[u8]) -> [u8; 32] {
        bytes.try_into().unwrap()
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
}
