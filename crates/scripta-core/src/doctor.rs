//! Markdown Vault integrity scanning.
//!
//! Vault Doctor is deliberately read-only at this layer: it reports concrete
//! file/state inconsistencies without guessing which user copy should win.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VaultDoctorFingerprint {
    pub mtime_ms: u64,
    pub path: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultDoctorItem {
    pub action: String,
    pub fingerprint: VaultDoctorFingerprint,
    pub kind: String,
    pub path: String,
    pub space: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultDoctorWarning {
    pub code: String,
    pub details: BTreeMap<String, String>,
    pub path: String,
    pub space: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultDoctorConflictGroup {
    pub id: String,
    pub items: Vec<VaultDoctorItem>,
    pub reason: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VaultDoctorSummary {
    pub affected_files: usize,
    pub blocked: usize,
    pub conflicts: usize,
    pub folders: usize,
    pub http_environments: usize,
    pub http_requests: usize,
    pub math_sheets: usize,
    pub notes: usize,
    pub skipped: usize,
    pub snippets: usize,
    pub warnings: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VaultDoctorReport {
    pub conflict_groups: Vec<VaultDoctorConflictGroup>,
    pub items: Vec<VaultDoctorItem>,
    pub summary: VaultDoctorSummary,
    pub warnings: Vec<VaultDoctorWarning>,
}

#[derive(Clone, Debug)]
struct EntityRecord {
    file_path: String,
    fingerprint: VaultDoctorFingerprint,
    id: u64,
    kind: &'static str,
    space: &'static str,
}

fn fingerprint(path: &Path) -> VaultDoctorFingerprint {
    let metadata = fs::metadata(path).ok();
    VaultDoctorFingerprint {
        mtime_ms: metadata
            .as_ref()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |duration| duration.as_millis() as u64),
        path: path.display().to_string(),
        size: metadata.map_or(0, |metadata| metadata.len()),
    }
}

fn posix_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn skipped_entry(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.') || name == "trash")
}

fn markdown_files(root: &Path) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !skipped_entry(entry.path()))
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            entry.file_type().is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        })
        .map(|entry| entry.into_path())
        .collect()
}

fn folders_missing_metadata(root: &Path) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| entry.depth() == 0 || !skipped_entry(entry.path()))
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.depth() > 0 && entry.file_type().is_dir())
        .map(|entry| entry.into_path())
        .filter(|path| !path.join(".meta.yaml").is_file())
        .collect()
}

fn has_merge_markers(source: &str) -> bool {
    source
        .lines()
        .any(|line| line.starts_with("<<<<<<<") || line == "=======" || line.starts_with(">>>>>>>"))
}

fn read_frontmatter(source: &str) -> (bool, bool, serde_yaml::Mapping) {
    let rest = if let Some(rest) = source.strip_prefix("---\r\n") {
        rest
    } else if let Some(rest) = source.strip_prefix("---\n") {
        rest
    } else {
        return (false, false, serde_yaml::Mapping::new());
    };
    let Some(end) = rest.find("\n---") else {
        return (true, true, serde_yaml::Mapping::new());
    };
    match serde_yaml::from_str::<serde_yaml::Mapping>(&rest[..end]) {
        Ok(mapping) => (true, false, mapping),
        Err(_) => (true, true, serde_yaml::Mapping::new()),
    }
}

fn yaml_id(mapping: &serde_yaml::Mapping, key: &str) -> Option<u64> {
    mapping
        .get(serde_yaml::Value::String(key.into()))
        .and_then(serde_yaml::Value::as_u64)
        .filter(|id| *id > 0)
}

fn conflicted_name(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.contains("conflict") || lower.contains("conflicted copy")
}

fn indexed_file_paths(space_root: &Path, space: &str) -> HashSet<String> {
    if space == "http" {
        let Ok(bytes) = fs::read(space_root.join(".state.yaml")) else {
            return HashSet::new();
        };
        let Ok(value) = serde_yaml::from_slice::<serde_yaml::Value>(&bytes) else {
            return HashSet::new();
        };
        return value
            .get("requests")
            .and_then(serde_yaml::Value::as_sequence)
            .into_iter()
            .flatten()
            .filter_map(|item| item.get("filePath").and_then(serde_yaml::Value::as_str))
            .map(str::to_owned)
            .collect();
    }
    let Ok(bytes) = fs::read(space_root.join(".masscode/state.json")) else {
        return HashSet::new();
    };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return HashSet::new();
    };
    let key = if space == "notes" {
        "notes"
    } else {
        "snippets"
    };
    value
        .get(key)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|item| item.get("filePath").and_then(serde_json::Value::as_str))
        .map(str::to_owned)
        .collect()
}

