//! Editor chrome and detail dispatch: editor header/footer, content search panel, JSON graph visualizer, the detail view itself. Extracted from main.rs.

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
use crate::editor_render::*;

fn editor_header(s: &State, snippet: &Snippet) -> El {
    let mut tabs = row().key("fragment-tabs").center_y().gap(2.0);
    for fragment in &snippet.fragments {
        tabs = tabs.child(fragment_tab(
            s,
            fragment,
            s.selected_fragment == Some(fragment.id),
            snippet.fragments.len() > 1,
        ));
    }
    tabs = tabs.child(small_icon_button(
        "add-fragment".into(),
        &icons::PLUS,
        "Add fragment",
        |s: &mut State, _: &mut Tx| s.add_fragment(),
    ));

    let name = text_input(&s.name_edit, type_::BODY)
        .key("snippet-name")
        .label("Snippet name")
        .placeholder("Untitled snippet", MC.faint)
        .single_line()
        .color(MC.text_strong)
        .w(340.0)
        .h(26.0)
        .px(2.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.name_edit)
        .on_submit(|s: &mut State, _: &mut Tx| s.rename_current());

    col()
        .key("editor-header")
        .w_full()
        .child(
            row()
                .w_full()
                .h(36.0)
                .px(12.0)
                .center_y()
                .gap(4.0)
                .child(name)
                .child(spacer())
                .child(small_icon_button(
                    "editor-image".into(),
                    &icons::IMAGE,
                    "Screenshot preview",
                    |s: &mut State, _: &mut Tx| {
                        s.code_image_open = !s.code_image_open;
                        if s.code_image_open {
                            s.json_visualizer_open = false;
                            s.code_preview_open = false;
                        }
                    },
                ))
                .child(if code_preview_available(s, snippet) {
                    small_icon_button(
                        "toggle-code-preview".into(),
                        &icons::EYE,
                        "Toggle preview",
                        |s: &mut State, _: &mut Tx| {
                            s.code_preview_open = !s.code_preview_open;
                            if s.code_preview_open {
                                s.code_image_open = false;
                                s.json_visualizer_open = false;
                            }
                        },
                    )
                } else {
                    row().key("code-preview-hidden").size(0.0, 0.0)
                })
                .child(
                    if snippet
                        .fragments
                        .iter()
                        .find(|fragment| s.selected_fragment == Some(fragment.id))
                        .or_else(|| snippet.fragments.first())
                        .is_some_and(|fragment| fragment.language == "json")
                    {
                        small_icon_button(
                            "toggle-json-visualizer".into(),
                            &icons::NETWORK,
                            "JSON visualizer",
                            |s: &mut State, _: &mut Tx| {
                                s.json_visualizer_open = !s.json_visualizer_open;
                                if s.json_visualizer_open {
                                    s.code_preview_open = false;
                                }
                                s.json_visualizer_pan = [0.0, 0.0];
                                s.json_visualizer_zoom = 1.0;
                                s.json_node_positions.clear();
                                s.json_drag_node = None;
                            },
                        )
                    } else {
                        row().key("json-visualizer-hidden").size(0.0, 0.0)
                    },
                )
                .child(small_icon_button(
                    "editor-description".into(),
                    &icons::TEXT,
                    "Add description",
                    |s: &mut State, _: &mut Tx| s.toggle_preferred_descriptions(),
                ))
                .child(small_icon_button(
                    "toggle-sidebar".into(),
                    &icons::PANEL_LEFT,
                    "Hide sidebar",
                    |s: &mut State, _: &mut Tx| s.toggle_primary_sidebar(),
                ))
                .child(small_icon_button(
                    "toggle-secondary".into(),
                    &icons::PANEL_RIGHT,
                    "Toggle AI assistant panel",
                    |s: &mut State, _: &mut Tx| s.toggle_ai_panel(),
                )),
        )
        .child(divider_horizontal("editor-title-divider"))
        .child(
            row()
                .w_full()
                .h(32.0)
                .px(8.0)
                .center_y()
                .child(tabs)
                .child(spacer())
                .child(
                    text(if s.dirty { "Unsaved" } else { "" })
                        .font(type_::LABEL)
                        .color(if s.dirty { MC.accent } else { MC.faint }),
                )
                .child(
                    // upstream EditorHeader: copy the active fragment from the tab row's right end
                    row()
                        .key("editor-copy-fragment")
                        .role("button")
                        .label("Copy fragment content")
                        .focusable(true)
                        .h(20.0)
                        .px(5.0)
                        .center_y()
                        .radius(3.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            tx.copy(s.editor.text.clone());
                            s.toast(ToastKind::Success, "Copied to clipboard");
                        })
                        .child(text("Copy").font(type_::LABEL).color(MC.faint)),
                ),
        )
        .child(divider_horizontal("editor-tabs-divider"))
        .child(editor_description(s, snippet))
        .child(editor_tags(s, snippet))
}

