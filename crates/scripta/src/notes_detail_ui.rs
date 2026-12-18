//! Notes detail UI: inspector tabs, help overlay, mindmap rendering, notes graph, dashboard, link hover/picker overlays, task metadata. Extracted from main.rs.

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::notes_ui::*;
use crate::note_links::*;

pub(crate) fn note_inspector(s: &State, note: &Note) -> El {
    let outgoing = outgoing_internal_links(s, note, &s.notes.editor.text);
    let external = group_note_external_links(&s.notes.editor.text);
    let mut tabs = row().key("note-inspector-tabs").w_full().gap(3.0);
    for (tab, label) in [
        ("outline", "Outline"),
        ("links", "Links"),
        ("annotations", "Annotations"),
    ] {
        let active = s.notes.inspector_tab == tab;
        tabs = tabs.child(
            row()
                .key(format!("note-inspector-tab-{tab}"))
                .role("button")
                .label(format!("Show note {label}"))
                .focusable(true)
                .h(25.0)
                .px(7.0)
                .center()
                .radius(5.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.set_note_inspector_tab(tab))
                .child(text(label).font(type_::LABEL).color(if active {
                    MC.text_strong
                } else {
                    MC.muted
                })),
        );
    }

    let content: El = match s.notes.inspector_tab.as_str() {
        "outline" => {
            let headings = scripta_core::note_outline(&s.notes.editor.text);
            let mut rows = col().key("note-outline-rows").w_full().gap(1.0);
            if headings.is_empty() {
                rows = rows.child(
                    text("No headings in this note")
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .px(2.0),
                );
            }
            let active = headings
                .iter()
                .filter(|heading| heading.from <= s.notes.editor.focus)
                .last()
                .map(|heading| heading.from);
            let children_of = |position: usize| {
                headings
                    .iter()
                    .any(|heading| heading.parent == Some(position))
            };
            let collapsed_ancestor = |heading: &scripta_core::NoteOutlineHeading| {
                let mut parent = heading.parent;
                while let Some(position) = parent {
                    if s.notes.outline_collapsed.contains(&position) {
                        return true;
                    }
                    parent = headings
                        .iter()
                        .find(|candidate| candidate.from == position)
                        .and_then(|candidate| candidate.parent);
                }
                false
            };
            for heading in &headings {
                if collapsed_ancestor(heading) {
                    continue;
                }
                let position = heading.from;
                let has_children = children_of(position);
                let collapsed = s.notes.outline_collapsed.contains(&position);
                let title = if heading.title.is_empty() {
                    "Untitled heading".to_string()
                } else {
                    heading.title.clone()
                };
                let is_active = active == Some(position);
                let toggle: El = if has_children {
                    row()
                        .key(format!("note-outline-toggle-{position}"))
                        .role("button")
                        .label(format!(
                            "{} heading {title}",
                            if collapsed { "Expand" } else { "Collapse" }
                        ))
                        .focusable(true)
                        .w(18.0)
                        .h(18.0)
                        .center()
                        .radius(3.0)
                        .fill(Color::TRANSPARENT)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            if !s.notes.outline_collapsed.remove(&position) {
                                s.notes.outline_collapsed.insert(position);
                            }
                        })
                        .child(
                            icon(
                                if collapsed {
                                    &icons::CHEVRON_RIGHT
                                } else {
                                    &icons::CHEVRON_DOWN
                                },
                                10.0,
                            )
                            .color(MC.faint),
                        )
                        .into()
                } else {
                    row().w(18.0).h(18.0).into()
                };
                rows = rows.child(
                    row()
                        .key(format!("note-outline-row-{position}"))
                        .w_full()
                        .h(24.0)
                        .pl(heading.depth as f32 * 13.0)
                        .center_y()
                        .gap(1.0)
                        .accepts_payload(|_: &State, payload: &DragPayload| {
                            payload.is::<NoteOutlineDrag>()
                        })
                        .on_payload_drop_as(
                            move |s: &mut State, drag: &NoteOutlineDrag, point, tx: &mut Tx| {
                                let inside = point.y >= point.h * 0.25 && point.y <= point.h * 0.75;
                                let after = point.y > point.h * 0.75;
                                move_note_outline_section(s, drag, position, after, inside, tx);
                            },
                        )
                        .on_drag_payload(move |s: &State| {
                            s.notes.editor_mode.editable().then(|| {
                                DragPayload::tagged(
                                    "masscode/note-outline",
                                    NoteOutlineDrag {
                                        from: position,
                                        content: s.notes.editor.text.clone(),
                                    },
                                )
                            })
                        })
                        .child(toggle)
                        .child(
                            row()
                                .key(format!("note-outline-{position}"))
                                .role("button")
                                .label(format!("Reveal heading {title}"))
                                .focusable(true)
                                .w(0.0)
                                .grow(1.0)
                                .h(22.0)
                                .px(4.0)
                                .center_y()
                                .gap(4.0)
                                .radius(4.0)
                                .fill(if is_active {
                                    MC.selected
                                } else {
                                    Color::TRANSPARENT
                                })
                                .hover(MC.hover)
                                .accepts_payload(|_: &State, payload: &DragPayload| {
                                    payload.is::<NoteOutlineDrag>()
                                })
                                .on_payload_drop_as(
                                    move |s: &mut State,
                                          drag: &NoteOutlineDrag,
                                          point,
                                          tx: &mut Tx| {
                                        let inside =
                                            point.y >= point.h * 0.25 && point.y <= point.h * 0.75;
                                        let after = point.y > point.h * 0.75;
                                        move_note_outline_section(
                                            s, drag, position, after, inside, tx,
                                        );
                                    },
                                )
                                .on_drag_payload(move |s: &State| {
                                    s.notes.editor_mode.editable().then(|| {
                                        DragPayload::tagged(
                                            "masscode/note-outline",
                                            NoteOutlineDrag {
                                                from: position,
                                                content: s.notes.editor.text.clone(),
                                            },
                                        )
                                    })
                                })
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.reveal_note_editor_position(position, tx);
                                })
                                .child(
                                    text(format!("H{}", heading.level))
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .shrink(),
                                )
                                .child(
                                    text(title)
                                        .font(type_::LABEL)
                                        .color(if is_active { MC.text_strong } else { MC.text })
                                        .grow(1.0)
                                        .truncate(),
                                ),
                        ),
                );
            }
            rows.into()
        }
        "annotations" => {
            let annotations = scripta_core::note_annotations(&s.notes.editor.text);
            let filter = s.notes.annotation_filter.clone();
            let count_for = |kind: &str| {
                annotations
                    .iter()
                    .filter(|annotation| kind == "all" || annotation.kind == kind)
                    .count()
            };
            let visible = annotations
                .iter()
                .filter(|annotation| filter == "all" || annotation.kind == filter)
                .cloned()
                .collect::<Vec<_>>();
            let mut rows = col().key("note-annotation-rows").w_full().gap(5.0);
            rows = rows.child(
                text(format!("{} callouts", annotations.len()))
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .px(2.0),
            );
            let type_label = |kind: &str| match kind {
                "TODO" => "Todo",
                "NOTE" => "Note",
                "IMPORTANT" => "Important",
                "WARNING" => "Warning",
                _ => "Note",
            };
            let filter_label = if filter == "all" {
                format!("All types · {}", count_for("all"))
            } else {
                format!("{} · {}", type_label(&filter), count_for(&filter))
            };
            let filter_is_all = filter == "all";
            let filter_is_todo = filter == "TODO";
            let filter_is_note = filter == "NOTE";
            let filter_is_important = filter == "IMPORTANT";
            let filter_is_warning = filter == "WARNING";
            let all_filter_label = format!("All types · {}", count_for("all"));
            let todo_filter_label = format!("Todo · {}", count_for("TODO"));
            let note_filter_label = format!("Note · {}", count_for("NOTE"));
            let important_filter_label = format!("Important · {}", count_for("IMPORTANT"));
            let warning_filter_label = format!("Warning · {}", count_for("WARNING"));
            rows = rows.child(
                row()
                    .key("note-annotation-filter-menu")
                    .role("button")
                    .label("Callout type")
                    .focusable(true)
                    .h(25.0)
                    .px(7.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(move |_s: &mut State, tx: &mut Tx| {
                        let menu = PopupMenu::new()
                            .item(
                                PopupItem::new("all", all_filter_label.clone())
                                    .checked(filter_is_all),
                            )
                            .item(
                                PopupItem::new("TODO", todo_filter_label.clone())
                                    .checked(filter_is_todo),
                            )
                            .item(
                                PopupItem::new("NOTE", note_filter_label.clone())
                                    .checked(filter_is_note),
                            )
                            .item(
                                PopupItem::new("IMPORTANT", important_filter_label.clone())
                                    .checked(filter_is_important),
                            )
                            .item(
                                PopupItem::new("WARNING", warning_filter_label.clone())
                                    .checked(filter_is_warning),
                            );
                        tx.popup_menu(
                            menu,
                            rune::PointerPress {
                                x: 1010.0,
                                y: 142.0,
                            },
                            move |s: &mut State, picked, _: &mut Tx| {
                                if let Some(filter) = picked {
                                    s.notes.annotation_filter = filter.to_string();
                                }
                            },
                        );
                    })
                    .child(text(filter_label).font(type_::LABEL).color(MC.text)),
            );
            if visible.is_empty() {
                rows = rows.child(
                    text(if annotations.is_empty() {
                        "This note has no callouts."
                    } else {
                        "No callouts of this type."
                    })
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .px(2.0),
                );
            }
            for kind in ["TODO", "NOTE", "IMPORTANT", "WARNING"] {
                let group = visible
                    .iter()
                    .filter(|annotation| annotation.kind == kind)
                    .collect::<Vec<_>>();
                if group.is_empty() {
                    continue;
                }
                rows = rows.child(
                    text(format!("{} · {}", type_label(kind), group.len()))
                        .font(type_::LABEL)
                        .color(MC.text_strong)
                        .px(2.0),
                );
                for annotation in group {
                    let position = annotation.from;
                    let empty = annotation.text.is_empty();
                    let summary = if empty {
                        "Empty callout".to_string()
                    } else {
                        annotation.text.clone()
                    };
                    let glyph = match annotation.kind.as_str() {
                        "TODO" => &icons::SQUARE_CHECK,
                        "IMPORTANT" => &icons::FLAME,
                        "WARNING" => &icons::TRIANGLE_ALERT,
                        _ => &icons::INFO,
                    };
                    rows = rows.child(
                        row()
                            .key(format!("note-annotation-row-{position}"))
                            .w_full()
                            .min_h(34.0)
                            .py(4.0)
                            .gap(4.0)
                            .border_sides([0.0, 0.0, 1.0, 0.0], MC.border)
                            .child(
                                row()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .px(4.0)
                                    .py(4.0)
                                    .gap(8.0)
                                    .child(icon(glyph, 14.0).color(MC.text).shrink())
                                    .child(
                                        text(summary)
                                            .font(type_::LABEL)
                                            .color(if empty { MC.faint } else { MC.text })
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .wrap()
                                            .max_lines(3),
                                    ),
                            )
                            .child(small_icon_button(
                                format!("note-annotation-reveal-{position}"),
                                &icons::LOCATE_FIXED,
                                "Locate callout",
                                move |s: &mut State, tx: &mut Tx| {
                                    s.reveal_note_editor_position(position, tx);
                                },
                            )),
                    );
                }
            }
            rows.into()
        }
        _ => note_links_inspector_content(s, &outgoing, &external),
    };

    let max_width = (s.notes_workspace_width - 320.0).max(240.0);
    let width = s.notes.inspector_width.clamp(240.0, max_width);
    let help_label = match s.notes.inspector_tab.as_str() {
        "outline" => "Note outline",
        "annotations" => "Callouts in notes",
        _ => "Links in this note",
    };
    col()
        .key("note-inspector")
        .w(width)
        .h_full()
        .fill(MC.sidebar)
        .child(
            col()
                .w_full()
                .px(10.0)
                .pt(10.0)
                .gap(10.0)
                .child(text("INSPECTOR").font(type_::SECTION).color(MC.faint))
                .child(tabs),
        )
        .child(
            content
                .grow(1.0)
                .min_h(0.0)
                .px(10.0)
                .py(10.0)
                .scroll(ScrollSpec::default()),
        )
        .child(
            row()
                .key("note-inspector-help-footer")
                .w_full()
                .h(30.0)
                .px(8.0)
                .center_y()
                .border_sides([1.0, 0.0, 0.0, 0.0], MC.border)
                .child(spacer())
                .child(
                    row()
                        .key("note-inspector-help")
                        .role("button")
                        .label(help_label)
                        .help(help_label)
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(12.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.notes.inspector_help_open = !s.notes.inspector_help_open;
                        })
                        .child(icon(&icons::HELP_CIRCLE, 14.0).color(MC.muted)),
                ),
        )
}

