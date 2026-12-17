//! File configuration. Secrets are not fields of this file.
//!
//! `TAMTRY_SIGNER_BEARER` and `TAMTRY_WATCHER_TOKEN` come from the environment
//! only. Each EVM chain has its own operator, factory, and remote signer.
//! A chain with a partial signer stays unavailable. Two chains must not share
//! an operator. One process must not mix mainnet ids (56, 8453, 4663) with
//! testnet ids (97, 84532). The example file uses obvious placeholders and no
//! credentials. Quote addresses in `notes` are go-live documentation for the
//! fee multisig. They are not a compiled whitelist and are dropped after load.

use crate::address::{parse_address, Chain, SolanaCluster};
use crate::error::AuthError;
use crate::evm_signer::address20;
use crate::signer::HttpUrl;
use crate::util::{token_hash, SecretString};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct Limits {
    pub creator_requests: u32,
    pub creator_window_secs: i64,
    pub ip_requests: u32,
    pub ip_window_secs: i64,
    pub max_open_reservations: u32,
    pub max_challenges_per_ip: u32,
    pub body_max_bytes: usize,
    pub challenge_ttl_secs: i64,
    pub read_timeout: Duration,
    pub signer_timeout: Duration,
    /// Hard ceiling on authorization nonces this process may issue.
    /// `None` means the issued-nonce file's own record cap is the only limit.
    /// A guarded beta sets a small number so a bug cannot ask the signer forever.
    pub max_authorizations: Option<u32>,
}

/// One configured quote. `decimals` is metadata for operators and the web
/// config. This process signs the raw deposit string and does not scale it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EvmQuote {
    pub wire: [u8; 32],
    pub decimals: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct EvmChainConfig {
    pub chain: Chain,
    pub chain_id: u64,
    pub program: [u8; 32],
    pub quotes: Vec<EvmQuote>,
}

#[derive(Clone, Debug)]
pub struct ServiceConfig {
    pub domain: String,
    pub uri: String,
    pub origins: Vec<String>,
    pub solana_cluster: SolanaCluster,
    pub solana_program: [u8; 32],
    pub solana_quotes: Vec<[u8; 32]>,
    /// EVM chains keyed by numeric chain id. Absent means that chain is not offered.
    pub evm: BTreeMap<u64, EvmChainConfig>,
    pub limits: Limits,
    pub watcher: Option<[u8; 32]>,
    /// TCP peer that may supply one client address. Absent means the TCP peer is the client.
    pub trusted_proxy: Option<IpAddr>,
    /// Append-only 32-byte authorization nonces, one file for every chain.
    /// Signing stays off until this file loads. The nonce is written before
    /// the signer is asked.
    pub issued_nonce_path: PathBuf,
}

/// One EVM remote signer. Absent for a chain means that chain stays unavailable.
pub struct EvmRemote {
    pub chain_id: u64,
    pub operator: [u8; 20],
    pub signer_url: String,
    pub bearer: SecretString,
}

pub struct Loaded {
    pub bind: SocketAddr,
    pub store_path: PathBuf,
    pub signer_url: String,
    pub signer_bearer: SecretString,
    pub operator: [u8; 32],
    pub evm_signers: BTreeMap<u64, EvmRemote>,
    pub service: ServiceConfig,
}

/// Environment values for one EVM chain. Every set alias is kept so two
/// disagreeing values fail closed. Empty strings are ignored.
#[derive(Clone, Default)]
pub struct EvmEnv {
    pub operators: Vec<String>,
    pub signer_urls: Vec<String>,
    pub signer_bearers: Vec<String>,
}

pub struct EnvOverlay {
    pub signer_url: Option<String>,
    pub signer_bearer: Option<String>,
    pub operator_pubkey: Option<String>,
    pub watcher_token: Option<String>,
    pub bind: Option<String>,
    pub store_path: Option<String>,
    pub issued_nonce_path: Option<String>,
    /// Robinhood aliases. Merged into chain 4663 at load time.
    pub robinhood_operator: Option<String>,
    pub evm_operator: Option<String>,
    pub robinhood_signer_url: Option<String>,
    pub robinhood_signer_bearer: Option<String>,
    pub evm: BTreeMap<u64, EvmEnv>,
}

