//! The Soniox API key, in the login Keychain and nowhere else. It is never
//! logged, printed, or written to settings.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use super::Error;
use super::connection::Endpoint;

use keychain::{exists, read, remove, write};

pub(crate) type Key = Zeroizing<String>;

/// Read from the Keychain once, then kept in memory, so a recording never
/// waits on the Keychain or its permission dialog.
static CACHE: Mutex<Option<Key>> = Mutex::new(None);

fn cache() -> std::sync::MutexGuard<'static, Option<Key>> {
    CACHE.lock().unwrap_or_else(|error| error.into_inner())
}

/// The saved key, or `None` when there is none.
pub(crate) fn load() -> Result<Option<Key>, Error> {
    let mut cache = cache();
    if cache.is_none() {
        *cache = read()?;
    }
    Ok(cache.clone())
}

/// Whether a key is saved. Asks only for the item, never its contents.
pub(crate) fn is_saved() -> bool {
    /// The window and the menu ask on every tick; the Keychain answers one
    /// of them a second.
    static ASKED: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    if cache().is_some() {
        return true;
    }
    let mut asked = ASKED.lock().unwrap_or_else(|error| error.into_inner());
    match *asked {
        Some((at, saved)) if at.elapsed() < Duration::from_secs(1) => saved,
        _ => {
            let saved = exists();
            *asked = Some((Instant::now(), saved));
            saved
        }
    }
}

/// Whether `key` could be one: something, with no spaces or control
/// characters inside, which an HTTP header couldn't carry either.
pub(crate) fn is_plausible(key: &str) -> bool {
    let key = key.trim();
    !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Forgets the key held in memory, so the next stream reads the Keychain:
/// Soniox refused this one, and `hex key set` may have replaced it.
pub(super) fn forget() {
    *cache() = None;
}

/// Saves `key`; a blank one removes it.
pub(crate) fn save(key: &str) -> Result<(), Error> {
    let key = key.trim();
    let mut cache = cache();
    if key.is_empty() {
        remove()?;
        *cache = None;
    } else {
        write(key)?;
        *cache = Some(Zeroizing::new(key.to_owned()));
    }
    Ok(())
}

pub(super) fn for_endpoint(endpoint: &Endpoint) -> Result<Key, Error> {
    match endpoint {
        Endpoint::Soniox => load()?.ok_or(Error::MissingKey),
        #[cfg(test)]
        Endpoint::Local(_) => Ok(Zeroizing::new("test-key".into())),
    }
}

#[cfg(not(test))]
mod keychain {
    use security_framework::base::Error as KeychainError;
    use security_framework::item::{ItemClass, ItemSearchOptions};
    use security_framework::passwords;

    use super::{Error, Key, Zeroizing};

    const SERVICE: &str = "anomaly.hex.soniox";
    const ACCOUNT: &str = "api-key";
    /// `errSecItemNotFound`.
    const NOT_FOUND: i32 = -25300;

    fn failure(error: KeychainError) -> Error {
        Error::Keychain(error.to_string())
    }

    pub(super) fn read() -> Result<Option<Key>, Error> {
        match passwords::get_generic_password(SERVICE, ACCOUNT) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|key| Some(Zeroizing::new(key)))
                .map_err(|_| Error::Keychain("the saved key isn't text".into())),
            Err(error) if error.code() == NOT_FOUND => Ok(None),
            Err(error) => Err(failure(error)),
        }
    }

    pub(super) fn exists() -> bool {
        ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .account(ACCOUNT)
            .load_attributes(true)
            .search()
            .is_ok_and(|found| !found.is_empty())
    }

    pub(super) fn write(key: &str) -> Result<(), Error> {
        passwords::set_generic_password(SERVICE, ACCOUNT, key.as_bytes()).map_err(failure)
    }

    pub(super) fn remove() -> Result<(), Error> {
        match passwords::delete_generic_password(SERVICE, ACCOUNT) {
            Err(error) if error.code() != NOT_FOUND => Err(failure(error)),
            _ => Ok(()),
        }
    }
}

/// Tests never touch the person's Keychain.
#[cfg(test)]
mod keychain {
    use super::{Error, Key};

    pub(super) fn read() -> Result<Option<Key>, Error> {
        Ok(None)
    }
    pub(super) fn exists() -> bool {
        false
    }
    pub(super) fn write(_key: &str) -> Result<(), Error> {
        Ok(())
    }
    pub(super) fn remove() -> Result<(), Error> {
        Ok(())
    }
}