fn note_inspector_help_paragraph(content: &'static str) -> El {
    text(content)
        .font(type_::LABEL)
        .color(MC.muted)
        .wrap()
        .into()
}

pub(crate) fn note_inspector_help_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.notes.inspector_help_open || s.active_space != Space::Notes {
        return None;
    }
    let width = (window_width - 16.0).clamp(240.0, 384.0);
    let mut panel = col()
        .key("note-inspector-help-panel")
        .role("dialog")
        .label(match s.notes.inspector_tab.as_str() {
            "outline" => "Note outline",
            "annotations" => "Callouts in notes",
            _ => "Links in this note",
        })
        .w(width)
        .max_h((window_height - 72.0).max(160.0))
        .px(14.0)
        .py(12.0)
        .gap(10.0)
        .radius(8.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .scroll(ScrollSpec::default())
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            text(match s.notes.inspector_tab.as_str() {
                "outline" => "Note outline",
                "annotations" => "Callouts in notes",
                _ => "Links in this note",
            })
            .font(type_::BODY)
            .color(MC.text_strong),
        );

    match s.notes.inspector_tab.as_str() {
        "outline" => {
            panel = panel
                .child(note_inspector_help_paragraph(
                    "Headings H1–H6 form the outline. Click a heading to jump to it; the current section follows the cursor.",
                ))
                .child(note_inspector_help_paragraph(
                    "Drag headings to reorder sections. Drop above or below a heading to place the section beside it, or onto the heading to nest it. All content and nested sections move together.",
                ));
        }
        "annotations" => {
            panel = panel.child(note_inspector_help_paragraph(
                "Add a callout marker in a blockquote, then write its text on the same line or continue on lines starting with >.",
            ));
            for (kind, description) in [
                ("NOTE", "Additional context or an explanation."),
                ("IMPORTANT", "Key information the reader should not miss."),
                ("WARNING", "A warning about a risk or an unexpected result."),
                (
                    "TODO",
                    "Unfinished work: add an example, check a fact, or rewrite a passage.",
                ),
            ] {
                panel = panel.child(
                    col()
                        .w_full()
                        .gap(4.0)
                        .child(
                            row().px(6.0).py(2.0).radius(4.0).fill(MC.hover).child(
                                text(format!("> [!{kind}]"))
                                    .font(type_::LABEL.mono())
                                    .color(MC.text),
                            ),
                        )
                        .child(note_inspector_help_paragraph(description)),
                );
            }
            panel = panel
                .child(note_inspector_help_paragraph(
                    "Markers are case-insensitive. All callouts appear here automatically. Filter by type to narrow the list.",
                ))
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(6.0)
                        .child(icon(&icons::LOCATE_FIXED, 12.0).color(MC.muted))
                        .child(
                            note_inspector_help_paragraph("Click to jump to a callout in the note.")
                                .grow(1.0)
                                .min_w(0.0),
                        ),
                );
        }
        _ => {
            panel = panel
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(6.0)
                        .child(icon(&icons::LOCATE_FIXED, 12.0).color(MC.muted))
                        .child(
                            note_inspector_help_paragraph(
                                "Click to jump to a link in the note. Click again to find its next occurrence.",
                            )
                            .grow(1.0)
                            .min_w(0.0),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(6.0)
                        .child(icon(&icons::LOCATE_FIXED, 12.0).color(MC.muted))
                        .child(
                            note_inspector_help_paragraph(
                                "Ctrl + click beside a planned link to create the item and open it.",
                            )
                            .grow(1.0)
                            .min_w(0.0),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(6.0)
                        .child(icon(&icons::EXTERNAL_LINK, 12.0).color(MC.muted))
                        .child(
                            note_inspector_help_paragraph(
                                "Click beside an external link to open it in your browser.",
                            )
                            .grow(1.0)
                            .min_w(0.0),
                        ),
                );
        }
    }

    Some(
        col()
            .key("note-inspector-help-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .pb(38.0)
            .on_press(|s: &mut State, _: &mut Tx| s.notes.inspector_help_open = false)
            .child(spacer())
            .child(row().w_full().px(8.0).child(spacer()).child(panel)),
    )
}

