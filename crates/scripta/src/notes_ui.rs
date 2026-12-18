//! Notes space UI: library/folder sidebars, note rows, context menus, the notes list. Extracted from main.rs — pure render functions.

use std::sync::atomic::Ordering;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::snippet_list_ui::*;
use crate::syntax_highlight::*;

fn note_library_context_menu(can_undo_cleanup: bool) -> PopupMenu {
    PopupMenu::new()
        .item(PopupItem::new(
            "cleanup-completed",
            "Clean Up Completed Tasks",
        ))
        .item(PopupItem::new("undo-cleanup", "Undo Last Cleanup").enabled(can_undo_cleanup))
        .separator()
        .item(PopupItem::new("empty-trash", "Empty Trash"))
}

fn note_library_context_pick(s: &mut State, picked: Option<&str>) {
    match picked.as_deref() {
        Some("cleanup-completed") => {
            s.confirm_action = Some(ConfirmAction::CleanupCompletedTasks);
        }
        Some("undo-cleanup") => s.undo_task_cleanup(),
        Some("empty-trash") => {
            s.confirm_action = Some(ConfirmAction::EmptyNoteTrash);
        }
        _ => {}
    }
}

fn note_library_rows(s: &State) -> El {
    col()
        .key("note-library-rows")
        .w_full()
        .gap(1.0)
        .child(sidebar_row(
            "note-library-inbox".into(),
            &icons::INBOX,
            "Inbox".into(),
            s.notes.library_mode == NoteLibraryMode::Inbox && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Inbox),
        ))
        .child(sidebar_row(
            "note-library-favorites".into(),
            &icons::STAR,
            "Favorites".into(),
            s.notes.library_mode == NoteLibraryMode::Favorites && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Favorites),
        ))
        .child(sidebar_row(
            "note-library-all".into(),
            &icons::LIBRARY,
            "All Notes".into(),
            s.notes.library_mode == NoteLibraryMode::All && s.selected_note_folder.is_none(),
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::All),
        ))
        .child(
            sidebar_row(
                "note-library-tasks".into(),
                &icons::CHECK,
                "Tasks".into(),
                s.notes.library_mode == NoteLibraryMode::Tasks && s.selected_note_folder.is_none(),
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Tasks),
            )
            .on_secondary_press(|s: &mut State, press, tx: &mut Tx| {
                tx.popup_menu(
                    note_library_context_menu(!s.task_cleanup_receipt.is_empty()),
                    press,
                    |s: &mut State, picked, _: &mut Tx| note_library_context_pick(s, picked),
                );
            }),
        )
        .child(sidebar_row(
            "note-library-today".into(),
            &icons::CALENDAR,
            "Today".into(),
            s.notes.library_mode == NoteLibraryMode::Today && s.selected_note_folder.is_none(),
            1.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Today),
        ))
        .child(sidebar_row(
            "note-library-upcoming".into(),
            &icons::CLOCK,
            "Upcoming".into(),
            s.notes.library_mode == NoteLibraryMode::Upcoming && s.selected_note_folder.is_none(),
            1.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Upcoming),
        ))
        .child(sidebar_row(
            "note-library-completed".into(),
            &icons::CHECK,
            "Completed".into(),
            s.notes.library_mode == NoteLibraryMode::Completed && s.selected_note_folder.is_none(),
            1.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Completed),
        ))
        .child(
            sidebar_row(
                "note-library-trash".into(),
                &icons::TRASH,
                "Trash".into(),
                s.notes.library_mode == NoteLibraryMode::Trash,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_note_library(NoteLibraryMode::Trash),
            )
            .on_secondary_press(|s: &mut State, press, tx: &mut Tx| {
                tx.popup_menu(
                    note_library_context_menu(!s.task_cleanup_receipt.is_empty()),
                    press,
                    |s: &mut State, picked, _: &mut Tx| note_library_context_pick(s, picked),
                );
            }),
        )
}

