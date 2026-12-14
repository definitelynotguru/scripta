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

fn percent_decode(input: &str) -> Option<String> {
    let mut out = Vec::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() + 1 {
                return None;
            }
            let hex = std::str::from_utf8(bytes.get(index + 1..index + 3)?).ok()?;
            let value = u8::from_str_radix(hex, 16).ok()?;
            out.push(value);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Upstream `parseNotesAssetName`: percent-decoded basename only — anything
/// with a path separator or `..` is rejected.
fn parse_notes_asset_name(value: &str) -> Option<String> {
    let file_name = percent_decode(value)?;
    if file_name.is_empty()
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains("..")
    {
        return None;
    }
    let basename = std::path::Path::new(&file_name)
        .file_name()
        .and_then(|name| name.to_str())?;
    if basename != file_name {
        return None;
    }
    Some(file_name)
}

fn extract_notes_asset_names(source: &str) -> Vec<String> {
    let mut names = Vec::new();
    let needle = "masscode://notes-asset/";
    let mut rest = source;
    while let Some(position) = rest.find(needle) {
        let after = &rest[position + needle.len()..];
        let end = after
            .find(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\r' | ')' | '<' | '>' | '\'' | '"'))
            .unwrap_or(after.len());
        if let Some(name) = parse_notes_asset_name(&after[..end]) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        rest = &after[end..];
    }
    names
}

fn file_sha256(path: &Path) -> Option<String> {
    use sha2::Digest;
    let bytes = fs::read(path).ok()?;
    Some(format!("{:x}", sha2::Sha256::digest(&bytes)))
}

