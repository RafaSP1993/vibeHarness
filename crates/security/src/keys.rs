use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use domain::Host;
use zeroize::Zeroizing;

use crate::Secret;

/// Keeps one API key per provider, next to the only host it may be sent to.
/// Changing the address of a provider elsewhere therefore cannot send its key to another place.
pub trait KeyStore: Send + Sync {
    /// Saves a key, replacing the one before.
    fn set(&self, provider: &str, host: &Host, key: Secret) -> Result<(), KeyError>;
    /// Returns the key only if `host` is the one it was saved with.
    fn get(&self, provider: &str, host: &Host) -> Result<Secret, KeyError>;
    /// The host saved with the key, or `None` without a key.
    fn host(&self, provider: &str) -> Result<Option<Host>, KeyError>;
    /// Deletes the key. Without a key, it does nothing.
    fn delete(&self, provider: &str) -> Result<(), KeyError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("the provider has no key")]
    Missing,
    #[error("the key belongs to another address")]
    WrongHost,
    #[error("the name of the provider is not valid")]
    InvalidProvider,
    #[error("the key store cannot be used")]
    Unavailable,
}

type Bytes = Zeroizing<Vec<u8>>;

/// Where the credentials are. `KeyStore` is the same over any of them.
trait Vault: Send + Sync {
    fn write(&self, provider: &str, credential: Bytes) -> Result<(), KeyError>;
    fn read(&self, provider: &str) -> Result<Option<Bytes>, KeyError>;
    fn erase(&self, provider: &str) -> Result<(), KeyError>;
}

impl<V: Vault> KeyStore for V {
    fn set(&self, provider: &str, host: &Host, key: Secret) -> Result<(), KeyError> {
        check_name(provider)?;
        let parts = [host.as_str(), "\n", key.expose()];
        // With its final size from the start, it does not leave copies behind.
        let mut credential =
            Zeroizing::new(Vec::with_capacity(parts.iter().map(|p| p.len()).sum()));
        for part in parts {
            credential.extend_from_slice(part.as_bytes());
        }
        self.write(provider, credential)
    }

    fn get(&self, provider: &str, host: &Host) -> Result<Secret, KeyError> {
        let (saved_host, key) = load(self, provider)?.ok_or(KeyError::Missing)?;
        if saved_host == *host {
            Ok(key)
        } else {
            Err(KeyError::WrongHost)
        }
    }

    fn host(&self, provider: &str) -> Result<Option<Host>, KeyError> {
        Ok(load(self, provider)?.map(|(host, _)| host))
    }

    fn delete(&self, provider: &str) -> Result<(), KeyError> {
        check_name(provider)?;
        self.erase(provider)
    }
}

/// Windows does not tell capital letters apart, so they are not allowed.
fn check_name(provider: &str) -> Result<(), KeyError> {
    let allowed = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    if (1..=64).contains(&provider.len()) && provider.bytes().all(allowed) {
        Ok(())
    } else {
        Err(KeyError::InvalidProvider)
    }
}

fn load(vault: &impl Vault, provider: &str) -> Result<Option<(Host, Secret)>, KeyError> {
    check_name(provider)?;
    let Some(credential) = vault.read(provider)? else {
        return Ok(None);
    };
    split(&credential).map(Some).ok_or(KeyError::Unavailable)
}

/// Reads a credential: the host, a line break and the key, exactly as `set` writes them.
fn split(credential: &[u8]) -> Option<(Host, Secret)> {
    let (host, key) = str::from_utf8(credential).ok()?.split_once('\n')?;
    let saved = Host::parse(host).ok()?;
    let key = Secret::parse(key.into()).ok()?;
    (saved.as_str() == host).then_some((saved, key))
}

/// Keys that last as long as the process, for tests.
#[derive(Default)]
pub struct MemoryKeys(Mutex<HashMap<String, Bytes>>);

impl Vault for MemoryKeys {
    fn write(&self, provider: &str, credential: Bytes) -> Result<(), KeyError> {
        self.lock().insert(provider.into(), credential);
        Ok(())
    }

    fn read(&self, provider: &str) -> Result<Option<Bytes>, KeyError> {
        Ok(self.lock().get(provider).cloned())
    }

    fn erase(&self, provider: &str) -> Result<(), KeyError> {
        self.lock().remove(provider);
        Ok(())
    }
}

impl MemoryKeys {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Bytes>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Windows Credential Manager, in entries named `<app>/<provider>`.
#[cfg(windows)]
pub struct WindowsKeys {
    app: &'static str,
}

#[cfg(windows)]
impl WindowsKeys {
    /// Each name has its own keys, apart from the others.
    pub fn new(app: &'static str) -> Self {
        Self { app }
    }

    fn entry(&self, provider: &str) -> Result<keyring_core::Entry, KeyError> {
        use keyring_core::api::CredentialStoreApi;

        let store = windows_native_keyring_store::Store::new().map_err(unavailable)?;
        let target = format!("{}/{provider}", self.app);
        // `Local`: the key stays on this computer and does not travel with a company profile.
        let options = HashMap::from([("target", target.as_str()), ("persistence", "Local")]);
        store
            .build(self.app, provider, Some(&options))
            .map_err(unavailable)
    }
}

#[cfg(windows)]
impl Vault for WindowsKeys {
    fn write(&self, provider: &str, credential: Bytes) -> Result<(), KeyError> {
        self.entry(provider)?
            .set_secret(&credential)
            .map_err(unavailable)
    }