fn note_folder_sidebar_row(s: &State, folder: &scripta_core::Folder, depth: f32) -> El {
    let id = folder.id;
    let name = folder.name.clone();
    let selected = s.selected_note_folder == Some(id)
        || (s.selected_note_folders.len() > 1 && s.selected_note_folders.contains(&id));
    let editing = s.editing_note_folder == Some(id);
    let icon_value = folder.icon.clone();
    let has_custom_icon = icon_value.is_some();
    let menu_icon = icon_value.clone().unwrap_or_default();
    let has_children = s
        .notes_snap
        .folders()
        .iter()
        .any(|candidate| candidate.parent_id == Some(id));
    let is_open = folder.is_open == 1;

    let content: El = if editing {
        text_input(&s.folder_name_edit, type_::BODY)
            .key(format!("note-folder-rename-{id}"))
            .label(format!("Rename note folder {name}"))
            .single_line()
            .color(MC.text_strong)
            .grow(1.0)
            .h(18.0)
            .fill(Color::TRANSPARENT)
            .on_edit(|s: &mut State| &mut s.folder_name_edit)
            .on_submit(move |s: &mut State, _: &mut Tx| s.rename_note_folder(id))
            .into()
    } else {
        text(name.clone())
            .font(type_::BODY)
            .color(if selected { MC.text_strong } else { MC.text })
            .grow(1.0)
            .shrink()
            .truncate()
            .into()
    };

    let icon_el: El = folder_icon_el(
        s.image_cache.as_ref(),
        &s.service().with_notes(|v| Ok(v.notes_root().to_path_buf())).unwrap_or_default().join(&folder.path),
        icon_value.as_deref(),
        15.0,
        if selected { MC.accent } else { MC.muted },
    );

    row()
        .key(format!("note-folder-{id}"))
        .role("treeitem")
        .label(format!("Folder {name}"))
        .focusable(true)
        .w_full()
        .h(
            if s.payload_hover_note_folder == Some(id)
                && s.payload_hover_note_folder_position != FolderDropPosition::Center
            {
                26.0
            } else {
                28.0
            },
        )
        .px(8.0)
        .pl(8.0 + depth * 13.0)
        .center_y()
        .gap(8.0)
        .radius(6.0)
        .fill(
            if selected
                || (s.payload_hover_note_folder == Some(id)
                    && s.payload_hover_note_folder_position == FolderDropPosition::Center)
            {
                MC.selected
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .accepts_payload(|_: &State, payload: &DragPayload| {
            payload.is::<NoteDrag>() || payload.is::<NoteFolderDrag>()
        })
        .on_payload_hover(
            move |s: &mut State, hover, _: &mut Tx| match hover.phase() {
                PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                    s.payload_hover_note_folder = Some(id);
                    s.payload_hover_note_folder_position =
                        if hover.downcast_ref::<NoteFolderDrag>().is_some()
                            && let Some(point) = hover.point()
                        {
                            if point.y < point.h * 0.3 {
                                FolderDropPosition::Before
                            } else if point.y > point.h * 0.7 {
                                FolderDropPosition::After
                            } else {
                                FolderDropPosition::Center
                            }
                        } else {
                            FolderDropPosition::Center
                        };
                }
                PayloadHoverPhase::Leave => {
                    if s.payload_hover_note_folder == Some(id) {
                        s.payload_hover_note_folder = None;
                    }
                }
            },
        )
        .on_payload_drop_as(move |s: &mut State, drag: &NoteDrag, _, _: &mut Tx| {
            for note_id in &drag.0 {
                s.move_note_to_folder(*note_id, Some(id));
            }
            s.payload_hover_note_folder = None;
        })
        .on_payload_drop_as(
            move |s: &mut State, drag: &NoteFolderDrag, point, _: &mut Tx| {
                let position = if point.y < point.h * 0.3 {
                    FolderDropPosition::Before
                } else if point.y > point.h * 0.7 {
                    FolderDropPosition::After
                } else {
                    FolderDropPosition::Center
                };
                s.move_note_folders_relative(&drag.0, id, position);
                s.payload_hover_note_folder = None;
            },
        )
        .on_drag_payload(move |s: &State| {
            let ids = if s.selected_note_folders.len() > 1 && s.selected_note_folders.contains(&id)
            {
                s.selected_note_folders.clone()
            } else {
                vec![id]
            };
            Some(DragPayload::tagged(
                "masscode/note-folders",
                NoteFolderDrag(ids),
            ))
        })
        .drag_preview_label(
            if s.selected_note_folders.len() > 1 && s.selected_note_folders.contains(&id) {
                format!("{name}  {}", s.selected_note_folders.len())
            } else {
                name.clone()
            },
        )
        .on_press(move |s: &mut State, tx: &mut Tx| s.select_note_folder_click(id, tx))
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            if let Some(folder) = s
                .notes_snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .cloned()
            {
                s.editing_note_folder = Some(id);
                s.folder_name_edit.replace_text(folder.name);
                tx.focus(format!("note-folder-rename-{id}"), true);
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_note_folder(id);
            let hide_completed = s.notes_hide_completed_tasks_in_folder;
            let emojis = ["📁", "📂", "📝", "📌", "⭐", "🧠", "💡", "🚀", "🔥", "✅"];
            let icon_picker = PopupMenu::picker(
                emojis.iter().map(|emoji| (format!("icon-{emoji}"), *emoji)),
                "",
            );
            let menu = PopupMenu::new()
                .item(PopupItem::new("new-folder", "New Folder"))
                .separator()
                .item(PopupItem::new("rename", format!("Rename \"{name}\"")))
                .item(PopupItem::new("reveal", "Reveal in File Manager"))
                .item(PopupItem::new("export-site", "Export Folder to HTML Site"))
                .separator()
                .item(
                    PopupItem::new("toggle-hide-completed", "Hide Completed Tasks in Folders")
                        .checked(hide_completed),
                )
                .separator()
                .item(PopupItem::new("delete", format!("Delete \"{name}\"")))
                .separator()
                .item(PopupItem::new("browse-icon-catalog", "Set Custom Icon…"))
                .item(PopupItem::new("choose-icon-image", "Set Image Icon…"))
                .submenu("Quick Emoji Icon", icon_picker)
                .item(
                    PopupItem::new("remove-custom-icon", "Remove Custom Icon")
                        .enabled(has_custom_icon),
                );
            let _ = menu_icon;
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                    Some("new-folder") => match s.svc_notes(|v| v.create_folder("New Folder", Some(id))) {
                        Ok(child) => {
                            s.select_note_folder(child);
                            if let Some(folder) = s
                                .notes_snap
                                .folders()
                                .iter()
                                .find(|folder| folder.id == child)
                                .cloned()
                            {
                                s.editing_note_folder = Some(child);
                                s.folder_name_edit.replace_text(folder.name);
                                tx.focus(format!("note-folder-rename-{child}"), true);
                            }
                            s.status = "Note folder created".into();
                        }
                        Err(error) => s.status = format!("New note folder failed: {error}"),
                    },
                    Some("rename") => {
                        if let Some(folder) = s
                            .notes_snap
                            .folders()
                            .iter()
                            .find(|folder| folder.id == id)
                            .cloned()
                        {
                            s.editing_note_folder = Some(id);
                            s.folder_name_edit.replace_text(folder.name);
                            tx.focus(format!("note-folder-rename-{id}"), true);
                        }
                    }
                    Some("toggle-hide-completed") => {
                        s.notes_hide_completed_tasks_in_folder =
                            !s.notes_hide_completed_tasks_in_folder;
                        s.refresh_note_visible();
                    }
                    Some("delete") => s.confirm_action = Some(ConfirmAction::DeleteNoteFolder(id)),
                    Some("reveal") => s.reveal_note_folder_in_file_manager(id),
                    Some("remove-custom-icon") => s.set_note_folder_icon(id, None),
                    Some("export-site") => {
                        let mut options = FileDialogOptions::default();
                        options.title = "Choose Notes Site Export Destination".into();
                        tx.open_folder(options, move |s: &mut State, result, _tx: &mut Tx| {
                            match result {
                                Ok(Some(parent)) => {
                                    let scope_ids = note_folder_scope_ids(&s.notes_snap, id);
                                    let diagrams = note_export_diagram_previews(
                                        s.notes_snap
                                            .notes()
                                            .iter()
                                            .filter(|note| {
                                                note.is_deleted == 0
                                                    && note.folder_id.is_some_and(|folder| {
                                                        scope_ids.contains(&folder)
                                                    })
                                            })
                                            .map(|note| note.content.as_str()),
                                    );
                                    match s
                                        .service()
                                        .with_notes(|v| {
                                            export_notes_folder_site_with_previews(
                                                v,
                                                id,
                                                &parent,
                                                Some(&s.drawings),
                                                Some(&diagrams),
                                            )
                                        })
                                    {
                                        Ok(export) => {
                                            s.status = format!(
                                                "Exported {} notes to {}",
                                                export.notes,
                                                export.destination.display()
                                            );
                                        }
                                        Err(error) => {
                                            s.status = format!("Site export failed: {error}")
                                        }
                                    }
                                }
                                Ok(None) => s.status = "Site export cancelled".into(),
                                Err(error) => {
                                    s.status = format!("Site export dialog failed: {error}")
                                }
                            }
                        });
                    }
                    Some("choose-icon-image") => s.choose_note_folder_icon_image(id, tx),
                    Some("browse-icon-catalog") => {
                        s.open_icon_picker(IconPickerSpace::Notes, id, tx)
                    }
                    Some(value) if value.starts_with("icon-") => {
                        if let Some(emoji) = value.strip_prefix("icon-") {
                            s.set_note_folder_icon(id, Some(format!("emoji:{emoji}")));
                        }
                    }
                    _ => {}
                },
            );
        })
        .child({
            let mut line = row().w_full().h_full().center_y().gap(3.0);
            if has_children {
                line = line.child(
                    row()
                        .key(format!("note-folder-disclosure-{id}"))
                        .role("button")
                        .label(if is_open {
                            "Collapse folder"
                        } else {
                            "Expand folder"
                        })
                        .focusable(true)
                        .size(13.0, 13.0)
                        .center()
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            let next = u8::from(
                                s.notes_snap
                                    .folders()
                                    .iter()
                                    .find(|folder| folder.id == id)
                                    .is_some_and(|folder| folder.is_open == 0),
                            );
                            if let Err(error) = s.svc_notes(|v| v.update_folder(
                                id,
                                FolderPatch {
                                    is_open: Some(next),
                                    ..FolderPatch::default()
                                },
                            )) {
                                s.status = format!("Folder expansion failed: {error}");
                                let toast_message = s.status.clone();
                                s.toast(ToastKind::Error, toast_message);
                            }
                        })
                        .child(
                            text(if is_open { "⌄" } else { "›" })
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                );
            }
            line.child(icon_el).child(content)
        })
}

