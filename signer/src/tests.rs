//! Policy and wire tests. Keys exist only in memory or in a mode-0600 temp file.

use super::*;
use crate::config::{aux_path_allowed, load_config};
use crate::engine::HttpReply;
use crate::key::{hex_encode, OperatorKey, Scheme};
use crate::nonce::NonceLog;
use sha3::Digest;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tamtry_message::{
    authorization_hash, canonical_message, eip712_digest, uint256_from_u64, Eip712Launch,
};

const NOW: i64 = 1_700_000_000;
const BEARER: &str = "test-bearer-token-ok";
const COIN_B58: &str = "5NkPKLCv2vg4myCZRkw7441Rj2cS6hDAXbFa5rrrtagc";
const URI: &str = "https://launch.example.invalid/m";

struct Fixture {
    dir: PathBuf,
    engine: Engine,
    nonce_path: PathBuf,
}

impl Fixture {
    fn solana() -> Self {
        Self::open(false, None, 60)
    }

    fn evm() -> Self {
        Self::open(true, None, 60)
    }

    fn open(evm: bool, cap: Option<u32>, rate: u32) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "tamtry-signer-{}-{}-{}",
            std::process::id(),
            if evm { "evm" } else { "sol" },
            unique()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let nonce_path = dir.join("nonces.bin");
        std::fs::write(&nonce_path, []).unwrap();
        let key_path = dir.join("operator.hex");
        let secret = if evm { [0x44u8; 32] } else { [0x11u8; 32] };
        let scheme = if evm { Scheme::Evm } else { Scheme::Solana };
        let key = OperatorKey::from_secret(&secret, scheme).unwrap();
        std::fs::write(&key_path, hex_encode(&secret)).unwrap();
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let config_path = dir.join("signer.json");
        std::fs::write(
            &config_path,
            sample_config(&key, &nonce_path, evm, cap, rate),
        )
        .unwrap();
        let config = load_config(&config_path).unwrap();
        let nonces = NonceLog::open(&nonce_path).unwrap();
        let engine = Engine::open(config, key, token_hash(BEARER), nonces).unwrap();
        Self {
            dir,
            engine,
            nonce_path,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unique() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn sample_config(
    key: &OperatorKey,
    nonce: &std::path::Path,
    evm: bool,
    cap: Option<u32>,
    rate: u32,
) -> String {
    let cap = match cap {
        Some(n) => n.to_string(),
        None => "null".to_string(),
    };
    let public = key.public_text().unwrap();
    if evm {
        format!(
            r#"{{
                "bind": "127.0.0.1:8788",
                "chain_id": "97",
                "program": "{factory}",
                "quotes": ["{quote}"],
                "operator_pubkey": "{public}",
                "nonce_path": "{nonce}",
                "max_signatures": {cap},
                "max_requests_per_minute": {rate}
            }}"#,
            factory = factory(),
            quote = quote_evm(),
            nonce = nonce.display(),
        )
    } else {
        format!(
            r#"{{
                "bind": "127.0.0.1:8787",
                "chain_id": "solana-devnet",
                "program": "{program}",
                "quotes": ["{quote}"],
                "operator_pubkey": "{public}",
                "nonce_path": "{nonce}",
                "max_signatures": {cap},
                "max_requests_per_minute": {rate}
            }}"#,
            program = b58(&[9u8; 32]),
            quote = b58(&[3u8; 32]),
            nonce = nonce.display(),
        )
    }
}

fn b58(bytes: &[u8; 32]) -> String {
    bs58::encode(bytes).into_string()
}

fn factory() -> String {
    format!("0x{}", "22".repeat(20))
}

fn quote_evm() -> String {
    format!("0x{}", "33".repeat(20))
}

fn coin_evm() -> String {
    format!("0x{}7a6c", "11".repeat(18))
}

fn creator_evm() -> String {
    format!("0x{}", "44".repeat(20))
}

fn headers() -> Vec<(String, String)> {
    vec![
        ("content-type".into(), "application/json".into()),
        ("authorization".into(), format!("Bearer {BEARER}")),
    ]
}

fn post(engine: &Engine, body: &[u8], now: i64) -> HttpReply {
    let decided = engine.handle("POST", "/sign", &headers(), body, now);
    HttpReply {
        status: decided.status,
        body: decided.body,
    }
}

