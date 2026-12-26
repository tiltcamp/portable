//! How the CLI finds and authenticates to the running server.
//!
//! The server writes its port and a throwaway owner token to a file only this
//! OS user can read. The token changes on every start and is useless once the
//! server stops, so nothing sensitive is left at rest.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::Write,
    path::Path,
};

#[derive(Serialize, Deserialize)]
pub struct Runtime {
    pub port: u16,
    pub owner_token: String,
}

const FILE: &str = "runtime.json";

impl Runtime {
    pub fn new(port: u16) -> Result<Self> {
        Ok(Self {
            port,
            owner_token: secret()?,
        })
    }

    pub fn publish(&self, home: &Path) -> Result<()> {
        write_private(&home.join(FILE), &serde_json::to_vec(self)?)
    }

    pub fn load(home: &Path) -> Result<Self> {
        let raw = std::fs::read(home.join(FILE)).context(
            "Portable isn't running; start it with `portable install` or `portable serve`",
        )?;
        serde_json::from_slice(&raw).context("runtime.json is damaged; restart Portable")
    }

    pub fn remove(home: &Path) {
        let _ = std::fs::remove_file(home.join(FILE));
    }
}

/// 256 random bits, as hex.
pub fn secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("generating a secret: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Writes a file only this OS user can read, never leaving it half-written.
pub fn write_private(path: &Path, contents: &[u8]) -> Result<()> {
    let staged = path.with_added_extension("new");
    let _ = std::fs::remove_file(&staged);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&staged)?.write_all(contents)?;
    std::fs::rename(&staged, path)?;
    Ok(())
}

/// Held for the server's lifetime. The OS releases it even after a crash.
pub fn lock(home: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.join("portable.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => anyhow::bail!("Portable is already running"),
        Err(TryLockError::Error(e)) => Err(e).context("locking the data directory"),
    }
}
