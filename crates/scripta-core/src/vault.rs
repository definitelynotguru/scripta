use crate::writetrack::write_atomic;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;
use walkdir::WalkDir;

use crate::cloud::{CloudDownloadQueue, CloudProbe};
use crate::search_index::SearchIndex;
use crate::error::{CoreError, Result};
use crate::markdown::{
    FolderMetadataFile, parse_folder_metadata, parse_snippet_markdown, serialize_folder_metadata,
    serialize_snippet_markdown,
};
use crate::model::{
    ContentSortField, ContentSortOrder, Folder, FolderPatch, Fragment, FragmentPatch, Id,
    NewFragment, Snippet, SnippetPatch, SnippetQuery, Tag,
};

const CODE_SPACE: &str = "code";
const META_DIR: &str = ".masscode";
const INBOX_DIR: &str = "inbox";
const TRASH_DIR: &str = "trash";
const STATE_FILE: &str = "state.json";
const FOLDER_META_FILE: &str = ".meta.yaml";
const STATE_VERSION: u64 = 3;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[allow(clippy::struct_field_names)]
struct Counters {
    content_id: Id,
    folder_id: Id,
    snippet_id: Id,
    tag_id: Id,
}

/// massCode writes `mtimeMs` through JavaScript's `Date`/`fs.stat` numbers, which
/// serialize with a fractional part (1797278608535.0063) — a strict u64 reader
/// rejects real upstream-written state files outright, so accept both shapes.
fn lenient_u64<'de, D>(deserializer: D) -> std::result::Result<u64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Number {
        Int(u64),
        Float(f64),
    }
    Ok(match Number::deserialize(deserializer)? {
        Number::Int(value) => value,
        Number::Float(value) => value as u64,
    })
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SnippetIndexMetadata {
    contents: Vec<Fragment>,
    created_at: u64,
    description: Option<String>,
    is_deleted: u8,
    is_favorites: u8,
    #[serde(deserialize_with = "lenient_u64")]
    mtime_ms: u64,
    name: String,
    size: u64,
    tags: Vec<Id>,
    updated_at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SnippetIndexItem {
    file_path: String,
    id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    meta: Option<SnippetIndexMetadata>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct StateFile {
    counters: Counters,
    folder_ui: HashMap<String, HashMap<String, u8>>,
    folder_id_by_path: HashMap<String, Id>,
    folders: Vec<Folder>,
    snippets: Vec<SnippetIndexItem>,
    tags: Vec<Tag>,
    version: u64,
}

impl Default for StateFile {
    fn default() -> Self {
        Self {
            counters: Counters::default(),
            folder_ui: HashMap::new(),
            folder_id_by_path: HashMap::new(),
            folders: Vec::new(),
            snippets: Vec::new(),
            tags: Vec::new(),
            version: STATE_VERSION,
        }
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
        .filter(|folder| {
            folder.parent_id == parent_id && exclude_id.is_none_or(|exclude| folder.id != exclude)
        })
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

/// A massCode Markdown Vault. The type owns the whole storage interface:
/// callers work with domain records and never need to know where frontmatter,
/// folder metadata, inbox, trash, or the state index live.
#[derive(Debug)]
pub struct Vault {
    root: PathBuf,
    code_root: PathBuf,
    counters: Counters,
    folders: Vec<Folder>,
    snippets: Vec<Snippet>,
    tags: Vec<Tag>,
    cloud_probe: CloudProbe,
    cloud_queue: CloudDownloadQueue,
    search_index: SearchIndex,
}

/// Immutable copy-on-read snapshot of the snippet vault's readable state.
/// Cheap to share (one `Arc` increment) and safe to read without locks,
/// which is what lets the desktop render outside the service mutexes.
pub struct VaultSnapshot {
    pub folders: Vec<Folder>,
    pub snippets: Vec<Snippet>,
    pub tags: Vec<Tag>,
}

impl VaultSnapshot {
    #[must_use]
    pub fn snippet(&self, id: Id) -> Option<&Snippet> {
        self.snippets.iter().find(|snippet| snippet.id == id)
    }

    #[must_use]
    pub fn snippets(&self) -> &[Snippet] {
        &self.snippets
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

    #[must_use]
    pub fn tag(&self, id: Id) -> Option<&Tag> {
        self.tags.iter().find(|tag| tag.id == id)
    }
}

impl Vault {
    /// Open or initialize a vault rooted at `root`. massCode spaces live under
    /// that root, so snippets are stored in `<root>/code`.
    ///
    /// # Errors
    /// Returns an error if vault directories cannot be created or scanned.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        let code_root = root.join(CODE_SPACE);
        let meta = code_root.join(META_DIR);
        fs::create_dir_all(meta.join(INBOX_DIR))
            .map_err(|error| CoreError::io(meta.join(INBOX_DIR), error))?;
        fs::create_dir_all(meta.join(TRASH_DIR))
            .map_err(|error| CoreError::io(meta.join(TRASH_DIR), error))?;

        let mut vault = Self {
            root,
            code_root,
            counters: Counters::default(),
            folders: Vec::new(),
            snippets: Vec::new(),
            tags: Vec::new(),
            cloud_probe: CloudProbe::new(),
            cloud_queue: CloudDownloadQueue::new(),
            search_index: SearchIndex::default(),
        };
        vault.reload()?;
        Ok(vault)
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    #[must_use]
    pub fn code_root(&self) -> &Path {
        &self.code_root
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
    pub fn snippets(&self) -> &[Snippet] {
        &self.snippets
    }

    /// Deep-clone the readable vault state for copy-on-read snapshot
    /// publication. Measured at single-digit milliseconds for a thousand
    /// records; runs only when the write epoch actually advanced.
    #[must_use]
    pub fn snapshot(&self) -> VaultSnapshot {
        VaultSnapshot {
            folders: self.folders.clone(),
            snippets: self.snippets.clone(),
            tags: self.tags.clone(),
        }
    }

    #[must_use]
    pub fn cloud_status(&self) -> crate::cloud::CloudDownloadStatus {
        self.cloud_queue.status()
    }

    /// Drive the hydration queue one step, returning paths whose downloads
    /// completed since the last tick; callers rescan those. massCode relies
    /// on this self-heal poll because iCloud materialization produces no
    /// filesystem events a watcher could catch.
    pub fn tick_cloud_downloads(&mut self) -> Vec<PathBuf> {
        self.cloud_queue.tick()
    }

    #[must_use]
    /// Absolute path to a snippet's Markdown file, when the snippet exists.
    pub fn snippet_absolute_path(&self, id: Id) -> Option<PathBuf> {
        self.snippet(id)
            .map(|snippet| self.code_root.join(&snippet.path))
    }

    pub fn snippet(&self, id: Id) -> Option<&Snippet> {
        self.snippets.iter().find(|snippet| snippet.id == id)
    }

    /// Rescan the vault, picking up external edits while preserving stable ids
    /// from frontmatter and `.meta.yaml`.
    ///
    /// # Errors
    /// Returns an error if vault files cannot be read, parsed, or written back.
    pub fn reload(&mut self) -> Result<()> {
        let mut state = self.load_state()?;
        self.counters = state.counters;
        self.tags.clone_from(&state.tags);
        self.folders = self.scan_folders(&state)?;
        self.snippets = self.scan_snippets()?;
        self.search_index = SearchIndex::default();
        self.reconcile_counters();

        state.counters = self.counters;
        state.tags.clone_from(&self.tags);
        state.folders.clone_from(&self.folders);
        state.snippets = self
            .snippets
            .iter()
            .map(|snippet| self.index_item(snippet))
            .collect();
        state.version = STATE_VERSION;
        state.folder_id_by_path = self
            .folders
            .iter()
            .map(|folder| (folder.path.to_string_lossy().replace('\\', "/"), folder.id))
            .collect();
        self.write_state(&state)
    }

    /// # Errors
    /// Returns an error for invalid/conflicting names, missing parents, or filesystem failures.
    pub fn create_folder(&mut self, name: &str, parent_id: Option<Id>) -> Result<Id> {
        let name = validate_entry_name(name, "folder")?;
        if let Some(parent_id) = parent_id
            && !self.folders.iter().any(|folder| folder.id == parent_id)
        {
            return Err(CoreError::FolderNotFound(parent_id));
        }
        assert_folder_name_allowed(parent_id, &name)?;
        assert_unique_folder_name(&self.folders, parent_id, &name, None)?;

        let id = self.next_folder_id();
        let now = now_ms();
        let parent_path = parent_id
            .and_then(|id| self.folders.iter().find(|folder| folder.id == id))
            .map_or_default(|folder| folder.path.clone());
        let path = parent_path.join(&name);
        let order_index = self
            .folders
            .iter()
            .filter(|folder| folder.parent_id == parent_id)
            .count() as u64;
        let folder = Folder {
            id,
            name,
            created_at: now,
            updated_at: now,
            icon: None,
            parent_id,
            is_open: 1,
            default_language: "plain_text".into(),
            order_index,
            path,
        };

        let absolute = self.code_root.join(&folder.path);
        fs::create_dir_all(&absolute).map_err(|error| CoreError::io(&absolute, error))?;
        write_atomic(
            absolute.join(FOLDER_META_FILE),
            serialize_folder_metadata(&folder)?,
        )?;
        self.folders.push(folder);
        self.persist()?;
        Ok(id)
    }

    /// Update folder metadata and rename its real directory when `name` changes.
    /// Descendant folder and snippet paths are rewritten with the directory move so the
    /// hierarchy on disk remains the authoritative user-visible layout.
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
                || target_parent
                    .is_some_and(|parent| folder_is_descendant(&self.folders, id, parent))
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

        let requested_name =
            validate_entry_name(patch.name.as_deref().unwrap_or(&current.name), "folder")?;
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
        let new_path = if moving {
            parent_path.join(&next_name)
        } else {
            current.path.clone()
        };

        if moving {
            let old_absolute = self.code_root.join(&current.path);
            let new_absolute = self.code_root.join(&new_path);
            if new_absolute.exists() && old_absolute != new_absolute {
                return Err(CoreError::NameConflict(
                    "folder directory already exists".into(),
                ));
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
                .filter(|folder| {
                    folder.id == id || folder_is_descendant(&self.folders, id, folder.id)
                })
                .map(|folder| folder.id)
                .collect::<Vec<_>>();
            for folder in &mut self.folders {
                if descendant_ids.contains(&folder.id) {
                    folder.path = replace_path_prefix(&folder.path, &old_path, &new_path);
                }
            }
            for snippet in &mut self.snippets {
                snippet.path = replace_path_prefix(&snippet.path, &old_path, &new_path);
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
            if let Some(default_language) = patch.default_language {
                folder.default_language = default_language;
            }
            if let Some(order_index) = patch.order_index {
                folder.order_index = order_index;
            }
            folder.updated_at = now_ms();
        }

        let folders = self.folders.clone();
        for folder in folders {
            write_atomic(
                self.code_root.join(&folder.path).join(FOLDER_META_FILE),
                serialize_folder_metadata(&folder)?,
            )?;
        }
        self.persist()
    }

    /// Delete a folder subtree in massCode's safe-deletion shape: known snippets are first
    /// moved to trash and detached from the folder, then the now-managed directory tree is removed.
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

        let snippet_ids = self
            .snippets
            .iter()
            .filter(|snippet| {
                snippet
                    .folder_id
                    .is_some_and(|folder_id| removed_ids.contains(&folder_id))
            })
            .map(|snippet| snippet.id)
            .collect::<Vec<_>>();
        for snippet_id in snippet_ids {
            if self
                .snippet(snippet_id)
                .is_some_and(|snippet| snippet.is_deleted == 0)
            {
                self.trash_snippet(snippet_id)?;
            }
            let index = self
                .snippets
                .iter()
                .position(|snippet| snippet.id == snippet_id)
                .expect("snippet index");
            self.snippets[index].folder_id = None;
            let snippet = self.snippets[index].clone();
            self.write_snippet_file(&snippet)?;
        }

        let root_path = self
            .folders
            .iter()
            .find(|folder| folder.id == id)
            .expect("folder exists")
            .path
            .clone();
        self.folders
            .retain(|folder| !removed_ids.contains(&folder.id));
        let absolute = self.code_root.join(root_path);
        if absolute.exists() {
            crate::writetrack::record_delete(&absolute);
            fs::remove_dir_all(&absolute).map_err(|error| CoreError::io(&absolute, error))?;
        }
        self.persist()
    }

    /// # Errors
    /// Returns an error for invalid/conflicting names or state persistence failures.
    pub fn create_tag(&mut self, name: &str) -> Result<Id> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::InvalidName("tag name is empty".into()));
        }
        if self
            .tags
            .iter()
            .any(|tag| tag.name.eq_ignore_ascii_case(name))
        {
            return Err(CoreError::NameConflict(
                "tag with this name already exists".into(),
            ));
        }
        let id = self.next_tag_id();
        let now = now_ms();
        self.tags.push(Tag {
            id,
            name: name.into(),
            created_at: now,
            updated_at: now,
        });
        self.persist()?;
        Ok(id)
    }

    /// Create a snippet in a folder or inbox. `primary_tag` is a convenience
    /// for the common capture flow; additional tags use `add_tag_to_snippet`.
    /// # Errors
    /// Returns an error for invalid/conflicting names, missing folders/tags, or write failures.
    pub fn create_snippet(
        &mut self,
        name: &str,
        folder_id: Option<Id>,
        primary_tag: Option<Id>,
    ) -> Result<Id> {
        let name = validate_entry_name(name, "snippet")?;
        if let Some(folder_id) = folder_id
            && !self.folders.iter().any(|folder| folder.id == folder_id)
        {
            return Err(CoreError::FolderNotFound(folder_id));
        }
        if let Some(tag_id) = primary_tag
            && !self.tags.iter().any(|tag| tag.id == tag_id)
        {
            return Err(CoreError::TagNotFound(tag_id));
        }
        assert_unique_snippet_name(&self.snippets, folder_id, &name, None)?;

        let id = self.next_snippet_id();
        let now = now_ms();
        let file_name = snippet_file_name(&name);
        let directory = self.snippet_directory(folder_id);
        let path = directory.join(file_name);
        let snippet = Snippet {
            id,
            name,
            description: None,
            folder_id,
            tags: primary_tag.into_iter().collect(),
            fragments: Vec::new(),
            is_favorites: 0,
            is_deleted: 0,
            created_at: now,
            updated_at: now,
            path,
            pending_cloud_download: false,
        };
        self.write_snippet_file(&snippet)?;
        self.snippets.push(snippet);
        self.persist()?;
        Ok(id)
    }

    /// # Errors
    /// Returns an error when the snippet is missing or the Markdown file cannot be written.
    pub fn create_fragment(&mut self, snippet_id: Id, input: NewFragment) -> Result<Id> {
        let fragment_id = self.next_content_id();
        let now = now_ms();
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == snippet_id)
            .ok_or(CoreError::SnippetNotFound(snippet_id))?;
        {
            let snippet = &mut self.snippets[index];
            snippet.fragments.push(Fragment {
                id: fragment_id,
                label: input.label,
                language: input.language,
                value: input.value,
            });
            snippet.updated_at = now;
        }
        let snippet = self.snippets[index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()?;
        Ok(fragment_id)
    }

    /// # Errors
    /// Returns an error when the snippet/folder is missing, the patch is invalid, or file moves fail.
    pub fn update_snippet(&mut self, id: Id, patch: SnippetPatch) -> Result<()> {
        if patch == SnippetPatch::default() {
            return Err(CoreError::InvalidInput("need at least one field to update"));
        }
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == id)
            .ok_or(CoreError::SnippetNotFound(id))?;
        let current = self.snippets[index].clone();
        let next_name = patch.name.as_deref().unwrap_or(&current.name);
        let next_name = validate_entry_name(next_name, "snippet")?;
        let next_folder = patch.folder_id.unwrap_or(current.folder_id);
        if let Some(folder_id) = next_folder
            && !self.folders.iter().any(|folder| folder.id == folder_id)
        {
            return Err(CoreError::FolderNotFound(folder_id));
        }
        assert_unique_snippet_name(&self.snippets, next_folder, &next_name, Some(id))?;

        let mut next = current.clone();
        next.name = next_name;
        next.folder_id = next_folder;
        if let Some(description) = patch.description {
            next.description = description;
        }
        if let Some(is_deleted) = patch.is_deleted {
            next.is_deleted = is_deleted;
        }
        if let Some(is_favorites) = patch.is_favorites {
            next.is_favorites = is_favorites;
        }
        next.updated_at = now_ms();

        let rename_or_move = next.name != current.name || next.folder_id != current.folder_id;
        if rename_or_move && next.is_deleted == 0 {
            let new_path = self
                .snippet_directory(next.folder_id)
                .join(snippet_file_name(&next.name));
            let old_absolute = self.code_root.join(&current.path);
            let new_absolute = self.code_root.join(&new_path);
            if let Some(parent) = new_absolute.parent() {
                fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
            }
            if new_absolute != old_absolute {
                if new_absolute.exists() {
                    return Err(CoreError::NameConflict(
                        "snippet file already exists in target folder".into(),
                    ));
                }
                fs::rename(&old_absolute, &new_absolute)
                    .map_err(|error| CoreError::io(&old_absolute, error))?;
            }
            next.path = new_path;
        }

        self.snippets[index] = next.clone();
        self.write_snippet_file(&next)?;
        self.persist()?;
        Ok(())
    }

    /// Set created/modified timestamps while importing or migrating an existing vault.
    ///
    /// Normal edits use [`Self::update_snippet`], which always refreshes `updated_at`; this
    /// method exists for importers that must preserve the source vault's user-visible chronology.
    ///
    /// # Errors
    /// Returns an error when the snippet is missing or the Markdown file cannot be written.
    pub fn set_snippet_times(&mut self, id: Id, created_at: u64, updated_at: u64) -> Result<()> {
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == id)
            .ok_or(CoreError::SnippetNotFound(id))?;
        {
            let snippet = &mut self.snippets[index];
            snippet.created_at = created_at;
            snippet.updated_at = updated_at;
        }
        let snippet = self.snippets[index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()?;
        Ok(())
    }

    /// # Errors
    /// Returns an error when the snippet/fragment is missing or the Markdown file cannot be written.
    pub fn update_fragment(
        &mut self,
        snippet_id: Id,
        fragment_id: Id,
        patch: FragmentPatch,
    ) -> Result<()> {
        if patch == FragmentPatch::default() {
            return Err(CoreError::InvalidInput("need at least one field to update"));
        }
        let snippet_index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == snippet_id)
            .ok_or(CoreError::SnippetNotFound(snippet_id))?;
        {
            let snippet = &mut self.snippets[snippet_index];
            let fragment = snippet
                .fragments
                .iter_mut()
                .find(|fragment| fragment.id == fragment_id)
                .ok_or(CoreError::FragmentNotFound(fragment_id))?;
            if let Some(label) = patch.label {
                fragment.label = label;
            }
            if let Some(language) = patch.language {
                fragment.language = language;
            }
            if let Some(value) = patch.value {
                fragment.value = value;
            }
            snippet.updated_at = now_ms();
        }
        let snippet = self.snippets[snippet_index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()?;
        Ok(())
    }

    /// Delete one fragment and rewrite the snippet Markdown. The storage layer permits
    /// deleting the final fragment; massCode's UI prevents that case because a snippet
    /// without an editor tab is not meaningful.
    ///
    /// # Errors
    /// Returns an error when the snippet/fragment is missing or the Markdown file cannot be written.
    pub fn delete_fragment(&mut self, snippet_id: Id, fragment_id: Id) -> Result<()> {
        let snippet_index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == snippet_id)
            .ok_or(CoreError::SnippetNotFound(snippet_id))?;
        {
            let snippet = &mut self.snippets[snippet_index];
            let index = snippet
                .fragments
                .iter()
                .position(|fragment| fragment.id == fragment_id)
                .ok_or(CoreError::FragmentNotFound(fragment_id))?;
            snippet.fragments.remove(index);
            snippet.updated_at = now_ms();
        }
        let snippet = self.snippets[snippet_index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()
    }

    /// Reorder fragments. `fragment_ids` must contain every existing fragment id exactly once;
    /// accepting a partial order would silently drop user content when the Markdown is rewritten.
    ///
    /// # Errors
    /// Returns an error when the snippet is missing, the id list is invalid, or writing fails.
    pub fn reorder_fragments(&mut self, snippet_id: Id, fragment_ids: &[Id]) -> Result<()> {
        let snippet_index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == snippet_id)
            .ok_or(CoreError::SnippetNotFound(snippet_id))?;
        {
            let snippet = &mut self.snippets[snippet_index];
            if fragment_ids.len() != snippet.fragments.len()
                || fragment_ids
                    .iter()
                    .collect::<std::collections::HashSet<_>>()
                    .len()
                    != fragment_ids.len()
                || fragment_ids
                    .iter()
                    .any(|id| !snippet.fragments.iter().any(|fragment| fragment.id == *id))
            {
                return Err(CoreError::InvalidInput(
                    "expected all snippet fragment ids exactly once".into(),
                ));
            }
            let mut reordered = Vec::with_capacity(fragment_ids.len());
            for id in fragment_ids {
                let index = snippet
                    .fragments
                    .iter()
                    .position(|fragment| fragment.id == *id)
                    .expect("validated fragment id");
                reordered.push(snippet.fragments[index].clone());
            }
            snippet.fragments = reordered;
            snippet.updated_at = now_ms();
        }
        let snippet = self.snippets[snippet_index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()
    }

    /// Duplicate a snippet using massCode's `<name> - copy` convention, copying fragments and tags.
    ///
    /// # Errors
    /// Returns an error when the source is missing, the copy name conflicts, or writing fails.
    pub fn duplicate_snippet(&mut self, source_id: Id) -> Result<Id> {
        let source = self
            .snippets
            .iter()
            .find(|snippet| snippet.id == source_id)
            .cloned()
            .ok_or(CoreError::SnippetNotFound(source_id))?;
        let copy_id =
            self.create_snippet(&format!("{} - copy", source.name), source.folder_id, None)?;
        for fragment in &source.fragments {
            self.create_fragment(
                copy_id,
                NewFragment {
                    label: fragment.label.clone(),
                    language: fragment.language.clone(),
                    value: fragment.value.clone(),
                },
            )?;
        }
        for tag_id in source.tags.clone() {
            self.add_tag_to_snippet(copy_id, tag_id)?;
        }
        Ok(copy_id)
    }

    /// # Errors
    /// Returns an error when the snippet/tag is missing or state cannot be persisted.
    pub fn add_tag_to_snippet(&mut self, snippet_id: Id, tag_id: Id) -> Result<()> {
        if !self.tags.iter().any(|tag| tag.id == tag_id) {
            return Err(CoreError::TagNotFound(tag_id));
        }
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == snippet_id)
            .ok_or(CoreError::SnippetNotFound(snippet_id))?;
        {
            let snippet = &mut self.snippets[index];
            if !snippet.tags.contains(&tag_id) {
                snippet.tags.push(tag_id);
                snippet.updated_at = now_ms();
            }
        }
        let snippet = self.snippets[index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()
    }

    /// Remove a tag assignment from one snippet. Missing assignments are a no-op because
    /// the user's goal state is already reached; unknown tag/snippet ids remain errors.
    ///
    /// # Errors
    /// Returns an error when the snippet/tag is missing or state cannot be persisted.
    pub fn remove_tag_from_snippet(&mut self, snippet_id: Id, tag_id: Id) -> Result<()> {
        if !self.tags.iter().any(|tag| tag.id == tag_id) {
            return Err(CoreError::TagNotFound(tag_id));
        }
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == snippet_id)
            .ok_or(CoreError::SnippetNotFound(snippet_id))?;
        {
            let snippet = &mut self.snippets[index];
            let before = snippet.tags.len();
            snippet.tags.retain(|id| *id != tag_id);
            if snippet.tags.len() != before {
                snippet.updated_at = now_ms();
            }
        }
        let snippet = self.snippets[index].clone();
        self.write_snippet_file(&snippet)?;
        self.persist()
    }

    /// Delete a tag globally and remove it from every snippet's frontmatter.
    ///
    /// # Errors
    /// Returns an error when the tag is missing or a snippet/state write fails.
    pub fn delete_tag(&mut self, id: Id) -> Result<()> {
        if !self.tags.iter().any(|tag| tag.id == id) {
            return Err(CoreError::TagNotFound(id));
        }
        self.tags.retain(|tag| tag.id != id);
        let mut affected = Vec::new();
        for snippet in &mut self.snippets {
            let before = snippet.tags.len();
            snippet.tags.retain(|tag_id| *tag_id != id);
            if snippet.tags.len() != before {
                snippet.updated_at = now_ms();
                affected.push(snippet.clone());
            }
        }
        for snippet in affected {
            self.write_snippet_file(&snippet)?;
        }
        self.persist()
    }

    /// Permanently delete a snippet file and its state entry.
    ///
    /// # Errors
    /// Returns an error when the snippet is missing or removing/persisting state fails.
    pub fn delete_snippet_permanently(&mut self, id: Id) -> Result<()> {
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == id)
            .ok_or(CoreError::SnippetNotFound(id))?;
        let snippet = self.snippets.remove(index);
        let absolute = self.code_root.join(&snippet.path);
        if absolute.exists() {
            crate::writetrack::record_delete(&absolute);
            fs::remove_file(&absolute).map_err(|error| CoreError::io(&absolute, error))?;
        }
        self.persist()
    }

    /// Permanently delete every snippet currently in trash.
    ///
    /// # Errors
    /// Returns an error when any file or the final state cannot be written.
    pub fn empty_trash(&mut self) -> Result<()> {
        let ids = self
            .snippets
            .iter()
            .filter(|snippet| snippet.is_deleted == 1)
            .map(|snippet| snippet.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.delete_snippet_permanently(id)?;
        }
        Ok(())
    }

    /// # Errors
    /// Returns an error when the snippet is missing or its file cannot be moved.
    pub fn trash_snippet(&mut self, id: Id) -> Result<()> {
        self.move_snippet_to_storage_state(id, true)
    }

    /// # Errors
    /// Returns an error when the snippet is missing or its file cannot be moved.
    pub fn restore_snippet(&mut self, id: Id) -> Result<()> {
        self.move_snippet_to_storage_state(id, false)
    }

    /// Build the trigram search index now instead of inside the first
    /// search. Meant for background warmup at startup; costs one full
    /// tokenization of the corpus.
    pub fn warm_search_index(&mut self) {
        let snippets = &self.snippets;
        self.search_index.sync(
            snippets.iter().map(|snippet| (snippet.id, snippet.updated_at)),
            |id| {
                snippets
                    .iter()
                    .find(|snippet| snippet.id == id)
                    .map(snippet_haystack)
                    .unwrap_or_default()
            },
        );
    }

    pub fn search(&mut self, query: &SnippetQuery) -> Vec<Snippet> {
        let terms = query
            .search
            .as_deref()
            .map(normalized)
            .map_or_default(|search| {
                search
                    .split_whitespace()
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            });

        // trigram narrowing, ported from massCode's search engine: the index
        // is a pure prefilter, exact substring verification still decides.
        // Sync cost when nothing changed is one integer comparison per
        // snippet; changed entries retokenize individually.
        let narrowed = if terms.is_empty() || query.search_name_only {
            None
        } else {
            let snippets = &self.snippets;
            self.search_index.sync(
                snippets.iter().map(|snippet| (snippet.id, snippet.updated_at)),
                |id| {
                    snippets
                        .iter()
                        .find(|snippet| snippet.id == id)
                        .map(snippet_haystack)
                        .unwrap_or_default()
                },
            );
            self.search_index.candidates(&terms)
        };

        let mut result = self
            .snippets
            .iter()
            .filter(|snippet| {
                if let Some(candidates) = &narrowed
                    && !candidates.contains(&snippet.id)
                {
                    return false;
                }
                query
                    .folder_id
                    .is_none_or(|folder_id| snippet.folder_id == Some(folder_id))
                    && query
                        .tag_id
                        .is_none_or(|tag_id| snippet.tags.contains(&tag_id))
                    && query
                        .is_favorites
                        .is_none_or(|flag| snippet.is_favorites == flag)
                    && query
                        .is_deleted
                        .is_none_or(|flag| snippet.is_deleted == flag)
                    && query
                        .is_inbox
                        .is_none_or(|inbox| snippet.folder_id.is_none() == inbox)
                    && {
                        // build the normalized haystack once per snippet per query
                        // rather than once per search term, and not at all for
                        // unfiltered listing.
                        if terms.is_empty() {
                            true
                        } else {
                            // verification borrows the cached normalized text:
                            // cloning 35 MB of haystacks per query cost more
                            // than the scan itself
                            let haystack_owned;
                            let haystack: &str = if query.search_name_only {
                                haystack_owned = normalized(&snippet.name);
                                &haystack_owned
                            } else if let Some(text) = self.search_index.text(snippet.id) {
                                text
                            } else {
                                haystack_owned = snippet_haystack(snippet);
                                &haystack_owned
                            };
                            terms.iter().all(|term| haystack.contains(term))
                        }
                    }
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

    fn move_snippet_to_storage_state(&mut self, id: Id, trash: bool) -> Result<()> {
        let index = self
            .snippets
            .iter()
            .position(|snippet| snippet.id == id)
            .ok_or(CoreError::SnippetNotFound(id))?;
        let mut snippet = self.snippets[index].clone();
        let file_name = snippet
            .path
            .file_name()
            .ok_or(CoreError::InvalidInput("snippet path has no file name"))?
            .to_os_string();
        let directory = if trash {
            PathBuf::from(META_DIR).join(TRASH_DIR)
        } else {
            self.snippet_directory(snippet.folder_id)
        };
        let target = unique_destination(&self.code_root, &directory.join(&file_name));
        let source_absolute = self.code_root.join(&snippet.path);
        let target_absolute = self.code_root.join(&target);
        if let Some(parent) = target_absolute.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        if source_absolute != target_absolute {
            fs::rename(&source_absolute, &target_absolute)
                .map_err(|error| CoreError::io(&source_absolute, error))?;
        }
        snippet.path = target;
        snippet.is_deleted = u8::from(trash);
        if trash {
            snippet.folder_id = None;
        }
        snippet.updated_at = now_ms();
        self.write_snippet_file(&snippet)?;
        self.snippets[index] = snippet;
        self.persist()
    }

    fn snippet_directory(&self, folder_id: Option<Id>) -> PathBuf {
        folder_id
            .and_then(|id| self.folders.iter().find(|folder| folder.id == id))
            .map_or_else(
                || PathBuf::from(META_DIR).join(INBOX_DIR),
                |folder| folder.path.clone(),
            )
    }

    fn scan_folders(&self, state: &StateFile) -> Result<Vec<Folder>> {
        let mut folders = Vec::new();
        let mut ids_by_path = HashMap::<PathBuf, Id>::new();
        let mut counters = self.counters;
        let now = now_ms();

        // upstream isTechnicalRootFolder: at the code root the meta/inbox/trash
        // directories are system paths, never user folders — nested directories
        // with those names are regular user folders
        let walker = WalkDir::new(&self.code_root)
            .min_depth(1)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                let name = entry.file_name();
                if name == META_DIR {
                    return false;
                }
                !(entry.depth() == 1 && (name == INBOX_DIR || name == TRASH_DIR))
            });
        for entry in walker {
            let entry = entry
                .map_err(|error| CoreError::Parse(format!("could not scan folders: {error}")))?;
            if !entry.file_type().is_dir() {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&self.code_root)
                .map_err(|error| CoreError::Parse(format!("bad folder path: {error}")))?
                .to_path_buf();
            let meta_path = entry.path().join(FOLDER_META_FILE);
            let metadata = if meta_path.exists() {
                parse_folder_metadata(
                    &fs::read_to_string(&meta_path)
                        .map_err(|error| CoreError::io(&meta_path, error))?,
                )?
            } else {
                FolderMetadataFile::default()
            };
            let id = metadata.id.or(metadata.masscode_id).unwrap_or_else(|| {
                counters.folder_id += 1;
                counters.folder_id
            });
            counters.folder_id = counters.folder_id.max(id);
            let parent_path = relative.parent().map_or_default(Path::to_path_buf);
            let parent_id = if parent_path.as_os_str().is_empty() {
                None
            } else {
                ids_by_path.get(&parent_path).copied()
            };
            let fallback_name = entry.file_name().to_string_lossy().to_string();
            let path_key = relative.to_string_lossy().replace('\\', "/");
            let is_open = state
                .folder_ui
                .get(&path_key)
                .and_then(|values| values.get("isOpen"))
                .copied()
                .unwrap_or(1);
            let folder = Folder {
                id,
                name: metadata
                    .name
                    .filter(|name| !name.is_empty())
                    .unwrap_or(fallback_name),
                created_at: metadata.created_at.unwrap_or(now),
                updated_at: metadata.updated_at.unwrap_or(now),
                icon: metadata.icon,
                parent_id,
                is_open,
                default_language: metadata
                    .default_language
                    .unwrap_or_else(|| "plain_text".into()),
                order_index: metadata.order_index.unwrap_or(folders.len() as u64),
                path: relative.clone(),
            };
            if !meta_path.exists() || metadata.id.is_none() {
                write_atomic(&meta_path, serialize_folder_metadata(&folder)?)?;
            }
            ids_by_path.insert(relative, id);
            folders.push(folder);
        }

        Ok(folders)
    }

    fn scan_snippets(&mut self) -> Result<Vec<Snippet>> {
        let folder_ids_by_path = self
            .folders
            .iter()
            .map(|folder| (folder.path.clone(), folder.id))
            .collect::<HashMap<_, _>>();
        let mut snippets = Vec::new();
        let mut max_snippet_id = self.counters.snippet_id;
        let mut max_content_id = self.counters.content_id;

        // upstream listMarkdownFiles: hidden entries are skipped wholesale —
        // only inbox/trash inside the meta dir are entered
        let walker = WalkDir::new(&self.code_root)
            .min_depth(1)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() == 0
                    || !entry.file_name().to_string_lossy().starts_with('.')
                    || (entry.file_type().is_dir()
                        && entry.depth() == 1
                        && entry.file_name() == META_DIR)
            });
        for entry in walker {
            let entry = entry
                .map_err(|error| CoreError::Parse(format!("could not scan snippets: {error}")))?;
            if !entry.file_type().is_file()
                || entry.path().extension().and_then(|ext| ext.to_str()) != Some("md")
            {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&self.code_root)
                .map_err(|error| CoreError::Parse(format!("bad snippet path: {error}")))?
                .to_path_buf();
            // massCode never reads an undownloaded cloud file on the scan
            // path: the read would block on the network. Placeholder files
            // surface as pending rows and hydrate through the download queue;
            // completion triggers a rescan that picks the content up.
            let availability = self.cloud_probe.availability(entry.path());
            if availability.is_cloud_placeholder {
                self.cloud_queue.enqueue(entry.path());
                max_snippet_id += 1;
                let file_stem = entry
                    .path()
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("Untitled")
                    .to_string();
                snippets.push(Snippet {
                    id: max_snippet_id,
                    name: file_stem,
                    description: None,
                    folder_id: None,
                    tags: Vec::new(),
                    fragments: Vec::new(),
                    is_favorites: 0,
                    is_deleted: 0,
                    created_at: 0,
                    updated_at: 0,
                    path: relative,
                    pending_cloud_download: true,
                });
                continue;
            }
            let source = fs::read_to_string(entry.path())
                .map_err(|error| CoreError::io(entry.path(), error))?;
            // a successful read disproves a stale zero-block verdict upstream
            self.cloud_probe.mark_readable(entry.path());
            let Ok(mut snippet) = parse_snippet_markdown(&source, &relative, 0) else {
                continue;
            };
            let mut rewrite = false;
            if snippet.id == 0 {
                max_snippet_id += 1;
                snippet.id = max_snippet_id;
                rewrite = true;
            }
            max_snippet_id = max_snippet_id.max(snippet.id);
            for fragment in &snippet.fragments {
                max_content_id = max_content_id.max(fragment.id);
            }

            let parent = relative.parent().map_or_default(Path::to_path_buf);
            let parent_key = parent.to_string_lossy().replace('\\', "/");
            let inbox = parent_key.is_empty()
                || parent_key == format!("{META_DIR}/{INBOX_DIR}")
                || parent_key == INBOX_DIR;
            let trash = parent_key == format!("{META_DIR}/{TRASH_DIR}") || parent_key == TRASH_DIR;
            if inbox {
                snippet.folder_id = None;
            } else if !trash {
                snippet.folder_id = folder_ids_by_path.get(&parent).copied();
            }
            if trash {
                snippet.is_deleted = 1;
            }
            if rewrite {
                self.write_snippet_file(&snippet)?;
            }
            snippets.push(snippet);
        }

        self.counters.snippet_id = max_snippet_id;
        self.counters.content_id = max_content_id;
        Ok(snippets)
    }

    fn reconcile_counters(&mut self) {
        self.counters.folder_id = self.counters.folder_id.max(
            self.folders
                .iter()
                .map(|folder| folder.id)
                .max()
                .unwrap_or(0),
        );
        self.counters.snippet_id = self.counters.snippet_id.max(
            self.snippets
                .iter()
                .map(|snippet| snippet.id)
                .max()
                .unwrap_or(0),
        );
        self.counters.content_id = self.counters.content_id.max(
            self.snippets
                .iter()
                .flat_map(|snippet| snippet.fragments.iter().map(|fragment| fragment.id))
                .max()
                .unwrap_or(0),
        );
        self.counters.tag_id = self
            .counters
            .tag_id
            .max(self.tags.iter().map(|tag| tag.id).max().unwrap_or(0));
    }

    fn index_item(&self, snippet: &Snippet) -> SnippetIndexItem {
        let file_path = snippet.path.to_string_lossy().replace('\\', "/");
        let absolute = self.code_root.join(&snippet.path);
        let metadata = fs::metadata(&absolute).ok();
        let mtime_ms = metadata
            .as_ref()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |duration| {
                u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
            });
        let size = metadata.as_ref().map_or(0, std::fs::Metadata::len);
        SnippetIndexItem {
            file_path,
            id: snippet.id,
            meta: Some(SnippetIndexMetadata {
                contents: snippet.fragments.clone(),
                created_at: snippet.created_at,
                description: snippet.description.clone(),
                is_deleted: snippet.is_deleted,
                is_favorites: snippet.is_favorites,
                mtime_ms,
                name: snippet.name.clone(),
                size,
                tags: snippet.tags.clone(),
                updated_at: snippet.updated_at,
            }),
        }
    }

    fn load_state(&self) -> Result<StateFile> {
        let path = self.state_path();
        if !path.exists() {
            return Ok(StateFile::default());
        }
        let source = fs::read_to_string(&path).map_err(|error| CoreError::io(&path, error))?;
        serde_json::from_str(&source)
            .map_err(|error| CoreError::Parse(format!("invalid vault state: {error}")))
    }

    fn persist(&self) -> Result<()> {
        let state = StateFile {
            counters: self.counters,
            tags: self.tags.clone(),
            folders: self.folders.clone(),
            snippets: self
                .snippets
                .iter()
                .map(|snippet| self.index_item(snippet))
                .collect(),
            folder_id_by_path: self
                .folders
                .iter()
                .map(|folder| (folder.path.to_string_lossy().replace('\\', "/"), folder.id))
                .collect(),
            ..StateFile::default()
        };
        self.write_state(&state)
    }

    fn write_state(&self, state: &StateFile) -> Result<()> {
        let json = serde_json::to_string_pretty(state)
            .map_err(|error| CoreError::Serialize(format!("could not serialize state: {error}")))?;
        write_atomic(self.state_path(), format!("{json}\n"))
    }

    fn write_snippet_file(&self, snippet: &Snippet) -> Result<()> {
        let path = self.code_root.join(&snippet.path);
        write_atomic(path, serialize_snippet_markdown(snippet))
    }

    fn state_path(&self) -> PathBuf {
        self.code_root.join(META_DIR).join(STATE_FILE)
    }

    fn next_folder_id(&mut self) -> Id {
        self.counters.folder_id += 1;
        self.counters.folder_id
    }

    fn next_snippet_id(&mut self) -> Id {
        self.counters.snippet_id += 1;
        self.counters.snippet_id
    }

    fn next_content_id(&mut self) -> Id {
        self.counters.content_id += 1;
        self.counters.content_id
    }

    fn next_tag_id(&mut self) -> Id {
        self.counters.tag_id += 1;
        self.counters.tag_id
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

fn validate_entry_name(name: &str, kind: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err(CoreError::InvalidName(format!(
            "{kind} name is empty or invalid"
        )));
    }
    if name.starts_with('.') || name.ends_with('.') || name.ends_with(' ') {
        return Err(CoreError::InvalidName(format!(
            "{kind} name has an invalid dot or space"
        )));
    }
    if name
        .chars()
        .any(|ch| "<>:\"/\\|?*#[]^".contains(ch) || ch <= '\u{1f}')
    {
        return Err(CoreError::InvalidName(format!(
            "{kind} name contains invalid characters"
        )));
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or(&lower);
    if matches!(
        stem,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    ) {
        return Err(CoreError::InvalidName(format!(
            "{kind} name is reserved on Windows"
        )));
    }
    Ok(name.to_string())
}

fn assert_folder_name_allowed(parent_id: Option<Id>, name: &str) -> Result<()> {
    let normalized = name.to_lowercase();
    if normalized == META_DIR {
        return Err(CoreError::InvalidName("folder name is reserved".into()));
    }
    if parent_id.is_none()
        && matches!(
            normalized.as_str(),
            "inbox" | "trash" | "code" | "math" | "notes" | "http" | "drawings"
        )
    {
        return Err(CoreError::InvalidName(
            "folder name is reserved for technical folder".into(),
        ));
    }
    Ok(())
}

fn assert_unique_folder_name(
    folders: &[Folder],
    parent_id: Option<Id>,
    name: &str,
    exclude: Option<Id>,
) -> Result<()> {
    if folders.iter().any(|folder| {
        Some(folder.id) != exclude
            && folder.parent_id == parent_id
            && folder.name.to_lowercase() == name.to_lowercase()
    }) {
        return Err(CoreError::NameConflict(
            "folder with this name already exists on this level".into(),
        ));
    }
    Ok(())
}

fn assert_unique_snippet_name(
    snippets: &[Snippet],
    folder_id: Option<Id>,
    name: &str,
    exclude: Option<Id>,
) -> Result<()> {
    if snippets.iter().any(|snippet| {
        Some(snippet.id) != exclude
            && snippet.is_deleted == 0
            && snippet.folder_id == folder_id
            && snippet.name.to_lowercase() == name.to_lowercase()
    }) {
        return Err(CoreError::NameConflict(
            "snippet with this name already exists in this folder".into(),
        ));
    }
    Ok(())
}

fn snippet_file_name(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".md") {
        name.to_string()
    } else {
        format!("{name}.md")
    }
}

