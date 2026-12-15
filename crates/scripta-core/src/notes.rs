//! massCode Notes-space Markdown storage.
//!
//! Notes live in the sibling `<vault>/notes` space with the same plain-file
//! philosophy as snippets: folders are real directories, note content is the
//! Markdown body, metadata is YAML frontmatter, and `.masscode` holds only
//! massCode's index, inbox and trash.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use walkdir::WalkDir;

use crate::error::{CoreError, Result};
use crate::markdown::parse_folder_metadata;
use crate::model::{ContentSortField, ContentSortOrder, Folder, FolderPatch, Id, Tag};

const NOTES_SPACE: &str = "notes";
const META_DIR: &str = ".masscode";
const INBOX_DIR: &str = "inbox";
const TRASH_DIR: &str = "trash";
const STATE_FILE: &str = "state.json";
const FOLDER_META_FILE: &str = ".meta.yaml";
const STATE_VERSION: u64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: Id,
    pub name: String,
    pub description: Option<String>,
    pub folder_id: Option<Id>,
    pub tags: Vec<Id>,
    pub is_favorites: u8,
    pub is_deleted: u8,
    pub created_at: u64,
    pub updated_at: u64,
    pub path: PathBuf,
    pub content: String,
    pub properties: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotePatch {
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub folder_id: Option<Option<Id>>,
    pub tags: Option<Vec<Id>>,
    pub is_favorites: Option<u8>,
    pub is_deleted: Option<u8>,
    pub content: Option<String>,
    pub properties: Option<BTreeMap<String, Value>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteQuery {
    pub folder_id: Option<Id>,
    pub tag_id: Option<Id>,
    pub is_favorites: Option<u8>,
    pub is_deleted: Option<u8>,
    pub is_inbox: Option<bool>,
    pub search: Option<String>,
    pub search_name_only: bool,
    pub property_type: Option<String>,
    pub property_status: Option<String>,
    pub property_status_not: Option<String>,
    pub property_due: Option<String>,
    pub hide_completed_tasks: Option<u8>,
    pub sort: Option<ContentSortField>,
    pub order: Option<ContentSortOrder>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NoteFrontmatter {
    created_at: Option<u64>,
    description: Option<String>,
    folder_id: Option<Id>,
    id: Option<Id>,
    is_deleted: Option<u8>,
    is_favorites: Option<u8>,
    name: Option<String>,
    tags: Vec<Id>,
    updated_at: Option<u64>,
    #[serde(flatten)]
    properties: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NotesCounters {
    folder_id: Id,
    note_id: Id,
    tag_id: Id,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NoteIndexItem {
    file_path: String,
    id: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct NotesStateFile {
    counters: NotesCounters,
    folder_ui: HashMap<String, HashMap<String, u8>>,
    folder_id_by_path: HashMap<String, Id>,
    folders: Vec<Folder>,
    notes: Vec<NoteIndexItem>,
    tags: Vec<Tag>,
    version: u64,
}

impl Default for NotesStateFile {
    fn default() -> Self {
        Self {
            counters: NotesCounters::default(),
            folder_ui: HashMap::new(),
            folder_id_by_path: HashMap::new(),
            folders: Vec::new(),
            notes: Vec::new(),
            tags: Vec::new(),
            version: STATE_VERSION,
        }
    }
}

/// A massCode Notes-space vault. This deliberately mirrors the deep storage
/// interface of [`crate::Vault`] instead of exposing files to the UI.
#[derive(Debug)]
pub struct NotesVault {
    root: PathBuf,
    notes_root: PathBuf,
    counters: NotesCounters,
    folders: Vec<Folder>,
    notes: Vec<Note>,
    tags: Vec<Tag>,
    search_index: crate::search_index::SearchIndex,
}

fn note_search_haystack(note: &Note) -> String {
    format!(
        "{} {} {}",
        note.name,
        note.content,
        note.description.as_deref().unwrap_or_default()
    )
    .to_lowercase()
}

fn note_property_string<'a>(note: &'a Note, key: &str) -> Option<&'a str> {
    note.properties.get(key).and_then(Value::as_str)
}

fn note_property_date(note: &Note, key: &str) -> Option<chrono::NaiveDate> {
    let value = note.properties.get(key)?;
    if let Some(text) = value.as_str() {
        let text = text.trim();
        if let Ok(date) = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d") {
            return Some(date);
        }
        if let Ok(date) = chrono::DateTime::parse_from_rfc3339(text) {
            return Some(date.date_naive());
        }
        for format in [
            "%Y-%m-%dT%H:%M:%S%.f",
            "%Y-%m-%dT%H:%M:%S",
            "%Y-%m-%d %H:%M:%S%.f",
            "%Y-%m-%d %H:%M:%S",
            "%B %-d, %Y",
            "%b %-d, %Y",
        ] {
            if let Ok(date) = chrono::NaiveDateTime::parse_from_str(text, format) {
                return Some(date.date());
            }
            if let Ok(date) = chrono::NaiveDate::parse_from_str(text, format) {
                return Some(date);
            }
        }
        return None;
    }
    value
        .as_i64()
        .and_then(|timestamp| chrono::DateTime::from_timestamp_millis(timestamp))
        .map(|date| date.date_naive())
}

/// Immutable copy-on-read snapshot of the notes vault's readable state.
pub struct NotesSnapshot {
    pub folders: Vec<Folder>,
    pub notes: Vec<Note>,
    pub tags: Vec<Tag>,
}

impl NotesSnapshot {
    #[must_use]
    pub fn note(&self, id: Id) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    #[must_use]
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    #[must_use]
    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    #[must_use]
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    #[must_use]
    pub fn folder(&self, id: Id) -> Option<&Folder> {
        self.folders.iter().find(|folder| folder.id == id)
    }
}

impl NotesVault {
    /// Open or initialize `<root>/notes`.
    ///
    /// # Errors
    /// Returns an error when directories cannot be created or scanned.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        let notes_root = root.join(NOTES_SPACE);
        let meta = notes_root.join(META_DIR);
        fs::create_dir_all(meta.join(INBOX_DIR))
            .map_err(|error| CoreError::io(meta.join(INBOX_DIR), error))?;
        fs::create_dir_all(meta.join(TRASH_DIR))
            .map_err(|error| CoreError::io(meta.join(TRASH_DIR), error))?;
        let mut vault = Self {
            root,
            notes_root,
            counters: NotesCounters::default(),
            folders: Vec::new(),
            notes: Vec::new(),
            tags: Vec::new(),
            search_index: crate::search_index::SearchIndex::default(),
        };
        vault.reload()?;
        Ok(vault)
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn notes_root(&self) -> &Path {
        &self.notes_root
    }

    #[must_use]
    pub fn folders(&self) -> &[Folder] {
        &self.folders
    }

    #[must_use]
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    #[must_use]
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// Deep-clone the readable state for copy-on-read snapshot publication.
    #[must_use]
    pub fn snapshot(&self) -> NotesSnapshot {
        NotesSnapshot {
            folders: self.folders.clone(),
            notes: self.notes.clone(),
            tags: self.tags.clone(),
        }
    }

    #[must_use]
    pub fn note(&self, id: Id) -> Option<&Note> {
        self.notes.iter().find(|note| note.id == id)
    }

    #[must_use]
    pub fn note_absolute_path(&self, id: Id) -> Option<PathBuf> {
        self.note(id).map(|note| self.notes_root.join(&note.path))
    }

    /// Rescan the notes space, preserving stable ids through frontmatter and
    /// the massCode state index.
    ///
    /// # Errors
    /// Returns an error when malformed metadata or filesystem failures are found.
    pub fn reload(&mut self) -> Result<()> {
        let state = self.read_state().unwrap_or_default();
        self.counters = state.counters;
        self.tags = state.tags.clone();
        self.folders = self.scan_folders(&state)?;
        self.notes = self.scan_notes(&state)?;
        // external edits do not reliably bump frontmatter timestamps, so a
        // disk rescan restarts the index; it rebuilds lazily on next search
        self.search_index = crate::search_index::SearchIndex::default();
        self.counters.folder_id = self.counters.folder_id.max(
            self.folders
                .iter()
                .map(|folder| folder.id)
                .max()
                .unwrap_or(0),
        );
        self.counters.note_id = self
            .counters
            .note_id
            .max(self.notes.iter().map(|note| note.id).max().unwrap_or(0));
        self.counters.tag_id = self
            .counters
            .tag_id
            .max(self.tags.iter().map(|tag| tag.id).max().unwrap_or(0));
        self.persist()
    }

    /// Create a note folder in massCode's real-directory hierarchy.
    ///
    /// # Errors
    /// Returns an error for invalid/conflicting names or filesystem failures.
    pub fn create_folder(&mut self, name: &str, parent_id: Option<Id>) -> Result<Id> {
        let name = validate_entry_name(name, "folder")?;
        assert_unique_folder_name(&self.folders, parent_id, &name, None)?;
        let parent_path = parent_id
            .and_then(|id| self.folders.iter().find(|folder| folder.id == id))
            .map_or_else(PathBuf::new, |folder| folder.path.clone());
        if parent_id.is_some() && parent_path.as_os_str().is_empty() {
            return Err(CoreError::FolderNotFound(parent_id.expect("checked")));
        }
        let path = parent_path.join(&name);
        let id = self.next_folder_id();
        let now = now_ms();
        let order_index = self
            .folders
            .iter()
            .filter(|folder| folder.parent_id == parent_id)
            .map(|folder| folder.order_index)
            .max()
            .map_or(0, |order| order + 1);
        let folder = Folder {
            id,
            name,
            created_at: now,
            updated_at: now,
            icon: None,
            parent_id,
            is_open: 1,
            default_language: "markdown".into(),
            order_index,
            path,
        };
        let absolute = self.notes_root.join(&folder.path);
        fs::create_dir_all(&absolute).map_err(|error| CoreError::io(&absolute, error))?;
        write_atomic(
            absolute.join(FOLDER_META_FILE),
            serialize_notes_folder_metadata(&folder)?,
        )?;
        self.folders.push(folder);
        self.persist()?;
        Ok(id)
    }

    /// Update folder metadata and rename/move its real directory when needed.
    /// Descendant folder and note paths are rewritten with the directory move.
    ///
    /// # Errors
    /// Returns an error for invalid/conflicting names, missing folders, or filesystem failures.
    pub fn update_folder(&mut self, id: Id, patch: FolderPatch) -> Result<()> {
        if patch == FolderPatch::default() {
            return Err(CoreError::InvalidInput("need at least one field to update"));
        }
        let index = self
            .folders
            .iter()
            .position(|folder| folder.id == id)
            .ok_or(CoreError::FolderNotFound(id))?;
        let current = self.folders[index].clone();
        let target_parent = patch.parent_id.unwrap_or(current.parent_id);
        if patch.parent_id.is_some() {
            if target_parent == Some(id)
                || target_parent.is_some_and(|parent| folder_is_descendant(&self.folders, id, parent))
            {
                return Err(CoreError::InvalidInput(
                    "folder cannot be moved into itself or a descendant",
                ));
            }
            if let Some(parent) = target_parent
                && !self.folders.iter().any(|folder| folder.id == parent)
            {
                return Err(CoreError::FolderNotFound(parent));
            }
        }

        let requested_name = validate_entry_name(patch.name.as_deref().unwrap_or(&current.name), "folder")?;
        let parent_changed = target_parent != current.parent_id;
        let next_name = if parent_changed {
            unique_folder_name(&self.folders, target_parent, &requested_name, Some(id))?
        } else {
            assert_unique_folder_name(&self.folders, target_parent, &requested_name, Some(id))?;
            requested_name
        };

        let moving = parent_changed || next_name != current.name;
        let parent_path = target_parent
            .and_then(|parent_id| self.folders.iter().find(|folder| folder.id == parent_id))
            .map_or_else(PathBuf::new, |folder| folder.path.clone());
        let new_path = if moving { parent_path.join(&next_name) } else { current.path.clone() };

        if moving {
            let old_absolute = self.notes_root.join(&current.path);
            let new_absolute = self.notes_root.join(&new_path);
            if new_absolute.exists() && old_absolute != new_absolute {
                return Err(CoreError::NameConflict("folder directory already exists".into()));
            }
            if let Some(parent) = new_absolute.parent()
                && !parent.exists()
            {
                fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
            }
            fs::rename(&old_absolute, &new_absolute)
                .map_err(|error| CoreError::io(&old_absolute, error))?;

            let old_path = current.path.clone();
            let descendant_ids = self
                .folders
                .iter()
                .filter(|folder| folder.id == id || folder_is_descendant(&self.folders, id, folder.id))
                .map(|folder| folder.id)
                .collect::<Vec<_>>();
            for folder in &mut self.folders {
                if descendant_ids.contains(&folder.id) {
                    folder.path = replace_path_prefix(&folder.path, &old_path, &new_path);
                }
            }
            for note in &mut self.notes {
                note.path = replace_path_prefix(&note.path, &old_path, &new_path);
            }
        }

        let index = self
            .folders
            .iter()
            .position(|folder| folder.id == id)
            .expect("folder index after path update");
        {
            let folder = &mut self.folders[index];
            folder.name = next_name;
            folder.path = new_path;
            folder.parent_id = target_parent;
            if let Some(icon) = patch.icon {
                folder.icon = icon;
            }
            if let Some(is_open) = patch.is_open {
                folder.is_open = is_open;
            }
            if let Some(order_index) = patch.order_index {
                folder.order_index = order_index;
            }
            folder.updated_at = now_ms();
        }

        let folders = self.folders.clone();
        for folder in folders {
            write_atomic(
                self.notes_root.join(&folder.path).join(FOLDER_META_FILE),
                serialize_notes_folder_metadata(&folder)?,
            )?;
        }
        self.persist()
    }

    /// Delete a folder subtree after moving its notes to massCode trash.
    ///
    /// # Errors
    /// Returns an error when the folder is missing or filesystem operations fail.
    pub fn delete_folder(&mut self, id: Id) -> Result<()> {
        if !self.folders.iter().any(|folder| folder.id == id) {
            return Err(CoreError::FolderNotFound(id));
        }
        let mut removed_ids = vec![id];
        let mut cursor = 0;
        while cursor < removed_ids.len() {
            let parent = removed_ids[cursor];
            for folder in self.folders.clone() {
                if folder.parent_id == Some(parent) && !removed_ids.contains(&folder.id) {
                    removed_ids.push(folder.id);
                }
            }
            cursor += 1;
        }

        let note_ids = self
            .notes
            .iter()
            .filter(|note| note.folder_id.is_some_and(|folder_id| removed_ids.contains(&folder_id)))
            .map(|note| note.id)
            .collect::<Vec<_>>();
        for note_id in note_ids {
            if self.note(note_id).is_some_and(|note| note.is_deleted == 0) {
                self.trash_note(note_id)?;
            }
            let index = self
                .notes
                .iter()
                .position(|note| note.id == note_id)
                .expect("note index");
            self.notes[index].folder_id = None;
            let note = self.notes[index].clone();
            self.write_note_file(&note)?;
        }

        let root_path = self
            .folders
            .iter()
            .find(|folder| folder.id == id)
            .expect("folder exists")
            .path
            .clone();
        self.folders.retain(|folder| !removed_ids.contains(&folder.id));
        let absolute = self.notes_root.join(root_path);
        if absolute.exists() {
            crate::writetrack::record_delete(&absolute);
            fs::remove_dir_all(&absolute).map_err(|error| CoreError::io(&absolute, error))?;
        }
        self.persist()
    }

    /// Create an empty Markdown note.
    ///
    /// # Errors
    /// Returns an error for invalid/conflicting names or filesystem failures.
    pub fn create_note(
        &mut self,
        name: &str,
        folder_id: Option<Id>,
        tag_id: Option<Id>,
    ) -> Result<Id> {
        let name = validate_entry_name(name, "note")?;
        assert_unique_note_name(&self.notes, folder_id, &name, None)?;
        if let Some(folder_id) = folder_id
            && !self.folders.iter().any(|folder| folder.id == folder_id)
        {
            return Err(CoreError::FolderNotFound(folder_id));
        }
        let id = self.next_note_id();
        let now = now_ms();
        let path = self.note_directory(folder_id).join(note_file_name(&name));
        let note = Note {
            id,
            name,
            description: None,
            folder_id,
            tags: tag_id.into_iter().collect(),
            is_favorites: 0,
            is_deleted: 0,
            created_at: now,
            updated_at: now,
            path,
            content: String::new(),
            properties: BTreeMap::new(),
        };
        self.write_note_file(&note)?;
        self.notes.push(note);
        self.persist()?;
        Ok(id)
    }

    /// Move every completed, non-deleted task into the trash inbox.
    ///
    /// This mirrors massCode's task cleanup semantics: completed tasks are
    /// detached from their folder and moved into massCode's physical trash storage.
    ///
    /// # Errors
    /// Returns the first note persistence error encountered.
    pub fn cleanup_completed_tasks(&mut self) -> Result<usize> {
        let ids = self
            .notes
            .iter()
            .filter(|note| {
                note.is_deleted == 0
                    && note_property_string(note, "type") == Some("task")
                    && note_property_string(note, "status") == Some("done")
            })
            .map(|note| note.id)
            .collect::<Vec<_>>();
        for id in &ids {
            self.trash_note(*id)?;
        }
        Ok(ids.len())
    }

    /// Create a notes-space tag.
    ///
    /// # Errors
    /// Returns an error for invalid or duplicate names.
    pub fn create_tag(&mut self, name: &str) -> Result<Id> {
        let name = validate_entry_name(name, "tag")?;
        if self
            .tags
            .iter()
            .any(|tag| tag.name.to_lowercase() == name.to_lowercase())
        {
            return Err(CoreError::NameConflict(format!(
                "tag named {name} already exists"
            )));
        }
        let id = {
            self.counters.tag_id += 1;
            self.counters.tag_id
        };
        let now = now_ms();
        self.tags.push(Tag {
            id,
            name,
            created_at: now,
            updated_at: now,
        });
        self.persist()?;
        Ok(id)
    }

    /// Rename a notes-space tag.
    ///
    /// # Errors
    /// Returns an error when the tag is missing or the new name is invalid or duplicated.
    pub fn update_tag(&mut self, id: Id, name: &str) -> Result<()> {
        let name = validate_entry_name(name, "tag")?;
        if self
            .tags
            .iter()
            .any(|tag| tag.id != id && tag.name.to_lowercase() == name.to_lowercase())
        {
            return Err(CoreError::NameConflict(format!(
                "tag named {name} already exists"
            )));
        }
        let tag = self
            .tags
            .iter_mut()
            .find(|tag| tag.id == id)
            .ok_or(CoreError::TagNotFound(id))?;
        tag.name = name;
        tag.updated_at = now_ms();
        self.persist()
    }

    /// Delete a notes-space tag and remove it from every note.
    ///
    /// # Errors
    /// Returns an error when the tag is missing or note/state persistence fails.
    pub fn delete_tag(&mut self, id: Id) -> Result<()> {
        let index = self
            .tags
            .iter()
            .position(|tag| tag.id == id)
            .ok_or(CoreError::TagNotFound(id))?;
        self.tags.remove(index);
        let affected = self
            .notes
            .iter()
            .filter(|note| note.tags.contains(&id))
            .map(|note| note.id)
            .collect::<Vec<_>>();
        for note in &mut self.notes {
            note.tags.retain(|tag| *tag != id);
        }
        for note_id in affected {
            let note = self
                .notes
                .iter()
                .find(|note| note.id == note_id)
                .expect("affected note exists")
                .clone();
            self.write_note_file(&note)?;
        }
        self.persist()
    }

    /// Update note metadata or Markdown body, moving the real file when the
    /// note moves to another folder or is renamed.
    ///
    /// # Errors
    /// Returns an error for invalid/conflicting names, missing records, or filesystem failures.
    pub fn update_note(&mut self, id: Id, patch: NotePatch) -> Result<()> {
        if patch == NotePatch::default() {
            return Err(CoreError::InvalidInput("need at least one field to update"));
        }
        let index = self
            .notes
            .iter()
            .position(|note| note.id == id)
            .ok_or(CoreError::NoteNotFound(id))?;
        let current = self.notes[index].clone();
        let next_name =
            validate_entry_name(patch.name.as_deref().unwrap_or(&current.name), "note")?;
        let next_folder = patch.folder_id.unwrap_or(current.folder_id);
        if let Some(folder_id) = next_folder
            && !self.folders.iter().any(|folder| folder.id == folder_id)
        {
            return Err(CoreError::FolderNotFound(folder_id));
        }
        assert_unique_note_name(&self.notes, next_folder, &next_name, Some(id))?;
        let mut next = current.clone();
        next.name = next_name;
        next.folder_id = next_folder;
        if let Some(description) = patch.description {
            next.description = description;
        }
        if let Some(tags) = patch.tags {
            next.tags = tags;
        }
        if let Some(is_favorites) = patch.is_favorites {
            next.is_favorites = is_favorites;
        }
        if let Some(is_deleted) = patch.is_deleted {
            next.is_deleted = is_deleted;
        }
        if let Some(content) = patch.content {
            next.content = content;
        }
        if let Some(properties) = patch.properties {
            next.properties = properties;
        }
        next.updated_at = now_ms();

        if (next.name != current.name || next.folder_id != current.folder_id)
            && next.is_deleted == 0
        {
            let new_path = self
                .note_directory(next.folder_id)
                .join(note_file_name(&next.name));
            let old_absolute = self.notes_root.join(&current.path);
            let new_absolute = self.notes_root.join(&new_path);
            if let Some(parent) = new_absolute.parent() {
                fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
            }
            if new_absolute != old_absolute {
                if new_absolute.exists() {
                    return Err(CoreError::NameConflict(
                        "note file already exists in target folder".into(),
                    ));
                }
                fs::rename(&old_absolute, &new_absolute)
                    .map_err(|error| CoreError::io(&old_absolute, error))?;
            }
            next.path = new_path;
        }

        self.notes[index] = next.clone();
        self.write_note_file(&next)?;
        self.persist()
    }

    /// Move a note into `.masscode/trash` and clear its folder ownership,
    /// matching massCode's non-restored-folder semantics.
    ///
    /// # Errors
    /// Returns an error when the note is missing or the file cannot move.
    pub fn trash_note(&mut self, id: Id) -> Result<()> {
        self.move_note_to_storage_state(id, true)
    }

    /// Restore a note from trash into its current logical location (normally inbox).
    ///
    /// # Errors
    /// Returns an error when the note is missing or the file cannot move.
    pub fn restore_note(&mut self, id: Id) -> Result<()> {
        self.move_note_to_storage_state(id, false)
    }

    /// Permanently delete every note currently in trash.
    ///
    /// # Errors
    /// Returns the first filesystem removal error encountered.
    pub fn empty_trash(&mut self) -> Result<usize> {
        let ids = self
            .notes
            .iter()
            .filter(|note| note.is_deleted == 1)
            .map(|note| note.id)
            .collect::<Vec<_>>();
        for id in &ids {
            self.delete_note_permanently(*id)?;
        }
        Ok(ids.len())
    }

    /// Permanently delete a note Markdown file.
    ///
    /// # Errors
    /// Returns an error when the note is missing or filesystem removal fails.
    pub fn delete_note_permanently(&mut self, id: Id) -> Result<()> {
        let index = self
            .notes
            .iter()
            .position(|note| note.id == id)
            .ok_or(CoreError::NoteNotFound(id))?;
        let note = self.notes.remove(index);
        let path = self.notes_root.join(&note.path);
        if path.exists() {
            crate::writetrack::record_delete(&path);
            fs::remove_file(&path).map_err(|error| CoreError::io(&path, error))?;
        }
        self.persist()
    }

    #[must_use]
    /// Build the trigram search index now instead of inside the first
    /// search. Meant for background warmup at startup.
    pub fn warm_search_index(&mut self) {
        let notes = &self.notes;
        self.search_index.sync(
            notes.iter().map(|note| (note.id, note.updated_at)),
            |id| {
                notes
                    .iter()
                    .find(|note| note.id == id)
                    .map(note_search_haystack)
                    .unwrap_or_default()
            },
        );
    }

    pub fn search(&mut self, query: &NoteQuery) -> Vec<Note> {
        let needle = query.search.as_deref().map(str::to_lowercase);
        // trigram prefilter (massCode engine port): candidates are a superset
        // of true matches; the per-field verification below is unchanged and
        // still decides. The indexed haystack uses the same plain lowercasing
        // as verification so both sides of the prefilter stay consistent.
        let narrowed = if query.search_name_only {
            None
        } else {
            needle.as_ref().and_then(|needle| {
                let notes = &self.notes;
                self.search_index.sync(
                    notes.iter().map(|note| (note.id, note.updated_at)),
                    |id| {
                        notes
                            .iter()
                            .find(|note| note.id == id)
                            .map(note_search_haystack)
                            .unwrap_or_default()
                    },
                );
                self.search_index.candidates(std::slice::from_ref(needle))
            })
        };
        let mut result = self
            .notes
            .iter()
            .filter(|note| {
                if let Some(candidates) = &narrowed
                    && !candidates.contains(&note.id)
                {
                    return false;
                }
                query.folder_id.is_none_or(|id| note.folder_id == Some(id))
                    && query.tag_id.is_none_or(|id| note.tags.contains(&id))
                    && query
                        .is_favorites
                        .is_none_or(|flag| note.is_favorites == flag)
                    && note.is_deleted == query.is_deleted.unwrap_or(0)
                    && query
                        .is_inbox
                        .is_none_or(|inbox| note.folder_id.is_none() == inbox)
                    && query.property_type.as_deref().is_none_or(|expected| {
                        note_property_string(note, "type") == Some(expected)
                    })
                    && query.property_status.as_deref().is_none_or(|expected| {
                        note_property_string(note, "status") == Some(expected)
                    })
                    && query.property_status_not.as_deref().is_none_or(|excluded| {
                        note_property_string(note, "status") != Some(excluded)
                    })
                    && !query.hide_completed_tasks.is_some_and(|flag| {
                        flag != 0
                            && note_property_string(note, "type") == Some("task")
                            && note_property_string(note, "status") == Some("done")
                    })
                    && query.property_due.as_deref().is_none_or(|mode| {
                        let Some(due) = note_property_date(note, "due") else {
                            return false;
                        };
                        let today = chrono::Local::now().date_naive();
                        match mode {
                            "today" => due == today,
                            "upcoming" => due > today,
                            _ => true,
                        }
                    })
                    && needle.as_ref().is_none_or(|needle| {
                        note.name.to_lowercase().contains(needle)
                            || (!query.search_name_only
                                && (note.content.to_lowercase().contains(needle)
                                    || note
                                        .description
                                        .as_deref()
                                        .unwrap_or_default()
                                        .to_lowercase()
                                        .contains(needle)))
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        let sort = query.sort.unwrap_or(ContentSortField::CreatedAt);
        let order = query.order.unwrap_or(ContentSortOrder::Desc);
        result.sort_by(|left, right| {
            let ordering = match sort {
                ContentSortField::CreatedAt => left.created_at.cmp(&right.created_at),
                ContentSortField::UpdatedAt => left.updated_at.cmp(&right.updated_at),
                ContentSortField::Name => left.name.to_lowercase().cmp(&right.name.to_lowercase()),
            };
            let ordering = match order {
                ContentSortOrder::Asc => ordering,
                ContentSortOrder::Desc => ordering.reverse(),
            };
            ordering.then(left.name.cmp(&right.name))
        });
        result
    }

    fn scan_folders(&self, state: &NotesStateFile) -> Result<Vec<Folder>> {
        let mut folders = Vec::new();
        let mut ids_by_path = HashMap::<PathBuf, Id>::new();
        let now = now_ms();
        let walker = WalkDir::new(&self.notes_root)
            .min_depth(1)
            .sort_by_file_name()
            .into_iter()
            // upstream notes sync: every dot-prefixed directory is technical
            .filter_entry(|entry| !entry.file_name().to_string_lossy().starts_with('.'));
        for entry in walker {
            let entry = entry.map_err(|error| {
                CoreError::Parse(format!("could not scan notes folders: {error}"))
            })?;
            if !entry.file_type().is_dir() {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&self.notes_root)
                .map_err(|error| CoreError::Parse(format!("bad notes folder path: {error}")))?
                .to_path_buf();
            let meta_path = entry.path().join(FOLDER_META_FILE);
            let metadata = if meta_path.exists() {
                parse_folder_metadata(
                    &fs::read_to_string(&meta_path)
                        .map_err(|error| CoreError::io(&meta_path, error))?,
                )?
            } else {
                Default::default()
            };
            let parent_path = relative
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .map(Path::to_path_buf);
            let parent_id = parent_path
                .as_ref()
                .and_then(|path| ids_by_path.get(path))
                .copied();
            let state_id = state
                .folder_id_by_path
                .get(&relative.to_string_lossy().replace('\\', "/"))
                .copied();
            let id = metadata
                .id
                .filter(|id| *id > 0)
                .or(state_id)
                .unwrap_or_else(|| self.next_scanned_folder_id(&folders));
            ids_by_path.insert(relative.clone(), id);
            folders.push(Folder {
                id,
                name: metadata
                    .name
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| entry.file_name().to_string_lossy().into_owned()),
                created_at: metadata.created_at.unwrap_or(now),
                updated_at: metadata.updated_at.unwrap_or(now),
                icon: metadata.icon,
                parent_id,
                is_open: state
                    .folder_ui
                    .get(&relative.to_string_lossy().replace('\\', "/"))
                    .and_then(|ui| ui.get("isOpen"))
                    .copied()
                    .unwrap_or(1),
                default_language: "markdown".into(),
                order_index: metadata.order_index.unwrap_or(folders.len() as u64),
                path: relative,
            });
        }
        Ok(folders)
    }

    fn scan_notes(&self, state: &NotesStateFile) -> Result<Vec<Note>> {
        let state_ids = state
            .notes
            .iter()
            .map(|item| (item.file_path.clone(), item.id))
            .collect::<HashMap<_, _>>();
        let folder_ids = self
            .folders
            .iter()
            .map(|folder| (folder.path.clone(), folder.id))
            .collect::<HashMap<_, _>>();
        let mut notes = Vec::new();
        // upstream listMarkdownFiles: hidden directories are skipped entirely —
        // only .masscode/inbox and .masscode/trash inside the meta dir are
        // entered, which is_note_markdown_path enforces downstream
        for entry in WalkDir::new(&self.notes_root)
            .min_depth(1)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() == 0
                    || !entry.file_name().to_string_lossy().starts_with('.')
                    || (entry.file_type().is_dir()
                        && entry.depth() == 1
                        && entry.file_name() == META_DIR)
            })
        {
            let entry = entry
                .map_err(|error| CoreError::Parse(format!("could not scan notes: {error}")))?;
            if !entry.file_type().is_file()
                || entry.path().extension().is_none_or(|ext| ext != "md")
            {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&self.notes_root)
                .map_err(|error| CoreError::Parse(format!("bad note path: {error}")))?
                .to_path_buf();
            if !is_note_markdown_path(&relative) {
                continue;
            }
            let key = relative.to_string_lossy().replace('\\', "/");
            let fallback_id = state_ids
                .get(&key)
                .copied()
                .unwrap_or_else(|| self.next_scanned_note_id(&notes));
            let source = fs::read_to_string(entry.path())
                .map_err(|error| CoreError::io(entry.path(), error))?;
            if let Ok(note) = parse_note_markdown(&source, &relative, fallback_id, &folder_ids) {
                notes.push(note);
            }
        }
        Ok(notes)
    }

    fn read_state(&self) -> Result<NotesStateFile> {
        let path = self.state_path();
        if !path.exists() {
            return Ok(NotesStateFile::default());
        }
        serde_json::from_str(
            &fs::read_to_string(&path).map_err(|error| CoreError::io(&path, error))?,
        )
        .map_err(|error| CoreError::Parse(format!("invalid notes state: {error}")))
    }

    fn persist(&self) -> Result<()> {
        let state = NotesStateFile {
            counters: self.counters,
            folder_ui: self
                .folders
                .iter()
                .map(|folder| {
                    (
                        folder.path.to_string_lossy().replace('\\', "/"),
                        HashMap::from([("isOpen".to_string(), folder.is_open)]),
                    )
                })
                .collect(),
            folder_id_by_path: self
                .folders
                .iter()
                .map(|folder| (folder.path.to_string_lossy().replace('\\', "/"), folder.id))
                .collect(),
            folders: self.folders.clone(),
            notes: self
                .notes
                .iter()
                .map(|note| NoteIndexItem {
                    file_path: note.path.to_string_lossy().replace('\\', "/"),
                    id: note.id,
                })
                .collect(),
            tags: self.tags.clone(),
            version: STATE_VERSION,
        };
        let json = serde_json::to_string_pretty(&state).map_err(|error| {
            CoreError::Serialize(format!("could not serialize notes state: {error}"))
        })?;
        write_atomic(self.state_path(), format!("{json}\n"))
    }

    fn write_note_file(&self, note: &Note) -> Result<()> {
        let path = self.notes_root.join(&note.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        write_atomic(path, serialize_note_markdown(note))
    }

    fn move_note_to_storage_state(&mut self, id: Id, trash: bool) -> Result<()> {
        let index = self
            .notes
            .iter()
            .position(|note| note.id == id)
            .ok_or(CoreError::NoteNotFound(id))?;
        let mut note = self.notes[index].clone();
        let file_name = note
            .path
            .file_name()
            .ok_or(CoreError::InvalidInput("note path has no file name"))?
            .to_os_string();
        let directory = if trash {
            PathBuf::from(META_DIR).join(TRASH_DIR)
        } else {
            self.note_directory(note.folder_id)
        };
        let target = unique_destination(&self.notes_root, &directory.join(file_name));
        let source_absolute = self.notes_root.join(&note.path);
        let target_absolute = self.notes_root.join(&target);
        if let Some(parent) = target_absolute.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        if source_absolute != target_absolute {
            fs::rename(&source_absolute, &target_absolute)
                .map_err(|error| CoreError::io(&source_absolute, error))?;
        }
        note.path = target;
        note.is_deleted = u8::from(trash);
        if trash {
            note.folder_id = None;
        }
        note.updated_at = now_ms();
        self.write_note_file(&note)?;
        self.notes[index] = note;
        self.persist()
    }

    fn note_directory(&self, folder_id: Option<Id>) -> PathBuf {
        folder_id
            .and_then(|id| self.folders.iter().find(|folder| folder.id == id))
            .map_or_else(
                || PathBuf::from(META_DIR).join(INBOX_DIR),
                |folder| folder.path.clone(),
            )
    }

    fn state_path(&self) -> PathBuf {
        self.notes_root.join(META_DIR).join(STATE_FILE)
    }

    fn next_folder_id(&mut self) -> Id {
        self.counters.folder_id += 1;
        self.counters.folder_id
    }

    fn next_note_id(&mut self) -> Id {
        self.counters.note_id += 1;
        self.counters.note_id
    }

    fn next_scanned_folder_id(&self, scanned: &[Folder]) -> Id {
        self.counters
            .folder_id
            .max(scanned.iter().map(|folder| folder.id).max().unwrap_or(0))
            + 1
    }

    fn next_scanned_note_id(&self, scanned: &[Note]) -> Id {
        self.counters
            .note_id
            .max(scanned.iter().map(|note| note.id).max().unwrap_or(0))
            + 1
    }
}

/// Parse one massCode Markdown note.
///
/// # Errors
/// Returns an error when frontmatter is invalid.
pub fn parse_note_markdown(
    source: &str,
    path: &Path,
    fallback_id: Id,
    folder_ids: &HashMap<PathBuf, Id>,
) -> Result<Note> {
    let (frontmatter, body) = split_note_frontmatter(source)?;
    let file_name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled note".into());
    let inferred_folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty() && !parent.starts_with(META_DIR))
        .and_then(|parent| folder_ids.get(parent).copied());
    let in_trash = path.starts_with(PathBuf::from(META_DIR).join(TRASH_DIR));
    let now = now_ms();
    Ok(Note {
        id: frontmatter.id.filter(|id| *id > 0).unwrap_or(fallback_id),
        name: frontmatter
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or(file_name),
        description: frontmatter.description,
        folder_id: frontmatter.folder_id.or(inferred_folder),
        tags: frontmatter.tags.into_iter().filter(|id| *id > 0).collect(),
        is_favorites: frontmatter.is_favorites.unwrap_or(0),
        is_deleted: if in_trash {
            1
        } else {
            frontmatter.is_deleted.unwrap_or(0)
        },
        created_at: frontmatter.created_at.unwrap_or(now),
        updated_at: frontmatter.updated_at.unwrap_or(now),
        path: path.to_path_buf(),
        content: body,
        properties: frontmatter.properties,
    })
}

/// Serialize a note in massCode's Markdown format.
#[must_use]
pub fn serialize_note_markdown(note: &Note) -> String {
    let frontmatter = NoteFrontmatter {
        created_at: Some(note.created_at),
        description: note.description.clone(),
        folder_id: note.folder_id,
        id: Some(note.id),
        is_deleted: Some(note.is_deleted),
        is_favorites: Some(note.is_favorites),
        name: Some(note.name.clone()),
        tags: note.tags.clone(),
        updated_at: Some(note.updated_at),
        properties: note.properties.clone(),
    };
    let yaml = serde_yaml::to_string(&frontmatter)
        .unwrap_or_else(|_| "id: 0\n".into())
        .trim_end()
        .to_string();
    if note.content.is_empty() {
        format!("---\n{yaml}\n---\n")
    } else {
        format!("---\n{yaml}\n---\n{}", note.content)
    }
}

fn split_note_frontmatter(source: &str) -> Result<(NoteFrontmatter, String)> {
    if !source.starts_with("---\n") && !source.starts_with("---\r\n") {
        return Ok((NoteFrontmatter::default(), source.to_string()));
    }
    let normalized = source.replace("\r\n", "\n");
    let rest = &normalized[4..];
    let Some(end) = rest.find("\n---") else {
        return Err(CoreError::Parse("unterminated note frontmatter".into()));
    };
    let yaml = &rest[..end];
    let mut body_start = 4 + end + "\n---".len();
    if normalized[body_start..].starts_with('\n') {
        body_start += 1;
    }
    let frontmatter = serde_yaml::from_str::<NoteFrontmatter>(yaml)
        .map_err(|error| CoreError::Parse(format!("invalid note frontmatter: {error}")))?;
    Ok((frontmatter, normalized[body_start..].to_string()))
}

fn serialize_notes_folder_metadata(folder: &Folder) -> Result<String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct NotesFolderMetadata<'a> {
        id: Id,
        created_at: u64,
        icon: Option<&'a str>,
        name: &'a str,
        order_index: u64,
        updated_at: u64,
    }
    serde_yaml::to_string(&NotesFolderMetadata {
        id: folder.id,
        created_at: folder.created_at,
        icon: folder.icon.as_deref(),
        name: &folder.name,
        order_index: folder.order_index,
        updated_at: folder.updated_at,
    })
    .map(|yaml| format!("{}\n", yaml.trim_end()))
    .map_err(|error| {
        CoreError::Serialize(format!(
            "could not serialize notes folder metadata: {error}"
        ))
    })
}

fn is_note_markdown_path(path: &Path) -> bool {
    let mut components = path.components();
    if components
        .next()
        .is_some_and(|component| component.as_os_str() == META_DIR)
    {
        return matches!(components.next().map(|component| component.as_os_str()), Some(dir) if dir == INBOX_DIR || dir == TRASH_DIR)
            && components.next().is_some()
            && components.next().is_none();
    }
    true
}

fn note_file_name(name: &str) -> String {
    if name.to_lowercase().ends_with(".md") {
        name.to_string()
    } else {
        format!("{name}.md")
    }
}

fn folder_is_descendant(folders: &[Folder], folder_id: Id, possible_descendant: Id) -> bool {
    let mut parent = folders
        .iter()
        .find(|folder| folder.id == possible_descendant)
        .and_then(|folder| folder.parent_id);
    while let Some(parent_id) = parent {
        if parent_id == folder_id {
            return true;
        }
        parent = folders
            .iter()
            .find(|folder| folder.id == parent_id)
            .and_then(|folder| folder.parent_id);
    }
    false
}

fn unique_folder_name(
    folders: &[Folder],
    parent_id: Option<Id>,
    name: &str,
    exclude_id: Option<Id>,
) -> Result<String> {
    let sibling_names = folders
        .iter()
        .filter(|folder| folder.parent_id == parent_id && exclude_id.is_none_or(|exclude| folder.id != exclude))
        .map(|folder| folder.name.to_lowercase())
        .collect::<std::collections::HashSet<_>>();
    if !sibling_names.contains(&name.to_lowercase()) {
        return Ok(name.to_string());
    }
    for suffix in 1..=10_000 {
        let candidate = format!("{name} {suffix}");
        if !sibling_names.contains(&candidate.to_lowercase()) {
            return Ok(candidate);
        }
    }
    Err(CoreError::NameConflict(
        "cannot generate unique folder name on this level".into(),
    ))
}

fn replace_path_prefix(path: &Path, old_prefix: &Path, new_prefix: &Path) -> PathBuf {
    if path == old_prefix {
        return new_prefix.to_path_buf();
    }
    path.strip_prefix(old_prefix)
        .map_or_else(|_| path.to_path_buf(), |suffix| new_prefix.join(suffix))
}

fn assert_unique_folder_name(
    folders: &[Folder],
    parent: Option<Id>,
    name: &str,
    exclude: Option<Id>,
) -> Result<()> {
    if folders.iter().any(|folder| {
        folder.parent_id == parent
            && exclude.is_none_or(|id| folder.id != id)
            && folder.name.to_lowercase() == name.to_lowercase()
    }) {
        return Err(CoreError::NameConflict(format!(
            "folder named {name} already exists"
        )));
    }
    Ok(())
}

fn assert_unique_note_name(
    notes: &[Note],
    folder: Option<Id>,
    name: &str,
    exclude: Option<Id>,
) -> Result<()> {
    if notes.iter().any(|note| {
        note.folder_id == folder
            && note.is_deleted == 0
            && exclude.is_none_or(|id| note.id != id)
            && note.name.to_lowercase() == name.to_lowercase()
    }) {
        return Err(CoreError::NameConflict(format!(
            "note named {name} already exists"
        )));
    }
    Ok(())
}

fn validate_entry_name(name: &str, kind: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::InvalidName(format!("{kind} name is empty")));
    }
    if name.starts_with('.')
        || name.ends_with('.')
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
    {
        return Err(CoreError::InvalidName(format!(
            "{kind} name contains forbidden characters"
        )));
    }
    Ok(name.to_string())
}

fn unique_destination(root: &Path, desired: &Path) -> PathBuf {
    if !root.join(desired).exists() {
        return desired.to_path_buf();
    }
    let stem = desired.file_stem().unwrap_or_default().to_string_lossy();
    let extension = desired
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    let parent = desired.parent().unwrap_or_else(|| Path::new(""));
    for index in 1..10_000 {
        let candidate = parent.join(format!("{stem} {index}{extension}"));
        if !root.join(&candidate).exists() {
            return candidate;
        }
    }
    desired.to_path_buf()
}

fn write_atomic(path: impl AsRef<Path>, contents: String) -> Result<()> {
    crate::writetrack::write_atomic(path, contents)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
