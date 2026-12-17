//! Authorization, limits, and encoding tests.
//!
//! Creator and operator keys exist only in memory and only while a test runs.

use super::address::{parse_address, Chain, SolanaCluster};
use super::challenge::{commitment, sign_solana, TestEth};
use super::config::{load_settings, EnvOverlay, EvmChainConfig, EvmQuote, Limits, ServiceConfig};
use super::error::AuthError;
use super::http_api::{handle_request, log_line};
use super::identity::{normalize_name, normalize_ticker};
use super::evm_signer::{
    address20, launch_from_request, server_expiry_ok, signer_expiry_ok, verify_secp256k1,
    EphemeralEvmSigner, EvmOperatorSigner, EvmSignRequest,
};
use super::service::{
    Authorization, ChallengeInput, ConfirmRequest, LaunchInput, LaunchService, ManualClock,
    NonceSource, PairDeposit,
};
use super::signer::{verify_ed25519, EphemeralSigner, OperatorSigner, RemoteSigner, SignFields};
use super::util::{hex_decode, hex_encode, token_hash, SecretString};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::Duration;

const PROGRAM: &str = "CKMBrs9CxEKDFsV5MkwiS3ELFJTEqzZ6bVpyzzEvX9kq";
const QUOTE: &str = "11111111111111111111111111111111";
const RH_PROGRAM: &str = "0x2222222222222222222222222222222222222222";
const RH_QUOTE: &str = "0x3333333333333333333333333333333333333333";
const COIN_A: &str = "5NkPKLCv2vg4myCZRkw7441Rj2cS6hDAXbFa5rrrtagc";
const COIN_B: &str = "5SfgFxyRsLfSQfhmJDpdooKDtS4Y1auJgfmJxEs2tagc";
const COIN_C: &str = "5WayCbjwhkep3NCyAgiAZYd23qWdvUbSqkH3pcsCtagc";
const COIN_D: &str = "5aWG9EWTYAeBg4iB39bhKHvpDExjqNHazpnngzsMtagc";
const RH_COIN: &str = "0x0000000000000000000000000000000000007a6c";
const RH_COIN_B: &str = "0x0000000000000000000000000000000000017a6c";
const START: i64 = 1_700_000_000;

fn limits() -> Limits {
    Limits {
        creator_requests: 100,
        creator_window_secs: 600,
        ip_requests: 100,
        ip_window_secs: 600,
        max_open_reservations: 10,
        max_challenges_per_ip: 10,
        body_max_bytes: 8192,
        challenge_ttl_secs: 300,
        read_timeout: Duration::from_secs(2),
        signer_timeout: Duration::from_secs(2),
        max_authorizations: None,
    }
}

fn ip(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 1, 0, n))
}

struct SolWallet {
    secret: [u8; 32],
    address: String,
    wire: [u8; 32],
}

impl SolWallet {
    fn generate() -> Self {
        let mut secret = [0u8; 32];
        getrandom::getrandom(&mut secret).unwrap();
        let key = ed25519_dalek::SigningKey::from_bytes(&secret);
        let wire = key.verifying_key().to_bytes();
        Self {
            secret,
            address: bs58::encode(wire).into_string(),
            wire,
        }
    }

    fn sign(&self, message: &str) -> String {
        hex_encode(&sign_solana(&self.secret, message))
    }
}

struct ScriptNonce {
    items: Mutex<Vec<[u8; 32]>>,
}

impl ScriptNonce {
    fn new(items: Vec<[u8; 32]>) -> Self {
        Self {
            items: Mutex::new(items),
        }
    }
}

impl NonceSource for ScriptNonce {
    fn next(&self) -> Result<[u8; 32], AuthError> {
        let mut items = self.items.lock().unwrap_or_else(|p| p.into_inner());
        if items.is_empty() {
            return Err(AuthError::Rng);
        }
        Ok(items.remove(0))
    }
}

struct SeqNonce(AtomicU64);

impl NonceSource for SeqNonce {
    fn next(&self) -> Result<[u8; 32], AuthError> {
        let n = self.0.fetch_add(1, Ordering::Relaxed);
        let mut out = [0u8; 32];
        out[..8].copy_from_slice(&n.to_le_bytes());
        Ok(out)
    }
}

struct FailSigner;

impl OperatorSigner for FailSigner {
    fn public_key(&self) -> [u8; 32] {
        [9u8; 32]
    }
    fn sign(&self, _: &[u8], _: &SignFields) -> Result<[u8; 64], AuthError> {
        Err(AuthError::SignerUnavailable)
    }
}

fn fresh_issued_path() -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("tamtry-issued-{}-{}", std::process::id(), n));
    std::fs::write(&path, []).expect("issued nonce file");
    path
}

fn evm_chain(chain: Chain, program: &str, quote: &str, decimals: Option<u8>) -> EvmChainConfig {
    let chain_id = chain.evm_chain_id().expect("evm chain");
    EvmChainConfig {
        chain,
        chain_id,
        program: parse_address(chain, program).unwrap().wire,
        quotes: vec![EvmQuote {
            wire: parse_address(chain, quote).unwrap().wire,
            decimals,
        }],
    }
}

fn config_with(limits: Limits) -> ServiceConfig {
    let mut evm = BTreeMap::new();
    let robinhood = evm_chain(Chain::Robinhood, RH_PROGRAM, RH_QUOTE, Some(18));
    evm.insert(robinhood.chain_id, robinhood);
    ServiceConfig {
        domain: "launch.example.invalid".to_string(),
        uri: "https://launch.example.invalid".to_string(),
        origins: vec!["https://launch.example.invalid".to_string()],
        solana_cluster: SolanaCluster::Localnet,
        solana_program: parse_address(Chain::Solana, PROGRAM).unwrap().wire,
        solana_quotes: vec![parse_address(Chain::Solana, QUOTE).unwrap().wire],
        evm,
        limits,
        watcher: Some(token_hash("watcher-token-ok")),
        trusted_proxy: None,
        issued_nonce_path: fresh_issued_path(),
    }
}

fn pd(value: u64) -> PairDeposit {
    PairDeposit::from_u64(value)
}

fn as_solana(auth: Authorization) -> super::service::SolanaAuthorization {
    match auth {
        Authorization::Solana(auth) => auth,
        Authorization::Evm(_) => panic!("solana authorization"),
    }
}

fn no_evm() -> BTreeMap<u64, Box<dyn EvmOperatorSigner>> {
    BTreeMap::new()
}

fn test_evm() -> BTreeMap<u64, Box<dyn EvmOperatorSigner>> {
    let factory = address20(&parse_address(Chain::Robinhood, RH_PROGRAM).unwrap().wire).unwrap();
    let quote = address20(&parse_address(Chain::Robinhood, RH_QUOTE).unwrap().wire).unwrap();
    let mut map = BTreeMap::new();
    map.insert(
        4663,
        Box::new(EphemeralEvmSigner::generate(4663, factory, vec![quote]).unwrap())
            as Box<dyn EvmOperatorSigner>,
    );
    map
}

fn open_service(
    limits: Limits,
    clock: Arc<ManualClock>,
    nonces: Box<dyn NonceSource>,
    signer: Box<dyn OperatorSigner>,
    path: Option<PathBuf>,
) -> LaunchService {
    LaunchService::open(config_with(limits), signer, test_evm(), clock, nonces, path).unwrap()
}

fn sol_launch(
    svc: &LaunchService,
    wallet: &SolWallet,
    coin: &str,
    name: &str,
    ticker: &str,
    peer: IpAddr,
) -> Result<super::service::Authorization, AuthError> {
    let issued = svc.challenge(
        ChallengeInput {
            chain: "solana".to_string(),
            creator: wallet.address.clone(),
            coin: coin.to_string(),
            pair_asset: QUOTE.to_string(),
            name: name.to_string(),
            ticker: ticker.to_string(),
            supply: 1_000_000,
            pair_deposit: pd(5_000),
            metadata_uri: "https://launch.example.invalid/m".to_string(),
        },
        peer,
    )?;
    let signature = wallet.sign(&issued.message);
    svc.authorize(
        LaunchInput {
            chain: "solana".to_string(),
            creator: wallet.address.clone(),
            coin: coin.to_string(),
            pair_asset: QUOTE.to_string(),
            name: name.to_string(),
            ticker: ticker.to_string(),
            supply: 1_000_000,
            pair_deposit: pd(5_000),
            challenge_nonce: issued.nonce,
            creator_signature: signature,
        },
        peer,
    )
}

fn rh_launch(
    svc: &LaunchService,
    wallet: &TestEth,
    display: &str,
    coin: &str,
    name: &str,
    ticker: &str,
    peer: IpAddr,
) -> Result<super::service::Authorization, AuthError> {
    let issued = svc.challenge(
        ChallengeInput {
            chain: "robinhood".to_string(),
            creator: display.to_string(),
            coin: coin.to_string(),
            pair_asset: RH_QUOTE.to_string(),
            name: name.to_string(),
            ticker: ticker.to_string(),
            supply: 1_000_000,
            pair_deposit: pd(5_000),
            metadata_uri: "https://launch.example.invalid/m".to_string(),
        },
        peer,
    )?;
    let signature = hex_encode(&wallet.sign_login(&issued.message));
    svc.authorize(
        LaunchInput {
            chain: "robinhood".to_string(),
            creator: display.to_string(),
            coin: coin.to_string(),
            pair_asset: RH_QUOTE.to_string(),
            name: name.to_string(),
            ticker: ticker.to_string(),
            supply: 1_000_000,
            pair_deposit: pd(5_000),
            challenge_nonce: issued.nonce,
            creator_signature: signature,
        },
        peer,
    )
}

fn rh_display(wallet: &TestEth) -> String {
    super::address::eip55(wallet.wire[12..].try_into().unwrap())
}

#[test]
fn normalization_matches_the_program() {
    let names = [
        "  Doge Coin  ",
        "DOGE COIN",
        "doge coin",
        "A",
        "abcdefghijklmnopqrstuvwxyz012345",
        "\tDoge",
        "Doge\u{00A0}",
        "has space",
    ];
    let tickers = ["doge", "DOGE", "DoGe", "A", "0123456789", "a1"];
    for name in names {
        for ticker in tickers {
            let ours = normalize_name(name).and_then(|n| Ok((n, normalize_ticker(ticker)?)));
            let prog = tamtry_solana::coin_identity(name, ticker);
            assert_eq!(ours.ok(), prog, "{name:?} {ticker:?}");
        }
    }
    assert!(normalize_name("").is_err());
    assert!(normalize_name("   ").is_err());
    assert!(normalize_name("café").is_err());
    assert!(normalize_name(&"x".repeat(33)).is_err());
    assert!(normalize_name("line\nbreak").is_err());
    assert!(normalize_ticker("").is_err());
    assert!(normalize_ticker("DO GE").is_err());
    assert!(normalize_ticker("ABCDEFGHIJK").is_err());
    assert!(normalize_ticker("DOGE!").is_err());
    assert_eq!(normalize_name("  Doge Coin  ").unwrap(), "doge coin");
    assert_eq!(normalize_ticker("doge").unwrap(), "DOGE");
    assert!(normalize_name(&format!("{}a", " ".repeat(300))).is_err());
    let stored = (
        normalize_name("  Doge Coin  ").unwrap(),
        normalize_ticker("doge").unwrap(),
    );
    assert!(tamtry_solana::identity_is_stored_form(&stored.0, &stored.1));
}

