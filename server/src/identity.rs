//! Name and ticker normalization.
//!
//! Matches `coin_identity` in the Solana program: trim the name, require
//! printable ASCII, store it lowercased; ticker is ASCII letters and digits,
//! stored uppercased, length 1..=10. Comparison of launches is on that pair.

use crate::error::AuthError;

pub const MAX_RAW_NAME: usize = 256;
pub const MAX_NAME: usize = 32;
pub const MAX_TICKER: usize = 10;

pub fn normalize_name(raw: &str) -> Result<String, AuthError> {
    if raw.len() > MAX_RAW_NAME {
        return Err(AuthError::BadName);
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_NAME {
        return Err(AuthError::BadName);
    }
    if !trimmed.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return Err(AuthError::BadName);
    }
    Ok(trimmed.to_ascii_lowercase())
}

pub fn normalize_ticker(raw: &str) -> Result<String, AuthError> {
    if raw.is_empty() || raw.len() > MAX_TICKER {
        return Err(AuthError::BadTicker);
    }
    if !raw.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(AuthError::BadTicker);
    }
    Ok(raw.to_ascii_uppercase())
}