fn replace_path_prefix(path: &Path, old_prefix: &Path, new_prefix: &Path) -> PathBuf {
    if path == old_prefix {
        return new_prefix.to_path_buf();
    }
    path.strip_prefix(old_prefix)
        .map_or_else(|_| path.to_path_buf(), |suffix| new_prefix.join(suffix))
}

fn unique_destination(code_root: &Path, desired: &Path) -> PathBuf {
    let mut candidate = desired.to_path_buf();
    let stem = desired
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("snippet")
        .to_string();
    let extension = desired
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("md")
        .to_string();
    let parent = desired.parent().map_or_default(Path::to_path_buf);
    for index in 2.. {
        if !code_root.join(&candidate).exists() {
            return candidate;
        }
        candidate = parent.join(format!("{stem} ({index}).{extension}"));
    }
    candidate
}

fn normalized(value: &str) -> String {
    // fast path: pure-ASCII input decomposes to itself under NFD and carries no
    // combining marks, so normalization is exactly lowercasing. This is the
    // common case for snippet content and dominates search cost otherwise.
    if value.is_ascii() {
        return value.to_lowercase();
    }
    value
        .nfd()
        .filter(|ch| !('\u{0300}'..='\u{036f}').contains(ch))
        .collect::<String>()
        .to_lowercase()
}

fn snippet_haystack(snippet: &Snippet) -> String {
    normalized(&format!(
        "{} {} {} {}",
        snippet.name,
        snippet.description.as_deref().unwrap_or_default(),
        snippet
            .fragments
            .iter()
            .map(|fragment| fragment.label.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        snippet
            .fragments
            .iter()
            .map(|fragment| fragment.value.as_str())
            .collect::<Vec<_>>()
            .join(" "),
    ))
}
