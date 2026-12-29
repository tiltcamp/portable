//! The folder Portable keeps everything in, and the files there that aren't
//! the database's own.

use crate::store::secret;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions, Permissions, TryLockError},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

/// The database and the files SQLite keeps beside it.
pub const DATABASE: [&str; 3] = ["portable.db", "portable.db-wal", "portable.db-shm"];

/// The platform's per-user data directory.
pub fn default() -> Result<PathBuf> {
    let data = dirs::data_local_dir().context("no user data directory on this system")?;
    // On Windows, `Portable` is where the desktop app's installer puts the app.
    Ok(data.join(if cfg!(windows) {
        r"useportable\Portable"
    } else {
        "Portable"
    }))
}

/// Creates it if needed, readable only by this user.
pub fn prepare(chosen: Option<PathBuf>) -> Result<PathBuf> {
    let dir = match chosen {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => default()?,
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    // Canonical Windows paths start with \\?\, which other programs reject.
    Ok(if cfg!(windows) {
        std::path::absolute(dir)?
    } else {
        dir.canonicalize()?
    })
}

/// How the command line finds the running server and proves who it is. The
/// token changes on every start and is useless once the server stops, so
/// nothing sensitive is left at rest.
#[derive(Serialize, Deserialize)]
pub struct Address {
    pub port: u16,
    pub owner_token: String,
}

const ADDRESS: &str = "runtime.json";

impl Address {
    pub fn new(port: u16) -> Result<Self> {
        Ok(Self {
            port,
            owner_token: secret()?,
        })
    }

    pub fn publish(&self, home: &Path) -> Result<()> {
        write_private(&home.join(ADDRESS), &serde_json::to_vec(self)?)
    }

    pub fn load(home: &Path) -> Result<Self> {
        let raw = std::fs::read(home.join(ADDRESS)).context(
            "Portable isn't running; start it with `portable install` or `portable serve`",
        )?;
        serde_json::from_slice(&raw).context("runtime.json is damaged; restart Portable")
    }

    pub fn remove(home: &Path) {
        let _ = std::fs::remove_file(home.join(ADDRESS));
    }
}

/// Deletes the database, and what the server leaves for others to read.
pub fn destroy(home: &Path) -> Result<()> {
    for name in DATABASE.into_iter().chain([ADDRESS]) {
        match std::fs::remove_file(home.join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("deleting {name}"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Writes a file only this OS user can read, never leaving it half-written.
pub fn write_private(path: &Path, contents: &[u8]) -> Result<()> {
    write(path, contents, None)
}

/// The same, but with other permissions.
pub fn write(path: &Path, contents: &[u8], permissions: Option<Permissions>) -> Result<()> {
    let staged = path.with_added_extension("new");
    let _ = std::fs::remove_file(&staged);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&staged)?.write_all(contents)?;
    if let Some(permissions) = permissions {
        std::fs::set_permissions(&staged, permissions)?;
    }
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