fn add_item(
    report: &mut VaultDoctorReport,
    action: &str,
    kind: &str,
    space: &str,
    path: String,
    absolute_path: &Path,
    status: &str,
) {
    report.items.push(VaultDoctorItem {
        action: action.into(),
        fingerprint: fingerprint(absolute_path),
        kind: kind.into(),
        path,
        space: space.into(),
        status: status.into(),
    });
}

fn add_conflict(
    report: &mut VaultDoctorReport,
    space: &str,
    reason: &str,
    path: String,
    absolute_path: &Path,
) {
    add_item(
        report,
        "detect-conflict",
        "conflict",
        space,
        path.clone(),
        absolute_path,
        "blocked",
    );
    let item = report.items.last().cloned();
    if let Some(item) = item {
        report.conflict_groups.push(VaultDoctorConflictGroup {
            id: format!("{space}:{reason}:{path}"),
            items: vec![item],
            reason: reason.into(),
        });
    }
}

fn inspect_state_files(root: &Path, report: &mut VaultDoctorReport) {
    let http_state = root.join("http/.state.yaml");
    if http_state.is_file() {
        match fs::read(&http_state)
            .ok()
            .and_then(|bytes| serde_yaml::from_slice::<serde_yaml::Value>(&bytes).ok())
        {
            Some(value) => {
                let environments = value
                    .get("environments")
                    .and_then(serde_yaml::Value::as_sequence)
                    .cloned()
                    .unwrap_or_default();
                report.summary.http_environments = environments.len();
                let mut seen = HashSet::new();
                for environment in environments {
                    if let Some(id) = environment.get("id").and_then(serde_yaml::Value::as_u64)
                        && !seen.insert(id)
                    {
                        add_item(
                            report,
                            "repair-environment-state",
                            "environment",
                            "http",
                            ".state.yaml".into(),
                            &http_state,
                            "pending",
                        );
                        report.warnings.push(VaultDoctorWarning {
                            code: "DUPLICATE_ENVIRONMENT_ID".into(),
                            details: BTreeMap::from([("id".into(), id.to_string())]),
                            path: ".state.yaml".into(),
                            space: "http".into(),
                        });
                        break;
                    }
                }
            }
            None => {
                add_item(
                    report,
                    "repair-environment-state",
                    "environment",
                    "http",
                    ".state.yaml".into(),
                    &http_state,
                    "blocked",
                );
            }
        }
    }

    let math_state = root.join("math/.state.yaml");
    if math_state.is_file() {
        match fs::read(&math_state)
            .ok()
            .and_then(|bytes| serde_yaml::from_slice::<serde_yaml::Value>(&bytes).ok())
        {
            Some(value) => {
                let sheets = value
                    .get("sheets")
                    .and_then(serde_yaml::Value::as_sequence)
                    .cloned()
                    .unwrap_or_default();
                report.summary.math_sheets = sheets.len();
                let active = value
                    .get("activeSheetId")
                    .and_then(serde_yaml::Value::as_str)
                    .map(str::to_owned);
                let mut seen = HashSet::new();
                let mut active_exists = active.is_none();
                for sheet in sheets {
                    let id = sheet.get("id").and_then(serde_yaml::Value::as_str);
                    if let Some(id) = id {
                        if Some(id.to_owned()) == active {
                            active_exists = true;
                        }
                        if !seen.insert(id.to_owned()) {
                            add_item(
                                report,
                                "repair-math-state",
                                "math-sheet",
                                "math",
                                ".state.yaml".into(),
                                &math_state,
                                "pending",
                            );
                            report.warnings.push(VaultDoctorWarning {
                                code: "DUPLICATE_MATH_SHEET_ID".into(),
                                details: BTreeMap::from([("id".into(), id.to_owned())]),
                                path: ".state.yaml".into(),
                                space: "math".into(),
                            });
                        }
                    }
                }
                if !active_exists {
                    add_item(
                        report,
                        "repair-math-state",
                        "math-sheet",
                        "math",
                        ".state.yaml".into(),
                        &math_state,
                        "pending",
                    );
                    report.warnings.push(VaultDoctorWarning {
                        code: "DANGLING_ACTIVE_MATH_SHEET".into(),
                        details: BTreeMap::new(),
                        path: ".state.yaml".into(),
                        space: "math".into(),
                    });
                }
            }
            None => {
                add_item(
                    report,
                    "repair-math-state",
                    "math-sheet",
                    "math",
                    ".state.yaml".into(),
                    &math_state,
                    "blocked",
                );
            }
        }
    }
}

