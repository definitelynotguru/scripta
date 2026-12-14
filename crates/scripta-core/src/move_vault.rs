//! Vault relocation with upstream `moveVault.ts` semantics verbatim:
//! validation error messages, entry-wise moves with overwrite, and removal of
//! the source directory when it ends up empty.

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

fn copy_recursive(source: &Path, target: &Path) -> Result<(), String> {
    if source.is_dir() {
        fs::create_dir_all(target).map_err(|error| format!("could not create {}: {error}", target.display()))?;
        for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            copy_recursive(&entry.path(), &target.join(entry.file_name()))?;
        }
    } else {
        fs::copy(source, target).map_err(|error| format!("could not copy {}: {error}", source.display()))?;
    }
    Ok(())
}

fn move_entry(source: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        if target.is_dir() {
            fs::remove_dir_all(target).map_err(|error| error.to_string())?;
        } else {
            fs::remove_file(target).map_err(|error| error.to_string())?;
        }
    }
    match fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(_) => {
            // cross-device or a non-empty target directory: copy then remove
            copy_recursive(source, target)?;
            if source.is_dir() {
                fs::remove_dir_all(source).map_err(|error| error.to_string())
            } else {
                fs::remove_file(source).map_err(|error| error.to_string())
            }
        }
    }
}

/// Move every entry of the vault at `source` into `target`, upstream-verbatim.
///
/// # Errors
/// Upstream's exact validation messages.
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
    fs::create_dir_all(&target).map_err(|error| format!("could not create {}: {error}", target.display()))?;
    for entry in fs::read_dir(&source).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        move_entry(&entry.path(), &target.join(entry.file_name()))?;
    }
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
