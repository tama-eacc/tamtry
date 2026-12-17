//! Append-only authorization nonces for this signer.
//!
//! This file is not the launch server's `issued_nonce_path`. The server writes
//! its copy before it asks us, so sharing one file would make every request
//! look like a replay. A policy failure does not append. A nonce is synced
//! before the signature is returned, so a lost HTTP response cannot be signed
//! again.

use crate::config::{aux_path_allowed, StartupError, MAX_SIGNATURES};
use std::collections::BTreeSet;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

pub struct NonceLog {
    file: std::fs::File,
    seen: BTreeSet<[u8; 32]>,
}

impl NonceLog {
    pub fn open(path: &Path) -> Result<Self, StartupError> {
        if !aux_path_allowed(path) {
            return Err(StartupError::Nonce);
        }
        let symlink = std::fs::symlink_metadata(path).map_err(|_| StartupError::Nonce)?;
        if symlink.file_type().is_symlink() || !symlink.file_type().is_file() {
            return Err(StartupError::Nonce);
        }
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .map_err(|_| StartupError::Nonce)?;
        file.seek(SeekFrom::Start(0))
            .map_err(|_| StartupError::Nonce)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|_| StartupError::Nonce)?;
        let (records, rest) = bytes.as_chunks::<32>();
        if !rest.is_empty() || records.len() > MAX_SIGNATURES as usize {
            return Err(StartupError::Nonce);
        }
        let mut seen = BTreeSet::new();
        for nonce in records {
            if !seen.insert(*nonce) {
                return Err(StartupError::Nonce);
            }
        }
        Ok(Self { file, seen })
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    // Clippy asks for `is_empty` next to `len`. Callers use `len` for the cap.
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    pub fn contains(&self, nonce: &[u8; 32]) -> bool {
        self.seen.contains(nonce)
    }

    /// Sync the nonce before the caller signs. A repeat is refused and is not
    /// appended a second time.
    pub fn remember(&mut self, nonce: &[u8; 32]) -> Result<(), StartupError> {
        if self.seen.contains(nonce) || self.seen.len() >= MAX_SIGNATURES as usize {
            return Err(StartupError::Nonce);
        }
        self.file
            .write_all(nonce)
            .map_err(|_| StartupError::Nonce)?;
        self.seen.insert(*nonce);
        self.file.sync_all().map_err(|_| StartupError::Nonce)?;
        Ok(())
    }
}
