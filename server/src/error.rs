//! Failures inside the server.
//!
//! `Display` is the generic client code. The variant is for tests and metrics
//! that never leave the process. HTTP responses use [`AuthError::client_code`]
//! only.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthError {
    BadRequest,
    BadName,
    BadTicker,
    BadChain,
    BadAddress,
    BadSuffix,
    BadSupply,
    BadDeposit,
    QuoteNotAllowed,
    NameCooldown,
    NameReserved,
    ReservationCap,
    ChallengeCap,
    RateLimited,
    Unauthorized,
    ChallengeExpired,
    ChallengeUsed,
    ChallengeMismatch,
    BadSignature,
    SignerUnavailable,
    NonceReuse,
    Store,
    Rng,
    Clock,
    PayloadTooLarge,
    ConfirmMismatch,
    ConfirmWindow,
    Unavailable,
    OriginDenied,
}

impl AuthError {
    pub fn status(self) -> u16 {
        match self {
            Self::PayloadTooLarge => 413,
            Self::RateLimited => 429,
            Self::Unauthorized
            | Self::ChallengeExpired
            | Self::ChallengeUsed
            | Self::ChallengeMismatch
            | Self::BadSignature => 401,
            Self::SignerUnavailable | Self::Store | Self::Rng | Self::Unavailable | Self::Clock => {
                503
            }
            Self::BadRequest
            | Self::BadName
            | Self::BadTicker
            | Self::BadChain
            | Self::BadAddress
            | Self::BadSupply
            | Self::BadDeposit
            | Self::ConfirmWindow => 400,
            Self::BadSuffix
            | Self::QuoteNotAllowed
            | Self::NameCooldown
            | Self::NameReserved
            | Self::ReservationCap
            | Self::ChallengeCap
            | Self::ConfirmMismatch
            | Self::OriginDenied
            | Self::NonceReuse => 403,
        }
    }

    /// Stable, non-descriptive code returned to clients and written to logs.
    pub fn client_code(self) -> &'static str {
        match self.status() {
            413 => "payload_too_large",
            429 => "rate_limited",
            401 => "unauthorized",
            503 => "unavailable",
            400 => "bad_request",
            _ => "forbidden",
        }
    }

    pub fn client_body(self) -> Vec<u8> {
        format!("{{\"error\":\"{}\"}}\n", self.client_code()).into_bytes()
    }
}

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.client_code())
    }
}

impl std::error::Error for AuthError {}
