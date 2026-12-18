//! Vault relocation with upstream `moveVault.ts` validation semantics verbatim
//! (the exact error messages and nested-path rules) over a crash-safe
//! transaction engine upstream does not have.
//!
//! The move is a state machine with six stages, and every transition is
//! persisted to a fsynced journal in the target before the operation it
//! describes begins:
//!
//! 1. **prepare** — write the journal identifying the transaction, source,
//!    target, and the full entry list before any data moves,
//! 2. **stage** — copy each entry into `.scripta-move-staging/` streamed in
//!    chunks with an incremental sha256, then re-read and re-hash the copy,
//! 3. **backup** — move overwritten target entries into `.scripta-move-backup/`,
//! 4. **commit** — rename staged copies into place and fsync the target,
//! 5. **verify** — re-read every committed file and compare hashes once more,
//! 6. **remove** — delete sources one at a time, then the backups, the
//!    staging area, and finally the journal itself.
//!
//! A crash at any point leaves enough state to resume or recover: rerun the
//! move and it picks up from the journal. A malformed journal, or one naming
//! a different source or target, is a hard error rather than silent data
//! loss. An active failure before the remove stage rolls back only if every
//! rollback step succeeds; if rollback itself fails, the backups and journal
//! are left in place for manual recovery and both errors are reported.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

fn normalize(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| {
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(path)
        }
    })
}

fn is_nested_path(parent: &Path, child: &Path) -> bool {
    child.starts_with(parent) && child != parent
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct StreamingHasher {
    inner: sha2::Sha256,
}

impl StreamingHasher {
    fn new() -> Self {
        use sha2::Digest;
        Self {
            inner: sha2::Sha256::new(),
        }
    }
    fn update(&mut self, bytes: &[u8]) {
        use sha2::Digest;
        self.inner.update(bytes);
    }
    fn finish(self) -> String {
        use sha2::Digest;
        self.inner
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file =
        fs::File::open(path).map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let mut hasher = StreamingHasher::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finish())
}

/// Copy one file streamed in 64 KiB chunks, hashing source bytes as they
/// pass through, then re-read the copy and compare hashes. Memory use is
/// constant regardless of file size.
fn copy_file_verified(source: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let temporary = target.with_extension("scripta-copy-tmp");
    let mut input = fs::File::open(source)
        .map_err(|error| format!("could not read {}: {error}", source.display()))?;
    let source_hash = {
        let mut output = fs::File::create(&temporary)
            .map_err(|error| format!("could not copy {}: {error}", source.display()))?;
        let mut hasher = StreamingHasher::new();
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = input
                .read(&mut buffer)
                .map_err(|error| format!("could not read {}: {error}", source.display()))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
            output
                .write_all(&buffer[..read])
                .map_err(|error| format!("could not copy {}: {error}", source.display()))?;
        }
        output
            .sync_all()
            .map_err(|error| format!("could not flush {}: {error}", source.display()))?;
        hasher.finish()
    };
    fs::rename(&temporary, target)
        .map_err(|error| format!("could not place {}: {error}", target.display()))?;
    let written_hash = hash_file(target)?;
    if written_hash != source_hash {
        return Err(format!("checksum mismatch copying {}", source.display()));
    }
    Ok(())
}

/// Copy `source` into `target` recursively, verifying every file.
fn copy_verified(source: &Path, target: &Path) -> Result<(), String> {
    if source.is_dir() {
        fs::create_dir_all(target)
            .map_err(|error| format!("could not create {}: {error}", target.display()))?;
        for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            copy_verified(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else {
        copy_file_verified(source, target)?;
    }
    Ok(())
}

fn remove_entry(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|error| error.to_string())
    } else {
        fs::remove_file(path).map_err(|error| error.to_string())
    }
}

