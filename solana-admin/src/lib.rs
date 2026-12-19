//! Admin instructions for the Tamtry Solana program.
//!
//! The library builds the same account lists the on-chain program expects.
//! The `tamtry-solana-admin` binary signs and submits them. It never deploys
//! a program, and it refuses a mainnet RPC unless `--allow-mainnet` is set.
//!
//! Instruction and account layout follow `programs/tamtry-solana/src/lib.rs`.

#![forbid(unsafe_code)]

mod args;
mod decode;
mod ix;
mod rpc_url;

pub use args::{parse_args, Action, Parsed, SendMode, UsageError, WriteCommand, HELP};
pub use decode::{decode_config, decode_quote, ConfigView, DecodeError, QuoteView};
pub use ix::{
    build_admin_instruction, config_address, program_data_address, quote_address, AdminInstruction,
    AdminParties, BuildError, BuiltInstruction,
};
pub use rpc_url::{is_mainnet_genesis, rpc_url_is_mainnet, validate_rpc_url, MAINNET_GENESIS};

#[cfg(feature = "cli")]
mod cluster;
#[cfg(feature = "cli")]
mod keys;
#[cfg(feature = "cli")]
mod run;

#[cfg(feature = "cli")]
pub use cluster::{Cluster, ClusterError, HttpCluster, Simulation};
#[cfg(feature = "cli")]
pub use keys::{load_keypair, KeyError, LoadedKeys};
#[cfg(feature = "cli")]
pub use run::{execute, Report, RunError};

pub const SYSTEM_PROGRAM: &str = "11111111111111111111111111111111";
pub const BPF_LOADER_UPGRADEABLE: &str = "BPFLoaderUpgradeab1e11111111111111111111111";
