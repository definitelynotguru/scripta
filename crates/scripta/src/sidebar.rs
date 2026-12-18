//! Sidebar and navigation-rail rendering: resize handles, dividers, rail buttons, folder/tag/trash sidebar rows, context menus, the sidebar itself. Extracted from main.rs — pure render functions over &State.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;

pub(crate) fn resize_handle(key: &'static str, sidebar: bool) -> El {
    row()
        .key(key)
        .role("separator")
        .label(if sidebar {
            "Resize sidebar"
        } else {
            "Resize snippet list"
        })
        .w(7.0)
        .h_full()
        .center()
        .cursor(Cursor::ResizeColumn)
        .help("Drag to resize; double-click for the default width")
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            tx.instant();
            let min = if sidebar { 120.0 } else { 150.0 };
            match d.phase {
                Phase::Down => {
                    d.data = if sidebar {
                        s.sidebar_width
                    } else {
                        s.list_width
                    }
                }
                Phase::Move => {
                    let width = (d.data + d.dx).clamp(min, 520.0).round();
                    if sidebar {
                        s.sidebar_width = width;
                    } else {
                        s.list_width = width;
                    }
                }
                Phase::Up if d.cancelled() => {
                    if sidebar {
                        s.sidebar_width = d.data;
                    } else {
                        s.list_width = d.data;
                    }
                }
                Phase::Up => s.persist_ui(),
            }
        })
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            if sidebar {
                s.sidebar_width = 200.0;
            } else {
                s.list_width = 300.0;
            }
            s.persist_ui();
        })
        .child(row().w(1.0).h_full().fill(MC.border))
}

pub(crate) fn note_inspector_resize_handle() -> El {
    row()
        .key("note-inspector-resize")
        .role("separator")
        .label("Resize note inspector")
        .w(7.0)
        .h_full()
        .center()
        .cursor(Cursor::ResizeColumn)
        .help("Drag to resize the note inspector")
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            tx.instant();
            let max = (s.notes_workspace_width - 320.0).max(240.0);
            match d.phase {
                Phase::Down => {
                    d.data = s.notes.inspector_width.clamp(240.0, max);
                }
                Phase::Move => {
                    s.notes.inspector_width = (d.data - d.dx).clamp(240.0, max).round();
                }
                Phase::Up if d.cancelled() => {
                    s.notes.inspector_width = d.data;
                }
                Phase::Up => s.persist_ui(),
            }
        })
        .child(row().w(1.0).h_full().fill(MC.border))
}

pub(crate) fn divider_vertical(key: &'static str) -> El {
    row().key(key).w(1.0).h_full().fill(MC.border)
}

pub(crate) fn divider_horizontal(key: &'static str) -> El {
    row().key(key).h(1.0).w_full().fill(MC.border)
}

fn rail_button(
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    space: Space,
    active: Space,
) -> El {
    let selected = active == space;
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(42.0, 42.0)
        .center()
        .radius(10.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_space(space))
        .child(icon(glyph, 21.0).color(if selected { MC.text_strong } else { MC.muted }))
}