fn mindmap_node_text(markdown: &str) -> String {
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"!?\[([^\]]*)\]\([^\)]*\)").expect("link regex"));
    static MARKUP: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"[`*_~]").expect("markup regex"));
    let linked = LINK.replace_all(markdown, "$1");
    let plain = MARKUP.replace_all(&linked, "");
    plain
        .chars()
        .map(|ch| {
            if matches!(ch, '[' | ']' | '(' | ')' | '{' | '}' | '\n' | '\r') {
                ' '
            } else {
                ch
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn markdown_to_mindmap(markdown: &str, fallback_root: &str) -> String {
    let mut entries: Vec<(usize, String)> = Vec::new();
    let mut in_fence = false;
    let mut heading_depth = 0_usize;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || trimmed.is_empty() {
            continue;
        }
        let heading = trimmed.chars().take_while(|ch| *ch == '#').count();
        if (1..=6).contains(&heading) && trimmed.chars().nth(heading) == Some(' ') {
            let depth = heading - 1;
            let text = mindmap_node_text(trimmed[heading..].trim());
            if !text.is_empty() {
                entries.push((depth, text));
                heading_depth = heading;
            }
            continue;
        }
        let indent = line.chars().take_while(|ch| *ch == ' ').count() / 2;
        let marker_len = if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            Some(2)
        } else if trimmed.starts_with("+ ") {
            Some(2)
        } else {
            trimmed
                .find(". ")
                .filter(|index| trimmed[..*index].chars().all(|ch| ch.is_ascii_digit()))
                .map(|index| index + 2)
        };
        if let Some(marker_len) = marker_len {
            let mut item = trimmed[marker_len..].trim().to_string();
            for checkbox in ["[ ] ", "[x] ", "[X] "] {
                if let Some(rest) = item.strip_prefix(checkbox) {
                    item = rest.to_string();
                    break;
                }
            }
            let text = mindmap_node_text(&item);
            if !text.is_empty() {
                entries.push((heading_depth + indent + 1, text));
            }
        }
    }
    if entries.is_empty() {
        entries.push((0, mindmap_node_text(fallback_root)));
    }
    let minimum = entries.iter().map(|(depth, _)| *depth).min().unwrap_or(0);
    if minimum > 0 {
        for (depth, _) in &mut entries {
            *depth -= minimum;
        }
    }
    if entries.first().is_none_or(|(depth, _)| *depth != 0) {
        entries.insert(0, (0, mindmap_node_text(fallback_root)));
    }
    let mut source = String::from("mindmap\n");
    for (depth, text) in entries.into_iter().take(180) {
        source.push_str(&"  ".repeat(depth + 1));
        source.push_str(&text);
        source.push('\n');
    }
    source
}

pub(crate) fn mindmap_svg_to_png(svg: &str) -> std::result::Result<Vec<u8>, String> {
    mindmap_svg_to_png_scaled(svg, 2.0)
}

/// `mindmap_svg_to_png` at an explicit raster scale — the drawing export
/// dialog offers 1x/2x/3x exactly like Excalidraw's image export.
pub(crate) fn mindmap_svg_to_png_scaled(svg: &str, scale: f32) -> std::result::Result<Vec<u8>, String> {
    let mut options = resvg::usvg::Options::default();
    options.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &options)
        .map_err(|error| format!("SVG parse failed: {error}"))?;
    let size = tree.size().to_int_size();
    let width = ((size.width() as f32) * scale).ceil() as u32;
    let height = ((size.height() as f32) * scale).ceil() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width.max(1), height.max(1))
        .ok_or_else(|| "PNG surface allocation failed".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap
        .encode_png()
        .map_err(|error| format!("PNG encoding failed: {error}"))
}

pub(crate) fn note_mindmap(s: &State, note: &Note) -> El {
    let source = markdown_to_mindmap(&s.notes.editor.text, &note.name);
    let mut style = rune_mermaid::DiagramStyle::neutral(true).min_scale(0.0);
    style.max_width = 860.0;
    let mut toolbar = row()
        .key("note-mindmap-toolbar")
        .h(34.0)
        .px(8.0)
        .center_y()
        .gap(5.0)
        .fill(MC.sidebar)
        .child(small_icon_button(
            "note-mindmap-zoom-in".into(),
            &icons::PLUS,
            "Zoom in",
            |s: &mut State, _: &mut Tx| {
                s.notes.mindmap_zoom = (s.notes.mindmap_zoom * 1.25).min(4.0);
            },
        ))
        .child(small_icon_button(
            "note-mindmap-zoom-out".into(),
            &icons::MINUS,
            "Zoom out",
            |s: &mut State, _: &mut Tx| {
                s.notes.mindmap_zoom = (s.notes.mindmap_zoom * 0.8).max(0.35);
            },
        ))
        .child(small_icon_button(
            "note-mindmap-fit".into(),
            &icons::MAXIMIZE,
            "Fit mindmap",
            |s: &mut State, _: &mut Tx| s.notes.mindmap_zoom = 1.0,
        ))
        .child(spacer());
    let export_source = source.clone();
    let export_name = note.name.clone();
    toolbar = toolbar.child(
        row()
            .key("note-mindmap-export-svg")
            .role("button")
            .label("Save mindmap as SVG")
            .help("Save mindmap as SVG")
            .focusable(true)
            .h(24.0)
            .px(8.0)
            .center_y()
            .gap(4.0)
            .radius(5.0)
            .hover(MC.hover)
            .press(MC.selected)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let Ok(svg) = rune_mermaid::try_render_svg(&export_source, &style) else {
                    s.status = "Mindmap export failed: unable to render SVG".into();
                    return;
                };
                let mut options = FileDialogOptions::default().filter("SVG", &["svg"]);
                options.title = "Save mindmap as SVG".into();
                options.file_name = Some(format!("{export_name}.svg"));
                tx.save_file(options, move |s: &mut State, result, _| match result {
                    Ok(Some(path)) => match std::fs::write(&path, svg.as_bytes()) {
                        Ok(()) => s.status = format!("Saved mindmap SVG to {}", path.display()),
                        Err(error) => s.status = format!("Mindmap export failed: {error}"),
                    },
                    Ok(None) => {}
                    Err(error) => s.status = format!("Mindmap export failed: {error}"),
                });
            })
            .child(text("SVG").font(type_::LABEL).color(MC.text))
            .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
    );
    let export_png_source = source.clone();
    let export_png_name = note.name.clone();
    toolbar = toolbar.child(
        row()
            .key("note-mindmap-export-png")
            .role("button")
            .label("Save mindmap as PNG")
            .help("Save mindmap as PNG")
            .focusable(true)
            .h(24.0)
            .px(8.0)
            .center_y()
            .gap(4.0)
            .radius(5.0)
            .hover(MC.hover)
            .press(MC.selected)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                let Ok(svg) = rune_mermaid::try_render_svg(&export_png_source, &style) else {
                    s.status = "Mindmap export failed: unable to render SVG".into();
                    return;
                };
                let png = match mindmap_svg_to_png(&svg) {
                    Ok(png) => png,
                    Err(error) => {
                        s.status = format!("Mindmap export failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                        return;
                    }
                };
                let mut options = FileDialogOptions::default().filter("PNG", &["png"]);
                options.title = "Save mindmap as PNG".into();
                options.file_name = Some(format!("{export_png_name}.png"));
                tx.save_file(options, move |s: &mut State, result, _| match result {
                    Ok(Some(path)) => match std::fs::write(&path, png) {
                        Ok(()) => s.status = format!("Saved mindmap PNG to {}", path.display()),
                        Err(error) => s.status = format!("Mindmap export failed: {error}"),
                    },
                    Ok(None) => {}
                    Err(error) => s.status = format!("Mindmap export failed: {error}"),
                });
            })
            .child(text("PNG").font(type_::LABEL).color(MC.text))
            .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
    );
    let diagram = rune_mermaid::try_render(&source, &style).unwrap_or_else(|error| {
        col()
            .key("note-mindmap-error")
            .center()
            .child(
                text(format!("Unable to render mindmap: {error}"))
                    .font(type_::LABEL)
                    .color(MC.muted),
            )
            .into()
    });
    col()
        .key("note-mindmap")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.editor)
        .child(toolbar)
        .child(divider_horizontal("note-mindmap-toolbar-divider"))
        .child(
            col()
                .key("note-mindmap-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .center()
                .py(20.0)
                .child(
                    row()
                        .key("note-mindmap-content")
                        .scale(s.notes.mindmap_zoom)
                        .child(diagram),
                ),
        )
        .into()
}

#[derive(Clone, Debug)]
struct NotesGraphNode {
    id: Id,
    name: String,
}

fn notes_graph_data(s: &State) -> (Vec<NotesGraphNode>, Vec<(Id, Id)>) {
    let nodes = s
        .notes_snap
        .notes()
        .iter()
        .filter(|note| note.is_deleted == 0)
        .map(|note| NotesGraphNode {
            id: note.id,
            name: note.name.clone(),
        })
        .collect::<Vec<_>>();
    let ids = nodes.iter().map(|node| node.id).collect::<Vec<_>>();
    let mut edges = Vec::new();
    for note in s.notes_snap.notes().iter().filter(|note| note.is_deleted == 0) {
        for target in note_link_targets(&note.content, &s.notes_snap) {
            if target != note.id && ids.contains(&target) {
                let edge = (note.id, target);
                if !edges.contains(&edge) {
                    edges.push(edge);
                }
            }
        }
    }
    (nodes, edges)
}