/// Verbatim port of upstream `inspectNotesAssets`: compares each referenced
/// `masscode://notes-asset/<name>` across the legacy (`notes/assets`) and
/// current (`notes/.masscode/assets`) folders. Cloud-placeholder reasons are
/// not ported — scripta has no cloud sync, so placeholders cannot exist.
fn inspect_notes_assets(
    report: &mut VaultDoctorReport,
    notes_root: &Path,
    note_path: &str,
    source: &str,
) {
    let legacy_root = notes_root.join("assets");
    let current_root = notes_root.join(".masscode").join("assets");
    for asset_name in extract_notes_asset_names(source) {
        let source_path = legacy_root.join(&asset_name);
        let destination_path = current_root.join(&asset_name);
        let source_exists = source_path.is_file();
        let destination_exists = destination_path.is_file();
        let details = |reason: &str| {
            let mut details = BTreeMap::new();
            details.insert("assetName".into(), asset_name.clone());
            details.insert(
                "destination".into(),
                posix_relative(notes_root, &destination_path),
            );
            details.insert("source".into(), posix_relative(notes_root, &source_path));
            details.insert("reason".into(), reason.into());
            details
        };
        let push = |report: &mut VaultDoctorReport, code: &str, reason: &str| {
            report.warnings.push(VaultDoctorWarning {
                code: code.into(),
                details: details(reason),
                path: note_path.to_string(),
                space: "notes".into(),
            });
        };
        if source_exists && destination_exists {
            match (file_sha256(&source_path), file_sha256(&destination_path)) {
                (Some(source_hash), Some(destination_hash)) => {
                    if source_hash == destination_hash {
                        push(report, "NOTES_LEGACY_ASSET", "legacy-copy-remains");
                    } else {
                        push(report, "NOTES_ASSET_DESTINATION_CONFLICT", "content-mismatch");
                    }
                }
                _ => push(report, "NOTES_ASSET_MIGRATION_PENDING", "inspection-unavailable"),
            }
        } else if source_exists {
            push(report, "NOTES_LEGACY_ASSET", "destination-missing");
        } else if !destination_exists {
            push(report, "NOTES_ASSET_MISSING", "source-and-destination-missing");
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
                    file_path: relative_path.clone(),
                    fingerprint: fingerprint(&absolute_path),
                    id,
                    kind,
                    space,
                });
            }
            if space == "notes" {
                inspect_notes_assets(&mut report, &space_root, &relative_path, &source);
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

fn yaml_key(key: &str) -> serde_yaml::Value {
    serde_yaml::Value::String(key.into())
}

fn write_yaml_atomic(path: &Path, value: &serde_yaml::Value) -> bool {
    let Ok(text) = serde_yaml::to_string(value) else {
        return false;
    };
    let temporary = path.with_extension("doctor-tmp");
    if fs::write(&temporary, text).is_err() {
        return false;
    }
    fs::rename(&temporary, path).is_ok()
}

fn repair_math_state(root: &Path) {
    let path = root.join("math/.state.yaml");
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let Ok(mut value) = serde_yaml::from_slice::<serde_yaml::Value>(&bytes) else {
        return;
    };
    let Some(mapping) = value.as_mapping_mut() else {
        return;
    };
    let sheets_key = yaml_key("sheets");
    let sheets = mapping
        .get(&sheets_key)
        .and_then(serde_yaml::Value::as_sequence)
        .cloned()
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64);
    let mut repaired = Vec::new();
    let mut seen = HashSet::new();
    for (index, sheet) in sheets.into_iter().enumerate() {
        let mut sheet = sheet
            .as_mapping()
            .cloned()
            .unwrap_or_else(serde_yaml::Mapping::new);
        let id_key = yaml_key("id");
        let valid_id = sheet
            .get(&id_key)
            .and_then(serde_yaml::Value::as_str)
            .filter(|id| !id.is_empty() && !seen.contains(*id))
            .map(str::to_owned);
        let id = valid_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        seen.insert(id.clone());
        sheet.insert(id_key, serde_yaml::Value::String(id));
        for (key, fallback) in [
            (
                "name",
                serde_yaml::Value::String(format!("Untitled {}", index + 1)),
            ),
            ("content", serde_yaml::Value::String(String::new())),
        ] {
            let yaml_key = yaml_key(key);
            if sheet.get(&yaml_key).is_none_or(|value| value.is_null()) {
                sheet.insert(yaml_key, fallback);
            }
        }
        for key in ["createdAt", "updatedAt"] {
            let yaml_key = yaml_key(key);
            if sheet
                .get(&yaml_key)
                .and_then(serde_yaml::Value::as_u64)
                .is_none()
            {
                sheet.insert(yaml_key, serde_yaml::Value::Number(now.into()));
            }
        }
        repaired.push(serde_yaml::Value::Mapping(sheet));
    }
    let active_key = yaml_key("activeSheetId");
    let active = mapping
        .get(&active_key)
        .and_then(serde_yaml::Value::as_str)
        .map(str::to_owned);
    let active_valid = active.as_deref().is_some_and(|active| {
        repaired
            .iter()
            .any(|sheet| sheet.get("id").and_then(serde_yaml::Value::as_str) == Some(active))
    });
    let next_active = if active_valid {
        active
    } else {
        repaired
            .first()
            .and_then(|sheet| sheet.get("id").and_then(serde_yaml::Value::as_str))
            .map(str::to_owned)
    };
    match next_active {
        Some(id) => {
            mapping.insert(active_key, serde_yaml::Value::String(id));
        }
        None => {
            mapping.insert(active_key, serde_yaml::Value::Null);
        }
    }
    mapping.insert(sheets_key, serde_yaml::Value::Sequence(repaired));
    let _ = write_yaml_atomic(&path, &value);
}

