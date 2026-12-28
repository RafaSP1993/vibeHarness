//! The key of the copies, next to the API keys. The app can read it, unlike the others.

use domain::Host;
use zeroize::Zeroizing;

use crate::{KeyError, KeyStore, Secret};

const NAME: &str = "backup";
/// It is never sent anywhere, so its host cannot exist.
const HOST: &str = "backup.invalid";

/// The key as text, or `None` if there is none yet.
pub fn backup_key(keys: &dyn KeyStore) -> Result<Option<Zeroizing<String>>, KeyError> {
    match keys.get(NAME, &host()?) {
        Ok(key) => Ok(Some(Zeroizing::new(key.expose().into()))),
        Err(KeyError::Missing) => Ok(None),
        // Whoever creates another one would lose the copies of this one.
        Err(_) => Err(KeyError::Unavailable),
    }
}

pub fn save_backup_key(keys: &dyn KeyStore, key: &str) -> Result<(), KeyError> {
    let key = Secret::parse(key.into()).map_err(|_| KeyError::Unavailable)?;
    keys.set(NAME, &host()?, key)
}

fn host() -> Result<Host, KeyError> {
    Host::parse(HOST).map_err(|_| KeyError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryKeys;

    #[test]
    fn only_the_key_of_the_copies_can_be_read() {
        let keys = MemoryKeys::default();
        assert_eq!(backup_key(&keys), Ok(None));
        save_backup_key(&keys, "INVENTED-KEY").unwrap();
        let read = backup_key(&keys).unwrap().unwrap();
        assert_eq!(*read, "INVENTED-KEY");
    }

    #[test]
    fn a_key_that_cannot_be_read_is_not_missing() {
        let keys = MemoryKeys::default();
        let other = Host::parse("api.example.com").unwrap();
        let key = Secret::parse("INVENTED-KEY".into()).unwrap();
        keys.set(NAME, &other, key).unwrap();
        assert_eq!(backup_key(&keys), Err(KeyError::Unavailable));
    }
}