fn editor_footer(s: &State, snippet: &Snippet) -> El {
    let fragment = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first());
    let language_value = fragment
        .map_or("plain_text", |fragment| fragment.language.as_str())
        .to_string();
    let language = languages::display_name(&language_value).map_or_else(
        || {
            let lower = language_value.replace('_', " ");
            let mut chars = lower.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().collect::<String>() + chars.as_str()
            })
        },
        str::to_string,
    );
    let (line, column) = line_col(&s.editor.text, s.editor.focus);
    col()
        .key("editor-footer")
        .w_full()
        .child(divider_horizontal("editor-footer-divider"))
        .child(
            row()
                .w_full()
                .h(22.0)
                .px(12.0)
                .center_y()
                .child(
                    row()
                        .key("language-picker")
                        .role("button")
                        .label(format!("Select language, current {language}"))
                        .focusable(true)
                        .h(20.0)
                        .px(4.0)
                        .center_y()
                        .radius(3.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.language_picker_open = !s.language_picker_open;
                            if s.language_picker_open {
                                s.language_query.replace_text("");
                                s.language_picker_index = 0;
                                tx.focus("language-search", false);
                            }
                        })
                        .child(
                            text(language.clone())
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .grow(1.0),
                        ),
                )
                .child(spacer())
                .child(
                    text(format!("Ln {line}, Col {column}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

fn content_search_panel(s: &State) -> El {
    let count = s.content_search_matches.len();
    let current = s.content_search_index.map_or(0, |index| index + 1);
    let input = text_input(&s.content_search_query, type_::BODY)
        .key("content-search-input")
        .label("Search in snippet")
        .placeholder("Search in snippet...", MC.faint)
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .single_line()
        .w_full()
        .h(28.0)
        .px(4.0)
        .on_edit(|s: &mut State| &mut s.content_search_query)
        .on_input_change(|s: &mut State, _: &mut Tx| {
            s.refresh_content_search(true);
        })
        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| match ev.key {
            Key::Escape => {
                s.close_content_search();
                tx.focus("snippet-editor", false);
                true
            }
            Key::Enter => {
                let direction = if ev.mods.shift { -1 } else { 1 };
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current + direction);
                true
            }
            Key::Down => {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current + 1);
                true
            }
            Key::Up => {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current - 1);
                true
            }
            _ => false,
        });

    row()
        .key("content-search-panel")
        .role("search")
        .w_full()
        .h(36.0)
        .px(8.0)
        .center_y()
        .gap(4.0)
        .fill(MC.editor)
        .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
        .child(row().grow(1.0).min_w(0.0).center_y().child(input))
        .child(
            row().w(48.0).center().child(
                text(format!("{current} / {count}"))
                    .font(type_::LABEL)
                    .color(MC.muted),
            ),
        )
        .child(small_icon_button(
            "content-search-previous".into(),
            &icons::CHEVRON_UP,
            "Previous match",
            |s: &mut State, _: &mut Tx| {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current - 1);
            },
        ))
        .child(small_icon_button(
            "content-search-next".into(),
            &icons::CHEVRON_DOWN,
            "Next match",
            |s: &mut State, _: &mut Tx| {
                let current = s.content_search_index.unwrap_or(0) as isize;
                s.select_content_search_match(current + 1);
            },
        ))
        .child(small_icon_button(
            "content-search-close".into(),
            &icons::X,
            "Close search",
            |s: &mut State, tx: &mut Tx| {
                s.close_content_search();
                tx.focus("snippet-editor", false);
            },
        ))
}

