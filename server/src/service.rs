//! Launch authorization.
//!
//! A creator first takes a challenge bound to one launch, signs it with the
//! creator wallet, then submits that signature. Only then does the server
//! reserve the normalized name and ask the operator signer for a signature.
//!
//! [`ChainWatcher`] is the hook a chain watcher (not shipped here) calls after
//! a launch transaction is confirmed. Pending reservations last until the
//! operator signature expires (10 minutes). A confirmed launch blocks the same
//! normalized name on every chain for 60 minutes.

use crate::address::{parse_address, require_coin_suffix, Chain};
use crate::challenge::{commitment, decode_creator_signature, login_message, verify_creator};
use crate::config::{Limits, ServiceConfig};
use crate::error::AuthError;
use crate::evm_signer::{
    address20, launch_from_request, server_expiry_ok, verify_secp256k1, EvmOperatorSigner,
    EvmSignRequest, EVM_SCHEME,
};
use crate::nonce_log::IssuedNonceLog;
use crate::signer::{OperatorSigner, SignFields};
use crate::store::{ChallengeRec, Memory, ReservationRec};
use crate::util::{hex_encode, ip_key, lock, unix_to_rfc3339};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tamtry_message::{
    authorization_hash, canonical_message, eip712_digest, parse_uint256_decimal, uint256_decimal,
    uint256_from_u64, uint256_is_zero, DOMAIN, MESSAGE_VERSION,
};

pub const MIN_WHOLE_SUPPLY: u64 = 1_000_000;
pub const MAX_WHOLE_SUPPLY: u64 = 1_000_000_000_000;

/// Pair deposit. Solana values fit in `u64`. EVM values are uint256 base
/// units, carried as a canonical decimal string. The server does not scale
/// by token decimals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairDeposit {
    decimal: String,
    be: [u8; 32],
}

impl PairDeposit {
    pub fn from_u64(value: u64) -> Self {
        Self {
            decimal: value.to_string(),
            be: uint256_from_u64(value),
        }
    }

    pub fn parse_decimal(raw: &str) -> Result<Self, AuthError> {
        let be = parse_uint256_decimal(raw).ok_or(AuthError::BadDeposit)?;
        let decimal = uint256_decimal(&be);
        if decimal != raw {
            return Err(AuthError::BadDeposit);
        }
        Ok(Self { decimal, be })
    }

    pub fn decimal(&self) -> &str {
        &self.decimal
    }

    pub fn be(&self) -> &[u8; 32] {
        &self.be
    }

    pub fn is_zero(&self) -> bool {
        uint256_is_zero(&self.be)
    }

    pub fn as_u64(&self) -> Option<u64> {
        if self.be[..24].iter().any(|byte| *byte != 0) {
            return None;
        }
        let mut low = [0u8; 8];
        low.copy_from_slice(&self.be[24..]);
        Some(u64::from_be_bytes(low))
    }
}

pub trait Clock: Send + Sync {
    fn unix_seconds(&self) -> Result<i64, AuthError>;
}

pub struct SystemClock;

#[cfg(test)]
pub struct ManualClock(std::sync::atomic::AtomicI64);

#[cfg(test)]
impl ManualClock {
    pub fn new(now: i64) -> Arc<Self> {
        Arc::new(Self(std::sync::atomic::AtomicI64::new(now)))
    }

    pub fn set(&self, now: i64) {
        self.0.store(now, std::sync::atomic::Ordering::Relaxed);
    }
}