#[derive(serde::Serialize, serde::Deserialize, Default, Clone, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
struct EntryState {
    staged: bool,
    backed_up: bool,
    committed: bool,
    verified: bool,
    source_removed: bool,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct MoveJournal {
    /// journal format version; mismatches are hard errors.
    version: u32,
    /// unique transaction id so a stale journal from another move is never
    /// mistaken for this one.
    transaction: String,
    source: String,
    target: String,
    /// set before the first source entry is removed. Once removal begins,
    /// recovery is strictly roll-forward for every entry: a removal can fail
    /// partway through a tree, leaving the journal's per-entry flag false
    /// while some source files are already gone, and rolling the target copy
    /// back would destroy the only complete copy.
    #[serde(default)]
    source_removal_started: bool,
    entries: BTreeMap<String, EntryState>,
}

impl Default for MoveJournal {
    fn default() -> Self {
        Self {
            version: 2,
            transaction: String::new(),
            source: String::new(),
            target: String::new(),
            source_removal_started: false,
            entries: BTreeMap::new(),
        }
    }
}

fn journal_path(target: &Path) -> PathBuf {
    target.join(".scripta-move-journal.json")
}

fn staging_dir(target: &Path) -> PathBuf {
    target.join(".scripta-move-staging")
}

fn backup_dir(target: &Path) -> PathBuf {
    target.join(".scripta-move-backup")
}

enum JournalLoad {
    Fresh,
    Resume(MoveJournal),
}

fn load_journal(source: &Path, target: &Path) -> Result<JournalLoad, String> {
    let path = journal_path(target);
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(JournalLoad::Fresh),
        Err(error) => return Err(format!("could not read move journal: {error}")),
    };
    let journal: MoveJournal = serde_json::from_str(&raw).map_err(|error| {
        format!(
            "move journal at {} is unreadable or malformed ({error}); \
             resolve it manually before retrying the move",
            path.display()
        )
    })?;
    if journal.version != 2 {
        return Err(format!(
            "move journal at {} has an unknown version; resolve it manually",
            path.display()
        ));
    }
    if journal.source != source.to_string_lossy() || journal.target != target.to_string_lossy() {
        return Err(format!(
            "move journal at {} belongs to a different relocation ({} -> {}); \
             resolve it manually before moving this vault",
            path.display(),
            journal.source,
            journal.target
        ));
    }
    Ok(JournalLoad::Resume(journal))
}

/// Persist the journal with the same durability discipline as vault writes:
/// payload fsynced before the rename, directory fsynced after, so a crash
/// cannot lose recovery information.
fn save_journal(target: &Path, journal: &MoveJournal) -> Result<(), String> {
    let payload = serde_json::to_string_pretty(journal).map_err(|error| error.to_string())?;
    let temporary = journal_path(target).with_extension("tmp");
    {
        let mut file = fs::File::create(&temporary).map_err(|error| error.to_string())?;
        file.write_all(payload.as_bytes())
            .map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
    }
    fs::rename(&temporary, journal_path(target)).map_err(|error| error.to_string())?;
    if let Ok(directory) = fs::File::open(target) {
        let _ = directory.sync_all();
    }
    Ok(())
}

fn sync_directory(path: &Path) {
    if let Ok(directory) = fs::File::open(path) {
        let _ = directory.sync_all();
    }
}

