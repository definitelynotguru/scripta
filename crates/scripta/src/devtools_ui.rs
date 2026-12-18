//! DevTools space UI: JSON diff viewer, generator, format conversion panels, math notebook, the tools space layout. Extracted from main.rs.

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::sidebar::*;
use crate::syntax_highlight::*;

use scripta_core::json_diff::{ChangeType as DiffChange, DiffNode, NodeType as DiffNodeType};

struct DiffFlatRow {
    path: String,
    key: String,
    depth: usize,
    change_type: DiffChange,
    hidden: bool,
    expandable: bool,
    expanded: bool,
    content: String,
    closing: bool,
}

fn diff_value_string(value: Option<&serde_json::Value>) -> String {
    match value {
        Some(value) => serde_json::to_string(value).unwrap_or_default(),
        None => String::new(),
    }
}

fn diff_node_expanded(s: &State, node: &DiffNode, depth: usize) -> bool {
    if node.has_visible_descendant {
        return true;
    }
    let stored = s.diff.expanded.get(&node.path).copied();
    if depth == 0 {
        stored.unwrap_or(true)
    } else {
        stored.unwrap_or(false)
    }
}

fn flatten_diff_nodes(
    s: &State,
    nodes: &[DiffNode],
    side_left: bool,
    depth: usize,
    rows: &mut Vec<DiffFlatRow>,
) {
    for node in nodes {
        let hidden = (node.change_type == DiffChange::Added && side_left)
            || (node.change_type == DiffChange::Removed && !side_left);
        let expandable = !node.children.is_empty();
        let expanded = diff_node_expanded(s, node, depth);
        let value = if side_left {
            node.left_value.as_ref()
        } else {
            node.right_value.as_ref()
        };
        let content = if hidden {
            "-".to_string()
        } else if expandable {
            if expanded {
                if node.node_type == DiffNodeType::Array {
                    "["
                } else {
                    "{"
                }
                .to_string()
            } else {
                format!(
                    "{}{}{}",
                    if node.node_type == DiffNodeType::Array {
                        "["
                    } else {
                        "{"
                    },
                    node.children.len(),
                    if node.node_type == DiffNodeType::Array {
                        "]"
                    } else {
                        "}"
                    },
                )
            }
        } else {
            diff_value_string(value)
        };
        rows.push(DiffFlatRow {
            path: node.path.clone(),
            key: node.key.clone(),
            depth,
            change_type: node.change_type,
            hidden,
            expandable,
            expanded,
            content,
            closing: false,
        });
        if expandable && expanded {
            flatten_diff_nodes(s, &node.children, side_left, depth + 1, rows);
            rows.push(DiffFlatRow {
                path: format!("{}-close", node.path),
                key: String::new(),
                depth,
                change_type: node.change_type,
                hidden,
                expandable: false,
                expanded: true,
                content: if node.node_type == DiffNodeType::Array {
                    "]"
                } else {
                    "}"
                }
                .to_string(),
                closing: true,
            });
        }
    }
}

fn diff_pane(s: &State, side_left: bool) -> El {
    use scripta_core::json_diff::filter_nodes;
    let filtered = filter_nodes(
        &s.diff.nodes,
        s.diff.filter_added,
        s.diff.filter_removed,
        s.diff.filter_modified,
    );
    let mut flat = Vec::new();
    flatten_diff_nodes(s, &filtered, side_left, 0, &mut flat);
    let added_bg = rgb(35, 82, 62);
    let removed_bg = rgb(94, 44, 50);
    let modified_bg = rgb(90, 82, 38);
    let pane = if side_left { "left" } else { "right" };
    let mut rows_col = col()
        .key(format!("diff-{pane}-rows"))
        .w_full()
        .gap(0.0)
        .px(4.0)
        .py(6.0);
    for row_data in flat {
        let bg = if row_data.hidden {
            None
        } else {
            match row_data.change_type {
                DiffChange::Added => Some(added_bg),
                DiffChange::Removed => Some(removed_bg),
                DiffChange::Modified => Some(modified_bg),
                DiffChange::Unchanged => None,
            }
        };
        let indent = if row_data.closing {
            row_data.depth as f32 * 16.0 + 24.0
        } else {
            row_data.depth as f32 * 16.0 + 4.0
        };
        let mut row_el = row()
            .key(format!("diff-{pane}-{}", row_data.path))
            .w_full()
            .center_y()
            .h(20.0)
            .pl(indent)
            .gap(2.0);
        if let Some(bg) = bg {
            row_el = row_el.fill(bg);
        }
        if row_data.closing {
            rows_col = rows_col.child(
                row_el.child(
                    text(row_data.content.clone())
                        .font(type_::BODY.mono())
                        .color(MC.faint),
                ),
            );
            continue;
        }
        if row_data.expandable {
            let path = row_data.path.clone();
            let chevron = if row_data.expanded { "▾" } else { "▸" };
            row_el = row_el.child(
                row()
                    .key(format!("diff-toggle-{}", row_data.path))
                    .role("button")
                    .label(format!("Toggle {}", row_data.path))
                    .focusable(true)
                    .w(16.0)
                    .center()
                    .on_press(move |s: &mut State, _: &mut Tx| {
                        let current = s.diff.expanded.get(&path).copied();
                        let default = current.unwrap_or(false);
                        // upstream toggles the stored value from its current
                        // effective state; the effective default differs by
                        // depth, so read the rendered expansion instead.
                        let _ = default;
                        let effective = {
                            // recompute effective expansion for the toggled node
                            fn find_depth(
                                nodes: &[DiffNode],
                                path: &str,
                                depth: usize,
                            ) -> Option<usize> {
                                for node in nodes {
                                    if node.path == path {
                                        return Some(depth);
                                    }
                                    if let Some(found) = find_depth(&node.children, path, depth + 1)
                                    {
                                        return Some(found);
                                    }
                                }
                                None
                            }
                            let depth = find_depth(&s.diff.nodes, &path, 0).unwrap_or(0);
                            let node_expanded =
                                s.diff.expanded.get(&path).copied().unwrap_or(depth == 0);
                            node_expanded
                        };
                        s.diff.expanded.insert(path.clone(), !effective);
                    })
                    .child(text(chevron).font(type_::LABEL).color(MC.faint)),
            );
        } else {
            row_el = row_el.child(text(" ").font(type_::LABEL).w(16.0));
        }
        row_el = row_el.child(
            text(format!("{}:", row_data.key))
                .font(type_::BODY.mono())
                .color(MC.text_strong),
        );
        let content_color = if row_data.hidden {
            MC.faint
        } else if row_data.expandable {
            MC.faint
        } else {
            MC.text
        };
        row_el = row_el.child(
            text(row_data.content.clone())
                .font(type_::BODY.mono())
                .color(content_color)
                .pl(4.0),
        );
        rows_col = rows_col.child(row_el);
    }
    // Upstream syncs the two pane scroll positions; rune has no scroll-offset
    // setter, so both panes live inside one shared vertical viewport instead —
    // synchronization is structural and can never drift.
    rows_col
        .key(format!("diff-{pane}-scroll"))
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .into()
}