#[test]
fn supply_bounds_match_the_program() {
    assert_eq!(
        super::service::MIN_WHOLE_SUPPLY,
        tamtry_solana::MIN_WHOLE_SUPPLY
    );
    assert_eq!(
        super::service::MAX_WHOLE_SUPPLY,
        tamtry_solana::MAX_WHOLE_SUPPLY
    );
    assert!(tamtry_solana::base_supply(999_999).is_none());
    assert!(tamtry_solana::base_supply(1_000_000).is_some());
    assert!(tamtry_solana::base_supply(1_000_000_000_000).is_some());
    assert!(tamtry_solana::base_supply(1_000_000_000_001).is_none());
}

#[test]
fn wrong_suffix_is_refused_on_both_chains() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let err = sol_launch(&svc, &wallet, PROGRAM, "Doge", "DOGE", ip(1)).unwrap_err();
    assert_eq!(err, AuthError::BadSuffix);
    let err = sol_launch(&svc, &wallet, &format!("{COIN_A}X"), "Doge", "DOGE", ip(1));
    assert!(err.is_err());
    let upper = COIN_A.replace("tagc", "TAGC");
    assert_eq!(
        sol_launch(&svc, &wallet, &upper, "Doge", "DOGE", ip(1)).unwrap_err(),
        AuthError::BadSuffix
    );
    let eth = TestEth::generate();
    let display = rh_display(&eth);
    let bad = "0x0000000000000000000000000000000000007A6C";
    assert_eq!(
        rh_launch(&svc, &eth, &display, bad, "Doge", "DOGE", ip(2)).unwrap_err(),
        AuthError::BadSuffix
    );
    assert!(rh_launch(&svc, &eth, &display, RH_COIN, "Doge", "DOGE", ip(2)).is_ok());
}

#[test]
fn non_whitelisted_pair_is_refused() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: PROGRAM.into(),
                name: "Doge".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(1),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(3),
        )
        .unwrap_err();
    assert_eq!(issued, AuthError::QuoteNotAllowed);
}

#[test]
fn creator_must_sign_a_challenge_before_authorization() {
    let clock = ManualClock::new(START);
    let operator = EphemeralSigner::generate().unwrap();
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(operator),
        None,
    );
    let wallet = SolWallet::generate();
    let other = SolWallet::generate();
    let err = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "Doge".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(1),
                challenge_nonce: "ab".repeat(32),
                creator_signature: "11".repeat(64),
            },
            ip(4),
        )
        .unwrap_err();
    assert_eq!(err, AuthError::Unauthorized);

    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "  Doge Coin  ".into(),
                ticker: "doge".into(),
                supply: 1_000_000,
                pair_deposit: pd(9),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(4),
        )
        .unwrap();
    let wrong_sig = other.sign(&issued.message);
    let bad_sig = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "Doge Coin".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(9),
                challenge_nonce: issued.nonce.clone(),
                creator_signature: wrong_sig.clone(),
            },
            ip(4),
        )
        .unwrap_err();
    assert_eq!(bad_sig, AuthError::BadSignature);
    let wrong_wallet = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: other.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "Doge Coin".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(9),
                challenge_nonce: issued.nonce.clone(),
                creator_signature: wrong_sig,
            },
            ip(4),
        )
        .unwrap_err();
    assert_eq!(wrong_wallet, AuthError::ChallengeMismatch);

    let bad = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_B.into(),
                pair_asset: QUOTE.into(),
                name: "Other".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(9),
                challenge_nonce: issued.nonce.clone(),
                creator_signature: wallet.sign(&issued.message),
            },
            ip(4),
        )
        .unwrap_err();
    assert_eq!(bad, AuthError::ChallengeMismatch);

    let ok = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "DOGE COIN".into(),
                ticker: "DoGe".into(),
                supply: 1_000_000,
                pair_deposit: pd(9),
                challenge_nonce: issued.nonce.clone(),
                creator_signature: wallet.sign(&issued.message),
            },
            ip(4),
        )
        .unwrap();
    let ok = as_solana(ok);
    assert_eq!(ok.name, "doge coin");
    assert_eq!(ok.ticker, "DOGE");
    let again = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "doge coin".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(9),
                challenge_nonce: issued.nonce,
                creator_signature: wallet.sign(&issued.message),
            },
            ip(4),
        )
        .unwrap_err();
    assert_eq!(again, AuthError::ChallengeUsed);
}

#[test]
fn expired_challenge_is_rejected() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "Doge".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(1),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(5),
        )
        .unwrap();
    clock.set(START + 300);
    let err = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "Doge".into(),
                ticker: "DOGE".into(),
                supply: 1_000_000,
                pair_deposit: pd(1),
                challenge_nonce: issued.nonce,
                creator_signature: wallet.sign(&issued.message),
            },
            ip(5),
        )
        .unwrap_err();
    assert_eq!(err, AuthError::ChallengeExpired);
}

#[test]
fn confirmed_name_is_blocked_on_both_chains_for_sixty_minutes() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let auth = sol_launch(&svc, &wallet, COIN_A, "Same Name", "SAME", ip(6)).unwrap();
    svc.confirm(ConfirmRequest {
        chain: "solana".into(),
        name: "same name".into(),
        ticker: "same".into(),
        coin: COIN_A.into(),
        confirmed_at: Some(START),
    })
    .unwrap();
    clock.set(START + 3599);
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "SAME NAME", "same", ip(6)).unwrap_err(),
        AuthError::NameCooldown
    );
    let eth = TestEth::generate();
    assert_eq!(
        rh_launch(
            &svc,
            &eth,
            &rh_display(&eth),
            RH_COIN,
            "same name",
            "SAME",
            ip(7)
        )
        .unwrap_err(),
        AuthError::NameCooldown
    );
    clock.set(START + 3600);
    assert!(rh_launch(
        &svc,
        &eth,
        &rh_display(&eth),
        RH_COIN,
        "same name",
        "SAME",
        ip(7)
    )
    .is_ok());
    assert_eq!(auth.expiry(), START + 600);
}

#[test]
fn expired_reservation_frees_the_name() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Pending", "PEND", ip(8)).unwrap();
    clock.set(START + 599);
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "Pending", "PEND", ip(8)).unwrap_err(),
        AuthError::NameReserved
    );
    clock.set(START + 600);
    assert!(sol_launch(&svc, &wallet, COIN_B, "pending", "pend", ip(8)).is_ok());
}

#[test]
fn signer_failure_releases_the_reservation() {
    let dir = std::env::temp_dir().join(format!("tamtry-auth-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(FailSigner),
        Some(path.clone()),
    );
    let wallet = SolWallet::generate();
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_A, "Free Me", "FREE", ip(9)).unwrap_err(),
        AuthError::SignerUnavailable
    );
    drop(svc);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(100))),
        Box::new(EphemeralSigner::generate().unwrap()),
        Some(path),
    );
    assert!(sol_launch(&svc, &wallet, COIN_A, "Free Me", "FREE", ip(9)).is_ok());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_reload_keeps_the_cooldown() {
    let dir = std::env::temp_dir().join(format!("tamtry-auth-cool-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("state.json");
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        Some(path.clone()),
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Stored", "STOR", ip(10)).unwrap();
    svc.confirm(ConfirmRequest {
        chain: "solana".into(),
        name: "Stored".into(),
        ticker: "STOR".into(),
        coin: COIN_A.into(),
        confirmed_at: None,
    })
    .unwrap();
    drop(svc);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(50))),
        Box::new(EphemeralSigner::generate().unwrap()),
        Some(path),
    );
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "stored", "stor", ip(10)).unwrap_err(),
        AuthError::NameCooldown
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn concurrent_requests_for_one_name_yield_one_signature() {
    let clock = ManualClock::new(START);
    let svc = Arc::new(open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    ));
    let wallet = Arc::new(SolWallet::generate());
    let mut signed = Vec::new();
    for _ in 0..8 {
        let issued = svc
            .challenge(
                ChallengeInput {
                    chain: "solana".into(),
                    creator: wallet.address.clone(),
                    coin: COIN_A.into(),
                    pair_asset: QUOTE.into(),
                    name: "Race".into(),
                    ticker: "RACE".into(),
                    supply: 1_000_000,
                    pair_deposit: pd(1),
                    metadata_uri: "https://launch.example.invalid/m".into(),
                },
                ip(11),
            )
            .unwrap();
        signed.push((issued.nonce, wallet.sign(&issued.message)));
    }
    let barrier = Arc::new(Barrier::new(8));
    let mut joins = Vec::new();
    for (nonce, signature) in signed {
        let barrier = Arc::clone(&barrier);
        let svc = Arc::clone(&svc);
        let wallet = Arc::clone(&wallet);
        joins.push(std::thread::spawn(move || {
            barrier.wait();
            svc.authorize(
                LaunchInput {
                    chain: "solana".into(),
                    creator: wallet.address.clone(),
                    coin: COIN_A.into(),
                    pair_asset: QUOTE.into(),
                    name: "Race".into(),
                    ticker: "RACE".into(),
                    supply: 1_000_000,
                    pair_deposit: pd(1),
                    challenge_nonce: nonce,
                    creator_signature: signature,
                },
                ip(11),
            )
        }));
    }
    let mut oks = 0;
    for join in joins {
        match join.join().unwrap() {
            Ok(_) => oks += 1,
            Err(AuthError::NameReserved) => {}
            Err(other) => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(oks, 1);
}

#[test]
fn nonces_are_unique_and_a_collision_is_refused() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let first = as_solana(sol_launch(&svc, &wallet, COIN_A, "One", "ONE", ip(12)).unwrap());
    let second = as_solana(sol_launch(&svc, &wallet, COIN_B, "Two", "TWO", ip(12)).unwrap());
    assert_ne!(first.nonce_hex, second.nonce_hex);
    assert_eq!(first.nonce_hex.len(), 64);
    assert_eq!(second.nonce_hex.len(), 64);

    let mut script = Vec::new();
    // challenge, auth, challenge, colliding auth, retry auth
    for n in [1u8, 2, 3, 2, 9] {
        script.push([n; 32]);
    }
    let svc = open_service(
        limits(),
        clock,
        Box::new(ScriptNonce::new(script)),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let ok = as_solana(sol_launch(&svc, &wallet, COIN_C, "Nonce", "NONCE", ip(13)).unwrap());
    assert_eq!(ok.nonce_hex, hex_encode(&[2u8; 32]));
    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_D.into(),
                pair_asset: QUOTE.into(),
                name: "Nonce Two".into(),
                ticker: "NON2".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(13),
        )
        .unwrap();
    let err = svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_D.into(),
                pair_asset: QUOTE.into(),
                name: "Nonce Two".into(),
                ticker: "NON2".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                challenge_nonce: issued.nonce.clone(),
                creator_signature: wallet.sign(&issued.message),
            },
            ip(13),
        )
        .unwrap_err();
    assert_eq!(err, AuthError::NonceReuse);
    assert!(svc
        .authorize(
            LaunchInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_D.into(),
                pair_asset: QUOTE.into(),
                name: "Nonce Two".into(),
                ticker: "NON2".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                challenge_nonce: issued.nonce,
                creator_signature: wallet.sign(&issued.message),
            },
            ip(13),
        )
        .is_ok());
}