fn repair_http_environment_state(root: &Path) {
    let path = root.join("http/.state.yaml");
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let Ok(mut value) = serde_yaml::from_slice::<serde_yaml::Value>(&bytes) else {
        return;
    };
    let Some(mapping) = value.as_mapping_mut() else {
        return;
    };
    let environments_key = yaml_key("environments");
    let environments = mapping
        .get(&environments_key)
        .and_then(serde_yaml::Value::as_sequence)
        .cloned()
        .unwrap_or_default();
    let counters_key = yaml_key("counters");
    let mut next_id = mapping
        .get(&counters_key)
        .and_then(|counters| counters.get("environmentId"))
        .and_then(serde_yaml::Value::as_u64)
        .unwrap_or(0);
    for environment in &environments {
        next_id = next_id.max(
            environment
                .get("id")
                .and_then(serde_yaml::Value::as_u64)
                .unwrap_or(0),
        );
    }
    let mut seen = HashSet::new();
    let mut repaired = Vec::new();
    for environment in environments {
        let mut environment = environment
            .as_mapping()
            .cloned()
            .unwrap_or_else(serde_yaml::Mapping::new);
        let id_key = yaml_key("id");
        let id = environment
            .get(&id_key)
            .and_then(serde_yaml::Value::as_u64)
            .filter(|id| *id > 0 && !seen.contains(id));
        let id = if let Some(id) = id {
            id
        } else {
            next_id += 1;
            next_id
        };
        seen.insert(id);
        environment.insert(id_key, serde_yaml::Value::Number(id.into()));
        let variables_key = yaml_key("variables");
        if environment
            .get(&variables_key)
            .and_then(serde_yaml::Value::as_mapping)
            .is_none()
        {
            environment.insert(
                variables_key,
                serde_yaml::Value::Mapping(Default::default()),
            );
        }
        repaired.push(serde_yaml::Value::Mapping(environment));
    }
    let active_key = yaml_key("activeEnvironmentId");
    let active = mapping.get(&active_key).and_then(serde_yaml::Value::as_u64);
    let active_valid = active.is_some_and(|active| {
        repaired.iter().any(|environment| {
            environment.get("id").and_then(serde_yaml::Value::as_u64) == Some(active)
        })
    });
    if active.is_some() && !active_valid {
        mapping.insert(active_key, serde_yaml::Value::Null);
    }
    if let Some(counters) = mapping
        .get_mut(&counters_key)
        .and_then(serde_yaml::Value::as_mapping_mut)
    {
        counters.insert(
            yaml_key("environmentId"),
            serde_yaml::Value::Number(next_id.into()),
        );
    }
    mapping.insert(environments_key, serde_yaml::Value::Sequence(repaired));
    let _ = write_yaml_atomic(&path, &value);
}

/// Apply Vault Doctor's safe, non-destructive repairs and rescan.
///
/// Space runtime synchronization registers valid unregistered Markdown files and
/// folder metadata only when that space has no blocked or decision-requiring
/// conflict. Conflict copies and duplicate-id ownership are never guessed here.
#[must_use]
pub fn apply_vault_doctor(root: &Path) -> VaultDoctorReport {
    let before = scan_vault_doctor(root);
    let conflicted_spaces = before
        .items
        .iter()
        .filter(|item| item.status == "blocked" || item.status == "needs-decision")
        .map(|item| item.space.clone())
        .collect::<HashSet<_>>();

    if !conflicted_spaces.contains("code")
        && let Ok(mut vault) = crate::Vault::open(root)
        && vault.reload().is_err()
    {
        // The rescan below is authoritative; synchronization failure simply
        // leaves the corresponding pending items visible.
    }
    if !conflicted_spaces.contains("notes")
        && let Ok(mut notes) = crate::NotesVault::open(root)
        && notes.reload().is_err()
    {
        // See above: repairs are best-effort and never destructive.
    }
    if !conflicted_spaces.contains("http")
        && let Ok(mut http) = crate::HttpVault::open(root)
        && http.reload().is_err()
    {
        // See above: repairs are best-effort and never destructive.
    }
    repair_http_environment_state(root);
    repair_math_state(root);
    scan_vault_doctor(root)
}