#[cfg(test)]
impl Clock for ManualClock {
    fn unix_seconds(&self) -> Result<i64, AuthError> {
        Ok(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
}

impl Clock for SystemClock {
    fn unix_seconds(&self) -> Result<i64, AuthError> {
        let dur = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| AuthError::Clock)?;
        i64::try_from(dur.as_secs()).map_err(|_| AuthError::Clock)
    }
}

pub trait NonceSource: Send + Sync {
    fn next(&self) -> Result<[u8; 32], AuthError>;
}

pub struct OsNonce;

impl NonceSource for OsNonce {
    fn next(&self) -> Result<[u8; 32], AuthError> {
        let mut nonce = [0u8; 32];
        getrandom::getrandom(&mut nonce).map_err(|_| AuthError::Rng)?;
        Ok(nonce)
    }
}

#[derive(Debug, Clone)]
pub struct ChallengeInput {
    pub chain: String,
    pub creator: String,
    pub coin: String,
    pub pair_asset: String,
    pub name: String,
    pub ticker: String,
    pub supply: u64,
    pub pair_deposit: PairDeposit,
    pub metadata_uri: String,
}

#[derive(Debug, serde::Serialize)]
pub struct ChallengeIssued {
    pub nonce: String,
    pub message: String,
    pub expires_at: i64,
}

#[derive(Debug)]
pub struct LaunchInput {
    pub chain: String,
    pub creator: String,
    pub coin: String,
    pub pair_asset: String,
    pub name: String,
    pub ticker: String,
    pub supply: u64,
    pub pair_deposit: PairDeposit,
    pub challenge_nonce: String,
    pub creator_signature: String,
}

#[derive(Debug, serde::Serialize)]
pub struct SolanaAuthorization {
    pub chain: String,
    pub name: String,
    pub ticker: String,
    pub expiry: i64,
    pub nonce_hex: String,
    pub message_hex: String,
    pub signature_hex: String,
    pub operator_pubkey_hex: String,
}

#[derive(Debug, serde::Serialize)]
pub struct EvmAuthorization {
    pub chain: String,
    pub scheme: String,
    pub name: String,
    pub ticker: String,
    pub expiry: i64,
    pub nonce_hex: String,
    pub signature_hex: String,
    pub operator: String,
    pub digest_hex: String,
    pub factory: String,
    pub creator: String,
    pub coin: String,
    pub pair_asset: String,
    pub supply: u64,
    pub pair_deposit: String,
    pub nonce: String,
}

#[derive(Debug, serde::Serialize)]
#[serde(untagged)]
pub enum Authorization {
    Solana(SolanaAuthorization),
    Evm(EvmAuthorization),
}

impl Authorization {
    pub fn expiry(&self) -> i64 {
        match self {
            Self::Solana(auth) => auth.expiry,
            Self::Evm(auth) => auth.expiry,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfirmRequest {
    pub chain: String,
    pub name: String,
    pub ticker: String,
    pub coin: String,
    pub confirmed_at: Option<i64>,
}

/// Fed by a chain watcher after a launch is in a block. No watcher ships here.
pub trait ChainWatcher {
    fn mark_confirmed(&self, report: ConfirmRequest) -> Result<(), AuthError>;
}

struct Prepared {
    chain: Chain,
    creator: crate::address::ParsedAddress,
    coin: crate::address::ParsedAddress,
    pair: crate::address::ParsedAddress,
    name: String,
    ticker: String,
    supply: u64,
    deposit: PairDeposit,
}

pub struct LaunchService {
    memory: Mutex<Memory>,
    signer: Box<dyn OperatorSigner>,
    evm: BTreeMap<u64, Box<dyn EvmOperatorSigner>>,
    clock: Arc<dyn Clock>,
    nonces: Box<dyn NonceSource>,
    cfg: ServiceConfig,
    store_path: Option<PathBuf>,
    issued: Mutex<IssuedNonceLog>,
}

impl LaunchService {
    pub fn open(
        cfg: ServiceConfig,
        signer: Box<dyn OperatorSigner>,
        evm: BTreeMap<u64, Box<dyn EvmOperatorSigner>>,
        clock: Arc<dyn Clock>,
        nonces: Box<dyn NonceSource>,
        store_path: Option<PathBuf>,
    ) -> Result<Self, AuthError> {
        for (id, evm) in &evm {
            let configured = cfg.evm.get(id).ok_or(AuthError::SignerUnavailable)?;
            let factory = address20(&configured.program).ok_or(AuthError::SignerUnavailable)?;
            if evm.chain_id() != *id || evm.factory() != factory {
                return Err(AuthError::SignerUnavailable);
            }
        }
        let memory = match &store_path {
            Some(path) => load_store(path)?,
            None => Memory::default(),
        };
        let issued = IssuedNonceLog::open(&cfg.issued_nonce_path)?;
        Ok(Self {
            memory: Mutex::new(memory),
            signer,
            evm,
            clock,
            nonces,
            cfg,
            store_path,
            issued: Mutex::new(issued),
        })
    }

    /// Persist an authorization nonce before the signer is asked.
    /// Challenge nonces are not recorded here. They are not signed.
    fn remember_issued(&self, nonce: &[u8; 32]) -> Result<(), AuthError> {
        let mut log = self.issued.lock().map_err(|_| AuthError::Store)?;
        if let Some(cap) = self.cfg.limits.max_authorizations {
            if log.len() >= cap as usize {
                return Err(AuthError::Unavailable);
            }
        }
        log.remember(nonce)
    }

    pub fn limits(&self) -> &Limits {
        &self.cfg.limits
    }

    pub fn origins(&self) -> &[String] {
        &self.cfg.origins
    }

    pub fn trusted_proxy(&self) -> Option<std::net::IpAddr> {
        self.cfg.trusted_proxy
    }

    pub fn watcher(&self) -> Option<&[u8; 32]> {
        self.cfg.watcher.as_ref()
    }

    pub fn body_max(&self) -> usize {
        self.cfg.limits.body_max_bytes
    }

    pub fn read_timeout(&self) -> std::time::Duration {
        self.cfg.limits.read_timeout
    }

    /// Count one request against the per-IP limit. Bad and unauthenticated
    /// calls use this so they share a bucket with launches.
    pub fn observe_ip(&self, peer: IpAddr) -> Result<(), AuthError> {
        let now = self.clock.unix_seconds()?;
        let key = ip_key(peer);
        self.commit(|mem| mem.hit_ip(&key, now, &self.cfg.limits))
    }

    pub fn challenge(
        &self,
        input: ChallengeInput,
        peer: IpAddr,
    ) -> Result<ChallengeIssued, AuthError> {
        let now = self.clock.unix_seconds()?;
        let ip = ip_key(peer);
        self.commit(|mem| mem.hit_ip(&ip, now, &self.cfg.limits))?;
        let prepared = prepare(&self.cfg, &input_as_launch(&input))?;
        let issued_at = unix_to_rfc3339(now)?;
        let expires_at = now
            .checked_add(self.cfg.limits.challenge_ttl_secs)
            .ok_or(AuthError::Clock)?;
        let expiration = unix_to_rfc3339(expires_at)?;
        let metadata_uri = check_metadata_uri(&input.metadata_uri)?;
        let deposit_bytes = deposit_commitment_bytes(prepared.chain, &prepared.deposit)?;
        let commit = commitment(
            prepared.chain,
            self.cfg.solana_cluster,
            &prepared.creator.wire,
            &prepared.coin.wire,
            &prepared.pair.wire,
            &prepared.name,
            &prepared.ticker,
            prepared.supply,
            &deposit_bytes,
            &metadata_uri,
        );
        let nonce = self.nonces.next()?;
        let nonce_hex = hex_encode(&nonce);
        let message = login_message(
            prepared.chain,
            self.cfg.solana_cluster,
            &prepared.creator.login_display,
            &self.cfg.domain,
            &self.cfg.uri,
            &nonce_hex,
            &issued_at,
            &expiration,
            &commit,
        );
        if message.len() > 2048 || message.bytes().any(|b| b == b'\r' || b == 0) {
            return Err(AuthError::BadRequest);
        }
        let rec = ChallengeRec {
            chain: prepared.chain,
            creator_hex: hex_encode(&prepared.creator.wire),
            coin_hex: hex_encode(&prepared.coin.wire),
            pair_hex: hex_encode(&prepared.pair.wire),
            name: prepared.name,
            ticker: prepared.ticker,
            supply: prepared.supply,
            deposit: prepared.deposit.decimal().to_string(),
            metadata_uri: metadata_uri.clone(),
            message: message.clone(),
            expiry: expires_at,
            used: false,
            ip_key: ip,
        };
        self.commit(|mem| mem.insert_challenge(nonce_hex.clone(), rec, &self.cfg.limits, now))?;
        Ok(ChallengeIssued {
            nonce: nonce_hex,
            message,
            expires_at,
        })
    }

    pub fn authorize(&self, input: LaunchInput, peer: IpAddr) -> Result<Authorization, AuthError> {
        let now = self.clock.unix_seconds()?;
        let ip = ip_key(peer);
        self.commit(|mem| mem.hit_ip(&ip, now, &self.cfg.limits))?;
        let prepared = prepare(&self.cfg, &input)?;
        if input.challenge_nonce.len() != 64
            || !input.challenge_nonce.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(AuthError::Unauthorized);
        }
        let signature = decode_creator_signature(prepared.chain, &input.creator_signature)?;
        let (stored_message, metadata_uri) = {
            let mem = lock(&self.memory);
            let message = mem
                .challenge_message(&input.challenge_nonce)
                .ok_or(AuthError::Unauthorized)?;
            let uri = mem
                .challenge_uri(&input.challenge_nonce)
                .ok_or(AuthError::Unauthorized)?;
            (message, uri)
        };
        let metadata_uri = check_metadata_uri(&metadata_uri)?;
        verify_creator(
            prepared.chain,
            &prepared.creator.wire,
            &stored_message,
            &signature,
        )?;
        let nonce = self.nonces.next()?;
        let reserved = self.commit(|mem| {
            mem.begin(
                now,
                &self.cfg.limits,
                nonce,
                &input.challenge_nonce,
                prepared.chain,
                &hex_encode(&prepared.creator.wire),
                &hex_encode(&prepared.coin.wire),
                &hex_encode(&prepared.pair.wire),
                &prepared.name,
                &prepared.ticker,
                prepared.supply,
                prepared.deposit.decimal(),
            )
        });
        let reserved = reserved?;
        let mut nonce_bytes = [0u8; 32];
        match crate::util::hex_decode(&reserved.nonce_hex) {
            Ok(bytes) if bytes.len() == 32 => nonce_bytes.copy_from_slice(&bytes),
            _ => return Err(AuthError::Store),
        }
        if prepared.chain.is_evm() {
            self.finish_evm(now, prepared, reserved, nonce_bytes, &metadata_uri)
        } else {
            self.finish_solana(prepared, reserved, nonce_bytes, &metadata_uri)
        }
    }

    fn release(&self, name: &str, ticker: &str) {
        let _ = self.commit(|mem| {
            mem.rollback(name, ticker);
            Ok(())
        });
    }

    fn finish_solana(
        &self,
        prepared: Prepared,
        reserved: ReservationRec,
        nonce_bytes: [u8; 32],
        metadata_uri: &str,
    ) -> Result<Authorization, AuthError> {
        let Some(deposit) = prepared.deposit.as_u64() else {
            self.release(&prepared.name, &prepared.ticker);
            return Err(AuthError::BadDeposit);
        };
        let Ok(program) = program_of(&self.cfg, prepared.chain) else {
            self.release(&prepared.name, &prepared.ticker);
            return Err(AuthError::SignerUnavailable);
        };
        let message = canonical_message(
            prepared.chain.auth_chain_id(self.cfg.solana_cluster),
            &program,
            &prepared.creator.wire,
            &prepared.coin.wire,
            &prepared.pair.wire,
            &prepared.name,
            &prepared.ticker,
            metadata_uri,
            prepared.supply,
            deposit,
            reserved.expiry,
            &nonce_bytes,
        );
        let fields = SignFields {
            domain: String::from_utf8_lossy(DOMAIN).into_owned(),
            version: MESSAGE_VERSION,
            chain_id: prepared
                .chain
                .auth_chain_id(self.cfg.solana_cluster)
                .to_string(),
            metadata_uri: metadata_uri.to_string(),
            program_hex: hex_encode(&program),
            creator_hex: hex_encode(&prepared.creator.wire),
            coin_hex: hex_encode(&prepared.coin.wire),
            pair_hex: hex_encode(&prepared.pair.wire),
            name: prepared.name.clone(),
            ticker: prepared.ticker.clone(),
            supply: prepared.supply,
            pair_deposit: deposit,
            expiry: reserved.expiry,
            nonce_hex: reserved.nonce_hex.clone(),
            coin_display: prepared.coin.canonical.clone(),
        };
        let payload = authorization_hash(&message);
        if let Err(err) = self.remember_issued(&nonce_bytes) {
            self.release(&prepared.name, &prepared.ticker);
            return Err(err);
        }
        let signature = match self.signer.sign(&payload, &fields) {
            Ok(sig) => sig,
            Err(err) => {
                self.release(&prepared.name, &prepared.ticker);
                return Err(err);
            }
        };
        if !crate::signer::verify_ed25519(&self.signer.public_key(), &payload, &signature) {
            self.release(&prepared.name, &prepared.ticker);
            return Err(AuthError::SignerUnavailable);
        }
        Ok(Authorization::Solana(SolanaAuthorization {
            chain: prepared.chain.api_name().to_string(),
            name: prepared.name,
            ticker: prepared.ticker,
            expiry: reserved.expiry,
            nonce_hex: reserved.nonce_hex,
            message_hex: hex_encode(&message),
            signature_hex: hex_encode(&signature),
            operator_pubkey_hex: hex_encode(&self.signer.public_key()),
        }))
    }

    fn finish_evm(
        &self,
        now: i64,
        prepared: Prepared,
        reserved: ReservationRec,
        nonce_bytes: [u8; 32],
        metadata_uri: &str,
    ) -> Result<Authorization, AuthError> {
        let Some(chain_id) = prepared.chain.evm_chain_id() else {
            self.release(&prepared.name, &prepared.ticker);
            return Err(AuthError::BadChain);
        };
        let Some(evm) = self.evm.get(&chain_id) else {
            self.release(&prepared.name, &prepared.ticker);
            return Err(AuthError::SignerUnavailable);
        };
        let fail = |this: &Self, err: AuthError| -> Result<Authorization, AuthError> {
            this.release(&prepared.name, &prepared.ticker);
            Err(err)
        };
        if !server_expiry_ok(now, reserved.expiry) {
            return fail(self, AuthError::SignerUnavailable);
        }
        let program = match program_of(&self.cfg, prepared.chain) {
            Ok(program) => program,
            Err(err) => return fail(self, err),
        };
        let Some(factory) = address20(&program) else {
            return fail(self, AuthError::SignerUnavailable);
        };
        if evm.chain_id() != chain_id || evm.factory() != factory {
            return fail(self, AuthError::SignerUnavailable);
        }
        let (Some(creator), Some(coin), Some(pair)) = (
            address20(&prepared.creator.wire),
            address20(&prepared.coin.wire),
            address20(&prepared.pair.wire),
        ) else {
            return fail(self, AuthError::SignerUnavailable);
        };
        let request = EvmSignRequest {
            chain_id,
            verifying_contract: factory,
            creator,
            coin,
            pair,
            name: prepared.name.clone(),
            ticker: prepared.ticker.clone(),
            supply: prepared.supply,
            pair_deposit: *prepared.deposit.be(),
            pair_deposit_dec: prepared.deposit.decimal().to_string(),
            expiry: reserved.expiry,
            nonce: nonce_bytes,
            metadata_uri: metadata_uri.to_string(),
            coin_display: prepared.coin.canonical.clone(),
        };
        let launch = match launch_from_request(&request) {
            Ok(launch) => launch,
            Err(err) => return fail(self, err),
        };
        let digest = eip712_digest(&launch);
        if let Err(err) = self.remember_issued(&nonce_bytes) {
            return fail(self, err);
        }
        let signature = match evm.sign(&digest, &request, now) {
            Ok(signature) => signature,
            Err(err) => return fail(self, err),
        };
        if !verify_secp256k1(&evm.operator(), &digest, &signature) {
            return fail(self, AuthError::SignerUnavailable);
        }
        Ok(Authorization::Evm(EvmAuthorization {
            chain: prepared.chain.api_name().to_string(),
            scheme: EVM_SCHEME.to_string(),
            name: prepared.name,
            ticker: prepared.ticker,
            expiry: reserved.expiry,
            nonce_hex: reserved.nonce_hex.clone(),
            signature_hex: hex_encode(&signature),
            operator: format!("0x{}", hex_encode(&evm.operator())),
            digest_hex: hex_encode(&digest),
            factory: format!("0x{}", hex_encode(&factory)),
            creator: format!("0x{}", hex_encode(&creator)),
            coin: prepared.coin.canonical,
            pair_asset: format!("0x{}", hex_encode(&pair)),
            supply: prepared.supply,
            pair_deposit: prepared.deposit.decimal().to_string(),
            nonce: format!("0x{}", hex_encode(&nonce_bytes)),
        }))
    }

    pub fn confirm(&self, report: ConfirmRequest) -> Result<(), AuthError> {
        let now = self.clock.unix_seconds()?;
        let chain = Chain::parse(&report.chain)?;
        let name = crate::identity::normalize_name(&report.name)?;
        let ticker = crate::identity::normalize_ticker(&report.ticker)?;
        require_coin_suffix(chain, &report.coin)?;
        let coin = parse_address(chain, &report.coin)?;
        let confirmed_at = report.confirmed_at.unwrap_or(now);
        self.commit(|mem| {
            mem.confirm(
                now,
                chain,
                &name,
                &ticker,
                &hex_encode(&coin.wire),
                confirmed_at,
            )
        })
    }

    fn commit<T>(
        &self,
        f: impl FnOnce(&mut Memory) -> Result<T, AuthError>,
    ) -> Result<T, AuthError> {
        let mut mem = lock(&self.memory);
        let snapshot = mem.clone();
        let result = f(&mut mem);
        if let Some(path) = &self.store_path {
            if let Err(err) = save_store(path, &mem) {
                *mem = snapshot;
                return Err(err);
            }
        }
        result
    }
}

impl ChainWatcher for LaunchService {
    fn mark_confirmed(&self, report: ConfirmRequest) -> Result<(), AuthError> {
        self.confirm(report)
    }
}

fn input_as_launch(input: &ChallengeInput) -> LaunchInput {
    LaunchInput {
        chain: input.chain.clone(),
        creator: input.creator.clone(),
        coin: input.coin.clone(),
        pair_asset: input.pair_asset.clone(),
        name: input.name.clone(),
        ticker: input.ticker.clone(),
        supply: input.supply,
        pair_deposit: input.pair_deposit.clone(),
        challenge_nonce: String::new(),
        creator_signature: String::new(),
    }
}

fn prepare(cfg: &ServiceConfig, input: &LaunchInput) -> Result<Prepared, AuthError> {
    if input.chain.len() > 16
        || input.creator.len() > 128
        || input.coin.len() > 128
        || input.pair_asset.len() > 128
        || input.name.len() > crate::identity::MAX_RAW_NAME
        || input.ticker.len() > 16
    {
        return Err(AuthError::BadRequest);
    }
    let chain = Chain::parse(&input.chain)?;
    let name = crate::identity::normalize_name(&input.name)?;
    let ticker = crate::identity::normalize_ticker(&input.ticker)?;
    if input.supply < MIN_WHOLE_SUPPLY || input.supply > MAX_WHOLE_SUPPLY {
        return Err(AuthError::BadSupply);
    }
    if input.pair_deposit.is_zero() {
        return Err(AuthError::BadDeposit);
    }
    if !chain.is_evm() && input.pair_deposit.as_u64().is_none() {
        return Err(AuthError::BadDeposit);
    }
    require_coin_suffix(chain, &input.coin)?;
    let coin = parse_address(chain, &input.coin)?;
    let creator = parse_address(chain, &input.creator)?;
    let pair = parse_address(chain, &input.pair_asset)?;
    if !quote_allowed(cfg, chain, &pair.wire) {
        return Err(AuthError::QuoteNotAllowed);
    }
    Ok(Prepared {
        chain,
        creator,
        coin,
        pair,
        name,
        ticker,
        supply: input.supply,
        deposit: input.pair_deposit.clone(),
    })
}

fn deposit_commitment_bytes(chain: Chain, deposit: &PairDeposit) -> Result<Vec<u8>, AuthError> {
    if chain.is_evm() {
        Ok(deposit.be().to_vec())
    } else {
        Ok(deposit
            .as_u64()
            .ok_or(AuthError::BadDeposit)?
            .to_le_bytes()
            .to_vec())
    }
}

fn quote_allowed(cfg: &ServiceConfig, chain: Chain, wire: &[u8; 32]) -> bool {
    if let Some(id) = chain.evm_chain_id() {
        return cfg
            .evm
            .get(&id)
            .is_some_and(|configured| configured.quotes.iter().any(|quote| quote.wire == *wire));
    }
    cfg.solana_quotes.iter().any(|quote| quote == wire)
}

fn check_metadata_uri(uri: &str) -> Result<String, AuthError> {
    if tamtry_message::metadata_uri_allowed(uri) {
        Ok(uri.to_string())
    } else {
        Err(AuthError::BadRequest)
    }
}

fn program_of(cfg: &ServiceConfig, chain: Chain) -> Result<[u8; 32], AuthError> {
    if let Some(id) = chain.evm_chain_id() {
        return Ok(cfg
            .evm
            .get(&id)
            .ok_or(AuthError::SignerUnavailable)?
            .program);
    }
    Ok(cfg.solana_program)
}

fn load_store(path: &std::path::Path) -> Result<Memory, AuthError> {
    if !crate::config::path_allowed(path) {
        return Err(AuthError::Store);
    }
    match std::fs::read(path) {
        Ok(bytes) => Memory::from_bytes(&bytes),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Memory::default()),
        Err(_) => Err(AuthError::Store),
    }
}

fn save_store(path: &std::path::Path, memory: &Memory) -> Result<(), AuthError> {
    if !crate::config::path_allowed(path) {
        return Err(AuthError::Store);
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|_| AuthError::Store)?;
        }
    }
    let bytes = memory.to_bytes()?;
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp).map_err(|_| AuthError::Store)?;
        file.write_all(&bytes).map_err(|_| AuthError::Store)?;
        file.sync_all().map_err(|_| AuthError::Store)?;
    }
    std::fs::rename(&tmp, path).map_err(|_| AuthError::Store)?;
    Ok(())
}