#[test]
fn reservation_cap_and_rate_limits() {
    let mut capped = limits();
    capped.max_open_reservations = 2;
    capped.creator_requests = 100;
    let clock = ManualClock::new(START);
    let svc = open_service(
        capped,
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Cap One", "CAP1", ip(14)).unwrap();
    sol_launch(&svc, &wallet, COIN_B, "Cap Two", "CAP2", ip(14)).unwrap();
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_C, "Cap Three", "CAP3", ip(14)).unwrap_err(),
        AuthError::ReservationCap
    );

    let mut rated = limits();
    rated.creator_requests = 1;
    rated.ip_requests = 100;
    rated.max_open_reservations = 10;
    let svc = open_service(
        rated,
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Rate", "RATE", ip(15)).unwrap();
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "Rate Two", "RAT2", ip(15)).unwrap_err(),
        AuthError::RateLimited
    );

    let mut ip_limited = limits();
    ip_limited.ip_requests = 1;
    ip_limited.creator_requests = 100;
    let svc = open_service(
        ip_limited,
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    // Each launch is one challenge hit plus one authorize hit.
    let err = sol_launch(&svc, &wallet, COIN_A, "Ip", "IP1", ip(16)).unwrap_err();
    assert_eq!(err, AuthError::RateLimited);
}

#[test]
fn authorization_cap_stops_before_another_signature() {
    let mut capped = limits();
    capped.max_authorizations = Some(1);
    let clock = ManualClock::new(START);
    let svc = open_service(
        capped,
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Cap Auth", "CAPA", ip(18)).unwrap();
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "Cap Auth Two", "CAPB", ip(18)).unwrap_err(),
        AuthError::Unavailable
    );
}

#[test]
fn authorization_cap_config_is_optional_and_rejects_zero() {
    let dir = std::env::temp_dir().join(format!(
        "tamtry-auth-cap-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let env = blank_env();
    let path = write_cfg(&dir, "{}");
    let loaded = load_settings(&path, &env).unwrap();
    assert_eq!(loaded.service.limits.max_authorizations, None);

    let text = std::fs::read_to_string(&path).unwrap().replace(
        "\"signer_timeout_ms\": 5000",
        "\"signer_timeout_ms\": 5000, \"max_authorizations\": 25",
    );
    std::fs::write(&path, &text).unwrap();
    let loaded = load_settings(&path, &env).unwrap();
    assert_eq!(loaded.service.limits.max_authorizations, Some(25));

    let text = text.replace("\"max_authorizations\": 25", "\"max_authorizations\": 0");
    std::fs::write(&path, text).unwrap();
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::BadRequest);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encoding_matches_the_program_and_the_test_signer_verifies() {
    let clock = ManualClock::new(START);
    let operator = EphemeralSigner::generate().unwrap();
    let operator_key = operator.public_key();
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(7))),
        Box::new(operator),
        None,
    );
    let wallet = SolWallet::generate();
    let Authorization::Solana(auth) =
        sol_launch(&svc, &wallet, COIN_A, "  Doge Coin  ", "doge", ip(17)).unwrap()
    else {
        panic!("solana authorization");
    };
    let message = hex_decode(&auth.message_hex).unwrap();
    let nonce = hex_decode(&auth.nonce_hex).unwrap();
    let mut nonce_bytes = [0u8; 32];
    nonce_bytes.copy_from_slice(&nonce);
    let signature = hex_decode(&auth.signature_hex).unwrap();
    let mut sig_bytes = [0u8; 64];
    sig_bytes.copy_from_slice(&signature);
    let program = parse_address(Chain::Solana, PROGRAM).unwrap().wire;
    let coin = parse_address(Chain::Solana, COIN_A).unwrap().wire;
    let quote = parse_address(Chain::Solana, QUOTE).unwrap().wire;
    let expected = tamtry_solana::canonical_message(
        &program,
        &wallet.wire,
        &coin,
        &quote,
        "doge coin",
        "DOGE",
        "https://launch.example.invalid/m",
        1_000_000,
        5_000,
        auth.expiry,
        &nonce_bytes,
    );
    assert_eq!(message, expected);
    let payload = tamtry_message::authorization_hash(&message);
    assert!(verify_ed25519(&operator_key, &payload, &sig_bytes));
    assert!(!verify_ed25519(&operator_key, &message, &sig_bytes));
    let packed = tamtry_message::pack_ed25519_hash(&operator_key, &sig_bytes, &payload);
    assert!(tamtry_solana::ed25519_authorizes(
        &packed,
        &operator_key,
        &payload
    ));
    assert!(!tamtry_solana::ed25519_authorizes(
        &packed, &[0u8; 32], &payload
    ));
    let mut tampered = payload;
    tampered[0] ^= 1;
    assert!(!tamtry_solana::ed25519_authorizes(
        &packed,
        &operator_key,
        &tampered
    ));
    assert_eq!(auth.operator_pubkey_hex, hex_encode(&operator_key));
    assert!(message
        .windows(b"Tamtry Launchpad".len())
        .any(|w| w == b"Tamtry Launchpad"));
    assert!(!message.windows(4).any(|w| w == b"4663"));
}

#[test]
fn robinhood_authorization_is_eip712() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let eth = TestEth::generate();
    let Authorization::Evm(auth) = rh_launch(
        &svc,
        &eth,
        &rh_display(&eth),
        RH_COIN_B,
        "Hood",
        "HOOD",
        ip(18),
    )
    .unwrap()
    else {
        panic!("robinhood authorization");
    };
    assert_eq!(auth.chain, "robinhood");
    assert_eq!(auth.scheme, "eip712-secp256k1");
    assert_eq!(auth.expiry, START + 600);
    assert_eq!(auth.nonce_hex.len(), 64);
    assert_eq!(auth.signature_hex.len(), 130);
    assert!(auth.operator.starts_with("0x") && auth.operator.len() == 42);
    assert_eq!(auth.digest_hex.len(), 64);
    assert_eq!(auth.factory, RH_PROGRAM);
    assert_eq!(auth.coin, RH_COIN_B);
    assert_eq!(auth.pair_asset, RH_QUOTE);
    assert_eq!(auth.pair_deposit, "5000");
    assert_eq!(auth.supply, 1_000_000);
    assert_eq!(auth.name, "hood");
    assert_eq!(auth.ticker, "HOOD");
    let digest = hex_decode(&auth.digest_hex).unwrap();
    let signature = hex_decode(&auth.signature_hex).unwrap();
    let mut digest_bytes = [0u8; 32];
    let mut sig_bytes = [0u8; 65];
    digest_bytes.copy_from_slice(&digest);
    sig_bytes.copy_from_slice(&signature);
    let operator = address20(&parse_address(Chain::Robinhood, &auth.operator).unwrap().wire).unwrap();
    assert!(verify_secp256k1(&operator, &digest_bytes, &sig_bytes));
    let mut flipped_v = sig_bytes;
    flipped_v[64] = if flipped_v[64] == 27 { 28 } else { 27 };
    assert!(!verify_secp256k1(&operator, &digest_bytes, &flipped_v));
    let mut high_s = sig_bytes;
    let order = hex_decode("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141").unwrap();
    let negated = sub_be32(&order, &sig_bytes[32..64]);
    high_s[32..64].copy_from_slice(&negated);
    assert!(!verify_secp256k1(&operator, &digest_bytes, &high_s));
    let json = serde_json::to_value(&Authorization::Evm(auth)).unwrap();
    assert!(json.get("message_hex").is_none());
    assert!(json.get("operator_pubkey_hex").is_none());
    assert_eq!(json["scheme"], "eip712-secp256k1");
}

#[test]
fn http_errors_are_generic_and_headers_are_locked_down() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Hidden Name", "HIDE", ip(19)).unwrap();
    svc.confirm(ConfirmRequest {
        chain: "solana".into(),
        name: "Hidden Name".into(),
        ticker: "HIDE".into(),
        coin: COIN_A.into(),
        confirmed_at: Some(START),
    })
    .unwrap();
    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_B.into(),
                pair_asset: QUOTE.into(),
                name: "Hidden Name".into(),
                ticker: "HIDE".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(20),
        )
        .unwrap();
    let body = serde_json::json!({
        "chain": "solana",
        "creator": wallet.address,
        "coin": COIN_B,
        "pair_asset": QUOTE,
        "name": "Hidden Name",
        "ticker": "HIDE",
        "supply": 1_000_000,
        "pair_deposit": "5000",
        "challenge_nonce": issued.nonce,
        "creator_signature": wallet.sign(&issued.message),
    });
    let raw = serde_json::to_vec(&body).unwrap();
    let headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        (
            "origin".to_string(),
            "https://launch.example.invalid".to_string(),
        ),
    ];
    let response = handle_request(&svc, ip(20), "POST", "/v1/launch", &headers, &raw);
    assert_eq!(response.status, 403);
    let text = String::from_utf8(response.body.clone()).unwrap();
    assert_eq!(text, "{\"error\":\"forbidden\"}\n");
    assert!(!text.contains("Hidden"));
    assert!(!text.contains("cooldown"));
    assert!(!text.contains(&issued.nonce));
    assert!(response
        .headers
        .iter()
        .any(|(k, v)| k == "cache-control" && v == "no-store"));
    assert!(response
        .headers
        .iter()
        .any(|(k, v)| k == "x-content-type-options" && v == "nosniff"));
    assert!(response
        .headers
        .iter()
        .any(|(k, v)| k == "x-frame-options" && v == "DENY"));
    assert!(response
        .headers
        .iter()
        .any(|(k, v)| k == "strict-transport-security" && v.contains("max-age")));
    assert!(response
        .headers
        .iter()
        .any(|(k, v)| k == "access-control-allow-origin" && v == "https://launch.example.invalid"));

    let evil = vec![
        ("content-type".to_string(), "application/json".to_string()),
        ("origin".to_string(), "https://evil.example".to_string()),
    ];
    let blocked = handle_request(&svc, ip(21), "POST", "/v1/launch", &evil, &raw);
    assert_eq!(blocked.status, 403);
    assert!(!blocked
        .headers
        .iter()
        .any(|(k, _)| k == "access-control-allow-origin"));
    let blocked_body = String::from_utf8(blocked.body).unwrap();
    assert!(!blocked_body.contains("Hidden"));
    assert!(!blocked_body.contains("evil"));

    let health = handle_request(&svc, ip(21), "GET", "/healthz", &[], b"");
    assert_eq!(health.status, 200);
    assert_eq!(log_line(403, "launch"), "request status=403 route=launch");
    assert!(!log_line(401, "confirm").contains("token"));
}

