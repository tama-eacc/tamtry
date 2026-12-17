//! Signer configuration. The file has no secrets.
//!
//! The bearer and the private key come from the environment or from a key
//! file. `chain_id` selects exactly one chain. A Solana cluster and an EVM
//! chain id are never both active.

use crate::key::{decode_hex_exact, hex_encode};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use tamtry_message::is_solana_chain_id;

pub const MAX_QUOTES: usize = 32;
pub const MAX_SIGNATURES: u32 = 1_000_000;
const EVM_IDS: [u64; 5] = [56, 97, 8453, 84532, 4663];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartupError {
    Config,
    Key,
    Bind,
    Nonce,
    Bearer,
}

impl std::fmt::Display for StartupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Config => "config",
            Self::Key => "key",
            Self::Bind => "bind",
            Self::Nonce => "nonce",
            Self::Bearer => "bearer",
        })
    }
}

#[derive(Clone, Debug)]
pub enum ChainPin {
    Solana {
        chain_id: String,
        program: [u8; 32],
        quotes: Vec<[u8; 32]>,
    },
    Evm {
        chain_id: u64,
        factory: [u8; 20],
        quotes: Vec<[u8; 20]>,
    },
}

impl ChainPin {
    pub fn solana(&self) -> bool {
        matches!(self, Self::Solana { .. })
    }