/// Move every entry of the vault at `source` into `target`. See the module
/// documentation for the state machine. Validation messages are upstream
/// verbatim.
///
/// # Errors
/// Upstream's exact validation messages, or a description of the failed step.
pub fn move_vault_contents(source: &Path, target: &Path) -> Result<(), String> {
    if target.as_os_str().is_empty() {
        return Err("Target vault path is required.".into());
    }
    let source = normalize(source);
    let target = normalize(target);
    if source == target {
        return Err("Cannot move the vault to the current directory.".into());
    }
    if is_nested_path(&source, &target) {
        return Err("Cannot move the vault into a nested directory.".into());
    }
    if is_nested_path(&target, &source) {
        return Err("Cannot move the vault into a parent directory of the current vault.".into());
    }
    if !source.exists() {
        return Err("Current vault path does not exist.".into());
    }
    fs::create_dir_all(&target)
        .map_err(|error| format!("could not create {}: {error}", target.display()))?;

    let staging = staging_dir(&target);
    let backup = backup_dir(&target);
    fs::create_dir_all(&staging).map_err(|error| error.to_string())?;
    fs::create_dir_all(&backup).map_err(|error| error.to_string())?;

    // stage 1: prepare the transaction and persist the journal before any
    // data moves.
    let mut journal = match load_journal(&source, &target)? {
        JournalLoad::Fresh => {
            let names = fs::read_dir(&source)
                .map_err(|error| error.to_string())?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| error.to_string())?
                .iter()
                .map(|entry| entry.file_name().to_string_lossy().to_string())
                .filter(|name| !name.starts_with(".scripta-move-"))
                .collect::<Vec<_>>();
            let mut entries = BTreeMap::new();
            for name in names {
                entries.insert(name, EntryState::default());
            }
            let transaction = format!(
                "{}-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis())
                    .unwrap_or(0),
                std::process::id()
            );
            let journal = MoveJournal {
                version: 2,
                transaction,
                source: source.to_string_lossy().to_string(),
                target: target.to_string_lossy().to_string(),
                source_removal_started: false,
                entries,
            };
            save_journal(&target, &journal)?;
            journal
        }
        JournalLoad::Resume(journal) => journal,
    };

    let result = run_stages(&source, &target, &staging, &backup, &mut journal);
    if let Err(error) = result {
        return Err(rollback(&target, &staging, &backup, &journal, error));
    }

    // finalize: drop the backups, staging, and journal, then the source dir
    // when empty.
    remove_entry(&backup)?;
    remove_entry(&staging)?;
    remove_entry(&journal_path(&target))?;
    if source.exists()
        && fs::read_dir(&source)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false)
    {
        let _ = fs::remove_dir(&source);
    }
    Ok(())
}

fn run_stages(
    source: &Path,
    target: &Path,
    staging: &Path,
    backup: &Path,
    journal: &mut MoveJournal,
) -> Result<(), String> {
    let names = journal.entries.keys().cloned().collect::<Vec<_>>();

    // stage 2: stage and verify every entry before committing any.
    for name in &names {
        if journal.entries[name].staged {
            continue;
        }
        let staged = staging.join(name);
        remove_entry(&staged)?;
        copy_verified(&source.join(name), &staged)?;
        journal.entries.get_mut(name).expect("entry").staged = true;
        save_journal(target, journal)?;
    }

    // stage 3: back up overwritten target entries.
    for name in &names {
        if journal.entries[name].backed_up {
            continue;
        }
        let final_path = target.join(name);
        if final_path.exists() {
            let backup_path = backup.join(name);
            remove_entry(&backup_path)?;
            fs::rename(&final_path, &backup_path).map_err(|error| {
                format!("could not back up existing {}: {error}", final_path.display())
            })?;
        }
        journal.entries.get_mut(name).expect("entry").backed_up = true;
        save_journal(target, journal)?;
    }

    // stage 4: commit staged copies into place and flush durable state.
    for name in &names {
        if journal.entries[name].committed {
            continue;
        }
        let final_path = target.join(name);
        let staged_path = staging.join(name);
        if !staged_path.exists() && final_path.exists() {
            // crash between the original commit rename and its journal write:
            // the data is already in place and stage 5 verifies it byte for
            // byte, so re-renaming would only fail spuriously
            journal.entries.get_mut(name).expect("entry").committed = true;
            save_journal(target, journal)?;
            continue;
        }
        fs::rename(&staged_path, &final_path)
            .map_err(|error| format!("could not commit {}: {error}", final_path.display()))?;
        sync_directory(target);
        journal.entries.get_mut(name).expect("entry").committed = true;
        save_journal(target, journal)?;
    }

    // stage 5: verify the committed tree once more against the sources.
    for name in &names {
        if journal.entries[name].verified {
            continue;
        }
        verify_tree(&source.join(name), &target.join(name))?;
        journal.entries.get_mut(name).expect("entry").verified = true;
        save_journal(target, journal)?;
    }

    // stage 6: remove the sources one at a time. Persist the point of no
    // return before the first removal: past this line the only safe recovery
    // direction is forward, because any entry's removal may be half-done when
    // it fails.
    if !journal.source_removal_started {
        journal.source_removal_started = true;
        save_journal(target, journal)?;
    }
    for name in &names {
        if journal.entries[name].source_removed {
            continue;
        }
        // the source may have been modified between the stage-5 verification
        // and this removal — the in-process relocation lock cannot stop an
        // external editor. Re-verify immediately before deleting; a mismatch
        // rolls the modification forward into the target so no acknowledged
        // or external write is silently deleted with the source.
        if source.join(name).exists() && verify_tree(&source.join(name), &target.join(name)).is_err() {
            copy_verified(&source.join(name), &target.join(name))?;
            verify_tree(&source.join(name), &target.join(name)).map_err(|error| {
                format!(
                    "source {} changed during relocation and could not be rolled forward: {error}",
                    source.join(name).display()
                )
            })?;
        }
        remove_entry(&source.join(name))?;
        journal.entries.get_mut(name).expect("entry").source_removed = true;
        save_journal(target, journal)?;
    }
    Ok(())
}