fn notes_graph_layout(
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
    compact: bool,
) -> std::collections::HashMap<Id, (f32, f32)> {
    static CACHE: LazyLock<
        Mutex<std::collections::HashMap<(u64, bool), std::collections::HashMap<Id, (f32, f32)>>>,
    > = LazyLock::new(|| Mutex::new(std::collections::HashMap::new()));
    let mut hasher = DefaultHasher::new();
    for node in nodes {
        node.id.hash(&mut hasher);
        node.name.hash(&mut hasher);
    }
    for edge in edges {
        edge.hash(&mut hasher);
    }
    let fingerprint = hasher.finish();
    let cache_key = (fingerprint, compact);
    if let Some(layout) = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&cache_key)
        .cloned()
    {
        return layout;
    }

    if nodes.is_empty() {
        return std::collections::HashMap::new();
    }

    let mut incoming = std::collections::HashMap::<Id, usize>::new();
    let mut connected = std::collections::HashMap::<Id, std::collections::HashSet<Id>>::new();
    for node in nodes {
        connected.insert(node.id, std::collections::HashSet::new());
    }
    for (source, target) in edges {
        *incoming.entry(*target).or_insert(0) += 1;
        if let Some(ids) = connected.get_mut(source) {
            ids.insert(*target);
        }
        if let Some(ids) = connected.get_mut(target) {
            ids.insert(*source);
        }
    }

    let estimated_width = if compact {
        (340.0_f32).max((nodes.len() as f32).sqrt() * 96.0)
    } else {
        (760.0_f32).max((nodes.len() as f32).sqrt() * 136.0)
    };
    let estimated_height = if compact {
        (220.0_f32).max((nodes.len() as f32).sqrt() * 76.0)
    } else {
        (520.0_f32).max((nodes.len() as f32).sqrt() * 112.0)
    };
    let seed_radius = if compact { 52.0 } else { 112.0 };
    let center_x = estimated_width / 2.0;
    let center_y = estimated_height / 2.0;
    let radius_for = |id: Id| {
        notes_graph_node_radius(
            connected.get(&id).map_or(0, std::collections::HashSet::len),
            compact,
        )
    };
    let mut positions = std::collections::HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let angle = index as f32 / nodes.len().max(1) as f32 * std::f32::consts::TAU;
        positions.insert(
            node.id,
            (
                center_x + angle.cos() * seed_radius,
                center_y + angle.sin() * seed_radius,
            ),
        );
    }

    for _ in 0..220 {
        let mut forces = nodes
            .iter()
            .map(|node| (node.id, (0.0_f32, 0.0_f32)))
            .collect::<std::collections::HashMap<_, _>>();
        for (left_index, left) in nodes.iter().enumerate() {
            for right in nodes.iter().skip(left_index + 1) {
                let Some(&(lx, ly)) = positions.get(&left.id) else {
                    continue;
                };
                let Some(&(rx, ry)) = positions.get(&right.id) else {
                    continue;
                };
                let dx = lx - rx;
                let dy = ly - ry;
                let distance_sq = (dx * dx + dy * dy).max(24.0);
                let distance = distance_sq.sqrt();
                let charge = if compact {
                    26.0 + radius_for(left.id) * 2.0 + radius_for(right.id) * 2.0
                } else {
                    54.0 + radius_for(left.id) * 2.4
                        + radius_for(right.id) * 2.4
                        + (incoming.get(&left.id).copied().unwrap_or(0)
                            + incoming.get(&right.id).copied().unwrap_or(0))
                            as f32
                };
                let force = charge * 60.0 / distance_sq;
                if let Some(value) = forces.get_mut(&left.id) {
                    value.0 += dx / distance * force;
                    value.1 += dy / distance * force;
                }
                if let Some(value) = forces.get_mut(&right.id) {
                    value.0 -= dx / distance * force;
                    value.1 -= dy / distance * force;
                }

                let collision =
                    radius_for(left.id) + radius_for(right.id) + if compact { 3.6 } else { 8.0 };
                if distance < collision {
                    let push = (collision - distance) * 0.22;
                    if let Some(value) = forces.get_mut(&left.id) {
                        value.0 += dx / distance * push;
                        value.1 += dy / distance * push;
                    }
                    if let Some(value) = forces.get_mut(&right.id) {
                        value.0 -= dx / distance * push;
                        value.1 -= dy / distance * push;
                    }
                }
            }
        }
        for (source, target) in edges {
            let Some(&(sx, sy)) = positions.get(source) else {
                continue;
            };
            let Some(&(tx, ty)) = positions.get(target) else {
                continue;
            };
            let dx = tx - sx;
            let dy = ty - sy;
            let distance = (dx * dx + dy * dy).sqrt().max(1.0);
            let desired = if compact {
                16.0
            } else {
                34.0 + ((incoming.get(source).copied().unwrap_or(0)
                    + incoming.get(target).copied().unwrap_or(0)) as f32
                    * 1.4)
                    .min(26.0)
            };
            let force = (distance - desired) * if compact { 0.032 } else { 0.024 };
            if let Some(value) = forces.get_mut(source) {
                value.0 += dx / distance * force;
                value.1 += dy / distance * force;
            }
            if let Some(value) = forces.get_mut(target) {
                value.0 -= dx / distance * force;
                value.1 -= dy / distance * force;
            }
        }
        for node in nodes {
            let Some(&(x, y)) = positions.get(&node.id) else {
                continue;
            };
            let Some((fx, fy)) = forces.get(&node.id).copied() else {
                continue;
            };
            let center_strength = if compact { 0.035 } else { 0.018 };
            let step_x = ((fx + (center_x - x) * center_strength) * 0.72).clamp(-7.0, 7.0);
            let step_y = ((fy + (center_y - y) * center_strength) * 0.72).clamp(-7.0, 7.0);
            positions.insert(node.id, (x + step_x, y + step_y));
        }
    }

    let padding = if compact { 14.0 } else { 24.0 };
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    for node in nodes {
        if let Some(&(x, y)) = positions.get(&node.id) {
            let radius = radius_for(node.id);
            min_x = min_x.min(x - radius);
            min_y = min_y.min(y - radius);
        }
    }
    if min_x.is_finite() && min_y.is_finite() {
        let offset_x = padding - min_x;
        let offset_y = padding - min_y;
        for position in positions.values_mut() {
            position.0 += offset_x;
            position.1 += offset_y;
        }
    }

    let mut cache = CACHE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cache.len() >= 16 {
        cache.clear();
    }
    cache.insert(cache_key, positions.clone());
    positions
}

fn circle_points(center: (f32, f32), radius: f32) -> Vec<[f32; 2]> {
    (0..18)
        .map(|index| {
            let angle = index as f32 / 18.0 * std::f32::consts::TAU;
            [
                center.0 + angle.cos() * radius,
                center.1 + angle.sin() * radius,
            ]
        })
        .collect()
}

fn notes_graph_shape(
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
    layout: &std::collections::HashMap<Id, (f32, f32)>,
    active: Option<Id>,
    compact: bool,
) -> Shape {
    let degree = notes_graph_connected_counts(nodes, edges);
    let max_connected = degree.values().copied().max().unwrap_or(0).max(1);
    let mut active_neighbors = std::collections::HashSet::new();
    if let Some(active_id) = active {
        for (source, target) in edges {
            if *source == active_id {
                active_neighbors.insert(*target);
            }
            if *target == active_id {
                active_neighbors.insert(*source);
            }
        }
    }
    let mut shape = Shape::new();
    for (source, target) in edges {
        let Some(&a) = layout.get(source) else {
            continue;
        };
        let Some(&b) = layout.get(target) else {
            continue;
        };
        let emphasized = active.is_some_and(|id| id == *source || id == *target);
        let dimmed = active.is_some() && !emphasized;
        shape = shape.line(
            [a.0, a.1],
            [b.0, b.1],
            if emphasized {
                if compact { 0.95 } else { 1.3 }
            } else if compact {
                0.5
            } else {
                0.55
            },
            rune::LineCap::Round,
            if emphasized {
                MC.accent.alpha(0.9)
            } else if dimmed {
                MC.faint.alpha(0.08)
            } else {
                MC.text.alpha(0.14)
            },
        );
    }
    for node in nodes {
        let Some(&position) = layout.get(&node.id) else {
            continue;
        };
        let connected = degree.get(&node.id).copied().unwrap_or(0);
        let base_radius = notes_graph_node_radius(connected, compact);
        let is_active = active == Some(node.id);
        let is_neighbor = active.is_some() && active_neighbors.contains(&node.id);
        let is_dimmed = active.is_some() && !is_active && !is_neighbor;
        let radius = base_radius
            + if is_active {
                if compact { 1.8 } else { 2.4 }
            } else if is_neighbor {
                if compact { 0.5 } else { 0.8 }
            } else {
                0.0
            };
        let halo_color = if is_active {
            MC.accent.alpha(0.22)
        } else if is_neighbor {
            MC.accent.alpha(0.1)
        } else {
            Color::TRANSPARENT
        };
        let fill = if is_active {
            MC.accent
        } else if is_neighbor {
            MC.accent.alpha(0.5)
        } else if is_dimmed {
            MC.faint.alpha(0.34)
        } else {
            let ratio = connected as f32 / max_connected as f32;
            MC.muted.alpha(0.34 + ratio * 0.28)
        };
        shape = shape.fill(circle_points(position, radius + 5.0), halo_color);
        shape = shape.fill(circle_points(position, radius), fill);
    }
    shape
}

fn notes_graph_connected_counts(
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
) -> std::collections::HashMap<Id, usize> {
    let mut connected = std::collections::HashMap::<Id, std::collections::HashSet<Id>>::new();
    for node in nodes {
        connected.insert(node.id, std::collections::HashSet::new());
    }
    for (source, target) in edges {
        if let Some(ids) = connected.get_mut(source) {
            ids.insert(*target);
        }
        if let Some(ids) = connected.get_mut(target) {
            ids.insert(*source);
        }
    }
    connected
        .into_iter()
        .map(|(id, ids)| (id, ids.len()))
        .collect()
}

