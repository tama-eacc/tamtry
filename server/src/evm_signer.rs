//! Per-chain EIP-712 signer.
//!
//! This process never holds an EVM operator key. [`EvmRemoteSigner`] is pinned
//! to one chain id and one factory. It asks an external signer and checks that
//! the 65-byte signature recovers that chain's operator over the digest this
//! process rebuilt. `v` must be 27 or 28. `s` must be in `1..=n/2`.
//!
//! A signer pinned to one chain rejects every other chain id, even when the
//! factory bytes match. It never falls back to another chain or to Solana.
//!
//! [`EphemeralEvmSigner`] exists only under `cfg(test)`.

use crate::challenge::eth_address;
use crate::error::AuthError;
use crate::identity::{normalize_name, normalize_ticker};
use crate::signer::{http_post, HttpUrl};
use crate::util::{hex_decode, hex_encode, SecretString};
use serde::Serialize;
use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;
use tamtry_message::{
    eip712_digest, metadata_uri_allowed, parse_uint256_decimal, uint256_from_u64, uint256_is_zero,
    Eip712Launch, EIP712_NAME, EIP712_VERSION, MAX_AUTH_TTL_SECS, SIGNATURE_TTL_SECS,
};

pub const EVM_SCHEME: &str = "eip712-secp256k1";

/// Inclusive low-`s` bound for secp256k1, `n/2`.
const SECP256K1_HALF_N: [u8; 32] = [
    0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0,
];

const MIN_WHOLE_SUPPLY: u64 = 1_000_000;
const MAX_WHOLE_SUPPLY: u64 = 1_000_000_000_000;

#[derive(Clone, Debug)]
pub struct EvmSignRequest {
    pub chain_id: u64,
    pub verifying_contract: [u8; 20],
    pub creator: [u8; 20],
    pub coin: [u8; 20],
    pub pair: [u8; 20],
    pub name: String,
    pub ticker: String,
    pub supply: u64,
    pub pair_deposit: [u8; 32],
    pub pair_deposit_dec: String,
    pub expiry: i64,
    pub nonce: [u8; 32],
    pub metadata_uri: String,
    pub coin_display: String,
}

pub trait EvmOperatorSigner: Send + Sync {
    fn chain_id(&self) -> u64;
    fn operator(&self) -> [u8; 20];
    fn factory(&self) -> [u8; 20];
    fn sign(&self, digest: &[u8; 32], fields: &EvmSignRequest, now: i64) -> Result<[u8; 65], AuthError>;
}

/// Server accept window: `now < expiry <= now + MAX_AUTH_TTL_SECS` (900).
/// `TamtryFactory.MAX_AUTH_TTL` is the same bound. This process still issues
/// `SIGNATURE_TTL_SECS` (600).
pub fn server_expiry_ok(now: i64, expiry: i64) -> bool {
    expiry > now && expiry <= now.saturating_add(MAX_AUTH_TTL_SECS)
}

pub fn signer_expiry_ok(now: i64, expiry: i64) -> bool {
    expiry > now && expiry <= now.saturating_add(SIGNATURE_TTL_SECS)
}

pub fn verify_secp256k1(operator: &[u8; 20], digest: &[u8; 32], signature: &[u8; 65]) -> bool {
    let v = signature[64];
    if v != 27 && v != 28 {
        return false;
    }
    let mut s = [0u8; 32];
    s.copy_from_slice(&signature[32..64]);
    if !canonical_low_s(&s) {
        return false;
    }
    let Ok(recid) = k256::ecdsa::RecoveryId::try_from(v - 27) else {
        return false;
    };
    let Ok(sig) = k256::ecdsa::Signature::from_slice(&signature[..64]) else {
        return false;
    };
    let Ok(key) = k256::ecdsa::VerifyingKey::recover_from_prehash(digest, &sig, recid) else {
        return false;
    };
    let Some(address) = eth_address(&key) else {
        return false;
    };
    let mut diff = 0u8;
    for i in 0..20 {
        diff |= address[i] ^ operator[i];
    }
    diff == 0
}

/// `s` is in `[1, n/2]`. Zero and high-`s` are rejected before recovery.
fn canonical_low_s(s: &[u8; 32]) -> bool {
    *s != [0u8; 32] && *s <= SECP256K1_HALF_N
}

pub fn launch_from_request(fields: &EvmSignRequest) -> Result<Eip712Launch, AuthError> {
    if fields.expiry < 0 {
        return Err(AuthError::SignerUnavailable);
    }
    let supply = uint256_from_u64(fields.supply);
    let expiry = uint256_from_u64(u64::try_from(fields.expiry).map_err(|_| AuthError::SignerUnavailable)?);
    Ok(Eip712Launch {
        chain_id: fields.chain_id,
        verifying_contract: fields.verifying_contract,
        creator: fields.creator,
        coin: fields.coin,
        pair_asset: fields.pair,
        name: fields.name.clone(),
        ticker: fields.ticker.clone(),
        uri: fields.metadata_uri.clone(),
        supply,
        pair_deposit: fields.pair_deposit,
        expiry,
        nonce: fields.nonce,
    })
}