    fn read(&self, provider: &str) -> Result<Option<Bytes>, KeyError> {
        match self.entry(provider)?.get_secret() {
            Ok(credential) => Ok(Some(Zeroizing::new(credential))),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(unavailable(error)),
        }
    }

    fn erase(&self, provider: &str) -> Result<(), KeyError> {
        match self.entry(provider)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(unavailable(error)),
        }
    }
}

/// Drops the original error, because some of them hold the credential.
#[cfg(windows)]
fn unavailable(_: keyring_core::Error) -> KeyError {
    KeyError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(text: &str) -> Host {
        Host::parse(text).unwrap()
    }

    fn key(text: &str) -> Secret {
        Secret::parse(text.into()).unwrap()
    }

    /// What every key store has to do.
    fn check(keys: &dyn KeyStore, provider: &str) {
        let api = host("api.example.com");
        let evil = host("evil.example.net");
        assert_eq!(keys.host(provider), Ok(None));
        assert_eq!(keys.get(provider, &api).unwrap_err(), KeyError::Missing);
        assert_eq!(keys.delete(provider), Ok(()));

        keys.set(provider, &api, key("INVENTED-KEY")).unwrap();
        assert_eq!(keys.host(provider), Ok(Some(api.clone())));
        assert_eq!(keys.get(provider, &api).unwrap().expose(), "INVENTED-KEY");
        let error = keys.get(provider, &evil).unwrap_err();
        assert_eq!(error, KeyError::WrongHost);
        assert!(!format!("{error} {error:?}").contains("INVENTED"));

        // Replacing changes the key and its host together, with the longest values.
        let longest_host = host(&format!("{}.com", ["a"; 124].join(".")));
        let longest_key = "k".repeat(1024);
        keys.set(provider, &longest_host, key(&longest_key))
            .unwrap();
        let saved = keys.get(provider, &longest_host).unwrap();
        assert_eq!(saved.expose(), longest_key);
        assert_eq!(keys.get(provider, &api).unwrap_err(), KeyError::WrongHost);

        keys.delete(provider).unwrap();
        assert_eq!(keys.host(provider), Ok(None));
        let missing = keys.get(provider, &longest_host).unwrap_err();
        assert_eq!(missing, KeyError::Missing);
    }

    #[test]
    fn a_key_only_goes_to_its_host() {
        check(&MemoryKeys::default(), "example");
    }

    #[test]
    fn each_provider_has_its_own_key() {
        let keys = MemoryKeys::default();
        let api = host("api.example.com");
        keys.set("one", &api, key("KEY-1")).unwrap();
        keys.set("two", &api, key("KEY-2")).unwrap();
        keys.delete("one").unwrap();
        assert_eq!(keys.get("one", &api).unwrap_err(), KeyError::Missing);
        assert_eq!(keys.get("two", &api).unwrap().expose(), "KEY-2");
    }

    #[test]
    fn odd_provider_names_are_refused() {
        let keys = MemoryKeys::default();
        let long = "a".repeat(65);
        for provider in ["", "A", "a b", "a/b", "a\0", "ñ", &long] {
            let api = host("api.example.com");
            let refused = Err(KeyError::InvalidProvider);
            assert_eq!(keys.set(provider, &api, key("KEY")), refused);
            assert_eq!(keys.get(provider, &api).map(drop), refused);
            assert_eq!(keys.host(provider).map(drop), refused);
            assert_eq!(keys.delete(provider), refused);
        }
    }

    #[test]
    fn a_damaged_credential_is_not_used() {
        let keys = MemoryKeys::default();
        let api = host("api.example.com");
        for damaged in [
            &b""[..],
            b"api.example.com",
            b"api.example.com\n",
            b"api.example.com\nKEY\nOTHER",
            b"localhost\nKEY",
            b"API.example.com\nKEY",
            b"api.example.com\n\xff",
        ] {
            keys.write("example", damaged.to_vec().into()).unwrap();
            let error = keys.get("example", &api).unwrap_err();
            assert_eq!(error, KeyError::Unavailable, "{damaged:?}");
        }
        // It can still be replaced.
        keys.set("example", &api, key("KEY")).unwrap();
        assert_eq!(keys.get("example", &api).unwrap().expose(), "KEY");
    }

    #[cfg(windows)]
    #[test]
    fn windows_keeps_the_keys_on_this_computer() {
        const REAL: WindowsKeys = WindowsKeys { app: "vibeHarness" };
        const DEMO: WindowsKeys = WindowsKeys {
            app: "vibeHarness-demo",
        };
        /// Deletes the entries of the test even if it fails.
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                for keys in [REAL, DEMO] {
                    let _ = keys.delete(&self.0);
                }
            }
        }
        let provider = Cleanup(format!("test-{}", domain::Id::new()));
        check(&REAL, &provider.0);

        let api = host("api.example.com");
        DEMO.set(&provider.0, &api, key("KEY")).unwrap();
        assert_eq!(REAL.host(&provider.0), Ok(None));
        let entry = DEMO.entry(&provider.0).unwrap();
        assert_eq!(entry.get_attributes().unwrap()["persistence"], "Local");
    }
}