fn diff_output_panel(s: &State) -> El {
    let mut panel = col()
        .key("diff-viewer")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(4.0);
    let mut chips = row()
        .key("diff-filter-row")
        .w_full()
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .center_y();
    for (index, label) in ["Added", "Removed", "Modified"].iter().enumerate() {
        let on = match index {
            0 => s.diff.filter_added,
            1 => s.diff.filter_removed,
            _ => s.diff.filter_modified,
        };
        chips = chips.child(
            row()
                .key(format!("diff-filter-{}", label.to_lowercase()))
                .role("button")
                .label(format!("Filter {label}"))
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(11.0)
                .fill(if on { MC.accent.alpha(0.25) } else { MC.hover })
                .hover(MC.selected)
                .on_press(move |s: &mut State, _: &mut Tx| match index {
                    0 => s.diff.filter_added = !s.diff.filter_added,
                    1 => s.diff.filter_removed = !s.diff.filter_removed,
                    _ => s.diff.filter_modified = !s.diff.filter_modified,
                })
                .child(text(*label).font(type_::LABEL).color(if on {
                    MC.accent
                } else {
                    MC.faint
                })),
        );
    }
    if !s.diff.error.is_empty() {
        chips = chips.child(
            text(s.diff.error.clone())
                .font(type_::LABEL)
                .color(MC.danger)
                .pl(8.0),
        );
    }
    panel = panel.child(chips);
    if s.diff.error.is_empty() && !s.diff.nodes.is_empty() {
        panel = panel.child(
            row()
                .key("diff-panes")
                .w_full()
                .child(diff_pane(s, true))
                .child(diff_pane(s, false))
                .scroll(ScrollSpec::default())
                .key("diff-panes-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0),
        );
    } else if s.diff.error.is_empty() {
        panel = panel.child(
            text("Enter JSON on both sides to compare")
                .font(type_::LABEL)
                .color(MC.faint)
                .px(10.0),
        );
    }
    panel.into()
}

fn json_generator_input_panel(s: &State) -> El {
    use scripta_core::json_generator::FIELD_TYPES;
    let mut panel = col()
        .key("gen-input-panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(4.0)
        .child(
            row()
                .key("gen-fields-title")
                .h(24.0)
                .px(10.0)
                .center_y()
                .child(text("FIELDS").font(type_::SECTION).color(MC.faint)),
        );
    let mut rows_col = col().key("gen-field-rows").w_full().gap(3.0).px(6.0);
    for (row_index, field) in s.gen_fields.iter().enumerate() {
        let id = field.id;
        let type_label = FIELD_TYPES
            .get(field.type_index)
            .map(|(_, label)| *label)
            .unwrap_or("Unknown");
        let type_menu_key = format!("gen-type-{id}");
        rows_col = rows_col.child(
            row()
                .key(format!("gen-field-{id}"))
                .w_full()
                .center_y()
                .gap(5.0)
                .child(
                    // upstream rows drag-reorder through vuedraggable's grip
                    // handle; reordering applies in row-height steps on drop.
                    row()
                        .key(format!("gen-grip-{id}"))
                        .role("button")
                        .label("Drag to reorder field")
                        .focusable(true)
                        .w(14.0)
                        .h(28.0)
                        .center()
                        .cursor(Cursor::Grab)
                        .help("Drag to reorder")
                        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
                            tx.instant();
                            match d.phase {
                                Phase::Down => {
                                    d.data = row_index as f32;
                                }
                                Phase::Up => {
                                    let start = (d.data as usize).min(s.gen_fields.len());
                                    if start < s.gen_fields.len() {
                                        let stride = 31.0_f32;
                                        let shift = (d.dy / stride).round() as isize;
                                        let target = (start as isize + shift)
                                            .clamp(0, s.gen_fields.len() as isize - 1)
                                            as usize;
                                        if target != start {
                                            let field = s.gen_fields.remove(start);
                                            s.gen_fields.insert(target, field);
                                            if s.tools.selected == 16 {
                                                s.run_tool();
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            }
                        })
                        .child(text("\u{283f}").font(type_::LABEL).color(MC.faint)),
                )
                .child(
                    text_input(&field.name, type_::BODY)
                        .key(format!("gen-name-{id}"))
                        .label("Field name")
                        .placeholder("Field name", MC.faint)
                        .color(MC.text_strong)
                        .single_line()
                        .h(28.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .px(6.0)
                        .fill(MC.editor)
                        .on_edit(move |s: &mut State| {
                            if let Some(field) = s.gen_fields.iter_mut().find(|f| f.id == id) {
                                &mut field.name
                            } else {
                                &mut s.tools.input
                            }
                        }),
                )
                .child(
                    row()
                        .key(type_menu_key)
                        .role("button")
                        .label(format!("Choose type for field {id}"))
                        .focusable(true)
                        .h(28.0)
                        .w(110.0)
                        .px(6.0)
                        .center_y()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            let current = s
                                .gen_fields
                                .iter()
                                .find(|f| f.id == id)
                                .map(|f| f.type_index)
                                .unwrap_or(0);
                            let mut menu = PopupMenu::new();
                            for (type_index, (_, label)) in FIELD_TYPES.iter().enumerate() {
                                menu = menu.item(
                                    PopupItem::new(format!("t{type_index}"), *label)
                                        .checked(type_index == current),
                                );
                            }
                            tx.popup_menu(
                                menu,
                                rune::PointerPress { x: 320.0, y: 200.0 },
                                move |s: &mut State, picked, _: &mut Tx| {
                                    if let Some(picked) = picked.as_deref()
                                        && let Some(index) = picked
                                            .strip_prefix('t')
                                            .and_then(|v| v.parse::<usize>().ok())
                                        && let Some(field) =
                                            s.gen_fields.iter_mut().find(|f| f.id == id)
                                    {
                                        field.type_index = index;
                                    }
                                },
                            );
                        })
                        .child(
                            text(type_label)
                                .font(type_::LABEL)
                                .color(MC.text)
                                .grow(1.0)
                                .min_w(0.0)
                                .shrink(),
                        )
                        .child(text("▾").font(type_::LABEL).color(MC.faint)),
                )
                .child(
                    row()
                        .key(format!("gen-delete-{id}"))
                        .role("button")
                        .label(format!("Delete field {id}"))
                        .focusable(true)
                        .w(24.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.gen_fields.retain(|f| f.id != id);
                        })
                        .child(text("×").font(type_::BODY).color(MC.danger)),
                ),
        );
        let _ = row_index;
    }
    panel = panel.child(rows_col);
    panel = panel.child(
        row()
            .key("gen-add-field")
            .role("button")
            .label("Add field")
            .focusable(true)
            .h(28.0)
            .mx(6.0)
            .center()
            .radius(4.0)
            .fill(MC.hover)
            .hover(MC.selected)
            .on_press(|s: &mut State, _: &mut Tx| {
                let id = s.gen_next_id;
                s.gen_next_id += 1;
                s.gen_fields.push(GenFieldRow {
                    id,
                    name: TextEdit::new(""),
                    type_index: 2,
                });
            })
            .child(text("+ Add Field").font(type_::LABEL).color(MC.text)),
    );
    panel = panel.child(
        row()
            .key("gen-count-row")
            .w_full()
            .px(10.0)
            .center_y()
            .gap(6.0)
            .child(text("ROWS").font(type_::SECTION).color(MC.faint))
            .child(
                text_input(&s.gen_count, type_::BODY)
                    .key("gen-count-input")
                    .label("Row count")
                    .color(MC.text_strong)
                    .single_line()
                    .h(26.0)
                    .w(70.0)
                    .px(6.0)
                    .fill(MC.editor)
                    .on_edit(|s: &mut State| &mut s.gen_count),
            ),
    );
    panel.into()
}

pub(crate) fn tools_space(s: &State) -> El {
    // upstream's exact section grouping and ordering (v6.5.0): display order is a
    // permutation of the internal dispatch indices so flows/keys stay stable
    const TOOL_DISPLAY_ORDER: &[usize] = &[
        0, 1, 2, 3, 4, 5, 6, 7, 8, 20, 21, 22, // converters
        9, 10, 11, 12, 23, // cryptography / security
        13, 14, 15, 24, 25, // web
        16, 17, // generators
        18, 19, // compare
    ];
    let mut tool_rows = col().key("tool-rows").w_full().gap(1.0);
    for (position, index) in TOOL_DISPLAY_ORDER.iter().copied().enumerate() {
        let name = &DEV_TOOLS[index];
        let section = match position {
            0 => Some("CONVERTERS"),
            12 => Some("CRYPTOGRAPHY / SECURITY"),
            17 => Some("WEB"),
            22 => Some("GENERATORS"),
            24 => Some("COMPARE"),
            _ => None,
        };
        if let Some(section) = section {
            tool_rows = tool_rows.child(
                row()
                    .key(format!("tool-section-{}", section.to_lowercase()))
                    .w_full()
                    .h(24.0)
                    .px(8.0)
                    .center_y()
                    .child(text(section).font(type_::SECTION).color(MC.faint)),
            );
        }
        let active = s.tools.selected == index;
        tool_rows = tool_rows.child(
            row()
                .key(format!("tool-{index}"))
                .role("button")
                .label(format!("Open developer tool {name}"))
                .focusable(true)
                .w_full()
                .h(28.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_tool(index))
                .child(
                    text(*name)
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }
    let tool_name = DEV_TOOLS.get(s.tools.selected).copied().unwrap_or("Tool");
    let generator = matches!(s.tools.selected, 11 | 12 | 16 | 17);
    let inputless_generator = matches!(s.tools.selected, 11 | 12 | 17);
    let secret_panel: El = if s.tools.selected == 10 {
        col()
            .key("tool-secret-panel")
            .w_full()
            .gap(2.0)
            .child(
                row()
                    .key("tool-secret-title")
                    .h(24.0)
                    .px(10.0)
                    .center_y()
                    .child(text("SECRET KEY").font(type_::SECTION).color(MC.faint)),
            )
            .child(
                text_input(&s.tools.secret_input, type_::BODY.mono())
                    .key("tool-secret-input")
                    .label("HMAC secret key")
                    .placeholder("Enter secret key", MC.faint)
                    .color(MC.text_strong)
                    .single_line()
                    .w_full()
                    .h(34.0)
                    .px(10.0)
                    .fill(MC.editor)
                    .on_edit(|s: &mut State| &mut s.tools.secret_input)
                    .on_input_change(|s: &mut State, _: &mut Tx| s.run_tool()),
            )
            .into()
    } else if matches!(s.tools.selected, 18 | 19 | 24) {
        col()
            .key("tool-diff-right-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .gap(2.0)
            .child(
                row()
                    .key("tool-diff-right-title")
                    .h(24.0)
                    .px(10.0)
                    .center_y()
                    .child(text(match s.tools.selected {
                        19 => "RIGHT TEXT",
                        24 => "TEST TEXT",
                        _ => "RIGHT JSON",
                    }).font(type_::SECTION).color(MC.faint)),
            )
            .child(
                text_input(&s.tools.secret_input, type_::BODY.mono())
                    .key("tool-secret-input")
                    .label("Secondary input")
                    .placeholder(match s.tools.selected {
                        19 => "Enter right text",
                        24 => "Enter text to test against",
                        _ => "Enter right JSON",
                    }, MC.faint)
                    .color(MC.text_strong)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(10.0)
                    .py(8.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.tools.secret_input)
                    .on_input_change(|s: &mut State, _: &mut Tx| s.run_tool()),
            )
            .into()
    } else {
        col().key("tool-secret-empty").h(0.0).into()
    };

    let input_panel: El = if inputless_generator {
        col().key("tool-input-empty").w(0.0).into()
    } else {
        col()
            .key("tool-input-panel")
            .w_full()
            .h(170.0)
            .fill(MC.editor)
            .child(
                row()
                    .key("tool-input-title")
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .child(
                        text(if s.tools.selected == 16 { "" } else { "Input" })
                            .font(type_::SECTION)
                            .color(MC.faint),
                    ),
            )
            .child(if s.tools.selected == 8 {
                let mut fields = col()
                    .key("color-input-fields")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .px(10.0)
                    .py(8.0)
                    .gap(8.0);
                for (index, label) in ["HEX", "RGB", "HSL", "HSV"].iter().enumerate() {
                    let edit = match index {
                        0 => &s.tools.color_hex,
                        1 => &s.tools.color_rgb,
                        2 => &s.tools.color_hsl,
                        _ => &s.tools.color_hsv,
                    };
                    fields = fields.child(
                        row()
                            .key(format!("color-field-row-{}", label.to_lowercase()))
                            .w_full()
                            .center_y()
                            .gap(8.0)
                            .child(text(*label).font(type_::LABEL).color(MC.faint).w(34.0))
                            .child(
                                text_input(edit, type_::BODY.mono())
                                    .key(format!("color-input-{}", label.to_lowercase()))
                                    .label(format!("{label} color value"))
                                    .color(MC.text_strong)
                                    .single_line()
                                    .h(30.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .px(6.0)
                                    .fill(MC.editor)
                                    .on_edit(move |s: &mut State| match index {
                                        0 => &mut s.tools.color_hex,
                                        1 => &mut s.tools.color_rgb,
                                        2 => &mut s.tools.color_hsl,
                                        _ => &mut s.tools.color_hsv,
                                    })
                                    .on_input_change(move |s: &mut State, _: &mut Tx| {
                                        s.sync_color_fields(index)
                                    }),
                            ),
                    );
                }
                fields.into()
            } else if s.tools.selected == 16 {
                json_generator_input_panel(s)
            } else {
                let editor = text_input(&s.tools.input, type_::BODY.mono())
                    .key("tool-input")
                    .label("Developer tool input")
                    .placeholder(
                        if s.tools.selected == 16 {
                            "Enter schema JSON"
                        } else {
                            "Enter input"
                        },
                        MC.faint,
                    )
                    .color(MC.text_strong)
                    .w_full()
                    .px(10.0)
                    .fill(MC.editor)
                    .on_edit(|s: &mut State| &mut s.tools.input)
                    .on_input_change(|s: &mut State, _: &mut Tx| s.run_tool());
                if s.tools.selected == 10 {
                    editor.single_line().h(34.0).into()
                } else {
                    editor
                        .grow(1.0)
                        .min_h(0.0)
                        .py(8.0)
                        .return_inserts_newline(true)
                        .into()
                }
            })
            .child(secret_panel)
            .into()
    };

    row()
        .key("tools-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("tools-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(5.0)
                .py(8.0)
                .gap(4.0)
                .child(
                    row()
                        .key("tools-sidebar-title")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("Developer Tools")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(tool_rows),
                ),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            col()
                .key("tool-main")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor)
                .child(
                    row()
                        .key("tool-titlebar")
                        .h(56.0)
                        .px(12.0)
                        .center_y()
                        .gap(8.0)
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(tool_name)
                                        .font(type_::TITLE)
                                        .color(MC.text_strong)
                                        .truncate(),
                                )
                                .child(
                                    text(
                                        DEV_TOOL_DESCRIPTIONS
                                            .get(s.tools.selected)
                                            .copied()
                                            .unwrap_or(""),
                                    )
                                    .font(type_::LABEL)
                                    .color(MC.faint)
                                    .truncate(),
                                ),
                        )
                        .child(if generator {
                            row()
                                .key("tool-generate")
                                .role("button")
                                .label("Generate")
                                .focusable(true)
                                .h(26.0)
                                .px(9.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.accent.alpha(0.2))
                                .hover(MC.hover)
                                .on_press(|s: &mut State, _: &mut Tx| s.run_tool())
                                .child(text("Generate").font(type_::LABEL).color(MC.accent))
                                .into()
                        } else {
                            col().key("tool-generate-empty").w(0.0).into()
                        })
                        .child(
                            row()
                                .key("tool-copy")
                                .role("button")
                                .label("Copy tool output")
                                .focusable(true)
                                .h(26.0)
                                .px(9.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, tx: &mut Tx| {
                                    s.toast(ToastKind::Success, "Copied to clipboard");
                                    tx.copy(s.tools.output.text.clone());
                                    s.status = "Tool output copied".into();
                                })
                                .child(text("Copy").font(type_::LABEL).color(MC.text)),
                        ),
                )
                .child(if s.tools.selected == 11 {
                    let mut options_row = row()
                        .key("password-options")
                        .w_full()
                        .px(12.0)
                        .py(6.0)
                        .gap(8.0)
                        .center_y()
                        .child(text("Length").font(type_::LABEL).color(MC.faint))
                        .child(
                            text_input(&s.tools.password_length, type_::BODY.mono())
                                .key("pw-length-input")
                                .label("Password length")
                                .color(MC.text_strong)
                                .w(52.0)
                                .px(6.0)
                                .py(2.0)
                                .fill(MC.editor)
                                .on_edit(|s: &mut State| &mut s.tools.password_length)
                                .on_input_change(|s: &mut State, _: &mut Tx| s.run_tool()),
                        );
                    for (key, label, on) in [
                        ("numbers", "Numbers", s.tools.password_numbers),
                        ("symbols", "Symbols", s.tools.password_symbols),
                        ("uppercase", "Uppercase", s.tools.password_uppercase),
                        ("lowercase", "Lowercase", s.tools.password_lowercase),
                    ] {
                        options_row = options_row.child(
                            row()
                                .key(format!("pw-toggle-{key}"))
                                .role("button")
                                .label(format!("Toggle {label}"))
                                .focusable(true)
                                .h(24.0)
                                .px(8.0)
                                .center()
                                .radius(12.0)
                                .fill(if on { MC.accent.alpha(0.25) } else { MC.hover })
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    match key {
                                        "numbers" => {
                                            s.tools.password_numbers = !s.tools.password_numbers
                                        }
                                        "symbols" => {
                                            s.tools.password_symbols = !s.tools.password_symbols
                                        }
                                        "uppercase" => {
                                            s.tools.password_uppercase = !s.tools.password_uppercase
                                        }
                                        _ => s.tools.password_lowercase = !s.tools.password_lowercase,
                                    }
                                    s.run_tool();
                                })
                                .child(text(label).font(type_::LABEL).color(if on {
                                    MC.accent
                                } else {
                                    MC.faint
                                })),
                        );
                    }
                    options_row.into()
                } else {
                    col().key("password-options-empty").w(0.0).into()
                })
                .child(if s.tools.selected == 17 {
                    let mut options_row = row()
                        .key("lorem-options")
                        .w_full()
                        .px(12.0)
                        .py(6.0)
                        .gap(8.0)
                        .center_y()
                        .child(text("Count").font(type_::LABEL).color(MC.faint))
                        .child(
                            text_input(&s.tools.lorem_count, type_::BODY.mono())
                                .key("lorem-count-input")
                                .label("Lorem ipsum count")
                                .color(MC.text_strong)
                                .w(52.0)
                                .px(6.0)
                                .py(2.0)
                                .fill(MC.editor)
                                .on_edit(|s: &mut State| &mut s.tools.lorem_count)
                                .on_input_change(|s: &mut State, _: &mut Tx| s.run_tool()),
                        );
                    for (index, label) in [
                        (0usize, "Words"),
                        (1usize, "Sentences"),
                        (2usize, "Paragraphs"),
                    ] {
                        let on = s.tools.lorem_type == index;
                        options_row = options_row.child(
                            row()
                                .key(format!("lorem-type-{}", label.to_lowercase()))
                                .role("button")
                                .label(format!("Lorem type {label}"))
                                .focusable(true)
                                .h(24.0)
                                .px(8.0)
                                .center()
                                .radius(12.0)
                                .fill(if on { MC.accent.alpha(0.25) } else { MC.hover })
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.tools.lorem_type = index;
                                    s.run_tool();
                                })
                                .child(text(label).font(type_::LABEL).color(if on {
                                    MC.accent
                                } else {
                                    MC.faint
                                })),
                        );
                    }
                    options_row.into()
                } else {
                    col().key("lorem-options-empty").w(0.0).into()
                })
                .child(if matches!(s.tools.selected, 1 | 2 | 4 | 14 | 25) {
                    let (encode_label, decode_label) = match s.tools.selected {
                        1 => ("Text → Unicode", "Unicode → Text"),
                        2 => ("Text → ASCII", "ASCII → Text"),
                        4 => ("Text → Base64", "Base64 → Text"),
                        25 => ("Encode Entities", "Decode Entities"),
                        _ => ("URL Encode", "URL Decode"),
                    };
                    let decode = match s.tools.selected {
                        1 => s.tools.unicode_decode,
                        2 => s.tools.ascii_decode,
                        4 => s.tools.base64_decode,
                        25 => s.tools.html_decode,
                        _ => s.tools.url_decode,
                    };
                    let mut mode_row = row()
                        .key("tool-mode-options")
                        .w_full()
                        .px(12.0)
                        .py(6.0)
                        .gap(8.0)
                        .center_y();
                    for (is_decode, label) in [(false, encode_label), (true, decode_label)] {
                        let on = decode == is_decode;
                        mode_row = mode_row.child(
                            row()
                                .key(if is_decode {
                                    "mode-decode".to_string()
                                } else {
                                    "mode-encode".to_string()
                                })
                                .role("button")
                                .label(label)
                                .focusable(true)
                                .h(24.0)
                                .px(8.0)
                                .center()
                                .radius(12.0)
                                .fill(if on { MC.accent.alpha(0.25) } else { MC.hover })
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    match s.tools.selected {
                                        1 => s.tools.unicode_decode = is_decode,
                                        2 => s.tools.ascii_decode = is_decode,
                                        4 => s.tools.base64_decode = is_decode,
                                        25 => s.tools.html_decode = is_decode,
                                        _ => s.tools.url_decode = is_decode,
                                    }
                                    s.run_tool();
                                })
                                .child(text(label).font(type_::LABEL).color(if on {
                                    MC.accent
                                } else {
                                    MC.faint
                                })),
                        );
                    }
                    mode_row.into()
                } else {
                    col().key("tool-mode-options-empty").w(0.0).into()
                })
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .child(input_panel)
                        .child(
                            col()
                                .key("tool-output-panel")
                                .w_full()
                                .grow(1.0)
                                .h_full()
                                .fill(MC.sidebar)
                                .child(
                                    row()
                                        .key("tool-output-title")
                                        .h(34.0)
                                        .px(10.0)
                                        .center_y()
                                        .child(text("Output").font(type_::SECTION).color(MC.faint)),
                                )
                                .child(if s.tools.selected == 18 {
                                    diff_output_panel(s)
                                } else if matches!(s.tools.selected, 0 | 8 | 9 | 10 | 13) {
                                    let mut hash_rows = col()
                                        .key("tool-output-rows")
                                        .w_full()
                                        .grow(1.0)
                                        .min_h(0.0)
                                        .px(10.0)
                                        .py(8.0)
                                        .gap(8.0);
                                    for block in s.tools.output.text.split("\n\n") {
                                        let Some((label, value)) = block.split_once(":\n") else {
                                            continue;
                                        };
                                        let label = label.trim().to_string();
                                        let value = value.trim().to_string();
                                        if label.is_empty() {
                                            continue;
                                        }
                                        let copy_value = value.clone();
                                        let copy_key = format!(
                                            "tool-copy-{}",
                                            label.replace(' ', "-").to_lowercase()
                                        );
                                        hash_rows = hash_rows.child(
                                            row()
                                                .key(format!(
                                                    "tool-row-{}",
                                                    label.replace(' ', "-").to_lowercase()
                                                ))
                                                .w_full()
                                                .center_y()
                                                .gap(8.0)
                                                .child(
                                                    text(label).font(type_::LABEL).color(MC.faint),
                                                )
                                                .child(
                                                    text(value)
                                                        .font(type_::BODY.mono())
                                                        .color(MC.text_strong)
                                                        .grow(1.0)
                                                        .min_w(0.0)
                                                        .shrink()
                                                        .wrap_anywhere(),
                                                )
                                                .child(
                                                    row()
                                                        .key(copy_key)
                                                        .role("button")
                                                        .label("Copy digest")
                                                        .focusable(true)
                                                        .h(22.0)
                                                        .px(7.0)
                                                        .center()
                                                        .radius(4.0)
                                                        .fill(MC.hover)
                                                        .hover(MC.selected)
                                                        .on_press(
                                                            move |s: &mut State, tx: &mut Tx| {
                                                                s.toast(
                                                                    ToastKind::Success,
                                                                    "Copied to clipboard",
                                                                );
                                                                tx.copy(copy_value.clone());
                                                                s.status = "Digest copied".into();
                                                            },
                                                        )
                                                        .child(
                                                            icon(&icons::COPY, 13.0).color(MC.muted),
                                                        ),
                                                ),
                                        );
                                    }
                                    hash_rows.into()
                                } else {
                                    text_input(&s.tools.output, type_::BODY.mono())
                                        .key("tool-output")
                                        .label("Developer tool output")
                                        .color(MC.text_strong)
                                        .w_full()
                                        .grow(1.0)
                                        .min_h(0.0)
                                        .px(10.0)
                                        .py(8.0)
                                        .fill(MC.sidebar)
                                        .read_only(true)
                                        .return_inserts_newline(true)
                                        .on_edit(|s: &mut State| &mut s.tools.output)
                                        .into()
                                }),
                        ),
                ),
        )
}

