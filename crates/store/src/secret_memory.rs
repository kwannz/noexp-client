//! The in-memory secret backend (`SqliteStore::open_in_memory`): the same slot document as the
//! keychain entry, never persisted.
use std::sync::Mutex;

use kernel::{AppError, AppResult, Secret, GATEWAY_ORIGIN};

use crate::secret_document::{GatewayDocument, GatewaySignIn};
use crate::secrets::{SecretBackend, SecretLastOp};

/// In-memory secret backend used by `SqliteStore::open_in_memory()` so unit tests
/// remain completely isolated from the host OS keychain. It holds the same slot document as
/// the keychain entry and uses this build's slot.
pub struct MemorySecretStore {
    document: Mutex<GatewayDocument>,
    last_op: Mutex<SecretLastOp>,
}

impl Default for MemorySecretStore {
    fn default() -> Self {
        Self {
            document: Mutex::new(GatewayDocument::empty()),
            last_op: Mutex::new(SecretLastOp::NotYetAccessed),
        }
    }
}

impl MemorySecretStore {
    fn record_op(&self, op: SecretLastOp) {
        let mut guard = self
            .last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = op;
    }
}

impl SecretBackend for MemorySecretStore {
    fn get_api_key(&self) -> AppResult<Option<String>> {
        let guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        let val = guard.api_key(GATEWAY_ORIGIN);
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "read".to_string(),
            backend: "memory".to_string(),
        });
        Ok(val)
    }

    fn get_cached_api_key(&self) -> Option<String> {
        self.document
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .api_key(GATEWAY_ORIGIN)
    }

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let mut guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        guard.set_api_key(GATEWAY_ORIGIN, Some(key));
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "write".to_string(),
            backend: "memory".to_string(),
        });
        Ok(())
    }

    fn delete_api_key(&self) -> AppResult<()> {
        let mut guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        guard.set_api_key(GATEWAY_ORIGIN, None);
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "delete".to_string(),
            backend: "memory".to_string(),
        });
        Ok(())
    }

    fn get_sign_in(&self) -> AppResult<Option<GatewaySignIn>> {
        let guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        Ok(guard.sign_in(GATEWAY_ORIGIN))
    }

    fn set_sign_in(&self, sign_in: &GatewaySignIn) -> AppResult<()> {
        let mut guard = self
            .document
            .lock()
            .map_err(|e| AppError::Storage(format!("Secret mutex poisoned: {e}")))?;
        guard.set_sign_in(GATEWAY_ORIGIN, Some(sign_in));
        drop(guard);
        self.record_op(SecretLastOp::Succeeded {
            op: "write".to_string(),
            backend: "memory".to_string(),
        });
        Ok(())
    }

    fn ensure_device_id(&self) -> AppResult<String> {
        let mut guard = self
            .document
            .lock()
            .map_err(|_| AppError::Storage("Secret mutex poisoned".into()))?;
        if let Some(id) = guard.device_id(GATEWAY_ORIGIN) {
            return Ok(id);
        }
        let id = crate::secret_document::new_device_id()?;
        guard.ensure_device_id(GATEWAY_ORIGIN, &id);
        Ok(id)
    }

    fn set_app_key(&self, key: &Secret) -> AppResult<()> {
        if key.is_empty() {
            return Err(AppError::Storage("The App Key is empty".into()));
        }
        let mut guard = self
            .document
            .lock()
            .map_err(|_| AppError::Storage("Secret mutex poisoned".into()))?;
        guard.set_app_key(GATEWAY_ORIGIN, key.expose());
        Ok(())
    }

    fn key_source(&self) -> AppResult<Option<String>> {
        let guard = self
            .document
            .lock()
            .map_err(|_| AppError::Storage("Secret mutex poisoned".into()))?;
        Ok(guard.key_source(GATEWAY_ORIGIN))
    }

    fn clear_account(&self, clear_app_key: bool) -> AppResult<()> {
        let mut guard = self
            .document
            .lock()
            .map_err(|_| AppError::Storage("Secret mutex poisoned".into()))?;
        guard.clear_account(GATEWAY_ORIGIN, clear_app_key);
        Ok(())
    }

    fn is_degraded(&self) -> bool {
        false
    }

    fn last_op(&self) -> SecretLastOp {
        self.last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}
