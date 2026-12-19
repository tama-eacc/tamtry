//! Operator signer.
//!
//! The process never holds the operator key. [`RemoteSigner`] asks an external
//! signer (hardware wallet or a multisig service) and checks the returned
//! signature against the configured operator public key.
//!
//! Mutual authentication:
//! * this process sends `Authorization: Bearer` from `TAMTRY_SIGNER_BEARER`
//!   (environment only, never a config file);
//! * the signer proves it holds the operator key by returning a signature that
//!   verifies under the configured public key.
//!
//! The signer must re-validate every field before it signs. The server is not
//! a trusted policy engine from the signer's point of view. The checklist is
//! in `THREAT_MODEL.md`.

use crate::error::AuthError;
use crate::util::{hex_decode, hex_encode, SecretString};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;
use tamtry_message::{
    authorization_hash, canonical_message, is_solana_chain_id, DOMAIN, MESSAGE_VERSION,
};

#[derive(Clone, Debug, Serialize)]
pub struct SignFields {
    pub domain: String,
    pub version: u8,
    pub chain_id: String,
    pub program_hex: String,
    pub creator_hex: String,
    pub coin_hex: String,
    pub pair_hex: String,
    pub name: String,
    pub ticker: String,
    pub supply: u64,
    pub pair_deposit: u64,
    pub expiry: i64,
    pub nonce_hex: String,
    /// Canonical coin text. EVM coins must end in `7a6c`. A Solana `tagc` suffix is optional.
    pub coin_display: String,
    /// Metadata URI whose SHA-256 is inside the canonical preimage.
    pub metadata_uri: String,
}

pub trait OperatorSigner: Send + Sync {
    fn public_key(&self) -> [u8; 32];
    /// `payload` is the 32-byte [`authorization_hash`] of the canonical message.
    /// Implementations sign those bytes and nothing else.
    fn sign(&self, payload: &[u8], fields: &SignFields) -> Result<[u8; 64], AuthError>;
}

pub fn verify_ed25519(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(public) else {
        return false;
    };
    let Ok(sig) = Signature::from_slice(signature) else {
        return false;
    };
    key.verify_strict(message, &sig).is_ok()
}

/// In-memory ed25519 key. Compiled only for `cargo test`. The server binary
/// does not include this type and has no path that generates a key.
#[cfg(test)]
pub struct EphemeralSigner {
    key: ed25519_dalek::SigningKey,
}

#[cfg(test)]
impl EphemeralSigner {
    pub fn generate() -> Result<Self, AuthError> {
        let mut secret = [0u8; 32];
        getrandom::getrandom(&mut secret).map_err(|_| AuthError::Rng)?;
        let key = ed25519_dalek::SigningKey::from_bytes(&secret);
        secret.zeroize_local();
        Ok(Self { key })
    }

    pub fn public_bytes(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    pub fn sign_raw(&self, message: &[u8]) -> Result<[u8; 64], AuthError> {
        use ed25519_dalek::Signer;
        self.key
            .try_sign(message)
            .map(|sig| sig.to_bytes())
            .map_err(|_| AuthError::SignerUnavailable)
    }
}

#[cfg(test)]
trait ZeroizeLocal {
    fn zeroize_local(&mut self);
}

#[cfg(test)]
impl ZeroizeLocal for [u8; 32] {
    fn zeroize_local(&mut self) {
        for b in self.iter_mut() {
            *b = 0;
        }
    }
}

#[cfg(test)]
impl OperatorSigner for EphemeralSigner {
    fn public_key(&self) -> [u8; 32] {
        self.public_bytes()
    }

    fn sign(&self, payload: &[u8], _fields: &SignFields) -> Result<[u8; 64], AuthError> {
        use ed25519_dalek::Signer;
        self.key
            .try_sign(payload)
            .map(|sig| sig.to_bytes())
            .map_err(|_| AuthError::SignerUnavailable)
    }
}

#[cfg(test)]
impl std::fmt::Debug for EphemeralSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EphemeralSigner")
    }
}