pub(crate) fn space_rail(s: &State) -> El {
    col()
        .key("space-rail")
        .w(72.0)
        .h_full()
        .fill(MC.rail)
        .py(8.0)
        .gap(2.0)
        .child(rail_button(
            "space-code",
            &icons::CODE,
            "Code snippets",
            Space::Code,
            s.active_space,
        ))
        .child(rail_button(
            "space-notes",
            &icons::NOTEBOOK,
            "Notes",
            Space::Notes,
            s.active_space,
        ))
        .child(rail_button(
            "space-http",
            &icons::SEND,
            "HTTP client",
            Space::Http,
            s.active_space,
        ))
        .child(rail_button(
            "space-math",
            &icons::CALCULATOR,
            "Math",
            Space::Math,
            s.active_space,
        ))
        .child(rail_button(
            "space-drawings",
            &icons::PEN_TOOL,
            "Drawings",
            Space::Drawings,
            s.active_space,
        ))
        .child(rail_button(
            "space-tools",
            &icons::BLOCKS,
            "Tools",
            Space::Tools,
            s.active_space,
        ))
        .child(spacer())
        .child(
            if s.semantic.status == "indexing"
                || s.semantic.status == "loading"
                || s.semantic.status.starts_with("error")
            {
                let percent = if s.semantic.progress_total > 0 {
                    (s.semantic.progress_done * 100) / s.semantic.progress_total
                } else {
                    0
                };
                let errored = s.semantic.status.starts_with("error");
                col()
                    .key("rail-semantic")
                    .role("button")
                    .label("Semantic indexing")
                    .help(s.semantic.status.clone())
                    .focusable(true)
                    .w(42.0)
                    .center()
                    .gap(1.0)
                    .py(3.0)
                    .radius(10.0)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.settings_return_space = if s.active_space != Space::Settings {
                            s.active_space
                        } else {
                            s.settings_return_space
                        };
                        s.select_space(Space::Settings);
                        s.settings_section = 9;
                    })
                    .child(icon(&icons::SEARCH, 15.0).color(if errored {
                        MC.danger
                    } else {
                        MC.muted
                    }))
                    .child(
                        text(if errored {
                            "err".to_string()
                        } else if s.semantic.status == "loading" {
                            "…".to_string()
                        } else {
                            format!("{percent}%")
                        })
                        .font(type_::LABEL)
                        .color(if errored { MC.danger } else { MC.faint }),
                    )
            } else {
                col().key("rail-semantic-empty").size(1.0, 1.0)
            },
        )
        .child({
            let status = s.service().with_vault(|v| Ok(v.cloud_status())).unwrap_or_default();
            let pending = status.downloading + status.queued;
            if pending > 0 || status.failed > 0 {
                col()
                    .key("rail-cloud")
                    .role("button")
                    .label("Cloud downloads")
                    .help(if status.failed > 0 {
                        format!("{pending} downloading, {} failed", status.failed)
                    } else {
                        format!("Downloading {pending} files")
                    })
                    .focusable(true)
                    .w(42.0)
                    .center()
                    .gap(1.0)
                    .py(3.0)
                    .radius(10.0)
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.settings_return_space = if s.active_space != Space::Settings {
                            s.active_space
                        } else {
                            s.settings_return_space
                        };
                        s.select_space(Space::Settings);
                        s.settings_section = 2;
                    })
                    .child(icon(&icons::CLOUD, 15.0).color(if status.failed > 0 {
                        MC.danger
                    } else {
                        MC.muted
                    }))
                    .child(
                        text(if status.failed > 0 {
                            format!("{}!", status.failed)
                        } else {
                            format!("{pending}")
                        })
                        .font(type_::LABEL)
                        .color(if status.failed > 0 {
                            MC.danger
                        } else {
                            MC.faint
                        }),
                    )
            } else {
                col().key("rail-cloud-empty").size(1.0, 1.0)
            }
        })
        .child(
            col()
                .key("rail-ai")
                .role("button")
                .label("Toggle AI assistant panel")
                .help("AI assistant")
                .focusable(true)
                .size(42.0, 42.0)
                .center()
                .radius(10.0)
                .fill(if s.ai.panel_open {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .press(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| s.toggle_ai_panel())
                .child(icon(&icons::ZAP, 19.0).color(if s.ai.panel_open {
                    MC.accent
                } else {
                    MC.muted
                })),
        )
        .child(if s.license_active() {
            col().key("rail-sponsor-empty").size(1.0, 1.0)
        } else {
            col()
                .key("rail-sponsor")
                .role("button")
                .label("Support massCode development")
                .help(SPONSOR_PROMPTS[s.sponsor_index.min(SPONSOR_PROMPTS.len() - 1)])
                .focusable(true)
                .w(42.0)
                .center()
                .gap(1.0)
                .py(4.0)
                .radius(10.0)
                .hover(MC.hover)
                .press(MC.selected)
                .on_press(|_s: &mut State, _: &mut Tx| open_external(SPONSOR_URL))
                .child(text("♥").font(type_::BODY).color(MC.danger))
        })
        .child(
            row()
                .key("open-preferences")
                .role("button")
                .label("Preferences")
                .help("Preferences")
                .focusable(true)
                .size(42.0, 42.0)
                .center()
                .radius(10.0)
                .hover(MC.hover)
                .press(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| {
                    s.active_space = Space::Settings;
                    s.persist_ui();
                })
                .child(icon(&icons::SETTINGS, 21.0).color(MC.muted)),
        )
}

pub(crate) fn small_icon_button(
    key: String,
    glyph: &'static Icon,
    label: &'static str,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(24.0, 24.0)
        .center()
        .radius(5.0)
        .hover(MC.hover)
        .press(MC.selected)
        .on_press(on_press)
        .child(icon(glyph, 14.0).color(MC.muted))
}

pub(crate) fn sidebar_row(
    key: String,
    glyph: &'static Icon,
    title: String,
    selected: bool,
    indent: f32,
    icon_color: Color,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .w_full()
        .h(28.0)
        .px(8.0 + indent)
        .center_y()
        .gap(8.0)
        .radius(6.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_press(on_press)
        .child(icon(glyph, 15.0).color(icon_color))
        .child(
            text(title)
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn trash_sidebar_row(s: &State) -> El {
    let selected = s.library_mode == LibraryMode::Trash;
    row()
        .key("library-trash")
        .role("listitem")
        .label("Trash")
        .focusable(true)
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .gap(5.0)
        .radius(5.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_press(|s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Trash))
        .on_secondary_press(|_: &mut State, press, tx: &mut Tx| {
            let menu = PopupMenu::new().item(PopupItem::new("empty-trash", "Empty Trash"));
            tx.popup_menu(menu, press, |s: &mut State, picked, _: &mut Tx| {
                if picked.as_deref() == Some("empty-trash") {
                    s.confirm_action = Some(ConfirmAction::EmptyTrash);
                }
            });
        })
        .child(icon(&icons::TRASH, 13.0).color(MC.muted))
        .child(
            text(tr(s, "ui.common.trash"))
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn sidebar_heading(label: &str, action_key: &'static str) -> El {
    row()
        .key(format!("heading-{label}"))
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .child(
            text(label.to_string())
                .font(type_::SECTION)
                .color(MC.faint)
                .grow(1.0),
        )
        .child(small_icon_button(
            action_key.into(),
            &icons::PLUS,
            "Add",
            move |s: &mut State, tx: &mut Tx| {
                if let Some(id) = s.create_folder_and_edit(None) {
                    tx.focus(format!("folder-rename-{id}"), true);
                }
            },
        ))
}

fn folder_color(name: &str) -> Color {
    let lower = name.to_ascii_lowercase();
    if lower.contains("javascript") || lower == "js" {
        rgb(240, 219, 79)
    } else if lower.contains("typescript") || lower == "ts" {
        rgb(87, 157, 211)
    } else if lower.contains("python") {
        rgb(82, 162, 197)
    } else if lower.contains("css") || lower.contains("html") {
        rgb(147, 105, 184)
    } else if lower.contains("go") {
        rgb(85, 190, 204)
    } else if lower.contains("shell") {
        rgb(126, 190, 108)
    } else if lower.contains("api") {
        rgb(222, 151, 83)
    } else {
        MC.muted
    }
}

fn tag_sidebar_row(s: &State, tag: &scripta_core::Tag) -> El {
    let id = tag.id;
    let name = tag.name.clone();
    let selected = s.selected_tag == Some(id);
    row()
        .key(format!("tag-{id}"))
        .role("listitem")
        .label(format!("Tag {name}"))
        .focusable(true)
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .gap(5.0)
        .radius(5.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_press(move |s: &mut State, _: &mut Tx| s.select_tag(id))
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_tag(id);
            let menu = PopupMenu::new().item(PopupItem::new("delete", "Delete"));
            tx.popup_menu(menu, press, move |s: &mut State, picked, _: &mut Tx| {
                if picked.as_deref() == Some("delete") {
                    s.confirm_action = Some(ConfirmAction::DeleteTag(id));
                }
            });
        })
        .child(icon(&icons::TAG, 12.0).color(MC.muted))
        .child(
            text(name.clone())
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn folder_context_menu(name: &str, default_language: &str, has_custom_icon: bool) -> PopupMenu {
    let language_picker = PopupMenu::picker(
        languages::LANGUAGES
            .iter()
            .map(|(display, value)| (*value, *display)),
        default_language,
    );
    let emojis = ["📁", "📂", "📝", "📌", "⭐", "🧠", "💡", "🚀", "🔥", "✅"];
    let icon_picker = PopupMenu::picker(
        emojis.iter().map(|emoji| (format!("icon-{emoji}"), *emoji)),
        "",
    );
    PopupMenu::new()
        .item(PopupItem::new("new-folder", "New Folder"))
        .separator()
        .item(PopupItem::new("rename", format!("Rename \"{name}\"")))
        .item(PopupItem::new("delete", format!("Delete \"{name}\"")))
        .separator()
        .item(PopupItem::new("browse-icon-catalog", "Set Custom Icon…"))
        .item(PopupItem::new("choose-icon-image", "Set Image Icon…"))
        .submenu("Quick Emoji Icon", icon_picker)
        .item(PopupItem::new("remove-custom-icon", "Remove Custom Icon").enabled(has_custom_icon))
        .separator()
        .submenu("Default Language", language_picker)
}

fn folder_sidebar_row(s: &State, folder: &scripta_core::Folder, depth: f32) -> El {
    let id = folder.id;
    let name = folder.name.clone();
    let selected = s.selected_folder == Some(id)
        || (s.selected_folders.len() > 1 && s.selected_folders.contains(&id));
    let color = folder_color(&name);
    let editing = s.editing_folder == Some(id);
    let has_children = s
        .vault_snap
        .folders()
        .iter()
        .any(|candidate| candidate.parent_id == Some(id));
    let menu_name = name.clone();
    let default_language = folder.default_language.clone();
    let has_custom_icon = folder.icon.is_some();
    let is_open = folder.is_open == 1;

    let content = if editing {
        text_input(&s.folder_name_edit, type_::BODY)
            .key(format!("folder-rename-{id}"))
            .label(format!("Rename folder {name}"))
            .single_line()
            .color(MC.text_strong)
            .grow(1.0)
            .h(18.0)
            .fill(Color::TRANSPARENT)
            .on_edit(|s: &mut State| &mut s.folder_name_edit)
            .on_submit(move |s: &mut State, _: &mut Tx| s.rename_folder(id))
    } else {
        text(name.clone())
            .font(type_::BODY)
            .color(if selected { MC.text_strong } else { MC.text })
            .grow(1.0)
            .shrink()
            .truncate()
            .into()
    };

    let icon_value = folder.icon.clone();
    let folder_icon_el: El = folder_icon_el(
        s.image_cache.as_ref(),
        &s.service().with_vault(|v| Ok(v.code_root().to_path_buf())).unwrap_or_default().join(&folder.path),
        icon_value.as_deref(),
        13.0,
        color,
    );
    let mut content_row = row()
        .w_full()
        .h_full()
        .center_y()
        .gap(4.0)
        .child(folder_icon_el)
        .child(content.clone());

    if has_children {
        content_row = row()
            .w_full()
            .h_full()
            .center_y()
            .gap(3.0)
            .child(
                row()
                    .key(format!("folder-disclosure-{id}"))
                    .role("button")
                    .label(if is_open {
                        "Collapse folder"
                    } else {
                        "Expand folder"
                    })
                    .focusable(true)
                    .size(13.0, 13.0)
                    .center()
                    .on_press(move |s: &mut State, _: &mut Tx| s.toggle_folder_open(id))
                    .child(
                        text(if is_open { "⌄" } else { "›" })
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(icon(&icons::FOLDER, 13.0).color(color))
            .child(content);
    }

    row()
        .key(format!("folder-{id}"))
        .role("treeitem")
        .label(format!("Folder {name}"))
        .focusable(true)
        .w_full()
        .h(
            if s.payload_hover_folder == Some(id)
                && s.payload_hover_folder_position != FolderDropPosition::Center
            {
                22.0
            } else {
                24.0
            },
        )
        .px(8.0)
        .pl(8.0 + depth * 13.0)
        .center_y()
        .radius(5.0)
        .fill(
            if selected
                || (s.payload_hover_folder == Some(id)
                    && s.payload_hover_folder_position == FolderDropPosition::Center)
            {
                MC.selected
            } else {
                Color::TRANSPARENT
            },
        )
        .hover(if selected { MC.selected } else { MC.hover })
        .accepts_payload(|_: &State, payload: &DragPayload| {
            payload.is::<SnippetDrag>() || payload.is::<FolderDrag>()
        })
        .on_payload_hover(
            move |s: &mut State, hover, tx: &mut Tx| match hover.phase() {
                PayloadHoverPhase::Enter | PayloadHoverPhase::Over => {
                    s.payload_hover_folder = Some(id);
                    // Upstream `getDropPosition`: folder-tree rows are
                    // containers, so the center band is the middle 40%.
                    s.payload_hover_folder_position =
                        if hover.downcast_ref::<FolderDrag>().is_some()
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
                    let collapsed = s
                        .vault_snap
                        .folders()
                        .iter()
                        .any(|folder| folder.id == id && folder.is_open == 0);
                    if collapsed
                        && s.folder_expand_deadline
                            .is_none_or(|(current, _)| current != id)
                    {
                        let deadline = tx.clock() + 0.6;
                        s.folder_expand_deadline = Some((id, deadline));
                        tx.wake_at(deadline);
                    }
                }
                PayloadHoverPhase::Leave => {
                    if s.payload_hover_folder == Some(id) {
                        s.payload_hover_folder = None;
                    }
                    if s.folder_expand_deadline
                        .is_some_and(|(current, _)| current == id)
                    {
                        s.folder_expand_deadline = None;
                    }
                }
            },
        )
        .on_payload_drop_as(move |s: &mut State, drag: &SnippetDrag, _, _: &mut Tx| {
            s.move_snippets_to_folder(&drag.0, Some(id));
        })
        .on_payload_drop_as(move |s: &mut State, drag: &FolderDrag, point, _: &mut Tx| {
            let position = if point.y < point.h * 0.3 {
                FolderDropPosition::Before
            } else if point.y > point.h * 0.7 {
                FolderDropPosition::After
            } else {
                FolderDropPosition::Center
            };
            s.move_folders_relative(&drag.0, id, position);
        })
        .on_drag_payload(move |s: &State| {
            // upstream: dragging a row inside a multi-selection drags all of
            // them in tree order; dragging outside it drags just that row
            let ids = if s.selected_folders.len() > 1 && s.selected_folders.contains(&id) {
                s.selected_folders.clone()
            } else {
                vec![id]
            };
            Some(DragPayload::tagged("masscode/folders", FolderDrag(ids)))
        })
        .drag_preview_label(
            if s.selected_folders.len() > 1 && s.selected_folders.contains(&id) {
                format!("{name}  {}", s.selected_folders.len())
            } else {
                name.clone()
            },
        )
        .on_press(move |s: &mut State, tx: &mut Tx| s.select_folder_click(id, tx))
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            if let Some(folder) = s
                .vault_snap
                .folders()
                .iter()
                .find(|folder| folder.id == id)
                .cloned()
            {
                s.editing_folder = Some(id);
                s.folder_name_edit.replace_text(folder.name);
                tx.focus(format!("folder-rename-{id}"), true);
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_folder(id);
            tx.popup_menu(
                folder_context_menu(&menu_name, &default_language, has_custom_icon),
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                    Some("new-folder") => {
                        if let Some(child) = s.create_folder_and_edit(Some(id)) {
                            tx.focus(format!("folder-rename-{child}"), true);
                        }
                    }
                    Some("rename") => {
                        if let Some(folder) = s
                            .vault_snap
                            .folders()
                            .iter()
                            .find(|folder| folder.id == id)
                            .cloned()
                        {
                            s.editing_folder = Some(id);
                            s.folder_name_edit.replace_text(folder.name);
                            tx.focus(format!("folder-rename-{id}"), true);
                        }
                    }
                    Some("delete") => s.confirm_action = Some(ConfirmAction::DeleteFolder(id)),
                    Some("remove-custom-icon") => s.set_folder_icon(id, None),
                    Some("choose-icon-image") => s.choose_folder_icon_image(id, tx),
                    Some("browse-icon-catalog") => {
                        s.open_icon_picker(IconPickerSpace::Code, id, tx)
                    }
                    Some(value) if value.starts_with("icon-") => {
                        let emoji = value.trim_start_matches("icon-");
                        s.set_folder_icon(id, Some(format!("emoji:{emoji}")));
                    }
                    Some(language) if languages::display_name(language).is_some() => {
                        s.set_folder_default_language(id, language);
                    }
                    _ => {}
                },
            );
        })
        .child(content_row)
}

fn folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .vault_snap
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .cloned()
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        let indicator = s.payload_hover_folder == Some(id)
            && s.payload_hover_folder_position != FolderDropPosition::Center;
        if indicator && s.payload_hover_folder_position == FolderDropPosition::Before {
            rows.push(drop_position_line(depth));
        }
        rows.push(folder_sidebar_row(s, &folder, depth));
        if indicator && s.payload_hover_folder_position == FolderDropPosition::After {
            rows.push(drop_position_line(depth));
        }
        if folder.is_open == 1 {
            rows.extend(folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

/// Upstream's between-line drop indicator: a 2px accent line at the insertion
/// boundary, inset by the row's depth indentation.
pub(crate) fn drop_position_line(depth: f32) -> El {
    row()
        .w_full()
        .h(2.0)
        .ml(8.0 + depth * 13.0)
        .fill(MC.accent)
        .into()
}

pub(crate) fn sidebar(s: &State) -> El {
    if s.sidebar_hidden {
        return col()
            .key("sidebar")
            .w(0.0)
            .h_full()
            .fill(Color::TRANSPARENT);
    }

    let library_rows = col()
        .key("library-rows")
        .w_full()
        .gap(1.0)
        .child(
            sidebar_row(
                "library-inbox".into(),
                &icons::INBOX,
                tr(s, "ui.common.inbox").into(),
                s.selected_folder.is_none()
                    && s.selected_tag.is_none()
                    && s.library_mode == LibraryMode::Inbox,
                0.0,
                MC.muted,
                |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Inbox),
            )
            .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<SnippetDrag>())
            .on_payload_drop_as(|s: &mut State, drag: &SnippetDrag, _, _: &mut Tx| {
                s.move_snippets_to_folder(&drag.0, None);
            }),
        )
        .child(sidebar_row(
            "library-favorites".into(),
            &icons::STAR,
            tr(s, "ui.common.favorites").into(),
            s.selected_folder.is_none()
                && s.selected_tag.is_none()
                && s.library_mode == LibraryMode::Favorites,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Favorites),
        ))
        .child(sidebar_row(
            "library-all".into(),
            &icons::LIBRARY,
            tr(s, "ui.spaces.code.allSnippets").into(),
            s.selected_folder.is_none()
                && s.selected_tag.is_none()
                && s.library_mode == LibraryMode::All,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::All),
        ))
        .child(trash_sidebar_row(s));

    let mut folder_col = col().key("folder-rows").w_full().gap(1.0);
    for row_el in folder_rows(s, None, 0.0) {
        folder_col = folder_col.child(row_el);
    }

    let mut tag_col = col().key("tag-rows").w_full().gap(1.0);
    for tag in s.vault_snap.tags() {
        tag_col = tag_col.child(tag_sidebar_row(s, tag));
    }

    col()
        .key("sidebar")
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
        .gap(2.0)
        .child(
            row()
                .key("sidebar-title")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(
                    text(tr(s, "ui.spaces.code.title"))
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(small_icon_button(
                    "import-vault".into(),
                    &icons::UPLOAD,
                    "Import",
                    |s: &mut State, _: &mut Tx| s.open_snippet_import_dialog(),
                )),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(8.0)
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
                        .child(library_rows),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(sidebar_heading(
                            &tr(s, "ui.common.folders").to_uppercase(),
                            "add-folder",
                        ))
                        .child(folder_col),
                ),
        )
        .child(divider_horizontal("sidebar-tags-divider"))
        .child(
            col()
                .w_full()
                .h(180.0)
                .gap(1.0)
                .py(4.0)
                .child(
                    text(tr(s, "ui.common.tags").to_uppercase())
                        .font(type_::SECTION)
                        .color(MC.faint)
                        .px(8.0)
                        .h(24.0),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(tag_col),
                ),
        )
        .child(
            row()
                .key("sidebar-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}