fn solana_request(expiry: i64, nonce: [u8; 32], name: &str) -> Vec<u8> {
    let coin = bs58::decode(COIN_B58).into_vec().unwrap();
    let mut coin_bytes = [0u8; 32];
    coin_bytes.copy_from_slice(&coin);
    let program = [9u8; 32];
    let creator = [1u8; 32];
    let pair = [3u8; 32];
    let canonical = canonical_message(
        "solana-devnet",
        &program,
        &creator,
        &coin_bytes,
        &pair,
        name,
        "DOGE",
        URI,
        1_000_000,
        50,
        expiry,
        &nonce,
    );
    let payload = authorization_hash(&canonical);
    serde_json::json!({
        "message_hex": hex_encode(&canonical),
        "payload_hex": hex_encode(&payload),
        "fields": {
            "domain": "Tamtry Launchpad",
            "version": 2,
            "chain_id": "solana-devnet",
            "program_hex": hex_encode(&program),
            "creator_hex": hex_encode(&creator),
            "coin_hex": hex_encode(&coin_bytes),
            "pair_hex": hex_encode(&pair),
            "name": name,
            "ticker": "DOGE",
            "supply": 1_000_000,
            "pair_deposit": 50,
            "expiry": expiry,
            "nonce_hex": hex_encode(&nonce),
            "coin_display": COIN_B58,
            "metadata_uri": URI
        }
    })
    .to_string()
    .into_bytes()
}

fn evm_request(expiry: i64, nonce: [u8; 32]) -> (Vec<u8>, [u8; 32]) {
    let factory_bytes = addr(&factory());
    let creator = addr(&creator_evm());
    let coin = addr(&coin_evm());
    let pair = addr(&quote_evm());
    let launch = Eip712Launch {
        chain_id: 97,
        verifying_contract: factory_bytes,
        creator,
        coin,
        pair_asset: pair,
        name: "doge".into(),
        ticker: "DOGE".into(),
        uri: URI.into(),
        supply: uint256_from_u64(1_000_000),
        pair_deposit: uint256_from_u64(50),
        expiry: uint256_from_u64(u64::try_from(expiry).unwrap()),
        nonce,
    };
    let digest = eip712_digest(&launch);
    let body = serde_json::json!({
        "scheme": "eip712-secp256k1",
        "digest_hex": hex_encode(&digest),
        "domain": {
            "name": "Tamtry Launchpad",
            "version": "1",
            "chain_id": 97,
            "verifying_contract": factory()
        },
        "fields": {
            "creator": creator_evm(),
            "coin": coin_evm(),
            "pair": quote_evm(),
            "name": "doge",
            "ticker": "DOGE",
            "supply": "1000000",
            "pair_deposit": "50",
            "expiry": expiry.to_string(),
            "nonce": format!("0x{}", hex_encode(&nonce)),
            "metadata_uri": URI,
            "coin_display": coin_evm()
        }
    })
    .to_string()
    .into_bytes();
    (body, digest)
}

fn addr(text: &str) -> [u8; 20] {
    let body = text.strip_prefix("0x").unwrap();
    let bytes = crate::key::decode_hex_exact(body, 20).unwrap();
    let mut out = [0u8; 20];
    out.copy_from_slice(&bytes);
    out
}

fn signature_hex(reply: &HttpReply) -> String {
    let value: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    value["signature_hex"].as_str().unwrap().to_string()
}

#[test]
fn solana_signature_verifies_the_payload_only() {
    let fix = Fixture::solana();
    let nonce = [4u8; 32];
    let body = solana_request(NOW + 60, nonce, "doge");
    let reply = post(&fix.engine, &body, NOW);
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let hex = signature_hex(&reply);
    let bytes = crate::key::decode_hex_exact(&hex, 64).unwrap();
    let mut sig = [0u8; 64];
    sig.copy_from_slice(&bytes);
    let secret = [0x11u8; 32];
    let key = ed25519_dalek::SigningKey::from_bytes(&secret);
    let payload = authorization_hash(&canonical_message(
        "solana-devnet",
        &[9u8; 32],
        &[1u8; 32],
        &bs58_32(COIN_B58),
        &[3u8; 32],
        "doge",
        "DOGE",
        URI,
        1_000_000,
        50,
        NOW + 60,
        &nonce,
    ));
    key.verifying_key()
        .verify_strict(&payload, &ed25519_dalek::Signature::from_bytes(&sig))
        .unwrap();
    assert_eq!(std::fs::metadata(&fix.nonce_path).unwrap().len(), 32);
}