fn replace_frontmatter_id(source: &str, id: u64) -> Option<String> {
    let rest = if let Some(rest) = source.strip_prefix("---\r\n") {
        rest
    } else {
        source.strip_prefix("---\n")?
    };
    let end = rest.find("\n---")?;
    let frontmatter = &rest[..end];
    let mut body = &rest[end + 4..];
    if let Some(stripped) = body.strip_prefix("\r\n") {
        body = stripped;
    } else if let Some(stripped) = body.strip_prefix('\n') {
        body = stripped;
    }
    let mut lines = frontmatter.lines().map(str::to_owned).collect::<Vec<_>>();
    if let Some(line) = lines.iter_mut().find(|line| line.starts_with("id:")) {
        *line = format!("id: {id}");
    } else {
        lines.insert(0, format!("id: {id}"));
    }
    Some(format!("---\n{}\n---\n{}", lines.join("\n"), body))
}

fn write_text_atomic(path: &Path, text: String) -> bool {
    let temporary = path.with_extension("doctor-tmp");
    if fs::write(&temporary, text).is_err() {
        return false;
    }
    fs::rename(&temporary, path).is_ok()
}

fn next_markdown_entity_id(root: &Path, space: &str) -> u64 {
    let mut next_id = 1_u64;
    let space_root = root.join(space);
    for path in markdown_files(&space_root) {
        if let Ok(source) = fs::read_to_string(path) {
            let (_, _, mapping) = read_frontmatter(&source);
            if let Some(id) = yaml_id(&mapping, "id") {
                next_id = next_id.max(id + 1);
            }
        }
    }
    let state_next = if space == "http" {
        fs::read(space_root.join(".state.yaml"))
            .ok()
            .and_then(|bytes| serde_yaml::from_slice::<serde_yaml::Value>(&bytes).ok())
            .and_then(|value| {
                value
                    .get("counters")
                    .and_then(|counters| counters.get("requestId"))
                    .and_then(serde_yaml::Value::as_u64)
            })
    } else {
        fs::read(space_root.join(".masscode/state.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .and_then(|value| {
                let key = if space == "notes" {
                    "noteId"
                } else {
                    "snippetId"
                };
                value
                    .get("counters")
                    .and_then(|counters| counters.get(key))
                    .and_then(serde_json::Value::as_u64)
            })
    };
    if let Some(counter) = state_next {
        next_id = next_id.max(counter + 1);
    }
    next_id
}

/// Apply one explicit duplicate-id ownership decision and rescan.
///
/// `keep_path` keeps its id; every other file in the group is atomically
/// rewritten with the next unused id. Fingerprints are checked before any
/// write so files changed after the preview are never overwritten.
#[must_use]
pub fn apply_vault_doctor_duplicate_decision(
    root: &Path,
    group_id: &str,
    keep_path: &str,
) -> VaultDoctorReport {
    let preview = scan_vault_doctor(root);
    let Some(group) = preview
        .conflict_groups
        .iter()
        .find(|group| group.reason == "duplicate-id" && group.id == group_id)
    else {
        return preview;
    };
    if !group.items.iter().any(|item| item.path == keep_path) {
        return preview;
    }
    let unchanged = group.items.iter().all(|item| {
        let current = fingerprint(Path::new(&item.fingerprint.path));
        current.mtime_ms == item.fingerprint.mtime_ms && current.size == item.fingerprint.size
    });
    if !unchanged {
        return preview;
    }

    let Some(space) = group.items.first().map(|item| item.space.clone()) else {
        return preview;
    };
    let mut next_id = next_markdown_entity_id(root, &space);
    for item in &group.items {
        if item.path == keep_path {
            continue;
        }
        let absolute_path = PathBuf::from(&item.fingerprint.path);
        let Ok(source) = fs::read_to_string(&absolute_path) else {
            continue;
        };
        let Some(replaced) = replace_frontmatter_id(&source, next_id) else {
            continue;
        };
        if write_text_atomic(&absolute_path, replaced) {
            next_id += 1;
        }
    }
    apply_vault_doctor(root)
}
