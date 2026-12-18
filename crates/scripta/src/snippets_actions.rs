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
}
