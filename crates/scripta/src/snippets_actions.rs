//! Feature actions extracted from the monolithic impl State block in main.rs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::notes_ui::*;
use crate::note_links::*;
use crate::notes_detail_ui::*;
use crate::note_editor_ui::*;
use crate::http_ui::*;
use crate::drawings_ui::*;
use crate::settings_ui::*;
use crate::devtools_ui::*;
use crate::overlays_ui::*;
use crate::snippet_list_ui::*;
use crate::editor_render::*;
use crate::editor_chrome::*;
use crate::syntax_highlight::*;
use crate::menu_actions::*;
use crate::poll_loop::*;
use crate::tool_logic::*;
use crate::ai_panel_ui::*;

impl State {


    pub(crate) fn refresh_visible(&mut self) {
        self.refresh_snapshots();
        let search = self.query.text.trim().to_string();
        let mut query = SnippetQuery {
            search: (!search.is_empty()).then_some(search),
            sort: Some(self.sort),
            order: Some(self.order),
            tag_id: self.selected_tag,
            is_deleted: Some(0),
            ..SnippetQuery::default()
        };
        if self.selected_folder.is_some() {
            query.folder_id = self.selected_folder;
        } else {
            match self.library_mode {
                LibraryMode::None => {}
                LibraryMode::Inbox => query.is_inbox = Some(true),
                LibraryMode::Favorites => query.is_favorites = Some(1),
                LibraryMode::All => {}
                LibraryMode::Trash => {
                    query.is_deleted = Some(1);
                    query.is_inbox = None;
                }
            }
        }
        if self.library_mode == LibraryMode::Trash && self.selected_folder.is_none() {
            query.folder_id = None;
            query.tag_id = None;
        }
        self.visible = self.svc_vault(|v| Ok(v.search(&query))).unwrap_or_default();
        if self
            .selected_snippet
            .is_none_or(|id| !self.visible.iter().any(|snippet| snippet.id == id))
        {
            let guard_dirty = self.dirty && self.selected_snippet.is_some();
            if !guard_dirty {
                let first = self.visible.first().map(|snippet| snippet.id);
                self.selected_snippet = first;
                self.load_editor_from_selection();
            }
            // Upstream's refresh guard: a filtered-out selection is kept while
            // unsaved edits exist rather than dropping the editor buffer.
        }
        self.persist_ui();
    }

    pub(crate) fn cycle_sort_field(&mut self) {
        self.sort = match self.sort {
            ContentSortField::CreatedAt => ContentSortField::UpdatedAt,
            ContentSortField::UpdatedAt => ContentSortField::Name,
            ContentSortField::Name => ContentSortField::CreatedAt,
        };
        self.status = format!(
            "Sorting by {}",
            match self.sort {
                ContentSortField::CreatedAt => "created date",
                ContentSortField::UpdatedAt => "updated date",
                ContentSortField::Name => "name",
            }
        );
        self.refresh_visible();
    }

    pub(crate) fn toggle_sort_order(&mut self) {
        self.order = match self.order {
            ContentSortOrder::Asc => ContentSortOrder::Desc,
            ContentSortOrder::Desc => ContentSortOrder::Asc,
        };
        self.status = match self.order {
            ContentSortOrder::Asc => "Sort ascending".into(),
            ContentSortOrder::Desc => "Sort descending".into(),
        };
        self.refresh_visible();
    }

    pub(crate) fn select_library(&mut self, mode: LibraryMode) {
        self.library_mode = mode;
        self.selected_folder = None;
        self.selected_folders.clear();
        self.last_selected_folder = None;
        self.selected_tag = None;
        self.refresh_visible();
    }

