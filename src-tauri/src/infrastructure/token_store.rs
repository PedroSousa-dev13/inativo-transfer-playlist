use crate::domain::ports::TokenStore;

/// Tokens no keyring do sistema (Windows Credential Manager / Keychain / Secret Service).
pub struct KeyringTokenStore;

impl TokenStore for KeyringTokenStore {
    fn get(&self, service: &str, key: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(service, key).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set(&self, service: &str, key: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(service, key)
            .map_err(|e| e.to_string())?
            .set_password(value)
            .map_err(|e| e.to_string())
    }

    fn remove(&self, service: &str, key: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(service, key).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Guarda tokens em memória: usado nos testes e como alternativa quando o keyring não existe.
pub struct MemoryTokenStore(std::sync::Mutex<std::collections::HashMap<String, String>>);

impl Default for MemoryTokenStore {
    fn default() -> Self {
        Self(std::sync::Mutex::new(std::collections::HashMap::new()))
    }
}

impl MemoryTokenStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl TokenStore for MemoryTokenStore {
    fn get(&self, service: &str, key: &str) -> Result<Option<String>, String> {
        let guard = self
            .0
            .lock()
            .map_err(|_| "token store bloqueado".to_string())?;
        Ok(guard.get(&format!("{service}:{key}")).cloned())
    }

    fn set(&self, service: &str, key: &str, value: &str) -> Result<(), String> {
        let mut guard = self
            .0
            .lock()
            .map_err(|_| "token store bloqueado".to_string())?;
        guard.insert(format!("{service}:{key}"), value.to_string());
        Ok(())
    }

    fn remove(&self, service: &str, key: &str) -> Result<(), String> {
        let mut guard = self
            .0
            .lock()
            .map_err(|_| "token store bloqueado".to_string())?;
        guard.remove(&format!("{service}:{key}"));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guarda_e_le_um_token() {
        let store = MemoryTokenStore::new();
        assert_eq!(store.get("youtube", "access").unwrap(), None);

        store.set("youtube", "access", "token-123").unwrap();

        assert_eq!(
            store.get("youtube", "access").unwrap(),
            Some("token-123".to_string())
        );
    }

    #[test]
    fn remove_apaga_um_token() {
        let store = MemoryTokenStore::new();
        store.set("youtube", "access", "token-123").unwrap();

        store.remove("youtube", "access").unwrap();

        assert_eq!(store.get("youtube", "access").unwrap(), None);
        // remover outra vez não é erro
        store.remove("youtube", "access").unwrap();
    }
}
