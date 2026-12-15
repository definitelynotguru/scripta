//! Write attribution for change detection.
//!
//! The vault service caches canonical instances in memory. Its own mutations
//! keep memory correct, so rescanning after them is pure waste; writes from
//! anywhere else (the desktop UI before it migrates, or an external editor)
//! must invalidate the cache. Both kinds of write travel through the same
//! atomic-write helpers, so the helpers record exactly what they wrote here,
//! tagged by whether the write happened inside a service operation. Change
//! detection can then attribute every changed path on disk to either the
//! service (skip) or anything else (reload).

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

thread_local! {
    static IN_SERVICE: Cell<bool> = const { Cell::new(false) };
}

/// RAII scope marking the current thread's writes as service-mediated.
/// Restores the previous state on drop.
pub struct ServiceWriteScope {
    prior: bool,
}

impl Drop for ServiceWriteScope {
    fn drop(&mut self) {
        IN_SERVICE.with(|cell| cell.set(self.prior));
    }
}

/// Enter a service-write scope on the current thread.
#[must_use]
pub fn service_write_scope() -> ServiceWriteScope {
    let prior = IN_SERVICE.with(|cell| cell.replace(true));
    ServiceWriteScope { prior }
}

/// Permanently mark the current thread as service-mediated. Used by the
/// guard-returning accessors: their writes happen after the accessor returns,
/// on dedicated protocol worker threads that only ever serve the service.
pub fn mark_service_thread() {
    IN_SERVICE.with(|cell| cell.set(true));
}

fn in_service() -> bool {
    IN_SERVICE.with(Cell::get)
}

/// Monotonic epoch of service-mediated writes. Snapshot publication compares
/// epochs around an operation instead of trusting call sites to declare
/// themselves mutating: any write or delete recorded inside a service scope
/// bumps the epoch exactly once per actual write.
static SERVICE_WRITE_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[must_use]
pub fn service_write_epoch() -> u64 {
    SERVICE_WRITE_EPOCH.load(std::sync::atomic::Ordering::SeqCst)
}

/// Force the epoch forward without a write. External-edit reloads replace
/// vault memory without writing anything, and snapshots must still rebuild.
pub fn bump_service_write_epoch() {
    SERVICE_WRITE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

fn note_service_write() {
    if in_service() {
        SERVICE_WRITE_EPOCH.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

enum WriteRecord {
    Written { mtime_ms: u64, len: u64, by_service: bool },
    Deleted { by_service: bool },
}

/// Recent writes that did NOT go through any service operation. The vault
/// service watches this list to converge before its next operation rather
/// than at the next throttled tree walk: a protocol write issued between a
/// desktop-UI write and the once-a-second walk would otherwise build on
/// stale memory and clobber the UI's write at the file level.
static EXTERNAL_WRITES: OnceLock<Mutex<Vec<(PathBuf, Instant)>>> = OnceLock::new();

fn external_writes() -> &'static Mutex<Vec<(PathBuf, Instant)>> {
    EXTERNAL_WRITES.get_or_init(|| Mutex::new(Vec::new()))
}

fn note_external_write(path: &Path) {
    if in_service() {
        return;
    }
    if let Ok(mut writes) = external_writes().lock() {
        if writes.len() > 4096 {
            let cutoff = Instant::now() - Duration::from_secs(30);
            writes.retain(|(_, at)| *at > cutoff);
        }
        writes.push((path.to_path_buf(), Instant::now()));
    }
}

/// True when a non-service write landed under `root` since `since`.
#[must_use]
pub fn external_write_since(root: &Path, since: Instant) -> bool {
    let Ok(writes) = external_writes().lock() else {
        return false;
    };
    writes
        .iter()
        .any(|(path, at)| *at >= since && path.starts_with(root))
}

fn registry() -> &'static Mutex<HashMap<PathBuf, (WriteRecord, Instant)>> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, (WriteRecord, Instant)>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

fn mtime_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_millis() as u64)
}

fn insert(path: &Path, record: WriteRecord) {
    let Ok(mut registry) = registry().lock() else {
        return;
    };
    // bound memory: once the table grows past a few thousand entries, drop
    // records older than two minutes. Exact stat matching means old records
    // carry no correctness value beyond the window where a poller could
    // still observe the change.
    if registry.len() > 8192 {
        let cutoff = Instant::now() - Duration::from_secs(120);
        registry.retain(|_, (_, at)| *at > cutoff);
    }
    registry.insert(path.to_path_buf(), (record, Instant::now()));
}

/// Record a file the engine just wrote. Call after the rename lands so the
/// stat reflects the final committed state.
pub fn record_write(path: &Path) {
    note_service_write();
    note_external_write(path);
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    insert(
        path,
        WriteRecord::Written {
            mtime_ms: mtime_ms(&meta),
            len: meta.len(),
            by_service: in_service(),
        },
    );
}

/// Record a file or directory the engine just deleted.
pub fn record_delete(path: &Path) {
    note_service_write();
    note_external_write(path);
    insert(path, WriteRecord::Deleted { by_service: in_service() });
}

/// Decide whether the observed state of `path` is fully explained by a
/// service-mediated write. `current` is the file's current (mtime_ms, len),
/// or None when the path no longer exists.
pub fn is_service_write(path: &Path, current: Option<(u64, u64)>) -> bool {
    let Ok(registry) = registry().lock() else {
        return false;
    };
    if let Some((record, _)) = registry.get(path) {
        match (record, current) {
            (WriteRecord::Written { mtime_ms, len, by_service }, Some(now)) => {
                if *by_service && (*mtime_ms, *len) == now {
                    return true;
                }
            }
            (WriteRecord::Deleted { by_service }, None) => {
                if *by_service {
                    return true;
                }
            }
            _ => {}
        }
    }
    // a path missing because an ancestor directory was deleted by the service
    if current.is_none() {
        let mut ancestor = path.parent();
        while let Some(dir) = ancestor {
            if let Some((WriteRecord::Deleted { by_service: true }, _)) = registry.get(dir) {
                return true;
            }
            match dir.parent() {
                Some(parent) => ancestor = Some(parent),
                None => break,
            }
        }
    }
    false
}

/// Atomic durable file write shared by every vault space: unique staged
/// temporary name, payload fsync before rename, directory fsync after, and
/// write-attribution recording for change detection.
pub(crate) fn write_atomic(path: impl AsRef<Path>, contents: String) -> crate::error::Result<()> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    use crate::error::CoreError;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
    }
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64);
    let temporary = path.with_extension(format!(
        "tmp-{}-{}-{}",
        std::process::id(),
        now_ms,
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    {
        let mut file = std::fs::File::create(&temporary).map_err(|error| CoreError::io(&temporary, error))?;
        file.write_all(contents.as_bytes())
            .map_err(|error| CoreError::io(&temporary, error))?;
        file.sync_all().map_err(|error| CoreError::io(&temporary, error))?;
    }
    std::fs::rename(&temporary, path).map_err(|error| CoreError::io(path, error))?;
    if let Some(parent) = path.parent()
        && let Ok(directory) = std::fs::File::open(parent)
    {
        let _ = directory.sync_all();
    }
    record_write(path);
    Ok(())
}
