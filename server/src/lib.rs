//! Tamtry launch authorization.
//!
//! The binary speaks HTTP and holds no operator private key. Tests may build
//! an ephemeral ed25519 or secp256k1 key in memory; those types are compiled
//! only for tests.

#![forbid(unsafe_code)]

mod address;
mod challenge;
mod config;
mod error;
mod evm_signer;
mod http_api;
mod identity;
mod nonce_log;
mod service;
mod signer;
mod store;
mod util;

pub use config::{load_settings, EnvOverlay, EvmChainConfig, EvmQuote, EvmRemote, ServiceConfig};
pub use error::AuthError;
pub use http_api::{handle_request, log_line, serve, HttpResponse};
pub use service::{
    Authorization, ChainWatcher, ChallengeInput, ChallengeIssued, Clock, ConfirmRequest,
    LaunchInput, LaunchService, NonceSource, OsNonce, SystemClock,
};
pub use evm_signer::{address20, EvmOperatorSigner, EvmRemoteSigner, EvmSignRequest};
pub use signer::{OperatorSigner, RemoteSigner, SignFields};

#[cfg(test)]
mod tests;
