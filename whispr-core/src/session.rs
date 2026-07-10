use echo_sdk::client::SessionInfo;
use serde::{Deserialize, Serialize};

/// Serializable representation of a Session for keychain storage.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredSession {
    token: String,
    identity_id: String,
    display_name: String,
}

impl From<SessionInfo> for StoredSession {
    fn from(s: SessionInfo) -> Self {
        Self {
            token: s.token,
            identity_id: s.identity_id,
            display_name: s.display_name,
        }
    }
}

impl From<StoredSession> for SessionInfo {
    fn from(s: StoredSession) -> Self {
        Self {
            token: s.token,
            identity_id: s.identity_id,
            display_name: s.display_name,
        }
    }
}

/// Abstraction over platform keychain operations.
///
/// The real implementation wraps `keyring::Entry`. Tests inject a mock
/// backed by an in-memory map.
pub trait KeyringBackend: Send + Sync {
    fn get_password(&self, service: &str, username: &str) -> Result<Option<String>, String>;
    fn set_password(&self, service: &str, username: &str, password: &str) -> Result<(), String>;
    fn delete_password(&self, service: &str, username: &str) -> Result<(), String>;
}

/// Manages Echo Session Token persistence via the platform keychain.
///
/// The Session Token is stored as a JSON blob so it's safe at rest
/// (encrypted by the OS keychain) and survives app restart.
///
/// # Example
///
/// ```ignore
/// let store = SessionStore::new(backend);
///
/// // After login:
/// store.store(&session)?;
///
/// // On next launch:
/// if let Some(session) = store.restore()? {
///     model.restore_session(session);
/// }
///
/// // On logout:
/// store.clear()?;
/// ```
pub struct SessionStore {
    backend: Box<dyn KeyringBackend>,
    service: String,
    username: String,
}

impl SessionStore {
    /// Create a new SessionStore with the given keychain backend.
    ///
    /// `service` and `username` identify the keychain entry.
    /// Defaults to service="whispr", username="session".
    pub fn new(backend: impl KeyringBackend + 'static) -> Self {
        Self {
            backend: Box::new(backend),
            service: "whispr".into(),
            username: "session".into(),
        }
    }

    /// Persist a Session to the platform keychain.
    ///
    /// Overwrites any previously stored session.
    pub fn store(&self, session: &SessionInfo) -> Result<(), String> {
        let stored: StoredSession = session.clone().into();
        let json = serde_json::to_string(&stored)
            .map_err(|e| format!("failed to serialize session: {e}"))?;
        self.backend
            .set_password(&self.service, &self.username, &json)
    }

    /// Restore the last persisted Session, if any.
    ///
    /// Returns `None` if no session was stored or if the stored data
    /// is unparseable (e.g. from an older version).
    pub fn restore(&self) -> Result<Option<SessionInfo>, String> {
        match self.backend.get_password(&self.service, &self.username)? {
            Some(json) => match serde_json::from_str::<StoredSession>(&json) {
                Ok(stored) => Ok(Some(stored.into())),
                Err(_) => {
                    // Corrupt or outdated data — treat as no session
                    Ok(None)
                }
            },
            None => Ok(None),
        }
    }

    /// Remove the stored Session from the keychain (e.g. on logout).
    pub fn clear(&self) -> Result<(), String> {
        self.backend
            .delete_password(&self.service, &self.username)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// In-memory mock for KeyringBackend.
    struct MockKeyring {
        store: Mutex<HashMap<String, String>>,
    }

    impl MockKeyring {
        fn new() -> Self {
            Self {
                store: Mutex::new(HashMap::new()),
            }
        }

        fn key(service: &str, username: &str) -> String {
            format!("{service}:{username}")
        }
    }

    impl KeyringBackend for MockKeyring {
        fn get_password(&self, service: &str, username: &str) -> Result<Option<String>, String> {
            Ok(self
                .store
                .lock()
                .unwrap()
                .get(&Self::key(service, username))
                .cloned())
        }

        fn set_password(
            &self,
            service: &str,
            username: &str,
            password: &str,
        ) -> Result<(), String> {
            self.store
                .lock()
                .unwrap()
                .insert(Self::key(service, username), password.to_string());
            Ok(())
        }

        fn delete_password(&self, service: &str, username: &str) -> Result<(), String> {
            self.store
                .lock()
                .unwrap()
                .remove(&Self::key(service, username));
            Ok(())
        }
    }

    fn make_session() -> SessionInfo {
        SessionInfo {
            token: "tok_abc123".into(),
            identity_id: "id_xyz789".into(),
            display_name: "Alice".into(),
        }
    }

    #[test]
    fn test_store_then_restore_roundtrip() {
        let store = SessionStore::new(MockKeyring::new());
        let session = make_session();

        store.store(&session).unwrap();
        let restored = store.restore().unwrap().unwrap();

        assert_eq!(restored.token, "tok_abc123");
        assert_eq!(restored.identity_id, "id_xyz789");
        assert_eq!(restored.display_name, "Alice");
    }

    #[test]
    fn test_restore_with_no_stored_session_returns_none() {
        let store = SessionStore::new(MockKeyring::new());
        let result = store.restore().unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_clear_removes_stored_session() {
        let store = SessionStore::new(MockKeyring::new());
        let session = make_session();

        store.store(&session).unwrap();
        assert!(store.restore().unwrap().is_some());

        store.clear().unwrap();
        assert!(store.restore().unwrap().is_none());
    }

    #[test]
    fn test_store_overwrites_previous_session() {
        let store = SessionStore::new(MockKeyring::new());

        let session1 = make_session();
        store.store(&session1).unwrap();

        let session2 = SessionInfo {
            token: "tok_new".into(),
            identity_id: "id_new".into(),
            display_name: "Bob".into(),
        };
        store.store(&session2).unwrap();

        let restored = store.restore().unwrap().unwrap();
        assert_eq!(restored.token, "tok_new");
    }

    #[test]
    fn test_corrupt_json_returns_none() {
        // Write garbage to the backend directly, bypassing store()
        let backend = MockKeyring::new();
        backend
            .set_password("whispr", "session", "not valid json {{{")
            .unwrap();
        let store = SessionStore::new(backend);

        let result = store.restore().unwrap();
        assert!(result.is_none(), "corrupt JSON should return None, not error");
    }
}
