use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use thiserror::Error;

pub const KEYRING_SERVICE: &str = "dev.unifymem.upstream";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("keyring error for `{account}`: {message}")]
    Keyring { account: String, message: String },
}

/// Abstract secret storage backend for upstream engine credentials.
///
/// Production code uses `SecretStore::system()` (macOS Keychain via `keyring`,
/// falling back to `UNIFYMEM_UPSTREAM_<ID>_KEY` environment variables).
/// Automated tests should use `SecretStore::in_memory()` so they never trigger
/// OS Keychain prompts.
#[derive(Clone)]
pub struct SecretStore {
    inner: SecretBackend,
}

#[derive(Clone)]
enum SecretBackend {
    System { service: String },
    InMemory(Arc<RwLock<HashMap<String, String>>>),
}

impl Default for SecretStore {
    fn default() -> Self {
        Self::system()
    }
}

impl SecretStore {
    pub fn system() -> Self {
        Self {
            inner: SecretBackend::System {
                service: KEYRING_SERVICE.to_string(),
            },
        }
    }

    pub fn in_memory() -> Self {
        Self {
            inner: SecretBackend::InMemory(Arc::new(RwLock::new(HashMap::new()))),
        }
    }

    pub fn env_var_name(account: &str) -> String {
        let normalized: String = account
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_uppercase()
                } else {
                    '_'
                }
            })
            .collect();
        format!("UNIFYMEM_UPSTREAM_{normalized}_KEY")
    }

    pub fn get(&self, account: &str) -> Option<String> {
        match &self.inner {
            SecretBackend::InMemory(map) => map.read().ok()?.get(account).cloned(),
            SecretBackend::System { service } => {
                // Prefer environment variable override first to avoid blocking headless runs.
                let env_key = Self::env_var_name(account);
                if let Ok(val) = std::env::var(&env_key) {
                    if !val.trim().is_empty() {
                        return Some(val);
                    }
                }
                let entry = keyring::Entry::new(service, account).ok()?;
                entry.get_password().ok().filter(|v| !v.trim().is_empty())
            }
        }
    }

    pub fn set(&self, account: &str, secret: &str) -> Result<(), SecretError> {
        match &self.inner {
            SecretBackend::InMemory(map) => {
                if let Ok(mut guard) = map.write() {
                    guard.insert(account.to_string(), secret.to_string());
                }
                Ok(())
            }
            SecretBackend::System { service } => {
                let entry =
                    keyring::Entry::new(service, account).map_err(|e| SecretError::Keyring {
                        account: account.to_string(),
                        message: e.to_string(),
                    })?;
                entry
                    .set_password(secret)
                    .map_err(|e| SecretError::Keyring {
                        account: account.to_string(),
                        message: e.to_string(),
                    })
            }
        }
    }

    pub fn delete(&self, account: &str) -> Result<(), SecretError> {
        match &self.inner {
            SecretBackend::InMemory(map) => {
                if let Ok(mut guard) = map.write() {
                    guard.remove(account);
                }
                Ok(())
            }
            SecretBackend::System { service } => {
                let entry =
                    keyring::Entry::new(service, account).map_err(|e| SecretError::Keyring {
                        account: account.to_string(),
                        message: e.to_string(),
                    })?;
                match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(e) => Err(SecretError::Keyring {
                        account: account.to_string(),
                        message: e.to_string(),
                    }),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_memory_secret_store_crud() {
        let store = SecretStore::in_memory();
        assert!(store.get("omlx-8001").is_none());
        store.set("omlx-8001", "test-token-value").unwrap();
        assert_eq!(store.get("omlx-8001").as_deref(), Some("test-token-value"));
        store.delete("omlx-8001").unwrap();
        assert!(store.get("omlx-8001").is_none());
    }

    #[test]
    fn env_var_name_normalizes_account() {
        assert_eq!(
            SecretStore::env_var_name("omlx-8001"),
            "UNIFYMEM_UPSTREAM_OMLX_8001_KEY"
        );
    }
}
