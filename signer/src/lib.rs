//! Loopback signer for one Tamtry operator key.
//!
//! This crate is a separate process from `tamtry-launch-auth`. The launch
//! server sends the JSON described in `server/src/signer.rs` and
//! `server/src/evm_signer.rs`. This process re-encodes that JSON with
//! `tamtry-message` and signs only when every check in `THREAT_MODEL.md` passes.
//!
//! One process, one chain, one key. Solana and EVM do not share a key.

#![forbid(unsafe_code)]

mod config;
mod engine;
mod http;
mod key;
mod nonce;

pub use config::{bind_allowed, load_config, Config, StartupError};
pub use engine::{bearer_ok, token_hash, Engine};
pub use http::{serve, HttpResponse};
pub use key::{load_key_file, load_key_hex, KeyError, OperatorKey, Scheme};
pub use nonce::NonceLog;

#[cfg(test)]
mod tests;