#[derive(Clone, Debug)]
struct JsonGraphNode {
    label: String,
    object: bool,
    value: serde_json::Value,
    children: Vec<usize>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

fn json_display_value(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "null".into(),
        serde_json::Value::Bool(value) => value.to_string(),
        serde_json::Value::Number(value) => value.to_string(),
        serde_json::Value::String(value) => format!("\"{value}\""),
        serde_json::Value::Array(value) => format!("[{} items]", value.len()),
        serde_json::Value::Object(value) => format!("{{{} keys}}", value.len()),
    }
}

fn json_node_rows(value: &serde_json::Value) -> (Vec<(String, String)>, bool) {
    let mut rows = Vec::new();
    match value {
        serde_json::Value::Object(object) => {
            for (key, value) in object.iter().take(14) {
                rows.push((key.clone(), json_display_value(value)));
            }
            (rows, object.len() > 14)
        }
        serde_json::Value::Array(array) => {
            for (index, value) in array.iter().take(14).enumerate() {
                rows.push((format!("[{index}]"), json_display_value(value)));
            }
            (rows, array.len() > 14)
        }
        _ => (rows, false),
    }
}

fn json_node_metrics(value: &serde_json::Value) -> (f32, f32) {
    let (rows, truncated) = json_node_rows(value);
    let height = 43.0 + rows.len() as f32 * 17.0 + if truncated { 17.0 } else { 0.0 };
    (250.0, height.max(58.0))
}

fn json_graph_nodes(value: &serde_json::Value) -> (Vec<JsonGraphNode>, Vec<(usize, usize)>) {
    fn add_node(
        value: &serde_json::Value,
        label: String,
        parent: Option<usize>,
        nodes: &mut Vec<JsonGraphNode>,
        edges: &mut Vec<(usize, usize)>,
    ) -> usize {
        let id = nodes.len();
        let (width, height) = json_node_metrics(value);
        nodes.push(JsonGraphNode {
            label,
            object: value.is_object(),
            value: value.clone(),
            children: Vec::new(),
            x: 0.0,
            y: 0.0,
            width,
            height,
        });
        if let Some(parent) = parent {
            nodes[parent].children.push(id);
            edges.push((parent, id));
        }
        match value {
            serde_json::Value::Object(object) => {
                for (key, child) in object {
                    if child.is_object() || child.is_array() {
                        add_node(child, key.clone(), Some(id), nodes, edges);
                    }
                }
            }
            serde_json::Value::Array(array) => {
                for (index, child) in array.iter().enumerate() {
                    if child.is_object() || child.is_array() {
                        add_node(child, format!("[{index}]"), Some(id), nodes, edges);
                    }
                }
            }
            _ => {}
        }
        id
    }

    if !value.is_object() && !value.is_array() {
        return (Vec::new(), Vec::new());
    }
    let mut nodes = Vec::new();
    let mut edges = Vec::new();
    add_node(value, "root".into(), None, &mut nodes, &mut edges);
    (nodes, edges)
}

fn measure_json_node(nodes: &[JsonGraphNode], id: usize, spans: &mut Vec<f32>) -> f32 {
    let node = &nodes[id];
    let child_span = if node.children.is_empty() {
        0.0
    } else {
        node.children
            .iter()
            .map(|child| measure_json_node(nodes, *child, spans))
            .sum::<f32>()
            + node.children.len().saturating_sub(1) as f32 * 18.0
    };
    let span = node.height.max(child_span);
    spans[id] = span;
    span
}

