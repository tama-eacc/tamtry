//! Request policy. Nothing is signed until every field matches the pin,
//! and the nonce is durable before the signature is returned.

use crate::config::{ChainPin, Config};
use crate::key::{ct_eq32, decode_hex_exact, hex_encode, OperatorKey};
use crate::nonce::NonceLog;
use serde::Deserialize;
use sha3::{Digest, Keccak256};
use std::sync::Mutex;
use subtle::ConstantTimeEq;
use tamtry_message::{
    authorization_hash, canonical_message, eip712_digest, metadata_uri_allowed,
    parse_uint256_decimal, uint256_from_u64, uint256_is_zero, Eip712Launch, DOMAIN, EIP712_NAME,
    EIP712_VERSION, MESSAGE_VERSION, SIGNATURE_TTL_SECS,
};

const MIN_SUPPLY: u64 = 1_000_000;
const MAX_SUPPLY: u64 = 1_000_000_000_000;

pub struct Engine {
    inner: Mutex<Inner>,
}

struct Inner {
    config: Config,
    key: OperatorKey,
    bearer: [u8; 32],
    nonces: NonceLog,
    hits: Vec<i64>,
}

impl Engine {
    pub fn open(
        config: Config,
        key: OperatorKey,
        bearer: [u8; 32],
        nonces: NonceLog,
    ) -> Result<Self, crate::config::StartupError> {
        let public = key
            .public_text()
            .map_err(|_| crate::config::StartupError::Key)?;
        if public != config.operator_pubkey {
            return Err(crate::config::StartupError::Key);
        }
        let scheme_ok = matches!(
            (&config.chain, key.scheme()),
            (ChainPin::Solana { .. }, crate::key::Scheme::Solana)
                | (ChainPin::Evm { .. }, crate::key::Scheme::Evm)
        );
        if !scheme_ok {
            return Err(crate::config::StartupError::Key);
        }
        Ok(Self {
            inner: Mutex::new(Inner {
                config,
                key,
                bearer,
                nonces,
                hits: Vec::new(),
            }),
        })
    }

    pub fn chain_label(&self) -> String {
        self.inner
            .lock()
            .map(|inner| inner.config.chain.label())
            .unwrap_or_else(|_| "unavailable".to_string())
    }

    pub fn operator_pubkey(&self) -> String {
        self.inner
            .lock()
            .map(|inner| inner.config.operator_pubkey.clone())
            .unwrap_or_default()
    }

    pub fn handle(
        &self,
        method: &str,
        path: &str,
        headers: &[(String, String)],
        body: &[u8],
        now: i64,
    ) -> HttpReply {
        let Ok(mut inner) = self.inner.lock() else {
            return HttpReply::status(503);
        };
        if method == "GET" && path == "/health" {
            return HttpReply {
                status: 200,
                body: b"{\"status\":\"ok\"}\n".to_vec(),
            };
        }
        if path != "/sign" {
            return HttpReply::status(404);
        }
        if method != "POST" {
            return HttpReply::status(405);
        }
        if !inner.allow(now) {
            return HttpReply::status(429);
        }
        if !content_type_ok(headers) || !inner.authorized(bearer_of(headers)) {
            return HttpReply::status(401);
        }
        if body.len() > 16 * 1024 {
            return HttpReply::status(413);
        }
        match &inner.config.chain {
            ChainPin::Solana { .. } => inner.sign_solana(body, now),
            ChainPin::Evm { .. } => inner.sign_evm(body, now),
        }
    }
}

impl Inner {
    fn allow(&mut self, now: i64) -> bool {
        let cutoff = now.saturating_sub(60);
        self.hits.retain(|stamp| *stamp > cutoff);
        if self.hits.len() >= self.config.max_requests_per_minute as usize {
            return false;
        }
        self.hits.push(now);
        true
    }

    fn authorized(&self, presented: Option<&str>) -> bool {
        let got = token_hash(presented.unwrap_or(""));
        bool::from(self.bearer.ct_eq(&got))
    }

    fn sign_solana(&mut self, body: &[u8], now: i64) -> HttpReply {
        let ChainPin::Solana {
            chain_id,
            program,
            quotes,
        } = &self.config.chain
        else {
            return HttpReply::status(400);
        };
        let Ok(parsed) = serde_json::from_slice::<SolanaBody>(body) else {
            return HttpReply::status(400);
        };
        let Some(checked) = solana_policy(chain_id, program, quotes, &parsed, now) else {
            return HttpReply::status(400);
        };
        if self.persist(&checked.nonce).is_err() {
            return HttpReply::status(if self.nonces.len() >= self.cap() {
                503
            } else {
                400
            });
        }
        let Ok(signature) = self.key.sign_solana(&checked.payload) else {
            return HttpReply::status(503);
        };
        HttpReply::signature(&hex_encode(&signature))
    }

