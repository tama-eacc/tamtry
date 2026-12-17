//! Creator login.
//!
//! Before a name is reserved the creator signs a short SIWS-style message
//! (Solana, raw ed25519) or an EIP-4361 message (every EVM chain, `personal_sign`).
//! The message embeds a server nonce, a short expiry, and a commitment to the
//! launch fields so the signature cannot be retargeted at another name, coin,
//! or wallet.

use crate::address::{Chain, SolanaCluster};
use crate::error::AuthError;
use crate::util::{hex_decode, hex_encode, keccak256};
use ed25519_dalek::{Signature, VerifyingKey};
use sha3::{Digest, Keccak256};

pub const STATEMENT: &str =
    "Authorize one Tamtry coin launch for the resource below. This signature is not a transaction.";

#[allow(clippy::too_many_arguments)]
pub fn commitment(
    chain: Chain,
    cluster: SolanaCluster,
    creator: &[u8; 32],
    coin: &[u8; 32],
    pair: &[u8; 32],
    name: &str,
    ticker: &str,
    supply: u64,
    deposit: &[u8],
    metadata_uri: &str,
) -> String {
    let mut hasher = Keccak256::new();
    hasher.update(b"tamtry-launch-v2\0");
    hasher.update(chain.auth_chain_id(cluster).as_bytes());
    hasher.update(creator);
    hasher.update(coin);
    hasher.update(pair);
    push_str(&mut hasher, name);
    push_str(&mut hasher, ticker);
    hasher.update(supply.to_le_bytes());
    // Solana: 8-byte little-endian u64. EVM: 32-byte big-endian uint256.
    hasher.update(deposit);
    push_str(&mut hasher, metadata_uri);
    hex_encode(&hasher.finalize())
}

fn push_str(hasher: &mut Keccak256, value: &str) {
    let len = value.len() as u16;
    hasher.update(len.to_le_bytes());
    hasher.update(value.as_bytes());
}

#[allow(clippy::too_many_arguments)]
pub fn login_message(
    chain: Chain,
    cluster: SolanaCluster,
    creator_display: &str,
    domain: &str,
    uri: &str,
    nonce_hex: &str,
    issued_at: &str,
    expiration: &str,
    commitment_hex: &str,
) -> String {
    format!(
        "{domain} wants you to sign in with your {kind} account:\n{creator_display}\n\n{statement}\n\nURI: {uri}\nVersion: 1\nChain ID: {chain_id}\nNonce: {nonce_hex}\nIssued At: {issued_at}\nExpiration Time: {expiration}\nResources:\n- urn:tamtry:launch:{commitment_hex}",
        kind = chain.login_kind(),
        statement = STATEMENT,
        chain_id = chain.login_chain_id(cluster),
    )
}

pub fn decode_creator_signature(chain: Chain, raw: &str) -> Result<Vec<u8>, AuthError> {
    if raw.len() > 200 || raw.is_empty() {
        return Err(AuthError::BadSignature);
    }
    if chain.is_evm() {
        let bytes = hex_decode(raw).map_err(|_| AuthError::BadSignature)?;
        if bytes.len() != 65 {
            return Err(AuthError::BadSignature);
        }
        return Ok(bytes);
    }
    if raw.bytes().all(|b| b.is_ascii_hexdigit()) && raw.len() == 128 {
        let bytes = hex_decode(raw)?;
        if bytes.len() == 64 {
            return Ok(bytes);
        }
    }
    let bytes = bs58::decode(raw)
        .into_vec()
        .map_err(|_| AuthError::BadSignature)?;
    if bytes.len() != 64 {
        return Err(AuthError::BadSignature);
    }
    Ok(bytes)
}

pub fn verify_creator(
    chain: Chain,
    creator_wire: &[u8; 32],
    message: &str,
    signature: &[u8],
) -> Result<(), AuthError> {
    if chain.is_evm() {
        verify_ethereum(creator_wire, message.as_bytes(), signature)
    } else {
        verify_solana(creator_wire, message.as_bytes(), signature)
    }
}

fn verify_solana(
    creator_wire: &[u8; 32],
    message: &[u8],
    signature: &[u8],
) -> Result<(), AuthError> {
    if signature.len() != 64 {
        return Err(AuthError::BadSignature);
    }
    let Ok(key) = VerifyingKey::from_bytes(creator_wire) else {
        return Err(AuthError::BadSignature);
    };
    let Ok(sig) = Signature::from_slice(signature) else {
        return Err(AuthError::BadSignature);
    };
    key.verify_strict(message, &sig)
        .map_err(|_| AuthError::BadSignature)
}

fn verify_ethereum(
    creator_wire: &[u8; 32],
    message: &[u8],
    signature: &[u8],
) -> Result<(), AuthError> {
    if signature.len() != 65 {
        return Err(AuthError::BadSignature);
    }
    if creator_wire[..12] != [0u8; 12] {
        return Err(AuthError::BadSignature);
    }
    let expected = &creator_wire[12..];
    let recid = recovery_id(signature[64])?;
    let sig = k256::ecdsa::Signature::from_slice(&signature[..64])
        .map_err(|_| AuthError::BadSignature)?;
    let recovered =
        k256::ecdsa::VerifyingKey::recover_from_prehash(&personal_hash(message), &sig, recid)
            .map_err(|_| AuthError::BadSignature)?;
    let address = eth_address(&recovered).ok_or(AuthError::BadSignature)?;
    if address.as_slice() != expected {
        return Err(AuthError::BadSignature);
    }
    Ok(())
}

