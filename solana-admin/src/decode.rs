//! Borsh layout of the config and quote accounts.
//!
//! The field order matches `programs/tamtry-solana/src/state.rs`. The eight-byte
//! Anchor account discriminator sits in front.

use sha2::{Digest, Sha256};
use solana_address::Address;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigView {
    pub authority: Address,
    pub operator: Address,
    pub bump: u8,
    pub pending_operator: Address,
    pub pending_operator_at: i64,
    pub paused: bool,
    pub pause_renounced: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteView {
    pub mint: Address,
    pub min_deposit: u64,
    pub enabled: bool,
    pub bump: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    TooShort,
    Discriminator,
    Bool,
    Length,
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooShort => write!(f, "account is shorter than the expected layout"),
            Self::Discriminator => write!(f, "account discriminator does not match"),
            Self::Bool => write!(f, "account bool is not 0 or 1"),
            Self::Length => write!(f, "account has trailing bytes"),
        }
    }
}

impl std::error::Error for DecodeError {}

fn account_discriminator(name: &str) -> [u8; 8] {
    let hash = Sha256::digest(format!("account:{name}").as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&hash[..8]);
    out
}

fn address_at(data: &[u8], at: usize) -> Address {
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&data[at..at + 32]);
    Address::new_from_array(raw)
}

fn bool_at(data: &[u8], at: usize) -> Result<bool, DecodeError> {
    match data[at] {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(DecodeError::Bool),
    }
}

/// Decode a config account. The length is fixed: a longer buffer is refused
/// so a future field cannot be silently ignored.
pub fn decode_config(data: &[u8]) -> Result<ConfigView, DecodeError> {
    const LEN: usize = 8 + 32 + 32 + 1 + 32 + 8 + 1 + 1;
    if data.len() < LEN {
        return Err(DecodeError::TooShort);
    }
    if data.len() != LEN {
        return Err(DecodeError::Length);
    }
    if data[..8] != account_discriminator("Config") {
        return Err(DecodeError::Discriminator);
    }
    let mut at = 8;
    let authority = address_at(data, at);
    at += 32;
    let operator = address_at(data, at);
    at += 32;
    let bump = data[at];
    at += 1;
    let pending_operator = address_at(data, at);
    at += 32;
    let pending_operator_at = i64::from_le_bytes(data[at..at + 8].try_into().expect("8 bytes"));
    at += 8;
    let paused = bool_at(data, at)?;
    at += 1;
    let pause_renounced = bool_at(data, at)?;
    Ok(ConfigView {
        authority,
        operator,
        bump,
        pending_operator,
        pending_operator_at,
        paused,
        pause_renounced,
    })
}

pub fn decode_quote(data: &[u8]) -> Result<QuoteView, DecodeError> {
    const LEN: usize = 8 + 32 + 8 + 1 + 1;
    if data.len() < LEN {
        return Err(DecodeError::TooShort);
    }
    if data.len() != LEN {
        return Err(DecodeError::Length);
    }
    if data[..8] != account_discriminator("QuoteEntry") {
        return Err(DecodeError::Discriminator);
    }
    let mint = address_at(data, 8);
    let min_deposit = u64::from_le_bytes(data[40..48].try_into().expect("8 bytes"));
    let enabled = bool_at(data, 48)?;
    let bump = data[49];
    Ok(QuoteView {
        mint,
        min_deposit,
        enabled,
        bump,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(byte: u8) -> Address {
        let mut raw = [0u8; 32];
        raw[31] = byte;
        Address::new_from_array(raw)
    }

    fn put_address(buf: &mut [u8], at: usize, key: &Address) {
        buf[at..at + 32].copy_from_slice(key.as_ref());
    }

    #[test]
    fn config_round_trip_matches_the_program_offsets() {
        let authority = address(1);
        let operator = address(2);
        let pending = address(3);
        let mut data = vec![0u8; 8 + 32 + 32 + 1 + 32 + 8 + 1 + 1];
        data[..8].copy_from_slice(&account_discriminator("Config"));
        put_address(&mut data, 8, &authority);
        put_address(&mut data, 40, &operator);
        data[72] = 253;
        put_address(&mut data, 73, &pending);
        data[105..113].copy_from_slice(&1_700_000_000i64.to_le_bytes());
        data[113] = 1;
        data[114] = 0;
        // The program test uses this same offset for the pause flags.
        assert_eq!(8 + 32 + 32 + 1 + 32 + 8, 113);

        let view = decode_config(&data).unwrap();
        assert_eq!(view.authority, authority);
        assert_eq!(view.operator, operator);
        assert_eq!(view.bump, 253);
        assert_eq!(view.pending_operator, pending);
        assert_eq!(view.pending_operator_at, 1_700_000_000);
        assert!(view.paused);
        assert!(!view.pause_renounced);
    }

    #[test]
    fn config_rejects_a_bad_discriminator_and_a_bad_bool() {
        let mut data = vec![0u8; 115];
        assert_eq!(decode_config(&data), Err(DecodeError::Discriminator));
        data[..8].copy_from_slice(&account_discriminator("Config"));
        data[113] = 2;
        assert_eq!(decode_config(&data), Err(DecodeError::Bool));
        data[113] = 0;
        data.push(0);
        assert_eq!(decode_config(&data), Err(DecodeError::Length));
        assert_eq!(decode_config(&data[..10]), Err(DecodeError::TooShort));
    }

    #[test]
    fn quote_round_trip() {
        let mint = address(9);
        let mut data = vec![0u8; 50];
        data[..8].copy_from_slice(&account_discriminator("QuoteEntry"));
        put_address(&mut data, 8, &mint);
        data[40..48].copy_from_slice(&42u64.to_le_bytes());
        data[48] = 1;
        data[49] = 251;
        let view = decode_quote(&data).unwrap();
        assert_eq!(view.mint, mint);
        assert_eq!(view.min_deposit, 42);
        assert!(view.enabled);
        assert_eq!(view.bump, 251);
    }
}