    pub fn label(&self) -> String {
        match self {
            Self::Solana { chain_id, .. } => chain_id.clone(),
            Self::Evm { chain_id, .. } => chain_id.to_string(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub chain: ChainPin,
    /// Canonical public key text. Solana is lowercase hex. EVM is `0x` plus lowercase hex.
    pub operator_pubkey: String,
    pub nonce_path: PathBuf,
    pub max_signatures: Option<u32>,
    pub max_requests_per_minute: u32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct FileConfig {
    bind: String,
    chain_id: String,
    program: String,
    quotes: Vec<String>,
    operator_pubkey: String,
    nonce_path: String,
    #[serde(default)]
    max_signatures: Option<u32>,
    #[serde(default = "default_rate")]
    max_requests_per_minute: u32,
}

fn default_rate() -> u32 {
    60
}

pub fn load_config(path: &Path) -> Result<Config, StartupError> {
    if !aux_path_allowed(path) {
        return Err(StartupError::Config);
    }
    let text = std::fs::read(path).map_err(|_| StartupError::Config)?;
    if text.len() > 64 * 1024 {
        return Err(StartupError::Config);
    }
    let file: FileConfig = serde_json::from_slice(&text).map_err(|_| StartupError::Config)?;
    let bind: SocketAddr = file.bind.parse().map_err(|_| StartupError::Bind)?;
    if !bind_allowed(bind) {
        return Err(StartupError::Bind);
    }
    if !(1..=600).contains(&file.max_requests_per_minute) {
        return Err(StartupError::Config);
    }
    let max_signatures = match file.max_signatures {
        None => None,
        Some(0) => return Err(StartupError::Config),
        Some(n) if n > MAX_SIGNATURES => return Err(StartupError::Config),
        Some(n) => Some(n),
    };
    let nonce_path = PathBuf::from(&file.nonce_path);
    if !aux_path_allowed(&nonce_path) {
        return Err(StartupError::Nonce);
    }
    let chain = parse_chain(&file.chain_id, &file.program, &file.quotes)?;
    let operator_pubkey = canonical_operator(&chain, &file.operator_pubkey)?;
    Ok(Config {
        bind,
        chain,
        operator_pubkey,
        nonce_path,
        max_signatures,
        max_requests_per_minute: file.max_requests_per_minute,
    })
}

pub fn bind_allowed(addr: SocketAddr) -> bool {
    match addr.ip() {
        IpAddr::V4(ip) => ip == Ipv4Addr::LOCALHOST,
        IpAddr::V6(ip) => ip == Ipv6Addr::LOCALHOST,
    }
}

/// Nonce files, config files, and anything that is not the key itself.
/// A path component named `keys`, or a name that looks like key material, is refused.
pub fn aux_path_allowed(path: &Path) -> bool {
    if path.as_os_str().is_empty() {
        return false;
    }
    for component in path.components() {
        let text = component.as_os_str().to_string_lossy();
        let lower = text.to_ascii_lowercase();
        if text == "keys"
            || lower.contains("keypair")
            || lower.ends_with(".pem")
            || lower.ends_with(".key")
            || lower.contains("mnemonic")
            || lower.contains("seed")
            || lower.contains("secret")
        {
            return false;
        }
    }
    true
}

fn parse_chain(chain_id: &str, program: &str, quotes: &[String]) -> Result<ChainPin, StartupError> {
    if quotes.is_empty() || quotes.len() > MAX_QUOTES {
        return Err(StartupError::Config);
    }
    if is_solana_chain_id(chain_id) {
        let program = parse_solana_pubkey(program)?;
        let mut parsed = Vec::with_capacity(quotes.len());
        for quote in quotes {
            let quote = parse_solana_pubkey(quote)?;
            if quote == program || parsed.contains(&quote) {
                return Err(StartupError::Config);
            }
            parsed.push(quote);
        }
        return Ok(ChainPin::Solana {
            chain_id: chain_id.to_string(),
            program,
            quotes: parsed,
        });
    }
    if !chain_id.bytes().all(|b| b.is_ascii_digit()) || chain_id.starts_with('0') {
        return Err(StartupError::Config);
    }
    let id: u64 = chain_id.parse().map_err(|_| StartupError::Config)?;
    if !EVM_IDS.contains(&id) {
        return Err(StartupError::Config);
    }
    let factory = parse_evm_address(program)?;
    if factory == [0u8; 20] {
        return Err(StartupError::Config);
    }
    let mut parsed = Vec::with_capacity(quotes.len());
    for quote in quotes {
        let quote = parse_evm_address(quote)?;
        if quote == factory || quote == [0u8; 20] || parsed.contains(&quote) {
            return Err(StartupError::Config);
        }
        parsed.push(quote);
    }
    Ok(ChainPin::Evm {
        chain_id: id,
        factory,
        quotes: parsed,
    })
}

fn canonical_operator(chain: &ChainPin, raw: &str) -> Result<String, StartupError> {
    match chain {
        ChainPin::Solana { .. } => {
            let bytes = decode_hex_exact(strip_hex_prefix(raw)?, 32).ok_or(StartupError::Config)?;
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            if key == [0u8; 32] {
                return Err(StartupError::Config);
            }
            Ok(hex_encode(&key))
        }
        ChainPin::Evm { .. } => {
            let addr = parse_evm_address(raw)?;
            if addr == [0u8; 20] {
                return Err(StartupError::Config);
            }
            Ok(format!("0x{}", hex_encode(&addr)))
        }
    }
}

fn strip_hex_prefix(raw: &str) -> Result<&str, StartupError> {
    Ok(raw.strip_prefix("0x").unwrap_or(raw))
}

pub fn parse_solana_pubkey(raw: &str) -> Result<[u8; 32], StartupError> {
    if raw.is_empty() || raw.len() > 64 || raw.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(StartupError::Config);
    }
    let bytes = bs58::decode(raw)
        .into_vec()
        .map_err(|_| StartupError::Config)?;
    if bytes.len() != 32 {
        return Err(StartupError::Config);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    if bs58::encode(out).into_string() != raw || out == [0u8; 32] {
        return Err(StartupError::Config);
    }
    Ok(out)
}

pub fn parse_evm_address(raw: &str) -> Result<[u8; 20], StartupError> {
    let Some(body) = raw.strip_prefix("0x") else {
        return Err(StartupError::Config);
    };
    let bytes = decode_hex_exact(body, 20).ok_or(StartupError::Config)?;
    let mut out = [0u8; 20];
    out.copy_from_slice(&bytes);
    Ok(out)
}
