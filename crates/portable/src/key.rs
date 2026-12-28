//! The key that unlocks the database: in the OS keychain, or a passphrase.

use crate::store::{Key, Store};
use anyhow::{Context, Result, bail};
use std::path::Path;

const SERVICE: &str = "Portable database key";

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

/// Destroys the key, once the database is gone.
pub fn destroy(home: &Path) {
    // It opens nothing now, and machines using a passphrase may have no
    // keychain, so failing here is only worth a note.
    let entry = keyring::Entry::new(SERVICE, &account(home));
    match entry.and_then(|e| e.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(e) => eprintln!("note: could not check the OS keychain for a leftover key: {e}"),
    }
}

/// Fetches the key for this data directory, making one on first use.
fn keychain_key(account: &str, database_exists: bool) -> Result<[u8; 32]> {
    let entry = keyring::Entry::new(SERVICE, account)?;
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
        keyring::Entry::new(super::SERVICE, &account)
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