fn note_folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .notes_snap
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        let indicator = s.payload_hover_note_folder == Some(id)
            && s.payload_hover_note_folder_position != FolderDropPosition::Center;
        if indicator && s.payload_hover_note_folder_position == FolderDropPosition::Before {
            rows.push(drop_position_line(depth));
        }
        rows.push(note_folder_sidebar_row(s, folder, depth));
        if indicator && s.payload_hover_note_folder_position == FolderDropPosition::After {
            rows.push(drop_position_line(depth));
        }
        let is_open = folder.is_open == 1;
        if is_open {
            rows.extend(note_folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

pub(crate) fn notes_sidebar(s: &State) -> El {
    let mut folders = col().key("note-folder-rows").w_full().gap(1.0);
    for row_el in note_folder_rows(s, None, 0.0) {
        folders = folders.child(row_el);
    }
    let mut tags = col().key("note-tag-rows").w_full().gap(1.0);
    for tag in s.notes_snap.tags() {
        let id = tag.id;
        tags = tags.child(sidebar_row(
            format!("note-tag-{id}"),
            &icons::TAG,
            tag.name.clone(),
            s.selected_note_tag == Some(id),
            0.0,
            MC.muted,
            move |s: &mut State, _: &mut Tx| s.select_note_tag(id),
        ));
    }
    col()
        .key("notes-sidebar")
        .w(if s.sidebar_hidden {
            0.0
        } else {
            s.sidebar_width
        })
        .h_full()
        .fill(if s.sidebar_hidden {
            Color::TRANSPARENT
        } else {
            MC.sidebar
        })
        .px(5.0)
        .py(8.0)
        .gap(8.0)
        .child(
            row()
                .key("notes-sidebar-title")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(
                    text("Notes")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(small_icon_button(
                    "import-notes".into(),
                    &icons::UPLOAD,
                    "Import notes",
                    |s: &mut State, _: &mut Tx| s.open_note_import_dialog(),
                ))
                .child(small_icon_button(
                    "notes-dashboard-open".into(),
                    &icons::BLOCKS,
                    "Open notes dashboard",
                    |s: &mut State, _: &mut Tx| {
                        s.notes_view = NotesView::Dashboard;
                        s.persist_ui();
                    },
                )),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(10.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            text(tr(s, "ui.common.library").to_uppercase())
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(note_library_rows(s)),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            row()
                                .key("note-folders-heading")
                                .h(22.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text(tr(s, "ui.common.folders").to_uppercase())
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .grow(1.0),
                                )
                                .child(small_icon_button(
                                    "add-note-folder".into(),
                                    &icons::PLUS,
                                    "New folder",
                                    |s: &mut State, _: &mut Tx| {
                                        let parent = s.selected_note_folder;
                                        let title = tr(s, "ui.folder.untitled");
                                        match s.svc_notes(|v| v.create_folder(&title, parent)) {
                                            Ok(id) => {
                                                s.selected_note_folder = Some(id);
                                                s.status = "Folder created".into();
                                                s.refresh_note_visible();
                                            }
                                            Err(error) => {
                                                s.status = format!("Create folder failed: {error}")
                                            }
                                        }
                                    },
                                )),
                        )
                        .child(folders),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            text(tr(s, "ui.common.tags").to_uppercase())
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(tags),
                ),
        )
        .child(
            row()
                .key("notes-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}

fn note_context_menu(favorited: bool, in_trash: bool, is_task: bool) -> PopupMenu {
    let mut menu = PopupMenu::new();
    if !in_trash {
        menu = menu
            .item(PopupItem::new(
                "favorite",
                if favorited {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
            ))
            .item(PopupItem::new(
                "convert",
                if is_task {
                    "Convert to Note"
                } else {
                    "Convert to Task"
                },
            ))
            .separator();
    }
    menu = menu
        .item(PopupItem::new("reveal", "Reveal in File Manager"))
        .item(PopupItem::new("copy", "Copy Note"))
        .item(PopupItem::new("copy-link", "Copy Note Link"))
        .separator()
        .item(PopupItem::new("export-html", "Export to HTML"))
        .item(PopupItem::new("export-pdf", "Export to PDF"))
        .separator();
    if !in_trash {
        menu = menu
            .item(PopupItem::new("duplicate", "Duplicate"))
            .item(PopupItem::new("trash", "Move to Trash"));
    } else {
        menu = menu
            .item(PopupItem::new("restore", "Restore"))
            .item(PopupItem::new("delete", "Delete Permanently"));
    }
    menu
}

fn note_row(s: &State, note: &Note) -> El {
    let id = note.id;
    let selected = s.selected_note_ids.contains(&id) || s.selected_note == Some(id);
    let note_content = note.content.clone();
    let note_favorited = note.is_favorites == 1;
    let note_in_trash = note.is_deleted == 1;
    let compact = s.preferences.preferences().compact_list_mode;
    let note_is_task = note.properties.get("type").and_then(|value| value.as_str()) == Some("task");
    let task_status = note
        .properties
        .get("status")
        .and_then(|value| value.as_str())
        .unwrap_or("todo");
    let task_done = note_is_task && task_status == "done";
    let task_priority = note
        .properties
        .get("priority")
        .and_then(|value| value.as_str());
    let task_due_date = note
        .properties
        .get("due")
        .and_then(|value| value.as_str())
        .and_then(|value| NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok());
    let today = Local::now().date_naive();
    let task_overdue = task_due_date.is_some_and(|due| due < today) && !task_done;
    let task_due_label = if !note_is_task {
        format_date(note.updated_at)
    } else if task_due_date == Some(today) {
        "Today".to_string()
    } else if let Some(due) = task_due_date {
        due.format("%b %-d, %Y").to_string()
    } else {
        note.properties
            .get("due")
            .and_then(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
            .unwrap_or("No due")
            .to_string()
    };
    let folder_name = note
        .folder_id
        .and_then(|folder_id| {
            s.notes_snap
                .folders()
                .iter()
                .find(|folder| folder.id == folder_id)
        })
        .map_or("Inbox", |folder| folder.name.as_str())
        .to_string();
    let mut title_row = if compact {
        row().center_y().gap(6.0).grow(1.0).shrink()
    } else {
        row().w_full().center_y().gap(6.0)
    };
    if note_is_task {
        title_row = title_row.child(
            row()
                .key(format!("note-task-row-toggle-{id}"))
                .role("checkbox")
                .label(if task_done {
                    "Mark task as not done"
                } else {
                    "Mark task as done"
                })
                .focusable(true)
                .size(15.0, 15.0)
                .center()
                .radius(3.0)
                .fill(if task_done {
                    MC.accent.alpha(0.55)
                } else {
                    MC.editor.alpha(0.7)
                })
                .border(1.0, MC.border)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.toggle_note_task_done(id);
                })
                .child(if task_done {
                    icon(&icons::CHECK, 10.0).color(MC.text_strong)
                } else {
                    icon(&icons::CHECK, 10.0).color(Color::TRANSPARENT)
                }),
        );
    }
    title_row = title_row.child(
        text(note.name.clone())
            .font(type_::BODY)
            .color(if task_done { MC.muted } else { MC.text_strong })
            .grow(1.0)
            .shrink()
            .truncate(),
    );
    if note_is_task && task_priority.is_some() {
        title_row = title_row.child(icon(&icons::FLAG, 12.0).color(match task_priority {
            Some("high") => MC.danger,
            Some("medium") => rgb(216, 166, 62),
            _ => MC.accent,
        }));
    }
    let mut trailing_meta = row().center_y().gap(3.0);
    if note_is_task {
        trailing_meta = trailing_meta.child(icon(&icons::CLOCK, 11.0).color(if task_overdue {
            MC.danger
        } else {
            MC.faint
        }));
    }
    trailing_meta = trailing_meta.child(
        text(task_due_label)
            .font(type_::LABEL)
            .color(if task_overdue { MC.danger } else { MC.faint }),
    );
    row()
        .key(format!("note-{id}"))
        .role("listitem")
        .label(format!("Note {}", note.name))
        .focusable(true)
        .w_full()
        .h(if compact { 37.0 } else { 61.0 })
        .px(12.0)
        .py(if compact { 3.0 } else { 8.0 })
        .gap(if compact { 0.0 } else { 5.0 })
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_drag_payload(move |s: &State| {
            let ids = if s.selected_note_ids.len() > 1 && s.selected_note_ids.contains(&id) {
                s.selected_note_ids.clone()
            } else {
                vec![id]
            };
            Some(DragPayload::tagged("masscode/notes", NoteDrag(ids)))
        })
        .drag_preview_label(note.name.clone())
        .on_press(move |s: &mut State, tx: &mut Tx| s.select_note_click(id, tx))
        .on_key(
            move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Backspace | Key::Delete => {
                    let ids = s.note_action_target_ids(id);
                    if note_in_trash {
                        s.confirm_action = Some(ConfirmAction::DeleteNotes(ids));
                    } else {
                        s.trash_or_restore_notes(&ids, true);
                    }
                    true
                }
                Key::Down => {
                    s.move_note_selection(1, tx);
                    true
                }
                Key::Up => {
                    s.move_note_selection(-1, tx);
                    true
                }
                _ => false,
            },
        )
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            if !s.selected_note_ids.contains(&id) {
                s.select_note(id);
            }
            let menu = note_context_menu(note_favorited, note_in_trash, note_is_task);
            let note_content = note_content.clone();
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked {
                    Some("favorite") => {
                        let ids = s.note_action_target_ids(id);
                        let favorite = !ids.iter().all(|target| {
                            s.notes_snap
                                .note(*target)
                                .is_some_and(|note| note.is_favorites == 1)
                        });
                        s.set_note_favorite_for(&ids, favorite);
                    }
                    Some("convert") => {
                        s.convert_note_task(id, !note_is_task);
                    }
                    Some("reveal") => s.reveal_note_in_file_manager(id),
                    Some("copy") => {
                        s.toast(ToastKind::Success, "Copied to clipboard");
                        tx.copy(note_content.clone());
                        s.status = "Note copied".into();
                    }
                    Some("copy-link") => {
                        s.toast(ToastKind::Success, "Copied to clipboard");
                        tx.copy(format!("masscode://goto?noteId={id}"));
                        s.status = "Note link copied".into();
                    }
                    Some("export-html") => s.export_note(id, "html", tx),
                    Some("export-pdf") => s.export_note(id, "pdf", tx),
                    Some("duplicate") => s.duplicate_note(id),
                    Some("trash") => {
                        let ids = s.note_action_target_ids(id);
                        s.trash_or_restore_notes(&ids, true);
                    }
                    Some("restore") => {
                        let ids = s.note_action_target_ids(id);
                        s.trash_or_restore_notes(&ids, false);
                    }
                    Some("delete") => {
                        let ids = s.note_action_target_ids(id);
                        s.confirm_action = Some(ConfirmAction::DeleteNotes(ids));
                    }
                    _ => {}
                },
            );
        })
        .child(if compact {
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(title_row)
                .child(trailing_meta)
        } else {
            col().w_full().gap(6.0).child(title_row).child(
                row()
                    .w_full()
                    .center_y()
                    .child(
                        text(folder_name)
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(trailing_meta),
            )
        })
}

/// upstream `searchPlaceholder`: `Search in {folder}` inside a folder, the
/// library filter label inside library filters, generic "Search notes" otherwise.
fn notes_search_placeholder(s: &State) -> String {
    if let Some(folder_id) = s.selected_note_folder {
        if let Some(folder) = s.notes_snap.folders().iter().find(|folder| folder.id == folder_id) {
            return format!("Search in {}", folder.name);
        }
    }
    match s.notes.library_mode {
        NoteLibraryMode::None => "Search notes...".into(),
        NoteLibraryMode::Inbox => "Search in Inbox".into(),
        NoteLibraryMode::Favorites => "Search in Favorites".into(),
        NoteLibraryMode::All => "Search in All Notes".into(),
        NoteLibraryMode::Trash => "Search in Trash".into(),
        _ => "Search notes".into(),
    }
}

pub(crate) fn notes_list(s: &State) -> El {
    let mut rows = col().key("note-rows").w_full().gap(0.0);
    for note in &s.notes.visible {
        rows = rows.child(note_row(s, note));
    }
    col()
        .key("notes-list")
        .w(s.list_width)
        .h_full()
        .fill(MC.list)
        .child(
            row()
                .key("notes-list-header")
                .h(52.0)
                .px(10.0)
                .center_y()
                .gap(6.0)
                .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
                .child(
                    text_input(&s.notes.query, type_::BODY)
                        .key("note-search")
                        .label("Search notes")
                        .placeholder(notes_search_placeholder(s), MC.faint)
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(26.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.notes.query)
                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                            let deadline = tx.clock() + 0.2;
                            s.notes.search_deadline = Some(deadline);
                            tx.wake_at(deadline);
                        }),
                )
                .child(
                    row()
                        .key("note-sort-menu")
                        .role("button")
                        .label("Choose notes sorting")
                        .help("Choose notes sorting")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .press(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = PopupMenu::new()
                                .item(
                                    PopupItem::new("sort-created", "Created At")
                                        .checked(s.notes.sort == ContentSortField::CreatedAt),
                                )
                                .item(
                                    PopupItem::new("sort-updated", "Updated At")
                                        .checked(s.notes.sort == ContentSortField::UpdatedAt),
                                )
                                .item(
                                    PopupItem::new("sort-name", "Name")
                                        .checked(s.notes.sort == ContentSortField::Name),
                                )
                                .separator()
                                .item(
                                    PopupItem::new("order-asc", "Ascending")
                                        .checked(s.notes.order == ContentSortOrder::Asc),
                                )
                                .item(
                                    PopupItem::new("order-desc", "Descending")
                                        .checked(s.notes.order == ContentSortOrder::Desc),
                                );
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 510.0, y: 38.0 },
                                |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                                    Some("sort-created") => {
                                        s.set_note_sort_field(ContentSortField::CreatedAt);
                                    }
                                    Some("sort-updated") => {
                                        s.set_note_sort_field(ContentSortField::UpdatedAt);
                                    }
                                    Some("sort-name") => {
                                        s.set_note_sort_field(ContentSortField::Name);
                                    }
                                    Some("order-asc") => {
                                        s.set_note_sort_order(ContentSortOrder::Asc);
                                    }
                                    Some("order-desc") => {
                                        s.set_note_sort_order(ContentSortOrder::Desc);
                                    }
                                    _ => {}
                                },
                            );
                        })
                        .child(icon(&icons::TEXT, 14.0).color(MC.muted)),
                )
                .child(small_icon_button(
                    "new-note".into(),
                    &icons::PLUS,
                    if s.notes.create_task {
                        "New task"
                    } else {
                        "New note"
                    },
                    |s: &mut State, _: &mut Tx| s.new_note_by_selected_kind(),
                ))
                .child(
                    row()
                        .key("new-note-kind-menu")
                        .role("button")
                        .label("Choose note or task creation")
                        .help("Choose note or task creation")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .press(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let menu = PopupMenu::new()
                                .item(
                                    PopupItem::new("note", "New Note").checked(!s.notes.create_task),
                                )
                                .item(
                                    PopupItem::new("task", "New Task").checked(s.notes.create_task),
                                );
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 548.0, y: 38.0 },
                                |s: &mut State, picked, _: &mut Tx| {
                                    match picked.as_deref() {
                                        Some("note") => s.notes.create_task = false,
                                        Some("task") => s.notes.create_task = true,
                                        _ => return,
                                    }
                                    s.persist_ui();
                                },
                            );
                        })
                        .child(icon(&icons::MORE_HORIZONTAL, 14.0).color(MC.muted)),
                ),
        )
        .child(divider_horizontal("notes-list-header-divider"))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .on_scroll_offset(|pos: rune::ScrollPos| track_list_scroll("note-rows", pos.offset[1]))
                .child(rows),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoteLinkItemKind {
    Snippet,
    HttpRequest,
    Note,
    PlannedNote,
    PlannedSnippet,
    PlannedHttpRequest,
}