fn assign_json_node(nodes: &mut [JsonGraphNode], spans: &[f32], id: usize, depth: usize, top: f32) {
    let node_height = nodes[id].height;
    let children = nodes[id].children.clone();
    let child_span = if children.is_empty() {
        0.0
    } else {
        children.iter().map(|child| spans[*child]).sum::<f32>()
            + children.len().saturating_sub(1) as f32 * 18.0
    };
    let span = spans[id];
    let x = 28.0 + depth as f32 * 305.0;
    let y = top + (span - node_height) / 2.0;
    if let Some(node) = nodes.get_mut(id) {
        node.x = x;
        node.y = y;
    }
    let mut child_top = top + (span - child_span).max(0.0) / 2.0;
    for child in children {
        assign_json_node(nodes, spans, child, depth + 1, child_top);
        child_top += spans[child] + 18.0;
    }
}

fn layout_json_graph(nodes: &mut [JsonGraphNode]) {
    if nodes.is_empty() {
        return;
    }
    let mut spans = vec![0.0; nodes.len()];
    measure_json_node(nodes, 0, &mut spans);
    assign_json_node(nodes, &spans, 0, 0, 24.0);
}

fn json_graph_shape(
    nodes: &[JsonGraphNode],
    edges: &[(usize, usize)],
    zoom: f32,
    pan: [f32; 2],
) -> Shape {
    let mut shape = Shape::new();
    for (source, target) in edges {
        let Some(source) = nodes.get(*source) else {
            continue;
        };
        let Some(target) = nodes.get(*target) else {
            continue;
        };
        let start_x = (source.x + source.width) * zoom + pan[0];
        let start_y = (source.y + source.height / 2.0) * zoom + pan[1];
        let end_x = target.x * zoom + pan[0];
        let end_y = (target.y + target.height / 2.0) * zoom + pan[1];
        let mid_x = (start_x + end_x) / 2.0;
        shape = shape
            .line(
                [start_x, start_y],
                [mid_x, start_y],
                1.4,
                rune::LineCap::Round,
                MC.faint.alpha(0.45),
            )
            .line(
                [mid_x, start_y],
                [mid_x, end_y],
                1.4,
                rune::LineCap::Round,
                MC.faint.alpha(0.45),
            )
            .line(
                [mid_x, end_y],
                [end_x, end_y],
                1.4,
                rune::LineCap::Round,
                MC.faint.alpha(0.45),
            );
    }
    shape
}