/// Re-verify a committed tree against its source, file by file.
fn verify_tree(source: &Path, target: &Path) -> Result<(), String> {
    if source.is_dir() {
        for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            verify_tree(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else if hash_file(source)? != hash_file(target)? {
        return Err(format!(
            "committed {} failed final verification",
            target.display()
        ));
    }
    Ok(())
}

/// Roll the target back to its pre-move state. Every rollback step must
/// succeed; if one fails, the backups and journal stay in place so no
/// recovery information is ever destroyed, and both errors are reported.
fn rollback(
    target: &Path,
    staging: &Path,
    backup: &Path,
    journal: &MoveJournal,
    error: String,
) -> String {
    let mut rollback_errors = Vec::new();
    let mut rolled_forward = Vec::new();
    let mut names = journal.entries.keys().collect::<Vec<_>>();
    names.reverse();
    for name in names {
        let state = &journal.entries[name];
        if state.source_removed || journal.source_removal_started {
            // roll-forward only: the source data is gone, so the committed
            // copy at the target is the ONLY copy. Deleting it would be data
            // loss, and restoring the overwritten backup over it would be
            // worse. The entry's move is treated as complete; the journal
            // stays so a retry converges the remaining entries.
            rolled_forward.push(name.clone());
            continue;
        }
        if state.committed {
            if let Err(remove_error) = remove_entry(&target.join(name)) {
                rollback_errors.push(format!("{name}: {remove_error}"));
                continue;
            }
        }
        if state.backed_up {
            let backup_path = backup.join(name);
            if backup_path.exists()
                && let Err(rename_error) = fs::rename(&backup_path, target.join(name))
            {
                rollback_errors.push(format!("{name}: {rename_error}"));
            }
        }
    }
    if !rollback_errors.is_empty() {
        return format!(
            "vault move failed ({error}) and rollback itself failed ({}); \
             backups and journal remain under {} for manual recovery",
            rollback_errors.join("; "),
            target.display()
        );
    }
    if !rolled_forward.is_empty() {
        return format!(
            "vault move partially rolled back: {error}. {} entries ({}) had already \
             completed and remain at the target; retrying the move converges them. \
             The journal and backups stay under {} until then",
            rolled_forward.len(),
            rolled_forward.join(", "),
            target.display()
        );
    }
    // rollback is complete only when these removals succeed; otherwise the
    // recovery information must stay.
    for artifact in [staging.to_path_buf(), backup.to_path_buf(), journal_path(target)] {
        if let Err(cleanup_error) = remove_entry(&artifact) {
            return format!(
                "vault move failed ({error}) and rollback cleanup failed ({cleanup_error}); \
                 backups and journal remain under {} for manual recovery",
                target.display()
            );
        }
    }
    format!("vault move rolled back: {error}")
}

/// Upstream `system:get-directory-state`: the vault-move overwrite confirm
/// only appears when the target exists and holds anything.
#[must_use]
pub fn directory_is_empty(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    }
}
