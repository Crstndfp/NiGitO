use std::collections::HashMap;
use std::sync::RwLock;

use nigito_core::{CoreError, CoreResult, RedactedSecret, SecretStore};

/// Extracts a normalized lowercase hostname from an HTTPS Git remote URL.
#[must_use]
pub fn extract_https_host(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://")?;
    let authority = rest.split('/').next()?;
    let host_port = authority
        .rsplit_once('@')
        .map_or(authority, |(_, hp)| hp);
    let host = host_port
        .split(':')
        .next()
        .map(str::trim)
        .filter(|h| !h.is_empty())?;
    Some(host.to_ascii_lowercase())
}

/// Thread-safe in-memory `SecretStore` used for deterministic unit tests and headless fallback.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    entries: RwLock<HashMap<(String, String), (String, RedactedSecret)>>,
}

impl InMemorySecretStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Retrieves `(username, token)` for any credential stored against `host`.
    pub fn retrieve_for_host(&self, host: &str) -> CoreResult<Option<(String, RedactedSecret)>> {
        let norm_host = host.trim().to_ascii_lowercase();
        let guard = self
            .entries
            .read()
            .map_err(|_| CoreError::SecretStore("secret store lock poisoned".to_string()))?;
        Ok(guard
            .iter()
            .find(|((h, _), _)| h == &norm_host)
            .map(|(_, (user, secret))| (user.clone(), secret.clone())))
    }
}

impl SecretStore for InMemorySecretStore {
    fn store_pat(&self, host: &str, username: &str, token: &RedactedSecret) -> CoreResult<()> {
        let norm_host = host.trim().to_ascii_lowercase();
        let norm_user = if username.trim().is_empty() {
            "x-access-token".to_string()
        } else {
            username.trim().to_string()
        };
        let mut guard = self
            .entries
            .write()
            .map_err(|_| CoreError::SecretStore("secret store lock poisoned".to_string()))?;
        guard.insert(
            (norm_host, norm_user.clone()),
            (norm_user, token.clone()),
        );
        Ok(())
    }

    fn retrieve_pat(&self, host: &str, username: &str) -> CoreResult<Option<RedactedSecret>> {
        let norm_host = host.trim().to_ascii_lowercase();
        let guard = self
            .entries
            .read()
            .map_err(|_| CoreError::SecretStore("secret store lock poisoned".to_string()))?;
        if username.trim().is_empty() {
            return Ok(guard
                .iter()
                .find(|((h, _), _)| h == &norm_host)
                .map(|(_, (_, secret))| secret.clone()));
        }
        Ok(guard
            .get(&(norm_host, username.trim().to_string()))
            .map(|(_, secret)| secret.clone()))
    }

    fn delete_pat(&self, host: &str, username: &str) -> CoreResult<()> {
        let norm_host = host.trim().to_ascii_lowercase();
        let mut guard = self
            .entries
            .write()
            .map_err(|_| CoreError::SecretStore("secret store lock poisoned".to_string()))?;
        if username.trim().is_empty() {
            guard.retain(|(h, _), _| h != &norm_host);
        } else {
            guard.remove(&(norm_host, username.trim().to_string()));
        }
        Ok(())
    }
}

/// Native OS Secret Store backed by FreeDesktop Secret Service / KWallet6 on Linux (`oo7`)
/// with an automatic in-memory session cache fallback if DBus Secret Service is unavailable.
#[derive(Debug, Default)]
pub struct OsSecretStore {
    fallback: InMemorySecretStore,
}

impl OsSecretStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Retrieves `(username, token)` for `host` (searching OS keyring first, then session fallback).
    pub fn retrieve_host_credentials(
        &self,
        host: &str,
    ) -> CoreResult<Option<(String, RedactedSecret)>> {
        let norm_host = host.trim().to_ascii_lowercase();

        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let res: Result<Option<(String, RedactedSecret)>, String> = smol::block_on(async {
                let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
                let mut attrs = HashMap::new();
                attrs.insert("application", "nigito");
                attrs.insert("host", norm_host.as_str());

                let items = keyring
                    .search_items(&attrs)
                    .await
                    .map_err(|e| e.to_string())?;
                let Some(item) = items.into_iter().next() else {
                    return Ok(None);
                };
                let item_attrs = item.attributes().await.unwrap_or_default();
                let user = item_attrs
                    .get("username")
                    .cloned()
                    .unwrap_or_else(|| "x-access-token".to_string());
                let secret = item.secret().await.map_err(|e| e.to_string())?;
                let Some(text) = secret.as_str() else {
                    return Ok(None);
                };
                Ok(Some((user, RedactedSecret::new(text))))
            });

            if let Ok(Some(found)) = res {
                return Ok(Some(found));
            }
        }

        self.fallback.retrieve_for_host(&norm_host)
    }
}

