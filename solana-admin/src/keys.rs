//! Keypair files. The secret is a JSON byte array from `solana-keygen`.
//! It is wiped from the read buffer after the keypair is built, and it is
//! never included in an error.

use std::fs;
use std::path::Path;

use solana_keypair::Keypair;
use zeroize::Zeroize;

#[derive(Debug, PartialEq, Eq)]
pub enum KeyError {
    Read,
    Mode,
    Format,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read => write!(f, "cannot read the keypair file"),
            Self::Mode => write!(
                f,
                "keypair file must be readable only by its owner (mode 0600 or 0400)"
            ),
            Self::Format => write!(
                f,
                "keypair file must be a JSON array of 64 bytes from solana-keygen"
            ),
        }
    }
}

impl std::error::Error for KeyError {}

pub struct LoadedKeys {
    fee_payer: Keypair,
    upgrade_authority: Option<Keypair>,
}

impl LoadedKeys {
    pub fn from_keypairs(fee_payer: Keypair, upgrade_authority: Option<Keypair>) -> Self {
        Self {
            fee_payer,
            upgrade_authority,
        }
    }

    pub fn fee_payer(&self) -> &Keypair {
        &self.fee_payer
    }

    pub fn upgrade_authority(&self) -> Option<&Keypair> {
        self.upgrade_authority.as_ref()
    }
}

impl std::fmt::Debug for LoadedKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LoadedKeys")
    }
}

pub fn load_keypair(path: &Path) -> Result<Keypair, KeyError> {
    let meta = fs::metadata(path).map_err(|_| KeyError::Read)?;
    if !meta.is_file() {
        return Err(KeyError::Read);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(KeyError::Mode);
        }
    }
    let mut text = fs::read_to_string(path).map_err(|_| KeyError::Read)?;
    let parsed = parse_keypair_json(&mut text);
    text.zeroize();
    parsed
}

fn parse_keypair_json(text: &mut String) -> Result<Keypair, KeyError> {
    let mut bytes: Vec<u8> = serde_json::from_str(text).map_err(|_| KeyError::Format)?;
    text.zeroize();
    if bytes.len() != 64 {
        bytes.zeroize();
        return Err(KeyError::Format);
    }
    let key = Keypair::try_from(bytes.as_slice()).map_err(|_| KeyError::Format)?;
    bytes.zeroize();
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_signer::Signer;
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tamtry-solana-admin-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).unwrap();
        dir
    }

    fn write_mode(path: &Path, bytes: &[u8], mode: u32) {
        let _ = fs::remove_file(path);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .mode(mode)
            .open(path)
            .unwrap();
        file.write_all(bytes).unwrap();
    }

    #[test]
    fn loads_a_private_solana_keygen_file_and_rejects_a_loose_mode() {
        let dir = scratch("keys");
        let path = dir.join("multisig.json");
        let key = Keypair::new();
        let json = serde_json::to_vec(&key.to_bytes().to_vec()).unwrap();
        write_mode(&path, &json, 0o644);
        assert_eq!(load_keypair(&path).unwrap_err(), KeyError::Mode);

        write_mode(&path, &json, 0o600);
        let loaded = load_keypair(&path).unwrap();
        assert_eq!(loaded.pubkey(), key.pubkey());

        write_mode(&path, &json, 0o400);
        let readonly = load_keypair(&path).unwrap();
        assert_eq!(readonly.pubkey(), key.pubkey());

        write_mode(&path, b"[1,2,3]", 0o600);
        assert_eq!(load_keypair(&path).unwrap_err(), KeyError::Format);
        assert!(load_keypair(dir.join("missing.json").as_path()).is_err());

        let shown = format!("{:?}", LoadedKeys::from_keypairs(key, None));
        assert_eq!(shown, "LoadedKeys");
        assert!(!shown.contains('['));

        let _ = fs::remove_dir_all(&dir);
    }
}
