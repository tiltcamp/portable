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
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).map_err(|e| anyhow::anyhow!("generating a token: {e}"))?;
        let owner_token = secret.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self { port, owner_token })
    }

    pub fn publish(&self, home: &Path) -> Result<()> {
        let staged = home.join("runtime.json.new");
        let _ = std::fs::remove_file(&staged);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options
            .open(&staged)?
            .write_all(&serde_json::to_vec(self)?)?;
        std::fs::rename(&staged, home.join(FILE))?;
        Ok(())
    }

    pub fn load(home: &Path) -> Result<Self> {
        let raw = std::fs::read(home.join(FILE))
            .context("Portable isn't running; start it with `portable serve`")?;
        serde_json::from_slice(&raw).context("runtime.json is damaged; restart Portable")
    }

    pub fn remove(home: &Path) {
        let _ = std::fs::remove_file(home.join(FILE));
    }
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