    fn sign_evm(&mut self, body: &[u8], now: i64) -> HttpReply {
        let ChainPin::Evm {
            chain_id,
            factory,
            quotes,
        } = &self.config.chain
        else {
            return HttpReply::status(400);
        };
        let Ok(parsed) = serde_json::from_slice::<EvmBody>(body) else {
            return HttpReply::status(400);
        };
        let Some(checked) = evm_policy(*chain_id, factory, quotes, &parsed, now) else {
            return HttpReply::status(400);
        };
        if self.persist(&checked.nonce).is_err() {
            return HttpReply::status(if self.nonces.len() >= self.cap() {
                503
            } else {
                400
            });
        }
        let Ok(signature) = self.key.sign_evm(&checked.digest) else {
            return HttpReply::status(503);
        };
        HttpReply::signature(&hex_encode(&signature))
    }

    fn cap(&self) -> usize {
        self.config
            .max_signatures
            .map(|n| n as usize)
            .unwrap_or(usize::MAX)
    }

    fn persist(&mut self, nonce: &[u8; 32]) -> Result<(), ()> {
        if self.nonces.len() >= self.cap() || self.nonces.contains(nonce) {
            return Err(());
        }
        self.nonces.remember(nonce).map_err(|_| ())
    }
}

struct CheckedSolana {
    payload: [u8; 32],
    nonce: [u8; 32],
}

struct CheckedEvm {
    digest: [u8; 32],
    nonce: [u8; 32],
}

fn solana_policy(
    chain_id: &str,
    program: &[u8; 32],
    quotes: &[[u8; 32]],
    body: &SolanaBody,
    now: i64,
) -> Option<CheckedSolana> {
    if body.fields.domain.as_bytes() != DOMAIN || body.fields.version != MESSAGE_VERSION {
        return None;
    }
    if body.fields.chain_id != chain_id {
        return None;
    }
    if !metadata_uri_allowed(&body.fields.metadata_uri)
        || !stored_name(&body.fields.name)
        || !stored_ticker(&body.fields.ticker)
    {
        return None;
    }
    if !(MIN_SUPPLY..=MAX_SUPPLY).contains(&body.fields.supply) || body.fields.pair_deposit == 0 {
        return None;
    }
    if !expiry_ok(now, body.fields.expiry) {
        return None;
    }
    let got_program = decode32(&body.fields.program_hex)?;
    let creator = decode32(&body.fields.creator_hex)?;
    let coin = decode32(&body.fields.coin_hex)?;
    let pair = decode32(&body.fields.pair_hex)?;
    let nonce = decode32(&body.fields.nonce_hex)?;
    if got_program != *program || !quotes.iter().any(|quote| quote == &pair) {
        return None;
    }
    let display = bs58::encode(coin).into_string();
    if body.fields.coin_display != display || !display.ends_with("tagc") {
        return None;
    }
    let canonical = canonical_message(
        chain_id,
        program,
        &creator,
        &coin,
        &pair,
        &body.fields.name,
        &body.fields.ticker,
        &body.fields.metadata_uri,
        body.fields.supply,
        body.fields.pair_deposit,
        body.fields.expiry,
        &nonce,
    );
    let message = decode_lower_hex(&body.message_hex)?;
    if message != canonical {
        return None;
    }
    let payload_bytes = decode32(&body.payload_hex)?;
    let payload = authorization_hash(&canonical);
    if !ct_eq32(&payload_bytes, &payload) {
        return None;
    }
    Some(CheckedSolana { payload, nonce })
}

fn evm_policy(
    chain_id: u64,
    factory: &[u8; 20],
    quotes: &[[u8; 20]],
    body: &EvmBody,
    now: i64,
) -> Option<CheckedEvm> {
    if body.scheme != "eip712-secp256k1" {
        return None;
    }
    if body.domain.name != EIP712_NAME
        || body.domain.version != EIP712_VERSION
        || body.domain.chain_id != chain_id
    {
        return None;
    }
    let verifying = parse_addr(&body.domain.verifying_contract)?;
    if verifying != *factory {
        return None;
    }
    if !metadata_uri_allowed(&body.fields.metadata_uri)
        || !stored_name(&body.fields.name)
        || !stored_ticker(&body.fields.ticker)
    {
        return None;
    }
    let supply = parse_u64_decimal(&body.fields.supply)?;
    if !(MIN_SUPPLY..=MAX_SUPPLY).contains(&supply) {
        return None;
    }
    let deposit = parse_uint256_decimal(&body.fields.pair_deposit)?;
    if uint256_is_zero(&deposit) {
        return None;
    }
    let expiry = parse_i64_decimal(&body.fields.expiry)?;
    if !expiry_ok(now, expiry) {
        return None;
    }
    let creator = parse_addr(&body.fields.creator)?;
    let coin = parse_addr(&body.fields.coin)?;
    let pair = parse_addr(&body.fields.pair)?;
    if !quotes.iter().any(|quote| quote == &pair) {
        return None;
    }
    let display = format!("0x{}", hex_encode(&coin));
    if body.fields.coin_display != display
        || coin[18] != 0x7a
        || coin[19] != 0x6c
        || !display.ends_with("7a6c")
    {
        return None;
    }
    let nonce = decode_prefixed(&body.fields.nonce)?;
    let digest_bytes = decode32(&body.digest_hex)?;
    let launch = Eip712Launch {
        chain_id,
        verifying_contract: *factory,
        creator,
        coin,
        pair_asset: pair,
        name: body.fields.name.clone(),
        ticker: body.fields.ticker.clone(),
        uri: body.fields.metadata_uri.clone(),
        supply: uint256_from_u64(supply),
        pair_deposit: deposit,
        expiry: uint256_from_u64(u64::try_from(expiry).ok()?),
        nonce,
    };
    let digest = eip712_digest(&launch);
    if !ct_eq32(&digest_bytes, &digest) {
        return None;
    }
    Some(CheckedEvm { digest, nonce })
}