fn policy_ok(
    pin_chain: u64,
    fields: &EvmSignRequest,
    factory: &[u8; 20],
    quotes: &[[u8; 20]],
    now: i64,
) -> Result<(), AuthError> {
    if fields.chain_id != pin_chain || fields.verifying_contract != *factory {
        return Err(AuthError::SignerUnavailable);
    }
    if !metadata_uri_allowed(&fields.metadata_uri) {
        return Err(AuthError::SignerUnavailable);
    }
    if !fields.coin_display.ends_with("7a6c") || fields.coin[18] != 0x7a || fields.coin[19] != 0x6c {
        return Err(AuthError::SignerUnavailable);
    }
    let canonical_coin = format!("0x{}", hex_encode(&fields.coin));
    if fields.coin_display != canonical_coin {
        return Err(AuthError::SignerUnavailable);
    }
    if normalize_name(&fields.name).ok().as_deref() != Some(fields.name.as_str()) {
        return Err(AuthError::SignerUnavailable);
    }
    if normalize_ticker(&fields.ticker).ok().as_deref() != Some(fields.ticker.as_str()) {
        return Err(AuthError::SignerUnavailable);
    }
    if !(MIN_WHOLE_SUPPLY..=MAX_WHOLE_SUPPLY).contains(&fields.supply) {
        return Err(AuthError::SignerUnavailable);
    }
    if uint256_is_zero(&fields.pair_deposit) {
        return Err(AuthError::SignerUnavailable);
    }
    let Some(parsed_deposit) = parse_uint256_decimal(&fields.pair_deposit_dec) else {
        return Err(AuthError::SignerUnavailable);
    };
    if parsed_deposit != fields.pair_deposit {
        return Err(AuthError::SignerUnavailable);
    }
    if !quotes.iter().any(|quote| quote == &fields.pair) {
        return Err(AuthError::SignerUnavailable);
    }
    if !signer_expiry_ok(now, fields.expiry) {
        return Err(AuthError::SignerUnavailable);
    }
    Ok(())
}

/// Same-process guard only. Restart durability is the issued-nonce file
/// checked before `LaunchService` asks this signer. The external signer
/// keeps its own durable set.
fn remember_nonce(nonces: &Mutex<BTreeSet<[u8; 32]>>, nonce: [u8; 32]) -> Result<(), AuthError> {
    let mut set = nonces.lock().map_err(|_| AuthError::SignerUnavailable)?;
    if !set.insert(nonce) {
        return Err(AuthError::SignerUnavailable);
    }
    Ok(())
}

pub struct EvmRemoteSigner {
    chain_id: u64,
    url: HttpUrl,
    bearer: SecretString,
    operator: [u8; 20],
    factory: [u8; 20],
    quotes: Vec<[u8; 20]>,
    timeout: Duration,
    nonces: Mutex<BTreeSet<[u8; 32]>>,
}

impl EvmRemoteSigner {
    pub fn connect(
        chain_id: u64,
        url: &str,
        bearer: SecretString,
        operator: [u8; 20],
        factory: [u8; 20],
        quotes: Vec<[u8; 20]>,
        timeout: Duration,
    ) -> Result<Self, AuthError> {
        let url = HttpUrl::parse_loopback(url).ok_or(AuthError::SignerUnavailable)?;
        if chain_id == 0 || timeout.as_millis() == 0 || quotes.is_empty() || quotes.len() > 32 {
            return Err(AuthError::SignerUnavailable);
        }
        Ok(Self {
            chain_id,
            url,
            bearer,
            operator,
            factory,
            quotes,
            timeout,
            nonces: Mutex::new(BTreeSet::new()),
        })
    }
}

impl EvmOperatorSigner for EvmRemoteSigner {
    fn chain_id(&self) -> u64 {
        self.chain_id
    }

    fn operator(&self) -> [u8; 20] {
        self.operator
    }

    fn factory(&self) -> [u8; 20] {
        self.factory
    }

