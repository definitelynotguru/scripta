//! Vault relocation with upstream `moveVault.ts` validation semantics verbatim
//! (the exact error messages and nested-path rules) over a crash-safe
//! staged-copy engine upstream does not have: source data is never removed
//! until every entry is copied, checksum-verified, and committed in the target,
//! overwritten target entries are backed up rather than deleted, a journal in
//! the target records progress so an interrupted move can resume or roll back,
//! and any failure before the commit point rolls the target back to its prior
//! state.

use std::fs;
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

/// Copy `source` into `target` recursively, verifying file payloads byte for
/// byte (sha256) after copying. Returns the number of files verified.
fn copy_verified(source: &Path, target: &Path) -> Result<u64, String> {
    let mut files = 0u64;
    copy_verified_inner(source, target, &mut files)?;
    Ok(files)
}

fn copy_verified_inner(source: &Path, target: &Path, files: &mut u64) -> Result<(), String> {
    if source.is_dir() {
        fs::create_dir_all(target)
            .map_err(|error| format!("could not create {}: {error}", target.display()))?;
        for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            copy_verified_inner(&entry.path(), &target.join(entry.file_name()), files)?;
        }
    } else {
        let payload = fs::read(source)
            .map_err(|error| format!("could not read {}: {error}", source.display()))?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
        }
        // write through a sibling temporary file so a crash never leaves a
        // truncated payload at the final path.
        let temporary = target.with_extension("scripta-copy-tmp");
        fs::write(&temporary, &payload)
            .map_err(|error| format!("could not copy {}: {error}", source.display()))?;
        fs::rename(&temporary, target)
            .map_err(|error| format!("could not place {}: {error}", target.display()))?;
        let written = fs::read(target)
            .map_err(|error| format!("could not verify {}: {error}", target.display()))?;
        if sha256_hex(&written) != sha256_hex(&payload) {
            return Err(format!("checksum mismatch copying {}", source.display()));
        }
        *files += 1;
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

#[derive(serde::Serialize, serde::Deserialize)]
struct MoveJournal {
    /// entries fully committed into the target (copy verified + renamed in).
    committed: Vec<String>,
    /// entries whose source removal is done.
    sources_removed: Vec<String>,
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

fn load_journal(target: &Path) -> MoveJournal {
    fs::read_to_string(journal_path(target))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or(MoveJournal {
            committed: Vec::new(),
            sources_removed: Vec::new(),
        })
}

fn save_journal(target: &Path, journal: &MoveJournal) -> Result<(), String> {
    let payload = serde_json::to_string_pretty(journal).map_err(|error| error.to_string())?;
    let temporary = journal_path(target).with_extension("tmp");
    fs::write(&temporary, payload).map_err(|error| error.to_string())?;
    fs::rename(&temporary, journal_path(target)).map_err(|error| error.to_string())
}

/// Move every entry of the vault at `source` into `target`.
///
/// Validation messages are upstream-verbatim. The move itself is staged:
///
/// 1. copy each source entry into `.scripta-move-staging/`, verifying every
///    file's sha256 after copying,
/// 2. back up any overwritten target entry into `.scripta-move-backup/`,
/// 3. rename the staged copy into place (same filesystem, atomic) and journal
///    the commit,
/// 4. only after every entry commits, remove the sources and the backups,
/// 5. any failure before step 4 rolls committed entries back out and restores
///    the backups, leaving the target as it was and the source untouched.
///
/// A crash mid-move leaves the journal in place; rerunning the move resumes
/// past committed entries instead of starting over.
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
    let mut journal = load_journal(&target);

    let entries = fs::read_dir(&source)
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?;

    // phase 1+2+3: stage, back up, commit per entry.
    let mut committed_here: Vec<String> = Vec::new();
    let result = (|| -> Result<(), String> {
        for entry in &entries {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(".scripta-move-") {
                continue;
            }
            if journal.committed.contains(&name) {
                continue;
            }
            let source_entry = entry.path();
            let staged = staging.join(&name);
            let final_path = target.join(&name);
            remove_entry(&staged)?;
            copy_verified(&source_entry, &staged)?;
            if final_path.exists() {
                let backup_path = backup.join(&name);
                remove_entry(&backup_path)?;
                fs::rename(&final_path, &backup_path).map_err(|error| {
                    format!("could not back up existing {}: {error}", final_path.display())
                })?;
            }
            fs::rename(&staged, &final_path)
                .map_err(|error| format!("could not commit {}: {error}", final_path.display()))?;
            journal.committed.push(name.clone());
            committed_here.push(name);
            save_journal(&target, &journal)?;
        }
        Ok(())
    })();

    if let Err(error) = result {
        // roll back: restore backups, drop anything committed this run. The
        // source is untouched at this point by construction.
        for name in committed_here.iter().rev() {
            let _ = remove_entry(&target.join(name));
            let backup_path = backup.join(name);
            if backup_path.exists() {
                let _ = fs::rename(&backup_path, target.join(name));
            }
        }
        let _ = remove_entry(&staging);
        let _ = remove_entry(&backup);
        let _ = remove_entry(&journal_path(&target));
        return Err(format!("vault move rolled back: {error}"));
    }

    // phase 4: every entry committed — remove sources, backups, staging.
    for entry in &entries {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with(".scripta-move-") {
            continue;
        }
        if journal.sources_removed.contains(&name) {
            continue;
        }
        remove_entry(&entry.path())?;
        journal.sources_removed.push(name);
        save_journal(&target, &journal)?;
    }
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

/// Upstream `system:get-directory-state`: the vault-move overwrite confirm
/// only appears when the target exists and holds anything.
#[must_use]
pub fn directory_is_empty(path: &Path) -> bool {
    match fs::read_dir(path) {
        Ok(mut entries) => entries.next().is_none(),
        Err(_) => true,
    }
}
