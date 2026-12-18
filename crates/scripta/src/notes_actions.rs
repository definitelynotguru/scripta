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
        self.note_inspector_tab = tab.to_string();
        self.note_inspector_help_open = false;
        self.persist_ui();
    }

    pub(crate) fn set_note_editor_mode(&mut self, mode: NotesEditorMode) {
        self.note_editor_mode = mode;
        self.sync_note_editor_blocks();
        self.persist_ui();
    }

    pub(crate) fn reveal_note_editor_position(&mut self, position: usize, tx: &mut Tx) {
        self.note_editor_mode = NotesEditorMode::LivePreview;
        self.note_mindmap_open = false;
        self.note_presentation_open = false;
        let position = position.min(self.note_editor.text.len());
        self.note_editor.set_selection(position, position);
        tx.focus("note-editor", true);
    }

    pub(crate) fn set_note_sort_field(&mut self, sort: ContentSortField) {
        self.note_sort = sort;
        self.refresh_note_visible();
    }

    pub(crate) fn set_note_sort_order(&mut self, order: ContentSortOrder) {
        self.note_order = order;
        self.refresh_note_visible();
    }

    pub(crate) fn selected_note_obj(&self) -> Option<&Note> {
        self.selected_note.and_then(|id| self.notes_snap.note(id))
    }

    pub(crate) fn load_note_editor(&mut self) {
        self.refresh_snapshots();
        if let Some(note) = self.selected_note_obj().cloned() {
            self.note_editor.replace_text(note.content);
            self.note_name_edit.replace_text(note.name);
            let properties = if note.properties.is_empty() {
                String::new()
            } else {
                serde_yaml::to_string(&note.properties).unwrap_or_default()
            };
            self.note_properties_edit.replace_text(properties);
        } else {
            self.note_editor.replace_text("");
            self.note_name_edit.replace_text("");
            self.note_properties_edit.replace_text("");
        }
        self.note_due_calendar_open = false;
        self.note_link_hover = None;
        self.note_link_hover_target = None;
        self.note_link_hover_open_deadline = None;
        self.note_link_hover_close_deadline = None;
        self.note_link_hover_popup = false;
        self.sync_note_editor_blocks();
        self.note_annotation_filter = "all".into();
        self.note_dirty = false;
        self.note_dirty_deadline = None;
    }

    pub(crate) fn presentation_step(&mut self, direction: i32) {
        let ids = self
            .note_visible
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
        if self.note_dirty {
            self.save_note_current();
        }
        !self.note_dirty
    }

    pub(crate) fn select_note(&mut self, id: Id) {
        if !self.flush_note_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying on this note".into();
            return;
        }
        self.selected_note = Some(id);
        self.note_link_occurrence_indexes.clear();
        self.note_outline_collapsed.clear();
        self.note_link_status_filter = "all".into();
        self.note_link_space_filter = "all".into();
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
                .note_visible
                .iter()
                .position(|note| note.id == anchor)
                .unwrap_or_default();
            let end = self
                .note_visible
                .iter()
                .position(|note| note.id == id)
                .unwrap_or(start);
            let (start, end) = if start <= end {
                (start, end)
            } else {
                (end, start)
            };
            self.selected_note_ids = self.note_visible[start..=end]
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
            self.note_editor.replace_text("");
            self.note_name_edit.replace_text("");
            self.note_properties_edit.replace_text("");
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
        if self.note_visible.is_empty() {
            return;
        }
        let current = self
            .selected_note
            .and_then(|selected| {
                self.note_visible
                    .iter()
                    .position(|note| note.id == selected)
            })
            .unwrap_or(0);
        let next = current
            .saturating_add_signed(delta)
            .min(self.note_visible.len() - 1);
        let id = self.note_visible[next].id;
        self.select_note(id);
        tx.scroll_into_view_in("note-rows", format!("note-{id}"));
    }

    pub(crate) fn select_note_library(&mut self, mode: NoteLibraryMode) {
        self.notes_view = NotesView::Workspace;
        self.note_library_mode = mode;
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
        self.note_library_mode = NoteLibraryMode::All;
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
        self.note_library_mode = NoteLibraryMode::All;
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
                    self.note_library_mode = NoteLibraryMode::All;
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
        self.note_library_mode = NoteLibraryMode::All;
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
        let query = self.note_tag_edit.text.trim().to_lowercase();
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
            self.note_tag_suggestion_index = -1;
            return;
        }
        self.note_tag_suggestion_index = if delta > 0 {
            (self.note_tag_suggestion_index + 1).rem_euclid(len)
        } else if self.note_tag_suggestion_index <= 0 {
            len - 1
        } else {
            self.note_tag_suggestion_index - 1
        };
    }

    pub(crate) fn add_tag_to_note(&mut self, note_id: Id, tag_id: Id) {
        let Some(note) = self.notes_snap.note(note_id).cloned() else {
            return;
        };
        if note.tags.contains(&tag_id) {
            self.note_tag_edit.replace_text("");
            self.note_tag_suggestions_open = false;
            self.note_tag_suggestion_index = -1;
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
                self.note_tag_edit.replace_text("");
                self.note_tag_suggestions_open = false;
                self.note_tag_suggestion_index = -1;
                self.note_tag_close_deadline = None;
                self.note_tag_backspace_armed = false;
                self.note_tag_warning_index = None;
                self.refresh_note_visible();
                self.status = "Tag added to note".into();
            }
            Err(error) => self.status = format!("Add tag failed: {error}"),
        }
    }

    pub(crate) fn choose_note_tag_suggestion(&mut self, note_id: Id) -> bool {
        if self.note_tag_suggestion_index < 0 {
            return false;
        }
        let index = self.note_tag_suggestion_index as usize;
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
        if !self.note_tag_edit.text.is_empty() {
            return false;
        }
        let Some(note) = self.notes_snap.note(note_id).cloned() else {
            return false;
        };
        if note.tags.is_empty() {
            return false;
        }
        let last_index = note.tags.len() - 1;
        if self.note_tag_backspace_armed && self.note_tag_warning_index == Some(last_index) {
            let tag_id = note.tags[last_index];
            self.note_tag_backspace_armed = false;
            self.note_tag_warning_index = None;
            self.remove_note_tag(note_id, tag_id);
        } else {
            self.note_tag_backspace_armed = true;
            self.note_tag_warning_index = Some(last_index);
        }
        true
    }

    pub(crate) fn submit_note_tag(&mut self, note_id: Id) {
        let name = self
            .note_tag_edit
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
        if !self.note_editor_mode.editable() || self.active_space != Space::Notes {
            self.note_link_picker_open = false;
            return;
        }
        let (start, end) = self.note_editor.range();
        if start != end {
            self.note_link_picker_open = false;
            return;
        }
        let open = note_link_picker_match(&self.note_editor.text, end).is_some();
        self.note_link_picker_open = open;
        if !open {
            self.note_link_picker_index = 0;
        }
    }

    pub(crate) fn note_link_picker_state(&self) -> Option<(String, Vec<NoteLinkPickerItem>)> {
        if !self.note_link_picker_open {
            return None;
        }
        let (_, end) = self.note_editor.range();
        let (_, _, query) = note_link_picker_match(&self.note_editor.text, end)?;
        Some((query.clone(), note_link_items(self, &query)))
    }

    pub(crate) fn choose_note_link_picker_item(&mut self, index: usize, tx: &mut Tx) {
        let Some((_, items)) = self.note_link_picker_state() else {
            return;
        };
        let Some(item) = items.get(index) else {
            return;
        };
        let (_, end) = self.note_editor.range();
        let Some((from, to, _)) = note_link_picker_match(&self.note_editor.text, end) else {
            self.note_link_picker_open = false;
            return;
        };
        let insert = note_link_insert_text(item, &items);
        self.note_editor.set_selection(from, to);
        self.note_editor.insert(&insert);
        self.note_link_picker_open = false;
        self.note_link_picker_index = 0;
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
        self.note_due_calendar_month = NaiveDate::from_ymd_opt(year, month0 + 1, 1);
    }

    pub(crate) fn choose_note_due_date(&mut self, id: Id, date: NaiveDate) {
        let value = date.format("%Y-%m-%d").to_string();
        self.update_note_task_property(id, "due", Some(&value));
        self.note_due_calendar_open = false;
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
}
