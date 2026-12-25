//! Where Portable keeps its data, and the key that unlocks it.

use anyhow::{Context, Result, bail};
use portable_core::{Key, Store};
use std::path::{Path, PathBuf};

const KEYCHAIN_SERVICE: &str = "Portable database key";

/// `PORTABLE_HOME`, or the platform's per-user data directory.
pub fn home() -> Result<PathBuf> {
    let dir = match std::env::var_os("PORTABLE_HOME") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => dirs::data_local_dir()
            .context("no user data directory on this system")?
            .join("Portable"),
    };
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir.canonicalize()?)
}

pub fn open_store(home: &Path) -> Result<Store> {
    let path = home.join("portable.db");
    let key = match std::env::var("PORTABLE_PASSPHRASE") {
        Ok(phrase) => Key::Passphrase(phrase),
        Err(_) => Key::Raw(keychain_key(&home.to_string_lossy(), path.exists())?),
    };
    Ok(Store::open(&path, &key)?)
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
