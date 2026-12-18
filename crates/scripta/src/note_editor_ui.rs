//! Note editor and detail: editor context menus/formatting commands, the note detail view, presentation mode, the notes space layout. Extracted from main.rs.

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
use crate::overlays_ui::note_tag_suggestions_overlay;

fn menu_shortcut(shortcut: &str) -> rune::Shortcut {
    shortcut.parse().expect("valid menu shortcut")
}

fn note_editor_context_menu(
    s: &mut State,
    ctx: &rune::FieldMenuContext,
    _menu: PopupMenu,
) -> PopupMenu {
    let has_selection = ctx.selection().0 != ctx.selection().1;
    let format = PopupMenu::new()
        .item(PopupItem::new("bold", "Bold").key_equivalent(menu_shortcut("mod+b")))
        .item(PopupItem::new("italic", "Italic").key_equivalent(menu_shortcut("mod+i")))
        .item(
            PopupItem::new("strikethrough", "Strikethrough")
                .key_equivalent(menu_shortcut("mod+shift+s")),
        )
        .item(PopupItem::new("highlight", "Highlight").key_equivalent(menu_shortcut("mod+shift+h")))
        .item(PopupItem::new("code", "Code").key_equivalent(menu_shortcut("mod+e")))
        .item(PopupItem::new("link", "Link").key_equivalent(menu_shortcut("mod+k")))
        .separator()
        .item(PopupItem::new("clear-formatting", "Clear formatting").enabled(has_selection));

    let heading_level = scripta_core::note_editor_heading_level(&s.notes.editor.text, ctx.caret());
    let mut paragraph = PopupMenu::new()
        .item(PopupItem::new("bullet-list", "Bullet list"))
        .item(PopupItem::new("numbered-list", "Numbered list"))
        .item(PopupItem::new("task-list", "Task list"))
        .separator();
    for level in 1..=6usize {
        paragraph = paragraph.item(
            PopupItem::new(format!("heading-{level}"), format!("Heading {level}"))
                .checked(heading_level == level),
        );
    }
    paragraph = paragraph
        .item(PopupItem::new("body", "Body").checked(heading_level == 0))
        .separator()
        .item(PopupItem::new("quote", "Quote"));

    let insert = PopupMenu::new()
        .item(PopupItem::new("table", "Table"))
        .item(PopupItem::new("callout", "Callout"))
        .item(PopupItem::new("horizontal-rule", "Horizontal rule"))
        .separator()
        .item(PopupItem::new("code-block", "Code block"));

    let menu = PopupMenu::new().submenu("Format", format);
    if let Some(table) = scripta_core::note_table_cell_context(&s.notes.editor.text, ctx.caret()) {
        use scripta_core::NoteTableColumnAlignment as Alignment;
        let table_menu = PopupMenu::new()
            .item(
                PopupItem::new("table-insert-row-above", "Insert row above")
                    .enabled(!table.is_header),
            )
            .item(PopupItem::new("table-insert-row-below", "Insert row below"))
            .item(PopupItem::new("table-delete-row", "Delete row").enabled(!table.is_header))
            .separator()
            .item(PopupItem::new(
                "table-insert-column-left",
                "Insert column left",
            ))
            .item(PopupItem::new(
                "table-insert-column-right",
                "Insert column right",
            ))
            .item(
                PopupItem::new("table-delete-column", "Delete column")
                    .enabled(table.can_delete_column),
            )
            .separator()
            .item(
                PopupItem::new("table-align-left", "Align left")
                    .checked(table.alignment == Alignment::Left),
            )
            .item(
                PopupItem::new("table-align-center", "Align center")
                    .checked(table.alignment == Alignment::Center),
            )
            .item(
                PopupItem::new("table-align-right", "Align right")
                    .checked(table.alignment == Alignment::Right),
            );
        menu.submenu("Table", table_menu)
    } else {
        menu.submenu("Paragraph", paragraph)
            .separator()
            .submenu("Insert", insert)
    }
}