fn notes_graph_viewport(
    s: &State,
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
    layout: &std::collections::HashMap<Id, (f32, f32)>,
    width: f32,
    height: f32,
    compact: bool,
    interactive: bool,
) -> (f32, [f32; 2], f32) {
    let degree = notes_graph_connected_counts(nodes, edges);
    let layout_nodes = nodes
        .iter()
        .filter_map(|node| {
            layout.get(&node.id).map(|&(x, y)| NotesGraphLayoutNode {
                x,
                y,
                radius: notes_graph_node_radius(
                    degree.get(&node.id).copied().unwrap_or(0),
                    compact,
                ),
            })
        })
        .collect::<Vec<_>>();
    let fitted = notes_graph_reset_viewport_transform(
        &layout_nodes,
        compact,
        width,
        height,
        NotesGraphViewportPadding::default(),
    );
    if !interactive || !s.notes_graph.viewport_manipulated {
        (fitted.zoom, [fitted.pan_x, fitted.pan_y], fitted.zoom)
    } else {
        (s.notes_graph.zoom, s.notes_graph.pan, fitted.zoom)
    }
}

fn notes_graph_layout_with_overrides(
    s: &State,
    nodes: &[NotesGraphNode],
    edges: &[(Id, Id)],
    compact: bool,
    interactive: bool,
) -> std::collections::HashMap<Id, (f32, f32)> {
    let mut layout = notes_graph_layout(nodes, edges, compact);
    if interactive {
        for node in nodes {
            if let Some(position) = s.notes_graph.node_positions.get(&node.id) {
                layout.insert(node.id, *position);
            }
        }
    }
    layout
}

fn notes_graph_hover_at(s: &State, width: f32, height: f32, x: f32, y: f32) -> Option<Id> {
    let (nodes, edges) = notes_graph_data(s);
    let compact = width < 500.0;
    let layout = notes_graph_layout_with_overrides(s, &nodes, &edges, compact, true);
    let mut nearest = None;
    let mut nearest_distance = f32::INFINITY;
    let (zoom, pan, _) =
        notes_graph_viewport(s, &nodes, &edges, &layout, width, height, compact, true);
    for node in &nodes {
        let Some((raw_x, raw_y)) = layout.get(&node.id).copied() else {
            continue;
        };
        let node_x = raw_x * zoom + pan[0];
        let node_y = raw_y * zoom + pan[1];
        let distance = ((x - node_x).powi(2) + (y - node_y).powi(2)).sqrt();
        if distance < nearest_distance {
            nearest = Some(node.id);
            nearest_distance = distance;
        }
    }
    (nearest_distance <= 18.0).then_some(nearest).flatten()
}

fn notes_graph_panel(
    s: &State,
    key: &'static str,
    width: f32,
    height: f32,
    interactive: bool,
) -> El {
    let (nodes, edges) = notes_graph_data(s);
    let compact = width < 500.0;
    let layout = notes_graph_layout_with_overrides(s, &nodes, &edges, compact, interactive);
    let (zoom, pan, fitted_zoom) = notes_graph_viewport(
        s,
        &nodes,
        &edges,
        &layout,
        width,
        height,
        compact,
        interactive,
    );
    let view_layout = layout
        .iter()
        .map(|(id, (x, y))| (*id, (x * zoom + pan[0], y * zoom + pan[1])))
        .collect::<std::collections::HashMap<_, _>>();
    let active_node = if interactive {
        s.notes_graph.hover
    } else {
        None
    };
    let shape = notes_graph_shape(&nodes, &edges, &view_layout, active_node, compact);
    let mut graph_canvas = canvas(shape)
        .key(format!("{key}-canvas"))
        .label("Notes graph")
        .absolute(0.0, 0.0)
        .w(width)
        .h(height);
    if interactive {
        graph_canvas = graph_canvas
            .on_drag(
                move |s: &mut State, drag: &mut Drag, tx: &mut Tx| match drag.phase {
                    Phase::Down => {
                        s.notes_graph.viewport_manipulated = true;
                        s.notes_graph.zoom = zoom;
                        s.notes_graph.pan_start = pan;
                        s.notes_graph.pan = pan;
                    }
                    Phase::Move => {
                        s.notes_graph.pan = [
                            s.notes_graph.pan_start[0] + drag.dx,
                            s.notes_graph.pan_start[1] + drag.dy,
                        ];
                        tx.instant();
                    }
                    Phase::Up => {
                        if drag.cancelled() {
                            s.notes_graph.pan = s.notes_graph.pan_start;
                        } else {
                            s.notes_graph.pan = [
                                s.notes_graph.pan_start[0] + drag.dx,
                                s.notes_graph.pan_start[1] + drag.dy,
                            ];
                        }
                    }
                },
            )
            .on_wheel(move |s: &mut State, event, tx: &mut Tx| {
                let factor = if event.dy > 0.0 {
                    if compact { 0.9 } else { 0.88 }
                } else if compact {
                    1.1
                } else {
                    1.12
                };
                let next_zoom = notes_graph_zoom(zoom * factor, fitted_zoom, compact);
                let graph_x = (event.x - pan[0]) / zoom;
                let graph_y = (event.y - pan[1]) / zoom;
                s.notes_graph.zoom = next_zoom;
                s.notes_graph.pan = [event.x - graph_x * next_zoom, event.y - graph_y * next_zoom];
                s.notes_graph.viewport_manipulated = true;
                tx.instant();
                true
            })
            .on_pointer_move_local(move |s: &mut State, pointer, tx: &mut Tx| {
                let next = notes_graph_hover_at(s, width, height, pointer.x, pointer.y);
                if s.notes_graph.hover != next {
                    s.notes_graph.hover = next;
                    tx.instant();
                }
            });
    }
    let mut surface = col()
        .key(key)
        .w(width)
        .h(height)
        .radius(7.0)
        .clip_rounded(7.0)
        .fill(rgb(31, 32, 34))
        .border(1.0, MC.border)
        .child(graph_canvas);
    for node in &nodes {
        let Some((x, y)) = view_layout.get(&node.id).copied() else {
            continue;
        };
        let id = node.id;
        let node_world_position = layout.get(&node.id).copied().unwrap_or((x, y));
        if interactive {
            surface = surface.child(
                row()
                    .key(format!("{key}-node-hit-{id}"))
                    .role("button")
                    .label(format!("Open graph note {}", node.name))
                    .focusable(true)
                    .absolute((x - 12.0).max(0.0), (y - 12.0).max(0.0))
                    .size(24.0, 24.0)
                    .radius(12.0)
                    .on_hover_change(move |s: &mut State, inside, _| {
                        s.notes_graph.hover = inside.then_some(id);
                    })
                    .on_drag(
                        move |s: &mut State, drag: &mut Drag, tx: &mut Tx| match drag.phase {
                            Phase::Down => {
                                let start = s
                                    .notes_graph.node_positions
                                    .get(&id)
                                    .copied()
                                    .unwrap_or(node_world_position);
                                s.notes_graph.node_drag = Some((id, start, false));
                                s.notes_graph.hover = Some(id);
                                s.notes_graph.zoom = zoom;
                                s.notes_graph.pan = pan;
                                s.notes_graph.viewport_manipulated = true;
                            }
                            Phase::Move => {
                                if let Some((drag_id, start, _)) = s.notes_graph.node_drag
                                    && drag_id == id
                                {
                                    let position =
                                        (start.0 + drag.dx / zoom, start.1 + drag.dy / zoom);
                                    s.notes_graph.node_positions.insert(id, position);
                                    s.notes_graph.node_drag = Some((id, start, true));
                                    tx.instant();
                                }
                            }
                            Phase::Up => {
                                let moved = s
                                    .notes_graph.node_drag
                                    .is_some_and(|(drag_id, _, moved)| drag_id == id && moved);
                                s.notes_graph.node_drag = None;
                                if !moved {
                                    s.notes_graph.node_positions.clear();
                                    s.select_note(id);
                                }
                            }
                        },
                    ),
            );
        }
        let show_label = active_node.is_some_and(|active| {
            if active == id {
                true
            } else {
                interactive
                    && width >= 500.0
                    && edges.iter().any(|(source, target)| {
                        (*source == active && *target == id) || (*target == active && *source == id)
                    })
            }
        });
        if show_label {
            let is_active = active_node == Some(id);
            let estimated_width = (node.name.chars().count() as f32
                * if is_active { 8.0 } else { 6.4 })
            .min(if is_active { 240.0 } else { 180.0 });
            let (label_x, label_y) = if is_active {
                (
                    (x - estimated_width * 0.5)
                        .clamp(4.0, (width - estimated_width - 4.0).max(4.0)),
                    (y + 12.0).clamp(3.0, height - 22.0),
                )
            } else if x < width * 0.5 {
                (
                    (x - estimated_width - 12.0).max(4.0),
                    (y - 8.0).clamp(3.0, height - 20.0),
                )
            } else {
                (
                    (x + 12.0).min((width - estimated_width - 4.0).max(4.0)),
                    (y - 8.0).clamp(3.0, height - 20.0),
                )
            };
            let label = row()
                .key(format!("{key}-node-label-{id}"))
                .absolute(label_x, label_y)
                .h(if is_active { 22.0 } else { 17.0 })
                .px(2.0)
                .center_y()
                .child(
                    text(node.name.clone())
                        .font(if is_active { type_::TITLE } else { type_::BODY })
                        .color(if is_active { MC.text_strong } else { MC.muted })
                        .truncate(),
                );
            surface = surface.child(label);
        }
    }
    if interactive {
        surface = surface.on_pointer_move_local(move |s: &mut State, pointer, tx: &mut Tx| {
            let next = notes_graph_hover_at(s, width, height, pointer.x, pointer.y);
            if s.notes_graph.hover != next {
                s.notes_graph.hover = next;
                tx.instant();
            }
        });
        let overlay = s.notes_graph.hover.map_or_else(
            || "Drag to pan, use the mouse wheel to zoom, and click a note to open it.".to_string(),
            |id| {
                let incoming = edges.iter().filter(|(_, target)| *target == id).count();
                let mut neighbors = std::collections::HashSet::new();
                for (source, target) in &edges {
                    if *source == id {
                        neighbors.insert(*target);
                    }
                    if *target == id {
                        neighbors.insert(*source);
                    }
                }
                format!(
                    "{} incoming links · {} connected notes",
                    incoming,
                    neighbors.len()
                )
            },
        );
        surface = surface.child(
            row()
                .key("notes-graph-hint")
                .absolute((width - 430.0).max(8.0), height - 25.0)
                .w(420.0)
                .h(17.0)
                .center_y()
                .child(text(overlay).font(type_::LABEL).color(MC.faint).truncate()),
        );
    }
    surface.into()
}

