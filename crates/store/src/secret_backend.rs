//! Public secret operations over the one slot-update engine.
use super::*;

impl SecretBackend for KeyringSecretStore {
    fn get_api_key(&self) -> AppResult<Option<String>> {
        let content = self.read_content()?;
        self.key_of(content.as_ref())
    }

    fn get_cached_api_key(&self) -> Option<String> {
        let content = match &*self
            .cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
        {
            SecretCache::Loaded(content) => content.clone(),
            SecretCache::Unloaded | SecretCache::Unreadable { .. } => None,
        };
        // Cached values were already parsed once, so this cannot fail.
        self.key_of(content.as_ref()).ok().flatten()
    }

    fn set_api_key(&self, key: &str) -> AppResult<()> {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return self.delete_api_key();
        }
        self.update_slot(SlotChange::Key(Some(trimmed)))
    }

    fn delete_api_key(&self) -> AppResult<()> {
        self.update_slot(SlotChange::Key(None))
    }

    fn get_sign_in(&self) -> AppResult<Option<GatewaySignIn>> {
        Ok(self.gateway_document()?.sign_in(GATEWAY_ORIGIN))
    }

    fn set_sign_in(&self, sign_in: &GatewaySignIn) -> AppResult<()> {
        self.update_slot(SlotChange::SignIn(sign_in))
    }

    fn ensure_device_id(&self) -> AppResult<String> {
        if let Some(id) = self.gateway_document()?.device_id(GATEWAY_ORIGIN) {
            return Ok(id);
        }
        let candidate = crate::secret_document::new_device_id()?;
        self.update_slot(SlotChange::DeviceId(&candidate))?;
        self.gateway_document()?
            .device_id(GATEWAY_ORIGIN)
            .ok_or_else(|| AppError::Storage("The saved device identity is missing".into()))
    }

    fn set_app_key(&self, key: &Secret) -> AppResult<()> {
        if key.is_empty() {
            return Err(AppError::Storage("The App Key is empty".into()));
        }
        self.update_slot(SlotChange::AppKey(key.expose()))
    }

    fn key_source(&self) -> AppResult<Option<String>> {
        Ok(self.gateway_document()?.key_source(GATEWAY_ORIGIN))
    }

    fn clear_account(&self, clear_app_key: bool) -> AppResult<()> {
        self.update_slot(SlotChange::ClearAccount(clear_app_key))
    }

    fn is_degraded(&self) -> bool {
        self.degraded.load(Ordering::Relaxed)
    }

    fn last_op(&self) -> SecretLastOp {
        self.last_op
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

impl KeyringSecretStore {
    pub(super) fn gateway_document(&self) -> AppResult<GatewayDocument> {
        if self.format == ValueFormat::Raw {
            return Err(not_a_gateway_entry());
        }
        match self.read_content()? {
            Some(content) => Ok(GatewayDocument::parse(content.expose(), GATEWAY_ORIGIN)?.document),
            None => Ok(GatewayDocument::empty()),
        }
    }
}