fn apply_note_editor_command(
    s: &mut State,
    id: &str,
    selection: (usize, usize),
    position: usize,
    tx: &mut Tx,
) -> bool {
    let result = if id.starts_with("table-") {
        run_note_table_command(id, &s.notes.editor.text, position)
    } else {
        run_note_editor_command(id, &s.notes.editor.text, selection)
    };
    let Some(result) = result else {
        return false;
    };
    if result.changed && result.text != s.notes.editor.text {
        s.notes.editor.replace_text_recorded(result.text);
        s.notes.editor
            .set_selection(result.selection.0, result.selection.1);
        s.mark_note_dirty(tx);
        s.update_note_link_picker();
    }
    tx.focus("note-editor", false);
    true
}

fn note_editor_menu_pick(s: &mut State, id: &str, ctx: &rune::FieldMenuContext, tx: &mut Tx) {
    apply_note_editor_command(s, id, ctx.selection(), ctx.caret(), tx);
}

fn note_editor_format_shortcut(ev: &KeyEvent) -> Option<&'static str> {
    if !ev.mods.cmd || ev.mods.alt {
        return None;
    }
    let character = match &ev.key {
        Key::Command(character) => Some(*character),
        Key::Text(text) if text.chars().count() == 1 => text.chars().next(),
        _ => None,
    }?
    .to_ascii_lowercase();
    match (character, ev.mods.shift) {
        ('b', false) => Some("bold"),
        ('i', false) => Some("italic"),
        ('s', true) => Some("strikethrough"),
        ('h', true) => Some("highlight"),
        ('e', false) => Some("code"),
        ('k', false) => Some("link"),
        _ => None,
    }
}

