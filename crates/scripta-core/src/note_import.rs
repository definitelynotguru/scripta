//! Obsidian Markdown import for massCode-compatible notes vaults.

use std::collections::{BTreeMap, BTreeSet};

use serde_yaml::Value;

use crate::NotePatch;
use crate::error::Result;
use crate::model::Id;
use crate::notes::NotesVault;
use crate::snippet_import::{normalize_import_entry_name, normalize_import_tag, unique_strings};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteImportFile {
    pub name: String,
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteImportCandidate {
    pub content: String,
    pub folder_path: Vec<String>,
    pub name: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteImportParseResult {
    pub notes: Vec<NoteImportCandidate>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteImportPreview {
    pub folders: Vec<(String, usize)>,
    pub notes: usize,
    pub tags: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteImportSummary {
    pub root_folder: Option<Id>,
    pub first_note: Option<Id>,
    pub folders: usize,
    pub notes: usize,
    pub tags: usize,
    pub warnings: Vec<String>,
}

fn import_path(file: &NoteImportFile) -> String {
    if file.relative_path.is_empty() {
        file.name.replace('\\', "/")
    } else {
        file.relative_path.replace('\\', "/")
    }
}

fn is_supported_markdown_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") && !lower.ends_with(".excalidraw.md")
}

fn path_dirname(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

fn path_basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn folder_path(path: &str) -> Vec<String> {
    path_dirname(path)
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(|part| normalize_import_entry_name(Some(part), "Imported"))
        .filter(|part| !part.is_empty())
        .collect()
}

fn note_name(path: &str) -> String {
    let basename = path_basename(path);
    let stem = if basename.to_ascii_lowercase().ends_with(".md") {
        &basename[..basename.len().saturating_sub(3)]
    } else {
        basename
    };
    normalize_import_entry_name(Some(stem), "Untitled note")
}

struct ParsedFrontmatter {
    content: String,
    ignored_keys: Vec<String>,
    invalid: bool,
    tags: Vec<String>,
}

fn parse_frontmatter(content: &str) -> ParsedFrontmatter {
    let frontmatter = regex::Regex::new(r"(?s)^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)([\s\S]*)$")
        .expect("frontmatter regex");
    let Some(captures) = frontmatter.captures(content) else {
        return ParsedFrontmatter {
            content: content.into(),
            ignored_keys: Vec::new(),
            invalid: false,
            tags: Vec::new(),
        };
    };
    let yaml_source = captures.get(1).map_or("", |capture| capture.as_str());
    let body = captures.get(2).map_or("", |capture| capture.as_str());
    let parsed = serde_yaml::from_str::<Value>(yaml_source);
    let Ok(parsed) = parsed else {
        return ParsedFrontmatter {
            content: content.into(),
            ignored_keys: Vec::new(),
            invalid: true,
            tags: Vec::new(),
        };
    };
    let Some(mapping) = parsed.as_mapping() else {
        return ParsedFrontmatter {
            content: body.into(),
            ignored_keys: Vec::new(),
            invalid: false,
            tags: Vec::new(),
        };
    };
    let mut ignored_keys = Vec::new();
    let mut tags = Vec::new();
    for (key, _value) in mapping {
        let Some(key) = key.as_str() else {
            continue;
        };
        if key != "tags" {
            ignored_keys.push(key.to_string());
        }
    }
    if let Some(raw_tags) = mapping.get(Value::String("tags".into())) {
        if let Some(raw_tags) = raw_tags.as_str() {
            tags = raw_tags
                .split([',', ' ', '\t', '\n'])
                .filter_map(|tag| normalize_import_tag(Some(tag)))
                .collect();
        } else if let Some(raw_tags) = raw_tags.as_sequence() {
            tags = raw_tags
                .iter()
                .filter_map(Value::as_str)
                .filter_map(|tag| normalize_import_tag(Some(tag)))
                .collect();
        }
    }
    ParsedFrontmatter {
        content: body.into(),
        ignored_keys,
        invalid: false,
        tags,
    }
}

fn importable_tag(tag: &str) -> bool {
    tag.chars()
        .any(|character| character.is_alphabetic() || character == '_')
        && !tag.chars().all(|character| character.is_ascii_digit())
}

fn unique_importable_tags(tags: Vec<String>) -> Vec<String> {
    unique_strings(tags.into_iter().filter(|tag| importable_tag(tag)))
}

fn has_wiki_links(content: &str) -> bool {
    let bytes = content.as_bytes();
    let mut index = 0;
    while index + 3 < bytes.len() {
        if bytes[index] == b'[' && bytes[index + 1] == b'[' {
            let before_is_image = index > 0 && bytes[index - 1] == b'!';
            if !before_is_image && content[index..].find("]]").is_some() {
                return true;
            }
        }
        index += 1;
    }
    false
}

fn has_attachment_references(content: &str) -> bool {
    if content.contains("![[") {
        return true;
    }
    let mut rest = content;
    while let Some(start) = rest.find("![") {
        let after = &rest[start + 2..];
        let Some(close) = after.find("](") else {
            break;
        };
        let target = &after[close + 2..];
        let Some(end) = target.find(')') else {
            break;
        };
        let destination = target[..end].trim();
        if !destination.starts_with("http://")
            && !destination.starts_with("https://")
            && !destination.starts_with("data:")
            && !destination.starts_with('#')
        {
            return true;
        }
        rest = &target[end..];
    }
    false
}

/// Parse Obsidian-compatible Markdown files without writing to the vault.
#[must_use]
pub fn parse_obsidian_markdown_files(files: &[NoteImportFile]) -> NoteImportParseResult {
    let mut result = NoteImportParseResult::default();
    for file in files {
        let path = import_path(file);
        if !is_supported_markdown_file(&path) {
            if path.to_ascii_lowercase().ends_with(".excalidraw.md") {
                result
                    .warnings
                    .push(format!("{path}: Excalidraw Markdown skipped"));
            }
            continue;
        }
        let parsed = parse_frontmatter(&file.content);
        if parsed.invalid {
            result
                .warnings
                .push(format!("{path}: invalid frontmatter kept as Markdown"));
        }
        if parsed.content.trim().is_empty() {
            result
                .warnings
                .push(format!("{path}: empty Markdown skipped"));
            continue;
        }
        if !parsed.ignored_keys.is_empty() {
            result.warnings.push(format!(
                "{path}: frontmatter fields ignored: {}",
                parsed.ignored_keys.join(", ")
            ));
        }
        if has_attachment_references(&parsed.content) {
            result
                .warnings
                .push(format!("{path}: attachment references kept as Markdown"));
        }
        if has_wiki_links(&parsed.content) {
            result
                .warnings
                .push(format!("{path}: wiki links kept as Markdown"));
        }
        result.notes.push(NoteImportCandidate {
            content: parsed.content,
            folder_path: folder_path(&path),
            name: note_name(&path),
            tags: unique_importable_tags(parsed.tags),
        });
    }
    if result.notes.is_empty() && result.warnings.is_empty() {
        result
            .warnings
            .push("obsidian: no Markdown files found".into());
    }
    result
}

/// Build a no-write preview of an Obsidian import.
#[must_use]
pub fn preview_obsidian_import(files: &[NoteImportFile]) -> NoteImportPreview {
    let result = parse_obsidian_markdown_files(files);
    preview_obsidian_import_result(&result)
}

/// Build a no-write preview from an already parsed Obsidian result.
#[must_use]
pub fn preview_obsidian_import_result(result: &NoteImportParseResult) -> NoteImportPreview {
    let mut folders = BTreeMap::<String, usize>::new();
    let mut tags = BTreeMap::<String, String>::new();
    for note in &result.notes {
        if !note.folder_path.is_empty() {
            *folders.entry(note.folder_path.join("/")).or_default() += 1;
        }
        for tag in &note.tags {
            tags.entry(tag.to_lowercase())
                .or_insert_with(|| tag.clone());
        }
    }
    NoteImportPreview {
        folders: folders.into_iter().collect(),
        notes: result.notes.len(),
        tags: tags.into_values().collect(),
        warnings: result.warnings.clone(),
    }
}

fn unique_note_folder_name(notes: &NotesVault, parent: Option<Id>, base: &str) -> String {
    let siblings = notes
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .map(|folder| folder.name.to_lowercase())
        .collect::<BTreeSet<_>>();
    if !siblings.contains(&base.to_lowercase()) {
        return base.into();
    }
    for suffix in 1..=10_000 {
        let candidate = format!("{base} {suffix}");
        if !siblings.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{base} {}", fallback_unique_suffix())
}

pub(crate) fn fallback_unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

fn unique_note_name(notes: &NotesVault, folder: Option<Id>, base: &str) -> String {
    let names = notes
        .notes()
        .iter()
        .filter(|note| note.folder_id == folder && note.is_deleted == 0)
        .map(|note| note.name.to_lowercase())
        .collect::<BTreeSet<_>>();
    if !names.contains(&base.to_lowercase()) {
        return base.into();
    }
    for suffix in 1..=10_000 {
        let candidate = format!("{base} {suffix}");
        if !names.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{base} {}", fallback_unique_suffix())
}

fn ensure_note_folder_path(
    notes: &mut NotesVault,
    root: Id,
    path: &[String],
    created: &mut usize,
) -> Result<Id> {
    let mut parent = root;
    for part in path {
        let name = normalize_import_entry_name(Some(part), "Imported");
        if let Some(existing) = notes
            .folders()
            .iter()
            .find(|folder| {
                folder.parent_id == Some(parent) && folder.name.eq_ignore_ascii_case(&name)
            })
            .map(|folder| folder.id)
        {
            parent = existing;
        } else {
            parent = notes.create_folder(&name, Some(parent))?;
            *created += 1;
        }
    }
    Ok(parent)
}

fn get_or_create_note_tag(
    notes: &mut NotesVault,
    name: &str,
    created: &mut usize,
) -> Result<Option<Id>> {
    let Some(name) = normalize_import_tag(Some(name)) else {
        return Ok(None);
    };
    if let Some(existing) = notes
        .tags()
        .iter()
        .find(|tag| tag.name.eq_ignore_ascii_case(&name))
        .map(|tag| tag.id)
    {
        return Ok(Some(existing));
    }
    let id = notes.create_tag(&name)?;
    *created += 1;
    Ok(Some(id))
}

/// Apply an already parsed Obsidian import into a massCode-compatible notes vault.
///
/// # Errors
/// Returns note/folder/tag persistence errors.
pub fn apply_obsidian_import_result(
    notes_vault: &mut NotesVault,
    result: NoteImportParseResult,
) -> Result<NoteImportSummary> {
    let mut summary = NoteImportSummary {
        warnings: result.warnings,
        ..NoteImportSummary::default()
    };
    if result.notes.is_empty() {
        return Ok(summary);
    }
    let root_name = unique_note_folder_name(notes_vault, None, "Obsidian");
    let root = notes_vault.create_folder(&root_name, None)?;
    summary.root_folder = Some(root);
    summary.folders = 1;
    for candidate in result.notes {
        let folder = ensure_note_folder_path(
            notes_vault,
            root,
            &candidate.folder_path,
            &mut summary.folders,
        )?;
        let name = unique_note_name(
            notes_vault,
            Some(folder),
            &normalize_import_entry_name(Some(&candidate.name), "Untitled note"),
        );
        let note_id = notes_vault.create_note(&name, Some(folder), None)?;
        if summary.first_note.is_none() {
            summary.first_note = Some(note_id);
        }
        notes_vault.update_note(
            note_id,
            NotePatch {
                content: Some(candidate.content),
                ..NotePatch::default()
            },
        )?;
        for tag in candidate.tags {
            if let Some(tag_id) = get_or_create_note_tag(notes_vault, &tag, &mut summary.tags)? {
                let note = notes_vault.note(note_id).expect("created note").clone();
                let mut tags = note.tags;
                if !tags.contains(&tag_id) {
                    tags.push(tag_id);
                }
                notes_vault.update_note(
                    note_id,
                    NotePatch {
                        tags: Some(tags),
                        ..NotePatch::default()
                    },
                )?;
            }
        }
        summary.notes += 1;
    }
    Ok(summary)
}

/// Parse and apply Obsidian Markdown files into a notes vault.
///
/// # Errors
/// Returns note/folder/tag persistence errors.
pub fn apply_obsidian_import(
    notes_vault: &mut NotesVault,
    files: &[NoteImportFile],
) -> Result<NoteImportSummary> {
    apply_obsidian_import_result(notes_vault, parse_obsidian_markdown_files(files))
}
