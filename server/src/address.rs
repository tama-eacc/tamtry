//! Chain addresses.
//!
//! Solana values are canonical base58 of 32 bytes. EVM values are 20-byte hex,
//! optional `0x` prefix. The login commitment stores every address as 32 bytes.
//! EVM addresses are left-padded with 12 zero bytes there. The EIP-712 digest
//! uses the 20-byte address, not that padded word.
//!
//! Robinhood login keeps the decimal chain id `4663`. Every other EVM chain
//! uses CAIP-2 `eip155:<id>`. One chain does not accept both spellings.

use crate::error::AuthError;
use crate::util::{hex_encode, keccak256};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Chain {
    #[serde(rename = "solana")]
    Solana,
    #[serde(rename = "robinhood")]
    Robinhood,
    #[serde(rename = "bsc")]
    Bsc,
    #[serde(rename = "bsc-testnet")]
    BscTestnet,
    #[serde(rename = "base")]
    Base,
    #[serde(rename = "base-sepolia")]
    BaseSepolia,
}

/// Which Solana cluster this server authorizes. The on-chain program is built
/// for one of these ids. A key that signs one cluster must not sign another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SolanaCluster {
    Mainnet,
    Devnet,
    Localnet,
}

impl SolanaCluster {
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        match raw {
            "mainnet" => Ok(Self::Mainnet),
            "devnet" => Ok(Self::Devnet),
            "localnet" => Ok(Self::Localnet),
            _ => Err(AuthError::BadRequest),
        }
    }

    pub fn chain_id(self) -> &'static str {
        match self {
            Self::Mainnet => tamtry_message::SOLANA_MAINNET_CHAIN_ID,
            Self::Devnet => tamtry_message::SOLANA_DEVNET_CHAIN_ID,
            Self::Localnet => tamtry_message::SOLANA_LOCALNET_CHAIN_ID,
        }
    }

    /// SIWS CAIP-2 chain id. Different text from [`Self::chain_id`].
    pub fn login_chain_id(self) -> &'static str {
        match self {
            Self::Mainnet => "solana:mainnet",
            Self::Devnet => "solana:devnet",
            Self::Localnet => "solana:localnet",
        }
    }
}

impl Chain {
    pub fn parse(raw: &str) -> Result<Self, AuthError> {
        match raw {
            "solana" => Ok(Self::Solana),
            "robinhood" => Ok(Self::Robinhood),
            "bsc" => Ok(Self::Bsc),
            "bsc-testnet" => Ok(Self::BscTestnet),
            "base" => Ok(Self::Base),
            "base-sepolia" => Ok(Self::BaseSepolia),
            _ => Err(AuthError::BadChain),
        }
    }

    pub fn api_name(self) -> &'static str {
        match self {
            Self::Solana => "solana",
            Self::Robinhood => "robinhood",
            Self::Bsc => "bsc",
            Self::BscTestnet => "bsc-testnet",
            Self::Base => "base",
            Self::BaseSepolia => "base-sepolia",
        }
    }

    pub fn is_evm(self) -> bool {
        self.evm_chain_id().is_some()
    }

    /// Numeric EIP-712 / EIP-155 id. Solana has none.
    pub fn evm_chain_id(self) -> Option<u64> {
        match self {
            Self::Solana => None,
            Self::Robinhood => Some(4663),
            Self::Bsc => Some(56),
            Self::BscTestnet => Some(97),
            Self::Base => Some(8453),
            Self::BaseSepolia => Some(84532),
        }
    }

    pub fn from_evm_id(id: u64) -> Option<Self> {
        match id {
            4663 => Some(Self::Robinhood),
            56 => Some(Self::Bsc),
            97 => Some(Self::BscTestnet),
            8453 => Some(Self::Base),
            84532 => Some(Self::BaseSepolia),
            _ => None,
        }
    }

    /// Id embedded in the login commitment. Solana uses the cluster id.
    /// Robinhood stays the decimal `4663`. Other EVM chains use `eip155:<id>`.
    pub fn auth_chain_id(self, cluster: SolanaCluster) -> &'static str {
        match self {
            Self::Solana => cluster.chain_id(),
            Self::Robinhood => tamtry_message::ROBINHOOD_CHAIN_ID,
            Self::Bsc => "eip155:56",
            Self::BscTestnet => "eip155:97",
            Self::Base => "eip155:8453",
            Self::BaseSepolia => "eip155:84532",
        }
    }

    pub fn login_kind(self) -> &'static str {
        if self.is_evm() {
            "Ethereum"
        } else {
            "Solana"
        }
    }

    pub fn login_chain_id(self, cluster: SolanaCluster) -> &'static str {
        match self {
            Self::Solana => cluster.login_chain_id(),
            other => other.auth_chain_id(cluster),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedAddress {
    /// 32-byte value written into the authorization message.
    pub wire: [u8; 32],
    /// Canonical text form. Solana base58, or `0x` + lowercase hex for EVM.
    pub canonical: String,
    /// Text placed in the SIWS / EIP-4361 message.
    pub login_display: String,
}

pub fn parse_address(chain: Chain, raw: &str) -> Result<ParsedAddress, AuthError> {
    if raw.is_empty() || raw.len() > 128 || raw.bytes().any(|b| b.is_ascii_whitespace() || b < 0x20)
    {
        return Err(AuthError::BadAddress);
    }
    if chain.is_evm() {
        parse_evm(raw)
    } else {
        parse_solana(raw)
    }
}

pub fn require_coin_suffix(chain: Chain, raw: &str) -> Result<(), AuthError> {
    // Solana mints may be any valid address. The tagc suffix is optional vanity.
    // EVM coins still have to end in 7a6c because CREATE2 grinding is cheap.
    let ok = if chain.is_evm() {
        raw.ends_with("7a6c")
    } else {
        !raw.is_empty()
    };
    if ok {
        Ok(())
    } else {
        Err(AuthError::BadSuffix)
    }
}

fn parse_solana(raw: &str) -> Result<ParsedAddress, AuthError> {
    let bytes = bs58::decode(raw)
        .into_vec()
        .map_err(|_| AuthError::BadAddress)?;
    if bytes.len() != 32 {
        return Err(AuthError::BadAddress);
    }
    let mut wire = [0u8; 32];
    wire.copy_from_slice(&bytes);
    let canonical = bs58::encode(wire).into_string();
    if canonical != raw {
        return Err(AuthError::BadAddress);
    }
    Ok(ParsedAddress {
        wire,
        login_display: canonical.clone(),
        canonical,
    })
}

fn parse_evm(raw: &str) -> Result<ParsedAddress, AuthError> {
    let hex_body = raw
        .strip_prefix("0x")
        .or_else(|| raw.strip_prefix("0X"))
        .unwrap_or(raw);
    if hex_body.len() != 40 || !hex_body.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AuthError::BadAddress);
    }
    let mut addr = [0u8; 20];
    let bytes = hex_body.as_bytes();
    for i in 0..20 {
        addr[i] = hex_nibble(bytes[i * 2])? << 4 | hex_nibble(bytes[i * 2 + 1])?;
    }
    let mut wire = [0u8; 32];
    wire[12..].copy_from_slice(&addr);
    let canonical = format!("0x{}", hex_encode(&addr));
    let login_display = eip55(&addr);
    Ok(ParsedAddress {
        wire,
        canonical,
        login_display,
    })
}