fn json_graph_node_card(node: &JsonGraphNode, index: usize, zoom: f32, pan: [f32; 2]) -> El {
    let accent = if node.object {
        rgb(67, 127, 213)
    } else {
        rgb(45, 157, 110)
    };
    let kind = if node.object {
        "Object".into()
    } else {
        let length = node.value.as_array().map_or(0, std::vec::Vec::len);
        format!("Array [{length}]")
    };
    let (rows, truncated) = json_node_rows(&node.value);
    let copy_value = node.value.clone();
    let copy_label = node.label.clone();
    let node_x = node.x;
    let node_y = node.y;
    // upstream parity: the same gesture inspects (click without movement) and drags
    // (with movement, once the lock toggle enables interaction), discriminated by a
    // moved flag exactly like the notes graph node-hit rows — vue-flow suppresses the
    // node click once the pointer travels.
    let mut card = col()
        .key(format!("json-visualizer-node-{index}"))
        .role("button")
        .label(format!("Inspect JSON node {}", node.label))
        .focusable(true)
        .absolute(node.x * zoom + pan[0], node.y * zoom + pan[1])
        .w(node.width * zoom)
        .h(node.height * zoom)
        .px(9.0)
        .py(7.0)
        .gap(4.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.5, accent)
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
            match drag.phase {
                Phase::Down => {
                    let start = s
                        .json_node_positions
                        .get(&index)
                        .copied()
                        .unwrap_or([node_x, node_y]);
                    s.json_drag_node = Some((index, start, false));
                }
                Phase::Move => {
                    // upstream parity: any real travel suppresses the inspect click
                    // even while locked (vue-flow's drag threshold) — the lock only
                    // gates whether the position follows.
                    if let Some((drag_index, start, _)) = s.json_drag_node
                        && drag_index == index
                    {
                        s.json_drag_node = Some((index, start, true));
                        if s.json_visualizer_interactive {
                            let zoom = s.json_visualizer_zoom;
                            s.json_node_positions.insert(
                                index,
                                [start[0] + drag.dx / zoom, start[1] + drag.dy / zoom],
                            );
                            tx.instant();
                        }
                    }
                }
                Phase::Up => {
                    let moved = s
                        .json_drag_node
                        .is_some_and(|(drag_index, _, moved)| drag_index == index && moved);
                    s.json_drag_node = None;
                    if !moved {
                        match serde_json::to_string_pretty(&copy_value) {
                            Ok(json) => {
                                s.json_node_dialog_edit.replace_text(json);
                                s.json_node_dialog = Some(copy_label.clone());
                            }
                            Err(error) => {
                                s.status = format!("JSON node inspect failed: {error}")
                            }
                        }
                    }
                }
            }
        })
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(node.label.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .truncate()
                        .grow(1.0),
                )
                .child(
                    row()
                        .px(5.0)
                        .py(1.0)
                        .radius(3.0)
                        .fill(MC.hover)
                        .child(text(kind).font(type_::LABEL).color(MC.muted)),
                ),
        )
        .child(row().w_full().h(1.0).fill(MC.border));
    for (key, value) in rows {
        card = card.child(
            row()
                .w_full()
                .h(16.0)
                .center_y()
                .gap(5.0)
                .child(
                    text(format!("{key}:"))
                        .font(type_::LABEL)
                        .color(accent)
                        .truncate(),
                )
                .child(
                    text(value)
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .truncate()
                        .grow(1.0),
                ),
        );
    }
    if truncated {
        card = card.child(text("…").font(type_::LABEL).color(MC.faint));
    }
    card
}