    fn sign(&self, digest: &[u8; 32], fields: &EvmSignRequest, now: i64) -> Result<[u8; 65], AuthError> {
        policy_ok(self.chain_id, fields, &self.factory, &self.quotes, now)?;
        let launch = launch_from_request(fields)?;
        let expected = eip712_digest(&launch);
        if !eq32(digest, &expected) {
            return Err(AuthError::SignerUnavailable);
        }
        remember_nonce(&self.nonces, fields.nonce)?;
        let digest_hex = hex_encode(digest);
        let body = serde_json::to_vec(&EvmSignBody {
            scheme: EVM_SCHEME,
            digest_hex: &digest_hex,
            domain: EvmDomain {
                name: EIP712_NAME,
                version: EIP712_VERSION,
                chain_id: self.chain_id,
                verifying_contract: &addr_text(&self.factory),
            },
            fields: EvmFieldsBody {
                creator: &addr_text(&fields.creator),
                coin: &addr_text(&fields.coin),
                pair: &addr_text(&fields.pair),
                name: &fields.name,
                ticker: &fields.ticker,
                supply: &fields.supply.to_string(),
                pair_deposit: &fields.pair_deposit_dec,
                expiry: &fields.expiry.to_string(),
                nonce: &format!("0x{}", hex_encode(&fields.nonce)),
                metadata_uri: &fields.metadata_uri,
                coin_display: &fields.coin_display,
            },
        })
        .map_err(|_| AuthError::SignerUnavailable)?;
        let response = http_post(&self.url, self.bearer.expose(), &body, self.timeout)?;
        let parsed: EvmSignResponse =
            serde_json::from_slice(&response).map_err(|_| AuthError::SignerUnavailable)?;
        decode_signature(&parsed.signature_hex, &self.operator, digest)
    }
}

impl std::fmt::Debug for EvmRemoteSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EvmRemoteSigner")
    }
}

fn decode_signature(hex: &str, operator: &[u8; 20], digest: &[u8; 32]) -> Result<[u8; 65], AuthError> {
    if hex.len() != 130 || !hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(AuthError::SignerUnavailable);
    }
    let bytes = hex_decode(hex).map_err(|_| AuthError::SignerUnavailable)?;
    if bytes.len() != 65 {
        return Err(AuthError::SignerUnavailable);
    }
    let mut signature = [0u8; 65];
    signature.copy_from_slice(&bytes);
    if !verify_secp256k1(operator, digest, &signature) {
        return Err(AuthError::SignerUnavailable);
    }
    Ok(signature)
}

fn addr_text(addr: &[u8; 20]) -> String {
    format!("0x{}", hex_encode(addr))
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

#[derive(Serialize)]
struct EvmSignBody<'a> {
    scheme: &'a str,
    digest_hex: &'a str,
    domain: EvmDomain<'a>,
    fields: EvmFieldsBody<'a>,
}

#[derive(Serialize)]
struct EvmDomain<'a> {
    name: &'a str,
    version: &'a str,
    chain_id: u64,
    verifying_contract: &'a str,
}

#[derive(Serialize)]
struct EvmFieldsBody<'a> {
    creator: &'a str,
    coin: &'a str,
    pair: &'a str,
    name: &'a str,
    ticker: &'a str,
    supply: &'a str,
    pair_deposit: &'a str,
    expiry: &'a str,
    nonce: &'a str,
    metadata_uri: &'a str,
    coin_display: &'a str,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EvmSignResponse {
    signature_hex: String,
}

/// In-memory secp256k1 key. Compiled only for `cargo test`.
#[cfg(test)]
pub struct EphemeralEvmSigner {
    chain_id: u64,
    key: k256::ecdsa::SigningKey,
    operator: [u8; 20],
    factory: [u8; 20],
    quotes: Vec<[u8; 20]>,
    nonces: Mutex<BTreeSet<[u8; 32]>>,
}

#[cfg(test)]
impl EphemeralEvmSigner {
    pub fn generate(chain_id: u64, factory: [u8; 20], quotes: Vec<[u8; 20]>) -> Result<Self, AuthError> {
        let mut secret = [0u8; 32];
        for _ in 0..8 {
            getrandom::getrandom(&mut secret).map_err(|_| AuthError::Rng)?;
            if let Ok(signer) = Self::from_secret(secret, chain_id, factory, quotes.clone()) {
                for byte in &mut secret {
                    *byte = 0;
                }
                return Ok(signer);
            }
        }
        for byte in &mut secret {
            *byte = 0;
        }
        Err(AuthError::Rng)
    }

    pub fn from_secret(
        secret: [u8; 32],
        chain_id: u64,
        factory: [u8; 20],
        quotes: Vec<[u8; 20]>,
    ) -> Result<Self, AuthError> {
        if chain_id == 0 {
            return Err(AuthError::SignerUnavailable);
        }
        let key = k256::ecdsa::SigningKey::from_slice(&secret).map_err(|_| AuthError::SignerUnavailable)?;
        let operator = eth_address(key.verifying_key()).ok_or(AuthError::SignerUnavailable)?;
        Ok(Self {
            chain_id,
            key,
            operator,
            factory,
            quotes,
            nonces: Mutex::new(BTreeSet::new()),
        })
    }

