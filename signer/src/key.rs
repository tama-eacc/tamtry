//! Operator key loading.
//!
//! The secret is read from a mode-`0600` file outside the process working
//! directory, or from `TAMTRY_SIGNER_KEY_HEX`. It is never logged, never
//! taken from argv, and the temporary buffer is wiped after the signing key
//! is built. `ed25519_dalek::SigningKey` and `k256::ecdsa::SigningKey` wipe
//! themselves on drop.

use crate::config::StartupError;
use ed25519_dalek::Signer;
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scheme {
    Solana,
    Evm,
}

pub enum OperatorKey {
    Solana(ed25519_dalek::SigningKey),
    Evm(k256::ecdsa::SigningKey),
}

impl std::fmt::Debug for OperatorKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OperatorKey")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    File,
    Format,
    Scheme,
}

impl OperatorKey {
    pub fn from_secret(secret: &[u8; 32], scheme: Scheme) -> Result<Self, KeyError> {
        match scheme {
            Scheme::Solana => Ok(Self::Solana(ed25519_dalek::SigningKey::from_bytes(secret))),
            Scheme::Evm => {
                let key =
                    k256::ecdsa::SigningKey::from_slice(secret).map_err(|_| KeyError::Scheme)?;
                Ok(Self::Evm(key))
            }
        }
    }

    pub fn scheme(&self) -> Scheme {
        match self {
            Self::Solana(_) => Scheme::Solana,
            Self::Evm(_) => Scheme::Evm,
        }
    }

    /// Lowercase hex. Solana is 64 chars. EVM is `0x` plus 40 chars.
    pub fn public_text(&self) -> Result<String, KeyError> {
        match self {
            Self::Solana(key) => Ok(hex_encode(key.verifying_key().as_bytes())),
            Self::Evm(key) => {
                let address = eth_address(key.verifying_key()).ok_or(KeyError::Scheme)?;
                Ok(format!("0x{}", hex_encode(&address)))
            }
        }
    }

    pub fn sign_solana(&self, payload: &[u8; 32]) -> Result<[u8; 64], KeyError> {
        let Self::Solana(key) = self else {
            return Err(KeyError::Scheme);
        };
        key.try_sign(payload)
            .map(|sig| sig.to_bytes())
            .map_err(|_| KeyError::Scheme)
    }

    /// 65-byte Ethereum signature. `s` is low, `v` is 27 or 28.
    pub fn sign_evm(&self, digest: &[u8; 32]) -> Result<[u8; 65], KeyError> {
        let Self::Evm(key) = self else {
            return Err(KeyError::Scheme);
        };
        let (sig, recid) = key.sign_prehash_recoverable(digest);
        let raw = sig.to_bytes();
        let mut v_bit = recid.to_byte();
        if !low_s(&raw[32..64]) {
            v_bit ^= 1;
        }
        let sig = sig.normalize_s();
        if v_bit > 1 {
            return Err(KeyError::Scheme);
        }
        let bytes = sig.to_bytes();
        let mut out = [0u8; 65];
        out[..64].copy_from_slice(&bytes);
        if !low_s(&out[32..64]) {
            return Err(KeyError::Scheme);
        }
        out[64] = v_bit + 27;
        Ok(out)
    }
}

pub fn load_key_file(path: &std::path::Path, scheme: Scheme) -> Result<OperatorKey, StartupError> {
    if !key_file_allowed(path) {
        return Err(StartupError::Key);
    }
    let mut text = std::fs::read_to_string(path).map_err(|_| StartupError::Key)?;
    let key = load_key_text(&text, scheme);
    text.zeroize();
    key
}

pub fn load_key_hex(mut text: String, scheme: Scheme) -> Result<OperatorKey, StartupError> {
    let key = load_key_text(&text, scheme);
    text.zeroize();
    key
}

fn load_key_text(text: &str, scheme: Scheme) -> Result<OperatorKey, StartupError> {
    let Some(mut secret) = parse_secret(text) else {
        return Err(StartupError::Key);
    };
    let key = OperatorKey::from_secret(&secret, scheme).map_err(|_| StartupError::Key);
    secret.zeroize();
    key
}

/// Absolute path, not a symlink, mode 0600 or 0400, and not inside the
/// process working directory. A key dropped in the repository checkout is refused.
pub fn key_file_allowed(path: &std::path::Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return false;
    }
    if !mode_owner_only(&meta) {
        return false;
    }
    let Ok(canon) = path.canonicalize() else {
        return false;
    };
    let Ok(cwd) = std::env::current_dir() else {
        return false;
    };
    let Ok(cwd) = cwd.canonicalize() else {
        return false;
    };
    !canon.starts_with(&cwd)
}

fn mode_owner_only(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o777;
        mode == 0o600 || mode == 0o400
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

fn parse_secret(text: &str) -> Option<[u8; 32]> {
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text);
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0u8; 32];
    let bytes = text.as_bytes();
    for i in 0..32 {
        out[i] = hex_nibble(bytes[i * 2])? << 4 | hex_nibble(bytes[i * 2 + 1])?;
    }
    Some(out)
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

pub fn decode_hex_exact(text: &str, len: usize) -> Option<Vec<u8>> {
    if text.len() != len * 2 || !text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    let bytes = text.as_bytes();
    for i in 0..len {
        out.push(hex_nibble(bytes[i * 2])? << 4 | hex_nibble(bytes[i * 2 + 1])?);
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn eth_address(key: &k256::ecdsa::VerifyingKey) -> Option<[u8; 20]> {
    let point = key.to_sec1_point(false);
    let bytes = point.as_bytes();
    if bytes.len() != 65 || bytes[0] != 0x04 {
        return None;
    }
    use sha3::{Digest, Keccak256};
    let hash = Keccak256::digest(&bytes[1..]);
    let mut addr = [0u8; 20];
    addr.copy_from_slice(&hash[12..]);
    Some(addr)
}

/// Inclusive low-`s` bound, `n/2`. Matches the launch server.
const HALF_N: [u8; 32] = [
    0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
    0x5d, 0x57, 0x6e, 0x73, 0x57, 0xa4, 0x50, 0x1d, 0xdf, 0xe9, 0x2f, 0x46, 0x68, 0x1b, 0x20, 0xa0,
];

fn low_s(s: &[u8]) -> bool {
    let Ok(bytes) = <[u8; 32]>::try_from(s) else {
        return false;
    };
    bytes != [0u8; 32] && bytes <= HALF_N
}

pub fn ct_eq32(left: &[u8; 32], right: &[u8; 32]) -> bool {
    bool::from(left.ct_eq(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evm_signature_is_low_s_and_recovers() {
        let secret = [0x44u8; 32];
        let key = OperatorKey::from_secret(&secret, Scheme::Evm).unwrap();
        let digest = [0x11u8; 32];
        let sig = key.sign_evm(&digest).unwrap();
        assert!(sig[64] == 27 || sig[64] == 28);
        assert!(low_s(&sig[32..64]));
        let recid = k256::ecdsa::RecoveryId::try_from(sig[64] - 27).unwrap();
        let parsed = k256::ecdsa::Signature::from_slice(&sig[..64]).unwrap();
        let recovered =
            k256::ecdsa::VerifyingKey::recover_from_prehash(&digest, &parsed, recid).unwrap();
        let expect = eth_address(match &key {
            OperatorKey::Evm(k) => k.verifying_key(),
            OperatorKey::Solana(_) => unreachable!(),
        })
        .unwrap();
        assert_eq!(eth_address(&recovered).unwrap(), expect);
    }
}