impl SecretStore for OsSecretStore {
    fn store_pat(&self, host: &str, username: &str, token: &RedactedSecret) -> CoreResult<()> {
        let norm_host = host.trim().to_ascii_lowercase();
        if norm_host.is_empty() {
            return Err(CoreError::SecretStore("host cannot be empty".to_string()));
        }
        let norm_user = if username.trim().is_empty() {
            "x-access-token"
        } else {
            username.trim()
        };

        // Always keep session fallback updated as well.
        self.fallback.store_pat(&norm_host, norm_user, token)?;

        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let label = format!("NiGiTo HTTPS PAT ({norm_user}@{norm_host})");
            let raw_secret = oo7::Secret::text(token.expose_secret());
            let persist_res: Result<(), String> = smol::block_on(async {
                let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
                let mut attrs = HashMap::new();
                attrs.insert("application", "nigito");
                attrs.insert("host", norm_host.as_str());
                attrs.insert("username", norm_user);
                keyring
                    .create_item(&label, &attrs, raw_secret, true)
                    .await
                    .map_err(|e| e.to_string())
            });

            if let Err(err) = persist_res {
                // Keep operational in session memory while surfacing diagnostic context if needed.
                let _ = err;
            }
        }

        Ok(())
    }

    fn retrieve_pat(&self, host: &str, username: &str) -> CoreResult<Option<RedactedSecret>> {
        if username.trim().is_empty() {
            return Ok(self
                .retrieve_host_credentials(host)?
                .map(|(_, secret)| secret));
        }

        let norm_host = host.trim().to_ascii_lowercase();
        let norm_user = username.trim();

        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let res: Result<Option<RedactedSecret>, String> = smol::block_on(async {
                let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
                let mut attrs = HashMap::new();
                attrs.insert("application", "nigito");
                attrs.insert("host", norm_host.as_str());
                attrs.insert("username", norm_user);
                let items = keyring
                    .search_items(&attrs)
                    .await
                    .map_err(|e| e.to_string())?;
                let Some(item) = items.into_iter().next() else {
                    return Ok(None);
                };
                let secret = item.secret().await.map_err(|e| e.to_string())?;
                Ok(secret.as_str().map(RedactedSecret::new))
            });

            if let Ok(Some(secret)) = res {
                return Ok(Some(secret));
            }
        }

        self.fallback.retrieve_pat(&norm_host, norm_user)
    }

    fn delete_pat(&self, host: &str, username: &str) -> CoreResult<()> {
        let norm_host = host.trim().to_ascii_lowercase();
        self.fallback.delete_pat(&norm_host, username)?;

        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        {
            let norm_user = username.trim().to_string();
            let _: Result<(), String> = smol::block_on(async {
                let keyring = oo7::Keyring::new().await.map_err(|e| e.to_string())?;
                let mut attrs = HashMap::new();
                attrs.insert("application", "nigito");
                attrs.insert("host", norm_host.as_str());
                if !norm_user.is_empty() {
                    attrs.insert("username", norm_user.as_str());
                }
                keyring.delete(&attrs).await.map_err(|e| e.to_string())
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_normalized_https_host() {
        assert_eq!(
            extract_https_host("https://GitHub.com/org/repo.git").as_deref(),
            Some("github.com")
        );
        assert_eq!(
            extract_https_host("https://user@dev.azure.com:443/org/proj/_git/repo").as_deref(),
            Some("dev.azure.com")
        );
        assert_eq!(extract_https_host("git@github.com:org/repo.git"), None);
    }

    #[test]
    fn in_memory_secret_store_round_trips_and_deletes_pats() {
        let store = InMemorySecretStore::new();
        let pat = RedactedSecret::new("ghp_test_token_999");

        store.store_pat("GitHub.com", "", &pat).unwrap();
        let loaded = store.retrieve_pat("github.com", "").unwrap().unwrap();
        assert_eq!(loaded.expose_secret(), "ghp_test_token_999");

        let (user, host_secret) = store.retrieve_for_host("github.com").unwrap().unwrap();
        assert_eq!(user, "x-access-token");
        assert_eq!(host_secret.expose_secret(), "ghp_test_token_999");

        store.delete_pat("github.com", "").unwrap();
        assert!(store.retrieve_pat("github.com", "").unwrap().is_none());
    }
}