    fn sign_digest(&self, digest: &[u8; 32]) -> Result<[u8; 65], AuthError> {
        let (sig, recid) = self
            .key
            .sign_prehash_recoverable(digest)
            .map_err(|_| AuthError::SignerUnavailable)?;
        let mut out = [0u8; 65];
        out[..64].copy_from_slice(&sig.to_bytes());
        out[64] = recid.to_byte() + 27;
        Ok(out)
    }
}

#[cfg(test)]
impl EvmOperatorSigner for EphemeralEvmSigner {
    fn chain_id(&self) -> u64 {
        self.chain_id
    }

    fn operator(&self) -> [u8; 20] {
        self.operator
    }

    fn factory(&self) -> [u8; 20] {
        self.factory
    }

    fn sign(&self, digest: &[u8; 32], fields: &EvmSignRequest, now: i64) -> Result<[u8; 65], AuthError> {
        policy_ok(self.chain_id, fields, &self.factory, &self.quotes, now)?;
        let launch = launch_from_request(fields)?;
        if !eq32(digest, &eip712_digest(&launch)) {
            return Err(AuthError::SignerUnavailable);
        }
        remember_nonce(&self.nonces, fields.nonce)?;
        let signature = self.sign_digest(digest)?;
        if !verify_secp256k1(&self.operator, digest, &signature) {
            return Err(AuthError::SignerUnavailable);
        }
        Ok(signature)
    }
}

#[cfg(test)]
impl std::fmt::Debug for EphemeralEvmSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EphemeralEvmSigner")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secp256k1_accepts_low_s_and_rejects_high_s_and_bad_v() {
        let key = k256::ecdsa::SigningKey::from_slice(&[0x44; 32]).expect("test key");
        let digest = [0x11u8; 32];
        let (sig, recid) = key.sign_prehash_recoverable(&digest).expect("sign");
        let mut raw = [0u8; 65];
        raw[..64].copy_from_slice(&sig.to_bytes());
        let v = recid.to_byte() + 27;
        assert!(v == 27 || v == 28);
        raw[64] = v;
        let operator = eth_address(key.verifying_key()).expect("address");
        assert!(verify_secp256k1(&operator, &digest, &raw));

        for bad_v in [0u8, 1, 2, 26, 29, 35, 255] {
            let mut bad = raw;
            bad[64] = bad_v;
            assert!(!verify_secp256k1(&operator, &digest, &bad));
        }

        let mut zero_s = raw;
        zero_s[32..64].fill(0);
        assert!(!verify_secp256k1(&operator, &digest, &zero_s));

        let order = [
            0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
            0xfe, 0xba, 0xae, 0xdc, 0xe6, 0xaf, 0x48, 0xa0, 0x3b, 0xbf, 0xd2, 0x5e, 0x8c, 0xd0, 0x36,
            0x41, 0x41,
        ];
        let negated = sub_be32(&order, &raw[32..64]);
        assert!(negated > SECP256K1_HALF_N);
        let mut high = raw;
        high[32..64].copy_from_slice(&negated);
        assert!(!verify_secp256k1(&operator, &digest, &high));
        high[64] = if v == 27 { 28 } else { 27 };
        assert!(!verify_secp256k1(&operator, &digest, &high));
    }

    #[test]
    fn low_s_bound_includes_half_n_and_rejects_zero_and_above() {
        assert!(!canonical_low_s(&[0u8; 32]));
        let mut one = [0u8; 32];
        one[31] = 1;
        assert!(canonical_low_s(&one));
        assert!(canonical_low_s(&SECP256K1_HALF_N));
        let mut above = SECP256K1_HALF_N;
        above[31] = above[31].wrapping_add(1);
        assert!(!canonical_low_s(&above));
        assert!(!canonical_low_s(&[0xff; 32]));
    }

    fn sub_be32(left: &[u8; 32], right: &[u8]) -> [u8; 32] {
        let mut out = [0u8; 32];
        let mut borrow = 0i16;
        for i in (0..32).rev() {
            let cur = i16::from(left[i]) - i16::from(right[i]) - borrow;
            if cur < 0 {
                out[i] = u8::try_from(cur + 256).expect("byte");
                borrow = 1;
            } else {
                out[i] = u8::try_from(cur).expect("byte");
                borrow = 0;
            }
        }
        out
    }
}

pub fn address20(wire: &[u8; 32]) -> Option<[u8; 20]> {
    if wire[..12] != [0u8; 12] {
        return None;
    }
    let mut out = [0u8; 20];
    out.copy_from_slice(&wire[12..]);
    Some(out)
}