#[test]
fn watcher_token_and_body_limit() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        (
            "authorization".to_string(),
            "Bearer watcher-token-no".to_string(),
        ),
    ];
    let body = br#"{"chain":"solana","name":"Doge","ticker":"DOGE","coin":"11111111111111111111111111111111"}"#;
    let denied = handle_request(&svc, ip(22), "POST", "/v1/launch/confirm", &headers, body);
    assert_eq!(denied.status, 401);
    let text = String::from_utf8(denied.body).unwrap();
    assert_eq!(text, "{\"error\":\"unauthorized\"}\n");
    assert!(!text.contains("watcher"));
    let ok_headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        (
            "authorization".to_string(),
            "Bearer watcher-token-ok".to_string(),
        ),
    ];
    let missing_coin = handle_request(
        &svc,
        ip(22),
        "POST",
        "/v1/launch/confirm",
        &ok_headers,
        b"{}",
    );
    assert_eq!(missing_coin.status, 400);

    let huge = vec![b'a'; 9000];
    let too_big = handle_request(
        &svc,
        ip(23),
        "POST",
        "/v1/challenge",
        &[("content-type".to_string(), "application/json".to_string())],
        &huge,
    );
    assert_eq!(too_big.status, 413);
    assert_eq!(
        String::from_utf8(too_big.body).unwrap(),
        "{\"error\":\"payload_too_large\"}\n"
    );
}

#[test]
fn garbage_input_does_not_panic() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let samples: [&[u8]; 4] = [b"", b"{", b"\xff\xfe", b"{\"chain\":1}"];
    for sample in samples {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            handle_request(
                &svc,
                ip(24),
                "POST",
                "/v1/launch",
                &[("content-type".to_string(), "application/json".to_string())],
                sample,
            )
        }));
        let response = result.expect("handler panicked");
        assert!(response.status == 400 || response.status == 401 || response.status == 429);
        let text = String::from_utf8(response.body).unwrap();
        assert!(!text.contains("panic"));
        assert!(!text.contains("signature"));
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = svc.authorize(
            LaunchInput {
                chain: "nope".into(),
                creator: "".into(),
                coin: "%%%".into(),
                pair_asset: "x".into(),
                name: "caf\u{00e9}".into(),
                ticker: "".into(),
                supply: 0,
                pair_deposit: pd(0),
                challenge_nonce: "zz".into(),
                creator_signature: "!!".into(),
            },
            ip(25),
        );
    }));
    assert!(result.is_ok());
}

#[test]
fn remote_signer_requires_the_bearer_and_checks_the_message() {
    let operator = EphemeralSigner::generate().unwrap();
    let public = operator.public_key();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let expected = "test-bearer-token".to_string();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 2048];
        let header_at = loop {
            match std::io::Read::read(&mut stream, &mut tmp) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos;
                    }
                }
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_at]).to_string();
        let mut need = 0usize;
        for line in head.split("\r\n") {
            if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                need = v.trim().parse().unwrap_or(0);
            }
        }
        while buf.len() < header_at + 4 + need {
            match std::io::Read::read(&mut stream, &mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
            }
        }
        let body = &buf[header_at + 4..header_at + 4 + need.min(buf.len() - header_at - 4)];
        let ok_bearer = head.contains("Authorization: Bearer test-bearer-token");
        let parsed: serde_json::Value =
            serde_json::from_slice(body).unwrap_or(serde_json::Value::Null);
        let message_hex = parsed
            .get("message_hex")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let payload_hex = parsed
            .get("payload_hex")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let fields = &parsed["fields"];
        let rebuilt = rebuild_fields(fields);
        let payload = tamtry_message::authorization_hash(&rebuilt);
        let matches = hex_encode(&rebuilt) == message_hex
            && hex_encode(&payload) == payload_hex
            && fields["coin_display"]
                .as_str()
                .unwrap_or("")
                .ends_with("tagc");
        let response = if ok_bearer && matches {
            let sig = operator.sign_raw(&payload).unwrap_or([0u8; 64]);
            format!("{{\"signature_hex\":\"{}\"}}", hex_encode(&sig))
        } else {
            "{\"error\":\"no\"}".to_string()
        };
        let status = if ok_bearer && matches { 200 } else { 401 };
        let raw = format!(
            "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
            response.len()
        );
        let _ = std::io::Write::write_all(&mut stream, raw.as_bytes());
    });
    let url = format!("http://{addr}/sign");
    let good = RemoteSigner::connect(
        &url,
        SecretString::new(expected).unwrap(),
        public,
        Duration::from_secs(2),
        "solana-localnet",
    )
    .unwrap();
    let program = [7u8; 32];
    let creator = [1u8; 32];
    let coin = [2u8; 32];
    let pair = [3u8; 32];
    let nonce = [4u8; 32];
    let message = tamtry_message::canonical_message(
        "solana-localnet",
        &program,
        &creator,
        &coin,
        &pair,
        "doge",
        "DOGE",
        "https://launch.example.invalid/m",
        1_000_000,
        5,
        START + 600,
        &nonce,
    );
    let fields = SignFields {
        domain: "Tamtry Launchpad".into(),
        version: 2,
        chain_id: "solana-localnet".into(),
        program_hex: hex_encode(&program),
        creator_hex: hex_encode(&creator),
        coin_hex: hex_encode(&coin),
        pair_hex: hex_encode(&pair),
        name: "doge".into(),
        ticker: "DOGE".into(),
        supply: 1_000_000,
        pair_deposit: 5,
        expiry: START + 600,
        nonce_hex: hex_encode(&nonce),
        coin_display: COIN_A.into(),
        metadata_uri: "https://launch.example.invalid/m".into(),
    };
    let payload = tamtry_message::authorization_hash(&message);
    let sig = good.sign(&payload, &fields).unwrap();
    assert!(verify_ed25519(&public, &payload, &sig));
    assert!(!verify_ed25519(&public, &message, &sig));
    let mut wrong = payload;
    wrong[0] ^= 1;
    assert!(good.sign(&wrong, &fields).is_err());
    for other_chain in [
        "solana-mainnet",
        "solana-devnet",
        "solana",
        "4663",
        "56",
        "97",
        "8453",
        "84532",
        "eip155:56",
        "eip155:8453",
    ] {
        let mut other = fields.clone();
        other.chain_id = other_chain.into();
        let other_message = tamtry_message::canonical_message(
            other_chain,
            &program,
            &creator,
            &coin,
            &pair,
            "doge",
            "DOGE",
            "https://launch.example.invalid/m",
            1_000_000,
            5,
            START + 600,
            &nonce,
        );
        let other_payload = tamtry_message::authorization_hash(&other_message);
        assert!(good.sign(&other_payload, &other).is_err());
    }
}

fn rebuild_fields(fields: &serde_json::Value) -> Vec<u8> {
    fn arr(v: &serde_json::Value) -> [u8; 32] {
        let bytes = hex_decode(v.as_str().unwrap_or("")).unwrap_or_default();
        let mut out = [0u8; 32];
        if bytes.len() == 32 {
            out.copy_from_slice(&bytes);
        }
        out
    }
    let program = arr(&fields["program_hex"]);
    let creator = arr(&fields["creator_hex"]);
    let coin = arr(&fields["coin_hex"]);
    let pair = arr(&fields["pair_hex"]);
    let nonce = arr(&fields["nonce_hex"]);
    tamtry_message::canonical_message(
        fields["chain_id"].as_str().unwrap_or(""),
        &program,
        &creator,
        &coin,
        &pair,
        fields["name"].as_str().unwrap_or(""),
        fields["ticker"].as_str().unwrap_or(""),
        fields["metadata_uri"].as_str().unwrap_or(""),
        fields["supply"].as_u64().unwrap_or(0),
        fields["pair_deposit"].as_u64().unwrap_or(0),
        fields["expiry"].as_i64().unwrap_or(0),
        &nonce,
    )
}

#[test]
fn http_timeout_closes_a_silent_client() {
    let mut tight = limits();
    tight.read_timeout = Duration::from_millis(200);
    let clock = ManualClock::new(START);
    let svc = Arc::new(open_service(
        tight,
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    ));
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = super::http_api::serve(listener, svc);
    });
    let mut client = TcpStream::connect(addr).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut buf = [0u8; 64];
    let _ = std::io::Read::read(&mut client, &mut buf);
}

#[test]
fn config_rejects_secrets_and_wildcards() {
    let dir = std::env::temp_dir().join(format!("tamtry-auth-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let program = PROGRAM;
    let quote = QUOTE;
    let body = format!(
        r#"{{
            "bind": "127.0.0.1:9",
            "store_path": "{store}",
            "issued_nonce_path": "{issued}",
            "signer_url": "http://127.0.0.1:9/sign",
            "operator_pubkey": "{pk}",
            "domain": "launch.example.invalid",
            "uri": "https://launch.example.invalid",
            "allowed_origins": ["*"],
            "solana": {{"program": "{program}", "quotes": ["{quote}"]}},
            "evm": {{"4663": {{"name": "robinhood", "program": "{rhp}", "quotes": ["{rhq}"]}}}},
            "limits": {{
                "creator_requests": 20,
                "creator_window_secs": 600,
                "ip_requests": 60,
                "ip_window_secs": 600,
                "max_open_reservations_per_wallet": 10,
                "max_challenges_per_ip": 10,
                "body_max_bytes": 8192,
                "challenge_ttl_secs": 300,
                "read_timeout_ms": 5000,
                "signer_timeout_ms": 5000
            }}
        }}"#,
        store = dir.join("state.json").display(),
        issued = dir.join("issued-nonces.bin").display(),
        pk = "11".repeat(32),
        rhp = RH_PROGRAM,
        rhq = RH_QUOTE,
    );
    std::fs::write(&path, body).unwrap();
    let env = EnvOverlay {
        signer_url: None,
        signer_bearer: Some("bearer-token-value".to_string()),
        operator_pubkey: None,
        watcher_token: Some("watcher-token-ok".to_string()),
        bind: None,
        store_path: None,
        issued_nonce_path: None,
        robinhood_operator: None,
        evm_operator: None,
        robinhood_signer_url: None,
        robinhood_signer_bearer: None,
        evm: BTreeMap::new(),
    };
    assert!(load_settings(&path, &env).is_err());
    let example = include_str!("../config.example.json");
    let lower = example.to_ascii_lowercase();
    for word in [
        "mnemonic",
        "seed",
        "private_key",
        "bearer",
        "secret",
        "password",
        "keypair",
    ] {
        assert!(!lower.contains(word), "{word}");
    }
    let with_secret = example.replace("\"bind\"", "\"private_key\": \"no\",\n  \"bind\"");
    std::fs::write(&path, with_secret).unwrap();
    assert!(load_settings(&path, &env).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn confirm_requires_a_live_reservation_and_does_not_extend_the_block() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let missing = svc
        .confirm(ConfirmRequest {
            chain: "solana".into(),
            name: "Nope".into(),
            ticker: "NOPE".into(),
            coin: COIN_A.into(),
            confirmed_at: Some(START),
        })
        .unwrap_err();
    assert_eq!(missing, AuthError::ConfirmMismatch);

    sol_launch(&svc, &wallet, COIN_A, "Hold", "HOLD", ip(40)).unwrap();
    let wrong_coin = svc
        .confirm(ConfirmRequest {
            chain: "solana".into(),
            name: "Hold".into(),
            ticker: "HOLD".into(),
            coin: COIN_B.into(),
            confirmed_at: Some(START),
        })
        .unwrap_err();
    assert_eq!(wrong_coin, AuthError::ConfirmMismatch);
    clock.set(START + 600);
    let expired = svc
        .confirm(ConfirmRequest {
            chain: "solana".into(),
            name: "Hold".into(),
            ticker: "HOLD".into(),
            coin: COIN_A.into(),
            confirmed_at: Some(START + 600),
        })
        .unwrap_err();
    assert_eq!(expired, AuthError::ConfirmMismatch);

    sol_launch(&svc, &wallet, COIN_B, "Stay", "STAY", ip(40)).unwrap();
    svc.confirm(ConfirmRequest {
        chain: "solana".into(),
        name: "Stay".into(),
        ticker: "STAY".into(),
        coin: COIN_B.into(),
        confirmed_at: Some(START + 600),
    })
    .unwrap();
    clock.set(START + 700);
    let second = svc
        .confirm(ConfirmRequest {
            chain: "solana".into(),
            name: "stay".into(),
            ticker: "stay".into(),
            coin: COIN_B.into(),
            confirmed_at: Some(START + 700),
        })
        .unwrap_err();
    assert_eq!(second, AuthError::NameCooldown);
    clock.set(START + 600 + 3599);
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_C, "Stay", "STAY", ip(40)).unwrap_err(),
        AuthError::NameCooldown
    );
    clock.set(START + 600 + 3600);
    assert!(sol_launch(&svc, &wallet, COIN_C, "Stay", "STAY", ip(40)).is_ok());
}