fn json_visualizer_view(s: &State) -> El {
    const WIDTH: f32 = 760.0;
    const HEIGHT: f32 = 610.0;

    let parsed = serde_json::from_str::<serde_json::Value>(&s.editor.text);
    let mut content = col()
        .key("json-visualizer-content")
        .w_full()
        .grow(1.0)
        .min_h(0.0);
    match parsed {
        Ok(value) => {
            let (mut nodes, edges) = json_graph_nodes(&value);
            layout_json_graph(&mut nodes);
            for (index, node) in nodes.iter_mut().enumerate() {
                if let Some(position) = s.json_node_positions.get(&index) {
                    node.x = position[0];
                    node.y = position[1];
                }
            }
            if nodes.is_empty() {
                content = content.center().child(
                    text("Primitive JSON values do not create graph nodes")
                        .font(type_::BODY)
                        .color(MC.muted),
                );
            } else {
                let shape = json_graph_shape(
                    &nodes,
                    &edges,
                    s.json_visualizer_zoom,
                    s.json_visualizer_pan,
                );
                let mut surface = col()
                    .key("json-visualizer-surface")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .fill(rgb(31, 32, 34))
                    .clip_rounded(0.0)
                    .child(
                        canvas(shape)
                            .key("json-visualizer-canvas")
                            .label("JSON object graph")
                            .absolute(0.0, 0.0)
                            .w(WIDTH)
                            .h(HEIGHT)
                            .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                                match drag.phase {
                                    Phase::Down => {
                                        s.json_visualizer_pan_start = s.json_visualizer_pan
                                    }
                                    Phase::Move => {
                                        s.json_visualizer_pan = [
                                            s.json_visualizer_pan_start[0] + drag.dx,
                                            s.json_visualizer_pan_start[1] + drag.dy,
                                        ];
                                        tx.instant();
                                    }
                                    Phase::Up => {
                                        if drag.cancelled() {
                                            s.json_visualizer_pan = s.json_visualizer_pan_start;
                                        } else {
                                            s.json_visualizer_pan = [
                                                s.json_visualizer_pan_start[0] + drag.dx,
                                                s.json_visualizer_pan_start[1] + drag.dy,
                                            ];
                                        }
                                    }
                                }
                            })
                            .on_wheel(|s: &mut State, event, tx: &mut Tx| {
                                let factor = if event.dy < 0.0 { 1.12 } else { 1.0 / 1.12 };
                                s.json_visualizer_zoom =
                                    (s.json_visualizer_zoom * factor).clamp(0.35, 3.0);
                                tx.instant();
                                true
                            }),
                    );
                for (index, node) in nodes.iter().enumerate() {
                    surface = surface.child(json_graph_node_card(
                        node,
                        index,
                        s.json_visualizer_zoom,
                        s.json_visualizer_pan,
                    ));
                }
                let lock_icon = if s.json_visualizer_interactive {
                    &icons::LOCK_OPEN
                } else {
                    &icons::LOCK
                };
                let help_text = if s.json_visualizer_interactive {
                    "Drag nodes to rearrange · drag background to pan · wheel to zoom"
                } else {
                    "Drag to pan · wheel to zoom · click a node to inspect its JSON"
                };
                content = content.child(surface).child(
                    row()
                        .key("json-visualizer-help")
                        .absolute(8.0, 8.0)
                        .px(7.0)
                        .py(4.0)
                        .radius(4.0)
                        .fill(MC.editor.alpha(0.9))
                        .center_y()
                        .gap(6.0)
                        .child(small_icon_button(
                            "json-visualizer-lock".into(),
                            lock_icon,
                            if s.json_visualizer_interactive {
                                "Lock node positions"
                            } else {
                                "Unlock to drag nodes"
                            },
                            |s: &mut State, _: &mut Tx| {
                                s.json_visualizer_interactive = !s.json_visualizer_interactive;
                            },
                        ))
                        .child(
                            text(help_text)
                                .font(type_::LABEL)
                                .color(MC.muted),
                        ),
                );
            }
        }
        Err(error) => {
            content = content.center().child(
                text(format!("Invalid JSON: {error}"))
                    .font(type_::BODY)
                    .color(rgb(190, 90, 90)),
            );
        }
    }
    content
}

