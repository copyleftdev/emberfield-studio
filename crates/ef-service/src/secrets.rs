//! Where secrets are kept. The desktop shell gives the operating system's keychain; tests and the
//! development web shell give memory. The local SQLite file never holds one.

use std::collections::BTreeMap;
use std::sync::Mutex;

/// A place to keep secrets by name.
pub trait SecretStore: Send + Sync {
    /// The secret saved under `key`, if any.
    ///
    /// # Errors
    /// The store could not be read; the string says why and holds no secret.
    fn get(&self, key: &str) -> Result<Option<String>, String>;

    /// Save `value` under `key`, replacing any earlier value.
    ///
    /// # Errors
    /// The store refused.
    fn set(&self, key: &str, value: &str) -> Result<(), String>;

    /// Remove `key`. Removing what is not there is not an error.
    ///
    /// # Errors
    /// The store refused.
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// Secrets that live only as long as the process.
#[derive(Default)]
pub struct MemorySecrets(Mutex<BTreeMap<String, String>>);

impl core::fmt::Debug for MemorySecrets {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("MemorySecrets")
    }
}

impl MemorySecrets {
    fn map(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, String>>, String> {
        self.0
            .lock()
            .map_err(|_| "the secret store is poisoned".to_owned())
    }
}

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.map()?.get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        drop(self.map()?.insert(key.to_owned(), value.to_owned()));
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        drop(self.map()?.remove(key));
        Ok(())
    }
}