fn hex_nibble(b: u8) -> Result<u8, AuthError> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(AuthError::BadAddress),
    }
}

/// EIP-55 checksum, `0x` plus mixed-case hex.
pub fn eip55(addr: &[u8; 20]) -> String {
    let lower = hex_encode(addr);
    let hash = keccak256(lower.as_bytes());
    let mut out = String::with_capacity(42);
    out.push_str("0x");
    for (i, ch) in lower.chars().enumerate() {
        let nibble = if i % 2 == 0 {
            hash[i / 2] >> 4
        } else {
            hash[i / 2] & 0x0f
        };
        if ch.is_ascii_alphabetic() && nibble >= 8 {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eip55_known_vector() {
        let raw = "5aaeb6053f3e94c9b9a09f33669435e7ef1beaed";
        let mut addr = [0u8; 20];
        for i in 0..20 {
            addr[i] = u8::from_str_radix(&raw[i * 2..i * 2 + 2], 16).unwrap();
        }
        assert_eq!(eip55(&addr), "0x5aAeb6053F3E94C9b9A09f33669435E7Ef1BeAed");
    }

    #[test]
    fn suffix_is_case_sensitive() {
        assert!(require_coin_suffix(Chain::Solana, "xxxtagc").is_ok());
        assert!(require_coin_suffix(Chain::Solana, "xxxTAGC").is_ok());
        assert!(require_coin_suffix(Chain::Solana, "xxxxtagC").is_ok());
        assert!(require_coin_suffix(Chain::Solana, "").is_err());
        assert!(require_coin_suffix(Chain::Robinhood, "0xabc7a6c").is_ok());
        assert!(require_coin_suffix(Chain::Robinhood, "0xabc7A6C").is_err());
        assert!(require_coin_suffix(Chain::Robinhood, "0xabc7a6d").is_err());
        assert!(require_coin_suffix(Chain::Bsc, "0xabc7a6c").is_ok());
        assert!(require_coin_suffix(Chain::Base, "0xabc7a6c").is_ok());
    }

    #[test]
    fn api_names_reject_numeric_and_caip_spellings() {
        assert_eq!(Chain::parse("bsc").unwrap(), Chain::Bsc);
        assert_eq!(Chain::parse("bsc-testnet").unwrap().api_name(), "bsc-testnet");
        assert_eq!(Chain::parse("base-sepolia").unwrap().evm_chain_id(), Some(84532));
        assert!(Chain::parse("56").is_err());
        assert!(Chain::parse("eip155:56").is_err());
        assert!(Chain::parse("eip155:4663").is_err());
        assert_eq!(Chain::Robinhood.login_chain_id(SolanaCluster::Localnet), "4663");
        assert_eq!(Chain::Bsc.login_chain_id(SolanaCluster::Localnet), "eip155:56");
        assert_eq!(Chain::Base.auth_chain_id(SolanaCluster::Localnet), "eip155:8453");
        assert_eq!(Chain::from_evm_id(97).unwrap().api_name(), "bsc-testnet");
        assert!(Chain::from_evm_id(1).is_none());
        assert!(!Chain::Solana.is_evm());
        assert!(Chain::BaseSepolia.is_evm());
    }
}