pub(crate) fn detail(s: &State) -> El {
    let Some(snippet) = s.selected().cloned() else {
        return col()
            .key("empty-detail")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("No snippet selected")
                    .font(type_::TITLE)
                    .color(MC.text),
            )
            .child(
                text("Create a snippet or choose one from the list.")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };

    let language = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first())
        .map_or("text", |fragment| fragment.language.as_str());
    let spans = syntax_spans(&s.editor.text, language);
    let mut search_highlights = if s.content_search_open {
        s.content_search_matches
            .iter()
            .enumerate()
            .map(|(index, (start, end))| {
                let highlight =
                    TextHighlight::new(*start..*end, rgb(255, 236, 61)).color(rgb(0, 0, 0));
                if Some(index) == s.content_search_index {
                    highlight.ring(MC.text_strong, 1.0)
                } else {
                    highlight
                }
            })
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let (selection_start, selection_end) = s.editor.range();
    if s.preferences.preferences().editor_highlight_line {
        let caret_line = s.editor.line_of_byte(selection_end);
        let line_range = s.editor.line_range(caret_line);
        search_highlights.insert(0, TextHighlight::new(line_range, MC.hover.alpha(0.55)));
    }
    if s.preferences.preferences().editor_match_brackets
        && selection_start == selection_end
        && let Some((open, close)) = bracket_pair_at(&s.editor.text, selection_end)
    {
        for position in [open, close] {
            search_highlights.push(
                TextHighlight::new(position..position + 1, MC.accent.alpha(0.35))
                    .ring(MC.accent, 1.0),
            );
        }
    }
    let editor = text_input(
        &s.editor,
        code_editor_text_style(s.preferences.preferences()),
    )
    .multi_caret_click(rune::MultiCaretClick::Primary)
    .key("snippet-editor")
    .label("Snippet editor")
    .placeholder("", MC.faint)
    .color(MC.text)
    .caret(MC.text_strong, MC.accent.alpha(0.25))
    .w_full()
    .grow(1.0)
    .min_h(0.0)
    .px(12.0)
    .py(8.0)
    .fill(MC.editor)
    .return_inserts_newline(true)
    .spans(spans)
    .text_highlights(search_highlights)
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
    .on_edit(|s: &mut State| &mut s.editor)
    .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
        // CodeMirror-parity multi-caret chords: Ctrl/Cmd+D grows the selection onto the next
        // occurrence, Ctrl+Alt+Up/Down add carets line-wise, Escape collapses extra carets
        if ev.edit_command() == Some('d') {
            return s.editor.add_next_occurrence();
        }
        if ev.mods.ctrl && ev.mods.alt && matches!(ev.key, Key::Down | Key::Up) {
            let added = if ev.key == Key::Down {
                s.editor.add_caret_below(None)
            } else {
                s.editor.add_caret_above(None)
            };
            return added;
        }
        if ev.key == Key::Escape && s.editor.has_extra_carets() {
            return s.editor.clear_extra_carets();
        }
        let Key::Text(typed) = &ev.key else {
            return false;
        };
        if typed.len() != 1 {
            return false;
        }
        let (selection_start, selection_end) = s.editor.range();
        let pairs = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"'), ('\'', '\'')];
        let typed_char = typed.chars().next().unwrap_or('\0');
        if let Some((_, close)) = pairs.iter().find(|(open, _)| *open == typed_char) {
            if selection_start == selection_end {
                let caret = selection_end;
                s.editor.insert(&format!("{typed_char}{close}"));
                s.editor.set_caret(caret + 1);
            } else {
                let selected = s
                    .editor
                    .text
                    .get(selection_start..selection_end)
                    .unwrap_or_default()
                    .to_string();
                s.editor.insert(&format!("{typed_char}{selected}{close}"));
                s.editor.set_caret(selection_end + 2);
            }
            return true;
        }
        let closers = [')', ']', '}', '"', '\''];
        if closers.contains(&typed_char) {
            let caret = selection_end;
            let next = s.editor.text.as_bytes().get(caret).copied().unwrap_or(0) as char;
            if next == typed_char {
                s.editor.set_caret(caret + 1);
                return true;
            }
        }
        false
    })
    .on_input_change(|s: &mut State, tx: &mut Tx| {
        s.dirty = true;
        s.save_retry_attempts = 0;
        let deadline = tx.clock() + 0.5;
        s.dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
        s.status = "Unsaved changes".into();
        if s.content_search_open {
            s.refresh_content_search(false);
        }
    })
    .on_drop_files(|s: &mut State, files, tx: &mut Tx| {
        s.drop_snippet_image_files(files, tx);
    })
    .mono_tab_columns(
        NonZeroU8::new(s.preferences.preferences().editor_tab_size.clamp(1, 16) as u8)
            .unwrap_or(NonZeroU8::MIN),
    );
    let editor = if s.preferences.preferences().editor_wrap {
        editor.wrap()
    } else {
        editor
    };

    let mut detail = col()
        .key("detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(editor_header(s, &snippet));
    if s.content_search_open {
        detail = detail.child(content_search_panel(s));
    }
    if s.code_image_open {
        detail.child(code_image_view(s, &snippet))
    } else if s.json_visualizer_open && language == "json" {
        detail.child(json_visualizer_view(s))
    } else if s.code_preview_open && code_preview_available(s, &snippet) {
        detail
            .child(
                col()
                    .key("editor-split")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .child(editor),
            )
            .child(code_preview_view(s))
    } else {
        detail.child(editor)
    }
    .child(editor_footer(s, &snippet))
}
