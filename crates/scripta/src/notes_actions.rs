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


    pub(crate) fn set_note_inspector_tab(&mut self, tab: &str) {
        self.notes.inspector_tab = tab.to_string();
        self.notes.inspector_help_open = false;
        self.persist_ui();
    }

    pub(crate) fn set_note_editor_mode(&mut self, mode: NotesEditorMode) {
        self.notes.editor_mode = mode;
        self.sync_note_editor_blocks();
        self.persist_ui();
    }

    pub(crate) fn reveal_note_editor_position(&mut self, position: usize, tx: &mut Tx) {
        self.notes.editor_mode = NotesEditorMode::LivePreview;
        self.notes.mindmap_open = false;
        self.notes.presentation_open = false;
        let position = position.min(self.notes.editor.text.len());
        self.notes.editor.set_selection(position, position);
        tx.focus("note-editor", true);
    }

    pub(crate) fn set_note_sort_field(&mut self, sort: ContentSortField) {
        self.notes.sort = sort;
        self.refresh_note_visible();
    }

    pub(crate) fn set_note_sort_order(&mut self, order: ContentSortOrder) {
        self.notes.order = order;
        self.refresh_note_visible();
    }

    pub(crate) fn selected_note_obj(&self) -> Option<&Note> {
        self.selected_note.and_then(|id| self.notes_snap.note(id))
    }

    pub(crate) fn load_note_editor(&mut self) {
        self.refresh_snapshots();
        if let Some(note) = self.selected_note_obj().cloned() {
            self.notes.editor.replace_text(note.content);
            self.notes.name_edit.replace_text(note.name);
            let properties = if note.properties.is_empty() {
                String::new()
            } else {
                serde_yaml::to_string(&note.properties).unwrap_or_default()
            };
            self.notes.properties_edit.replace_text(properties);
        } else {
            self.notes.editor.replace_text("");
            self.notes.name_edit.replace_text("");
            self.notes.properties_edit.replace_text("");
        }
        self.notes.due_calendar_open = false;
        self.notes.link_hover = None;
        self.notes.link_hover_target = None;
        self.notes.link_hover_open_deadline = None;
        self.notes.link_hover_close_deadline = None;
        self.notes.link_hover_popup = false;
        self.sync_note_editor_blocks();
        self.notes.annotation_filter = "all".into();
        self.notes.dirty = false;
        self.notes.dirty_deadline = None;
    }

    pub(crate) fn presentation_step(&mut self, direction: i32) {
        let ids = self
            .notes.visible
            .iter()
            .map(|note| note.id)
            .collect::<Vec<_>>();
        let Some(current) = self
            .selected_note
            .and_then(|id| ids.iter().position(|candidate| *candidate == id))
        else {
            return;
        };
        let next = current as i32 + direction;
        if next >= 0 && (next as usize) < ids.len() {
            self.select_note(ids[next as usize]);
        }
    }

    pub(crate) fn flush_note_dirty_guarded(&mut self) -> bool {
        if self.notes.dirty {
            self.save_note_current();
        }
        !self.notes.dirty
    }

    pub(crate) fn select_note(&mut self, id: Id) {
        if !self.flush_note_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this note".into();
            return;
        }
        self.selected_note = Some(id);
        self.notes.link_occurrence_indexes.clear();
        self.notes.outline_collapsed.clear();
        self.notes.link_status_filter = "all".into();
        self.notes.link_space_filter = "all".into();
        self.selected_note_ids = vec![id];
        self.last_selected_note_id = Some(id);
        self.notes_view = NotesView::Workspace;
        self.load_note_editor();
        self.persist_ui();
    }

    pub(crate) fn select_note_click(&mut self, id: Id, tx: &mut Tx) {
        if !self.flush_note_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this note".into();
            return;
        }
        let mods = tx.mods();
        if mods.shift {
            let anchor = self
                .last_selected_note_id
                .or(self.selected_note)
                .unwrap_or(id);
            let start = self
                .notes.visible
                .iter()
                .position(|note| note.id == anchor)
                .unwrap_or_default();
            let end = self
                .notes.visible
                .iter()
                .position(|note| note.id == id)
                .unwrap_or(start);
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            self.selected_note_ids = self.notes.visible[start..=end]
                .iter()
                .map(|note| note.id)
                .collect();
        } else if mods.cmd {
            if self.selected_note_ids.contains(&id) {
                self.selected_note_ids.retain(|selected| *selected != id);
            } else {
                self.selected_note_ids.push(id);
            }
        } else {
            self.selected_note_ids = vec![id];
        }
        self.last_selected_note_id = Some(id);
        if self.selected_note_ids.is_empty() {
            self.selected_note = None;
            self.notes.editor.replace_text("");
            self.notes.name_edit.replace_text("");
            self.notes.properties_edit.replace_text("");
        } else {
            self.selected_note = Some(id);
            self.notes_view = NotesView::Workspace;
            self.load_note_editor();
        }
        self.persist_ui();
    }

    pub(crate) fn note_action_target_ids(&self, fallback: Id) -> Vec<Id> {
        if self.selected_note_ids.len() > 1 && self.selected_note_ids.contains(&fallback) {
            self.selected_note_ids.clone()
        } else {
            vec![fallback]
        }
    }

    pub(crate) fn move_note_selection(&mut self, delta: isize, tx: &mut Tx) {
        if self.notes.visible.is_empty() {
            return;
        }
        let current = self
            .selected_note
            .and_then(|selected| {
                self.notes.visible
                    .iter()
                    .position(|note| note.id == selected)
            })
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(self.notes.visible.len() - 1);
        let id = self.notes.visible[next].id;
        self.select_note(id);
        tx.scroll_into_view_in("note-rows", format!("note-{id}"));
    }

    pub(crate) fn select_note_library(&mut self, mode: NoteLibraryMode) {
        self.notes_view = NotesView::Workspace;
        self.notes.library_mode = mode;
        self.selected_note_folder = None;
        self.selected_note_folders.clear();
        self.last_selected_note_folder = None;
        self.selected_note_tag = None;
        self.refresh_note_visible();
        self.select_first_note_if_selection_missing();
    }

    pub(crate) fn select_note_folder(&mut self, id: Id) {
        self.notes_view = NotesView::Workspace;
        self.selected_note_folder = Some(id);
        self.selected_note_folders = vec![id];
        self.last_selected_note_folder = Some(id);
        self.selected_note_tag = None;
        self.notes.library_mode = NoteLibraryMode::All;
        self.refresh_note_visible();
        self.select_first_note_if_selection_missing();
    }

    /// Notes-space mirror of select_folder_click — upstream useNoteFolders
    /// has the same multi-selection model as useFolders.
    pub(crate) fn select_note_folder_click(&mut self, id: Id, tx: &mut Tx) {
        let mods = tx.mods();
        let flat = self.visible_note_folder_ids();
        if mods.shift {
            let anchor = self
                .last_selected_note_folder
                .or(self.selected_note_folder)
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
            self.selected_note_folders = flat[start..=end].to_vec();
        } else if mods.cmd {
            if self.selected_note_folders.contains(&id) {
                self.selected_note_folders
                    .retain(|selected| *selected != id);
            } else {
                self.selected_note_folders.push(id);
            }
            self.last_selected_note_folder = Some(id);
        } else {
            self.selected_note_folders = vec![id];
            self.last_selected_note_folder = Some(id);
        }
        if self.selected_note_folders.is_empty() {
            self.selected_note_folder = None;
            self.selected_note_folders.clear();
            self.last_selected_note_folder = None;
        } else {
            self.selected_note_folders.sort_by_key(|folder| {
                flat.iter()
                    .position(|id| id == folder)
                    .unwrap_or(usize::MAX)
            });
            self.selected_note_folder = self.selected_note_folders.first().copied();
        }
        self.notes_view = NotesView::Workspace;
        self.selected_note_tag = None;
        self.notes.library_mode = NoteLibraryMode::All;
        self.refresh_note_visible();
    }

    pub(crate) fn visible_note_folder_ids(&self) -> Vec<Id> {
        fn walk(notes: &scripta_core::NotesSnapshot, parent: Option<Id>, out: &mut Vec<Id>) {
            let mut folders = notes
                .folders()
                .iter()
                .filter(|folder| folder.parent_id == parent)
                .collect::<Vec<_>>();
            folders.sort_by_key(|folder| folder.order_index);
            for folder in folders {
                out.push(folder.id);
                if folder.is_open == 1 {
                    walk(notes, Some(folder.id), out);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.notes_snap, None, &mut out);
        out
    }

    pub(crate) fn backlink_lookup_items(&self) -> Vec<InternalLinkLookupItem> {
        internal_link_lookup_items(self)
            .into_iter()
            .filter(|item| item.kind != InternalLinkTargetKind::HttpRequest)
            .collect()
    }

    pub(crate) fn note_backlink_linkers(&self) -> Vec<NoteBacklinkLinker> {
        self.notes_snap
            .notes()
            .iter()
            .filter(|note| note.is_deleted == 0)
            .map(|note| NoteBacklinkLinker {
                id: note.id,
                folder_path: note_folder_path(&self.notes_snap, note.folder_id),
                content: note.content.clone(),
            })
            .collect()
    }

    pub(crate) fn persist_backlink_rewrites(&mut self, rewrites: BTreeMap<Id, String>) -> usize {
        let mut count = 0;
        for (id, content) in rewrites {
            match self.svc_notes(|v| v.update_note(
                id,
                NotePatch {
                    content: Some(content),
                    ..NotePatch::default()
                },
            )) {
                Ok(()) => count += 1,
                Err(error) => {
                    self.status = format!("Backlink rewrite failed for note {id}: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    break;
                }
            }
        }
        count
    }

    pub(crate) fn create_note_with_backlinks(
        &mut self,
        name: &str,
        folder_id: Option<Id>,
        tag_id: Option<Id>,
    ) -> scripta_core::Result<Id> {
        let pre_items = self.backlink_lookup_items();
        let pre_linkers = self.note_backlink_linkers();
        let id = self.svc_notes(|v| v.create_note(name, folder_id, tag_id))?;
        let post_items = self.backlink_lookup_items();
        let rewrites =
            promote_bare_backlinks_after_note_create(&pre_items, &post_items, &pre_linkers, id);
        self.persist_backlink_rewrites(rewrites);
        Ok(id)
    }

    pub(crate) fn update_note_with_backlinks(&mut self, id: Id, patch: NotePatch) -> scripta_core::Result<()> {
        let Some(current) = self.notes_snap.note(id).cloned() else {
            return self.svc_notes(|v| v.update_note(id, patch));
        };
        let name_changed = patch.name.as_deref().is_some_and(|name| {
            normalize_internal_link_lookup_key(name)
                != normalize_internal_link_lookup_key(&current.name)
        });
        let folder_changed = patch
            .folder_id
            .is_some_and(|folder_id| folder_id != current.folder_id);
        if !name_changed && !folder_changed {
            return self.svc_notes(|v| v.update_note(id, patch));
        }
        let pre_items = self.backlink_lookup_items();
        let pre_linkers = self.note_backlink_linkers();
        let previous_name = current.name.clone();
        let previous_folder_path = note_folder_path(&self.notes_snap, current.folder_id);
        self.svc_notes(|v| v.update_note(id, patch))?;
        let Some(updated) = self.notes_snap.note(id).cloned() else {
            return Ok(());
        };
        let post_items = self.backlink_lookup_items();
        let next_folder_path = note_folder_path(&self.notes_snap, updated.folder_id);
        let rewrites = rewrite_backlinks_after_note_update(
            &pre_items,
            &post_items,
            &pre_linkers,
            id,
            &previous_name,
            &updated.name,
            &previous_folder_path,
            &next_folder_path,
        );
        self.persist_backlink_rewrites(rewrites);
        Ok(())
    }

    pub(crate) fn update_note_folder_with_backlinks(
        &mut self,
        id: Id,
        patch: FolderPatch,
    ) -> scripta_core::Result<()> {
        let Some(current) = self
            .notes_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return self.svc_notes(|v| v.update_folder(id, patch));
        };
        let structural = patch
            .name
            .as_deref()
            .is_some_and(|name| name != current.name)
            || patch
                .parent_id
                .is_some_and(|parent_id| parent_id != current.parent_id);
        if !structural {
            return self.svc_notes(|v| v.update_folder(id, patch));
        }
        let pre_items = self.backlink_lookup_items();
        let pre_linkers = self.note_backlink_linkers();
        self.svc_notes(|v| v.update_folder(id, patch))?;
        let post_items = self.backlink_lookup_items();
        let rewrites = rewrite_backlinks_after_folder_update(&pre_items, &post_items, &pre_linkers);
        self.persist_backlink_rewrites(rewrites);
        Ok(())
    }

    pub(crate) fn move_note_to_folder(&mut self, note_id: Id, folder_id: Option<Id>) {
        match self.update_note_with_backlinks(
            note_id,
            NotePatch {
                folder_id: Some(folder_id),
                ..NotePatch::default()
            },
        ) {
            Ok(()) => {
                self.status = "Note moved".into();
                self.refresh_note_visible();
            }
            Err(error) => self.status = format!("Note move failed: {error}"),
        }
    }

    pub(crate) fn move_note_folders_relative(
        &mut self,
        ids: &[Id],
        target_id: Id,
        position: FolderDropPosition,
    ) {
        let Some(target) = self
            .notes_snap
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
        // Never move a folder into its own subtree: the parent chain would
        // cycle and tree walks would never terminate. Upstream disables such
        // drop targets during hover; treating the drop as a no-op is the
        // net-effect equivalent.
        let descendants_of = |root: Id| {
            let mut out = Vec::new();
            let mut stack = vec![root];
            while let Some(current) = stack.pop() {
                for child in self
                    .vault_snap
                    .folders()
                    .iter()
                    .filter(|folder| folder.parent_id == Some(current))
                {
                    out.push(child.id);
                    stack.push(child.id);
                }
            }
            out
        };
        if moving
            .iter()
            .any(|id| descendants_of(*id).contains(&target_id))
        {
            self.status = "Cannot move a folder into its own subfolder".into();
            return;
        }
        // Never move a folder into its own subtree: the parent chain would
        // cycle and tree walks would never terminate. Upstream disables such
        // drop targets during hover; treating the drop as a no-op is the
        // net-effect equivalent.
        let descendants_of = |root: Id| {
            let mut out = Vec::new();
            let mut stack = vec![root];
            while let Some(current) = stack.pop() {
                for child in self
                    .notes_snap
                    .folders()
                    .iter()
                    .filter(|folder| folder.parent_id == Some(current))
                {
                    out.push(child.id);
                    stack.push(child.id);
                }
            }
            out
        };
        if moving
            .iter()
            .any(|id| descendants_of(*id).contains(&target_id))
        {
            self.status = "Cannot move a folder into its own subfolder".into();
            return;
        }
        let destination_parent = match position {
            FolderDropPosition::Center => Some(target_id),
            FolderDropPosition::Before | FolderDropPosition::After => target.parent_id,
        };
        let mut ordered = self
            .notes_snap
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
                self.notes_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == *id)
                    .expect("dragged note folder exists")
                    .clone(),
            );
        }

        let mut moved = 0_usize;
        for (order_index, folder) in ordered.iter().enumerate() {
            let is_moving = moving.contains(&folder.id);
            if !is_moving && folder.order_index == order_index as u64 {
                continue;
            }
            match self.update_note_folder_with_backlinks(
                folder.id,
                FolderPatch {
                    parent_id: is_moving.then_some(destination_parent),
                    order_index: Some(order_index as u64),
                    ..FolderPatch::default()
                },
            ) {
                Ok(()) => {
                    if is_moving {
                        moved += 1;
                    }
                }
                Err(error) => self.status = format!("Note folder move failed: {error}"),
            }
        }
        if moved > 0 {
            self.status = if moved == 1 {
                "Note folder moved".into()
            } else {
                format!("{moved} note folders moved")
            };
            self.refresh_note_visible();
        }
    }

    pub(crate) fn rename_note_folder(&mut self, id: Id) {
        let name = self.folder_name_edit.text.trim().to_string();
        if name.is_empty() {
            self.editing_note_folder = None;
            return;
        }
        match self.update_note_folder_with_backlinks(
            id,
            FolderPatch {
                name: Some(name.clone()),
                ..FolderPatch::default()
            },
        ) {
            Ok(()) => {
                self.editing_note_folder = None;
                self.status = format!("Renamed note folder to {name}");
                self.refresh_note_visible();
            }
            Err(error) => self.status = format!("Rename note folder failed: {error}"),
        }
    }

    pub(crate) fn delete_note_folder(&mut self, id: Id) {
        match self.svc_notes(|v| v.delete_folder(id)) {
            Ok(()) => {
                if self.selected_note_folder == Some(id) {
                    self.selected_note_folder = None;
                    self.selected_note_folders.clear();
                    self.last_selected_note_folder = None;
                    self.notes.library_mode = NoteLibraryMode::All;
                }
                self.editing_note_folder = None;
                self.status = "Note folder deleted".into();
                self.refresh_note_visible();
            }
            Err(error) => self.status = format!("Delete note folder failed: {error}"),
        }
    }

    pub(crate) fn set_note_folder_icon(&mut self, id: Id, icon: Option<String>) {
        // upstream removes the stored image when a custom icon is replaced or cleared
        if let Some(folder) = self
            .notes_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
            && let Some(previous) = folder.icon.as_deref()
            && scripta_core::folder_icons::is_custom_value(previous)
            && icon.as_deref() != Some(previous)
        {
            scripta_core::folder_icons::remove_custom_folder_icon(
                &self.svc_notes(|v| Ok(v.notes_root().to_path_buf())).unwrap_or_default().join(&folder.path),
            );
        }
        match self.update_note_folder_with_backlinks(
            id,
            FolderPatch {
                icon: Some(icon),
                ..FolderPatch::default()
            },
        ) {
            Ok(()) => self.status = "Note folder icon updated".into(),
            Err(error) => self.status = format!("Folder icon update failed: {error}"),
        }
    }

    pub(crate) fn choose_note_folder_icon_image(&mut self, id: Id, tx: &mut Tx) {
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
                    .notes_snap
                    .folders()
                    .iter()
                    .find(|folder| folder.id == id)
                    .cloned()
                else {
                    return;
                };
                let dir = s.svc_notes(|v| Ok(v.notes_root().to_path_buf())).unwrap_or_default().join(&folder.path);
                match scripta_core::folder_icons::write_custom_folder_icon(&dir, &bytes) {
                    Ok(value) => s.set_note_folder_icon(id, Some(value)),
                    Err(error) => s.status = format!("Folder icon write failed: {error}"),
                }
            },
        );
    }

    pub(crate) fn select_note_tag(&mut self, id: Id) {
        self.notes_view = NotesView::Workspace;
        self.selected_note_tag = Some(id);
        self.selected_note_folder = None;
        self.selected_note_folders.clear();
        self.last_selected_note_folder = None;
        self.notes.library_mode = NoteLibraryMode::All;
        self.refresh_note_visible();
    }

    pub(crate) fn remove_note_tag(&mut self, note_id: Id, tag_id: Id) {
        let Some(note) = self.notes_snap.note(note_id).cloned() else {
            return;
        };
        let tags = note.tags.into_iter().filter(|id| *id != tag_id).collect();
        if let Err(error) = self.update_note_with_backlinks(
            note_id,
            NotePatch {
                tags: Some(tags),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Remove tag failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.refresh_note_visible();
        }
    }

    pub(crate) fn note_tag_suggestions(&self, note_id: Id) -> Vec<(Id, String)> {
        let query = self.notes.tag_edit.text.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let Some(note) = self.notes_snap.note(note_id) else {
            return Vec::new();
        };
        self.notes_snap
            .tags()
            .iter()
            .filter(|tag| !note.tags.contains(&tag.id))
            .filter(|tag| tag.name.to_lowercase().contains(&query))
            .map(|tag| (tag.id, tag.name.clone()))
            .collect()
    }

    pub(crate) fn move_note_tag_suggestion(&mut self, note_id: Id, delta: isize) {
        let len = self.note_tag_suggestions(note_id).len() as isize;
        if len == 0 {
            self.notes.tag_suggestion_index = -1;
            return;
        }
        self.notes.tag_suggestion_index = if delta > 0 {
            (self.notes.tag_suggestion_index + 1).rem_euclid(len)
        } else if self.notes.tag_suggestion_index <= 0 {
            len - 1
        } else {
            self.notes.tag_suggestion_index - 1
        };
    }

    pub(crate) fn add_tag_to_note(&mut self, note_id: Id, tag_id: Id) {
        let Some(note) = self.notes_snap.note(note_id).cloned() else {
            return;
        };
        if note.tags.contains(&tag_id) {
            self.notes.tag_edit.replace_text("");
            self.notes.tag_suggestions_open = false;
            self.notes.tag_suggestion_index = -1;
            self.status = "Tag is already attached to this note".into();
            return;
        }
        let mut tags = note.tags;
        tags.push(tag_id);
        match self.update_note_with_backlinks(
            note_id,
            NotePatch {
                tags: Some(tags),
                ..NotePatch::default()
            },
        ) {
            Ok(()) => {
                self.notes.tag_edit.replace_text("");
                self.notes.tag_suggestions_open = false;
                self.notes.tag_suggestion_index = -1;
                self.notes.tag_close_deadline = None;
                self.notes.tag_backspace_armed = false;
                self.notes.tag_warning_index = None;
                self.refresh_note_visible();
                self.status = "Tag added to note".into();
            }
            Err(error) => self.status = format!("Add tag failed: {error}"),
        }
    }

    pub(crate) fn choose_note_tag_suggestion(&mut self, note_id: Id) -> bool {
        if self.notes.tag_suggestion_index < 0 {
            return false;
        }
        let index = self.notes.tag_suggestion_index as usize;
        let Some((tag_id, _)) = self
            .note_tag_suggestions(note_id)
            .get(index)
            .map(|(id, _)| (*id, String::new()))
        else {
            return false;
        };
        self.add_tag_to_note(note_id, tag_id);
        true
    }

    pub(crate) fn arm_or_remove_last_note_tag(&mut self, note_id: Id) -> bool {
        if !self.notes.tag_edit.text.is_empty() {
            return false;
        }
        let Some(note) = self.notes_snap.note(note_id).cloned() else {
            return false;
        };
        if note.tags.is_empty() {
            return false;
        }
        let last_index = note.tags.len() - 1;
        if self.notes.tag_backspace_armed && self.notes.tag_warning_index == Some(last_index) {
            let tag_id = note.tags[last_index];
            self.notes.tag_backspace_armed = false;
            self.notes.tag_warning_index = None;
            self.remove_note_tag(note_id, tag_id);
        } else {
            self.notes.tag_backspace_armed = true;
            self.notes.tag_warning_index = Some(last_index);
        }
        true
    }

    pub(crate) fn submit_note_tag(&mut self, note_id: Id) {
        let name = self
            .notes.tag_edit
            .text
            .trim()
            .trim_start_matches('#')
            .to_string();
        if name.is_empty() {
            return;
        }
        let existing = self
            .notes_snap
            .tags()
            .iter()
            .find(|tag| tag.name.eq_ignore_ascii_case(&name))
            .map(|tag| tag.id);
        let tag_id = match existing {
            Some(id) => id,
            None => match self.svc_notes(|v| v.create_tag(&name)) {
                Ok(id) => id,
                Err(error) => {
                    self.status = format!("Create note tag failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
            },
        };
        self.add_tag_to_note(note_id, tag_id);
    }

    pub(crate) fn toggle_notes_dashboard_widget(&mut self, widget: &'static str) {
        let result = self.preferences.update(|preferences| match widget {
            "stats" => preferences.notes_dashboard_stats = !preferences.notes_dashboard_stats,
            "graph" => {
                preferences.notes_dashboard_graph_preview =
                    !preferences.notes_dashboard_graph_preview;
            }
            "activity" => {
                preferences.notes_dashboard_activity_heatmap =
                    !preferences.notes_dashboard_activity_heatmap;
            }
            "recent" => preferences.notes_dashboard_recent = !preferences.notes_dashboard_recent,
            _ => {
                preferences.notes_dashboard_top_linked = !preferences.notes_dashboard_top_linked;
            }
        });
        if let Err(error) = result {
            self.status = format!("Dashboard preference failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    pub(crate) fn update_note_link_picker(&mut self) {
        if !self.notes.editor_mode.editable() || self.active_space != Space::Notes {
            self.notes.link_picker_open = false;
            return;
        }
        let (start, end) = self.notes.editor.range();
        if start != end {
            self.notes.link_picker_open = false;
            return;
        }
        let open = note_link_picker_match(&self.notes.editor.text, end).is_some();
        self.notes.link_picker_open = open;
        if !open {
            self.notes.link_picker_index = 0;
        }
    }

    pub(crate) fn note_link_picker_state(&self) -> Option<(String, Vec<NoteLinkPickerItem>)> {
        if !self.notes.link_picker_open {
            return None;
        }
        let (_, end) = self.notes.editor.range();
        let (_, _, query) = note_link_picker_match(&self.notes.editor.text, end)?;
        Some((query.clone(), note_link_items(self, &query)))
    }

    pub(crate) fn choose_note_link_picker_item(&mut self, index: usize, tx: &mut Tx) {
        let Some((_, items)) = self.note_link_picker_state() else {
            return;
        };
        let Some(item) = items.get(index) else {
            return;
        };
        let (_, end) = self.notes.editor.range();
        let Some((from, to, _)) = note_link_picker_match(&self.notes.editor.text, end) else {
            self.notes.link_picker_open = false;
            return;
        };
        let insert = note_link_insert_text(item, &items);
        self.notes.editor.set_selection(from, to);
        self.notes.editor.insert(&insert);
        self.notes.link_picker_open = false;
        self.notes.link_picker_index = 0;
        self.mark_note_dirty(tx);
    }

    pub(crate) fn set_note_favorite_for(&mut self, ids: &[Id], favorite: bool) {
        let mut failed = None;
        for id in ids {
            if let Err(error) = self.update_note_with_backlinks(
                *id,
                NotePatch {
                    is_favorites: Some(u8::from(favorite)),
                    ..NotePatch::default()
                },
            ) {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Favorite failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.refresh_note_visible();
        }
    }

    pub(crate) fn delete_notes_permanently(&mut self, ids: &[Id]) {
        let mut failed = None;
        for id in ids {
            if let Err(error) = self.svc_notes(|v| v.delete_note_permanently(*id)) {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Delete note failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.selected_note_ids
                .retain(|selected| !ids.contains(selected));
            if self
                .selected_note
                .is_some_and(|selected| ids.contains(&selected))
            {
                self.selected_note = None;
            }
            self.refresh_note_visible();
        }
    }

    pub(crate) fn update_note_task_property(&mut self, id: Id, key: &str, value: Option<&str>) {
        let Some(note) = self.notes_snap.note(id).cloned() else {
            return;
        };
        let mut properties = note.properties;
        properties.insert("type".into(), serde_yaml::Value::String("task".into()));
        if let Some(value) = value {
            properties.insert(
                key.into(),
                serde_yaml::Value::String(value.trim().to_string()),
            );
        } else {
            properties.remove(key);
        }
        if let Err(error) = self.update_note_with_backlinks(
            id,
            NotePatch {
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Task update failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.refresh_note_visible();
            self.sync_note_properties_editor(id);
        }
    }

    pub(crate) fn set_note_task_status(&mut self, id: Id, status: &'static str) {
        self.update_note_task_property(id, "status", Some(status));
    }

    pub(crate) fn set_note_task_priority(&mut self, id: Id, priority: Option<&'static str>) {
        self.update_note_task_property(id, "priority", priority);
    }

    pub(crate) fn set_note_due_calendar_month(&mut self, year: i32, month0: u32) {
        self.notes.due_calendar_month = NaiveDate::from_ymd_opt(year, month0 + 1, 1);
    }

    pub(crate) fn choose_note_due_date(&mut self, id: Id, date: NaiveDate) {
        let value = date.format("%Y-%m-%d").to_string();
        self.update_note_task_property(id, "due", Some(&value));
        self.notes.due_calendar_open = false;
    }

    pub(crate) fn reveal_note_in_file_manager(&mut self, id: Id) {
        let Ok(Some(path)) = self.svc_notes(|v| Ok(v.note_absolute_path(id))) else {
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

    pub(crate) fn reveal_note_folder_in_file_manager(&mut self, id: Id) {
        let Some(folder) = self
            .notes_snap
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .cloned()
        else {
            return;
        };
        let path = self.svc_notes(|v| Ok(v.notes_root().to_path_buf())).unwrap_or_default().join(folder.path);
        let result = if cfg!(target_os = "macos") {
            Command::new("open").arg("-R").arg(&path).status()
        } else if cfg!(target_os = "windows") {
            Command::new("explorer")
                .arg(format!("/select,{}", path.display()))
                .status()
        } else {
            Command::new("xdg-open").arg(&path).status()
        };
        match result {
            Ok(status) if status.success() => self.status = "Revealed in file manager".into(),
            Ok(status) => self.status = format!("File manager exited with {status}"),
            Err(error) => self.status = format!("Reveal failed: {error}"),
        }
    }

    pub(crate) fn set_notes_editor_line_height(&mut self, value: f32) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_line_height = value;
        });
    }

    pub(crate) fn toggle_notes_editor_limit_width(&mut self) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_limit_width = !preferences.notes_editor_limit_width;
        });
    }

    pub(crate) fn toggle_notes_editor_wrap_tables(&mut self) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_wrap_tables = !preferences.notes_editor_wrap_tables;
        });
    }

    pub(crate) fn toggle_notes_editor_line_numbers(&mut self) {
        self.update_preferences(|preferences| {
            preferences.notes_editor_line_numbers = !preferences.notes_editor_line_numbers;
        });
    }


    /// See [`State::svc_vault`].
    pub(crate) fn svc_notes<T>(
        &mut self,
        action: impl FnOnce(&mut NotesVault) -> scripta_core::Result<T>,
    ) -> scripta_core::Result<T> {
        let service = self.service();
        let result = service.with_notes(action);
        self.refresh_snapshots();
        result
    }

    pub(crate) fn refresh_note_visible(&mut self) {
        self.refresh_snapshots();
        let search = self.notes.query.text.trim().to_string();
        let mut query = NoteQuery {
            search: (!search.is_empty()).then_some(search),
            tag_id: self.selected_note_tag,
            is_deleted: Some(0),
            sort: Some(self.notes.sort),
            order: Some(self.notes.order),
            ..NoteQuery::default()
        };
        if self.selected_note_folder.is_some() {
            query.folder_id = self.selected_note_folder;
            if self.notes_hide_completed_tasks_in_folder {
                query.hide_completed_tasks = Some(1);
            }
        } else {
            match self.notes.library_mode {
                NoteLibraryMode::None => {}
                NoteLibraryMode::Inbox => query.is_inbox = Some(true),
                NoteLibraryMode::Favorites => query.is_favorites = Some(1),
                NoteLibraryMode::All => {}
                NoteLibraryMode::Trash => {
                    query.is_deleted = Some(1);
                    query.is_inbox = None;
                }
                NoteLibraryMode::Tasks => query.property_type = Some("task".into()),
                NoteLibraryMode::Today => {
                    query.property_type = Some("task".into());
                    query.property_due = Some("today".into());
                    query.property_status_not = Some("done".into());
                }
                NoteLibraryMode::Upcoming => {
                    query.property_type = Some("task".into());
                    query.property_due = Some("upcoming".into());
                    query.property_status_not = Some("done".into());
                }
                NoteLibraryMode::Completed => {
                    query.property_type = Some("task".into());
                    query.property_status = Some("done".into());
                }
            }
        }
        self.notes.visible = self.svc_notes(|v| Ok(v.search(&query))).unwrap_or_default();
        self.selected_note_ids
            .retain(|id| self.notes.visible.iter().any(|note| note.id == *id));
        if self
            .selected_note
            .is_none_or(|id| !self.notes.visible.iter().any(|note| note.id == id))
        {
            let guard_dirty = self.notes.dirty && self.selected_note.is_some();
            if !guard_dirty {
                self.selected_note = self.notes.visible.first().map(|note| note.id);
                self.selected_note_ids = self.selected_note.into_iter().collect();
                self.last_selected_note_id = self.selected_note;
                self.load_note_editor();
            }
            // Same refresh guard as snippets: a filtered-out note selection is
            // kept while unsaved edits exist rather than dropping the buffer.
        }
        self.persist_ui();
    }

    /// upstream selectFirstNote — entering a folder or library filter loads the
    /// list and selects its first note; a selection that is already valid inside
    /// the list is kept (upstream selectFirstNoteIfCurrentSelectionIsMissing).
    pub(crate) fn select_first_note_if_selection_missing(&mut self) {
        let selection_valid = self
            .selected_note
            .is_some_and(|id| self.notes.visible.iter().any(|note| note.id == id));
        if selection_valid {
            return;
        }
        let Some(first) = self.notes.visible.first().map(|note| note.id) else {
            return;
        };
        if self.flush_note_dirty_guarded() {
            self.selected_note = Some(first);
            self.selected_note_ids = vec![first];
            self.last_selected_note_id = Some(first);
            self.load_note_editor();
        }
    }

    pub(crate) fn show_all_notes_dashboard_widgets(&mut self) {
        let result = self.preferences.update(|preferences| {
            preferences.notes_dashboard_stats = true;
            preferences.notes_dashboard_graph_preview = true;
            preferences.notes_dashboard_activity_heatmap = true;
            preferences.notes_dashboard_recent = true;
            preferences.notes_dashboard_top_linked = true;
        });
        if let Err(error) = result {
            self.status = format!("Dashboard preference failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
    }

    pub(crate) fn paste_note_image(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        if content.has_plain() {
            return false;
        }
        let Some(image) = content.image() else {
            return false;
        };
        if self.selected_note.is_none() {
            return false;
        }
        match write_notes_asset_png(&self.svc_notes(|v| Ok(v.notes_root().to_path_buf())).unwrap_or_default(), image.png()) {
            Ok(url) => {
                self.notes.editor.insert(&format!("![image]({url})"));
                self.mark_note_dirty(tx);
                self.status = "Inserted notes image".into();
                true
            }
            Err(error) => {
                self.status = format!("Image insert failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                true
            }
        }
    }

    pub(crate) fn save_note_current(&mut self) {
        let Some(id) = self.selected_note else {
            self.notes.dirty = false;
            self.notes.dirty_deadline = None;
            return;
        };
        let name = self.notes.name_edit.text.trim().to_string();
        let content = self.notes.editor.text.clone();
        let properties_text = self.notes.properties_edit.text.trim();
        let properties = if properties_text.is_empty() {
            BTreeMap::new()
        } else {
            match serde_yaml::from_str::<BTreeMap<String, serde_yaml::Value>>(properties_text) {
                Ok(properties) => properties,
                Err(error) => {
                    self.status = format!("Note properties invalid: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
            }
        };
        match self.update_note_with_backlinks(
            id,
            NotePatch {
                name: (!name.is_empty()).then_some(name),
                content: Some(content),
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            Ok(()) => {
                self.notes.dirty = false;
                self.notes.dirty_deadline = None;
                self.status = "Note saved".into();
                self.refresh_note_visible();
            }
            Err(error) => {
                self.status = format!("Note save failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    pub(crate) fn mark_note_dirty(&mut self, tx: &mut Tx) {
        self.sync_note_editor_blocks();
        self.notes.dirty = true;
        let deadline = tx.clock() + 0.5;
        self.notes.dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    pub(crate) fn new_note(&mut self) {
        let folder = self.selected_note_folder;
        match self.create_note_with_backlinks("Untitled note", folder, None) {
            Ok(id) => {
                if folder.is_none()
                    && self.selected_note_tag.is_none()
                    && matches!(
                        self.notes.library_mode,
                        NoteLibraryMode::Tasks
                            | NoteLibraryMode::Today
                            | NoteLibraryMode::Upcoming
                            | NoteLibraryMode::Completed
                    )
                {
                    self.notes.library_mode = NoteLibraryMode::All;
                }
                self.refresh_note_visible();
                self.select_note(id);
                self.notes.editor_mode = NotesEditorMode::LivePreview;
                self.status = "Note created".into();
                self.donation_created("notes");
            }
            Err(error) => self.status = format!("Create note failed: {error}"),
        }
    }

    pub(crate) fn new_task(&mut self) {
        let folder = self.selected_note_folder;
        match self.create_note_with_backlinks("Untitled task", folder, None) {
            Ok(id) => {
                let properties = std::collections::BTreeMap::from([
                    (
                        "type".to_string(),
                        serde_yaml::Value::String("task".to_string()),
                    ),
                    (
                        "status".to_string(),
                        serde_yaml::Value::String("todo".to_string()),
                    ),
                ]);
                if let Err(error) = self.update_note_with_backlinks(
                    id,
                    NotePatch {
                        properties: Some(properties),
                        ..NotePatch::default()
                    },
                ) {
                    self.status = format!("Create task failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
                if folder.is_none()
                    && self.selected_note_tag.is_none()
                    && matches!(
                        self.notes.library_mode,
                        NoteLibraryMode::Favorites
                            | NoteLibraryMode::Trash
                            | NoteLibraryMode::Today
                            | NoteLibraryMode::Upcoming
                            | NoteLibraryMode::Completed
                    )
                {
                    self.notes.library_mode = NoteLibraryMode::Tasks;
                }
                self.refresh_note_visible();
                self.select_note(id);
                self.notes.editor_mode = NotesEditorMode::LivePreview;
                self.status = "Task created".into();
            }
            Err(error) => self.status = format!("Create task failed: {error}"),
        }
    }

    pub(crate) fn new_note_by_selected_kind(&mut self) {
        if self.notes.create_task {
            self.new_task();
        } else {
            self.new_note();
        }
    }

    pub(crate) fn cleanup_completed_tasks(&mut self) {
        let entries = self
            .notes_snap
            .notes()
            .iter()
            .filter(|note| {
                note.is_deleted == 0
                    && note.properties.get("type").and_then(|value| value.as_str()) == Some("task")
                    && note
                        .properties
                        .get("status")
                        .and_then(|value| value.as_str())
                        == Some("done")
            })
            .map(|note| TaskCleanupReceiptEntry {
                id: note.id,
                folder_id: note.folder_id,
                undone: false,
            })
            .collect::<Vec<_>>();
        match self.svc_notes(|v| v.cleanup_completed_tasks()) {
            Ok(count) => {
                self.task_cleanup_receipt = entries;
                let now = app_now_ms();
                if let Err(error) = self.preferences.update(|preferences| {
                    preferences.notes_last_tasks_cleanup_at = now;
                }) {
                    self.status = format!("Cleanup timestamp save failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                }
                self.refresh_note_visible();
                self.status = if count == 1 {
                    "Moved 1 completed task to trash".into()
                } else {
                    format!("Moved {count} completed tasks to trash")
                };
            }
            Err(error) => self.status = format!("Task cleanup failed: {error}"),
        }
    }

    pub(crate) fn run_tasks_auto_cleanup_if_due(&mut self) -> bool {
        let preferences = self.preferences.preferences();
        let Some(interval) =
            tasks_auto_cleanup_interval_ms(&preferences.tasks_auto_cleanup_completed)
        else {
            return false;
        };
        let now = app_now_ms();
        if now.saturating_sub(preferences.notes_last_tasks_cleanup_at) < interval {
            return false;
        }
        let mut cleanup_failed = None;
        let count = match self.svc_notes(|v| v.cleanup_completed_tasks()) {
            Ok(count) => count,
            Err(error) => {
                cleanup_failed = Some(error);
                0
            }
        };
        let mut timestamp_failed = None;
        if let Err(error) = self.preferences.update(|preferences| {
            preferences.notes_last_tasks_cleanup_at = now;
        }) {
            timestamp_failed = Some(error);
        }
        if let Some(ref error) = cleanup_failed {
            self.status = format!("Auto task cleanup failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else if let Some(ref error) = timestamp_failed {
            self.status = format!("Auto cleanup timestamp save failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else if count > 0 {
            self.status = if count == 1 {
                "Auto cleanup moved 1 completed task to trash".into()
            } else {
                format!("Auto cleanup moved {count} completed tasks to trash")
            };
        }
        if count > 0 || cleanup_failed.is_some() || timestamp_failed.is_some() {
            self.refresh_note_visible();
            return true;
        }
        false
    }

    pub(crate) fn undo_task_cleanup(&mut self) {
        if self.task_cleanup_receipt.is_empty() {
            self.status = "No task cleanup to undo".into();
            return;
        }
        let entries = self.task_cleanup_receipt.clone();
        let mut restored = 0usize;
        let mut conflicts = 0usize;
        for entry in entries {
            if entry.undone {
                continue;
            }
            let valid = self.notes_snap.note(entry.id).is_some_and(|note| {
                note.is_deleted == 1
                    && note.folder_id.is_none()
                    && entry.folder_id.is_none_or(|folder| {
                        self.notes_snap
                            .folders()
                            .iter()
                            .any(|candidate| candidate.id == folder)
                    })
                    && !self.notes_snap.notes().iter().any(|other| {
                        other.id != entry.id
                            && other.is_deleted == 0
                            && other.folder_id == entry.folder_id
                            && other.name.eq_ignore_ascii_case(&note.name)
                    })
            });
            if !valid {
                conflicts += 1;
                continue;
            }
            let result = self.svc_notes(|v| v.restore_note(entry.id)).and_then(|()| {
                if let Some(folder) = entry.folder_id {
                    self.update_note_with_backlinks(
                        entry.id,
                        NotePatch {
                            folder_id: Some(Some(folder)),
                            ..NotePatch::default()
                        },
                    )
                } else {
                    Ok(())
                }
            });
            if result.is_ok() {
                restored += 1;
                if let Some(receipt) = self
                    .task_cleanup_receipt
                    .iter_mut()
                    .find(|receipt| receipt.id == entry.id)
                {
                    receipt.undone = true;
                }
            } else {
                conflicts += 1;
            }
        }
        self.task_cleanup_receipt.retain(|entry| !entry.undone);
        self.refresh_note_visible();
        self.status = if conflicts == 0 {
            format!("Restored {restored} cleaned-up tasks")
        } else {
            format!("Restored {restored} cleaned-up tasks; {conflicts} conflicts")
        };
    }

    pub(crate) fn empty_note_trash(&mut self) {
        match self.svc_notes(|v| v.empty_trash()) {
            Ok(count) => {
                self.selected_note_ids
                    .retain(|id| self.notes_snap.note(*id).is_some());
                if self
                    .selected_note
                    .is_some_and(|id| self.notes_snap.note(id).is_none())
                {
                    self.selected_note = None;
                }
                self.refresh_note_visible();
                self.status = if count == 1 {
                    "Permanently deleted 1 note".into()
                } else {
                    format!("Permanently deleted {count} notes")
                };
            }
            Err(error) => self.status = format!("Empty note trash failed: {error}"),
        }
    }

    pub(crate) fn trash_or_restore_notes(&mut self, ids: &[Id], trash: bool) {
        let mut failed = None;
        for id in ids {
            let result = if trash {
                self.svc_notes(|v| v.trash_note(*id))
            } else {
                self.svc_notes(|v| v.restore_note(*id))
            };
            if let Err(error) = result {
                failed = Some(error);
                break;
            }
        }
        if let Some(error) = failed {
            self.status = format!("Note move failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.selected_note_ids
                .retain(|selected| !ids.contains(selected));
            if self
                .selected_note
                .is_some_and(|selected| ids.contains(&selected))
            {
                self.selected_note = None;
            }
            self.refresh_note_visible();
        }
    }

    pub(crate) fn duplicate_note(&mut self, id: Id) {
        let Some(note) = self.notes_snap.note(id).cloned() else {
            return;
        };
        let mut name = format!("{} copy", note.name);
        while self.notes_snap.notes().iter().any(|candidate| {
            candidate.folder_id == note.folder_id && candidate.name.eq_ignore_ascii_case(&name)
        }) {
            name.push_str(" copy");
        }
        match self.create_note_with_backlinks(&name, note.folder_id, note.tags.first().copied()) {
            Ok(new_id) => {
                let result = self.update_note_with_backlinks(
                    new_id,
                    NotePatch {
                        description: Some(note.description.clone()),
                        tags: Some(note.tags.clone()),
                        is_favorites: Some(note.is_favorites),
                        content: Some(note.content.clone()),
                        properties: Some(note.properties.clone()),
                        ..NotePatch::default()
                    },
                );
                if let Err(error) = result {
                    self.status = format!("Duplicate note failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
                self.refresh_note_visible();
                self.select_note(new_id);
                self.status = "Note duplicated".into();
            }
            Err(error) => self.status = format!("Duplicate note failed: {error}"),
        }
    }

    pub(crate) fn sync_note_properties_editor(&mut self, id: Id) {
        if let Some(note) = self.notes_snap.note(id) {
            let properties = if note.properties.is_empty() {
                String::new()
            } else {
                serde_yaml::to_string(&note.properties).unwrap_or_default()
            };
            self.notes.properties_edit.replace_text(properties);
        }
    }

    pub(crate) fn toggle_note_task_done(&mut self, id: Id) {
        let done = self
            .notes_snap
            .note(id)
            .and_then(|note| note.properties.get("status"))
            .and_then(|value| value.as_str())
            == Some("done");
        self.update_note_task_property(id, "status", Some(if done { "todo" } else { "done" }));
    }

    pub(crate) fn open_note_due_calendar(&mut self, id: Id) {
        let due = self
            .notes_snap
            .note(id)
            .and_then(|note| note.properties.get("due"))
            .and_then(|value| value.as_str())
            .and_then(|value| NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok());
        let base = due.unwrap_or_else(|| Local::now().date_naive());
        self.notes.due_calendar_month = NaiveDate::from_ymd_opt(base.year(), base.month(), 1);
        self.notes.due_calendar_open = true;
    }

    pub(crate) fn shift_note_due_calendar_month(&mut self, delta: i32) {
        let current = self
            .notes.due_calendar_month
            .unwrap_or_else(|| Local::now().date_naive());
        let month_index = current.year() * 12 + current.month0() as i32 + delta;
        let year = month_index.div_euclid(12);
        let month0 = month_index.rem_euclid(12) as u32;
        self.set_note_due_calendar_month(year, month0);
    }

    pub(crate) fn clear_note_due_date(&mut self, id: Id) {
        self.update_note_task_property(id, "due", None);
        self.notes.due_calendar_open = false;
    }

    pub(crate) fn convert_note_task(&mut self, id: Id, task: bool) {
        let Some(note) = self.notes_snap.note(id).cloned() else {
            return;
        };
        let mut properties = note.properties;
        if task {
            properties.insert("type".into(), serde_yaml::Value::String("task".into()));
            properties.insert("status".into(), serde_yaml::Value::String("todo".into()));
        } else {
            properties.remove("type");
            properties.remove("status");
            properties.remove("priority");
            properties.remove("due");
        }
        if let Err(error) = self.update_note_with_backlinks(
            id,
            NotePatch {
                properties: Some(properties),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Convert note failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        } else {
            self.refresh_note_visible();
            if self.selected_note == Some(id) {
                self.load_note_editor();
            }
        }
    }

    pub(crate) fn export_note(&mut self, id: Id, format: &'static str, tx: &mut Tx) {
        if self.selected_note == Some(id) && self.notes.dirty {
            self.save_note_current();
            if self.notes.dirty {
                return;
            }
        }
        let Some(note) = self.notes_snap.note(id).cloned() else {
            return;
        };
        let diagrams = note_export_diagram_previews(std::iter::once(note.content.as_str()));
        let warnings = self
            .service()
            .with_notes(|v| {
                Ok(scripta_core::note_export_warnings(
                    &note.content,
                    v,
                    Some(&self.drawings),
                    Some(&diagrams),
                ))
            })
            .unwrap_or_default();
        let html = self
            .service()
            .with_notes(|v| {
                Ok(scripta_core::note_html_document_with_previews(
                    &note.name,
                    &note.content,
                    v,
                    Some(&self.drawings),
                    Some(&diagrams),
                ))
            })
            .unwrap_or_default();
        let safe_name = note
            .name
            .chars()
            .map(|ch| {
                if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.') {
                    ch
                } else {
                    '-'
                }
            })
            .collect::<String>()
            .trim()
            .to_string();
        let mut options =
            FileDialogOptions::default().filter(format.to_uppercase().as_str(), &[format]);
        options.title = format!("Export note as {}", format.to_uppercase());
        options.file_name = Some(format!(
            "{}.{format}",
            if safe_name.is_empty() {
                "note"
            } else {
                &safe_name
            }
        ));
        tx.save_file(options, move |s: &mut State, result, _| {
            let Ok(Some(path)) = result else {
                if let Err(error) = result {
                    s.status = format!("Note export failed: {error}");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                }
                return;
            };
            let write_result = if format == "pdf" {
                scripta_core::note_pdf_bytes(&html).and_then(|pdf| {
                    std::fs::write(&path, pdf)
                        .map_err(|_| scripta_core::CoreError::InvalidInput("PDF write failed"))
                })
            } else {
                std::fs::write(&path, html.as_bytes())
                    .map_err(|_| scripta_core::CoreError::InvalidInput("HTML write failed"))
            };
            match write_result {
                Ok(()) => {
                    s.status = format!("Note exported to {}", path.display());
                    if !warnings.is_empty() {
                        s.toast(
                            ToastKind::Warning,
                            format!("Export saved with limitations: {}", warnings.details()),
                        );
                    }
                }
                Err(error) => {
                    s.status = format!("Note export failed: {error}");
                    let toast_message = s.status.clone();
                    s.toast(ToastKind::Error, toast_message);
                }
            }
        });
    }

    pub(crate) fn schedule_note_link_preview_open(&mut self, clock: f64, tx: &mut Tx) {
        self.notes.link_hover_open_deadline = Some(clock + 0.3);
        tx.wake_after_key(
            NOTE_LINK_PREVIEW_OPEN_WAKE,
            std::time::Duration::from_millis(300),
        );
    }

    pub(crate) fn schedule_note_link_preview_close(&mut self, clock: f64, tx: &mut Tx) {
        self.notes.link_hover_close_deadline = Some(clock + 0.3);
        tx.wake_after_key(
            NOTE_LINK_PREVIEW_CLOSE_WAKE,
            std::time::Duration::from_millis(300),
        );
    }

    pub(crate) fn dismiss_note_link_preview(&mut self, tx: &mut Tx) {
        self.notes.link_hover = None;
        self.notes.link_hover_target = None;
        self.notes.link_hover_open_deadline = None;
        self.notes.link_hover_close_deadline = None;
        tx.cancel_wake(NOTE_LINK_PREVIEW_OPEN_WAKE);
        tx.cancel_wake(NOTE_LINK_PREVIEW_CLOSE_WAKE);
    }

    pub(crate) fn rewrite_planned_internal_link(
        content: &str,
        kind: &str,
        name: &str,
        replacement: &str,
    ) -> Option<String> {
        let planned = format!("masscode:planned:{kind}");
        let link = find_internal_links(content).into_iter().find(|link| {
            link.target == planned
                && if name.is_empty() {
                    link.alias.is_none()
                } else {
                    link.alias.as_deref().unwrap_or(&link.target) == name
                }
        })?;
        let mut next = String::with_capacity(content.len() + replacement.len());
        next.push_str(&content[..link.from]);
        next.push_str(replacement);
        next.push_str(&content[link.to..]);
        Some(next)
    }

    pub(crate) fn activate_planned_internal_link(&mut self, kind: &str, encoded_name: &str, tx: &mut Tx) {
        let Some(source_id) = self.selected_note else {
            self.status = "Planned link source is no longer selected".into();
            return;
        };
        if self.notes.dirty {
            self.save_note_current();
        }
        let Some(source) = self.notes_snap.note(source_id).cloned() else {
            self.status = "Planned link source is missing".into();
            return;
        };
        let requested_name = decode_note_link_text(encoded_name);
        let target_kind = match kind {
            "snippet" => InternalLinkTargetKind::Snippet,
            "http-request" => InternalLinkTargetKind::HttpRequest,
            _ => InternalLinkTargetKind::Note,
        };
        let kind_name = match target_kind {
            InternalLinkTargetKind::Note => "note",
            InternalLinkTargetKind::Snippet => "snippet",
            InternalLinkTargetKind::HttpRequest => "http-request",
        };
        let planned = format!("masscode:planned:{kind_name}");
        let source_has_link = find_internal_links(&source.content)
            .into_iter()
            .any(|link| {
                link.target == planned
                    && if requested_name.is_empty() {
                        link.alias.is_none()
                    } else {
                        link.alias.as_deref().unwrap_or(&link.target) == requested_name
                    }
            });
        if !source_has_link {
            self.status = "Planned link source changed before activation".into();
            return;
        }
        let fallback = match target_kind {
            InternalLinkTargetKind::Note => "Untitled note",
            InternalLinkTargetKind::Snippet => "Untitled snippet",
            InternalLinkTargetKind::HttpRequest => "Untitled request",
        };
        let http_folder_id = if target_kind == InternalLinkTargetKind::HttpRequest {
            match self.ensure_planned_http_collection() {
                Ok(id) => Some(id),
                Err(error) => {
                    self.status = format!("Planned HTTP collection failed: {error}");
                    let toast_message = self.status.clone();
                    self.toast(ToastKind::Error, toast_message);
                    return;
                }
            }
        } else {
            None
        };
        let name = self.unique_inbox_name(&requested_name, fallback, target_kind, http_folder_id);
        let created = match target_kind {
            InternalLinkTargetKind::Note => self.create_note_with_backlinks(&name, None, None),
            InternalLinkTargetKind::Snippet => {
                self.svc_vault(|v| v.create_snippet(&name, None, None)).and_then(|id| {
                    self.svc_vault(|v| v.create_fragment(
                        id,
                        NewFragment {
                            label: "Fragment 1".into(),
                            language: "plain_text".into(),
                            value: String::new(),
                        },
                    ))?;
                    Ok(id)
                })
            }
            InternalLinkTargetKind::HttpRequest => self.svc_http(|v| v.create_request(&name, http_folder_id)),
        };
        let id = match created {
            Ok(id) => id,
            Err(error) => {
                self.status = format!("Planned link creation failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        };
        let replacement = format!("[[{kind_name}:{id}]]");
        if let Some(content) = Self::rewrite_planned_internal_link(
            &source.content,
            kind_name,
            &requested_name,
            &replacement,
        ) && let Err(error) = self.update_note_with_backlinks(
            source_id,
            NotePatch {
                content: Some(content),
                ..NotePatch::default()
            },
        ) {
            self.status = format!("Created {name}, but link rewrite failed: {error}");
            let toast_message = self.status.clone();
            self.toast(ToastKind::Error, toast_message);
        }
        match target_kind {
            InternalLinkTargetKind::Note => {
                self.refresh_note_visible();
                self.select_note(id);
                tx.focus_when_shown("note-title", false);
                let len = self.notes.name_edit.text.len();
                self.notes.name_edit.set_selection(0, len);
            }
            InternalLinkTargetKind::Snippet => {
                self.refresh_visible();
                self.active_space = Space::Code;
                self.select_snippet(id);
                tx.focus_when_shown("snippet-name", false);
                let len = self.name_edit.text.len();
                self.name_edit.set_selection(0, len);
            }
            InternalLinkTargetKind::HttpRequest => {
                self.active_space = Space::Http;
                self.select_http_request(id);
                tx.focus_when_shown("http-name-editor", false);
                let len = self.http.name_edit.text.len();
                self.http.name_edit.set_selection(0, len);
            }
        }
        self.status = format!("Created planned {kind_name} {name}");
    }

    pub(crate) fn open_internal_url(&mut self, url: &str, tx: &mut Tx) {
        if let Some(planned) = url.strip_prefix("masscode-planned:") {
            if let Some((kind, encoded)) = planned.split_once(':') {
                self.activate_planned_internal_link(kind, encoded, tx);
            }
        } else if url.starts_with("masscode-note:missing:") {
            self.status = "Internal link target does not exist".into();
        } else if let Some(id) = url
            .strip_prefix("masscode-snippet:")
            .and_then(|id| id.parse::<Id>().ok())
        {
            self.active_space = Space::Code;
            self.select_snippet(id);
        } else if let Some(id) = url
            .strip_prefix("masscode-http:")
            .and_then(|id| id.parse::<Id>().ok())
        {
            self.active_space = Space::Http;
            self.select_http_request(id);
        } else if let Some(id) = url
            .strip_prefix("masscode-note:")
            .and_then(|id| id.parse::<Id>().ok())
        {
            self.select_note(id);
        } else if url.starts_with("https://")
            || url.starts_with("http://")
            || url.starts_with("mailto:")
        {
            if let Err(error) = tx.open_url(url) {
                self.status = format!("Could not open link: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
            }
        }
    }

    pub(crate) fn sync_note_editor_blocks(&mut self) {
        if self.notes.outline_content != self.notes.editor.text {
            self.notes.outline_collapsed = remap_collapsed_note_headings(
                &self.notes.outline_content,
                &self.notes.editor.text,
                &self.notes.outline_collapsed,
            );
            self.notes.outline_content = self.notes.editor.text.clone();
        }
        let lines = 1 + self
            .notes.editor
            .text
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        let block = if self.notes.editor_mode == NotesEditorMode::Raw {
            Block::Code
        } else {
            Block::Paragraph
        };
        if self.notes.editor.blocks().len() != lines
            || self
                .notes.editor
                .blocks()
                .iter()
                .any(|existing| *existing != block)
        {
            self.notes.editor.set_blocks(vec![block; lines]);
        }
    }

    pub(crate) fn save_notes_editor_settings(&mut self) {
        let font_size = self
            .settings_notes_font_size_edit
            .text
            .trim()
            .parse::<f32>()
            .ok()
            .map(|value| value.max(1.0));
        let indent_size = self
            .settings_notes_indent_size_edit
            .text
            .trim()
            .parse::<u32>()
            .ok()
            .map(|value| value.max(1));
        let font_family = self.settings_notes_font_family_edit.text.trim().to_string();
        let code_font_family = self
            .settings_notes_code_font_family_edit
            .text
            .trim()
            .to_string();
        self.update_preferences(|preferences| {
            if let Some(font_size) = font_size {
                preferences.notes_editor_font_size = font_size;
            }
            if let Some(indent_size) = indent_size {
                preferences.notes_editor_indent_size = indent_size;
            }
            if !font_family.is_empty() {
                preferences.notes_editor_font_family = font_family;
            }
            if !code_font_family.is_empty() {
                preferences.notes_editor_code_font_family = code_font_family;
            }
        });
    }

    pub(crate) fn open_note_import_dialog(&mut self) {
        self.notes.import_dialog = Some(NoteImportDialogState::default());
        self.status = "Choose an Obsidian Markdown folder".into();
    }

    pub(crate) fn close_note_import_dialog(&mut self) {
        self.notes.import_dialog = None;
    }

    pub(crate) fn preview_note_import_data(&mut self, picked: Vec<(String, Vec<u8>)>) {
        if picked.len() > 1000
            || picked.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() > 16 * 1024 * 1024
        {
            self.status = "Import failed: file count or size limit exceeded".into();
            return;
        }
        let files = picked
            .into_iter()
            .map(|(name, bytes)| NoteImportFile {
                relative_path: name.clone(),
                name: name.rsplit('/').next().unwrap_or(&name).to_string(),
                content: String::from_utf8_lossy(&bytes).into_owned(),
            })
            .collect::<Vec<_>>();
        let Some(mut dialog) = self.notes.import_dialog.take() else {
            return;
        };
        dialog.files = files;
        let parsed = scripta_core::parse_obsidian_markdown_files(&dialog.files);
        dialog.preview = scripta_core::preview_obsidian_import_result(&parsed);
        dialog.parsed = Some(parsed);
        self.notes.import_dialog = Some(dialog);
        self.status = "Obsidian import preview ready".into();
    }

    pub(crate) fn import_note_dropped_files(&mut self, paths: &[PathBuf]) {
        let mut picked = Vec::new();
        for path in paths {
            if let Err(error) = collect_note_import_path(path, &mut picked) {
                self.status = format!("Import read failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        }
        self.preview_note_import_data(picked);
    }

    pub(crate) fn apply_note_import_dialog(&mut self) {
        let Some(dialog) = self.notes.import_dialog.take() else {
            return;
        };
        let parsed = dialog
            .parsed
            .clone()
            .unwrap_or_else(|| scripta_core::parse_obsidian_markdown_files(&dialog.files));
        match self.svc_notes(|v| scripta_core::apply_obsidian_import_result(v, parsed)) {
            Ok(summary) => {
                if let Some(note) = summary.first_note {
                    self.selected_note_folder =
                        self.notes_snap.note(note).and_then(|note| note.folder_id);
                    self.notes.library_mode = NoteLibraryMode::All;
                    self.refresh_note_visible();
                    self.select_note(note);
                } else {
                    self.refresh_note_visible();
                }
                self.status = format!(
                    "Imported {} notes{}{}",
                    summary.notes,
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
            Err(error) => self.status = format!("Obsidian import failed: {error}"),
        }
    }
}