/// Scan the Markdown Vault for merge corruption, identity conflicts,
/// unregistered files, missing folder metadata, and state consistency issues.
#[must_use]
pub fn scan_vault_doctor(root: &Path) -> VaultDoctorReport {
    let mut report = VaultDoctorReport::default();
    let mut entities = Vec::new();

    for (space, kind) in [("code", "snippet"), ("notes", "note"), ("http", "file")] {
        let space_root = root.join(space);
        let indexed = indexed_file_paths(&space_root, space);
        for absolute_path in markdown_files(&space_root) {
            let relative_path = posix_relative(&space_root, &absolute_path);
            let Ok(source) = fs::read_to_string(&absolute_path) else {
                add_item(
                    &mut report,
                    "skip",
                    kind,
                    space,
                    relative_path,
                    &absolute_path,
                    "skipped",
                );
                continue;
            };
            if has_merge_markers(&source) {
                add_conflict(
                    &mut report,
                    space,
                    "merge-markers",
                    relative_path,
                    &absolute_path,
                );
                continue;
            }
            if conflicted_name(&relative_path) {
                report.warnings.push(VaultDoctorWarning {
                    code: "CONFLICTED_COPY_NAME".into(),
                    details: BTreeMap::new(),
                    path: relative_path.clone(),
                    space: space.into(),
                });
            }
            let (has_frontmatter, invalid, mapping) = read_frontmatter(&source);
            if invalid {
                add_conflict(
                    &mut report,
                    space,
                    "invalid-frontmatter",
                    relative_path,
                    &absolute_path,
                );
                continue;
            }
            let id = yaml_id(&mapping, "id");
            if !has_frontmatter || id.is_none() {
                add_item(
                    &mut report,
                    if has_frontmatter {
                        "register-file"
                    } else {
                        "write-frontmatter"
                    },
                    kind,
                    space,
                    relative_path.clone(),
                    &absolute_path,
                    "pending",
                );
            } else if !indexed.contains(&relative_path) {
                add_item(
                    &mut report,
                    "register-file",
                    kind,
                    space,
                    relative_path.clone(),
                    &absolute_path,
                    "pending",
                );
            }
            if let Some(id) = id {
                entities.push(EntityRecord {
                    file_path: relative_path,
                    fingerprint: fingerprint(&absolute_path),
                    id,
                    kind,
                    space,
                });
            }
        }

        if space != "http" {
            for folder in folders_missing_metadata(&space_root) {
                add_item(
                    &mut report,
                    "create-folder-metadata",
                    "folder",
                    space,
                    posix_relative(&space_root, &folder),
                    &folder,
                    "pending",
                );
            }
        }
    }

    let mut duplicate_groups: BTreeMap<(String, String, u64), Vec<EntityRecord>> = BTreeMap::new();
    for entity in entities {
        duplicate_groups
            .entry((entity.space.into(), entity.kind.into(), entity.id))
            .or_default()
            .push(entity);
    }
    for ((space, kind, id), group) in duplicate_groups {
        if group.len() < 2 {
            continue;
        }
        let items = group
            .iter()
            .map(|entity| VaultDoctorItem {
                action: "reassign-id".into(),
                fingerprint: entity.fingerprint.clone(),
                kind: kind.clone(),
                path: entity.file_path.clone(),
                space: space.clone(),
                status: "needs-decision".into(),
            })
            .collect::<Vec<_>>();
        report.items.extend(items.iter().cloned());
        report.conflict_groups.push(VaultDoctorConflictGroup {
            id: format!("{space}:{kind}:{id}"),
            items,
            reason: "duplicate-id".into(),
        });
    }

    inspect_state_files(root, &mut report);

    report.summary.affected_files = report
        .items
        .iter()
        .filter(|item| item.status == "pending")
        .count();
    report.summary.snippets = report
        .items
        .iter()
        .filter(|item| item.kind == "snippet")
        .count();
    report.summary.notes = report
        .items
        .iter()
        .filter(|item| item.kind == "note")
        .count();
    report.summary.http_environments = report
        .items
        .iter()
        .filter(|item| item.kind == "environment")
        .count();
    report.summary.math_sheets = report
        .items
        .iter()
        .filter(|item| item.kind == "math-sheet")
        .count();
    report.summary.http_requests = report
        .items
        .iter()
        .filter(|item| item.space == "http")
        .count();
    report.summary.folders = report
        .items
        .iter()
        .filter(|item| item.kind == "folder")
        .count();
    report.summary.conflicts = report.conflict_groups.len();
    report.summary.blocked = report
        .items
        .iter()
        .filter(|item| item.status == "blocked")
        .count();
    report.summary.skipped = report
        .items
        .iter()
        .filter(|item| item.status == "skipped")
        .count();
    report.summary.warnings = report.warnings.len();
    report
}