fn recovery_id(v: u8) -> Result<k256::ecdsa::RecoveryId, AuthError> {
    let id = if v >= 27 { v - 27 } else { v };
    if id > 1 {
        return Err(AuthError::BadSignature);
    }
    k256::ecdsa::RecoveryId::try_from(id).map_err(|_| AuthError::BadSignature)
}

fn personal_hash(message: &[u8]) -> [u8; 32] {
    use sha3::Digest;
    let digest = personal_digest(message).finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn personal_digest(message: &[u8]) -> Keccak256 {
    let mut prefixed = Vec::with_capacity(message.len() + 64);
    prefixed.extend_from_slice(b"\x19Ethereum Signed Message:\n");
    prefixed.extend_from_slice(message.len().to_string().as_bytes());
    prefixed.extend_from_slice(message);
    Keccak256::new_with_prefix(prefixed)
}

pub(crate) fn eth_address(key: &k256::ecdsa::VerifyingKey) -> Option<[u8; 20]> {
    let point = key.to_sec1_point(false);
    let bytes = point.as_bytes();
    if bytes.len() != 65 || bytes[0] != 0x04 {
        return None;
    }
    let hash = keccak256(&bytes[1..]);
    let mut addr = [0u8; 20];
    addr.copy_from_slice(&hash[12..]);
    Some(addr)
}

#[cfg(test)]
pub fn sign_solana(secret: &[u8; 32], message: &str) -> [u8; 64] {
    use ed25519_dalek::Signer;
    let key = ed25519_dalek::SigningKey::from_bytes(secret);
    key.try_sign(message.as_bytes())
        .expect("test sign")
        .to_bytes()
}

#[cfg(test)]
pub struct TestEth {
    signing: k256::ecdsa::SigningKey,
    pub wire: [u8; 32],
}

#[cfg(test)]
impl TestEth {
    pub fn generate() -> Self {
        let mut secret = [0u8; 32];
        for _ in 0..8 {
            getrandom::getrandom(&mut secret).expect("rng");
            if let Ok(signing) = k256::ecdsa::SigningKey::from_slice(&secret) {
                let address = eth_address(&signing.verifying_key()).expect("address");
                let mut wire = [0u8; 32];
                wire[12..].copy_from_slice(&address);
                for b in &mut secret {
                    *b = 0;
                }
                return Self { signing, wire };
            }
        }
        panic!("could not sample a secp256k1 key");
    }

    pub fn sign_login(&self, message: &str) -> Vec<u8> {
        let (sig, recid) = self
            .signing
            .sign_prehash_recoverable(&personal_hash(message.as_bytes()));
        let mut out = Vec::with_capacity(65);
        out.extend_from_slice(&sig.to_bytes());
        out.push(recid.to_byte() + 27);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solana_login_roundtrip() {
        let mut secret = [7u8; 32];
        let key = ed25519_dalek::SigningKey::from_bytes(&secret);
        let public = key.verifying_key().to_bytes();
        let message = login_message(
            Chain::Solana,
            SolanaCluster::Mainnet,
            "Creator",
            "launch.example.invalid",
            "https://launch.example.invalid",
            "abcd",
            "2026-11-13T00:00:00Z",
            "2026-11-13T00:05:00Z",
            "dead",
        );
        assert!(message.contains("sign in with your Solana account"));
        assert!(message.contains("Chain ID: solana:mainnet"));
        assert!(message.contains("urn:tamtry:launch:dead"));
        assert!(!message.contains('\r'));
        let sig = sign_solana(&secret, &message);
        secret = [0u8; 32];
        let _ = secret;
        verify_creator(Chain::Solana, &public, &message, &sig).unwrap();
        verify_creator(Chain::Solana, &public, "other", &sig).unwrap_err();
    }

    #[test]
    fn robinhood_login_recovers_the_address() {
        let key = TestEth::generate();
        let message = login_message(
            Chain::Robinhood,
            SolanaCluster::Localnet,
            "0x0000000000000000000000000000000000000000",
            "launch.example.invalid",
            "https://launch.example.invalid",
            "abcd",
            "2026-11-13T00:00:00Z",
            "2026-11-13T00:05:00Z",
            "beef",
        );
        assert!(message.contains("sign in with your Ethereum account"));
        assert!(message.contains("Chain ID: 4663"));
        let sig = key.sign_login(&message);
        verify_creator(Chain::Robinhood, &key.wire, &message, &sig).unwrap();
        let mut other = key.wire;
        other[31] ^= 0xff;
        assert!(verify_creator(Chain::Robinhood, &other, &message, &sig).is_err());
    }
}
