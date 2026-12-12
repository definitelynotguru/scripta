//! massCode's cloud-placeholder pipeline: files visible in the vault but not
//! yet downloaded by the sync provider (iCloud Drive, Dropbox, OneDrive,
//! Google Drive). Reading such a file blocks until the network download
//! finishes, so detection is signature-based, hydration runs outside the app
//! through reader child processes that can be killed on timeout, and reads
//! that succeed disprove the placeholder verdict and are cached as
//! exemptions. The simulation escape hatch is ported verbatim: with
//! MASSCODE_SIMULATE_CLOUD_PLACEHOLDERS=1 any file carrying a hidden
//! `.<name>.cloudstub` sidecar counts as a placeholder, and deleting the
//! sidecar simulates the download completing.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::MetadataExt;

const MAX_CONCURRENT_DOWNLOADS: usize = 3;
const MAX_DOWNLOAD_ATTEMPTS: u32 = 3;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);
const RETRY_DELAY: Duration = Duration::from_secs(5);
const FAILED_RETRY_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const MAX_IMMEDIATE_COMPLETIONS: u32 = 3;

// Test seam mirroring massCode's own `setDatalessProbeForTests`: tests can
// force simulation mode without touching process-wide environment state.
static SIMULATION_OVERRIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_simulation_for_tests(enabled: bool) {
    SIMULATION_OVERRIDE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

fn simulation_enabled() -> bool {
    SIMULATION_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var("MASSCODE_SIMULATE_CLOUD_PLACEHOLDERS").ok().as_deref() == Some("1")
}

fn simulated_stub_path(path: &Path) -> Option<PathBuf> {
    let parent = path.parent()?;
    let name = path.file_name()?.to_str()?;
    Some(parent.join(format!(".{name}.cloudstub")))
}

fn has_simulated_stub(path: &Path) -> bool {
    simulated_stub_path(path).is_some_and(|stub| stub.exists())
}

#[derive(Clone, Debug)]
pub struct FileAvailability {
    pub exists: bool,
    pub is_cloud_placeholder: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    mtime: u64,
    ctime: u64,
}

fn stamp(metadata: &Metadata) -> Stamp {
    #[cfg(unix)]
    {
        Stamp { size: metadata.size(), mtime: metadata.mtime() as u64, ctime: metadata.ctime() as u64 }
    }
    #[cfg(not(unix))]
    {
        Stamp { size: metadata.len(), mtime: 0, ctime: 0 }
    }
}

fn has_placeholder_signature(metadata: &Metadata) -> bool {
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        return metadata.size() > 0 && metadata.blocks() == 0;
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Exemption cache mirroring massCode: files whose zero-block signature
/// proved false (inline btrfs files, resident NTFS files, network shares)
/// because their contents read fine. Keyed by path, invalidated when the
/// file's stamp changes.
#[derive(Debug)]
pub struct CloudProbe {
    exemptions: HashMap<PathBuf, Stamp>,
}

impl Default for CloudProbe {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudProbe {
    pub fn new() -> Self {
        Self { exemptions: HashMap::new() }
    }

    /// massCode `getFileAvailability`. The exactness ladder upstream climbs
    /// on macOS (SF_DATALESS via /usr/bin/stat) is a no-op elsewhere, where
    /// the sparse signature plus the read-exemption cache carry the verdict.
    pub fn availability(&mut self, path: &Path) -> FileAvailability {
        let metadata = match fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(_) => return FileAvailability { exists: false, is_cloud_placeholder: false },
        };
        if !metadata.is_file() {
            return FileAvailability { exists: true, is_cloud_placeholder: false };
        }
        if simulation_enabled() {
            return FileAvailability {
                exists: true,
                is_cloud_placeholder: has_simulated_stub(path),
            };
        }
        if !has_placeholder_signature(&metadata) {
            return FileAvailability { exists: true, is_cloud_placeholder: false };
        }
        if let Some(recorded) = self.exemptions.get(path)
            && *recorded == stamp(&metadata)
        {
            return FileAvailability { exists: true, is_cloud_placeholder: false };
        }
        FileAvailability { exists: true, is_cloud_placeholder: true }
    }

    /// massCode `markFileReadableDespiteZeroBlocks`: a successful read
    /// disproves the placeholder verdict until the file changes.
    pub fn mark_readable(&mut self, path: &Path) {
        if let Ok(metadata) = fs::metadata(path)
            && has_placeholder_signature(&metadata)
        {
            self.exemptions.insert(path.to_path_buf(), stamp(&metadata));
        }
    }

    /// massCode `markAppWrittenFileAsLocal`: content this app wrote is local
    /// by construction.
    pub fn mark_app_written(&mut self, path: &Path) {
        self.mark_readable(path);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CloudDownloadStatus {
    pub downloaded: u64,
    pub downloading: usize,
    pub failed: usize,
    pub queued: usize,
}

#[derive(Debug)]
struct ActiveDownload {
    reader: Option<Child>,
    started: Instant,
    previous_probe: Option<(u64, u64)>,
    last_poll: Instant,
}

enum Completion {
    Materialized(PathBuf),
    Failed(PathBuf),
}

/// massCode's hydration queue. The main principle is ported exactly: the app
/// never reads an undownloaded file itself. Hydration reads happen in child
/// processes (`cat` to /dev/null forces the provider to materialize; a hung
/// child can be killed, unlike a blocked thread). In simulation mode the
/// content is real, so completion means the sidecar disappearing.
pub struct CloudDownloadQueue {
    queue: VecDeque<(PathBuf, u32)>,
    queued: HashSet<PathBuf>,
    active: HashMap<PathBuf, ActiveDownload>,
    failed_at: HashMap<PathBuf, Instant>,
    immediate_completions: HashMap<PathBuf, u32>,
    downloaded: u64,
    retry_deadlines: Vec<(PathBuf, u32, Instant)>,
}

impl Default for CloudDownloadQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudDownloadQueue {
    pub fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            queued: HashSet::new(),
            active: HashMap::new(),
            failed_at: HashMap::new(),
            immediate_completions: HashMap::new(),
            downloaded: 0,
            retry_deadlines: Vec::new(),
        }
    }

    pub fn status(&self) -> CloudDownloadStatus {
        CloudDownloadStatus {
            downloaded: self.downloaded,
            downloading: self.active.len(),
            failed: self.failed_at.len(),
            queued: self.queue.len(),
        }
    }

    pub fn enqueue(&mut self, path: &Path) {
        let path = path.to_path_buf();
        if self.queued.contains(&path) || self.active.contains_key(&path) {
            return;
        }
        if let Some(failed_at) = self.failed_at.get(&path)
            && failed_at.elapsed() < FAILED_RETRY_COOLDOWN
        {
            return;
        }
        if self.immediate_completions.get(&path).copied().unwrap_or(0) >= MAX_IMMEDIATE_COMPLETIONS {
            return;
        }
        self.queued.insert(path.clone());
        self.queue.push_back((path, 0));
    }

    fn spawn_reader(path: &Path) -> Option<Child> {
        if simulation_enabled() {
            return None;
        }
        Command::new("cat")
            .arg(path)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .ok()
    }

    fn blocks_of(path: &Path) -> Option<(u64, u64)> {
        let metadata = fs::metadata(path).ok()?;
        #[cfg(unix)]
        {
            return Some((metadata.blocks(), metadata.mtime() as u64));
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            Some((1, 0))
        }
    }

    fn materialized(path: &Path) -> bool {
        if simulation_enabled() {
            return !has_simulated_stub(path);
        }
        Self::blocks_of(path).is_some_and(|(blocks, _)| blocks > 0)
    }

    /// Advance the queue: start downloads up to the concurrency cap, poll
    /// active ones for massCode's stable-two-probes completion, apply
    /// timeouts/retries. Returns the paths materialized since the last tick
    /// so the caller can rescan them.
    pub fn tick(&mut self) -> Vec<PathBuf> {
        let now = Instant::now();
        // requeue retries whose delay elapsed
        let mut index = 0;
        while index < self.retry_deadlines.len() {
            if self.retry_deadlines[index].2 <= now {
                let (path, attempts, _) = self.retry_deadlines.remove(index);
                if !self.queued.contains(&path) && !self.active.contains_key(&path) {
                    self.queued.insert(path.clone());
                    self.queue.push_back((path, attempts));
                }
            } else {
                index += 1;
            }
        }
        let mut immediate: Vec<PathBuf> = Vec::new();
        // start new downloads up to the cap
        while self.active.len() < MAX_CONCURRENT_DOWNLOADS
            && let Some((path, attempts)) = self.queue.pop_front()
        {
            self.queued.remove(&path);
            if attempts >= MAX_DOWNLOAD_ATTEMPTS {
                self.failed_at.insert(path, now);
                continue;
            }
            // a file that already materialized completes immediately; massCode
            // bounds the sync->enqueue loop this can otherwise create
            if Self::materialized(&path) {
                *self.immediate_completions.entry(path.clone()).or_insert(0) += 1;
                self.downloaded += 1;
                immediate.push(path);
                continue;
            }
            let reader = Self::spawn_reader(&path);
            self.active.insert(
                path,
                ActiveDownload {
                    reader,
                    started: now,
                    previous_probe: None,
                    last_poll: now,
                },
            );
        }
        // poll active downloads
        let mut completions: Vec<Completion> = Vec::new();
        for (path, active) in self.active.iter_mut() {
            // reader child exited successfully: contents were read to the end
            let reader_done = match active.reader.as_mut() {
                Some(child) => matches!(child.try_wait(), Ok(Some(status)) if status.success()),
                None => false,
            };
            let probe = Self::blocks_of(path);
            let stable = match (active.previous_probe, probe) {
                (Some(previous), Some(current)) => previous == current,
                _ => false,
            };
            if reader_done || (Self::materialized(path) && stable) {
                completions.push(Completion::Materialized(path.clone()));
                continue;
            }
            active.previous_probe = probe;
            if active.started.elapsed() > DOWNLOAD_TIMEOUT {
                completions.push(Completion::Failed(path.clone()));
            }
        }
        let mut materialized_paths = std::mem::take(&mut immediate);
        for completion in completions {
            match completion {
                Completion::Materialized(path) => {
                    if let Some(mut active) = self.active.remove(&path) {
                        if let Some(mut child) = active.reader.take() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                    }
                    self.downloaded += 1;
                    materialized_paths.push(path);
                }
                Completion::Failed(path) => {
                    let attempts = if let Some(mut active) = self.active.remove(&path) {
                        if let Some(mut child) = active.reader.take() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        1
                    } else {
                        1
                    };
                    let _ = attempts;
                    // retry after the upstream delay, giving up into failed after the cap
                    self.retry_deadlines.push((path.clone(), 1, now + RETRY_DELAY));
                }
            }
        }
        materialized_paths
    }
}

impl std::fmt::Debug for CloudDownloadQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudDownloadQueue")
            .field("status", &self.status())
            .finish()
    }
}
