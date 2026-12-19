//! Tamtry Solana admin CLI.
//!
//! Signs `init`, `set_quote`, pause controls, and operator rotation for the
//! deployed program. Pass `--dry-run` to print and simulate, or `--send` to
//! submit. There is no default RPC and no default program id. A mainnet RPC
//! is refused unless `--allow-mainnet` is passed. Key files are read from
//! the paths you pass and are never written.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use tamtry_solana_admin::{
    execute, load_keypair, parse_args, rpc_url_is_mainnet, Action, HttpCluster, KeyError,
    LoadedKeys, RunError, UsageError, HELP,
};

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("tamtry-solana-admin: {err}");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<ExitCode, RunFailure> {
    let parsed = match parse_args(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(UsageError::Help) => {
            print!("{HELP}");
            return Ok(ExitCode::SUCCESS);
        }
        Err(err) => return Err(RunFailure::Usage(err)),
    };
    if rpc_url_is_mainnet(&parsed.rpc_url) && !parsed.allow_mainnet {
        return Err(RunFailure::Mainnet);
    }
    let keys = match &parsed.action {
        Action::Status { .. } => None,
        Action::Write {
            keypair,
            upgrade_authority,
            ..
        } => {
            let fee_payer = load_keypair(keypair).map_err(RunFailure::Key)?;
            let upgrade = match upgrade_authority {
                Some(path) => Some(load_keypair(path).map_err(RunFailure::Key)?),
                None => None,
            };
            Some(LoadedKeys::from_keypairs(fee_payer, upgrade))
        }
    };
    let cluster = HttpCluster::new(&parsed.rpc_url);
    let report = execute(&parsed, keys.as_ref(), &cluster).map_err(RunFailure::Run)?;
    print!("{}", report.text);
    if report.ok {
        Ok(ExitCode::SUCCESS)
    } else {
        eprintln!("tamtry-solana-admin: the transaction was not submitted");
        Ok(ExitCode::from(1))
    }
}

enum RunFailure {
    Usage(UsageError),
    Mainnet,
    Key(KeyError),
    Run(RunError),
}

impl std::fmt::Display for RunFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(err) => write!(f, "{err}"),
            Self::Mainnet => write!(
                f,
                "refusing a mainnet RPC. Pass --allow-mainnet to use mainnet-beta"
            ),
            Self::Key(err) => write!(f, "{err}"),
            Self::Run(err) => write!(f, "{err}"),
        }
    }
}
