//! Todas las contraseñas van en un solo elemento del llavero, que se lee una
//! vez por ejecución: así el sistema pide permiso una sola vez y no una por
//! cada contraseña.
use crate::i18n::{tr};
use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::sync::Mutex;

const VAULT: &str = "vault";

/// Lo que se necesita del llavero.
pub trait Keychain {
    fn get(&self, account: &str) -> Result<Option<String>>;
    fn set(&self, account: &str, value: &str) -> Result<()>;
    fn delete(&self, account: &str) -> Result<()>;
}

struct System(String);

impl Keychain for System {
    fn get(&self, account: &str) -> Result<Option<String>> {
        match keyring::Entry::new(&self.0, account)?.get_password() {
            Ok(p) => Ok(Some(p)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, account: &str, value: &str) -> Result<()> {
        Ok(keyring::Entry::new(&self.0, account)?.set_password(value)?)
    }

    fn delete(&self, account: &str) -> Result<()> {
        match keyring::Entry::new(&self.0, account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// `None` mientras no se haya podido leer.
#[derive(Default)]
pub struct Vault(Option<BTreeMap<String, String>>);

impl Vault {
    /// Si la lectura falla (permiso denegado, contenido ilegible) no se guarda
    /// nada encima.
    fn entries(&mut self, keychain: &impl Keychain) -> Result<&mut BTreeMap<String, String>> {
        if self.0.is_none() {
            let read = match keychain.get(VAULT)? {
                Some(json) => serde_json::from_str(&json).context(tr("El llavero de PgManagerRT no se puede leer"))?,
                None => BTreeMap::new(),
            };
            self.0 = Some(read);
        }
        Ok(self.0.get_or_insert_with(Default::default))
    }

    fn write(&mut self, keychain: &impl Keychain, entries: BTreeMap<String, String>) -> Result<()> {
        keychain.set(VAULT, &serde_json::to_string(&entries)?)?;
        self.0 = Some(entries);
        Ok(())
    }

    /// Vacío si no hay ninguna guardada.
    pub fn load(&mut self, keychain: &impl Keychain, account: &str) -> Result<String> {
        if let Some(found) = self.entries(keychain)?.get(account) {
            return Ok(found.clone());
        }
        // Las versiones anteriores guardaban un elemento por contraseña: se
        // copia la primera vez y el original se conserva.
        let old = keychain.get(account)?.unwrap_or_default();
        let mut entries = self.entries(keychain)?.clone();
        entries.insert(account.to_string(), old.clone());
        if old.is_empty() {
            self.0 = Some(entries);
        } else {
            self.write(keychain, entries)?;
        }
        Ok(old)
    }

    /// Una contraseña vacía la borra.
    pub fn save(&mut self, keychain: &impl Keychain, account: &str, secret: &str) -> Result<()> {
        let mut entries = self.entries(keychain)?.clone();
        // La entrada vacía impide que se recupere la antigua.
        if entries.insert(account.to_string(), secret.to_string()).as_deref() != Some(secret) {
            self.write(keychain, entries)?;
        }
        keychain.delete(account)
    }

    /// Varias a la vez con una sola escritura.
    pub fn save_many(&mut self, keychain: &impl Keychain, secrets: &[(String, String)]) -> Result<()> {
        let mut entries = self.entries(keychain)?.clone();
        entries.extend(secrets.iter().cloned());
        self.write(keychain, entries)
    }
}

static CACHE: Mutex<Vault> = Mutex::new(Vault(None));

pub fn load(service: String, account: &str) -> Result<String> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).load(&System(service), account)
}

pub fn save(service: String, account: &str, secret: &str) -> Result<()> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).save(&System(service), account, secret)
}

pub fn save_many(service: String, secrets: &[(String, String)]) -> Result<()> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).save_many(&System(service), secrets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Fake {
        items: RefCell<BTreeMap<String, String>>,
        reads: Cell<usize>,
        denied: Cell<bool>,
    }

    impl Keychain for Fake {
        fn get(&self, account: &str) -> Result<Option<String>> {
            anyhow::ensure!(!self.denied.get(), "denegado");
            let found = self.items.borrow().get(account).cloned();
            self.reads.set(self.reads.get() + usize::from(found.is_some()));
            Ok(found)
        }
        fn set(&self, account: &str, value: &str) -> Result<()> {
            self.items.borrow_mut().insert(account.into(), value.into());
            Ok(())
        }
        fn delete(&self, account: &str) -> Result<()> {
            self.items.borrow_mut().remove(account);
            Ok(())
        }
    }

    #[test]
    fn one_item_is_read_once_and_old_passwords_are_kept() {
        let chain = Fake::default();
        chain.set("1", "uno").unwrap();
        chain.set("2", "dos").unwrap();
        // Primera ejecución: se copian las antiguas sin borrarlas.
        let mut vault = Vault::default();
        assert_eq!(vault.load(&chain, "1").unwrap(), "uno");
        assert_eq!(vault.load(&chain, "2").unwrap(), "dos");
        assert_eq!(chain.items.borrow().len(), 3);
        // Siguiente ejecución: una sola lectura del llavero para todo.
        chain.reads.set(0);
        let mut vault = Vault::default();
        for account in ["1", "2", "ssh-1", "1"] {
            vault.load(&chain, account).unwrap();
        }
        assert_eq!(chain.reads.get(), 1);
        // Al quitar una contraseña no reaparece la antigua.
        vault.save(&chain, "1", "").unwrap();
        assert_eq!(Vault::default().load(&chain, "1").unwrap(), "");
        assert!(!chain.items.borrow().contains_key("1"));
        // Sin permiso no se pisa lo guardado.
        let before = chain.items.borrow().clone();
        chain.denied.set(true);
        assert!(Vault::default().save(&chain, "3", "tres").is_err());
        assert_eq!(*chain.items.borrow(), before);
    }
}
