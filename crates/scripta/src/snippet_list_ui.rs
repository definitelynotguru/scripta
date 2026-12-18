//! Snippet list rendering: context menus, rows, search placeholder, the snippet list itself. Extracted from main.rs — pure render functions.

use std::sync::LazyLock;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;

fn snippet_context_menu(favorited: bool, in_trash: bool) -> PopupMenu {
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
            .separator()
            .item(PopupItem::new("reveal", "Reveal in File Manager"))
            .item(PopupItem::new("copy", "Copy Snippet"))
            .item(PopupItem::new("copy-link", "Copy Snippet Link"))
            .separator()
            .item(PopupItem::new("duplicate", "Duplicate"));
    }
    menu = menu.item(PopupItem::new(
        "trash",
        if in_trash { "Delete" } else { "Move to Trash" },
    ));
    if in_trash {
        menu = menu.item(PopupItem::new("restore", "Restore"));
    }
    menu
}

fn snippet_row_content(snippet: &scripta_core::Snippet, location: &str, compact: bool) -> El {
    if snippet.pending_cloud_download {
        // massCode pendingCloudDownload rows: visible in the list but their
        // content is not local yet — dimmed with a download state instead of
        // fragment metadata
        let row_content = row()
            .w_full()
            .center_y()
            .gap(6.0)
            .child(icon(&icons::CLOUD, 13.0).color(MC.accent))
            .child(
                text(snippet.name.clone())
                    .font(type_::BODY)
                    .color(MC.faint)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(
                text("Downloading…")
                    .font(type_::LABEL)
                    .color(MC.accent)
                    .shrink(),
            );
        if !compact {
            return col().w_full().gap(6.0).child(row_content).child(
                text("Waiting for the cloud provider to download this file")
                    .font(type_::LABEL)
                    .color(MC.faint),
            );
        }
        return row_content;
    }
    if compact {
        return row()
            .w_full()
            .center_y()
            .gap(6.0)
            .child(
                text(snippet.name.clone())
                    .font(type_::BODY)
                    .color(MC.text_strong)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(if snippet.is_favorites == 1 {
                icon(&icons::STAR, 12.0).color(rgb(230, 190, 80))
            } else {
                text("").font(type_::LABEL)
            })
            .child(
                text(format_date(snippet.created_at))
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .shrink(),
            );
    }
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text(snippet.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(if snippet.is_favorites == 1 {
                    icon(&icons::STAR, 12.0).color(rgb(230, 190, 80))
                } else {
                    text("").font(type_::LABEL)
                }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(location.to_string())
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .grow(1.0),
                )
                .child(
                    text(format_date(snippet.created_at))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

fn snippet_row(s: &State, index: usize) -> El {
    let snippet = &s.visible[index];
    let id = snippet.id;
    let selected = s.selected_snippets.contains(&id) || s.selected_snippet == Some(id);
    let location = snippet
        .folder_id
        .and_then(|folder_id| {
            s.vault_snap
                .folders()
                .iter()
                .find(|folder| folder.id == folder_id)
        })
        .map_or_else(
            || {
                if snippet.is_deleted == 1 {
                    tr(s, "ui.common.trash").into()
                } else {
                    "Inbox".into()
                }
            },
            |folder| folder.name.clone(),
        );
    let favorited = snippet.is_favorites == 1;
    let in_trash = s.library_mode == LibraryMode::Trash;
    let compact = s.preferences.preferences().compact_list_mode;
    let card = col()
        .key(format!("snippet-card-{id}"))
        .role("listitem")
        .label(snippet.name.clone())
        .focusable(true)
        .w_full()
        .h_full()
        .px(10.0)
        .py(if compact { 3.0 } else { 7.0 })
        .gap(if compact { 0.0 } else { 6.0 })
        .radius(6.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_drag_payload(move |s: &State| {
            let ids = if s.selected_snippets.len() > 1 && s.selected_snippets.contains(&id) {
                s.selected_snippets.clone()
            } else {
                vec![id]
            };
            Some(DragPayload::tagged("masscode/snippets", SnippetDrag(ids)))
        })
        .drag_preview_label(snippet.name.clone())
        .on_press(move |s: &mut State, tx: &mut Tx| s.select_snippet_click(id, tx))
        .on_key(
            move |s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
                Key::Backspace | Key::Delete => {
                    let ids = s.action_target_ids(id);
                    if in_trash {
                        s.confirm_action = Some(ConfirmAction::DeleteSnippets(ids));
                    } else {
                        s.trash_or_restore(&ids, true);
                    }
                    true
                }
                Key::Down => {
                    s.move_snippet_selection(1, tx);
                    true
                }
                Key::Up => {
                    s.move_snippet_selection(-1, tx);
                    true
                }
                _ => false,
            },
        )
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            if !s.selected_snippets.contains(&id) {
                s.select_snippet(id);
            }
            tx.popup_menu(
                snippet_context_menu(favorited, in_trash),
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked {
                    Some("favorite") => {
                        let favorite = u8::from(s.library_mode != LibraryMode::Favorites);
                        let ids = s.action_target_ids(id);
                        s.set_favorite_for(&ids, favorite);
                    }
                    Some("trash") if in_trash => {
                        let ids = s.action_target_ids(id);
                        s.confirm_action = Some(ConfirmAction::DeleteSnippets(ids));
                    }
                    Some("trash") => {
                        let ids = s.action_target_ids(id);
                        s.trash_or_restore(&ids, true);
                    }
                    Some("restore") => {
                        let ids = s.action_target_ids(id);
                        s.trash_or_restore(&ids, false);
                    }
                    Some("reveal") => s.reveal_current_in_file_manager(),
                    Some("duplicate") => {
                        s.duplicate_current();
                        tx.focus("snippet-name", true);
                    }
                    Some("copy") => {
                        if let Some(snippet) = s.selected()
                            && let Some(fragment) = snippet.fragments.first()
                        {
                            tx.copy(fragment.value.clone());
                            s.toast(ToastKind::Success, "Copied to clipboard");
                            s.status = "Snippet copied".into();
                        }
                    }
                    Some("copy-link") => {
                        if let Some(snippet) = s.selected() {
                            tx.copy(format!("masscode://goto?snippetId={}", snippet.id));
                            s.toast(ToastKind::Success, "Copied to clipboard");
                            s.status = "Snippet link copied".into();
                        }
                    }
                    _ => {}
                },
            );
        })
        .child(snippet_row_content(snippet, &location, compact));
    col()
        .key(format!("snippet-row-{id}"))
        .w_full()
        .h(if compact { 37.0 } else { 61.0 })
        .px(8.0)
        .child(card.h(if compact { 36.0 } else { 60.0 }))
        .child(row().h(1.0).w_full().fill(if selected {
            Color::TRANSPARENT
        } else {
            MC.border
        }))
}

fn search_placeholder(s: &State) -> String {
    // upstream searchContextLabel precedence: tag, then folder, then library
    if let Some(tag_id) = s.selected_tag {
        if let Some(tag) = s.vault_snap.tags().iter().find(|tag| tag.id == tag_id) {
            return format!("Search in #{}", tag.name);
        }
    }
    if let Some(id) = s.selected_folder {
        if let Some(folder) = s.vault_snap.folders().iter().find(|folder| folder.id == id) {
            return format!("Search in {}", folder.name);
        }
    }
    match s.library_mode {
        LibraryMode::None => "Search".into(),
        LibraryMode::Inbox => "Search in Inbox".into(),
        LibraryMode::Favorites => "Search in Favorites".into(),
        LibraryMode::All => "Search in All Snippets".into(),
        LibraryMode::Trash => "Search in Trash".into(),
    }
}

pub(crate) fn snippet_list(s: &State) -> El {
    let placeholder = search_placeholder(s);
    let search = text_input(&s.query, type_::BODY)
        .key("search")
        .label("Search snippets")
        .placeholder(placeholder, MC.faint)
        .single_line()
        .color(MC.text_strong)
        .w(0.0)
        .grow(1.0)
        .h(26.0)
        .px(2.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, tx: &mut Tx| {
            if s.query.text.is_empty() {
                s.search_deadline = None;
                s.refresh_visible();
            } else {
                let deadline = tx.clock() + 0.2;
                s.search_deadline = Some(deadline);
                tx.wake_at(deadline);
            }
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Down => {
                s.move_snippet_selection(1, tx);
                true
            }
            Key::Up => {
                s.move_snippet_selection(-1, tx);
                true
            }
            Key::Escape => {
                s.query.replace_text("");
                s.search_deadline = None;
                s.refresh_visible();
                true
            }
            _ => false,
        });

    let rows = col()
        .key("snippet-rows")
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.visible.len(),
            61.0,
            |s: &State, index| format!("snippet-{}", s.visible[index].id).into(),
            move |s: &State, index| snippet_row(s, index),
        );

    col()
        .key("snippet-list")
        .w(s.list_width)
        .h_full()
        .fill(MC.list)
        .child(
            row()
                .key("snippet-list-search")
                .w_full()
                .h(37.0)
                .px(10.0)
                .center_y()
                .gap(7.0)
                .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
                .child(search)
                .child(if s.query.text.is_empty() {
                    text("").font(type_::LABEL)
                } else {
                    small_icon_button(
                        "clear-search".into(),
                        &icons::X,
                        "Clear search",
                        |s: &mut State, _: &mut Tx| {
                            s.query.replace_text("");
                            s.search_deadline = None;
                            s.refresh_visible();
                        },
                    )
                })
                .child(small_icon_button(
                    "cycle-sort-field".into(),
                    &icons::TEXT,
                    "Cycle sort field",
                    |s: &mut State, _: &mut Tx| s.cycle_sort_field(),
                ))
                .child(small_icon_button(
                    "toggle-sort-order".into(),
                    if s.order == ContentSortOrder::Asc {
                        &icons::CHEVRON_UP
                    } else {
                        &icons::CHEVRON_DOWN
                    },
                    "Toggle sort order",
                    |s: &mut State, _: &mut Tx| s.toggle_sort_order(),
                ))
                .child(small_icon_button(
                    "new-snippet".into(),
                    &icons::PLUS,
                    "New snippet",
                    |s: &mut State, tx: &mut Tx| {
                        s.new_snippet();
                        tx.focus("snippet-name", true);
                    },
                )),
        )
        .child(divider_horizontal("list-header-divider"))
        .child(if s.visible.is_empty() {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .child(text("No snippets").font(type_::BODY).color(MC.muted))
        } else {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .on_scroll_offset(|pos: rune::ScrollPos| track_list_scroll("snippet-rows", pos.offset[1]))
                .child(rows)
        })
}