fn note_detail(s: &State) -> El {
    let Some(note) = s.selected_note_obj().cloned() else {
        return col()
            .key("note-empty")
            .w(0.0)
            .grow(1.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("Select or create a note")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };
    let id = note.id;
    let _in_trash = note.is_deleted == 1;
    let header = row()
        .key("note-header")
        .h(52.0)
        .px(14.0)
        .center_y()
        .gap(8.0)
        .child(
            text_input(&s.notes.name_edit, type_::TITLE)
                .key("note-title")
                .label("Note title")
                .single_line()
                .color(MC.text_strong)
                .grow(1.0)
                .h(30.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut State| &mut s.notes.name_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_note_dirty(tx)),
        )
        .child(small_icon_button(
            "note-mindmap-toggle".into(),
            &icons::NETWORK,
            if s.notes.mindmap_open {
                "Close mindmap"
            } else {
                "Open mindmap"
            },
            |s: &mut State, _: &mut Tx| s.notes.mindmap_open = !s.notes.mindmap_open,
        ))
        .child(small_icon_button(
            "note-presentation-toggle".into(),
            &icons::PRESENTATION,
            "Open presentation",
            |s: &mut State, _: &mut Tx| s.notes.presentation_open = true,
        ))
        .child(small_icon_button(
            "note-panel-left-toggle".into(),
            &icons::PANEL_LEFT,
            "Toggle sidebar",
            |s: &mut State, _: &mut Tx| s.sidebar_hidden = !s.sidebar_hidden,
        ))
        .child(small_icon_button(
            "note-inspector-toggle".into(),
            &icons::PANEL_RIGHT,
            "Toggle note inspector",
            |s: &mut State, _: &mut Tx| s.notes.inspector_open = !s.notes.inspector_open,
        ));

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let (link_transform, link_key) = note_link_transform(s);
    let body = if s.notes.mindmap_open {
        note_mindmap(s, &note)
    } else if s.notes.editor_mode.editable() {
        let notes_editor_preferences = s.preferences.preferences();
        let editor = text_input(
            &s.notes.editor,
            notes_editor_text_style(notes_editor_preferences),
        )
        .key("note-editor")
        .multi_caret_click(rune::MultiCaretClick::Primary)
        .label("Markdown note editor")
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(14.0)
        .py(12.0)
        .fill(MC.editor)
        .return_inserts_newline(true)
        .spans({
            let mut spans = markdown_editor_spans(
                &s.notes.editor.text,
                notes_editor_preferences.notes_editor_font_size,
            );
            if s.notes.editor_mode == NotesEditorMode::LivePreview {
                let caret = if s.notes.editor.focused {
                    s.notes.editor.range().0
                } else {
                    usize::MAX
                };
                spans.extend(internal_link_pill_spans(&s.notes.editor.text, caret));
            }
            spans
        })
        .span_styles(markdown_editor_span_styles(
            &s.notes.editor.text,
            &notes_editor_preferences.notes_editor_font_family,
            &notes_editor_preferences.notes_editor_code_font_family,
            s.notes.editor_mode == NotesEditorMode::Raw,
        ))
        .rich_style(RichStyle {
            code_bg: Color::TRANSPARENT,
            code_block_bg: Color::TRANSPARENT,
            ..RichStyle::default()
        })
        .code_block_style(
            CodeBlockStyle::new()
                .line_numbers(
                    s.notes.editor_mode == NotesEditorMode::Raw
                        && notes_editor_preferences.notes_editor_line_numbers,
                )
                .padding(0.0, 0.0)
                .spacing(0.0)
                .line_number_color(MC.faint)
                .gutter_divider(Color::TRANSPARENT),
        )
        .on_edit(|s: &mut State| &mut s.notes.editor)
        .on_input_paste(|s: &mut State, content, tx| s.paste_note_image(content, tx))
        .on_input_press(|s: &mut State, press: &rune::InputPress, tx: &mut Tx| {
            if s.notes.editor_mode != NotesEditorMode::LivePreview {
                return false;
            }
            let Some(offset) = press.glyph_offset().or_else(|| press.offset()) else {
                return false;
            };
            let caret = if s.notes.editor.focused {
                s.notes.editor.range().0
            } else {
                usize::MAX
            };
            if markdown_live_line_active(&s.notes.editor.text, caret, offset) {
                return false;
            }
            if !press.mods().cmd
                && let Some((marker, checked)) =
                    markdown_task_marker_at(&s.notes.editor.text, offset)
            {
                s.notes.editor.set_selection(marker, marker + 1);
                s.notes.editor.insert(if checked { " " } else { "x" });
                s.mark_note_dirty(tx);
                return true;
            }
            if press.mods().cmd {
                if let Some(url) = markdown_external_url_at(&s.notes.editor.text, offset) {
                    if let Err(error) = tx.open_url(&url) {
                        s.status = format!("Could not open link: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                    }
                    return true;
                }
                if let Some(link) = find_internal_links(&s.notes.editor.text)
                    .into_iter()
                    .find(|link| (link.from..=link.to).contains(&offset))
                {
                    let items = internal_link_lookup_items(s);
                    let linker_folder_path = s
                        .selected_note_obj()
                        .map(|note| note_folder_path(&s.notes_snap, note.folder_id))
                        .unwrap_or_default();
                    let replacement =
                        internal_link_markdown_replacement(&link, &items, &linker_folder_path);
                    if let Some(url_start) = replacement.rfind("](") {
                        let url = replacement[url_start + 2..replacement.len().saturating_sub(1)]
                            .to_string();
                        s.open_internal_url(&url, tx);
                    }
                    return true;
                }
            }
            false
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
            if let Some(command) = note_editor_format_shortcut(ev) {
                let selection = s.notes.editor.range();
                return apply_note_editor_command(s, command, selection, selection.0, tx);
            }
            if ev.key != Key::Tab {
                return false;
            }
            let indent_size = s.preferences.preferences().notes_editor_indent_size.max(1) as usize;
            let (start, end) = s.notes.editor.range();
            if ev.mods.shift {
                let line_start = s.notes.editor.text[..start]
                    .rfind('\n')
                    .map_or(0, |index| index + 1);
                let removable = s.notes.editor.text[line_start..]
                    .chars()
                    .take(indent_size)
                    .take_while(|ch| *ch == ' ')
                    .count();
                if removable > 0 {
                    s.notes.editor
                        .set_selection(line_start, line_start + removable);
                    s.notes.editor.insert("");
                    s.notes.editor.set_selection(
                        start.saturating_sub(removable),
                        start.saturating_sub(removable),
                    );
                    s.mark_note_dirty(tx);
                }
            } else {
                s.notes.editor.set_selection(start, end);
                s.notes.editor.insert(&" ".repeat(indent_size));
                s.mark_note_dirty(tx);
            }
            s.update_note_link_picker();
            true
        })
        .on_input_change(|s: &mut State, tx: &mut Tx| {
            s.mark_note_dirty(tx);
            s.update_note_link_picker();
        })
        .field_menu(note_editor_context_menu, note_editor_menu_pick);
        let editor = if s.notes.editor_mode == NotesEditorMode::LivePreview {
            let caret = if s.notes.editor.focused {
                s.notes.editor.range().0
            } else {
                usize::MAX
            };
            let (mut concealed, replacements) =
                markdown_live_preview_projection(&s.notes.editor.text, caret);
            let blocks = markdown_live_blocks(&s.notes.editor.text, caret);
            let note_image_context = s.selected_note_obj().and_then(|note| {
                s.service()
                    .with_notes(|v| {
                        Ok(v.note_absolute_path(note.id)
                            .map(|path| (v.notes_root().to_path_buf(), path)))
                    })
                    .ok()
                    .flatten()
            });
            let mut line_widgets = Vec::new();
            for (index, block) in blocks.iter().enumerate() {
                let widget = match &block.kind {
                    MarkdownLiveBlockKind::Table => {
                        markdown_live_table_widget(&block.source, index, s.notes.live_widget_width)
                    }
                    MarkdownLiveBlockKind::Mermaid => {
                        markdown_live_mermaid_widget(&block.source, index, s.notes.live_widget_width)
                    }
                    MarkdownLiveBlockKind::Image { target, alt } => {
                        note_image_context.as_ref().and_then(|(root, path)| {
                            markdown_live_image_widget(
                                target,
                                alt,
                                index,
                                s.notes.live_widget_width,
                                &s.image_cache,
                                &s.drawings,
                                root,
                                path,
                            )
                        })
                    }
                };
                let conceal_source =
                    widget.is_some() || !matches!(block.kind, MarkdownLiveBlockKind::Image { .. });
                if conceal_source {
                    concealed.push(block.range.clone());
                }
                if let Some((height, child)) = widget {
                    let drawing_open_id = match &block.kind {
                        MarkdownLiveBlockKind::Image { target, .. } => target
                            .strip_prefix("masscode://drawing/")
                            .map(percent_decode_path),
                        _ => None,
                    };
                    line_widgets.push((block.anchor, height, child, drawing_open_id));
                }
            }
            let mut editor = editor.conceal(concealed).replace_ranges(replacements);
            for (anchor, height, child, drawing_open_id) in line_widgets {
                let child = child
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if tx.mods().primary()
                            && let Some(id) = drawing_open_id.clone()
                        {
                            s.select_space(Space::Drawings);
                            s.select_drawing(id);
                        } else {
                            s.reveal_note_editor_position(anchor, tx);
                        }
                    })
                    .on_layout_tx(|s: &mut State, rect, _| {
                        s.notes.live_widget_width = rect[2];
                    });
                editor = editor.line_widget(anchor, height, child);
            }
            editor
        } else {
            editor
        };
        let editor = if s.notes.editor_mode == NotesEditorMode::LivePreview
            && notes_editor_preferences.notes_editor_limit_width
        {
            editor.max_w(700.0).self_center()
        } else {
            editor
        };
        if let Some(picker) = note_link_picker_overlay(s) {
            col()
                .key("note-editor-with-link-picker")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(editor)
                .child(picker)
                .into()
        } else {
            editor
        }
    } else {
        let notes_editor_preferences = s.preferences.preferences();
        let markdown_width = (s.notes.preview_width - 36.0).clamp(120.0, 680.0);
        let markdown_style = MarkdownStyle::from_kit(&KIT).diagram_max_width(markdown_width);
        let preview_image_context = s.selected_note_obj().and_then(|note| {
            s.service()
                .with_notes(|v| {
                    Ok(v.note_absolute_path(note.id)
                        .map(|path| (v.notes_root().to_path_buf(), path)))
                })
                .ok()
                .flatten()
        });
        let preview_image_cache = s.image_cache.clone();
        let preview_drawings = s.drawings.clone();
        let preview_content = col()
            .key("note-preview-content")
            .w_full()
            .px(18.0)
            .py(16.0)
            .on_layout_tx(|s: &mut State, rect, _| {
                s.notes.preview_width = rect[2];
            })
            .child(
                Markdown::new(s.notes.editor.text.clone())
                    .style(markdown_style)
                    // upstream is a web app: all rendered preview text is
                    // selectable/copyable. Copying copies the rendered text
                    // (copy_source stays off), matching browser semantics.
                    .selectable(true)
                    .images(move |source| {
                        let (root, path) = preview_image_context.as_ref()?;
                        let image = embedded_note_image_for_source(
                            &preview_image_cache,
                            &preview_drawings,
                            root,
                            path,
                            source,
                            (markdown_width / 24.0).ceil() * 24.0,
                        )?;
                        if !image.is_ready() && image.error().is_none() {
                            let _ = image.wait();
                        }
                        Some(image)
                    })
                    .input_transform(link_transform)
                    .image_frame(|element, frame| {
                        if let Some(encoded_id) = frame.src.strip_prefix("masscode://drawing/") {
                            let id = percent_decode_path(encoded_id);
                            element
                                .key(format!("note-drawing-preview-{id}"))
                                .role("button")
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.select_space(Space::Drawings);
                                    s.select_drawing(id.clone());
                                })
                        } else {
                            element
                        }
                    })
                    .link_pill(|url| {
                        (url.starts_with("masscode-note:")
                            || url.starts_with("masscode-snippet:")
                            || url.starts_with("masscode-http:")
                            || url.starts_with("masscode-planned:"))
                        .then(|| {
                            (
                                if url.starts_with("masscode-note:missing:") {
                                    PillStyle::new()
                                        .bg(MC.danger.alpha(0.14))
                                        .ring(MC.danger.alpha(0.42), 1.0)
                                        .radius(999.0)
                                } else {
                                    PillStyle::new()
                                        .bg(MC.accent.alpha(0.22))
                                        .ring(MC.accent.alpha(0.45), 1.0)
                                        .radius(999.0)
                                },
                                None,
                            )
                        })
                    })
                    .link_pill_key(link_key)
                    .selectable(true)
                    .on_link_hover(|s: &mut State, url, rect, tx: &mut Tx| {
                        if let Some((url, rect)) = url.zip(rect) {
                            let url = url.to_string();
                            let can_open = note_link_hover_content(s, &url).is_some();
                            s.notes.link_hover_target = Some((url, rect));
                            s.notes.link_hover_close_deadline = None;
                            tx.cancel_wake(NOTE_LINK_PREVIEW_CLOSE_WAKE);
                            if can_open && s.notes.link_primary_modifier {
                                s.schedule_note_link_preview_open(tx.clock(), tx);
                            } else {
                                s.notes.link_hover_open_deadline = None;
                                tx.cancel_wake(NOTE_LINK_PREVIEW_OPEN_WAKE);
                            }
                        } else {
                            s.notes.link_hover_target = None;
                            s.notes.link_hover_open_deadline = None;
                            tx.cancel_wake(NOTE_LINK_PREVIEW_OPEN_WAKE);
                            if s.notes.link_hover.is_some() && !s.notes.link_hover_popup {
                                s.schedule_note_link_preview_close(tx.clock(), tx);
                            }
                        }
                    })
                    .on_link_hover_key("notes-internal-links")
                    .on_link_tx(|s: &mut State, url, tx: &mut Tx| {
                        if tx.mods().cmd {
                            s.open_internal_url(url, tx);
                        }
                    })
                    .on_task(|s: &mut State, _: &str, offset: usize, checked: bool| {
                        let marker = offset + 1;
                        if marker < s.notes.editor.text.len() {
                            let mut source = s.notes.editor.text.clone();
                            source
                                .replace_range(marker..marker + 1, if checked { "x" } else { " " });
                            s.notes.editor.replace_text(source);
                            s.notes.dirty = true;
                        }
                    })
                    .build(&KIT),
            );
        let preview_content = if notes_editor_preferences.notes_editor_limit_width {
            preview_content.max_w(700.0).self_center()
        } else {
            preview_content
        };
        let preview = col()
            .key("note-preview-scroll")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(preview_content);
        let preview_shell = col()
            .key("note-preview-with-link-hover")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(preview);
        if let Some(hover) = note_link_hover_overlay(s, !note.tags.is_empty()) {
            preview_shell.child(hover).into()
        } else {
            preview_shell.into()
        }
    };

    let body_area: El = if s.notes.inspector_open {
        row()
            .key("note-body-with-inspector")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .on_layout_tx(|s: &mut State, rect, _| {
                s.notes_workspace_width = rect[2];
            })
            .child(body)
            .child(note_inspector_resize_handle())
            .child(note_inspector(s, &note))
            .into()
    } else {
        body
    };

    let words = s.notes.editor.text.split_whitespace().count();
    let symbols = s.notes.editor.text.chars().count();
    let mut detail = col()
        .key("note-detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(header);
    let mut tags_row = row()
        .key("note-tags-row")
        .h(32.0)
        .px(14.0)
        .center_y()
        .gap(7.0);
    for (tag_index, tag_id) in note.tags.iter().enumerate() {
        let Some(tag) = s.notes_snap.tags().iter().find(|tag| tag.id == *tag_id) else {
            continue;
        };
        let tag_id = *tag_id;
        let warning = s.notes.tag_warning_index == Some(tag_index);
        tags_row = tags_row.child(
            row()
                .key(format!("note-chip-{tag_id}"))
                .role("button")
                .label(format!("Remove tag {}", tag.name))
                .help("Remove tag")
                .focusable(true)
                .h(20.0)
                .px(7.0)
                .center_y()
                .gap(4.0)
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .border(if warning { 1.0 } else { 0.0 }, MC.accent)
                .on_press(move |s: &mut State, _: &mut Tx| s.remove_note_tag(id, tag_id))
                .child(text(tag.name.clone()).font(type_::LABEL).color(MC.text))
                .child(text("×").font(type_::LABEL).color(MC.faint)),
        );
    }
    tags_row = tags_row.child(
        text_input(&s.notes.tag_edit, type_::LABEL)
            .key("note-tag-input")
            .label("Add note tag")
            .placeholder(
                if note.tags.is_empty() {
                    "Add tag..."
                } else {
                    ""
                },
                MC.faint,
            )
            .single_line()
            .color(MC.text)
            .w(0.0)
            .grow(1.0)
            .min_w(80.0)
            .h(20.0)
            .fill(Color::TRANSPARENT)
            .on_edit(|s: &mut State| &mut s.notes.tag_edit)
            .on_input_change(move |s: &mut State, _: &mut Tx| {
                s.notes.tag_backspace_armed = false;
                s.notes.tag_warning_index = None;
                s.notes.tag_suggestion_index = -1;
                s.notes.tag_suggestions_open = !s.notes.tag_edit.text.trim().is_empty();
            })
            .on_input_key(
                move |s: &mut State, ev: &KeyEvent, _: &mut Tx| match ev.key {
                    Key::Down if !s.note_tag_suggestions(id).is_empty() => {
                        s.move_note_tag_suggestion(id, 1);
                        true
                    }
                    Key::Up if !s.note_tag_suggestions(id).is_empty() => {
                        s.move_note_tag_suggestion(id, -1);
                        true
                    }
                    Key::Enter => s.choose_note_tag_suggestion(id),
                    Key::Escape => {
                        s.notes.tag_edit.replace_text("");
                        s.notes.tag_suggestions_open = false;
                        s.notes.tag_suggestion_index = -1;
                        s.notes.tag_backspace_armed = false;
                        s.notes.tag_warning_index = None;
                        true
                    }
                    Key::Backspace => s.arm_or_remove_last_note_tag(id),
                    _ => {
                        s.notes.tag_backspace_armed = false;
                        s.notes.tag_warning_index = None;
                        false
                    }
                },
            )
            .on_focus_change(|s: &mut State, focused, tx: &mut Tx| {
                if focused {
                    s.notes.tag_suggestions_open = !s.notes.tag_edit.text.trim().is_empty();
                    s.notes.tag_close_deadline = None;
                } else if s.notes.tag_suggestions_open {
                    let deadline = tx.clock() + 0.2;
                    s.notes.tag_close_deadline = Some(deadline);
                    tx.wake_at(deadline);
                }
            })
            .on_submit(move |s: &mut State, _: &mut Tx| s.submit_note_tag(id)),
    );
    detail = detail.child(tags_row);
    if note.properties.get("type").and_then(|value| value.as_str()) == Some("task") {
        detail = detail.child(note_task_metadata_bar(s, &note));
    }
    let detail = detail
        .child(divider_horizontal("note-header-divider"))
        .child(body_area)
        .child(
            row()
                .key("note-footer")
                .h(28.0)
                .px(14.0)
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .key("note-editor-mode-menu")
                        .role("button")
                        .label(format!("Notes editor mode: {}", s.notes.editor_mode.label()))
                        .focusable(true)
                        .h(22.0)
                        .px(6.0)
                        .center_y()
                        .gap(4.0)
                        .radius(4.0)
                        .fill(Color::TRANSPARENT)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            let current = s.notes.editor_mode;
                            let menu = PopupMenu::new()
                                .item(
                                    PopupItem::new("mode-raw", "Raw")
                                        .checked(current == NotesEditorMode::Raw),
                                )
                                .item(
                                    PopupItem::new("mode-live-preview", "Live Preview")
                                        .checked(current == NotesEditorMode::LivePreview),
                                )
                                .item(
                                    PopupItem::new("mode-preview", "Preview")
                                        .checked(current == NotesEditorMode::Preview),
                                );
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 790.0, y: 700.0 },
                                |s: &mut State, picked, _: &mut Tx| {
                                    let mode = match picked.as_deref() {
                                        Some("mode-raw") => Some(NotesEditorMode::Raw),
                                        Some("mode-live-preview") => {
                                            Some(NotesEditorMode::LivePreview)
                                        }
                                        Some("mode-preview") => Some(NotesEditorMode::Preview),
                                        _ => None,
                                    };
                                    if let Some(mode) = mode {
                                        s.set_note_editor_mode(mode);
                                    }
                                },
                            );
                        })
                        .child(icon(&icons::PENCIL, 13.0).color(MC.faint))
                        .child(icon(&icons::CHEVRON_DOWN, 10.0).color(MC.faint)),
                )
                .child(spacer().w(0.0))
                .child(
                    text(format!("Words {words}, Symbols {symbols}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );
    if let Some(suggestions) = note_tag_suggestions_overlay(s) {
        detail.child(suggestions)
    } else {
        detail
    }
}

fn laser_points(radius: f32) -> Vec<[f32; 2]> {
    (0..20)
        .map(|index| {
            let angle = index as f32 / 20.0 * std::f32::consts::TAU;
            [radius + angle.cos() * radius, radius + angle.sin() * radius]
        })
        .collect()
}

fn note_presentation(s: &State) -> El {
    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let Some(note) = s.selected_note_obj() else {
        return col()
            .key("notes-presentation-empty")
            .w_full()
            .grow(1.0)
            .center()
            .fill(MC.editor)
            .child(text("No note selected").font(type_::BODY).color(MC.muted))
            .into();
    };
    let ids = s
        .notes.visible
        .iter()
        .map(|note| note.id)
        .collect::<Vec<_>>();
    let index = ids
        .iter()
        .position(|id| Some(*id) == s.selected_note)
        .unwrap_or(0);
    let (link_transform, link_key) = note_link_transform(s);
    let content = col()
        .key("notes-presentation-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .center()
        .py(28.0)
        .child(
            col()
                .key("notes-presentation-content")
                .w(760.0)
                .scale(s.notes.presentation_zoom)
                .child(
                    Markdown::new(s.notes.editor.text.clone())
                        .selectable(true)
                        .input_transform(link_transform)
                        .link_pill(|url| {
                            (url.starts_with("masscode-note:")
                                || url.starts_with("masscode-snippet:")
                                || url.starts_with("masscode-http:")
                                || url.starts_with("masscode-planned:"))
                            .then(|| {
                                (
                                    if url.starts_with("masscode-note:missing:") {
                                        PillStyle::new()
                                            .bg(MC.danger.alpha(0.14))
                                            .ring(MC.danger.alpha(0.42), 1.0)
                                            .radius(999.0)
                                    } else {
                                        PillStyle::new()
                                            .bg(MC.accent.alpha(0.22))
                                            .ring(MC.accent.alpha(0.45), 1.0)
                                            .radius(999.0)
                                    },
                                    None,
                                )
                            })
                        })
                        .link_pill_key(link_key)
                        .selectable(true)
                        .on_link(|s: &mut State, url| {
                            if let Some(id) = url
                                .strip_prefix("masscode-note:")
                                .and_then(|id| id.parse::<Id>().ok())
                            {
                                s.select_note(id);
                            }
                        })
                        .build(&KIT),
                ),
        );
    let mut root = col()
        .key("notes-presentation")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.editor)
        .on_pointer_move_local(|s: &mut State, pointer, tx: &mut Tx| {
            s.notes.presentation_pointer = [pointer.x, pointer.y];
            if s.notes.presentation_laser {
                tx.instant();
            }
        })
        .child(content)
        .child(
            row()
                .key("notes-presentation-controls")
                .h(40.0)
                .px(24.0)
                .center_y()
                .gap(5.0)
                .fill(MC.sidebar)
                .child(small_icon_button(
                    "notes-presentation-fullscreen".into(),
                    &icons::MAXIMIZE,
                    "Toggle fullscreen",
                    |_: &mut State, tx: &mut Tx| tx.toggle_full_screen(),
                ))
                .child(small_icon_button(
                    "notes-presentation-prev".into(),
                    &icons::ARROW_LEFT,
                    "Previous note",
                    |s: &mut State, _: &mut Tx| s.presentation_step(-1),
                ))
                .child(small_icon_button(
                    "notes-presentation-next".into(),
                    &icons::ARROW_RIGHT,
                    "Next note",
                    |s: &mut State, _: &mut Tx| s.presentation_step(1),
                ))
                .child(small_icon_button(
                    "notes-presentation-laser".into(),
                    &icons::ZAP,
                    "Toggle laser pointer",
                    |s: &mut State, _: &mut Tx| {
                        s.notes.presentation_laser = !s.notes.presentation_laser;
                    },
                ))
                .child(small_icon_button(
                    "notes-presentation-zoom-out".into(),
                    &icons::MINUS,
                    "Zoom out",
                    |s: &mut State, _: &mut Tx| {
                        s.notes.presentation_zoom = (s.notes.presentation_zoom - 0.1).max(0.6);
                    },
                ))
                .child(
                    text(format!("{:.0}%", s.notes.presentation_zoom * 100.0))
                        .font(type_::LABEL)
                        .color(MC.muted),
                )
                .child(small_icon_button(
                    "notes-presentation-zoom-in".into(),
                    &icons::PLUS,
                    "Zoom in",
                    |s: &mut State, _: &mut Tx| {
                        s.notes.presentation_zoom = (s.notes.presentation_zoom + 0.1).min(2.5);
                    },
                ))
                .child(spacer())
                .child(
                    text(format!("{} / {}", index + 1, ids.len().max(1)))
                        .font(type_::LABEL)
                        .color(MC.muted),
                ),
        );
    root = root.child(
        small_icon_button(
            "notes-presentation-close".into(),
            &icons::X,
            "Close presentation",
            |s: &mut State, _: &mut Tx| s.notes.presentation_open = false,
        )
        .absolute(8.0, 8.0),
    );
    if s.notes.presentation_laser {
        let [x, y] = s.notes.presentation_pointer;
        root = root.child(
            canvas(Shape::new().fill(laser_points(7.0), MC.accent.alpha(0.22)))
                .key("notes-presentation-laser-dot")
                .absolute((x - 7.0).max(0.0), (y - 7.0).max(0.0))
                .size(14.0, 14.0),
        );
        root = root.child(
            canvas(Shape::new().fill(laser_points(3.0), rgb(255, 70, 70)))
                .key("notes-presentation-laser-core")
                .absolute((x - 3.0).max(0.0), (y - 3.0).max(0.0))
                .size(6.0, 6.0),
        );
    }
    let _ = note;
    root.into()
}

pub(crate) fn notes_space(s: &State) -> El {
    if s.notes.presentation_open {
        return note_presentation(s);
    }
    let content: El = match s.notes_view {
        NotesView::Workspace => {
            let mut workspace = row()
                .key("notes-workspace-columns")
                .w_full()
                .grow(1.0)
                .min_h(0.0);
            if s.notes_layout_mode != LayoutMode::EditorOnly {
                workspace = workspace
                    .child(notes_list(s))
                    .child(resize_handle("list-resize", false));
            }
            workspace.child(note_detail(s)).into()
        }
        NotesView::Dashboard => notes_dashboard(s),
        NotesView::Graph => notes_graph_view(s),
    };
    let mut space = row().key("notes-space").w_full().grow(1.0).min_h(0.0);
    if s.notes_layout_mode == LayoutMode::AllPanels {
        space = space
            .child(notes_sidebar(s))
            .child(resize_handle("sidebar-resize", true));
    }
    space.child(content)
}
