//! Append-only record of authorization nonces handed to a signer.
//!
//! The JSON launch store drops a nonce after the message expires so the
//! in-memory cap cannot stick. This file does not. A restart must still refuse
//! a nonce that was already sent for signing, including when the HTTP response
//! was lost. Records are raw 32-byte values. The file holds no secrets and
//! must not live under `keys/`.

use crate::error::AuthError;
use crate::store::MAX_NONCES;
use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

pub struct IssuedNonceLog {
    file: std::fs::File,
    seen: BTreeSet<[u8; 32]>,
}

impl IssuedNonceLog {
    /// Fail closed. The file must already exist, open for read and append,
    /// and contain a whole number of distinct 32-byte records.
    pub fn open(path: &Path) -> Result<Self, AuthError> {
        if !crate::config::path_allowed(path) {
            return Err(AuthError::Store);
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .map_err(|_| AuthError::Store)?;
        file.seek(SeekFrom::Start(0))
            .map_err(|_| AuthError::Store)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|_| AuthError::Store)?;
        let (records, rest) = bytes.as_chunks::<32>();
        if !rest.is_empty() || records.len() > MAX_NONCES {
            return Err(AuthError::Store);
        }
        let mut seen = BTreeSet::new();
        for nonce in records {
            if !seen.insert(*nonce) {
                return Err(AuthError::Store);
            }
        }
        Ok(Self { file, seen })
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    // Used by tests. Kept next to `len` for clippy::len_without_is_empty.
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// Record `nonce` before the signer is asked. A repeat is refused.
    /// The bytes are synced before this returns, so a crash after a lost
    /// signer response still sees the nonce on the next start.
    pub fn remember(&mut self, nonce: &[u8; 32]) -> Result<(), AuthError> {
        if self.seen.contains(nonce) {
            return Err(AuthError::NonceReuse);
        }
        if self.seen.len() >= MAX_NONCES {
            return Err(AuthError::Unavailable);
        }
        self.file.write_all(nonce).map_err(|_| AuthError::Store)?;
        // Keep the in-process set even if the sync fails, so a retry does not
        // append a second copy. The caller must not sign after an error.
        self.seen.insert(*nonce);
        self.file.sync_all().map_err(|_| AuthError::Store)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn empty_file(label: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "tamtry-nonce-log-{}-{}-{}",
            std::process::id(),
            label,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn reopen_refuses_a_nonce_that_was_already_issued() {
        let path = empty_file("reopen");
        std::fs::write(&path, []).unwrap();
        let mut log = IssuedNonceLog::open(&path).unwrap();
        assert!(log.is_empty());
        let nonce = [9u8; 32];
        log.remember(&nonce).unwrap();
        drop(log);
        let mut again = IssuedNonceLog::open(&path).unwrap();
        assert_eq!(again.remember(&nonce).unwrap_err(), AuthError::NonceReuse);
        let mut other = nonce;
        other[0] = 1;
        again.remember(&other).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 64);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn missing_short_duplicate_and_unwritable_files_fail_closed() {
        let missing = empty_file("missing");
        assert_eq!(IssuedNonceLog::open(&missing).err(), Some(AuthError::Store));

        let short = empty_file("short");
        std::fs::write(&short, [1u8, 2, 3]).unwrap();
        assert_eq!(IssuedNonceLog::open(&short).err(), Some(AuthError::Store));

        let dup = empty_file("dup");
        let mut bytes = vec![7u8; 32];
        bytes.extend_from_slice(&[7u8; 32]);
        std::fs::write(&dup, bytes).unwrap();
        assert_eq!(IssuedNonceLog::open(&dup).err(), Some(AuthError::Store));

        let frozen = empty_file("frozen");
        std::fs::write(&frozen, []).unwrap();
        let mut perms = std::fs::metadata(&frozen).unwrap().permissions();
        perms.set_mode(0o444);
        std::fs::set_permissions(&frozen, perms.clone()).unwrap();
        assert_eq!(IssuedNonceLog::open(&frozen).err(), Some(AuthError::Store));
        perms.set_mode(0o600);
        std::fs::set_permissions(&frozen, perms).unwrap();

        assert_eq!(
            IssuedNonceLog::open(Path::new("keys/issued-nonces.bin")).err(),
            Some(AuthError::Store)
        );

        let _ = std::fs::remove_file(&short);
        let _ = std::fs::remove_file(&dup);
        let _ = std::fs::remove_file(&frozen);
    }
}