pub struct RemoteSigner {
    url: HttpUrl,
    bearer: SecretString,
    operator: [u8; 32],
    timeout: Duration,
    /// The only Solana chain id this process may ask the signer to sign.
    solana_chain_id: String,
}

impl RemoteSigner {
    pub fn connect(
        url: &str,
        bearer: SecretString,
        operator: [u8; 32],
        timeout: Duration,
        solana_chain_id: &str,
    ) -> Result<Self, AuthError> {
        let url = HttpUrl::parse_loopback(url).ok_or(AuthError::SignerUnavailable)?;
        if timeout.as_millis() == 0 || !is_solana_chain_id(solana_chain_id) {
            return Err(AuthError::SignerUnavailable);
        }
        Ok(Self {
            url,
            bearer,
            operator,
            timeout,
            solana_chain_id: solana_chain_id.to_string(),
        })
    }
}

impl OperatorSigner for RemoteSigner {
    fn public_key(&self) -> [u8; 32] {
        self.operator
    }

    fn sign(&self, payload: &[u8], fields: &SignFields) -> Result<[u8; 64], AuthError> {
        let canonical = canonical_from_fields(fields, &self.solana_chain_id)?;
        let expected = authorization_hash(&canonical);
        if payload.len() != 32 || !eq_bytes(payload, &expected) {
            return Err(AuthError::SignerUnavailable);
        }
        let body = serde_json::to_vec(&SignRequest {
            message_hex: hex_encode(&canonical),
            payload_hex: hex_encode(payload),
            fields,
        })
        .map_err(|_| AuthError::SignerUnavailable)?;
        let response = http_post(&self.url, self.bearer.expose(), &body, self.timeout)?;
        let parsed: SignResponse =
            serde_json::from_slice(&response).map_err(|_| AuthError::SignerUnavailable)?;
        let bytes = hex_decode(&parsed.signature_hex).map_err(|_| AuthError::SignerUnavailable)?;
        if bytes.len() != 64 {
            return Err(AuthError::SignerUnavailable);
        }
        let mut signature = [0u8; 64];
        signature.copy_from_slice(&bytes);
        if !verify_ed25519(&self.operator, payload, &signature) {
            return Err(AuthError::SignerUnavailable);
        }
        Ok(signature)
    }
}

fn canonical_from_fields(fields: &SignFields, solana_chain_id: &str) -> Result<Vec<u8>, AuthError> {
    if fields.domain.as_bytes() != DOMAIN || fields.version != MESSAGE_VERSION {
        return Err(AuthError::SignerUnavailable);
    }
    // One Solana cluster. An EVM chain id is an EIP-712 digest, not this preimage.
    if fields.chain_id != solana_chain_id {
        return Err(AuthError::SignerUnavailable);
    }
    if !tamtry_message::metadata_uri_allowed(&fields.metadata_uri) {
        return Err(AuthError::SignerUnavailable);
    }
    let program = decode32(&fields.program_hex)?;
    let creator = decode32(&fields.creator_hex)?;
    let coin = decode32(&fields.coin_hex)?;
    let pair = decode32(&fields.pair_hex)?;
    let nonce = decode32(&fields.nonce_hex)?;
    Ok(canonical_message(
        &fields.chain_id,
        &program,
        &creator,
        &coin,
        &pair,
        &fields.name,
        &fields.ticker,
        &fields.metadata_uri,
        fields.supply,
        fields.pair_deposit,
        fields.expiry,
        &nonce,
    ))
}

fn decode32(hex: &str) -> Result<[u8; 32], AuthError> {
    let bytes = hex_decode(hex).map_err(|_| AuthError::SignerUnavailable)?;
    if bytes.len() != 32 {
        return Err(AuthError::SignerUnavailable);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn eq_bytes(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in left.iter().zip(right.iter()) {
        diff |= a ^ b;
    }
    diff == 0
}

impl std::fmt::Debug for RemoteSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RemoteSigner")
    }
}

