//! Tamtry operator signer.
//!
//! Bind is loopback only. The private key is loaded from
//! `TAMTRY_SIGNER_KEY_FILE` or `TAMTRY_SIGNER_KEY_HEX`, never from argv and
//! never from the config file. `TAMTRY_SIGNER_BEARER` is required.
//!
//! `tamtry-signer pubkey --scheme ed25519|secp256k1` prints the public key
//! and exits. It does not listen.

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use tamtry_signer::{
    bearer_ok, load_config, load_key_file, load_key_hex, serve, token_hash, Engine, NonceLog,
    Scheme, StartupError,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("tamtry-signer: startup failed ({err})");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), StartupError> {
    let mut args = std::env::args();
    let _argv0 = args.next();
    match args.next().as_deref() {
        Some("pubkey") => print_pubkey(&mut args),
        Some(path) => {
            if args.next().is_some() {
                return Err(StartupError::Config);
            }
            listen(Path::new(path))
        }
        None => Err(StartupError::Config),
    }
}

fn print_pubkey(args: &mut std::env::Args) -> Result<(), StartupError> {
    let scheme = match (args.next().as_deref(), args.next().as_deref(), args.next()) {
        (Some("--scheme"), Some("ed25519"), None) => Scheme::Solana,
        (Some("--scheme"), Some("secp256k1"), None) => Scheme::Evm,
        _ => return Err(StartupError::Config),
    };
    let key = load_operator_key(scheme)?;
    let public = key.public_text().map_err(|_| StartupError::Key)?;
    println!("{public}");
    Ok(())
}

fn listen(path: &Path) -> Result<(), StartupError> {
    let config = load_config(path)?;
    let scheme = if config.chain.solana() {
        Scheme::Solana
    } else {
        Scheme::Evm
    };
    let key = load_operator_key(scheme)?;
    let bearer = load_bearer()?;
    let nonces = NonceLog::open(&config.nonce_path)?;
    if let Ok(key_path) = std::env::var("TAMTRY_SIGNER_KEY_FILE") {
        if same_file(Path::new(&key_path), &config.nonce_path) {
            return Err(StartupError::Key);
        }
    }
    let engine = Engine::open(config.clone(), key, bearer, nonces)?;
    let label = engine.chain_label();
    let operator = engine.operator_pubkey();
    let listener = std::net::TcpListener::bind(config.bind).map_err(|_| StartupError::Bind)?;
    let local = listener.local_addr().map_err(|_| StartupError::Bind)?;
    if !tamtry_signer::bind_allowed(local) {
        return Err(StartupError::Bind);
    }
    eprintln!("tamtry-signer: listening on {local}");
    eprintln!("tamtry-signer: chain {label}");
    eprintln!("tamtry-signer: operator {operator}");
    eprintln!("tamtry-signer: loopback only; do not publish this port");
    serve(listener, Arc::new(engine)).map_err(|_| StartupError::Bind)
}

fn load_operator_key(scheme: Scheme) -> Result<tamtry_signer::OperatorKey, StartupError> {
    let file = std::env::var("TAMTRY_SIGNER_KEY_FILE")
        .ok()
        .filter(|v| !v.is_empty());
    let hex = std::env::var("TAMTRY_SIGNER_KEY_HEX")
        .ok()
        .filter(|v| !v.is_empty());
    match (file, hex) {
        (Some(path), None) => load_key_file(Path::new(&path), scheme),
        (None, Some(text)) => load_key_hex(text, scheme),
        _ => Err(StartupError::Key),
    }
}

fn load_bearer() -> Result<[u8; 32], StartupError> {
    let mut token = std::env::var("TAMTRY_SIGNER_BEARER").map_err(|_| StartupError::Bearer)?;
    if !bearer_ok(&token) {
        token.zeroize_local();
        return Err(StartupError::Bearer);
    }
    let hash = token_hash(&token);
    token.zeroize_local();
    Ok(hash)
}

fn same_file(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

trait ZeroizeLocal {
    fn zeroize_local(&mut self);
}

impl ZeroizeLocal for String {
    fn zeroize_local(&mut self) {
        use zeroize::Zeroize;
        self.zeroize();
    }
}
