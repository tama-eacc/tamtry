//! Tamtry launch authorization server.
//!
//! TLS stops at the reverse proxy. This process listens for plain HTTP on the
//! configured bind address and must not be reachable from the public internet.
//! The operator key stays in the remote signer. Bearer credentials are read
//! from the environment, never from the config file.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use tamtry_launch_auth::{
    address20, load_settings, serve, EnvOverlay, EvmRemoteSigner, LaunchService, OsNonce,
    RemoteSigner, SystemClock,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(kind) => {
            eprintln!("tamtry-launch-auth: startup failed ({kind})");
            ExitCode::from(1)
        }
    }
}

fn run() -> Result<(), &'static str> {
    let mut args = std::env::args();
    let _argv0 = args.next();
    let path = args.next().ok_or("usage")?;
    if args.next().is_some() {
        return Err("usage");
    }
    let loaded =
        load_settings(Path::new(&path), &EnvOverlay::from_process()).map_err(startup_class)?;
    let timeout = loaded.service.limits.signer_timeout;
    let signer = RemoteSigner::connect(
        &loaded.signer_url,
        loaded.signer_bearer,
        loaded.operator,
        timeout,
        loaded.service.solana_cluster.chain_id(),
    )
    .map_err(|_| "signer")?;
    let mut evm: BTreeMap<u64, Box<dyn tamtry_launch_auth::EvmOperatorSigner>> = BTreeMap::new();
    for (id, remote) in loaded.evm_signers {
        let configured = loaded.service.evm.get(&id).ok_or("config")?;
        let factory = address20(&configured.program).ok_or("config")?;
        let mut quotes = Vec::new();
        for quote in &configured.quotes {
            quotes.push(address20(&quote.wire).ok_or("config")?);
        }
        let signer = EvmRemoteSigner::connect(
            remote.chain_id,
            &remote.signer_url,
            remote.bearer,
            remote.operator,
            factory,
            quotes,
            timeout,
        )
        .map_err(|_| "signer")?;
        evm.insert(id, Box::new(signer));
    }
    let service = LaunchService::open(
        loaded.service,
        Box::new(signer),
        evm,
        Arc::new(SystemClock),
        Box::new(OsNonce),
        Some(loaded.store_path),
    )
    .map_err(startup_class)?;
    let listener = std::net::TcpListener::bind(loaded.bind).map_err(|_| "bind")?;
    eprintln!("tamtry-launch-auth: listening");
    eprintln!("tamtry-launch-auth: terminate TLS at the reverse proxy; this port is plain HTTP");
    serve(listener, Arc::new(service)).map_err(|_| "bind")
}

fn startup_class(err: tamtry_launch_auth::AuthError) -> &'static str {
    match err {
        tamtry_launch_auth::AuthError::Store => "store",
        tamtry_launch_auth::AuthError::SignerUnavailable
        | tamtry_launch_auth::AuthError::Unavailable => "signer",
        _ => "config",
    }
}