#[derive(Serialize)]
struct SignRequest<'a> {
    /// Canonical preimage. The signer re-encodes `fields` and requires equality.
    message_hex: String,
    /// 32-byte authorization hash. This is the only byte string that is signed.
    payload_hex: String,
    fields: &'a SignFields,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SignResponse {
    signature_hex: String,
}

#[derive(Clone, Debug)]
pub(crate) struct HttpUrl {
    host: String,
    port: u16,
    path: String,
}

impl HttpUrl {
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        if raw.len() > 300 || raw.bytes().any(|b| b.is_ascii_control() || b == b' ') {
            return None;
        }
        let rest = raw.strip_prefix("http://")?;
        if rest.contains('@') || rest.contains('\\') {
            return None;
        }
        let (hostport, path) = match rest.split_once('/') {
            Some((host, path)) => (host, format!("/{path}")),
            None => (rest, "/".to_string()),
        };
        if path.contains("..") || hostport.is_empty() {
            return None;
        }
        let (host, port_str) = hostport.rsplit_once(':')?;
        let host = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .unwrap_or(host);
        if host.is_empty()
            || host.len() > 253
            || host
                .bytes()
                .any(|b| !(b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b':'))
        {
            return None;
        }
        let port: u16 = port_str.parse().ok()?;
        if port == 0 {
            return None;
        }
        Some(Self {
            host: host.to_string(),
            port,
            path,
        })
    }

    /// The signer client speaks plain HTTP and sends the bearer in a header,
    /// so it may only talk to this machine. A remote signer must sit behind a
    /// local TLS tunnel or proxy. `https://` is refused because this client
    /// has no TLS.
    pub(crate) fn parse_loopback(raw: &str) -> Option<Self> {
        let url = Self::parse(raw)?;
        let host = url.host.as_str();
        let loopback =
            host == "127.0.0.1" || host == "::1" || host.eq_ignore_ascii_case("localhost");
        loopback.then_some(url)
    }
}

/// True when `raw` is an allowed signer URL: `http://` to 127.0.0.1, `[::1]`
/// or `localhost`, with an explicit port.
pub fn signer_url_allowed(raw: &str) -> bool {
    HttpUrl::parse_loopback(raw.trim()).is_some()
}