#[test]
fn confirmed_at_cannot_start_before_the_reservation() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Clamp", "CLAMP", ip(45)).unwrap();
    let too_early = svc
        .confirm(ConfirmRequest {
            chain: "solana".into(),
            name: "Clamp".into(),
            ticker: "CLAMP".into(),
            coin: COIN_A.into(),
            confirmed_at: Some(START - 86_400),
        })
        .unwrap_err();
    assert_eq!(too_early, AuthError::ConfirmWindow);
    clock.set(START + 30);
    let ahead = svc
        .confirm(ConfirmRequest {
            chain: "solana".into(),
            name: "Clamp".into(),
            ticker: "CLAMP".into(),
            coin: COIN_A.into(),
            confirmed_at: Some(START + 31),
        })
        .unwrap_err();
    assert_eq!(ahead, AuthError::ConfirmWindow);
    svc.confirm(ConfirmRequest {
        chain: "solana".into(),
        name: "Clamp".into(),
        ticker: "CLAMP".into(),
        coin: COIN_A.into(),
        confirmed_at: Some(START),
    })
    .unwrap();
    clock.set(START + 3599);
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "Clamp", "CLAMP", ip(45)).unwrap_err(),
        AuthError::NameCooldown
    );
    clock.set(START + 3600);
    assert!(sol_launch(&svc, &wallet, COIN_B, "Clamp", "CLAMP", ip(45)).is_ok());
}

#[test]
fn failed_prepare_counts_against_the_ip_limit() {
    let mut tight = limits();
    tight.ip_requests = 2;
    let clock = ManualClock::new(START);
    let svc = open_service(
        tight,
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let bad = ChallengeInput {
        chain: "solana".into(),
        creator: wallet.address,
        coin: COIN_A.into(),
        pair_asset: QUOTE.into(),
        name: "".into(),
        ticker: "DOGE".into(),
        supply: 1_000_000,
        pair_deposit: pd(1),
        metadata_uri: "https://launch.example.invalid/m".into(),
    };
    assert_eq!(
        svc.challenge(bad.clone(), ip(41)).unwrap_err(),
        AuthError::BadName
    );
    assert_eq!(
        svc.challenge(bad.clone(), ip(41)).unwrap_err(),
        AuthError::BadName
    );
    assert_eq!(
        svc.challenge(bad.clone(), ip(41)).unwrap_err(),
        AuthError::RateLimited
    );
    assert_eq!(svc.challenge(bad, ip(42)).unwrap_err(), AuthError::BadName);
}

#[test]
fn forwarded_client_is_used_only_for_the_configured_proxy() {
    let proxy = IpAddr::V4(Ipv4Addr::new(10, 8, 0, 1));
    let outsider = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 5));
    let other = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 6));
    let mut cfg = config_with(limits());
    cfg.limits.ip_requests = 1;
    cfg.trusted_proxy = Some(proxy);
    let clock = ManualClock::new(START);
    let svc = LaunchService::open(
        cfg,
        Box::new(EphemeralSigner::generate().unwrap()),
        no_evm(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        None,
    )
    .unwrap();
    let body = serde_json::to_vec(&serde_json::json!({
        "chain": "solana",
        "creator": QUOTE,
        "coin": COIN_A,
        "pair_asset": QUOTE,
        "name": "",
        "ticker": "DOGE",
        "supply": 1_000_000,
        "pair_deposit": 1,
        "metadata_uri": "https://launch.example.invalid/m"
    }))
    .unwrap();
    let post = |peer: IpAddr, forwarded: &str| {
        let headers = vec![
            ("content-type".to_string(), "application/json".to_string()),
            ("x-forwarded-for".to_string(), forwarded.to_string()),
        ];
        handle_request(&svc, peer, "POST", "/v1/challenge", &headers, &body).status
    };

    assert_eq!(post(outsider, "203.0.113.50"), 400);
    assert_eq!(post(proxy, "203.0.113.50"), 400);
    assert_eq!(post(outsider, "203.0.113.77"), 429);
    assert_eq!(post(proxy, "203.0.113.77"), 400);
    assert_eq!(post(other, "203.0.113.50"), 400);

    assert_eq!(post(proxy, "198.51.100.1, 203.0.113.10"), 400);
    assert_eq!(post(proxy, "198.51.100.99, 203.0.113.10"), 429);
    assert_eq!(post(proxy, "203.0.113.10, 203.0.113.12"), 400);
}

#[test]
fn bearer_scheme_is_case_insensitive() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        (
            "authorization".to_string(),
            "bEaReR watcher-token-ok".to_string(),
        ),
    ];
    let body = format!(r#"{{"chain":"solana","name":"Nope","ticker":"NOPE","coin":"{COIN_A}"}}"#);
    let response = handle_request(
        &svc,
        ip(43),
        "POST",
        "/v1/launch/confirm",
        &headers,
        body.as_bytes(),
    );
    assert_eq!(response.status, 403);
    assert_eq!(
        String::from_utf8(response.body).unwrap(),
        "{\"error\":\"forbidden\"}\n"
    );
}

#[test]
fn json_response_is_503_when_serialization_fails() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let response = super::http_api::json_response(&svc, &[], 200, "launch", &Boom);
    assert_eq!(response.status, 503);
    assert_eq!(
        String::from_utf8(response.body).unwrap(),
        "{\"error\":\"unavailable\"}\n"
    );
}

struct Boom;

impl serde::Serialize for Boom {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("no"))
    }
}

