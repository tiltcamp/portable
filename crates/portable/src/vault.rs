//! Where Portable keeps its data, and the key that unlocks it.

use anyhow::{Context, Result, bail};
use portable_core::{Key, Store};
use std::path::{Path, PathBuf};

/// The database and the files SQLite keeps beside it.
pub const DATABASE: [&str; 3] = ["portable.db", "portable.db-wal", "portable.db-shm"];

const KEYCHAIN_SERVICE: &str = "Portable database key";

/// The platform's per-user data directory.
pub fn default_home() -> Result<PathBuf> {
    let data = dirs::data_local_dir().context("no user data directory on this system")?;
    // On Windows, `Portable` is where the desktop app's installer puts the app.
    Ok(data.join(if cfg!(windows) {
        r"TiltCamp\Portable"
    } else {
        "Portable"
    }))
}

/// Creates the data directory if needed, readable only by this user.
pub fn prepare_home(chosen: Option<PathBuf>) -> Result<PathBuf> {
    let dir = match chosen {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => default_home()?,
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

pub fn open_store(home: &Path, passphrase_file: Option<&Path>) -> Result<Store> {
    let path = home.join("portable.db");
    let key = if let Some(file) = passphrase_file {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("reading the passphrase from {}", file.display()))?;
        Key::Passphrase(text.trim_end_matches(['\r', '\n']).into())
    } else if let Ok(phrase) = std::env::var("PORTABLE_PASSPHRASE") {
        Key::Passphrase(phrase)
    } else {
        Key::Raw(keychain_key(&account(home), path.exists())?)
    };
    Ok(Store::open(&path, &key)?)
}

fn account(home: &Path) -> String {
    home.to_string_lossy().into_owned()
}

/// Destroys the database and its key.
pub fn destroy(home: &Path) -> Result<()> {
    for name in DATABASE.into_iter().chain(["open.html", "runtime.json"]) {
        match std::fs::remove_file(home.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("deleting {name}"));
            }
            _ => {}
        }
    }
    // The key opens nothing once the database is gone, and machines using a
    // passphrase may have no keychain, so failing here is only worth a note.
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &account(home));
    match entry.and_then(|e| e.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(e) => eprintln!("note: could not check the OS keychain for a leftover key: {e}"),
    }
    Ok(())
}

/// Fetches the key for this data directory, making one on first use.
fn keychain_key(account: &str, database_exists: bool) -> Result<[u8; 32]> {
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, account)?;
    match entry.get_secret() {
        Ok(secret) => secret
            .try_into()
            .ok()
            .context("the key in the OS keychain is malformed"),
        // A fresh key could never open an existing database, so say what's wrong.
        Err(keyring::Error::NoEntry) if database_exists => bail!(
            "the database exists but its key is not in the OS keychain; \
             if you set it up with a passphrase, set PORTABLE_PASSPHRASE"
        ),
        Err(keyring::Error::NoEntry) => {
            let mut key = [0u8; 32];
            getrandom::fill(&mut key).map_err(|e| anyhow::anyhow!("generating a key: {e}"))?;
            entry
                .set_secret(&key)
                .context("saving the key to the OS keychain")?;
            // Never encrypt with a key that didn't persist.
            if entry.get_secret()? != key {
                bail!("the OS keychain did not store the key");
            }
            Ok(key)
        }
        Err(e) => Err(e)
            .context("reading the OS keychain (on a machine without one, set PORTABLE_PASSPHRASE)"),
    }
}

#[cfg(test)]
mod tests {
    /// Touches the real OS keychain, so it only runs when asked for.
    #[test]
    #[ignore = "uses the real OS keychain"]
    fn keychain_round_trip() {
        let account = format!("portable-test-{}", std::process::id());
        let first = super::keychain_key(&account, false);
        let second = super::keychain_key(&account, true);
        keyring::Entry::new(super::KEYCHAIN_SERVICE, &account)
            .unwrap()
            .delete_credential()
            .unwrap();
        assert_eq!(first.unwrap(), second.unwrap());
        assert!(
            super::keychain_key(&account, true).is_err(),
            "must not replace a lost key"
        );
    }
}