pub(crate) fn http_post(
    url: &HttpUrl,
    bearer: &str,
    body: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, AuthError> {
    if body.len() > 16 * 1024 {
        return Err(AuthError::SignerUnavailable);
    }
    let addr = format!("{}:{}", url.host, url.port);
    let mut addrs = addr
        .to_socket_addrs()
        .map_err(|_| AuthError::SignerUnavailable)?;
    // `localhost` is resolved by the OS. Refuse it unless it really is loopback.
    let socket = addrs.next().ok_or(AuthError::SignerUnavailable)?;
    if !socket.ip().is_loopback() {
        return Err(AuthError::SignerUnavailable);
    }
    let mut stream =
        TcpStream::connect_timeout(&socket, timeout).map_err(|_| AuthError::SignerUnavailable)?;
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|_| AuthError::SignerUnavailable)?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|_| AuthError::SignerUnavailable)?;
    let header = format!(
        "POST {path} HTTP/1.1\r\nHost: {host}:{port}\r\nAuthorization: Bearer {bearer}\r\nContent-Type: application/json\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n",
        path = url.path,
        host = url.host,
        port = url.port,
        len = body.len(),
    );
    stream
        .write_all(header.as_bytes())
        .map_err(|_| AuthError::SignerUnavailable)?;
    stream
        .write_all(body)
        .map_err(|_| AuthError::SignerUnavailable)?;
    let mut buf = Vec::new();
    let mut tmp = [0u8; 1024];
    loop {
        if buf.len() > 8192 {
            return Err(AuthError::SignerUnavailable);
        }
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(_) => return Err(AuthError::SignerUnavailable),
        }
    }
    let text = std::str::from_utf8(&buf).map_err(|_| AuthError::SignerUnavailable)?;
    let (head, resp_body) = text
        .split_once("\r\n\r\n")
        .ok_or(AuthError::SignerUnavailable)?;
    let status_line = head.lines().next().ok_or(AuthError::SignerUnavailable)?;
    if !status_line.starts_with("HTTP/1.1 200") && !status_line.starts_with("HTTP/1.0 200") {
        return Err(AuthError::SignerUnavailable);
    }
    Ok(resp_body.as_bytes().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ephemeral_signature_verifies_and_is_not_written() {
        let signer = EphemeralSigner::generate().unwrap();
        let message = b"tamtry-test-message";
        let fields = SignFields {
            domain: "Tamtry Launchpad".to_string(),
            version: 1,
            chain_id: "solana".to_string(),
            program_hex: hex_encode(&[9u8; 32]),
            creator_hex: hex_encode(&[1u8; 32]),
            coin_hex: hex_encode(&[2u8; 32]),
            pair_hex: hex_encode(&[3u8; 32]),
            name: "doge".to_string(),
            ticker: "DOGE".to_string(),
            supply: 1_000_000,
            pair_deposit: 1,
            expiry: 10,
            nonce_hex: hex_encode(&[4u8; 32]),
            coin_display: "x".to_string(),
            metadata_uri: "https://launch.example.invalid/m".to_string(),
        };
        let sig = signer.sign(message, &fields).unwrap();
        assert!(verify_ed25519(&signer.public_key(), message, &sig));
        let mut flipped = sig;
        flipped[0] ^= 1;
        assert!(!verify_ed25519(&signer.public_key(), message, &flipped));
        assert!(!verify_ed25519(&signer.public_key(), b"other", &sig));
    }

    #[test]
    fn http_url_rejects_userinfo_and_https() {
        assert!(HttpUrl::parse("http://127.0.0.1:9/sign").is_some());
        assert!(HttpUrl::parse("https://127.0.0.1:9/sign").is_none());
        assert!(HttpUrl::parse("http://user:pass@127.0.0.1:9/sign").is_none());
        assert!(HttpUrl::parse("http://127.0.0.1/sign").is_none());
        assert!(HttpUrl::parse("file:///tmp/key").is_none());
    }

    #[test]
    fn signer_url_must_be_loopback_http() {
        for ok in [
            "http://127.0.0.1:9/sign",
            "http://[::1]:9/sign",
            "http://localhost:9/sign",
            "http://LOCALHOST:9/sign",
            " http://127.0.0.1:9/sign ",
        ] {
            assert!(signer_url_allowed(ok), "{ok}");
        }
        for bad in [
            "http://10.0.0.5:9/sign",
            "http://192.168.1.2:9/sign",
            "http://signer.example.invalid:9/sign",
            "http://127.0.0.2:9/sign",
            "http://127.0.0.1.example.invalid:9/sign",
            "http://localhost.example.invalid:9/sign",
            "http://0.0.0.0:9/sign",
            "http://[::]:9/sign",
            "https://127.0.0.1:9/sign",
            "https://signer.example.invalid/sign",
            "http://127.0.0.1/sign",
            "http://user@127.0.0.1:9/sign",
            "",
        ] {
            assert!(!signer_url_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn remote_signers_refuse_a_non_loopback_url() {
        let bearer = || SecretString::new("t".repeat(40)).unwrap();
        assert!(RemoteSigner::connect(
            "http://10.0.0.5:9/sign",
            bearer(),
            [1u8; 32],
            Duration::from_secs(1),
            "solana-localnet",
        )
        .is_err());
        assert!(RemoteSigner::connect(
            "http://127.0.0.1:9/sign",
            bearer(),
            [1u8; 32],
            Duration::from_secs(1),
            "solana-localnet",
        )
        .is_ok());
    }
}