fn move_math_sheet_selection(s: &mut State, delta: isize) {
    let query = s.math_state.search_edit.text.trim().to_lowercase();
    let mut sheets = s
        .math
        .sheets()
        .iter()
        .filter(|sheet| query.is_empty() || sheet.name.to_lowercase().contains(&query))
        .collect::<Vec<_>>();
    sheets.sort_by(|left, right| compare_math_sheets(left, right, s.math_state.sort, s.math_state.order));
    if sheets.is_empty() {
        return;
    }
    let current = sheets
        .iter()
        .position(|sheet| Some(sheet.id.as_str()) == s.math.active_sheet_id());
    let next = match current {
        Some(index) => (index as isize + delta).clamp(0, sheets.len() as isize - 1) as usize,
        None if delta >= 0 => 0,
        None => sheets.len() - 1,
    };
    let id = sheets[next].id.clone();
    s.select_math_sheet(id);
}

pub(crate) fn math_space(s: &State) -> El {
    let query = s.math_state.search_edit.text.trim().to_lowercase();
    let mut sheets = s
        .math
        .sheets()
        .iter()
        .filter(|sheet| query.is_empty() || sheet.name.to_lowercase().contains(&query))
        .collect::<Vec<_>>();
    sheets.sort_by(|left, right| compare_math_sheets(left, right, s.math_state.sort, s.math_state.order));
    let filtered_sheets_empty = sheets.is_empty();
    let compact_math_rows = s.preferences.preferences().compact_list_mode;

    let mut sheet_rows = col().key("math-sheet-rows").w_full().gap(1.0);
    for (sheet_index, sheet) in sheets.into_iter().enumerate() {
        let id = sheet.id.clone();
        let double_id = sheet.id.clone();
        let menu_id = sheet.id.clone();
        let key_id = sheet.id.clone();
        let active = s.math.active_sheet_id() == Some(sheet.id.as_str());
        let editing = s.editing_math_sheet.as_deref() == Some(sheet.id.as_str());
        let name_content: El = if editing {
            text_input(&s.math_state.name_edit, type_::BODY)
                .key("math-rename-input")
                .label("Rename math sheet")
                .single_line()
                .color(MC.text_strong)
                .grow(1.0)
                .h(22.0)
                .px(2.0)
                .fill(MC.list)
                .radius(3.0)
                .on_edit(|s: &mut State| &mut s.math_state.name_edit)
                .on_submit(|s: &mut State, _: &mut Tx| s.submit_rename_math_sheet())
                .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                    if ev.key == Key::Escape {
                        s.editing_math_sheet = None;
                        true
                    } else {
                        false
                    }
                })
                .into()
        } else {
            if compact_math_rows {
                row()
                    .w(0.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(sheet.name.clone())
                            .font(type_::BODY)
                            .color(if active { MC.text_strong } else { MC.text })
                            .truncate(),
                    )
                    .child(spacer())
                    .child(
                        text(format_date(sheet.updated_at))
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .truncate(),
                    )
                    .into()
            } else {
                col()
                    .w(0.0)
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        text(sheet.name.clone())
                            .font(type_::BODY)
                            .color(if active { MC.text_strong } else { MC.text })
                            .truncate(),
                    )
                    .child(
                        text(format_date(sheet.updated_at))
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .truncate(),
                    )
                    .into()
            }
        };
        sheet_rows = sheet_rows.child(
            row()
                .key(format!("math-sheet-{sheet_index}"))
                .role("button")
                .label(format!("Open math sheet {}", sheet.name))
                .focusable(true)
                .w_full()
                .h(if compact_math_rows { 30.0 } else { 42.0 })
                .px(8.0)
                .center_y()
                .gap(7.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_math_sheet(id.clone()))
                .on_key(
                    move |s: &mut State, ev: &KeyEvent, _: &mut Tx| match ev.key {
                        Key::Backspace | Key::Delete => {
                            if s.editing_math_sheet.is_none() {
                                s.confirm_action =
                                    Some(ConfirmAction::DeleteMathSheet(key_id.clone()));
                            }
                            true
                        }
                        Key::Down => {
                            move_math_sheet_selection(s, 1);
                            true
                        }
                        Key::Up => {
                            move_math_sheet_selection(s, -1);
                            true
                        }
                        _ => false,
                    },
                )
                .on_double_press(move |s: &mut State, tx: &mut Tx| {
                    s.start_rename_math_sheet(double_id.clone(), tx)
                })
                .on_secondary_press(move |_: &mut State, press, tx: &mut Tx| {
                    let id = menu_id.clone();
                    tx.popup_menu(
                        PopupMenu::new()
                            .item(PopupItem::new("rename", "Rename Sheet"))
                            .item(PopupItem::new("delete", "Delete Sheet")),
                        press,
                        move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                            Some("rename") => s.start_rename_math_sheet(id.clone(), tx),
                            Some("delete") => {
                                s.confirm_action = Some(ConfirmAction::DeleteMathSheet(id.clone()))
                            }
                            _ => {}
                        },
                    );
                })
                .child(icon(&icons::FILE_TEXT, 13.0).color(if active {
                    MC.text_strong
                } else {
                    MC.faint
                }))
                .child(name_content),
        );
    }
    let active_sheet_id = s.math.active_sheet_id().map(str::to_string);
    let active_name = active_sheet_id
        .as_deref()
        .and_then(|id| s.math.sheet(id))
        .map(|sheet| sheet.name.clone());
    let editor_or_empty: El = if active_name.is_some() {
        text_input(&s.math_state.editor, type_::BODY.mono().lh(22.0))
            .key("math-editor")
            .label("Math sheet expressions")
            .placeholder("price = 12", MC.faint)
            .color(MC.text_strong)
            .caret(MC.text_strong, MC.accent.alpha(0.25))
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(4.0)
            .py(4.0)
            .fill(MC.editor)
            .return_inserts_newline(true)
            .spans(math_editor_spans(&s.math_state.editor.text))
            .rich_style(RichStyle {
                code_bg: Color::TRANSPARENT,
                code_block_bg: Color::TRANSPARENT,
                ..RichStyle::default()
            })
            .code_block_style(
                CodeBlockStyle::new()
                    .line_numbers(true)
                    .padding(0.0, 0.0)
                    .spacing(0.0)
                    .line_number_color(MC.faint)
                    .gutter_divider(Color::TRANSPARENT),
            )
            .on_edit(|s: &mut State| &mut s.math_state.editor)
            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_math_dirty(tx))
            .into()
    } else {
        col()
            .key("math-empty")
            .w_full()
            .grow(1.0)
            .center()
            .gap(8.0)
            .fill(MC.editor)
            .child(icon(&icons::CALCULATOR, 48.0).color(MC.faint.alpha(0.35)))
            .into()
    };

    let preferences = s.preferences.preferences();
    let math_format_settings = MathFormatSettings {
        locale: preferences.math_locale.clone(),
        decimal_places: preferences.math_decimal_places as usize,
        date_format: preferences.math_date_format.clone(),
    };
    let evaluated = evaluate_math_lines(&s.math_state.editor.text);
    let active_line = s.math_state.editor.text[..s.math_state.editor.focus.min(s.math_state.editor.text.len())]
        .bytes()
        .filter(|byte| *byte == b'\n')
        .count();
    let mut result_rows = col().key("math-result-rows").w_full().gap(0.0);
    for (index, _) in s.math_state.editor.text.lines().take(1000).enumerate() {
        let line = index + 1;
        let result = evaluated.iter().find(|result| result.line == line);
        let formatted_output = result.map_or_else(String::new, |result| {
            format_math_output(&result.output, &math_format_settings)
        });
        let output = formatted_output.as_str();
        let copy_output = output.to_string();
        let error = result.is_some_and(|result| result.error);
        let numeric_active =
            result.is_some_and(|result| result.numeric_value.is_some()) && index == active_line;
        result_rows = result_rows.child(
            row()
                .key(format!("math-result-{line}"))
                .h(22.0)
                .w_full()
                .px(12.0)
                .center_y()
                .cursor(if output.is_empty() {
                    Cursor::Default
                } else {
                    Cursor::Pointer
                })
                .help(if output.is_empty() { "" } else { "Copy result" })
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if !copy_output.is_empty() {
                        s.toast(ToastKind::Success, "Copied to clipboard");
                        tx.copy(copy_output.clone());
                        s.status = "Math result copied".into();
                    }
                })
                .child(spacer())
                .child(
                    text(output)
                        .font(type_::BODY.mono())
                        .color(if error {
                            MC.danger
                        } else if output.is_empty() {
                            Color::TRANSPARENT
                        } else if numeric_active {
                            MC.text_strong
                        } else {
                            MC.text
                        })
                        .truncate(),
                ),
        );
    }

    let total = evaluated
        .iter()
        .filter_map(|result| result.numeric_value)
        .sum::<f64>();
    let total_text = format_math_output(&format_math_total(total), &math_format_settings);
    let total_copy = total_text.clone();
    let mut results_panel_column = col()
        .key("math-results")
        .w(220.0)
        .h_full()
        .fill(MC.editor)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .py(4.0)
                .scroll(ScrollSpec::default())
                .child(result_rows),
        );
    if s.math_state.total_visible {
        results_panel_column = results_panel_column
            .child(
                row()
                    .key("math-total-divider")
                    .w_full()
                    .h(1.0)
                    .fill(MC.border),
            )
            .child(
                row()
                    .key("math-total")
                    .role("button")
                    .label(format!("Copy total {total_text}"))
                    .focusable(true)
                    .w_full()
                    .h(33.0)
                    .px(12.0)
                    .center_y()
                    .cursor(Cursor::Pointer)
                    .help("Copy total")
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.toast(ToastKind::Success, "Copied to clipboard");
                        tx.copy(total_copy.clone());
                        s.status = "Math total copied".into();
                    })
                    .child(text("TOTAL").font(type_::LABEL).color(MC.faint))
                    .child(spacer())
                    .child(
                        text(total_text)
                            .font(type_::BODY.mono())
                            .color(MC.text)
                            .truncate(),
                    ),
            );
    }
    results_panel_column = results_panel_column
        .child(row().key("math-docs-divider").w_full().h(1.0).fill(MC.border))
        .child(
            row()
                .key("math-results-footer")
                .w_full()
                .h(33.0)
                .px(8.0)
                .center_y()
                .child(
                    row()
                        .key("math-documentation")
                        .role("button")
                        .label("Open math notebook documentation")
                        .focusable(true)
                        .h(24.0)
                        .px(7.0)
                        .center_y()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            match tx.open_url(
                                "https://masscode.io/documentation/math-notebook.html?ref=masscode-app",
                            ) {
                                Ok(()) => s.status = "Math documentation opened".into(),
                                Err(error) => s.status = format!("Open documentation failed: {error}"),
                            }
                        })
                        .child(text("Documentation").font(type_::BODY).color(MC.text)),
                )
                .child(spacer())
                .child(
                    row()
                        .key("math-total-toggle")
                        .role("button")
                        .label("Toggle math total")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.math_state.total_visible = !s.math_state.total_visible;
                        })
                        .child(text("Σ").font(type_::BODY).color(MC.text_strong)),
                ),
        );
    let results_panel: El = if active_name.is_some() {
        results_panel_column.into()
    } else {
        col().key("math-results-empty").w(0.0).into()
    };

    let sheet_list: El = if s.math.sheets().is_empty() {
        col()
            .key("math-sheet-empty")
            .w_full()
            .py(28.0)
            .center()
            .child(text("No Sheets").font(type_::LABEL).color(MC.faint))
            .into()
    } else if filtered_sheets_empty {
        col()
            .key("math-sheet-no-results")
            .w_full()
            .py(28.0)
            .center()
            .child(text("No results").font(type_::LABEL).color(MC.faint))
            .into()
    } else {
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(sheet_rows)
            .into()
    };

    row()
        .key("math-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            col()
                .key("math-sidebar")
                .w(if s.sidebar_hidden {
                    0.0
                } else {
                    s.sidebar_width
                })
                .h_full()
                .fill(MC.sidebar)
                .px(5.0)
                .py(8.0)
                .gap(4.0)
                .child(
                    row()
                        .key("math-sidebar-title")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("Math Notebook")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        ),
                )
                .child(
                    row()
                        .key("math-list-heading")
                        .h(22.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("SHEET LIST")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .grow(1.0),
                        )
                        .child(small_icon_button(
                            "new-math-sheet".into(),
                            &icons::PLUS,
                            "New math sheet",
                            |s: &mut State, _: &mut Tx| s.new_math_sheet(),
                        )),
                )
                .child(
                    row()
                        .key("math-search-row")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .gap(5.0)
                        .child(icon(&icons::SEARCH, 13.0).color(MC.faint))
                        .child(
                            text_input(&s.math_state.search_edit, type_::BODY)
                                .key("math-search")
                                .label("Search math sheets")
                                .placeholder("Search sheets...", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(24.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(|s: &mut State| &mut s.math_state.search_edit)
                                .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| match ev
                                    .key
                                {
                                    Key::Down => {
                                        move_math_sheet_selection(s, 1);
                                        true
                                    }
                                    Key::Up => {
                                        move_math_sheet_selection(s, -1);
                                        true
                                    }
                                    Key::Escape => {
                                        s.math_state.search_edit.replace_text("");
                                        true
                                    }
                                    _ => false,
                                }),
                        ),
                )
                .child(sheet_list),
        )
        .child(resize_handle("sidebar-resize", true))
        .child(
            row()
                .key("math-main")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .min_h(0.0)
                .fill(MC.editor)
                .child(editor_or_empty)
                .child(
                    col()
                        .key("math-results-divider")
                        .w(1.0)
                        .h_full()
                        .fill(MC.border),
                )
                .child(results_panel),
        )
}