    pub(crate) fn select_folder(&mut self, id: Id) {
        self.selected_folder = Some(id);
        self.selected_folders = vec![id];
        self.last_selected_folder = Some(id);
        self.selected_tag = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    /// Upstream useFolders semantics: shift-click ranges over the flattened
    /// visible tree from the last-selected anchor, ctrl/cmd-click toggles,
    /// plain click selects single. `selected_folder` stays the first id in
    /// tree order (upstream `state.folderId = orderedSelection[0]`).
    pub(crate) fn select_folder_click(&mut self, id: Id, tx: &mut Tx) {
        let mods = tx.mods();
        let flat = self.visible_folder_ids();
        if mods.shift {
            let anchor = self
                .last_selected_folder
                .or(self.selected_folder)
                .unwrap_or(id);
            let start = flat
                .iter()
                .position(|folder| *folder == anchor)
                .unwrap_or_default();
            let end = flat
                .iter()
                .position(|folder| *folder == id)
                .unwrap_or(start);
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            self.selected_folders = flat[start..=end].to_vec();
        } else if mods.cmd {
            if self.selected_folders.contains(&id) {
                self.selected_folders.retain(|selected| *selected != id);
            } else {
                self.selected_folders.push(id);
            }
            self.last_selected_folder = Some(id);
        } else {
            self.selected_folders = vec![id];
            self.last_selected_folder = Some(id);
        }
        if self.selected_folders.is_empty() {
            self.selected_folder = None;
        } else {
            // tree-order the selection and take the first as primary
            self.selected_folders.sort_by_key(|folder| {
                flat.iter()
                    .position(|id| id == folder)
                    .unwrap_or(usize::MAX)
            });
            // upstream: state.folderId = orderedSelection[0]
            self.selected_folder = self.selected_folders.first().copied();
        }
        self.selected_tag = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    /// The flattened visible folder tree in render order (respecting expansion).
    pub(crate) fn visible_folder_ids(&self) -> Vec<Id> {
        fn walk(vault: &scripta_core::VaultSnapshot, parent: Option<Id>, out: &mut Vec<Id>) {
            let mut folders = vault
                .folders()
                .iter()
                .filter(|folder| folder.parent_id == parent)
                .collect::<Vec<_>>();
            folders.sort_by_key(|folder| folder.order_index);
            for folder in folders {
                out.push(folder.id);
                if folder.is_open == 1 {
                    walk(vault, Some(folder.id), out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.vault_snap, None, &mut out);
        out
    }

    pub(crate) fn select_tag(&mut self, id: Id) {
        self.selected_tag = Some(id);
        self.selected_folder = None;
        self.selected_folders.clear();
        self.last_selected_folder = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    pub(crate) fn set_folder_icon(&mut self, id: Id, icon: Option<String>) {
        if let Some(folder) = self
            .vault_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
            && let Some(previous) = folder.icon.as_deref()
            && scripta_core::folder_icons::is_custom_value(previous)
            && icon.as_deref() != Some(previous)
        {
            scripta_core::folder_icons::remove_custom_folder_icon(
                &self.svc_vault(|v| Ok(v.code_root().to_path_buf())).unwrap_or_default().join(&folder.path),
            );
        }
        match self.svc_vault(|v| v.update_folder(
            id,
            FolderPatch {
                icon: Some(icon),
                ..FolderPatch::default()
            },
        )) {
            Ok(()) => self.status = "Folder icon updated".into(),
            Err(error) => self.status = format!("Folder icon update failed: {error}"),
        }
    }

    pub(crate) fn choose_folder_icon_image(&mut self, id: Id, tx: &mut Tx) {
        tx.pick_files(
            FileDialogOptions {
                title: "Choose folder icon image".into(),
                filters: vec![(
                    "Images".into(),
                    vec!["png".into(), "jpg".into(), "jpeg".into()],
                )],
                ..FileDialogOptions::default()
            },
            move |s: &mut State, result, _: &mut Tx| {
                let file = match result {
                    Ok(Some(mut files)) if !files.is_empty() => files.remove(0),
                    Ok(_) => return,
                    Err(error) => {
                        s.status = format!("Icon dialog failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                let bytes = match file.read_bytes() {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        s.status = format!("Icon read failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                let Some(folder) = s
                    .vault_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == id)
                    .cloned()
                else {
                    return;
                };
                let dir = s.svc_vault(|v| Ok(v.code_root().to_path_buf())).unwrap_or_default().join(&folder.path);
                match scripta_core::folder_icons::write_custom_folder_icon(&dir, &bytes) {
                    Ok(value) => s.set_folder_icon(id, Some(value)),
                    Err(error) => s.status = format!("Folder icon write failed: {error}"),
                }
            },
        );
    }

    pub(crate) fn open_snippet_import_dialog(&mut self) {
        self.snippet_import_dialog = Some(SnippetImportDialogState::default());
        self.snippet_import_gist_edit.replace_text("");
        self.status = "Choose snippet import files".into();
    }

    pub(crate) fn close_snippet_import_dialog(&mut self) {
        self.snippet_import_dialog = None;
    }

    pub(crate) fn preview_snippet_import_data(&mut self, picked: Vec<(String, Vec<u8>)>) {
        if picked.is_empty() {
            return;
        }
        if picked.len() > 1000
            || picked.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() > 16 * 1024 * 1024
        {
            self.status = "Import failed: file count or size limit exceeded".into();
            return;
        }
        let files = picked
            .into_iter()
            .map(|(name, bytes)| SnippetImportFile {
                relative_path: name.clone(),
                name: name.rsplit('/').next().unwrap_or(&name).to_string(),
                content: String::from_utf8_lossy(&bytes).into_owned(),
            })
            .collect::<Vec<_>>();
        let Some(mut dialog) = self.snippet_import_dialog.take() else {
            return;
        };
        dialog.files = files;
        if !dialog.source_selected
            && let Some(detected) = scripta_core::detect_snippet_import_source(&dialog.files)
        {
            dialog.source = detected;
        }
        let parsed = scripta_core::parse_snippet_import_files(dialog.source, &dialog.files);
        dialog.preview = scripta_core::preview_snippet_import_result(&parsed);
        dialog.parsed = Some(parsed);
        self.status = "Snippet import preview ready".into();
        self.snippet_import_dialog = Some(dialog);
    }

    pub(crate) fn import_snippet_dropped_files(&mut self, paths: &[PathBuf]) {
        let mut picked = Vec::new();
        for path in paths {
            if let Err(error) = collect_http_import_path(path, &mut picked) {
                self.status = format!("Import read failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.preview_snippet_import_data(picked);
    }

    pub(crate) fn import_snippet_documents(&mut self, tx: &mut Tx) {
        tx.pick_files(
            FileDialogOptions {
                title: "Import snippets".into(),
                filters: vec![(
                    "Snippet import files".into(),
                    vec!["json".into(), "code-snippets".into()],
                )],
                ..FileDialogOptions::default()
            },
            |s: &mut State, result, _: &mut Tx| {
                let picked = match result {
                    Ok(Some(files)) => files,
                    Ok(None) => return,
                    Err(error) => {
                        s.status = format!("Import dialog failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                let mut input = Vec::new();
                for file in picked {
                    match file.read_bytes() {
                        Ok(bytes) => input.push((file.name().to_string(), bytes)),
                        Err(error) => {
                            s.status = format!("Import read failed: {error}");
                            let toast_message = s.status.clone();
                            s.toast(ToastKind::Error, toast_message);
                            return;
                        }
                    }
                }
                s.preview_snippet_import_data(input);
            },
        );
    }

    pub(crate) fn set_snippet_import_source(&mut self, source: SnippetImportSource) {
        let Some(mut dialog) = self.snippet_import_dialog.take() else {
            return;
        };
        dialog.source = source;
        dialog.source_selected = true;
        if !dialog.files.is_empty() {
            let parsed = scripta_core::parse_snippet_import_files(source, &dialog.files);
            dialog.preview = scripta_core::preview_snippet_import_result(&parsed);
            dialog.parsed = Some(parsed);
        }
        self.snippet_import_dialog = Some(dialog);
    }

    pub(crate) fn apply_snippet_import_dialog(&mut self) {
        let Some(dialog) = self.snippet_import_dialog.take() else {
            return;
        };
        let parsed = dialog.parsed.clone().unwrap_or_else(|| {
            scripta_core::parse_snippet_import_files(dialog.source, &dialog.files)
        });
        match self.svc_vault(|vault| {
            scripta_core::apply_snippet_import_result(vault, dialog.source, parsed)
        }) {
            Ok(summary) => {
                if let Some(snippet) = summary.first_snippet {
                    self.selected_folder = self
                        .vault_snap
                        .snippet(snippet)
                        .and_then(|snippet| snippet.folder_id);
                    self.library_mode = LibraryMode::All;
                    self.refresh_visible();
                    self.select_snippet(snippet);
                } else {
                    self.refresh_visible();
                }
                self.status = format!(
                    "Imported {} snippets{}{}",
                    summary.snippets,
                    if summary.tags == 0 {
                        String::new()
                    } else {
                        format!(" and {} tags", summary.tags)
                    },
                    if summary.warnings.is_empty() {
                        String::new()
                    } else {
                        format!(" ({} warnings)", summary.warnings.len())
                    }
                );
            }
            Err(error) => self.status = format!("Snippet import failed: {error}"),
        }
    }

    pub(crate) fn select_snippet(&mut self, id: Id) {
        if !self.flush_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this snippet".into();
            return;
        }
        self.selected_snippet = Some(id);
        self.selected_snippets = vec![id];
        self.last_selected_snippet = Some(id);
        self.load_editor_from_selection();
    }

    pub(crate) fn drop_snippet_image_files(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let language = snippet
            .fragments
            .iter()
            .find(|fragment| self.selected_fragment == Some(fragment.id))
            .or_else(|| snippet.fragments.first())
            .map_or("", |fragment| fragment.language.as_str());
        if language != "markdown" {
            return;
        }
        let Some(path) = paths.first() else {
            return;
        };
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(
            extension.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "avif" | "bmp"
        ) {
            return;
        }
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.status = format!("Image insert failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        };
        let original_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "image".into());
        match self.svc_vault(|v| Ok(v.root().to_path_buf())).map_err(|error| error.to_string()).and_then(|root| write_shared_asset(&root, &bytes, &format!(".{extension}"))) {
            Ok(relative) => {
                self.editor
                    .insert(&format!("![{original_name}](./{relative})"));
                self.dirty = true;
                self.save_retry_attempts = 0;
                let deadline = tx.clock() + 0.5;
                self.dirty_deadline = Some(deadline);
                tx.wake_at(deadline);
                self.status = "Inserted image asset".into();
            }
            Err(error) => self.status = format!("Image insert failed: {error}"),
        }
    }

    pub(crate) fn new_snippet(&mut self) {
        let base = "Untitled snippet";
        let existing = self
            .vault_snap
            .snippets()
            .iter()
            .filter(|snippet| snippet.folder_id == self.selected_folder)
            .map(|snippet| snippet.name.as_str())
            .collect::<Vec<_>>();
        let mut max_index = 0_u64;
        for name in existing {
            let lower = name.trim().to_lowercase();
            if lower == base.to_lowercase() {
                max_index = max_index.max(0);
            } else if let Some(number) = lower
                .strip_prefix(&format!("{} ", base.to_lowercase()))
                .and_then(|number| number.parse::<u64>().ok())
            {
                max_index = max_index.max(number);
            }
        }
        let name = format!("{base} {}", max_index + 1);
        let folder = self.selected_folder;
        match self.svc_vault(|v| v.create_snippet(&name, folder, None)) {
            Ok(id) => {
                let language = self
                    .selected_folder
                    .and_then(|folder_id| {
                        self.vault_snap
                            .folders()
                            .iter()
                            .find(|folder| folder.id == folder_id)
                    })
                    .map_or_else(
                        || "plain_text".into(),
                        |folder| folder.default_language.clone(),
                    );
                let _ = self.svc_vault(|v| v.create_fragment(
                    id,
                    NewFragment {
                        label: "Fragment 1".into(),
                        language,
                        value: String::new(),
                    },
                ));
                if matches!(
                    self.library_mode,
                    LibraryMode::Trash | LibraryMode::Favorites
                ) {
                    self.library_mode = LibraryMode::All;
                }
                self.refresh_visible();
                self.selected_snippet = Some(id);
                self.selected_snippets = vec![id];
                self.last_selected_snippet = Some(id);
                self.load_editor_from_selection();
                self.status = format!("Created {name}");
                self.donation_created("code");
            }
            Err(error) => self.status = format!("Create failed: {error}"),
        }
    }

    pub(crate) fn select_snippet_click(&mut self, id: Id, tx: &mut Tx) {
        if !self.flush_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this snippet".into();
            return;
        }
        let mods = tx.mods();
        if mods.shift {
            let anchor = self
                .last_selected_snippet
                .or(self.selected_snippet)
                .unwrap_or(id);
            let start = self
                .visible
                .iter()
                .position(|snippet| snippet.id == anchor)
                .unwrap_or_default();
            let end = self
                .visible
                .iter()
                .position(|snippet| snippet.id == id)
                .unwrap_or(start);
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            self.selected_snippets = self.visible[start..=end]
                .iter()
                .map(|snippet| snippet.id)
                .collect();
        } else if mods.cmd {
            if self.selected_snippets.contains(&id) {
                self.selected_snippets.retain(|selected| *selected != id);
            } else {
                self.selected_snippets.push(id);
            }
            self.last_selected_snippet = Some(id);
        } else {
            self.selected_snippets = vec![id];
            self.last_selected_snippet = Some(id);
        }
        if self.selected_snippets.is_empty() {
            self.selected_snippet = None;
            self.editor.replace_text("");
            self.name_edit.replace_text("");
        } else {
            self.selected_snippet = Some(id);
            self.load_editor_from_selection();
        }
    }

    pub(crate) fn move_snippets_to_folder(&mut self, ids: &[Id], folder_id: Option<Id>) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let mut moved = 0_usize;
        for id in ids {
            let Some(snippet) = self.vault_snap.snippet(*id) else {
                continue;
            };
            if snippet.is_deleted == 1 {
                if let Err(error) = self.svc_vault(|v| v.restore_snippet(*id)) {
                    self.status = format!("Restore failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    continue;
                }
                if folder_id.is_none() {
                    moved += 1;
                    continue;
                }
            } else if snippet.folder_id == folder_id {
                continue;
            }
            match self.svc_vault(|v| v.update_snippet(
                *id,
                SnippetPatch {
                    folder_id: Some(folder_id),
                    ..SnippetPatch::default()
                },
            )) {
                Ok(()) => moved += 1,
                Err(error) => self.status = format!("Move failed: {error}"),
            }
        }
        if moved > 0 {
            self.status = if moved == 1 {
                "Snippet moved".into()
            } else {
                format!("{moved} snippets moved")
            };
            self.refresh_visible();
        }
    }

    pub(crate) fn move_snippet_selection(&mut self, delta: isize, tx: &mut Tx) {
        if self.visible.is_empty() {
            return;
        }
        let current = self
            .selected_snippet
            .and_then(|selected| {
                self.visible
                    .iter()
                    .position(|snippet| snippet.id == selected)
            })
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(self.visible.len() - 1);
        let id = self.visible[next].id;
        self.select_snippet(id);
        tx.scroll_into_view_in("snippet-rows", format!("snippet-{id}"));
    }


    pub(crate) fn unique_inbox_name(
        &self,
        requested: &str,
        fallback: &str,
        kind: InternalLinkTargetKind,
        http_folder_id: Option<Id>,
    ) -> String {
        let base = if requested.trim().is_empty() {
            fallback
        } else {
            requested.trim()
        };
        let names = match kind {
            InternalLinkTargetKind::Note => self
                .notes_snap
                .notes()
                .iter()
                .filter(|note| note.is_deleted == 0 && note.folder_id.is_none())
                .map(|note| note.name.clone())
                .collect::<Vec<_>>(),
            InternalLinkTargetKind::Snippet => self
                .vault_snap
                .snippets()
                .iter()
                .filter(|snippet| snippet.is_deleted == 0 && snippet.folder_id.is_none())
                .map(|snippet| snippet.name.clone())
                .collect::<Vec<_>>(),
            InternalLinkTargetKind::HttpRequest => self
                .http_snap
                .requests()
                .iter()
                .filter(|request| request.is_deleted == 0 && request.folder_id == http_folder_id)
                .map(|request| request.name.clone())
                .collect::<Vec<_>>(),
        };
        if !requested.trim().is_empty()
            && !names
                .iter()
                .any(|name| name.trim().eq_ignore_ascii_case(base))
        {
            return base.to_string();
        }
        let lower = base.to_lowercase();
        let mut index = 0_u64;
        for name in names {
            let candidate = name.trim().to_lowercase();
            let suffix = candidate
                .strip_prefix(&lower)
                .and_then(|suffix| suffix.strip_prefix(' '))
                .and_then(|suffix| suffix.parse::<u64>().ok());
            if candidate == lower {
                index = index.max(0);
            } else if let Some(number) = suffix {
                index = index.max(number);
            }
        }
        format!("{base} {}", index + 1)
    }

    pub(crate) fn sha256_text(value: &str) -> String {
        format!("{:x}", Sha256::digest(value.as_bytes()))
    }

    pub(crate) fn preview_github_gist_import(&mut self) {
        let url = self.snippet_import_gist_edit.text.trim().to_string();
        if url.is_empty() {
            return;
        }
        match scripta_core::fetch_github_gist_import(&url) {
            Ok(parsed) => {
                let Some(mut dialog) = self.snippet_import_dialog.take() else {
                    return;
                };
                dialog.source = SnippetImportSource::GitHubGist;
                dialog.source_selected = true;
                dialog.files.clear();
                dialog.preview = scripta_core::preview_snippet_import_result(&parsed);
                dialog.parsed = Some(parsed);
                self.snippet_import_dialog = Some(dialog);
                self.status = "GitHub Gist import preview ready".into();
            }
            Err(error) => self.status = format!("GitHub Gist import failed: {error}"),
        }
    }

    pub(crate) fn import_obsidian_folder(&mut self, tx: &mut Tx) {
        let mut options = FileDialogOptions::default();
        options.title = "Choose Obsidian Markdown folder".into();
        tx.open_folder(options, |s: &mut State, result, _: &mut Tx| {
            let folder = match result {
                Ok(Some(folder)) => folder,
                Ok(None) => return,
                Err(error) => {
                    s.status = format!("Import dialog failed: {error}");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                    return;
                }
            };
            let mut picked = Vec::new();
            match collect_note_import_dir(&folder, &folder, &mut picked) {
                Ok(()) => s.preview_note_import_data(picked),
                Err(error) => s.status = format!("Import read failed: {error}"),
            }
        });
    }

    pub(crate) fn selected(&self) -> Option<&Snippet> {
        self.selected_snippet.and_then(|id| self.vault_snap.snippet(id))
    }

    /// Upstream's edit-loss guard (massCode #1030): a selection change while
    /// a save is failing would drop the unsaved buffer, so the switch is
    /// blocked until the edit persists.
    pub(crate) fn flush_dirty_guarded(&mut self) -> bool {
        if self.dirty {
            self.save_current();
        }
        !self.dirty
    }

    pub(crate) fn replace_editor_text(&mut self, value: impl Into<String>) {
        self.editor.replace_text(value.into());
        let lines = 1 + self
            .editor
            .text
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        self.editor.set_blocks(vec![Block::Code; lines]);
    }

    pub(crate) fn load_editor_from_selection(&mut self) {
        self.refresh_snapshots();
        let selected = self.selected().cloned();
        if let Some(snippet) = selected {
            let fragment_index = if snippet.fragments.is_empty() {
                0
            } else {
                self.fragment_index.min(snippet.fragments.len() - 1)
            };
            self.fragment_index = fragment_index;
            let fragment = snippet.fragments.get(fragment_index);
            self.selected_fragment = fragment.map(|fragment| fragment.id);
            self.editing_fragment = None;
            self.json_visualizer_open = false;
            self.replace_editor_text(fragment.map_or_default(|fragment| fragment.value.as_str()));
            self.name_edit.replace_text(snippet.name.clone());
            self.fragment_label_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.label.as_str()));
            self.fragment_language_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.language.as_str()));
            self.tag_edit.replace_text("");
            self.tag_backspace_armed = false;
            self.description_edit
                .replace_text(snippet.description.clone().unwrap_or_default());
            self.show_description = false;
            self.language_picker_open = false;
            self.language_query.replace_text("");
            self.language_picker_index = 0;
            self.dirty = false;
            self.dirty_deadline = None;
        } else {
            self.selected_fragment = None;
            self.replace_editor_text("");
            self.dirty = false;
            self.dirty_deadline = None;
        }
    }

    pub(crate) fn rename_current(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let name = self.name_edit.text.trim().to_string();
        if name.is_empty() || name == snippet.name {
            self.name_edit.replace_text(snippet.name);
            return;
        }
        match self.svc_vault(|v| v.update_snippet(
            snippet.id,
            SnippetPatch {
                name: Some(name.clone()),
                ..SnippetPatch::default()
            },
        )) {
            Ok(()) => {
                self.status = format!("Renamed to {name}");
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
            }
            Err(error) => {
                self.status = format!("Rename failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                self.name_edit.replace_text(snippet.name);
            }
        }
    }

    /// massCode's editor Format action: prettier-parser mapping with stale
    /// fragment protection, applied into the live editor and flushed.
    pub(crate) fn format_current_fragment(&mut self) {
        if self.active_space != Space::Code {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            self.status = "Select a fragment to format".into();
            return;
        };
        let Some(fragment) = self.vault_snap.snippet(snippet_id).and_then(|snippet| {
            snippet
                .fragments
                .iter()
                .find(|fragment| fragment.id == fragment_id)
        }) else {
            return;
        };
        let language = fragment.language.clone();
        if !scripta_core::is_formattable_language(&language) {
            self.status = format!("Formatting is unavailable for {language}");
            return;
        }
        let before = self.editor.text.clone();
        match scripta_core::format_code(&before, &language) {
            scripta_core::FormatOutcome::Formatted(formatted) => {
                if formatted == before {
                    self.status = "Already formatted".into();
                    return;
                }
                // Stale-update protection mirrors upstream: bail if the user
                // moved to another fragment mid-format.
                if self.selected_snippet != Some(snippet_id)
                    || self.selected_fragment != Some(fragment_id)
                {
                    return;
                }
                self.editor.replace_text_recorded(formatted);
                self.dirty = true;
                self.save_current();
                self.status = "Formatted".into();
            }
            scripta_core::FormatOutcome::Unavailable => {
                self.status = format!("Formatting is unavailable for {language}");
            }
            scripta_core::FormatOutcome::MissingEngine => {
                self.status = "Install prettier for this language (JSON formats natively)".into();
            }
            scripta_core::FormatOutcome::Failed(error) => {
                self.status = format!("Format failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    pub(crate) fn refresh_content_search(&mut self, select_first: bool) {
        let query = self.content_search_query.text.clone();
        if query.is_empty() {
            self.content_search_matches.clear();
            self.content_search_index = None;
            return;
        }
        let escaped = regex::escape(&query);
        let matches = regex::RegexBuilder::new(&escaped)
            .case_insensitive(true)
            .unicode(true)
            .build()
            .map(|regex| {
                regex
                    .find_iter(&self.editor.text)
                    .map(|found| (found.start(), found.end()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.content_search_matches = matches;
        if self.content_search_matches.is_empty() {
            self.content_search_index = None;
        } else if select_first || self.content_search_index.is_none() {
            self.content_search_index = Some(0);
        } else {
            self.content_search_index = Some(
                self.content_search_index
                    .unwrap_or(0)
                    .min(self.content_search_matches.len() - 1),
            );
        }
        if select_first {
            self.select_content_search_match(0);
        }
    }

    pub(crate) fn select_content_search_match(&mut self, index: isize) {
        if self.content_search_matches.is_empty() {
            self.content_search_index = None;
            return;
        }
        let len = self.content_search_matches.len();
        let index = index.rem_euclid(len as isize) as usize;
        let (start, end) = self.content_search_matches[index];
        self.content_search_index = Some(index);
        self.editor.set_selection(start, end);
    }

    pub(crate) fn open_content_search(&mut self, tx: &mut Tx) {
        if self.selected_snippets.len() > 1 || self.selected_snippet.is_none() {
            return;
        }
        self.content_search_open = true;
        self.refresh_content_search(false);
        tx.focus("content-search-input", true);
    }

    pub(crate) fn close_content_search(&mut self) {
        self.content_search_open = false;
        self.content_search_query.replace_text("");
        self.content_search_matches.clear();
        self.content_search_index = None;
    }

    pub(crate) fn move_folders_relative(&mut self, ids: &[Id], target_id: Id, position: FolderDropPosition) {
        let Some(target) = self
            .vault_snap
            .folders()
            .iter()
            .find(|folder| folder.id == target_id)
            .cloned()
        else {
            return;
        };
        let moving = ids
            .iter()
            .copied()
            .filter(|id| *id != target_id)
            .collect::<Vec<_>>();
        if moving.is_empty() {
            return;
        }
        let destination_parent = match position {
            FolderDropPosition::Center => Some(target_id),
            FolderDropPosition::Before | FolderDropPosition::After => target.parent_id,
        };
        let mut ordered = self
            .vault_snap
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == destination_parent && !moving.contains(&folder.id))
            .cloned()
            .collect::<Vec<_>>();
        ordered.sort_by_key(|folder| folder.order_index);
        let insert_at = match position {
            FolderDropPosition::Center => ordered.len(),
            FolderDropPosition::Before | FolderDropPosition::After => {
                let target_position = ordered
                    .iter()
                    .position(|folder| folder.id == target_id)
                    .unwrap_or(ordered.len());
                if position == FolderDropPosition::Before {
                    target_position
                } else {
                    target_position + 1
                }
            }
        };
        for (offset, id) in moving.iter().enumerate() {
            ordered.insert(
                (insert_at + offset).min(ordered.len()),
                self.vault_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .expect("dragged folder exists")
                    .clone(),
            );
        }

        let mut moved = 0_usize;
        for (order_index, folder) in ordered.iter().enumerate() {
            let is_moving = moving.contains(&folder.id);
            if !is_moving && folder.order_index == order_index as u64 {
                continue;
            }
            match self.svc_vault(|v| v.update_folder(
                folder.id,
                FolderPatch {
                    parent_id: is_moving.then_some(destination_parent),
                    order_index: Some(order_index as u64),
                    ..FolderPatch::default()
                },
            )) {
                Ok(()) => {
                    if is_moving {
                        moved += 1;
                    }
                }
                Err(error) => self.status = format!("Folder move failed: {error}"),
            }
        }
        if moved > 0 {
            self.status = if moved == 1 {
                "Folder moved".into()
            } else {
                format!("{moved} folders moved")
            };
            self.refresh_visible();
        }
    }

    pub(crate) fn action_target_ids(&self, fallback: Id) -> Vec<Id> {
        if self.selected_snippets.len() > 1 && self.selected_snippets.contains(&fallback) {
            self.selected_snippets.clone()
        } else {
            vec![fallback]
        }
    }

    pub(crate) fn set_favorite_for(&mut self, ids: &[Id], favorite: u8) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        for id in ids {
            if let Err(error) = self.svc_vault(|v| v.update_snippet(
                *id,
                SnippetPatch {
                    is_favorites: Some(favorite),
                    ..SnippetPatch::default()
                },
            )) {
                self.status = format!("Favorite failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.status = if favorite == 1 {
            "Added to favorites"
        } else {
            "Removed from favorites"
        }
        .into();
        self.refresh_visible();
    }

    pub(crate) fn trash_or_restore(&mut self, ids: &[Id], trash: bool) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        for id in ids {
            let result = if trash {
                self.svc_vault(|v| v.trash_snippet(*id))
            } else {
                self.svc_vault(|v| v.restore_snippet(*id))
            };
            if let Err(error) = result {
                self.status = format!("Trash operation failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.status = if trash { "Moved to trash" } else { "Restored" }.into();
        self.refresh_visible();
    }

    pub(crate) fn delete_permanently(&mut self, ids: &[Id]) {
        for id in ids {
            if let Err(error) = self.svc_vault(|v| v.delete_snippet_permanently(*id)) {
                self.status = format!("Permanent delete failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.status = "Snippet permanently deleted".into();
        self.selected_snippet = None;
        self.selected_snippets.clear();
        self.editor.replace_text("");
        self.name_edit.replace_text("");
        self.refresh_visible();
    }

    pub(crate) fn add_fragment(&mut self) {
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        if !self.flush_dirty_guarded() {
            return;
        }
        let number = self
            .selected()
            .map_or(1, |snippet| snippet.fragments.len() + 1);
        match self.svc_vault(|v| v.create_fragment(
            snippet_id,
            NewFragment {
                label: format!("Fragment {number}"),
                language: "plain_text".into(),
                value: String::new(),
            },
        )) {
            Ok(fragment_id) => {
                self.selected_fragment = Some(fragment_id);
                self.fragment_index = self
                    .selected()
                    .and_then(|snippet| {
                        snippet
                            .fragments
                            .iter()
                            .position(|fragment| fragment.id == fragment_id)
                    })
                    .unwrap_or(0);
                self.replace_editor_text("");
                self.dirty = false;
                self.dirty_deadline = None;
                self.status = "Fragment added".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Add fragment failed: {error}"),
        }
    }

    pub(crate) fn select_fragment(&mut self, fragment_id: Id) {
        if self.selected_fragment == Some(fragment_id) {
            return;
        }
        if !self.flush_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this fragment".into();
            return;
        }
        self.selected_fragment = Some(fragment_id);
        self.fragment_index = self
            .selected()
            .and_then(|snippet| {
                snippet
                    .fragments
                    .iter()
                    .position(|fragment| fragment.id == fragment_id)
            })
            .unwrap_or(0);
        self.editing_fragment = None;
        self.json_visualizer_open = false;
        let fragment_state = self.selected().and_then(|snippet| {
            snippet
                .fragments
                .iter()
                .find(|fragment| fragment.id == fragment_id)
                .map(|fragment| {
                    (
                        fragment.value.clone(),
                        fragment.label.clone(),
                        fragment.language.clone(),
                    )
                })
        });
        if let Some((value, label, language)) = fragment_state {
            self.replace_editor_text(value);
            self.fragment_label_edit.replace_text(label);
            self.fragment_language_edit.replace_text(language);
        }
        self.dirty = false;
        self.dirty_deadline = None;
        self.persist_ui();
    }

    pub(crate) fn apply_fragment_meta(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        let label = self.fragment_label_edit.text.trim().to_string();
        let language = self.fragment_language_edit.text.trim().to_string();
        match self.svc_vault(|v| v.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                label: (!label.is_empty()).then_some(label),
                language: (!language.is_empty()).then_some(language),
                ..FragmentPatch::default()
            },
        )) {
            Ok(()) => {
                self.editing_fragment = None;
                self.status = "Fragment metadata saved".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Fragment metadata failed: {error}"),
        }
    }

    pub(crate) fn duplicate_current(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.svc_vault(|v| v.duplicate_snippet(snippet_id)) {
            Ok(copy_id) => {
                self.refresh_visible();
                self.selected_snippet = Some(copy_id);
                self.load_editor_from_selection();
                self.status = "Snippet duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate failed: {error}"),
        }
    }

    pub(crate) fn delete_tag(&mut self, id: Id) {
        match self.svc_vault(|v| v.delete_tag(id)) {
            Ok(()) => {
                if self.selected_tag == Some(id) {
                    self.selected_tag = None;
                    self.library_mode = LibraryMode::All;
                }
                self.status = "Tag deleted".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Delete tag failed: {error}"),
        }
    }

    pub(crate) fn create_folder_and_edit(&mut self, parent_id: Option<Id>) -> Option<Id> {
        let base = "Untitled folder";
        let mut max_index = 0_u64;
        for folder in self
            .vault_snap
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == parent_id)
        {
            let lower = folder.name.trim().to_lowercase();
            if lower == base.to_lowercase() {
                max_index = max_index.max(0);
            } else if let Some(number) = lower
                .strip_prefix(&format!("{} ", base.to_lowercase()))
                .and_then(|number| number.parse::<u64>().ok())
            {
                max_index = max_index.max(number);
            }
        }
        let name = format!("{base} {}", max_index + 1);
        match self.svc_vault(|v| v.create_folder(&name, parent_id)) {
            Ok(id) => {
                if let Some(parent_id) = parent_id
                    && self
                        .vault_snap
                        .folders()
                        .iter()
                        .any(|folder| folder.id == parent_id)
                {
                    let _ = self.svc_vault(|v| v.update_folder(
                        parent_id,
                        FolderPatch {
                            is_open: Some(1),
                            ..FolderPatch::default()
                        },
                    ));
                }
                self.editing_folder = Some(id);
                self.folder_name_edit.replace_text(name);
                self.select_folder(id);
                self.status = "Folder created".into();
                Some(id)
            }
            Err(error) => {
                self.status = format!("Create folder failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                None
            }
        }
    }

    pub(crate) fn rename_folder(&mut self, id: Id) {
        let name = self.folder_name_edit.text.trim().to_string();
        if name.is_empty() {
            self.editing_folder = None;
            return;
        }
        match self.svc_vault(|v| v.update_folder(
            id,
            FolderPatch {
                name: Some(name.clone()),
                ..FolderPatch::default()
            },
        )) {
            Ok(()) => {
                self.editing_folder = None;
                self.status = format!("Renamed folder to {name}");
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Rename folder failed: {error}"),
        }
    }

    pub(crate) fn delete_folder(&mut self, id: Id) {
        match self.svc_vault(|v| v.delete_folder(id)) {
            Ok(()) => {
                if self.selected_folder == Some(id) {
                    self.selected_folder = None;
                    self.library_mode = LibraryMode::All;
                }
                self.status = "Folder deleted".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Delete folder failed: {error}"),
        }
    }

    pub(crate) fn set_folder_default_language(&mut self, id: Id, language: &str) {
        match self.svc_vault(|v| v.update_folder(
            id,
            FolderPatch {
                default_language: Some(language.into()),
                ..FolderPatch::default()
            },
        )) {
            Ok(()) => self.status = "Folder default language updated".into(),
            Err(error) => self.status = format!("Folder language failed: {error}"),
        }
    }

    pub(crate) fn add_tag_to_current(&mut self, tag_id: Id) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.svc_vault(|v| v.add_tag_to_snippet(snippet_id, tag_id)) {
            Ok(()) => {
                self.tag_edit.replace_text("");
                self.tag_suggestions_open = false;
                self.tag_close_deadline = None;
                self.status = "Tag added".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Add tag failed: {error}"),
        }
    }

    pub(crate) fn submit_tag(&mut self) {
        let name = self.tag_edit.text.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(tag) = self
            .vault_snap
            .tags()
            .iter()
            .find(|tag| tag.name.eq_ignore_ascii_case(&name))
            .map(|tag| tag.id)
        {
            self.add_tag_to_current(tag);
            return;
        }
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.svc_vault(|v| v.create_tag(&name)) {
            Ok(tag_id) => match self.svc_vault(|v| v.add_tag_to_snippet(snippet_id, tag_id)) {
                Ok(()) => {
                    self.tag_edit.replace_text("");
                    self.tag_suggestions_open = false;
                    self.tag_close_deadline = None;
                    self.status = format!("Created tag {name}");
                    self.refresh_visible();
                    self.selected_snippet = Some(snippet_id);
                }
                Err(error) => self.status = format!("Add tag failed: {error}"),
            },
            Err(error) => self.status = format!("Create tag failed: {error}"),
        }
    }

    pub(crate) fn remove_tag_from_current(&mut self, tag_id: Id) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        match self.svc_vault(|v| v.remove_tag_from_snippet(snippet_id, tag_id)) {
            Ok(()) => {
                self.status = "Tag removed".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Remove tag failed: {error}"),
        }
    }

    pub(crate) fn set_fragment_language(&mut self, language: &str) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        match self.svc_vault(|v| v.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                language: Some(language.into()),
                ..FragmentPatch::default()
            },
        )) {
            Ok(()) => {
                self.fragment_language_edit.replace_text(language);
                self.status = "Language updated".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Language update failed: {error}"),
        }
    }

    pub(crate) fn reorder_fragment(&mut self, fragment_id: Id, target: usize) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let ids = snippet
            .fragments
            .iter()
            .map(|fragment| fragment.id)
            .collect::<Vec<_>>();
        let Some(from) = ids.iter().position(|id| *id == fragment_id) else {
            return;
        };
        if target >= ids.len() || target == from {
            return;
        }
        let mut reordered = ids;
        let moved = reordered.remove(from);
        reordered.insert(target, moved);
        match self.svc_vault(|v| v.reorder_fragments(snippet.id, &reordered)) {
            Ok(()) => {
                self.status = "Fragments reordered".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
                self.selected_fragment = Some(fragment_id);
                self.fragment_index = self
                    .selected()
                    .and_then(|selected| {
                        selected
                            .fragments
                            .iter()
                            .position(|fragment| fragment.id == fragment_id)
                    })
                    .unwrap_or(0);
                if let Some(fragment) = self.selected().and_then(|snippet| {
                    snippet
                        .fragments
                        .iter()
                        .find(|fragment| fragment.id == fragment_id)
                        .cloned()
                }) {
                    self.replace_editor_text(fragment.value);
                    self.fragment_label_edit.replace_text(fragment.label);
                    self.fragment_language_edit.replace_text(fragment.language);
                }
                self.dirty = false;
                self.dirty_deadline = None;
            }
            Err(error) => self.status = format!("Fragment reorder failed: {error}"),
        }
    }

    pub(crate) fn delete_selected_fragment(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        if self
            .selected()
            .is_some_and(|snippet| snippet.fragments.len() <= 1)
        {
            self.status = "The last fragment cannot be deleted".into();
            return;
        }
        match self.svc_vault(|v| v.delete_fragment(snippet_id, fragment_id)) {
            Ok(()) => {
                self.status = "Fragment deleted".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
                self.load_editor_from_selection();
            }
            Err(error) => self.status = format!("Delete fragment failed: {error}"),
        }
    }

    pub(crate) fn empty_trash(&mut self) {
        match self.svc_vault(|v| v.empty_trash()) {
            Ok(()) => {
                self.status = "Trash emptied".into();
                self.selected_snippet = None;
                self.editor.replace_text("");
                self.name_edit.replace_text("");
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Empty trash failed: {error}"),
        }
    }

    pub(crate) fn confirm_copy(&self, action: &ConfirmAction) -> (String, String) {
        match action {
            ConfirmAction::DeleteSnippets(ids) => {
                let title = if ids.len() == 1 {
                    let name = self
                        .vault_snap
                        .snippet(ids[0])
                        .map_or_else(|| "snippet".into(), |snippet| snippet.name.clone());
                    format!("Are you sure you want to permanently delete \"{name}\"?")
                } else {
                    format!(
                        "Are you sure you want to permanently delete {} selected snippets?",
                        ids.len()
                    )
                };
                (title, "You cannot undo this action.".into())
            }
            ConfirmAction::EmptyTrash => (
                "Are you sure you want to permanently delete all snippets in Trash?".into(),
                "You cannot undo this action.".into(),
            ),
            ConfirmAction::DeleteFolder(id) => {
                let name = self
                    .vault_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .map_or_else(|| "folder".into(), |folder| folder.name.clone());
                (
                    format!("Are you sure you want to delete \"{name}\"?"),
                    "All snippets in this folder will be moved to trash.".into(),
                )
            }
            ConfirmAction::DeleteTag(id) => {
                let name = self
                    .vault_snap
                    .tags()
                    .iter()
                    .find(|tag| tag.id == *id)
                    .map_or_else(|| "tag".into(), |tag| tag.name.clone());
                (
                    format!("Are you sure you want to delete \"{name}\"?"),
                    "This will also cause all snippets to have that tag removed.".into(),
                )
            }
            ConfirmAction::DeleteNotes(ids) => {
                let title = if ids.len() == 1 {
                    let name = self
                        .notes_snap
                        .note(ids[0])
                        .map_or_else(|| "note".into(), |note| note.name.clone());
                    format!("Are you sure you want to permanently delete \"{name}\"?")
                } else {
                    format!(
                        "Are you sure you want to permanently delete {} selected snippets?",
                        ids.len()
                    )
                };
                (title, "You cannot undo this action.".into())
            }
            ConfirmAction::DeleteNoteFolder(id) => {
                let name = self
                    .notes_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .map_or_else(|| "folder".into(), |folder| folder.name.clone());
                (
                    format!("Are you sure you want to delete \"{name}\"?"),
                    String::new(),
                )
            }
            ConfirmAction::CleanupCompletedTasks => (
                "Clean up completed tasks?".into(),
                "All completed tasks will be moved to trash. You can restore them until you empty the trash.".into(),
            ),
            ConfirmAction::EmptyNoteTrash => (
                "Are you sure you want to permanently delete all snippets in Trash?".into(),
                "You cannot undo this action.".into(),
            ),
            ConfirmAction::DeleteHttpEnvironment(id) => {
                let name = self
                    .http_snap
                    .environments()
                    .iter()
                    .find(|environment| environment.id == *id)
                    .map_or_else(
                        || "environment".into(),
                        |environment| environment.name.clone(),
                    );
                (
                    format!("Delete \"{name}\"?"),
                    "Environment variables will be permanently deleted. This action cannot be undone."
                        .into(),
                )
            }
            ConfirmAction::DeleteMathSheet(id) => {
                let name = self
                    .math
                    .sheet(id)
                    .map_or_else(|| "sheet".into(), |sheet| sheet.name.clone());
                (
                    format!("Are you sure you want to permanently delete \"{name}\"?"),
                    "You cannot undo this action.".into(),
                )
            }
            ConfirmAction::OverwriteCommunityTheme {
                name, untracked, ..
            } => {
                // upstream preferences:appearance.community.conflict verbatim
                let body = if *untracked {
                    format!(
                        "A local theme file for \"{name}\" already exists in your themes directory. Overwriting it will replace your local file."
                    )
                } else {
                    format!(
                        "You have local edits in \"{name}\". Continuing will overwrite your changes with the latest version from the registry."
                    )
                };
                ("Overwrite existing theme file?".into(), body)
            }
            ConfirmAction::MoveVault { .. } => (
                "Overwrite selected directory?".into(),
                "The selected directory is not empty. Its contents will be overwritten by the current vault.".into(),
            ),
            ConfirmAction::UninstallCommunityTheme { name, .. } => (
                "Delete modified theme file?".into(),
                format!(
                    "You have local edits in \"{name}\". Deleting it will permanently remove your modified file."
                ),
            ),
            ConfirmAction::DeleteFragment(id) => {
                let name = self
                    .selected()
                    .and_then(|snippet| {
                        snippet.fragments.iter().find(|fragment| fragment.id == *id)
                    })
                    .map_or_else(|| "fragment".into(), |fragment| fragment.label.clone());
                (
                    format!("Are you sure you want to permanently delete \"{name}\"?"),
                    "You cannot undo this action.".into(),
                )
            }
        }
    }

    pub(crate) fn run_confirmed_action(&mut self) {
        let Some(action) = self.confirm_action.take() else {
            return;
        };
        match action {
            ConfirmAction::DeleteSnippets(ids) => self.delete_permanently(&ids),
            ConfirmAction::EmptyTrash => self.empty_trash(),
            ConfirmAction::DeleteFolder(id) => self.delete_folder(id),
            ConfirmAction::DeleteTag(id) => self.delete_tag(id),
            ConfirmAction::DeleteFragment(_) => self.delete_selected_fragment(),
            ConfirmAction::DeleteNotes(ids) => self.delete_notes_permanently(&ids),
            ConfirmAction::DeleteNoteFolder(id) => self.delete_note_folder(id),
            ConfirmAction::CleanupCompletedTasks => self.cleanup_completed_tasks(),
            ConfirmAction::EmptyNoteTrash => self.empty_note_trash(),
            ConfirmAction::DeleteHttpEnvironment(id) => self.delete_http_environment(id),
            ConfirmAction::DeleteMathSheet(id) => self.delete_math_sheet(id),
            ConfirmAction::OverwriteCommunityTheme {
                id, expected_sha, ..
            } => self.install_community_theme(&id, Some(expected_sha)),
            ConfirmAction::UninstallCommunityTheme {
                id, expected_sha, ..
            } => self.uninstall_community_theme(&id, Some(expected_sha)),
            ConfirmAction::MoveVault { target } => self.perform_vault_move(target),
        }
    }

    pub(crate) fn reveal_current_in_file_manager(&mut self) {
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Ok(Some(path)) = self.svc_vault(|v| Ok(v.snippet_absolute_path(snippet_id))) else {
            return;
        };
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg("-R").arg(&path).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .status()
        } else {
            Command::new("xdg-open")
                .arg(path.parent().unwrap_or(path.as_path()))
                .status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Revealed in file manager".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Reveal failed: {error}"),
        }
    }

    pub(crate) fn reload(&mut self) {
        if !self.flush_dirty_guarded() {
            self.status = "Reload postponed: unsaved changes are failing to save".into();
            return;
        }
        match self.svc_vault(|v| v.reload().map(|_| ())) {
            Ok(()) => {
                self.status = "Vault reloaded".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Reload failed: {error}"),
        }
    }
}
