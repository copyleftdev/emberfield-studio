//! Local persistence: one SQLite file in write-ahead-log mode.
//!
//! Nothing secret is ever stored here; credentials live in the operating system's keychain. The
//! schema moves forward only, through numbered migrations applied when the file is opened.

#![forbid(unsafe_code)]

use core::fmt;
use rusqlite::{Connection, OptionalExtension};
use rusqlite_migration::{M, Migrations};
use std::path::Path;

/// An error from the store.
#[derive(Debug)]
pub enum StoreError {
    /// SQLite refused; the string is its message.
    Sqlite(String),
    /// A migration could not be applied; the file is from a newer build or is damaged.
    Migration(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sqlite(message) => write!(f, "local store: {message}"),
            Self::Migration(message) => write!(f, "local store migration: {message}"),
        }
    }
}

impl core::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error.to_string())
    }
}

/// Migration 1: settings as key and JSON text.
const SETTINGS: &str = "CREATE TABLE setting (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
) STRICT;";

/// The store.
#[derive(Debug)]
pub struct Store {
    connection: Connection,
}

impl Store {
    /// Open the store at `path`, creating and migrating it as needed.
    ///
    /// # Errors
    /// The file cannot be opened or migrated.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        Self::prepare(Connection::open(path)?)
    }

    /// A store that lives in memory, for tests and for running without a profile directory.
    ///
    /// # Errors
    /// SQLite cannot start.
    pub fn in_memory() -> Result<Self, StoreError> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut connection: Connection) -> Result<Self, StoreError> {
        // WAL keeps readers and the writer from blocking each other and survives a crash mid-write.
        let _mode: String =
            connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
        Migrations::new(vec![M::up(SETTINGS)])
            .to_latest(&mut connection)
            .map_err(|e| StoreError::Migration(e.to_string()))?;
        Ok(Self { connection })
    }

    /// The saved value of a setting, if any.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .connection
            .query_row("SELECT value FROM setting WHERE key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?)
    }

    /// Save a setting, replacing any earlier value.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let _rows = self.connection.execute(
            "INSERT INTO setting (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Forget a setting. Forgetting one that is not there is not an error.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn remove_setting(&self, key: &str) -> Result<(), StoreError> {
        let _rows = self
            .connection
            .execute("DELETE FROM setting WHERE key = ?1", [key])?;
        Ok(())
    }

    /// How many settings have a key that starts with `prefix`.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn count_prefix(&self, prefix: &str) -> Result<u64, StoreError> {
        let count: i64 = self.connection.query_row(
            "SELECT COUNT(*) FROM setting WHERE substr(key, 1, length(?1)) = ?1",
            [prefix],
            |row| row.get(0),
        )?;
        Ok(u64::try_from(count).unwrap_or(0))
    }

    /// Forget every setting whose key starts with `prefix`.
    ///
    /// # Errors
    /// SQLite refused.
    pub fn remove_prefix(&self, prefix: &str) -> Result<(), StoreError> {
        let _rows = self.connection.execute(
            "DELETE FROM setting WHERE substr(key, 1, length(?1)) = ?1",
            [prefix],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Store;

    #[test]
    fn a_prefix_counts_and_forgets_only_its_own_keys() {
        let store = Store::in_memory().unwrap();
        store.set_setting("draft:a", "1").unwrap();
        store.set_setting("draft:b", "2").unwrap();
        store.set_setting("drafts", "3").unwrap();
        store.set_setting("d%", "4").unwrap();
        assert_eq!(store.count_prefix("draft:").unwrap(), 2);
        assert_eq!(store.count_prefix("d%").unwrap(), 1);
        store.remove_prefix("draft:").unwrap();
        assert_eq!(store.count_prefix("draft:").unwrap(), 0);
        assert_eq!(store.setting("drafts").unwrap().as_deref(), Some("3"));
        assert_eq!(store.setting("d%").unwrap().as_deref(), Some("4"));
    }

    #[test]
    fn settings_persist_across_reopen() {
        let dir = std::env::temp_dir().join(format!("ef-store-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("emberfield.sqlite");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(store.setting("prefs").unwrap(), None);
            store.set_setting("prefs", "{\"theme\":\"dark\"}").unwrap();
            store.set_setting("prefs", "{\"theme\":\"light\"}").unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(
            store.setting("prefs").unwrap().as_deref(),
            Some("{\"theme\":\"light\"}")
        );
        // Windows will not delete a file that is still open.
        drop(store);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn in_memory_store_works() {
        let store = Store::in_memory().unwrap();
        store.set_setting("k", "v").unwrap();
        assert_eq!(store.setting("k").unwrap().as_deref(), Some("v"));
    }
}
