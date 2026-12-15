//! Process-wide shared vault service: one canonical set of vault instances
//! per vault root, behind mutexes, replacing per-request reopens.
//!
//! Before this service existed, every REST and MCP operation opened fresh
//! vault instances from disk. On the 63 MB benchmark corpus that scan costs
//! about 155 ms, so every API operation paid it. The service scans once at
//! construction and serves every consumer from memory, which is where the
//! 10-30x API latency win documented in docs/benchmarks-vs-masscode.md comes
//! from.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::drawings::DrawingsVault;
use crate::error::{CoreError, Result};
use crate::http::HttpVault;
use crate::notes::NotesVault;
use crate::vault::Vault;

pub struct VaultService {
    root: PathBuf,
    vault: Mutex<Vault>,
    notes: Mutex<NotesVault>,
    http: Mutex<HttpVault>,
    drawings: Mutex<DrawingsVault>,
}

impl VaultService {
    pub fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            root: root.to_path_buf(),
            vault: Mutex::new(Vault::open(root)?),
            notes: Mutex::new(NotesVault::open(root)?),
            http: Mutex::new(HttpVault::open(root)?),
            drawings: Mutex::new(DrawingsVault::open(root)?),
        })
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Run `action` with exclusive access to the canonical snippet vault.
    ///
    /// # Errors
    /// Propagates the vault error or the action's error. A poisoned lock
    /// surfaces as a storage error rather than a panic crossing the mutex.
    pub fn with_vault<T>(&self, action: impl FnOnce(&mut Vault) -> Result<T>) -> Result<T> {
        let mut vault = self
            .vault
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        action(&mut vault)
    }

    /// Run `action` with exclusive access to the canonical notes vault.
    ///
    /// # Errors
    /// See [`VaultService::with_vault`].
    pub fn with_notes<T>(&self, action: impl FnOnce(&mut NotesVault) -> Result<T>) -> Result<T> {
        let mut vault = self
            .notes
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        action(&mut vault)
    }

    /// Run `action` with exclusive access to the canonical HTTP vault.
    ///
    /// # Errors
    /// See [`VaultService::with_vault`].
    pub fn with_http<T>(&self, action: impl FnOnce(&mut HttpVault) -> Result<T>) -> Result<T> {
        let mut vault = self
            .http
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        action(&mut vault)
    }

    /// Run `action` with exclusive access to the canonical drawings vault.
    ///
    /// # Errors
    /// See [`VaultService::with_vault`].
    pub fn with_drawings<T>(&self, action: impl FnOnce(&mut DrawingsVault) -> Result<T>) -> Result<T> {
        let mut vault = self
            .drawings
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        action(&mut vault)
    }
}

fn registry() -> &'static Mutex<HashMap<PathBuf, Arc<VaultService>>> {
    static REGISTRY: std::sync::OnceLock<Mutex<HashMap<PathBuf, Arc<VaultService>>>> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The canonical service for a vault root, scanning on first use and sharing
/// one instance across every consumer in the process. The registry keeps a
/// strong reference: keeping the scanned vaults warm is the entire point of
/// the service, and a weak entry would be dropped by short-lived consumers
/// (API requests), forcing a full rescan of all four spaces on every call.
/// Roots abandoned by a vault move are released with
/// [`evict_vault_service`].
///
/// # Errors
/// Returns the scan error when the vault cannot be opened.
pub fn shared_vault_service(root: &Path) -> Result<Arc<VaultService>> {
    let key = root.to_path_buf();
    let mut registry = registry()
        .lock()
        .map_err(|_| CoreError::InvalidInput("vault service registry poisoned".into()))?;
    if let Some(existing) = registry.get(&key) {
        return Ok(existing.clone());
    }
    let service = Arc::new(VaultService::open(root)?);
    registry.insert(key, service.clone());
    Ok(service)
}

/// Drop the canonical service for a root, releasing its scanned vaults. The
/// next consumer scans fresh from disk. Callers use this after relocating a
/// vault so the abandoned root does not pin memory or serve stale data.
pub fn evict_vault_service(root: &Path) {
    if let Ok(mut registry) = registry().lock() {
        registry.remove(root);
    }
}

impl VaultService {
    /// Lock the canonical snippet vault directly. Prefer `with_vault` for new
    /// code; the guard form exists for consumers that hold several vaults at
    /// once. Always lock in the order snippets, notes, http, drawings.
    pub fn vault_lock(&self) -> Result<std::sync::MutexGuard<'_, Vault>> {
        self.vault
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))
    }

    /// Lock the canonical notes vault. See [`VaultService::vault_lock`].
    pub fn notes_lock(&self) -> Result<std::sync::MutexGuard<'_, NotesVault>> {
        self.notes
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))
    }

    /// Lock the canonical HTTP vault. See [`VaultService::vault_lock`].
    pub fn http_lock(&self) -> Result<std::sync::MutexGuard<'_, HttpVault>> {
        self.http
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))
    }

    /// Lock the canonical drawings vault. See [`VaultService::vault_lock`].
    pub fn drawings_lock(&self) -> Result<std::sync::MutexGuard<'_, DrawingsVault>> {
        self.drawings
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))
    }
}