fn expiry_ok(now: i64, expiry: i64) -> bool {
    expiry > now && expiry <= now.saturating_add(SIGNATURE_TTL_SECS)
}

fn stored_name(raw: &str) -> bool {
    if raw.len() > 256 {
        return false;
    }
    let trimmed = raw.trim();
    trimmed == raw
        && !trimmed.is_empty()
        && trimmed.len() <= 32
        && trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && trimmed.to_ascii_lowercase() == raw
}

fn stored_ticker(raw: &str) -> bool {
    (1..=10).contains(&raw.len())
        && raw.bytes().all(|b| b.is_ascii_alphanumeric())
        && raw.to_ascii_uppercase() == raw
}

fn decode32(text: &str) -> Option<[u8; 32]> {
    let bytes = decode_hex_exact(text, 32)?;
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Some(out)
}

fn decode_lower_hex(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() || text.len() > 4096 || !text.len().is_multiple_of(2) {
        return None;
    }
    if !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    decode_hex_exact(text, text.len() / 2)
}

fn parse_addr(raw: &str) -> Option<[u8; 20]> {
    let body = raw.strip_prefix("0x")?;
    let bytes = decode_hex_exact(body, 20)?;
    let mut out = [0u8; 20];
    out.copy_from_slice(&bytes);
    Some(out)
}

fn decode_prefixed(raw: &str) -> Option<[u8; 32]> {
    let body = raw.strip_prefix("0x")?;
    decode32(body)
}

fn parse_u64_decimal(raw: &str) -> Option<u64> {
    if raw.is_empty() || raw.len() > 20 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    raw.parse().ok()
}

fn parse_i64_decimal(raw: &str) -> Option<i64> {
    if raw.is_empty() || raw.len() > 19 || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if raw.len() > 1 && raw.starts_with('0') {
        return None;
    }
    raw.parse().ok()
}

pub fn token_hash(secret: &str) -> [u8; 32] {
    let mut hasher = Keccak256::new();
    hasher.update(b"tamtry-signer-bearer-v1");
    hasher.update(secret.as_bytes());
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

pub fn bearer_ok(token: &str) -> bool {
    (16..=256).contains(&token.len())
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
}

fn bearer_of(headers: &[(String, String)]) -> Option<&str> {
    let mut found = None;
    for (name, value) in headers {
        if name.eq_ignore_ascii_case("authorization") {
            if found.is_some() {
                return None;
            }
            found = Some(value.as_str());
        }
    }
    let value = found?;
    let token = value
        .strip_prefix("Bearer ")
        .filter(|token| !token.is_empty())?;
    Some(token)
}

fn content_type_ok(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type") && value.trim() == "application/json"
    })
}

pub struct HttpReply {
    pub status: u16,
    pub body: Vec<u8>,
}

impl HttpReply {
    fn status(status: u16) -> Self {
        let body = match status {
            401 => "{\"error\":\"unauthorized\"}\n",
            429 => "{\"error\":\"rate_limited\"}\n",
            503 => "{\"error\":\"unavailable\"}\n",
            413 => "{\"error\":\"payload_too_large\"}\n",
            _ => "{\"error\":\"rejected\"}\n",
        };
        Self {
            status,
            body: body.as_bytes().to_vec(),
        }
    }

    fn signature(hex: &str) -> Self {
        let body = format!("{{\"signature_hex\":\"{hex}\"}}\n");
        Self {
            status: 200,
            body: body.into_bytes(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SolanaBody {
    message_hex: String,
    payload_hex: String,
    fields: SolanaFields,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SolanaFields {
    domain: String,
    version: u8,
    chain_id: String,
    program_hex: String,
    creator_hex: String,
    coin_hex: String,
    pair_hex: String,
    name: String,
    ticker: String,
    supply: u64,
    pair_deposit: u64,
    expiry: i64,
    nonce_hex: String,
    coin_display: String,
    metadata_uri: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvmBody {
    scheme: String,
    digest_hex: String,
    domain: EvmDomain,
    fields: EvmFields,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvmDomain {
    name: String,
    version: String,
    chain_id: u64,
    verifying_contract: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvmFields {
    creator: String,
    coin: String,
    pair: String,
    name: String,
    ticker: String,
    supply: String,
    pair_deposit: String,
    expiry: String,
    nonce: String,
    metadata_uri: String,
    coin_display: String,
}
