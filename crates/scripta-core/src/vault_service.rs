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
use std::time::{Duration, Instant};

/// Process-wide relocation coordination.
///
/// A vault move takes seconds on large trees. Without coordination, an
/// in-flight or freshly started REST/MCP/desktop write can land in the
/// source tree after its entries were staged — the write is then silently
/// deleted with the source — or recreate files at the abandoned root after
/// removal. Every service operation holds a read guard for its duration;
/// the move holds the write guard across the copy and the consumer switch,
/// which both waits for in-flight operations to finish and blocks new ones
/// until every consumer has been pointed at the destination. Operations
/// that were already holding a reference to the abandoned service observe
/// its `retired` flag and fail loudly instead of writing into the void.
///
/// std `RwLock` read recursion can deadlock once a writer waits, so nested
/// acquisitions on one thread share the outermost guard through a depth
/// counter — the common case is open_vaults chaining three accessors.
static RELOCATION_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());

thread_local! {
    static RELOCATION_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub struct RelocationReadGuard {
    real: Option<std::sync::RwLockReadGuard<'static, ()>>,
}

impl Drop for RelocationReadGuard {
    fn drop(&mut self) {
        RELOCATION_DEPTH.with(|depth| depth.set(depth.get().saturating_sub(1)));
    }
}

thread_local! {
    static IS_RELOCATOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn relocation_read() -> RelocationReadGuard {
    let nested = RELOCATION_DEPTH.with(|depth| {
        let current = depth.get();
        depth.set(current + 1);
        current > 0
    });
    // the relocator thread holds the write guard; a read acquisition there
    // would self-deadlock. The relocation orchestrator only performs file
    // operations plus the service retirement/switch, never vault data
    // operations, so skipping is correct — but the skip must exist so a
    // mistake deadlocks nothing and instead errors through retirement.
    let relocator = IS_RELOCATOR.with(std::cell::Cell::get);
    let real = if nested || relocator {
        None
    } else {
        Some(
            RELOCATION_LOCK
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    };
    RelocationReadGuard { real }
}

/// Exclusive relocation guard. Held across the physical move and the
/// consumer switch; every service operation started meanwhile waits.
pub struct RelocationWriteGuard(std::sync::RwLockWriteGuard<'static, ()>);

impl Drop for RelocationWriteGuard {
    fn drop(&mut self) {
        IS_RELOCATOR.with(|flag| flag.set(false));
    }
}

/// Begin a vault relocation. Blocks until in-flight operations finish.
///
/// While the guard is held, every service operation on any root waits.
/// The holder must not perform vault data operations itself — only the
/// physical move, service retirement, and consumer switching.
#[must_use]
pub fn begin_relocation() -> RelocationWriteGuard {
    let guard = RelocationWriteGuard(
        RELOCATION_LOCK
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    IS_RELOCATOR.with(|flag| flag.set(true));
    guard
}

use crate::drawings::DrawingsVault;
use crate::error::{CoreError, Result};
use crate::http::HttpVault;
use crate::notes::NotesVault;
use crate::vault::Vault;

pub struct VaultService {
    root: PathBuf,
    retired: std::sync::atomic::AtomicBool,
    vault: Mutex<Vault>,
    notes: Mutex<NotesVault>,
    http: Mutex<HttpVault>,
    drawings: Mutex<DrawingsVault>,
    baseline: Mutex<HashMap<PathBuf, (u64, u64)>>,
    last_check: Mutex<Instant>,
    vault_snap: Mutex<(u64, Arc<crate::vault::VaultSnapshot>)>,
    notes_snap: Mutex<(u64, Arc<crate::notes::NotesSnapshot>)>,
    http_snap: Mutex<(u64, Arc<crate::http::HttpSnapshot>)>,
}

impl VaultService {
    pub fn open(root: &Path) -> Result<Self> {
        // scan-repair writes during the initial scan are service writes;
        // without the scope they would look like external edits later.
        crate::writetrack::register_root(root);
        let scope = crate::writetrack::service_write_scope();
        let service = Self {
            root: root.to_path_buf(),
            retired: std::sync::atomic::AtomicBool::new(false),
            vault: Mutex::new(Vault::open(root)?),
            notes: Mutex::new(NotesVault::open(root)?),
            http: Mutex::new(HttpVault::open(root)?),
            drawings: Mutex::new(DrawingsVault::open(root)?),
            baseline: Mutex::new(HashMap::new()),
            last_check: Mutex::new(Instant::now()),
            vault_snap: Mutex::new((u64::MAX, Arc::new(crate::vault::VaultSnapshot {
                folders: Vec::new(),
                snippets: Vec::new(),
                tags: Vec::new(),
            }))),
            notes_snap: Mutex::new((u64::MAX, Arc::new(crate::notes::NotesSnapshot {
                folders: Vec::new(),
                notes: Vec::new(),
                tags: Vec::new(),
            }))),
            http_snap: Mutex::new((u64::MAX, Arc::new(crate::http::HttpSnapshot {
                folders: Vec::new(),
                requests: Vec::new(),
                environments: Vec::new(),
                active_environment_id: None,
                session_variables: std::collections::BTreeMap::new(),
            }))),
        };
        drop(scope);
        *service
            .baseline
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))? =
            vault_tree_state(root);
        Ok(service)
    }

    /// Copy-on-read snapshot of the snippet vault. The snapshot rebuilds
    /// only when the service write epoch advanced since the cached one —
    /// reads, frames, and repeated queries all share one `Arc` clone.
    /// Mutations are detected exactly through the write-attribution epoch,
    /// so no call site has to declare itself a writer.
    pub fn vault_snapshot(&self) -> Arc<crate::vault::VaultSnapshot> {
        self.check_external();
        let epoch = crate::writetrack::space_epoch(crate::writetrack::Space::Vault);
        let mut cache = match self.vault_snap.lock() {
            Ok(cache) => cache,
            Err(_) => {
                return Arc::new(crate::vault::VaultSnapshot {
                    folders: Vec::new(),
                    snippets: Vec::new(),
                    tags: Vec::new(),
                });
            }
        };
        if cache.0 != epoch {
            if let Ok(vault) = self.vault.lock() {
                *cache = (epoch, Arc::new(vault.snapshot()));
            }
        }
        cache.1.clone()
    }

    /// Copy-on-read snapshot of the notes vault. See [`VaultService::vault_snapshot`].
    pub fn notes_snapshot(&self) -> Arc<crate::notes::NotesSnapshot> {
        self.check_external();
        let epoch = crate::writetrack::space_epoch(crate::writetrack::Space::Notes);
        let mut cache = match self.notes_snap.lock() {
            Ok(cache) => cache,
            Err(_) => {
                return Arc::new(crate::notes::NotesSnapshot {
                    folders: Vec::new(),
                    notes: Vec::new(),
                    tags: Vec::new(),
                });
            }
        };
        if cache.0 != epoch {
            if let Ok(notes) = self.notes.lock() {
                *cache = (epoch, Arc::new(notes.snapshot()));
            }
        }
        cache.1.clone()
    }

    /// Copy-on-read snapshot of the HTTP vault. See [`VaultService::vault_snapshot`].
    pub fn http_snapshot(&self) -> Arc<crate::http::HttpSnapshot> {
        self.check_external();
        let epoch = crate::writetrack::space_epoch(crate::writetrack::Space::Http);
        let mut cache = match self.http_snap.lock() {
            Ok(cache) => cache,
            Err(_) => {
                return Arc::new(crate::http::HttpSnapshot {
                    folders: Vec::new(),
                    requests: Vec::new(),
                    environments: Vec::new(),
                    active_environment_id: None,
                    session_variables: std::collections::BTreeMap::new(),
                });
            }
        };
        if cache.0 != epoch {
            if let Ok(http) = self.http.lock() {
                *cache = (epoch, Arc::new(http.snapshot()));
            }
        }
        cache.1.clone()
    }

    /// Reload the canonical vaults when the vault tree changed outside the
    /// service. Throttled to one tree walk per second; the walk costs a few
    /// milliseconds even on large vaults and runs at most once per batch of
    /// operations. Service writes are attributed exactly and never trigger
    /// the reload, so protocol writes do not pay a rescan.
    pub fn check_external(&self) {
        // non-service writes (desktop-UI mutations today) must converge before
        // the service's next operation, not at the next throttled walk: the
        // throttle exists for external editors, not for writes happening inside
        // this same process.
        let force = {
            match self.last_check.lock() {
                Ok(last) => crate::writetrack::external_write_since(&self.root, *last),
                Err(_) => false,
            }
        };
        {
            let Ok(mut last) = self.last_check.lock() else {
                return;
            };
            if !force && last.elapsed() < Duration::from_secs(1) {
                return;
            }
            *last = Instant::now();
        }
        let current = vault_tree_state(&self.root);
        let Ok(mut baseline) = self.baseline.lock() else {
            return;
        };
        let mut external = false;
        for (path, state) in &current {
            if baseline.get(path) == Some(state) {
                continue;
            }
            if !crate::writetrack::is_service_write(path, Some(*state)) {
                external = true;
                break;
            }
        }
        if !external {
            for path in baseline.keys() {
                if current.contains_key(path) {
                    continue;
                }
                if !crate::writetrack::is_service_write(path, None) {
                    external = true;
                    break;
                }
            }
        }
        if external {
            let scope = crate::writetrack::service_write_scope();
            // Staged reload: scan each space into a fresh instance first and
            // swap under the space lock. In-place reloading mutated counters,
            // tags and folders before the fallible snippet scan, so a failure
            // halfway through left canonical memory partially refreshed — and
            // readers mid-reload could observe the mix. A swap is atomic per
            // space: consumers see the old instance or the new one, never a
            // blend. Spaces are independent data sets, so per-space (rather
            // than cross-space) atomicity is the correct consistency unit.
            //
            // Locks are acquired with try_lock: the callers of check_external
            // are themselves lock accessors that may already hold one of these
            // mutexes on this same thread (open_vaults in mcp.rs chains
            // vault_lock, notes_lock, http_lock), and std mutexes are not
            // reentrant — a blocking lock here is a self-deadlock. A
            // contention failure defers the swap: the baseline stays stale,
            // the next check retries, and memory keeps serving the last
            // consistent state.
            let staged_vault = Vault::open(&self.root);
            let staged_notes = NotesVault::open(&self.root);
            let staged_http = HttpVault::open(&self.root);
            let mut failed = false;
            match (staged_vault, staged_notes, staged_http) {
                (Ok(new_vault), Ok(new_notes), Ok(mut new_http)) => {
                    if let Ok(mut vault) = self.vault.try_lock() {
                        *vault = new_vault;
                    } else {
                        failed = true;
                    }
                    if let Ok(mut notes) = self.notes.try_lock() {
                        *notes = new_notes;
                    } else {
                        failed = true;
                    }
                    if let Ok(mut http) = self.http.try_lock() {
                        new_http.adopt_runtime_state(&http);
                        *http = new_http;
                    } else {
                        failed = true;
                    }
                }
                _ => failed = true,
            }
            drop(scope);
            if failed {
                return;
            }
            // the reload replaced memory without writing anything, so the
            // write epoch did not move on its own; snapshots must rebuild.
            crate::writetrack::bump_service_write_epoch();
        }
        *baseline = current;
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// True once the vault has been relocated away from this root. Retired
    /// services reject every operation: a consumer that captured the service
    /// before the move must fail loudly rather than write into a tree whose
    /// content now lives elsewhere.
    #[must_use]
    pub fn is_retired(&self) -> bool {
        self.retired.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Mark the service abandoned by a vault move. Called by the relocation
    /// orchestrator while holding the exclusive relocation guard.
    pub fn retire(&self) {
        self.retired.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn ensure_active(&self) -> Result<()> {
        if self.is_retired() {
            return Err(CoreError::InvalidInput(
                "vault was relocated; resolve the current vault root and retry".into(),
            ));
        }
        Ok(())
    }

    /// Run `action` with exclusive access to the canonical snippet vault.
    ///
    /// # Errors
    /// Propagates the vault error or the action's error. A poisoned lock
    /// surfaces as a storage error rather than a panic crossing the mutex.
    pub fn with_vault<T>(&self, action: impl FnOnce(&mut Vault) -> Result<T>) -> Result<T> {
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        let _write_scope = crate::writetrack::service_write_scope();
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
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        let _write_scope = crate::writetrack::service_write_scope();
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
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        let _write_scope = crate::writetrack::service_write_scope();
        let mut vault = self
            .http
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        action(&mut vault)
    }

    /// Run `action` with exclusive access to all three canonical vaults at
    /// once, for mutations that span spaces (AI workspace writes, undo
    /// batches). Locks are always taken in vault → notes → http order; no
    /// other code path nests these mutexes, so the ordering is deadlock-free
    /// by construction.
    ///
    /// # Errors
    /// See [`VaultService::with_vault`].
    pub fn with_all<T>(
        &self,
        action: impl FnOnce(&mut Vault, &mut NotesVault, &mut HttpVault) -> Result<T>,
    ) -> Result<T> {
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        let _write_scope = crate::writetrack::service_write_scope();
        let mut vault = self
            .vault
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        let mut notes = self
            .notes
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        let mut http = self
            .http
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        action(&mut vault, &mut notes, &mut http)
    }

    /// Run `action` with exclusive access to the canonical drawings vault.
    ///
    /// # Errors
    /// See [`VaultService::with_vault`].
    pub fn with_drawings<T>(&self, action: impl FnOnce(&mut DrawingsVault) -> Result<T>) -> Result<T> {
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        let _relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        let _write_scope = crate::writetrack::service_write_scope();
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
    crate::writetrack::unregister_root(root);
}

/// Mutex guard bundled with the relocation read guard it must not
/// outlive: protection ends only when the operation ends.
pub struct ServiceGuard<'a, T> {
    guard: std::sync::MutexGuard<'a, T>,
    _relocation: RelocationReadGuard,
}

impl<T> std::ops::Deref for ServiceGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> std::ops::DerefMut for ServiceGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

impl VaultService {
    /// Lock the canonical snippet vault directly. Prefer `with_vault` for new
    /// code; the guard form exists for consumers that hold several vaults at
    /// once. Always lock in the order snippets, notes, http, drawings.
    pub fn vault_lock(&self) -> Result<ServiceGuard<'_, Vault>> {
        let relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        crate::writetrack::mark_service_thread();
        let guard = self
            .vault
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        Ok(ServiceGuard {
            guard,
            _relocation: relocation,
        })
    }

    /// Lock the canonical notes vault. See [`VaultService::vault_lock`].
    pub fn notes_lock(&self) -> Result<ServiceGuard<'_, NotesVault>> {
        let relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        crate::writetrack::mark_service_thread();
        let guard = self
            .notes
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        Ok(ServiceGuard {
            guard,
            _relocation: relocation,
        })
    }

    /// Lock the canonical HTTP vault. See [`VaultService::vault_lock`].
    pub fn http_lock(&self) -> Result<ServiceGuard<'_, HttpVault>> {
        let relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        crate::writetrack::mark_service_thread();
        let guard = self
            .http
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        Ok(ServiceGuard {
            guard,
            _relocation: relocation,
        })
    }

    /// Lock the canonical drawings vault. See [`VaultService::vault_lock`].
    pub fn drawings_lock(&self) -> Result<ServiceGuard<'_, DrawingsVault>> {
        let relocation = relocation_read();
        self.ensure_active()?;
        self.check_external();
        crate::writetrack::mark_service_thread();
        let guard = self
            .drawings
            .lock()
            .map_err(|_| CoreError::InvalidInput("vault service lock poisoned".into()))?;
        Ok(ServiceGuard {
            guard,
            _relocation: relocation,
        })
    }
}

/// Snapshot the vault-relevant files under a root as (path -> mtime+size),
/// using the same filtering rules as the desktop file watcher: metadata and
/// content files only, hidden entries skipped except `.meta.yaml`.
#[must_use]
pub fn vault_tree_state(root: &Path) -> HashMap<PathBuf, (u64, u64)> {
    let mut entries = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if path.is_dir() {
                // .masscode is the vault content store itself; other hidden
                // directories are not vault data
                if !name.starts_with('.') || name == ".masscode" {
                    stack.push(path);
                }
                continue;
            }
            let relevant = matches!(name.as_ref(), "meta.yaml" | ".meta.yaml")
                || name.ends_with(".md")
                || name.ends_with(".yaml")
                || name.ends_with(".json")
                || name.ends_with(".excalidraw");
            if !relevant {
                continue;
            }
            if name.starts_with('.') && name != ".meta.yaml" {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |duration| duration.as_millis() as u64);
                entries.insert(path, (mtime, meta.len()));
            }
        }
    }
    entries
}