fn notes_stat(label: &str, value: String, accent: bool) -> El {
    col()
        .key(format!("notes-stat-{label}"))
        .w(180.0)
        .gap(7.0)
        .child(
            text(label.to_uppercase())
                .font(type_::LABEL)
                .color(if accent { MC.success } else { MC.faint }),
        )
        .child(text(value).font(type_::TITLE).color(MC.text_strong))
        .into()
}

fn notes_activity_shape(s: &State) -> Shape {
    let today = Local::now().date_naive();
    let monday_offset = today.weekday().num_days_from_monday() as i64;
    let start = today - chrono::Duration::days(52 * 7 + monday_offset);
    let mut counts = [0_u32; 371];
    for note in s.notes_snap.notes().iter().filter(|note| note.is_deleted == 0) {
        let Some(date) = Local
            .timestamp_millis_opt(note.updated_at as i64)
            .single()
            .map(|value| value.date_naive())
        else {
            continue;
        };
        let age = (today - date).num_days();
        if !(0..371).contains(&age) {
            continue;
        }
        let index = (date - start).num_days();
        if (0..371).contains(&index) {
            counts[index as usize] += 1;
        }
    }
    let mut shape = Shape::new();
    for (index, count) in counts.iter().enumerate() {
        let column = index / 7;
        let row = index % 7;
        let color = match count {
            0 => MC.faint.alpha(0.10),
            1 => MC.success.alpha(0.30),
            2 => MC.success.alpha(0.52),
            3 => MC.success.alpha(0.74),
            _ => MC.success,
        };
        shape = shape.rect([column as f32 * 11.0, row as f32 * 11.0, 9.0, 9.0], color);
    }
    shape
}

fn notes_dashboard_note_row(note: &Note, detail: String, section: &'static str) -> El {
    let id = note.id;
    row()
        .key(format!("{section}-{id}"))
        .role("button")
        .label(format!("Open note {}", note.name))
        .focusable(true)
        .w_full()
        .h(43.0)
        .px(9.0)
        .py(5.0)
        .gap(7.0)
        .radius(4.0)
        .fill(Color::TRANSPARENT)
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_note(id))
        .child(
            col()
                .w_full()
                .gap(3.0)
                .child(
                    text(note.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .truncate(),
                )
                .child(text(detail).font(type_::LABEL).color(MC.faint).truncate()),
        )
        .into()
}

fn notes_dashboard_widget_row(
    key: &'static str,
    widget: &'static str,
    label: &'static str,
    visible: bool,
) -> El {
    row()
        .key(format!("notes-dashboard-widget-{key}"))
        .role("button")
        .label(format!("Toggle {label} dashboard widget"))
        .focusable(true)
        .w_full()
        .h(28.0)
        .px(8.0)
        .center_y()
        .radius(4.0)
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| {
            s.toggle_notes_dashboard_widget(widget);
        })
        .child(text(label).font(type_::BODY).color(MC.text).grow(1.0))
        .child(
            text(if visible { "✓" } else { "" })
                .font(type_::BODY)
                .color(MC.accent),
        )
        .into()
}

pub(crate) fn notes_dashboard(s: &State) -> El {
    let preferences = s.preferences.preferences();
    let show_stats = preferences.notes_dashboard_stats;
    let show_graph = preferences.notes_dashboard_graph_preview;
    let show_activity = preferences.notes_dashboard_activity_heatmap;
    let show_recent = preferences.notes_dashboard_recent;
    let show_top_linked = preferences.notes_dashboard_top_linked;
    let active_notes = s
        .notes_snap
        .notes()
        .iter()
        .filter(|note| note.is_deleted == 0)
        .collect::<Vec<_>>();
    let words = active_notes
        .iter()
        .map(|note| note.content.split_whitespace().count())
        .sum::<usize>();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let today = now / 86_400_000;
    let updated_today = active_notes
        .iter()
        .filter(|note| note.updated_at / 86_400_000 == today)
        .count();
    let updated_week = active_notes
        .iter()
        .filter(|note| note.updated_at.saturating_add(7 * 86_400_000) >= now)
        .count();
    let mut recent = active_notes.clone();
    recent.sort_by_key(|note| std::cmp::Reverse(note.updated_at));
    recent.truncate(6);
    let mut incoming = std::collections::HashMap::<Id, usize>::new();
    let (_, edges) = notes_graph_data(s);
    for (_, target) in &edges {
        *incoming.entry(*target).or_insert(0) += 1;
    }
    let mut top = active_notes
        .iter()
        .copied()
        .filter(|note| incoming.get(&note.id).copied().unwrap_or(0) > 0)
        .collect::<Vec<_>>();
    top.sort_by_key(|note| std::cmp::Reverse(incoming.get(&note.id).copied().unwrap_or(0)));
    top.truncate(6);

    let mut overview = col()
        .key("notes-dashboard-overview-grid")
        .w_full()
        .gap(18.0);
    overview = overview.child(
        row()
            .w_full()
            .h(74.0)
            .child(notes_stat("notes", active_notes.len().to_string(), false))
            .child(notes_stat("words", words.to_string(), false))
            .child(notes_stat(
                "updated in 7 days",
                updated_week.to_string(),
                true,
            )),
    );
    overview = overview.child(
        row()
            .w_full()
            .h(74.0)
            .child(notes_stat(
                "folders",
                s.notes_snap.folders().len().to_string(),
                false,
            ))
            .child(notes_stat("tags", s.notes_snap.tags().len().to_string(), false))
            .child(notes_stat("updated today", updated_today.to_string(), true)),
    );

    let mut recent_rows = col().key("notes-dashboard-recent-rows").w_full().gap(1.0);
    for note in recent {
        let folder = note
            .folder_id
            .and_then(|id| s.notes_snap.folders().iter().find(|folder| folder.id == id))
            .map_or("Inbox", |folder| folder.name.as_str());
        recent_rows = recent_rows.child(notes_dashboard_note_row(
            note,
            format!("{folder} · updated {}", format_date(note.updated_at)),
            "notes-dashboard-recent",
        ));
    }
    let mut top_rows = col().key("notes-dashboard-top-rows").w_full().gap(1.0);
    for note in top {
        let count = incoming.get(&note.id).copied().unwrap_or(0);
        top_rows = top_rows.child(notes_dashboard_note_row(
            note,
            format!("{count} incoming links"),
            "notes-dashboard-top",
        ));
    }

    let overview_width = if show_graph { 520.0 } else { 894.0 };
    let graph_width = if show_stats { 360.0 } else { 894.0 };
    let bottom_width = if show_recent && show_top_linked {
        440.0
    } else {
        894.0
    };
    let overview_card = col()
        .key("notes-dashboard-overview-card")
        .w(overview_width)
        .h(310.0)
        .px(14.0)
        .py(11.0)
        .gap(10.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(text("Overview").font(type_::BODY).color(MC.text_strong))
        .child(overview);
    let graph_preview = col()
        .key("notes-dashboard-graph-card")
        .w(graph_width)
        .h(310.0)
        .px(12.0)
        .py(10.0)
        .gap(7.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            row()
                .w_full()
                .h(24.0)
                .center_y()
                .child(
                    text("Notes Graph")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("open-notes-graph")
                        .role("button")
                        .label("Open full notes graph")
                        .focusable(true)
                        .h(22.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.notes_graph.node_positions.clear();
                            s.notes_graph.node_drag = None;
                            s.notes_view = NotesView::Graph;
                            s.persist_ui();
                        })
                        .child(text("Open").font(type_::LABEL).color(MC.accent)),
                ),
        )
        .child(notes_graph_panel(
            s,
            "notes-dashboard-graph-preview",
            graph_width - 30.0,
            238.0,
            false,
        ));
    let activity_card = col()
        .key("notes-dashboard-activity-card")
        .w(894.0)
        .h(158.0)
        .px(14.0)
        .py(11.0)
        .gap(8.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            text("Activity Heatmap")
                .font(type_::BODY)
                .color(MC.text_strong),
        )
        .child(
            text("Recent note updates by day.")
                .font(type_::LABEL)
                .color(MC.faint),
        )
        .child(
            canvas(notes_activity_shape(s))
                .key("notes-activity-heatmap")
                .label("Notes activity heatmap")
                .w(572.0)
                .h(77.0),
        )
        .child(
            text(format!(
                "{} note updates in the last 53 weeks",
                active_notes.len()
            ))
            .font(type_::LABEL)
            .color(MC.faint),
        );
    let recent_card = col()
        .key("notes-dashboard-recent-card")
        .w(bottom_width)
        .h(245.0)
        .px(14.0)
        .py(11.0)
        .gap(7.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(text("Recent Notes").font(type_::BODY).color(MC.text_strong))
        .child(recent_rows);
    let top_linked_card = col()
        .key("notes-dashboard-top-linked-card")
        .w(bottom_width)
        .h(245.0)
        .px(14.0)
        .py(11.0)
        .gap(7.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .child(
            text("Top Linked Notes")
                .font(type_::BODY)
                .color(MC.text_strong),
        )
        .child(top_rows);

    let mut content = col()
        .key("notes-dashboard-content")
        .w_full()
        .px(22.0)
        .py(18.0)
        .gap(14.0)
        .child(
            row()
                .key("notes-dashboard-heading")
                .w_full()
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .gap(3.0)
                        .child(
                            text("Notes Dashboard")
                                .font(type_::TITLE)
                                .color(MC.text_strong),
                        )
                        .child(
                            text("Your notes activity, links, and structure.")
                                .font(type_::BODY)
                                .color(MC.muted),
                        ),
                )
                .child(small_icon_button(
                    "notes-dashboard-settings".into(),
                    &icons::SETTINGS,
                    "Configure visible dashboard widgets",
                    |s: &mut State, _: &mut Tx| {
                        s.notes_dashboard_settings_open = !s.notes_dashboard_settings_open;
                    },
                )),
        );

    if s.notes_dashboard_settings_open {
        content = content.child(
            col()
                .key("notes-dashboard-settings-panel")
                .w(320.0)
                .px(10.0)
                .py(9.0)
                .gap(3.0)
                .radius(7.0)
                .fill(MC.list)
                .border(1.0, MC.border)
                .child(
                    text("Visible Widgets")
                        .font(type_::BODY)
                        .color(MC.text_strong),
                )
                .child(
                    text("Choose which blocks appear on the dashboard.")
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child(notes_dashboard_widget_row(
                    "stats", "stats", "Overview", show_stats,
                ))
                .child(notes_dashboard_widget_row(
                    "graph",
                    "graph",
                    "Notes Graph",
                    show_graph,
                ))
                .child(notes_dashboard_widget_row(
                    "activity",
                    "activity",
                    "Activity Heatmap",
                    show_activity,
                ))
                .child(notes_dashboard_widget_row(
                    "recent",
                    "recent",
                    "Recent Notes",
                    show_recent,
                ))
                .child(notes_dashboard_widget_row(
                    "top-linked",
                    "top-linked",
                    "Top Linked Notes",
                    show_top_linked,
                ))
                .child(
                    row()
                        .key("notes-dashboard-show-all")
                        .role("button")
                        .label("Show all dashboard widgets")
                        .focusable(true)
                        .h(28.0)
                        .px(8.0)
                        .center_y()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.show_all_notes_dashboard_widgets();
                        })
                        .child(text("Show All Widgets").font(type_::LABEL).color(MC.accent)),
                ),
        );
    }

    if !(show_stats || show_graph || show_activity || show_recent || show_top_linked) {
        content = content.child(
            row()
                .key("notes-dashboard-empty")
                .w_full()
                .h(120.0)
                .center()
                .child(
                    text("All dashboard widgets are hidden.")
                        .font(type_::BODY)
                        .color(MC.muted),
                ),
        );
    } else {
        if show_stats || show_graph {
            let mut top_row = row().key("notes-dashboard-top").w_full().gap(14.0);
            if show_stats {
                top_row = top_row.child(overview_card);
            }
            if show_graph {
                top_row = top_row.child(graph_preview);
            }
            content = content.child(top_row);
        }
        if show_activity {
            content = content.child(activity_card);
        }
        if show_recent || show_top_linked {
            let mut bottom_row = row().key("notes-dashboard-bottom").w_full().gap(14.0);
            if show_recent {
                bottom_row = bottom_row.child(recent_card);
            }
            if show_top_linked {
                bottom_row = bottom_row.child(top_linked_card);
            }
            content = content.child(bottom_row);
        }
    }

    col()
        .key("notes-dashboard")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            col()
                .key("notes-dashboard-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .on_scroll_offset(|pos: rune::ScrollPos| {
                    crate::track_list_scroll("notes-dashboard-scroll", pos.offset[1]);
                })
                .child(content),
        )
}