#[test]
fn evm_signature_recovers_the_pinned_operator() {
    let fix = Fixture::evm();
    let (body, digest) = evm_request(NOW + 60, [5u8; 32]);
    let reply = post(&fix.engine, &body, NOW);
    assert_eq!(
        reply.status,
        200,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let hex = signature_hex(&reply);
    assert_eq!(hex.len(), 130);
    let bytes = crate::key::decode_hex_exact(&hex, 65).unwrap();
    assert!(bytes[64] == 27 || bytes[64] == 28);
    let recid = k256::ecdsa::RecoveryId::try_from(bytes[64] - 27).unwrap();
    let sig = k256::ecdsa::Signature::from_slice(&bytes[..64]).unwrap();
    let recovered = k256::ecdsa::VerifyingKey::recover_from_prehash(&digest, &sig, recid).unwrap();
    let expect = OperatorKey::from_secret(&[0x44u8; 32], Scheme::Evm)
        .unwrap()
        .public_text()
        .unwrap();
    let point = recovered.to_sec1_point(false);
    let hash = sha3::Keccak256::digest(&point.as_bytes()[1..]);
    let mut addr = [0u8; 20];
    addr.copy_from_slice(&hash[12..]);
    assert_eq!(format!("0x{}", hex_encode(&addr)), expect);
}

#[test]
fn wrong_bearer_wrong_chain_and_bad_json_do_not_burn_a_nonce() {
    let fix = Fixture::solana();
    let mut headers = headers();
    headers[1].1 = "Bearer not-the-token!!".into();
    let body = solana_request(NOW + 60, [6u8; 32], "doge");
    let reply = fix.engine.handle("POST", "/sign", &headers, &body, NOW);
    assert_eq!(reply.status, 401);
    let mut bad = body.clone();
    bad.extend_from_slice(br#", "extra": true}"#);
    assert_eq!(post(&fix.engine, &bad, NOW).status, 400);
    let mut fields = serde_json::from_slice::<serde_json::Value>(&body).unwrap();
    fields["fields"]["chain_id"] = serde_json::Value::String("solana-mainnet".into());
    assert_eq!(
        post(&fix.engine, fields.to_string().as_bytes(), NOW).status,
        400
    );
    assert_eq!(std::fs::metadata(&fix.nonce_path).unwrap().len(), 0);
}

#[test]
fn expiry_supply_quote_suffix_and_digest_are_strict() {
    let fix = Fixture::solana();
    assert_eq!(
        post(&fix.engine, &solana_request(NOW, [7u8; 32], "doge"), NOW).status,
        400
    );
    assert_eq!(
        post(
            &fix.engine,
            &solana_request(NOW + 601, [7u8; 32], "doge"),
            NOW
        )
        .status,
        400
    );
    assert_eq!(
        post(
            &fix.engine,
            &solana_request(NOW + 600, [8u8; 32], "doge"),
            NOW
        )
        .status,
        200
    );
    let mut early =
        serde_json::from_slice::<serde_json::Value>(&solana_request(NOW + 60, [9u8; 32], "Doge"))
            .unwrap();
    assert_eq!(
        post(&fix.engine, early.to_string().as_bytes(), NOW).status,
        400
    );
    early["fields"]["name"] = serde_json::Value::String("doge".into());
    early["fields"]["ticker"] = serde_json::Value::String("doge".into());
    assert_eq!(
        post(&fix.engine, early.to_string().as_bytes(), NOW).status,
        400
    );
    let mut supply =
        serde_json::from_slice::<serde_json::Value>(&solana_request(NOW + 60, [10u8; 32], "doge"))
            .unwrap();
    supply["fields"]["supply"] = serde_json::json!(999_999);
    assert_eq!(
        post(&fix.engine, supply.to_string().as_bytes(), NOW).status,
        400
    );
    let mut quote =
        serde_json::from_slice::<serde_json::Value>(&solana_request(NOW + 60, [11u8; 32], "doge"))
            .unwrap();
    quote["fields"]["pair_hex"] = serde_json::Value::String(hex_encode(&[5u8; 32]));
    assert_eq!(
        post(&fix.engine, quote.to_string().as_bytes(), NOW).status,
        400
    );
    let mut uri =
        serde_json::from_slice::<serde_json::Value>(&solana_request(NOW + 60, [12u8; 32], "doge"))
            .unwrap();
    uri["fields"]["metadata_uri"] =
        serde_json::Value::String("https://user@launch.example.invalid/m".into());
    assert_eq!(
        post(&fix.engine, uri.to_string().as_bytes(), NOW).status,
        400
    );
    assert_eq!(std::fs::metadata(&fix.nonce_path).unwrap().len(), 32);

    let evm = Fixture::evm();
    let (mut body, _) = evm_request(NOW + 60, [13u8; 32]);
    let mut value: serde_json::Value = serde_json::from_slice(&body).unwrap();
    value["digest_hex"] = serde_json::Value::String("ab".repeat(32));
    assert_eq!(
        post(&evm.engine, value.to_string().as_bytes(), NOW).status,
        400
    );
    value = serde_json::from_slice(&body).unwrap();
    value["domain"]["chain_id"] = serde_json::json!(56);
    assert_eq!(
        post(&evm.engine, value.to_string().as_bytes(), NOW).status,
        400
    );
    value = serde_json::from_slice(&body).unwrap();
    value["fields"]["pair_deposit"] = serde_json::Value::String("0".into());
    assert_eq!(
        post(&evm.engine, value.to_string().as_bytes(), NOW).status,
        400
    );
    body[0] = b'x';
    assert_eq!(post(&evm.engine, &body, NOW).status, 400);
    assert_eq!(std::fs::metadata(&evm.nonce_path).unwrap().len(), 0);
}

#[test]
fn solana_signer_accepts_a_mint_without_tagc() {
    let fix = Fixture::solana();
    let coin_bytes = [4u8; 32];
    let display = bs58::encode(coin_bytes).into_string();
    assert!(!display.ends_with("tagc"));
    let program = [9u8; 32];
    let creator = [1u8; 32];
    let pair = [3u8; 32];
    let nonce = [21u8; 32];
    let expiry = NOW + 60;
    let canonical = canonical_message(
        "solana-devnet",
        &program,
        &creator,
        &coin_bytes,
        &pair,
        "doge",
        "DOGE",
        URI,
        1_000_000,
        50,
        expiry,
        &nonce,
    );
    let payload = authorization_hash(&canonical);
    let body = serde_json::json!({
        "message_hex": hex_encode(&canonical),
        "payload_hex": hex_encode(&payload),
        "fields": {
            "domain": "Tamtry Launchpad",
            "version": 2,
            "chain_id": "solana-devnet",
            "program_hex": hex_encode(&program),
            "creator_hex": hex_encode(&creator),
            "coin_hex": hex_encode(&coin_bytes),
            "pair_hex": hex_encode(&pair),
            "name": "doge",
            "ticker": "DOGE",
            "supply": 1_000_000,
            "pair_deposit": 50,
            "expiry": expiry,
            "nonce_hex": hex_encode(&nonce),
            "coin_display": display,
            "metadata_uri": URI
        }
    })
    .to_string();
    assert_eq!(post(&fix.engine, body.as_bytes(), NOW).status, 200);
}

#[test]
fn replay_is_refused_after_restart_and_a_cap_stops_the_second_nonce() {
    let fix = Fixture::solana();
    let body = solana_request(NOW + 60, [14u8; 32], "doge");
    assert_eq!(post(&fix.engine, &body, NOW).status, 200);
    assert_eq!(post(&fix.engine, &body, NOW).status, 400);
    let config = load_config(&fix.dir.join("signer.json")).unwrap();
    let key = OperatorKey::from_secret(&[0x11u8; 32], Scheme::Solana).unwrap();
    let restarted = Engine::open(
        config,
        key,
        token_hash(BEARER),
        NonceLog::open(&fix.nonce_path).unwrap(),
    )
    .unwrap();
    assert_eq!(post(&restarted, &body, NOW).status, 400);
    assert_eq!(std::fs::metadata(&fix.nonce_path).unwrap().len(), 32);

    let capped = Fixture::open(false, Some(1), 60);
    assert_eq!(
        post(
            &capped.engine,
            &solana_request(NOW + 30, [15u8; 32], "doge"),
            NOW
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &capped.engine,
            &solana_request(NOW + 30, [16u8; 32], "doge"),
            NOW
        )
        .status,
        503
    );
    assert_eq!(std::fs::metadata(&capped.nonce_path).unwrap().len(), 32);
}

#[test]
fn rate_limit_stops_a_second_request_without_signing_it() {
    let fix = Fixture::open(false, None, 1);
    assert_eq!(
        post(
            &fix.engine,
            &solana_request(NOW + 60, [17u8; 32], "doge"),
            NOW
        )
        .status,
        200
    );
    assert_eq!(
        post(
            &fix.engine,
            &solana_request(NOW + 60, [18u8; 32], "doge"),
            NOW
        )
        .status,
        429
    );
    assert_eq!(std::fs::metadata(&fix.nonce_path).unwrap().len(), 32);
    assert_eq!(
        post(
            &fix.engine,
            &solana_request(NOW + 120, [19u8; 32], "doge"),
            NOW + 61
        )
        .status,
        200
    );
}

#[test]
fn evm_body_is_rejected_by_a_solana_signer() {
    let fix = Fixture::solana();
    let (body, _) = evm_request(NOW + 60, [20u8; 32]);
    assert_eq!(post(&fix.engine, &body, NOW).status, 400);
    assert_eq!(std::fs::metadata(&fix.nonce_path).unwrap().len(), 0);
}

#[test]
fn health_and_loopback_bind_rules() {
    let fix = Fixture::solana();
    let health = fix.engine.handle("GET", "/health", &[], b"", NOW);
    assert_eq!(health.status, 200);
    assert!(String::from_utf8_lossy(&health.body).contains("ok"));
    assert_eq!(
        fix.engine
            .handle("GET", "/sign", &headers(), b"", NOW)
            .status,
        405
    );
    assert!(!crate::config::bind_allowed(
        "0.0.0.0:8787".parse().unwrap()
    ));
    assert!(!crate::config::bind_allowed(
        "127.0.0.2:8787".parse().unwrap()
    ));
    assert!(!crate::config::bind_allowed(
        "10.0.0.5:8787".parse().unwrap()
    ));
    assert!(crate::config::bind_allowed(
        "127.0.0.1:8787".parse().unwrap()
    ));
    assert!(crate::config::bind_allowed("[::1]:8787".parse().unwrap()));
    assert!(!aux_path_allowed(std::path::Path::new("keys/nonces.bin")));
    assert!(!aux_path_allowed(std::path::Path::new(
        "/etc/tamtry/operator.key"
    )));
}

#[test]
fn key_file_must_be_outside_the_workdir_and_owner_only() {
    let dir = std::env::temp_dir().join(format!("tamtry-signer-key-{}", unique()));
    std::fs::create_dir_all(&dir).unwrap();
    let outside = dir.join("operator.hex");
    std::fs::write(&outside, "11".repeat(32)).unwrap();
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(load_key_file(&outside, Scheme::Solana).is_err());
    std::fs::set_permissions(&outside, std::fs::Permissions::from_mode(0o600)).unwrap();
    let key = load_key_file(&outside, Scheme::Solana).unwrap();
    assert_eq!(format!("{key:?}"), "OperatorKey");
    assert!(!format!("{key:?}").contains("111111"));
    let inside = std::env::current_dir()
        .unwrap()
        .join(format!("tamtry-signer-key-{}.hex", unique()));
    std::fs::write(&inside, "11".repeat(32)).unwrap();
    std::fs::set_permissions(&inside, std::fs::Permissions::from_mode(0o600)).unwrap();
    let cleanup = scopeguard_file(inside.clone());
    assert!(load_key_file(&inside, Scheme::Solana).is_err());
    drop(cleanup);
    let _ = std::fs::remove_dir_all(&dir);
}

struct FileGuard(PathBuf);
impl Drop for FileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn scopeguard_file(path: PathBuf) -> FileGuard {
    FileGuard(path)
}

#[test]
fn http_round_trip_matches_the_server_parser() {
    let fix = Fixture::solana();
    let engine = Arc::new(
        Engine::open(
            load_config(&fix.dir.join("signer.json")).unwrap(),
            OperatorKey::from_secret(&[0x11u8; 32], Scheme::Solana).unwrap(),
            token_hash(BEARER),
            NonceLog::open(&fix.nonce_path).unwrap(),
        )
        .unwrap(),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = serve(listener, engine);
    });
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let body = solana_request(now + 120, [21u8; 32], "doge");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let head = format!(
        "POST /sign HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {BEARER}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(&body).unwrap();
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf).unwrap();
    let text = String::from_utf8(buf).unwrap();
    let (head, resp) = text.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    let parsed: serde_json::Value = serde_json::from_str(resp).unwrap();
    assert_eq!(parsed["signature_hex"].as_str().unwrap().len(), 128);
    assert!(parsed.get("error").is_none());
}

fn bs58_32(text: &str) -> [u8; 32] {
    let bytes = bs58::decode(text).into_vec().unwrap();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    out
}