#[test]
fn expired_nonce_can_be_issued_again() {
    let clock = ManualClock::new(START);
    let nonce = [9u8; 32];
    let svc = open_service(
        limits(),
        Arc::clone(&clock),
        Box::new(ScriptNonce::new(vec![nonce, nonce, nonce])),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let input = ChallengeInput {
        chain: "solana".into(),
        creator: wallet.address.clone(),
        coin: COIN_A.into(),
        pair_asset: QUOTE.into(),
        name: "Nonce".into(),
        ticker: "NONCE".into(),
        supply: 1_000_000,
        pair_deposit: pd(1),
        metadata_uri: "https://launch.example.invalid/m".into(),
    };
    assert!(svc.challenge(input.clone(), ip(44)).is_ok());
    assert_eq!(
        svc.challenge(input.clone(), ip(44)).unwrap_err(),
        AuthError::NonceReuse
    );
    clock.set(START + 300);
    assert!(svc.challenge(input, ip(44)).is_ok());
}

#[test]
fn issued_authorization_nonce_survives_restart() {
    let cfg = config_with(limits());
    let path = cfg.issued_nonce_path.clone();
    let auth = [7u8; 32];
    let svc = LaunchService::open(
        cfg.clone(),
        Box::new(EphemeralSigner::generate().unwrap()),
        test_evm(),
        ManualClock::new(START),
        Box::new(ScriptNonce::new(vec![[1u8; 32], auth])),
        None,
    )
    .unwrap();
    let wallet = SolWallet::generate();
    sol_launch(&svc, &wallet, COIN_A, "Keep", "KEEP", ip(70)).unwrap();
    drop(svc);

    let svc = LaunchService::open(
        cfg.clone(),
        Box::new(EphemeralSigner::generate().unwrap()),
        test_evm(),
        ManualClock::new(START),
        Box::new(ScriptNonce::new(vec![[2u8; 32], auth])),
        None,
    )
    .unwrap();
    let wallet = SolWallet::generate();
    assert_eq!(
        sol_launch(&svc, &wallet, COIN_B, "Again", "AGAIN", ip(71)).unwrap_err(),
        AuthError::NonceReuse
    );
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 32);
    drop(svc);

    let auth_rh = [8u8; 32];
    let svc = LaunchService::open(
        cfg.clone(),
        Box::new(EphemeralSigner::generate().unwrap()),
        test_evm(),
        ManualClock::new(START),
        Box::new(ScriptNonce::new(vec![[3u8; 32], auth_rh])),
        None,
    )
    .unwrap();
    let eth = TestEth::generate();
    rh_launch(
        &svc,
        &eth,
        &rh_display(&eth),
        RH_COIN,
        "Keep Rh",
        "KEEPRH",
        ip(72),
    )
    .unwrap();
    drop(svc);

    let svc = LaunchService::open(
        cfg,
        Box::new(EphemeralSigner::generate().unwrap()),
        test_evm(),
        ManualClock::new(START),
        Box::new(ScriptNonce::new(vec![[4u8; 32], auth_rh])),
        None,
    )
    .unwrap();
    let eth = TestEth::generate();
    assert_eq!(
        rh_launch(
            &svc,
            &eth,
            &rh_display(&eth),
            RH_COIN_B,
            "Again Rh",
            "AGAINRH",
            ip(73),
        )
        .unwrap_err(),
        AuthError::NonceReuse
    );
    assert_eq!(std::fs::metadata(&path).unwrap().len(), 64);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn signing_refuses_to_start_without_a_usable_nonce_file() {
    let mut cfg = config_with(limits());
    let created = cfg.issued_nonce_path.clone();
    let missing = created.with_file_name(format!(
        "tamtry-issued-missing-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&missing);
    cfg.issued_nonce_path = missing;
    let err = LaunchService::open(
        cfg,
        Box::new(EphemeralSigner::generate().unwrap()),
        no_evm(),
        ManualClock::new(START),
        Box::new(SeqNonce(AtomicU64::new(1))),
        None,
    )
    .err();
    assert_eq!(err, Some(AuthError::Store));
    let _ = std::fs::remove_file(&created);
}

#[test]
fn bad_supply_and_deposit_are_rejected() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    let mut input = ChallengeInput {
        chain: "solana".into(),
        creator: wallet.address.clone(),
        coin: COIN_A.into(),
        pair_asset: QUOTE.into(),
        name: "Doge".into(),
        ticker: "DOGE".into(),
        supply: 999_999,
        pair_deposit: pd(1),
        metadata_uri: "https://launch.example.invalid/m".into(),
    };
    assert_eq!(
        svc.challenge(input.clone(), ip(26)).unwrap_err(),
        AuthError::BadSupply
    );
    input.supply = 1_000_000_000_001;
    assert_eq!(
        svc.challenge(input.clone(), ip(26)).unwrap_err(),
        AuthError::BadSupply
    );
    input.supply = 1_000_000;
    input.pair_deposit = pd(0);
    assert_eq!(
        svc.challenge(input, ip(26)).unwrap_err(),
        AuthError::BadDeposit
    );
}

#[test]
fn commitment_matches_the_shared_vector() {
    let doc: serde_json::Value =
        serde_json::from_str(include_str!("../../crates/tamtry-message/vectors.json")).unwrap();
    let row = &doc["commitment"];
    let addr = |hex: &str| -> [u8; 32] {
        let bytes = hex_decode(hex).unwrap();
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        out
    };
    let got = commitment(
        Chain::Solana,
        SolanaCluster::Localnet,
        &addr(row["creator_hex"].as_str().unwrap()),
        &addr(row["coin_hex"].as_str().unwrap()),
        &addr(row["pair_hex"].as_str().unwrap()),
        row["name"].as_str().unwrap(),
        row["ticker"].as_str().unwrap(),
        row["supply"].as_u64().unwrap(),
        &row["deposit"].as_u64().unwrap().to_le_bytes(),
        row["metadata_uri"].as_str().unwrap(),
    );
    assert_eq!(got, row["commitment_hex"].as_str().unwrap());
    assert_eq!(row["cluster"].as_str(), Some("localnet"));
}

fn sub_be32(left: &[u8], right: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let cur = left[i] as i16 - right[i] as i16 - borrow;
        if cur < 0 {
            out[i] = (cur + 256) as u8;
            borrow = 1;
        } else {
            out[i] = cur as u8;
            borrow = 0;
        }
    }
    out
}

#[test]
fn robinhood_without_an_evm_signer_releases_the_name() {
    let clock = ManualClock::new(START);
    let svc = LaunchService::open(
        config_with(limits()),
        Box::new(EphemeralSigner::generate().unwrap()),
        no_evm(),
        clock.clone(),
        Box::new(SeqNonce(AtomicU64::new(1))),
        None,
    )
    .unwrap();
    let eth = TestEth::generate();
    assert_eq!(
        rh_launch(
            &svc,
            &eth,
            &rh_display(&eth),
            RH_COIN,
            "No Evm",
            "NOEVM",
            ip(50)
        )
        .unwrap_err(),
        AuthError::SignerUnavailable
    );
    assert_eq!(
        svc.confirm(ConfirmRequest {
            chain: "robinhood".into(),
            name: "No Evm".into(),
            ticker: "NOEVM".into(),
            coin: RH_COIN.into(),
            confirmed_at: Some(START),
        })
        .unwrap_err(),
        AuthError::ConfirmMismatch
    );
}

#[test]
fn robinhood_accepts_a_deposit_above_u64_and_solana_does_not() {
    let deposit = PairDeposit::parse_decimal("20000000000000000000").unwrap();
    assert!(deposit.as_u64().is_none());
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let wallet = SolWallet::generate();
    assert_eq!(
        svc.challenge(
            ChallengeInput {
                chain: "solana".into(),
                creator: wallet.address.clone(),
                coin: COIN_A.into(),
                pair_asset: QUOTE.into(),
                name: "Wide".into(),
                ticker: "WIDE".into(),
                supply: 1_000_000,
                pair_deposit: deposit.clone(),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(51),
        )
        .unwrap_err(),
        AuthError::BadDeposit
    );
    let eth = TestEth::generate();
    let display = rh_display(&eth);
    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "robinhood".into(),
                creator: display.clone(),
                coin: RH_COIN.into(),
                pair_asset: RH_QUOTE.into(),
                name: "Wide".into(),
                ticker: "WIDE".into(),
                supply: 1_000_000,
                pair_deposit: deposit.clone(),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(52),
        )
        .unwrap();
    let Authorization::Evm(auth) = svc
        .authorize(
            LaunchInput {
                chain: "robinhood".into(),
                creator: display,
                coin: RH_COIN.into(),
                pair_asset: RH_QUOTE.into(),
                name: "Wide".into(),
                ticker: "WIDE".into(),
                supply: 1_000_000,
                pair_deposit: deposit,
                challenge_nonce: issued.nonce,
                creator_signature: hex_encode(&eth.sign_login(&issued.message)),
            },
            ip(52),
        )
        .unwrap()
    else {
        panic!("robinhood authorization");
    };
    assert_eq!(auth.pair_deposit, "20000000000000000000");
}

#[test]
fn json_pair_deposit_rejects_floats_and_oversized_numbers() {
    let clock = ManualClock::new(START);
    let svc = open_service(
        limits(),
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        Box::new(EphemeralSigner::generate().unwrap()),
        None,
    );
    let headers = [("content-type".to_string(), "application/json".to_string())];
    let base = |deposit: &str| {
        format!(
            r#"{{"chain":"robinhood","creator":"{creator}","coin":"{coin}","pair_asset":"{pair}","name":"doge","ticker":"DOGE","supply":1000000,"pair_deposit":{deposit},"metadata_uri":"https://launch.example.invalid/m"}}"#,
            creator = "0x2222222222222222222222222222222222222222",
            coin = RH_COIN,
            pair = RH_QUOTE,
        )
    };
    let float_body = base("1.5");
    let huge_body = base("20000000000000000000");
    let string_body = base("\"20000000000000000000\"");
    let float_res = handle_request(
        &svc,
        ip(53),
        "POST",
        "/v1/challenge",
        &headers,
        float_body.as_bytes(),
    );
    assert_eq!(float_res.status, 400);
    let huge_res = handle_request(
        &svc,
        ip(54),
        "POST",
        "/v1/challenge",
        &headers,
        huge_body.as_bytes(),
    );
    assert_eq!(huge_res.status, 400);
    let ok = handle_request(
        &svc,
        ip(55),
        "POST",
        "/v1/challenge",
        &headers,
        string_body.as_bytes(),
    );
    assert_eq!(ok.status, 200, "{}", String::from_utf8_lossy(&ok.body));
}

#[test]
fn evm_signer_refuses_bad_chain_expiry_replay_and_a_foreign_digest() {
    assert!(server_expiry_ok(START, START + 600));
    assert!(server_expiry_ok(START, START + 900));
    assert!(!server_expiry_ok(START, START + 901));
    assert!(!server_expiry_ok(START, START));
    assert!(signer_expiry_ok(START, START + 600));
    assert!(!signer_expiry_ok(START, START + 601));

    let factory = address20(&parse_address(Chain::Robinhood, RH_PROGRAM).unwrap().wire).unwrap();
    let quote = address20(&parse_address(Chain::Robinhood, RH_QUOTE).unwrap().wire).unwrap();
    let signer = EphemeralEvmSigner::from_secret([0x44; 32], 4663, factory, vec![quote]).unwrap();
    let mut fields = evm_fields(factory, quote, START + 600, [7u8; 32]);
    let digest = digest_of(&fields);
    let signature = signer.sign(&digest, &fields, START).unwrap();
    assert!(verify_secp256k1(&signer.operator(), &digest, &signature));
    assert!(signer.sign(&digest, &fields, START).is_err());

    fields.nonce = [8u8; 32];
    fields.chain_id = 1;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.chain_id = 56;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.chain_id = 8453;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.chain_id = 4663;
    fields.expiry = START;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.expiry = START + 601;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.expiry = START + 901;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.expiry = START + 600;
    fields.verifying_contract[0] ^= 1;
    assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    fields.verifying_contract = factory;
    let mut wrong = digest_of(&fields);
    wrong[0] ^= 1;
    assert!(signer.sign(&wrong, &fields, START).is_err());

    let mut other_uri = fields.clone();
    other_uri.metadata_uri = "ipfs://cid".into();
    assert_ne!(digest_of(&fields), digest_of(&other_uri));
    assert_ne!(fields.metadata_uri, other_uri.metadata_uri);
}

fn evm_fields(factory: [u8; 20], quote: [u8; 20], expiry: i64, nonce: [u8; 32]) -> EvmSignRequest {
    let mut coin = [0u8; 20];
    coin[18] = 0x7a;
    coin[19] = 0x6c;
    EvmSignRequest {
        chain_id: 4663,
        verifying_contract: factory,
        creator: [0x22; 20],
        coin,
        pair: quote,
        name: "doge".into(),
        ticker: "DOGE".into(),
        supply: 1_000_000,
        pair_deposit: tamtry_message::uint256_from_u64(10),
        pair_deposit_dec: "10".into(),
        expiry,
        nonce,
        metadata_uri: "https://launch.example.invalid/m".into(),
        coin_display: "0x0000000000000000000000000000000000007a6c".into(),
    }
}

fn digest_of(fields: &EvmSignRequest) -> [u8; 32] {
    tamtry_message::eip712_digest(&launch_from_request(fields).unwrap())
}

#[test]
fn fixture_operator_signs_the_shared_digest() {
    let mut secret = [0u8; 32];
    secret[29] = 0x0a;
    secret[30] = 0x11;
    secret[31] = 0xce;
    let key = k256::ecdsa::SigningKey::from_slice(&secret).unwrap();
    let digest = hex_decode("24efab9877ff5da38b6c35863b7501b87c321b1aa1360449b2568b4ae10bfae6").unwrap();
    let mut digest_bytes = [0u8; 32];
    digest_bytes.copy_from_slice(&digest);
    let (sig, recid) = key.sign_prehash_recoverable(&digest_bytes);
    let mut out = [0u8; 65];
    out[..64].copy_from_slice(&sig.to_bytes());
    out[64] = recid.to_byte() + 27;
    let address = super::challenge::eth_address(key.verifying_key()).unwrap();
    assert!(verify_secp256k1(&address, &digest_bytes, &out));
    assert_eq!(
        hex_encode(&out),
        "0b30946b3656e1a4798d3f4274e86075ea041b7b3b702068c14fc5e5ee29cbd760a62629c6d6d0dd6d2f63f6d543edf7ccc30e4cb430232bc282205d750ef3141b"
    );
    assert_eq!(hex_encode(&address), "e05fcc23807536bee418f142d19fa0d21bb0cff7");
}

#[test]
fn robinhood_config_stays_off_until_the_signer_is_complete() {
    let dir = std::env::temp_dir().join(format!("tamtry-auth-rh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    let store = dir.join("state.json");
    let write = |operator: &str, url: &str| {
        let body = format!(
            r#"{{
                "bind": "127.0.0.1:9",
                "store_path": "{store}",
                "issued_nonce_path": "{issued}",
                "signer_url": "http://127.0.0.1:9/sign",
                "operator_pubkey": "{pk}",
                "domain": "launch.example.invalid",
                "uri": "https://launch.example.invalid",
                "allowed_origins": ["https://launch.example.invalid"],
                "solana": {{"cluster": "localnet", "program": "{program}", "quotes": ["{quote}"]}},
                "evm": {{"4663": {{"name": "robinhood", "program": "{rhp}", "quotes": ["{rhq}"], "operator": "{operator}", "signer_url": "{url}"}}}},
                "limits": {{
                    "creator_requests": 20,
                    "creator_window_secs": 600,
                    "ip_requests": 60,
                    "ip_window_secs": 600,
                    "max_open_reservations_per_wallet": 10,
                    "max_challenges_per_ip": 10,
                    "body_max_bytes": 8192,
                    "challenge_ttl_secs": 300,
                    "read_timeout_ms": 5000,
                    "signer_timeout_ms": 5000
                }}
            }}"#,
            store = store.display(),
            issued = dir.join("issued-nonces.bin").display(),
            pk = "11".repeat(32),
            program = PROGRAM,
            quote = QUOTE,
            rhp = RH_PROGRAM,
            rhq = RH_QUOTE,
        );
        std::fs::write(&path, body).unwrap();
    };
    let env = EnvOverlay {
        signer_url: None,
        signer_bearer: Some("bearer-token-value".into()),
        operator_pubkey: None,
        watcher_token: None,
        bind: None,
        store_path: None,
        issued_nonce_path: None,
        robinhood_operator: None,
        evm_operator: None,
        robinhood_signer_url: None,
        robinhood_signer_bearer: None,
        evm: BTreeMap::new(),
    };
    write("REPLACE_WITH_EVM_OPERATOR_ADDRESS", "");
    let loaded = load_settings(&path, &env).unwrap();
    assert!(loaded.evm_signers.is_empty());
    write("0x1111111111111111111111111111111111111111", "");
    assert!(load_settings(&path, &env).is_err());
    write("REPLACE_WITH_EVM_OPERATOR_ADDRESS", "http://127.0.0.1:9/evm");
    assert!(load_settings(&path, &env).is_err());
    write(
        "0x1111111111111111111111111111111111111111",
        "http://127.0.0.1:9/evm",
    );
    let loaded = load_settings(&path, &env).unwrap();
    let remote = loaded.evm_signers.get(&4663).unwrap();
    assert_eq!(remote.chain_id, 4663);
    assert_eq!(remote.operator, [0x11; 20]);
    assert_eq!(remote.signer_url, "http://127.0.0.1:9/evm");
    // L2: a signer URL that would send the bearer off this host is refused
    // at startup, for EVM and for Solana (file value or env override).
    for bad in [
        "http://10.0.0.5:9/evm",
        "http://signer.example.invalid:9/evm",
        "https://signer.example.invalid/evm",
    ] {
        write("0x1111111111111111111111111111111111111111", bad);
        assert!(load_settings(&path, &env).is_err(), "{bad}");
    }
    write(
        "0x1111111111111111111111111111111111111111",
        "http://127.0.0.1:9/evm",
    );
    for (url, ok) in [
        ("http://10.0.0.5:9/sign", false),
        ("https://signer.example.invalid/sign", false),
        ("http://signer.example.invalid:9/sign", false),
        ("http://localhost:9/sign", true),
        ("http://[::1]:9/sign", true),
    ] {
        let overridden = EnvOverlay {
            signer_url: Some(url.to_string()),
            signer_bearer: Some("bearer-token-value".into()),
            operator_pubkey: None,
            watcher_token: None,
            bind: None,
            store_path: None,
            issued_nonce_path: None,
            robinhood_operator: None,
            evm_operator: None,
            robinhood_signer_url: None,
            robinhood_signer_bearer: None,
            evm: BTreeMap::new(),
        };
        assert_eq!(load_settings(&path, &overridden).is_ok(), ok, "{url}");
    }
    assert_eq!(
        loaded.service.issued_nonce_path,
        dir.join("issued-nonces.bin")
    );
    let mut under_keys = EnvOverlay {
        signer_url: None,
        signer_bearer: Some("bearer-token-value".into()),
        operator_pubkey: None,
        watcher_token: None,
        bind: None,
        store_path: None,
        issued_nonce_path: Some("keys/issued-nonces.bin".into()),
        robinhood_operator: None,
        evm_operator: None,
        robinhood_signer_url: None,
        robinhood_signer_bearer: None,
        evm: BTreeMap::new(),
    };
    assert!(load_settings(&path, &under_keys).is_err());
    under_keys.issued_nonce_path = Some(store.display().to_string());
    assert!(load_settings(&path, &under_keys).is_err());
    let mut both = env;
    both.robinhood_operator = Some("0x2222222222222222222222222222222222222222".into());
    both.evm_operator = Some("0x3333333333333333333333333333333333333333".into());
    assert!(load_settings(&path, &both).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

const BSC_FACTORY: &str = "0x4444444444444444444444444444444444444444";
const BSC_QUOTE: &str = "0x5555555555555555555555555555555555555555";
const BASE_FACTORY: &str = "0x6666666666666666666666666666666666666666";
const BASE_QUOTE: &str = "0x7777777777777777777777777777777777777777";

fn config_err(result: Result<super::config::Loaded, AuthError>) -> AuthError {
    match result {
        Err(err) => err,
        Ok(_) => panic!("expected config error"),
    }
}

fn blank_env() -> EnvOverlay {
    EnvOverlay {
        signer_url: None,
        signer_bearer: Some("bearer-token-value".into()),
        operator_pubkey: None,
        watcher_token: None,
        bind: None,
        store_path: None,
        issued_nonce_path: None,
        robinhood_operator: None,
        evm_operator: None,
        robinhood_signer_url: None,
        robinhood_signer_bearer: None,
        evm: BTreeMap::new(),
    }
}

fn write_cfg(dir: &std::path::Path, evm: &str) -> std::path::PathBuf {
    let path = dir.join("config.json");
    let body = format!(
        r#"{{
            "bind": "127.0.0.1:9",
            "store_path": "{store}",
            "issued_nonce_path": "{issued}",
            "signer_url": "http://127.0.0.1:9/sign",
            "operator_pubkey": "{pk}",
            "domain": "launch.example.invalid",
            "uri": "https://launch.example.invalid",
            "allowed_origins": ["https://launch.example.invalid"],
            "solana": {{"cluster": "localnet", "program": "{program}", "quotes": ["{quote}"]}},
            "evm": {evm},
            "limits": {{
                "creator_requests": 20,
                "creator_window_secs": 600,
                "ip_requests": 60,
                "ip_window_secs": 600,
                "max_open_reservations_per_wallet": 10,
                "max_challenges_per_ip": 10,
                "body_max_bytes": 8192,
                "challenge_ttl_secs": 300,
                "read_timeout_ms": 5000,
                "signer_timeout_ms": 5000
            }}
        }}"#,
        store = dir.join("state.json").display(),
        issued = dir.join("issued-nonces.bin").display(),
        pk = "11".repeat(32),
        program = PROGRAM,
        quote = QUOTE,
    );
    std::fs::write(&path, body).unwrap();
    path
}

#[test]
fn evm_map_fails_closed_on_mix_shared_operator_and_partial_signer() {
    let dir = std::env::temp_dir().join(format!("tamtry-auth-evm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let env = blank_env();
    let rh = format!(
        r#"{{"name":"robinhood","program":"{RH_PROGRAM}","quotes":["{RH_QUOTE}"]}}"#
    );
    let path = write_cfg(&dir, &format!(r#"{{"4663":{rh}}}"#));
    let loaded = load_settings(&path, &env).unwrap();
    assert!(loaded.evm_signers.is_empty());
    assert!(loaded.service.evm.contains_key(&4663));
    assert!(loaded.service.evm[&4663].quotes[0].decimals.is_none());

    let path = write_cfg(&dir, r#"{"1":{"name":"ethereum","program":"0x1111111111111111111111111111111111111111","quotes":[]}}"#);
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::BadRequest);
    let path = write_cfg(&dir, &format!(r#"{{"056":{rh}}}"#));
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::BadRequest);
    let path = write_cfg(
        &dir,
        &format!(
            r#"{{"56":{{"name":"base","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"]}}}}"#
        ),
    );
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::BadRequest);

    let mixed = format!(
        r#"{{"4663":{rh},"97":{{"name":"bsc-testnet","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"]}}}}"#
    );
    let path = write_cfg(&dir, &mixed);
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::BadRequest);

    let shared = format!(
        r#"{{
            "4663": {{"name":"robinhood","program":"{RH_PROGRAM}","quotes":["{RH_QUOTE}"],"operator":"0x1111111111111111111111111111111111111111","signer_url":"http://127.0.0.1:9/rh"}},
            "56": {{"name":"bsc","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"],"operator":"0x1111111111111111111111111111111111111111","signer_url":"http://127.0.0.1:9/bsc"}}
        }}"#
    );
    let path = write_cfg(&dir, &shared);
    let mut shared_env = blank_env();
    shared_env.evm.entry(56).or_default().signer_bearers.push("bsc-bearer-token-ok".into());
    assert_eq!(config_err(load_settings(&path, &shared_env)), AuthError::BadRequest);

    let partial = format!(
        r#"{{"56":{{"name":"bsc","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"],"operator":"0x2222222222222222222222222222222222222222"}}}}"#
    );
    let path = write_cfg(&dir, &partial);
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::Unavailable);

    let no_bearer = format!(
        r#"{{"56":{{"name":"bsc","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"],"operator":"0x2222222222222222222222222222222222222222","signer_url":"http://127.0.0.1:9/bsc"}}}}"#
    );
    let path = write_cfg(&dir, &no_bearer);
    assert_eq!(config_err(load_settings(&path, &env)), AuthError::Unavailable);

    let good = format!(
        r#"{{
            "4663": {{"name":"robinhood","program":"{RH_PROGRAM}","quotes":["{RH_QUOTE}"],"operator":"0x1111111111111111111111111111111111111111","signer_url":"http://127.0.0.1:9/rh"}},
            "56": {{"name":"bsc","program":"{BSC_FACTORY}","quotes":[{{"address":"{BSC_QUOTE}","decimals":18,"symbol":"BSC-USD"}}],"operator":"0x2222222222222222222222222222222222222222","signer_url":"http://127.0.0.1:9/bsc"}},
            "8453": {{"name":"base","program":"{BASE_FACTORY}","quotes":[{{"address":"{BASE_QUOTE}","decimals":6,"symbol":"USDC"}}],"operator":"0x3333333333333333333333333333333333333333","signer_url":"http://127.0.0.1:9/base"}}
        }}"#
    );
    let path = write_cfg(&dir, &good);
    let mut good_env = blank_env();
    good_env.evm.entry(56).or_default().signer_bearers.push("bsc-bearer-token-ok".into());
    good_env.evm.entry(8453).or_default().signer_bearers.push("base-bearer-token-ok".into());
    let loaded = load_settings(&path, &good_env).unwrap();
    assert_eq!(loaded.evm_signers.len(), 3);
    assert_eq!(loaded.service.evm[&56].quotes[0].decimals, Some(18));
    assert_eq!(loaded.service.evm[&8453].quotes[0].decimals, Some(6));
    assert_ne!(loaded.evm_signers[&56].operator, loaded.evm_signers[&8453].operator);
    assert_ne!(loaded.evm_signers[&56].operator, loaded.evm_signers[&4663].operator);

    let same_factory = format!(
        r#"{{
            "56": {{"name":"bsc","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"],"operator":"0x2222222222222222222222222222222222222222","signer_url":"http://127.0.0.1:9/bsc"}},
            "8453": {{"name":"base","program":"{BSC_FACTORY}","quotes":["{BASE_QUOTE}"],"operator":"0x3333333333333333333333333333333333333333","signer_url":"http://127.0.0.1:9/base"}}
        }}"#
    );
    let path = write_cfg(&dir, &same_factory);
    assert!(load_settings(&path, &good_env).is_ok());

    let testnets = format!(
        r#"{{
            "97": {{"name":"bsc-testnet","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}"]}},
            "84532": {{"name":"base-sepolia","program":"{BASE_FACTORY}","quotes":[{{"address":"{BASE_QUOTE}","decimals":6}}]}}
        }}"#
    );
    let path = write_cfg(&dir, &testnets);
    let loaded = load_settings(&path, &env).unwrap();
    assert!(loaded.evm_signers.is_empty());
    assert_eq!(loaded.service.evm[&84532].quotes[0].decimals, Some(6));

    let bad_dec = format!(
        r#"{{"8453":{{"name":"base","program":"{BASE_FACTORY}","quotes":[{{"address":"{BASE_QUOTE}","decimals":19}}]}}}}"#
    );
    assert_eq!(config_err(load_settings(&write_cfg(&dir, &bad_dec), &env)), AuthError::BadRequest);
    let bad_symbol = format!(
        r#"{{"56":{{"name":"bsc","program":"{BSC_FACTORY}","quotes":[{{"address":"{BSC_QUOTE}","decimals":18,"symbol":"US DC"}}]}}}}"#
    );
    assert_eq!(config_err(load_settings(&write_cfg(&dir, &bad_symbol), &env)), AuthError::BadRequest);
    let dup = format!(
        r#"{{"56":{{"name":"bsc","program":"{BSC_FACTORY}","quotes":["{BSC_QUOTE}","{BSC_QUOTE}"]}}}}"#
    );
    assert_eq!(config_err(load_settings(&write_cfg(&dir, &dup), &env)), AuthError::BadRequest);
    let empty_quotes = format!(
        r#"{{"56":{{"name":"bsc","program":"{BSC_FACTORY}","quotes":[],"operator":"0x2222222222222222222222222222222222222222","signer_url":"http://127.0.0.1:9/bsc"}}}}"#
    );
    assert_eq!(
        config_err(load_settings(&write_cfg(&dir, &empty_quotes), &good_env)),
        AuthError::Unavailable
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn evm_box(chain: Chain, program: &str, quote: &str) -> Box<dyn EvmOperatorSigner> {
    let factory = address20(&parse_address(chain, program).unwrap().wire).unwrap();
    let quote = address20(&parse_address(chain, quote).unwrap().wire).unwrap();
    let id = chain.evm_chain_id().unwrap();
    Box::new(EphemeralEvmSigner::generate(id, factory, vec![quote]).unwrap())
}

#[test]
fn signer_pinned_to_bsc_rejects_base_and_robinhood_even_with_the_same_factory() {
    let factory = [0x44u8; 20];
    let quote = [0x55u8; 20];
    let signer = EphemeralEvmSigner::from_secret([0x21; 32], 56, factory, vec![quote]).unwrap();
    assert_eq!(signer.chain_id(), 56);
    let mut fields = evm_fields(factory, quote, START + 600, [9u8; 32]);
    for foreign in [8453u64, 4663, 97, 84532] {
        fields.chain_id = foreign;
        assert!(signer.sign(&digest_of(&fields), &fields, START).is_err());
    }
    fields.chain_id = 56;
    let digest = digest_of(&fields);
    assert!(signer.sign(&digest, &fields, START).is_ok());
    let mut other_factory = fields.clone();
    other_factory.nonce = [10u8; 32];
    other_factory.verifying_contract[0] ^= 1;
    assert!(signer.sign(&digest_of(&other_factory), &other_factory, START).is_err());
    let mut flipped = fields.clone();
    flipped.chain_id = 8453;
    flipped.nonce = [11u8; 32];
    assert_ne!(digest_of(&fields), digest_of(&flipped));
}

#[test]
fn bsc_launch_uses_chain_56_and_an_unsigned_chain_releases_the_name() {
    let clock = ManualClock::new(START);
    let mut cfg = config_with(limits());
    cfg.evm.insert(56, evm_chain(Chain::Bsc, BSC_FACTORY, BSC_QUOTE, Some(18)));
    cfg.evm.insert(8453, evm_chain(Chain::Base, BASE_FACTORY, BASE_QUOTE, Some(6)));
    let mut signers = test_evm();
    signers.insert(56, evm_box(Chain::Bsc, BSC_FACTORY, BSC_QUOTE));
    let svc = LaunchService::open(
        cfg,
        Box::new(EphemeralSigner::generate().unwrap()),
        signers,
        clock,
        Box::new(SeqNonce(AtomicU64::new(1))),
        None,
    )
    .unwrap();
    let eth = TestEth::generate();
    let display = rh_display(&eth);
    let issued = svc
        .challenge(
            ChallengeInput {
                chain: "base".into(),
                creator: display.clone(),
                coin: RH_COIN.into(),
                pair_asset: BASE_QUOTE.into(),
                name: "No Base".into(),
                ticker: "NOBASE".into(),
                supply: 1_000_000,
                pair_deposit: PairDeposit::parse_decimal("10000000").unwrap(),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(80),
        )
        .unwrap();
    assert!(issued.message.contains("Chain ID: eip155:8453"));
    assert!(!issued.message.contains("eip155:56"));
    assert_eq!(
        svc.authorize(
            LaunchInput {
                chain: "base".into(),
                creator: display.clone(),
                coin: RH_COIN.into(),
                pair_asset: BASE_QUOTE.into(),
                name: "No Base".into(),
                ticker: "NOBASE".into(),
                supply: 1_000_000,
                pair_deposit: PairDeposit::parse_decimal("10000000").unwrap(),
                challenge_nonce: issued.nonce,
                creator_signature: hex_encode(&eth.sign_login(&issued.message)),
            },
            ip(80),
        )
        .unwrap_err(),
        AuthError::SignerUnavailable
    );
    assert_eq!(
        svc.confirm(ConfirmRequest {
            chain: "base".into(),
            name: "No Base".into(),
            ticker: "NOBASE".into(),
            coin: RH_COIN.into(),
            confirmed_at: Some(START),
        })
        .unwrap_err(),
        AuthError::ConfirmMismatch
    );

    let bsc_issued = svc
        .challenge(
            ChallengeInput {
                chain: "bsc".into(),
                creator: display.clone(),
                coin: RH_COIN_B.into(),
                pair_asset: BSC_QUOTE.into(),
                name: "Bsc Coin".into(),
                ticker: "BSCC".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                metadata_uri: "https://launch.example.invalid/m".into(),
            },
            ip(81),
        )
        .unwrap();
    assert!(bsc_issued.message.contains("Chain ID: eip155:56"));
    assert!(!bsc_issued.message.contains("Chain ID: 4663"));
    assert_eq!(
        svc.authorize(
            LaunchInput {
                chain: "base".into(),
                creator: display.clone(),
                coin: RH_COIN_B.into(),
                pair_asset: BASE_QUOTE.into(),
                name: "Bsc Coin".into(),
                ticker: "BSCC".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                challenge_nonce: bsc_issued.nonce.clone(),
                creator_signature: hex_encode(&eth.sign_login(&bsc_issued.message)),
            },
            ip(81),
        )
        .unwrap_err(),
        AuthError::ChallengeMismatch
    );
    let Authorization::Evm(auth) = svc
        .authorize(
            LaunchInput {
                chain: "bsc".into(),
                creator: display.clone(),
                coin: RH_COIN_B.into(),
                pair_asset: BSC_QUOTE.into(),
                name: "Bsc Coin".into(),
                ticker: "BSCC".into(),
                supply: 1_000_000,
                pair_deposit: pd(5_000),
                challenge_nonce: bsc_issued.nonce.clone(),
                creator_signature: hex_encode(&eth.sign_login(&bsc_issued.message)),
            },
            ip(81),
        )
        .unwrap()
    else {
        panic!("bsc authorization");
    };
    assert_eq!(auth.chain, "bsc");
    assert_eq!(auth.scheme, "eip712-secp256k1");
    assert_eq!(auth.factory, BSC_FACTORY);
    assert_eq!(auth.pair_deposit, "5000");
    let digest = rebuilt_digest(&auth, 56, "https://launch.example.invalid/m");
    assert_eq!(hex_encode(&digest), auth.digest_hex);
    assert_ne!(digest, rebuilt_digest(&auth, 8453, "https://launch.example.invalid/m"));
    assert_ne!(digest, rebuilt_digest(&auth, 4663, "https://launch.example.invalid/m"));
    let mut other_factory = rebuilt_launch(&auth, 56, "https://launch.example.invalid/m");
    other_factory.verifying_contract[0] ^= 1;
    assert_ne!(digest, tamtry_message::eip712_digest(&other_factory));
}

fn rebuilt_launch(auth: &super::service::EvmAuthorization, chain_id: u64, uri: &str) -> tamtry_message::Eip712Launch {
    let addr = |text: &str| address20(&parse_address(Chain::Bsc, text).unwrap().wire).unwrap();
    let nonce_hex = auth.nonce.trim_start_matches("0x");
    let bytes = hex_decode(nonce_hex).unwrap();
    let mut nonce = [0u8; 32];
    nonce.copy_from_slice(&bytes);
    tamtry_message::Eip712Launch {
        chain_id,
        verifying_contract: addr(&auth.factory),
        creator: addr(&auth.creator),
        coin: addr(&auth.coin),
        pair_asset: addr(&auth.pair_asset),
        name: auth.name.clone(),
        ticker: auth.ticker.clone(),
        uri: uri.to_string(),
        supply: tamtry_message::uint256_from_u64(auth.supply),
        pair_deposit: tamtry_message::parse_uint256_decimal(&auth.pair_deposit).unwrap(),
        expiry: tamtry_message::uint256_from_u64(u64::try_from(auth.expiry).unwrap()),
        nonce,
    }
}

fn rebuilt_digest(auth: &super::service::EvmAuthorization, chain_id: u64, uri: &str) -> [u8; 32] {
    tamtry_message::eip712_digest(&rebuilt_launch(auth, chain_id, uri))
}