pub(crate) fn notes_graph_view(s: &State) -> El {
    col()
        .key("notes-graph-view")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            row()
                .key("notes-graph-header")
                .h(50.0)
                .px(16.0)
                .center_y()
                .gap(10.0)
                .child(
                    col()
                        .grow(1.0)
                        .gap(2.0)
                        .child(text("Notes Graph").font(type_::TITLE).color(MC.text_strong))
                        .child(
                            text(
                                "Explore connections between notes and open them in the workspace.",
                            )
                            .font(type_::LABEL)
                            .color(MC.faint),
                        ),
                )
                .child(
                    row()
                        .key("notes-graph-reset")
                        .role("button")
                        .label("Reset notes graph viewport")
                        .focusable(true)
                        .h(26.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.notes_graph.zoom = 1.0;
                            s.notes_graph.pan = [0.0, 0.0];
                            s.notes_graph.viewport_manipulated = false;
                        })
                        .child(text("Reset").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("notes-graph-back")
                        .role("button")
                        .label("Back to notes dashboard")
                        .focusable(true)
                        .h(26.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.notes_graph.node_positions.clear();
                            s.notes_graph.node_drag = None;
                            s.notes_view = NotesView::Dashboard;
                            s.persist_ui();
                        })
                        .child(text("Dashboard").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(divider_horizontal("notes-graph-divider"))
        .child(
            col()
                .key("notes-graph-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .on_scroll_offset(|pos: rune::ScrollPos| {
                    crate::track_list_scroll("notes-graph-scroll", pos.offset[1]);
                })
                .child(
                    row()
                        .key("notes-graph-center")
                        .w_full()
                        .center()
                        .py(16.0)
                        .child(notes_graph_panel(s, "notes-graph-full", 900.0, 590.0, true)),
                ),
        )
}

fn plain_excerpt(content: &str, max_chars: usize) -> String {
    let mut excerpt = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("---") {
            continue;
        }
        let cleaned = trimmed
            .trim_start_matches('#')
            .trim_start()
            .trim_start_matches("- ")
            .trim_start_matches("* ")
            .trim();
        if cleaned.is_empty() {
            continue;
        }
        if !excerpt.is_empty() {
            excerpt.push_str("  ");
        }
        excerpt.push_str(cleaned);
        if excerpt.chars().count() >= max_chars {
            break;
        }
    }
    excerpt.chars().take(max_chars).collect()
}