impl EnvOverlay {
    pub fn from_process() -> Self {
        let mut evm: BTreeMap<u64, EvmEnv> = BTreeMap::new();
        let vars: &[(u64, &str, &str, &str)] = &[
            (
                4663,
                "TAMTRY_ROBINHOOD_OPERATOR",
                "TAMTRY_ROBINHOOD_SIGNER_URL",
                "TAMTRY_ROBINHOOD_SIGNER_BEARER",
            ),
            (4663, "TAMTRY_EVM_OPERATOR", "", ""),
            (
                4663,
                "TAMTRY_EVM_OPERATOR_4663",
                "TAMTRY_EVM_SIGNER_URL_4663",
                "TAMTRY_EVM_SIGNER_BEARER_4663",
            ),
            (
                56,
                "TAMTRY_BSC_OPERATOR",
                "TAMTRY_BSC_SIGNER_URL",
                "TAMTRY_BSC_SIGNER_BEARER",
            ),
            (
                56,
                "TAMTRY_EVM_OPERATOR_56",
                "TAMTRY_EVM_SIGNER_URL_56",
                "TAMTRY_EVM_SIGNER_BEARER_56",
            ),
            (
                97,
                "TAMTRY_BSC_TESTNET_OPERATOR",
                "TAMTRY_BSC_TESTNET_SIGNER_URL",
                "TAMTRY_BSC_TESTNET_SIGNER_BEARER",
            ),
            (
                97,
                "TAMTRY_EVM_OPERATOR_97",
                "TAMTRY_EVM_SIGNER_URL_97",
                "TAMTRY_EVM_SIGNER_BEARER_97",
            ),
            (
                8453,
                "TAMTRY_BASE_OPERATOR",
                "TAMTRY_BASE_SIGNER_URL",
                "TAMTRY_BASE_SIGNER_BEARER",
            ),
            (
                8453,
                "TAMTRY_EVM_OPERATOR_8453",
                "TAMTRY_EVM_SIGNER_URL_8453",
                "TAMTRY_EVM_SIGNER_BEARER_8453",
            ),
            (
                84532,
                "TAMTRY_BASE_SEPOLIA_OPERATOR",
                "TAMTRY_BASE_SEPOLIA_SIGNER_URL",
                "TAMTRY_BASE_SEPOLIA_SIGNER_BEARER",
            ),
            (
                84532,
                "TAMTRY_EVM_OPERATOR_84532",
                "TAMTRY_EVM_SIGNER_URL_84532",
                "TAMTRY_EVM_SIGNER_BEARER_84532",
            ),
        ];
        for (id, operator, url, bearer) in vars {
            push_env(
                &mut evm,
                *id,
                std::env::var(operator).ok(),
                EnvSlot::Operator,
            );
            if !url.is_empty() {
                push_env(&mut evm, *id, std::env::var(url).ok(), EnvSlot::Url);
            }
            if !bearer.is_empty() {
                push_env(&mut evm, *id, std::env::var(bearer).ok(), EnvSlot::Bearer);
            }
        }
        Self {
            signer_url: std::env::var("TAMTRY_SIGNER_URL").ok(),
            signer_bearer: std::env::var("TAMTRY_SIGNER_BEARER").ok(),
            operator_pubkey: std::env::var("TAMTRY_OPERATOR_PUBKEY").ok(),
            watcher_token: std::env::var("TAMTRY_WATCHER_TOKEN").ok(),
            bind: std::env::var("TAMTRY_BIND").ok(),
            store_path: std::env::var("TAMTRY_STORE_PATH").ok(),
            issued_nonce_path: std::env::var("TAMTRY_ISSUED_NONCE_PATH").ok(),
            robinhood_operator: std::env::var("TAMTRY_ROBINHOOD_OPERATOR").ok(),
            evm_operator: std::env::var("TAMTRY_EVM_OPERATOR").ok(),
            robinhood_signer_url: std::env::var("TAMTRY_ROBINHOOD_SIGNER_URL").ok(),
            robinhood_signer_bearer: std::env::var("TAMTRY_ROBINHOOD_SIGNER_BEARER").ok(),
            evm,
        }
    }
}

enum EnvSlot {
    Operator,
    Url,
    Bearer,
}