pub(crate) fn note_link_hover_content(s: &State, url: &str) -> Option<(String, String, &'static str)> {
    if let Some(id) = url
        .strip_prefix("masscode-note:")
        .and_then(|id| id.parse::<Id>().ok())
    {
        let note = s.notes_snap.note(id)?;
        return Some((note.name.clone(), plain_excerpt(&note.content, 700), "Note"));
    }
    if let Some(id) = url
        .strip_prefix("masscode-snippet:")
        .and_then(|id| id.parse::<Id>().ok())
    {
        let snippet = s.vault_snap.snippet(id)?;
        return Some((
            snippet.name.clone(),
            snippet
                .fragments
                .first()
                .map(|fragment| fragment.value.trim().chars().take(700).collect())
                .unwrap_or_default(),
            "Snippet",
        ));
    }
    if let Some(id) = url
        .strip_prefix("masscode-http:")
        .and_then(|id| id.parse::<Id>().ok())
    {
        let request = s.http.snap.request(id)?;
        let body = [
            format!("{} {}", request.method, request.url),
            request.description.trim().to_string(),
        ]
        .into_iter()
        .filter(|part| !part.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
        return Some((request.name.clone(), body, "HTTP request"));
    }
    if url.starts_with("masscode-planned:") {
        return Some((
            "Planned internal link".into(),
            "Activate this link to create its target and rewrite the source Markdown.".into(),
            "Planned",
        ));
    }
    if url.starts_with("masscode-note:missing:") {
        return Some((
            "Missing internal link".into(),
            "No snippet, note, or HTTP request currently resolves this target.".into(),
            "Missing",
        ));
    }
    None
}

pub(crate) fn note_link_hover_overlay(s: &State, note_has_tags: bool) -> Option<El> {
    let (url, rect) = s.notes.link_hover.as_ref()?;
    let (title, body, kind) = note_link_hover_content(s, url)?;
    let sidebar_width = if s.sidebar_hidden {
        0.0
    } else {
        s.sidebar_width
    };
    let origin_x = 72.0 + 1.0 + sidebar_width + 7.0 + s.list_width + 7.0;
    let origin_y = 52.0 + if note_has_tags { 32.0 } else { 0.0 };
    let x = (rect[0] - origin_x).max(8.0);
    let y = (rect[1] + rect[3] + 8.0 - origin_y).max(8.0);
    Some(
        col()
            .key("note-link-hover-preview")
            .role("tooltip")
            .label(format!("Internal link preview {title}"))
            .on_hover_change(|s: &mut State, hovered, tx: &mut Tx| {
                s.notes.link_hover_popup = hovered;
                if hovered {
                    s.notes.link_hover_close_deadline = None;
                    tx.cancel_wake(NOTE_LINK_PREVIEW_CLOSE_WAKE);
                } else if s.notes.link_hover.is_some() && s.notes.link_hover_target.is_none() {
                    s.schedule_note_link_preview_close(tx.clock(), tx);
                }
            })
            .absolute(x, y)
            .w(420.0)
            .max_h(200.0)
            .px(12.0)
            .py(10.0)
            .gap(7.0)
            .radius(7.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(7.0)
                    .child(
                        text(title)
                            .font(type_::BODY)
                            .color(MC.text_strong)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(text(kind).font(type_::SECTION).color(MC.faint)),
            )
            .child(text(body).font(type_::LABEL.mono()).color(MC.text))
            .into(),
    )
}

pub(crate) fn note_link_picker_overlay(s: &State) -> Option<El> {
    let (_, items) = s.note_link_picker_state()?;
    let mut list = col().key("note-link-picker-list").w_full().gap(2.0);
    let mut last_kind = None;
    for (index, item) in items.iter().enumerate() {
        if last_kind != Some(item.kind) {
            let title = match item.kind {
                NoteLinkItemKind::Snippet => "Snippets",
                NoteLinkItemKind::HttpRequest => "HTTP Requests",
                NoteLinkItemKind::Note => "Notes",
                NoteLinkItemKind::PlannedNote
                | NoteLinkItemKind::PlannedSnippet
                | NoteLinkItemKind::PlannedHttpRequest => "Planned",
            };
            list = list.child(
                text(title)
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .px(8.0)
                    .py(3.0),
            );
            last_kind = Some(item.kind);
        }
        let active = index == s.notes.link_picker_index.min(items.len().saturating_sub(1));
        let glyph = match item.kind {
            NoteLinkItemKind::Snippet => &icons::CODE,
            NoteLinkItemKind::HttpRequest => &icons::SEND,
            NoteLinkItemKind::Note => &icons::NOTEBOOK,
            NoteLinkItemKind::PlannedNote
            | NoteLinkItemKind::PlannedSnippet
            | NoteLinkItemKind::PlannedHttpRequest => &icons::PLUS,
        };
        list = list.child(
            row()
                .key(format!("note-link-picker-{index}"))
                .role("button")
                .label(item.name.clone())
                .focusable(true)
                .w_full()
                .h(30.0)
                .px(8.0)
                .center_y()
                .gap(8.0)
                .radius(5.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.choose_note_link_picker_item(index, tx);
                })
                .child(icon(glyph, 13.0).color(MC.muted))
                .child(
                    text(item.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    text(item.location.clone())
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .truncate(),
                ),
        );
    }
    if items.is_empty() {
        list = list.child(
            text("No matching links")
                .font(type_::BODY)
                .color(MC.muted)
                .px(8.0)
                .py(8.0),
        );
    }
    Some(
        col()
            .key("note-link-picker")
            .role("dialog")
            .label("Internal link picker")
            .absolute(18.0, 38.0)
            .w(380.0)
            .max_h(320.0)
            .py(5.0)
            .radius(7.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(list)
            .into(),
    )
}

pub(crate) fn note_task_metadata_bar(_s: &State, note: &Note) -> El {
    let id = note.id;
    let status = note
        .properties
        .get("status")
        .and_then(|value| value.as_str())
        .unwrap_or("todo");
    let priority = note
        .properties
        .get("priority")
        .and_then(|value| value.as_str())
        .unwrap_or("none");
    let done = status == "done";
    let status_is_todo = status == "todo";
    let status_is_in_progress = status == "inProgress";
    let status_is_blocked = status == "blocked";
    let priority_is_none = priority == "none";
    let priority_is_low = priority == "low";
    let priority_is_medium = priority == "medium";
    let priority_is_high = priority == "high";
    let status_label = match status {
        "inProgress" => "In progress",
        "blocked" => "Blocked",
        "done" => "Done",
        _ => "Todo",
    };
    let priority_label = match priority {
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        _ => "No priority",
    };
    row()
        .key("note-task-metadata")
        .w_full()
        .h(38.0)
        .px(14.0)
        .center_y()
        .gap(8.0)
        .fill(MC.list)
        .child(
            row()
                .key("note-task-status")
                .role("button")
                .label(format!(
                    "Task status {status_label}; activate to choose status"
                ))
                .focusable(true)
                .h(24.0)
                .px(8.0)
                .center()
                .gap(5.0)
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_press(move |_s: &mut State, tx: &mut Tx| {
                    let menu = PopupMenu::new()
                        .item(PopupItem::new("status-todo", "Todo").checked(status_is_todo))
                        .item(
                            PopupItem::new("status-in-progress", "In progress")
                                .checked(status_is_in_progress),
                        )
                        .item(
                            PopupItem::new("status-blocked", "Blocked").checked(status_is_blocked),
                        )
                        .item(PopupItem::new("status-done", "Done").checked(done));
                    tx.popup_menu(
                        menu,
                        rune::PointerPress { x: 870.0, y: 96.0 },
                        move |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                            Some("status-todo") => s.set_note_task_status(id, "todo"),
                            Some("status-in-progress") => {
                                s.set_note_task_status(id, "inProgress");
                            }
                            Some("status-blocked") => s.set_note_task_status(id, "blocked"),
                            Some("status-done") => s.set_note_task_status(id, "done"),
                            _ => {}
                        },
                    );
                })
                .child(icon(&icons::CHECK, 12.0).color(match status {
                    "done" => MC.success,
                    "blocked" => MC.danger,
                    "inProgress" => MC.accent,
                    _ => MC.muted,
                }))
                .child(text(status_label).font(type_::LABEL).color(match status {
                    "done" => MC.success,
                    "blocked" => MC.danger,
                    "inProgress" => MC.accent,
                    _ => MC.text,
                })),
        )
        .child(
            row()
                .key("note-task-priority")
                .role("button")
                .label(format!("{priority_label}; activate to choose priority"))
                .focusable(true)
                .h(24.0)
                .px(8.0)
                .center()
                .gap(5.0)
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_press(move |_s: &mut State, tx: &mut Tx| {
                    let menu = PopupMenu::new()
                        .item(
                            PopupItem::new("priority-none", "No priority")
                                .checked(priority_is_none),
                        )
                        .item(PopupItem::new("priority-low", "Low").checked(priority_is_low))
                        .item(
                            PopupItem::new("priority-medium", "Medium").checked(priority_is_medium),
                        )
                        .item(PopupItem::new("priority-high", "High").checked(priority_is_high));
                    tx.popup_menu(
                        menu,
                        rune::PointerPress { x: 950.0, y: 96.0 },
                        move |s: &mut State, picked, _: &mut Tx| match picked.as_deref() {
                            Some("priority-none") => s.set_note_task_priority(id, None),
                            Some("priority-low") => s.set_note_task_priority(id, Some("low")),
                            Some("priority-medium") => {
                                s.set_note_task_priority(id, Some("medium"));
                            }
                            Some("priority-high") => s.set_note_task_priority(id, Some("high")),
                            _ => {}
                        },
                    );
                })
                .child(icon(&icons::FLAG, 12.0).color(match priority {
                    "high" => MC.danger,
                    "medium" => rgb(245, 158, 11),
                    "low" => rgb(56, 189, 248),
                    _ => MC.faint,
                }))
                .child(text(priority_label).font(type_::LABEL).color(MC.text)),
        )
        .child({
            let due_text = note
                .properties
                .get("due")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .trim()
                .to_string();
            let due_label = NaiveDate::parse_from_str(&due_text, "%Y-%m-%d")
                .map(|date| date.format("%b %-d, %Y").to_string())
                .unwrap_or(if due_text.is_empty() {
                    "Due".into()
                } else {
                    due_text.clone()
                });
            row()
                .key("note-task-due-button")
                .role("button")
                .label(format!(
                    "Task due date {due_label}; activate to open calendar"
                ))
                .focusable(true)
                .h(24.0)
                .px(8.0)
                .center()
                .gap(5.0)
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_layout_tx(|s: &mut State, rect, tx: &mut Tx| {
                    if s.notes.due_button_rect != Some(rect) {
                        s.notes.due_button_rect = Some(rect);
                    }
                    tx.live_only();
                })
                .on_press(move |s: &mut State, _: &mut Tx| s.open_note_due_calendar(id))
                .child(icon(&icons::CALENDAR, 12.0).color(if due_text.is_empty() {
                    MC.faint
                } else {
                    MC.text
                }))
                .child(
                    text(due_label)
                        .font(type_::LABEL)
                        .color(if due_text.is_empty() {
                            MC.faint
                        } else {
                            MC.text
                        }),
                )
        })
        .into()
}