fn push_env(map: &mut BTreeMap<u64, EvmEnv>, id: u64, value: Option<String>, slot: EnvSlot) {
    let Some(value) = value else {
        return;
    };
    let entry = map.entry(id).or_default();
    match slot {
        EnvSlot::Operator => entry.operators.push(value),
        EnvSlot::Url => entry.signer_urls.push(value),
        EnvSlot::Bearer => entry.signer_bearers.push(value),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    bind: String,
    store_path: String,
    /// Empty file of raw 32-byte authorization nonces. Created by the operator, not by startup.
    issued_nonce_path: String,
    signer_url: String,
    operator_pubkey: String,
    domain: String,
    uri: String,
    allowed_origins: Vec<String>,
    /// One reverse-proxy address. Missing or null means forwarded headers are ignored.
    #[serde(default)]
    trusted_proxy: Option<String>,
    solana: ChainFile,
    /// Decimal chain-id keys. `4663`, `56`, `97`, `8453`, `84532` only.
    evm: BTreeMap<String, EvmFile>,
    /// Go-live notes. Parsed so the field is allowed, then dropped.
    #[serde(default)]
    notes: Option<String>,
    limits: LimitsFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChainFile {
    /// Solana only: `mainnet`, `devnet`, or `localnet`.
    #[serde(default)]
    cluster: Option<String>,
    program: String,
    quotes: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvmFile {
    name: String,
    program: String,
    quotes: Vec<QuoteFile>,
    /// 20-byte operator. Empty or a `REPLACE_WITH_` placeholder leaves signing off.
    #[serde(default)]
    operator: Option<String>,
    /// Remote EIP-712 signer. Empty leaves signing off.
    #[serde(default)]
    signer_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum QuoteFile {
    Text(String),
    Object {
        address: String,
        decimals: u8,
        #[serde(default)]
        symbol: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsFile {
    creator_requests: u32,
    creator_window_secs: u64,
    ip_requests: u32,
    ip_window_secs: u64,
    max_open_reservations_per_wallet: u32,
    max_challenges_per_ip: u32,
    body_max_bytes: usize,
    challenge_ttl_secs: u64,
    read_timeout_ms: u64,
    signer_timeout_ms: u64,
    /// Optional ceiling on signatures this process will ask for.
    /// Absent or null keeps the previous unlimited behavior (still bounded by
    /// the issued-nonce file cap). `0` is rejected.
    #[serde(default)]
    max_authorizations: Option<u32>,
}

const MAINNET_IDS: [u64; 3] = [56, 8453, 4663];
const TESTNET_IDS: [u64; 2] = [97, 84532];

pub fn load_settings(path: &Path, env: &EnvOverlay) -> Result<Loaded, AuthError> {
    if !path_allowed(path) {
        return Err(AuthError::Store);
    }
    let text = std::fs::read(path).map_err(|_| AuthError::Store)?;
    if text.len() > 64 * 1024 {
        return Err(AuthError::Store);
    }
    let file: FileConfig = serde_json::from_slice(&text).map_err(|_| AuthError::BadRequest)?;
    // `notes` is documentation. It must not survive into the running config.
    let _notes = file.notes;
    let signer_url = env.signer_url.clone().unwrap_or(file.signer_url);
    // Refuse at startup a signer URL that would send the bearer off this host.
    if !crate::signer::signer_url_allowed(&signer_url) {
        return Err(AuthError::Unavailable);
    }
    let signer_url = signer_url.trim().to_string();
    let operator_text = env.operator_pubkey.clone().unwrap_or(file.operator_pubkey);
    let bind_text = env.bind.clone().unwrap_or(file.bind);
    let store_text = env.store_path.clone().unwrap_or(file.store_path);
    let store_path = PathBuf::from(&store_text);
    if !path_allowed(&store_path) {
        return Err(AuthError::Store);
    }
    let issued_text = env
        .issued_nonce_path
        .clone()
        .unwrap_or(file.issued_nonce_path);
    let issued_nonce_path = PathBuf::from(&issued_text);
    if !path_allowed(&issued_nonce_path) || issued_nonce_path == store_path {
        return Err(AuthError::Store);
    }
    let bearer_raw = env.signer_bearer.clone().ok_or(AuthError::Unavailable)?;
    let signer_bearer = SecretString::new(bearer_raw.clone())?;
    let operator = parse_pubkey(&operator_text)?;
    let bind: SocketAddr = bind_text.parse().map_err(|_| AuthError::BadRequest)?;
    let domain = check_domain(&file.domain)?;
    let uri = check_uri(&file.uri)?;
    let mut origins = Vec::new();
    if file.allowed_origins.len() > 8 {
        return Err(AuthError::BadRequest);
    }
    for origin in &file.allowed_origins {
        origins.push(check_origin(origin)?);
    }
    let solana_cluster = match file.solana.cluster.as_deref().map(str::trim) {
        Some(cluster) if !cluster.is_empty() => SolanaCluster::parse(cluster)?,
        _ => return Err(AuthError::BadRequest),
    };
    let (solana_program, solana_quotes) = parse_solana_chain(&file.solana)?;
    let loaded_evm = load_evm(&file.evm, env, &bearer_raw)?;
    let evm = loaded_evm.configs;
    let evm_signers = loaded_evm.signers;
    let limits = check_limits(&file.limits)?;
    let trusted_proxy = parse_trusted_proxy(file.trusted_proxy.as_deref())?;
    let watcher = match &env.watcher_token {
        Some(token) => {
            if !crate::util::valid_token(token) {
                return Err(AuthError::Unavailable);
            }
            Some(token_hash(token))
        }
        None => None,
    };
    Ok(Loaded {
        bind,
        store_path,
        signer_url,
        signer_bearer,
        operator,
        evm_signers,
        service: ServiceConfig {
            domain,
            uri,
            origins,
            solana_cluster,
            solana_program,
            solana_quotes,
            evm,
            limits,
            watcher,
            trusted_proxy,
            issued_nonce_path,
        },
    })
}

struct ResolvedChain {
    chain_id: u64,
    operator: Option<[u8; 20]>,
    signer_url: Option<String>,
    bearer: Option<String>,
    quotes_empty: bool,
}

struct LoadedEvm {
    configs: BTreeMap<u64, EvmChainConfig>,
    signers: BTreeMap<u64, EvmRemote>,
}

fn load_evm(
    file: &BTreeMap<String, EvmFile>,
    env: &EnvOverlay,
    shared_bearer: &str,
) -> Result<LoadedEvm, AuthError> {
    let mut configs = BTreeMap::new();
    let mut resolved = Vec::new();
    for (key, body) in file {
        let chain_id = parse_chain_key(key)?;
        let chain = Chain::from_evm_id(chain_id).ok_or(AuthError::BadRequest)?;
        if body.name.trim() != chain.api_name() {
            return Err(AuthError::BadRequest);
        }
        let (program, quotes) = parse_evm_chain(chain, body)?;
        let (operators, urls, bearers) = env_sources(env, chain_id);
        let operator_text = match agree(&operators)? {
            Some(value) => Some(value),
            None => body.operator.clone(),
        };
        let url_text = match agree(&urls)? {
            Some(value) => Some(value),
            None => body.signer_url.clone(),
        };
        let bearer_text = agree(&bearers)?;
        let operator = if operator_unset(operator_text.as_deref()) {
            None
        } else {
            Some(parse_evm_operator(
                chain,
                operator_text.as_deref().unwrap_or(""),
            )?)
        };
        let signer_url = if blank(url_text.as_deref()) {
            None
        } else {
            Some(url_text.unwrap_or_default())
        };
        resolved.push(ResolvedChain {
            chain_id,
            operator,
            signer_url,
            bearer: bearer_text,
            quotes_empty: quotes.is_empty(),
        });
        configs.insert(
            chain_id,
            EvmChainConfig {
                chain,
                chain_id,
                program,
                quotes,
            },
        );
    }
    if mixes_networks(configs.keys().copied()) {
        return Err(AuthError::BadRequest);
    }
    let mut seen_operators: BTreeMap<[u8; 20], u64> = BTreeMap::new();
    for item in &resolved {
        if let Some(operator) = item.operator {
            if seen_operators.insert(operator, item.chain_id).is_some() {
                return Err(AuthError::BadRequest);
            }
        }
    }
    let mut signers = BTreeMap::new();
    for item in resolved {
        // A bearer by itself does not turn signing on. Operator and URL do.
        let signing_off = item.operator.is_none() && item.signer_url.is_none();
        if signing_off {
            continue;
        }
        let (Some(operator), Some(signer_url)) = (item.operator, item.signer_url) else {
            return Err(AuthError::Unavailable);
        };
        let signer_url = signer_url.trim().to_string();
        if HttpUrl::parse_loopback(&signer_url).is_none() || item.quotes_empty {
            return Err(AuthError::Unavailable);
        }
        let bearer_raw = match item.bearer {
            Some(value) => value,
            None if item.chain_id == 4663 => shared_bearer.to_string(),
            None => return Err(AuthError::Unavailable),
        };
        let bearer = SecretString::new(bearer_raw)?;
        signers.insert(
            item.chain_id,
            EvmRemote {
                chain_id: item.chain_id,
                operator,
                signer_url,
                bearer,
            },
        );
    }
    Ok(LoadedEvm { configs, signers })
}

fn env_sources(env: &EnvOverlay, chain_id: u64) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut operators = Vec::new();
    let mut urls = Vec::new();
    let mut bearers = Vec::new();
    if let Some(slot) = env.evm.get(&chain_id) {
        operators.extend(slot.operators.iter().cloned());
        urls.extend(slot.signer_urls.iter().cloned());
        bearers.extend(slot.signer_bearers.iter().cloned());
    }
    if chain_id == 4663 {
        if let Some(value) = &env.robinhood_operator {
            operators.push(value.clone());
        }
        if let Some(value) = &env.evm_operator {
            operators.push(value.clone());
        }
        if let Some(value) = &env.robinhood_signer_url {
            urls.push(value.clone());
        }
        if let Some(value) = &env.robinhood_signer_bearer {
            bearers.push(value.clone());
        }
    }
    (operators, urls, bearers)
}

/// Non-empty aliases must be identical. Empty values are ignored.
fn agree(values: &[String]) -> Result<Option<String>, AuthError> {
    let mut picked: Option<String> = None;
    for value in values {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        match &picked {
            Some(prev) if prev != trimmed => return Err(AuthError::BadRequest),
            Some(_) => {}
            None => picked = Some(trimmed.to_string()),
        }
    }
    Ok(picked)
}

fn mixes_networks(ids: impl IntoIterator<Item = u64>) -> bool {
    let mut mainnet = false;
    let mut testnet = false;
    for id in ids {
        if MAINNET_IDS.contains(&id) {
            mainnet = true;
        }
        if TESTNET_IDS.contains(&id) {
            testnet = true;
        }
    }
    mainnet && testnet
}

fn parse_chain_key(raw: &str) -> Result<u64, AuthError> {
    if raw.is_empty()
        || raw.len() > 6
        || !raw.bytes().all(|b| b.is_ascii_digit())
        || (raw.len() > 1 && raw.starts_with('0'))
    {
        return Err(AuthError::BadRequest);
    }
    raw.parse().map_err(|_| AuthError::BadRequest)
}

fn blank(value: Option<&str>) -> bool {
    value.map(str::trim).unwrap_or("").is_empty()
}

fn operator_unset(value: Option<&str>) -> bool {
    let text = value.map(str::trim).unwrap_or("");
    text.is_empty() || text.starts_with("REPLACE_WITH_")
}

fn parse_evm_operator(chain: Chain, raw: &str) -> Result<[u8; 20], AuthError> {
    let parsed = parse_address(chain, raw.trim())?;
    address20(&parsed.wire).ok_or(AuthError::BadRequest)
}

fn parse_trusted_proxy(raw: Option<&str>) -> Result<Option<IpAddr>, AuthError> {
    let Some(raw) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.len() > 64 || raw.contains('/') || raw.contains(',') {
        return Err(AuthError::BadRequest);
    }
    raw.parse::<IpAddr>()
        .map(Some)
        .map_err(|_| AuthError::BadRequest)
}

fn parse_solana_chain(file: &ChainFile) -> Result<([u8; 32], Vec<[u8; 32]>), AuthError> {
    if file.quotes.len() > 32 {
        return Err(AuthError::BadRequest);
    }
    let program = parse_address(Chain::Solana, &file.program)?.wire;
    let mut quotes = Vec::new();
    for quote in &file.quotes {
        let parsed = parse_address(Chain::Solana, quote)?;
        if quotes.contains(&parsed.wire) {
            return Err(AuthError::BadRequest);
        }
        quotes.push(parsed.wire);
    }
    Ok((program, quotes))
}

fn parse_evm_chain(chain: Chain, file: &EvmFile) -> Result<([u8; 32], Vec<EvmQuote>), AuthError> {
    if file.quotes.len() > 32 {
        return Err(AuthError::BadRequest);
    }
    let program = parse_address(chain, &file.program)?.wire;
    let mut quotes = Vec::new();
    for quote in &file.quotes {
        let (address, decimals) = match quote {
            QuoteFile::Text(address) => (address.as_str(), None),
            QuoteFile::Object {
                address,
                decimals,
                symbol,
            } => {
                if *decimals > 18 {
                    return Err(AuthError::BadRequest);
                }
                if let Some(symbol) = symbol {
                    if !symbol_ok(symbol) {
                        return Err(AuthError::BadRequest);
                    }
                }
                (address.as_str(), Some(*decimals))
            }
        };
        let parsed = parse_address(chain, address)?;
        if quotes
            .iter()
            .any(|existing: &EvmQuote| existing.wire == parsed.wire)
        {
            return Err(AuthError::BadRequest);
        }
        quotes.push(EvmQuote {
            wire: parsed.wire,
            decimals,
        });
    }
    Ok((program, quotes))
}

fn symbol_ok(symbol: &str) -> bool {
    (1..=16).contains(&symbol.len())
        && symbol
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn parse_pubkey(raw: &str) -> Result<[u8; 32], AuthError> {
    let bytes = crate::util::hex_decode(raw)?;
    if bytes.len() != 32 {
        return Err(AuthError::BadRequest);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn check_limits(file: &LimitsFile) -> Result<Limits, AuthError> {
    if !(1..=1000).contains(&file.creator_requests) || !(1..=1000).contains(&file.ip_requests) {
        return Err(AuthError::BadRequest);
    }
    if !(1..=3600).contains(&file.creator_window_secs) || !(1..=3600).contains(&file.ip_window_secs)
    {
        return Err(AuthError::BadRequest);
    }
    if !(1..=10).contains(&file.max_open_reservations_per_wallet)
        || !(1..=10).contains(&file.max_challenges_per_ip)
    {
        return Err(AuthError::BadRequest);
    }
    if !(1024..=16_384).contains(&file.body_max_bytes) {
        return Err(AuthError::BadRequest);
    }
    if !(60..=300).contains(&file.challenge_ttl_secs) {
        return Err(AuthError::BadRequest);
    }
    if !(100..=10_000).contains(&file.read_timeout_ms)
        || !(100..=10_000).contains(&file.signer_timeout_ms)
    {
        return Err(AuthError::BadRequest);
    }
    Ok(Limits {
        creator_requests: file.creator_requests,
        creator_window_secs: i64::try_from(file.creator_window_secs)
            .map_err(|_| AuthError::BadRequest)?,
        ip_requests: file.ip_requests,
        ip_window_secs: i64::try_from(file.ip_window_secs).map_err(|_| AuthError::BadRequest)?,
        max_open_reservations: file.max_open_reservations_per_wallet,
        max_challenges_per_ip: file.max_challenges_per_ip,
        body_max_bytes: file.body_max_bytes,
        challenge_ttl_secs: i64::try_from(file.challenge_ttl_secs)
            .map_err(|_| AuthError::BadRequest)?,
        read_timeout: Duration::from_millis(file.read_timeout_ms),
        signer_timeout: Duration::from_millis(file.signer_timeout_ms),
        max_authorizations: check_authorization_cap(file.max_authorizations)?,
    })
}

fn check_authorization_cap(cap: Option<u32>) -> Result<Option<u32>, AuthError> {
    match cap {
        None => Ok(None),
        Some(0) => Err(AuthError::BadRequest),
        Some(value) if value as usize > crate::store::MAX_NONCES => Err(AuthError::BadRequest),
        Some(value) => Ok(Some(value)),
    }
}

fn check_domain(domain: &str) -> Result<String, AuthError> {
    if domain.is_empty()
        || domain.len() > 253
        || domain
            .bytes()
            .any(|b| b.is_ascii_control() || b == b' ' || b == b'/' || b == b'\\' || b == b'@')
    {
        return Err(AuthError::BadRequest);
    }
    Ok(domain.to_string())
}

fn check_uri(uri: &str) -> Result<String, AuthError> {
    if uri.len() > 200 || uri.bytes().any(|b| b.is_ascii_control() || b == b' ') {
        return Err(AuthError::BadRequest);
    }
    if !(uri.starts_with("https://") || uri.starts_with("http://")) {
        return Err(AuthError::BadRequest);
    }
    Ok(uri.to_string())
}

fn check_origin(origin: &str) -> Result<String, AuthError> {
    if origin == "*"
        || origin.len() > 200
        || origin.bytes().any(|b| b.is_ascii_control() || b == b' ')
    {
        return Err(AuthError::BadRequest);
    }
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
        .ok_or(AuthError::BadRequest)?;
    if rest.is_empty() || rest.contains('/') || rest.contains('?') || rest.contains('#') {
        return Err(AuthError::BadRequest);
    }
    Ok(origin.to_string())
}

pub fn path_allowed(path: &Path) -> bool {
    if path.as_os_str().is_empty() {
        return false;
    }
    for component in path.components() {
        let text = component.as_os_str().to_string_lossy();
        if text == "keys"
            || text.contains("keypair")
            || text.ends_with(".pem")
            || text.ends_with(".key")
        {
            return false;
        }
    }
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let lower = name.to_ascii_lowercase();
    !(lower.contains("mnemonic") || lower.contains("seed") || lower.contains("secret"))
}
