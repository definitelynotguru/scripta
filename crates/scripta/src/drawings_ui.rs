//! Drawings space UI: rough-stroke rendering, shape generation, color/tool palettes, canvas interactions, the drawings space layout. Extracted from main.rs.

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::sidebar::*;

fn stroke_seed(stroke: &scripta_core::DrawingStroke, pass: u32) -> u64 {
    let mut hash = 0xcbf29ce484222325u64 ^ pass as u64;
    for point in &stroke.points {
        for component in point {
            hash = (hash ^ component.to_bits() as u64).wrapping_mul(0x100000001b3);
        }
    }
    hash
}

/// Subdivide a polyline and perturb intermediate points perpendicular to their segment,
/// approximating rough.js's hand-drawn stroke deviation. Endpoints stay pinned so connected
/// shapes keep their exact extents.
fn roughen_points(points: &[[f32; 2]], seed: u64) -> Vec<[f32; 2]> {
    if points.len() < 2 {
        return points.to_vec();
    }
    let mut state = seed;
    let mut next = move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 33) as f32 / u32::MAX as f32) - 0.5
    };
    let mut out = Vec::new();
    for segment in points.windows(2) {
        let [ax, ay] = segment[0];
        let [bx, by] = segment[1];
        let dx = bx - ax;
        let dy = by - ay;
        let length = (dx * dx + dy * dy).sqrt().max(1.0);
        let nx = -dy / length;
        let ny = dx / length;
        let steps = ((length / 24.0).ceil() as usize).max(1);
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            // bow the middle of the segment, tapering to zero at both endpoints
            let envelope = (t * std::f32::consts::PI).sin();
            let jitter = next() * 5.0 * envelope;
            out.push([ax + dx * t + nx * jitter, ay + dy * t + ny * jitter]);
        }
    }
    out.push(*points.last().unwrap_or(&[0.0, 0.0]));
    out
}

fn drawing_shape(
    strokes: &[scripta_core::DrawingStroke],
    current: &[[f32; 2]],
    current_kind: scripta_core::DrawingElementKind,
    selected_stroke: Option<usize>,
    zoom: f32,
    pan: [f32; 2],
) -> Shape {
    let zoom = zoom.max(0.01);
    let project = |points: &[[f32; 2]]| -> Vec<[f32; 2]> {
        points
            .iter()
            .map(|point| [point[0] * zoom + pan[0], point[1] * zoom + pan[1]])
            .collect()
    };
    fn stroke_shape(shape: Shape, points: &[[f32; 2]], color: Color, arrow: bool) -> Shape {
        let mut shape = shape.stroke(points.to_vec(), 2.0, color);
        if arrow && points.len() >= 2 {
            let end = points[points.len() - 1];
            let previous = points[points.len() - 2];
            let angle = (end[1] - previous[1]).atan2(end[0] - previous[0]);
            for side in [-0.55_f32, 0.55] {
                let head_angle = angle + std::f32::consts::PI + side;
                let point = [
                    end[0] + head_angle.cos() * 9.0,
                    end[1] + head_angle.sin() * 9.0,
                ];
                shape = shape.line(end, point, 2.0, rune::LineCap::Round, color);
            }
        }
        shape
    }

    let mut shape = Shape::new();
    for stroke in strokes {
        if stroke.kind == scripta_core::DrawingElementKind::Text {
            continue;
        }
        let color = hex_color(&stroke.color).unwrap_or(rgb(236, 236, 241));
        // excalidraw rotates elements about their unrotated bounding-box center
        let rotated = scripta_core::rotated_points(&stroke.points, stroke.angle);
        let projected = project(&rotated);
        // excalidraw's rough.js hand-drawn rendering: each stroke is redrawn with a small
        // seeded perpendicular jitter in two passes, which reads as a sketchy pencil line
        let geometric = matches!(
            stroke.kind,
            scripta_core::DrawingElementKind::Rectangle
                | scripta_core::DrawingElementKind::Ellipse
                | scripta_core::DrawingElementKind::Diamond
                | scripta_core::DrawingElementKind::Line
                | scripta_core::DrawingElementKind::Arrow
        );
        if geometric {
            // excalidraw fills closed shapes with their backgroundColor (transparent by default)
            let closed = matches!(
                stroke.kind,
                scripta_core::DrawingElementKind::Rectangle
                    | scripta_core::DrawingElementKind::Ellipse
                    | scripta_core::DrawingElementKind::Diamond
            );
            if closed && stroke.fill != "transparent" {
                let fill_color = hex_color(&stroke.fill).unwrap_or(color.alpha(0.2));
                // spacing scales with zoom so the density is constant in canvas space,
                // matching how excalidraw's hachure grows as you zoom in
                for segment in scripta_core::hachure_segments(&projected, 8.0 * zoom) {
                    let sketched = roughen_points(&segment, stroke_seed(stroke, 3));
                    shape = shape.stroke(sketched, 1.0, fill_color);
                }
            }
            for pass in 0..2u32 {
                let jittered = roughen_points(&projected, stroke_seed(stroke, pass));
                // the second pass shifts slightly so the two strokes read as a hand-redrawn
                // double line rather than one thick stroke
                let offset = if pass == 1 { 0.8 } else { 0.0 };
                let jittered: Vec<[f32; 2]> = jittered
                    .iter()
                    .map(|point| [point[0] + offset, point[1] + offset * 0.6])
                    .collect();
                shape = stroke_shape(
                    shape,
                    &jittered,
                    color,
                    stroke.kind == scripta_core::DrawingElementKind::Arrow && pass == 0,
                );
            }
        } else {
            shape = stroke_shape(
                shape,
                &projected,
                color,
                stroke.kind == scripta_core::DrawingElementKind::Arrow,
            );
        }
    }
    if let Some(index) = selected_stroke
        && let Some(stroke) = strokes.get(index)
        && !stroke.points.is_empty()
    {
        // excalidraw's selection frame rotates with the element: the bbox corners are
        // computed in the unrotated frame, rotated about the center, then projected
        let pad = 5.0 / zoom;
        let min_x = stroke
            .points
            .iter()
            .map(|point| point[0])
            .fold(f32::INFINITY, f32::min)
            - pad;
        let min_y = stroke
            .points
            .iter()
            .map(|point| point[1])
            .fold(f32::INFINITY, f32::min)
            - pad;
        let max_x = stroke
            .points
            .iter()
            .map(|point| point[0])
            .fold(f32::NEG_INFINITY, f32::max)
            + pad;
        let max_y = stroke
            .points
            .iter()
            .map(|point| point[1])
            .fold(f32::NEG_INFINITY, f32::max)
            + pad;
        let center = scripta_core::points_center(&stroke.points);
        let corner = |x: f32, y: f32| {
            let rotated = scripta_core::rotate_point([x, y], center, stroke.angle);
            [rotated[0] * zoom + pan[0], rotated[1] * zoom + pan[1]]
        };
        let accent = rgb(105, 145, 214);
        for (start, end) in [
            (corner(min_x, min_y), corner(max_x, min_y)),
            (corner(max_x, min_y), corner(max_x, max_y)),
            (corner(max_x, max_y), corner(min_x, max_y)),
            (corner(min_x, max_y), corner(min_x, min_y)),
        ] {
            shape = shape.line(start, end, 1.2, rune::LineCap::Butt, accent);
        }
    }
    if current.len() >= 2 {
        shape = stroke_shape(
            shape,
            &project(current),
            rgb(236, 236, 241),
            current_kind == scripta_core::DrawingElementKind::Arrow,
        );
    }
    shape
}

fn drawing_color_swatch(key: String, color: &'static str, active: bool, fill_mode: bool) -> El {
    let chip_fill = if color == "transparent" {
        Color::TRANSPARENT
    } else {
        hex_color(color).unwrap_or(MC.text)
    };
    row()
        .key(key)
        .role("button")
        .label(format!(
            "Use {} {}",
            color,
            if fill_mode { "fill" } else { "stroke" }
        ))
        .help(format!(
            "{} color {}",
            if fill_mode { "Fill" } else { "Stroke" },
            color
        ))
        .focusable(true)
        .w(22.0)
        .h(28.0)
        .center()
        .radius(4.0)
        .hover(MC.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if fill_mode {
                s.drawing.fill_color = color.into();
            } else {
                s.drawing.stroke_color = color.into();
            }
            // with a selected stroke the swatch recolors it, as excalidraw's panel does
            if s.drawing.selecting
                && let Some(index) = s.drawing.selected_stroke
                && index < s.drawing.strokes.len()
            {
                s.drawing_snapshot();
                if let Some(stroke) = s.drawing.strokes.get_mut(index) {
                    if fill_mode {
                        stroke.fill = color.into();
                    } else {
                        stroke.color = color.into();
                    }
                }
                s.mark_drawing_dirty(tx);
            }
        })
        .child(
            col()
                .size(13.0, 13.0)
                .fill(chip_fill)
                .radius(if fill_mode { 2.0 } else { 7.0 })
                .border(
                    1.0,
                    if color == "transparent" {
                        MC.muted
                    } else if active {
                        MC.accent
                    } else {
                        MC.border
                    },
                ),
        )
        .into()
}

fn drawing_tool_button(
    tool: scripta_core::DrawingElementKind,
    active: bool,
    key: &'static str,
    label: &'static str,
    tool_icon: &'static Icon,
    shortcut: &'static str,
) -> El {
    // excalidraw's toolbar buttons carry their number shortcut in the corner
    row()
        .key(format!("drawing-tool-{key}"))
        .role("button")
        .label(format!("Use {label} drawing tool"))
        .help(format!("{label} ({shortcut})"))
        .focusable(true)
        .h(28.0)
        .w(30.0)
        .center()
        .radius(4.0)
        .fill(if active {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if tool != scripta_core::DrawingElementKind::Text {
                s.drawing_commit_text(tx);
            }
            s.drawing.tool = tool;
            s.drawing.eraser = false;
            s.drawing.selecting = false;
        })
        .child(icon(tool_icon, 14.0).color(MC.text))
        .child(
            text(shortcut)
                .font(rune::tok::TextStyle::new(9.0, 500.0))
                .color(MC.muted)
                .absolute(21.0, 15.0),
        )
        .into()
}

/// Drawing keyboard shortcuts, upstream-exact: 1 selection, 2 rectangle, 3 diamond, 4 ellipse,
/// 5 arrow, 6 line, 7 freedraw, 8 text, 0 eraser, Cmd/Ctrl+Z undo/redo. Attached both to the
/// canvas and to the drawings-space root so the keys work regardless of which child holds
/// focus (text inputs consume printable keys first, so typing is unaffected).
fn drawing_space_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Key::Text(value) = &ev.key else {
        return false;
    };
    if ev.mods.cmd && value.as_str() == "z" {
        if ev.mods.shift {
            s.drawing_redo(tx);
        } else {
            s.drawing_undo(tx);
        }
        return true;
    }
    if value.as_str() == "0" {
        s.drawing.eraser = !s.drawing.eraser;
        s.drawing.selecting = false;
        return true;
    }
    if value.as_str() == "1" {
        s.drawing_commit_text(tx);
        s.drawing.selecting = true;
        s.drawing.eraser = false;
        return true;
    }
    let tool = match value.as_str() {
        "2" => scripta_core::DrawingElementKind::Rectangle,
        "3" => scripta_core::DrawingElementKind::Diamond,
        "4" => scripta_core::DrawingElementKind::Ellipse,
        "5" => scripta_core::DrawingElementKind::Arrow,
        "6" => scripta_core::DrawingElementKind::Line,
        "7" => scripta_core::DrawingElementKind::Freedraw,
        "8" => scripta_core::DrawingElementKind::Text,
        _ => return false,
    };
    if tool != scripta_core::DrawingElementKind::Text {
        s.drawing_commit_text(tx);
    }
    s.drawing.tool = tool;
    s.drawing.eraser = false;
    s.drawing.selecting = false;
    true
}

pub(crate) fn hex_color(value: &str) -> Option<Color> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 {
        return None;
    }
    let channel_value = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
    Some(rgb(channel_value(0)?, channel_value(2)?, channel_value(4)?))
}

/// massCode's client-side content ordering: the per-space `{sort, order}`
/// pair applied over createdAt/updatedAt/name.
pub(crate) fn sort_pair_cmp<T>(
    sort: ContentSortField,
    order: ContentSortOrder,
    left: &T,
    right: &T,
    name: impl Fn(&T) -> &str,
    created: impl Fn(&T) -> u64,
    updated: impl Fn(&T) -> u64,
) -> std::cmp::Ordering {
    let ordering = match sort {
        ContentSortField::Name => name(left).to_lowercase().cmp(&name(right).to_lowercase()),
        ContentSortField::CreatedAt => created(left).cmp(&created(right)),
        ContentSortField::UpdatedAt => updated(left).cmp(&updated(right)),
    };
    match order {
        ContentSortOrder::Asc => ordering,
        ContentSortOrder::Desc => ordering.reverse(),
    }
}

pub(crate) fn drawings_space(s: &State) -> El {
    let mut drawing_rows = col().key("drawing-rows").w_full().gap(1.0);
    let mut sorted_drawings = s.drawing.items.clone();
    sorted_drawings.sort_by(|left, right| {
        sort_pair_cmp(
            s.drawing.sort,
            s.drawing.order,
            left,
            right,
            |drawing| drawing.name.as_str(),
            |drawing| drawing.created_at,
            |drawing| drawing.updated_at,
        )
    });
    let drawing_needle = s.drawing.query.text.trim().to_lowercase();
    let mut any_visible = false;
    for drawing in &sorted_drawings {
        if !drawing_needle.is_empty() && !drawing.name.to_lowercase().contains(&drawing_needle) {
            continue;
        }
        any_visible = true;
        let id = drawing.id.clone();
        let menu_id = drawing.id.clone();
        let active = s.drawing.selected.as_deref() == Some(drawing.id.as_str());
        drawing_rows = drawing_rows.child(
            row()
                .key(format!("drawing-{id}"))
                .role("button")
                .label(format!("Open drawing {}", drawing.name))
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
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.drawing_commit_text(tx);
                    s.select_drawing(id.clone());
                })
                .on_secondary_press(move |_: &mut State, press, tx: &mut Tx| {
                    let id = menu_id.clone();
                    tx.popup_menu(
                        PopupMenu::new()
                            .item(PopupItem::new("rename", "Rename Drawing"))
                            .item(PopupItem::new("duplicate", "Duplicate Drawing"))
                            .item(PopupItem::new("copy-link", "Copy Link for Note"))
                            .item(PopupItem::new("export-image", "Export Image"))
                            .item(PopupItem::new("delete", "Delete Drawing")),
                        press,
                        move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                            Some("rename") => s.start_rename_drawing(id.clone(), tx),
                            Some("duplicate") => s.duplicate_drawing(id.clone()),
                            Some("copy-link") => {
                                // upstream copyLinkForNote: markdown image embed
                                // through the masscode://drawing deep-link form
                                let name = s
                                    .drawing.items
                                    .iter()
                                    .find(|drawing| drawing.id == id)
                                    .map(|drawing| drawing.name.clone())
                                    .unwrap_or_default();
                                let mut encoded = String::new();
                                for ch in name.chars() {
                                    if ch.is_alphanumeric() || "-_.~".contains(ch) {
                                        encoded.push(ch);
                                    } else {
                                        let mut buf = [0u8; 4];
                                        for byte in ch.encode_utf8(&mut buf).bytes() {
                                            encoded.push_str(&format!("%{byte:02X}"));
                                        }
                                    }
                                }
                                tx.copy(format!("![{name}](masscode://drawing/{encoded})"));
                                let toast_message: String = "Copied to clipboard".into();
                                s.toast(ToastKind::Success, toast_message);
                            }
                            Some("export-image") => {
                                s.select_drawing(id.clone());
                                s.export_drawing_image(tx);
                            }
                            Some("delete") => s.delete_drawing(id.clone()),
                            _ => {}
                        },
                    );
                })
                .child(icon(&icons::PEN_TOOL, 13.0).color(if active {
                    MC.accent
                } else {
                    MC.faint
                }))
                .child(
                    text(drawing.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    if !any_visible {
        drawing_rows = drawing_rows.child(
            text("No Drawings")
                .font(type_::LABEL)
                .color(MC.faint)
                .px(8.0)
                .h(22.0),
        );
    }

    let active_name = s
        .drawing.selected
        .as_deref()
        .and_then(|id| s.drawing.items.iter().find(|drawing| drawing.id == id))
        .map(|drawing| drawing.name.clone());
    let drawing_title: El =
        if s.editing_drawing.is_some() && s.editing_drawing == s.drawing.selected {
            text_input(&s.drawing.name_edit, type_::TITLE)
                .key("drawing-rename-input")
                .label("Rename drawing")
                .single_line()
                .color(MC.text_strong)
                .grow(1.0)
                .h(27.0)
                .px(6.0)
                .fill(MC.list)
                .radius(4.0)
                .on_edit(|s: &mut State| &mut s.drawing.name_edit)
                .on_submit(|s: &mut State, _: &mut Tx| s.submit_rename_drawing())
                .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                    if ev.key == Key::Escape {
                        s.editing_drawing = None;
                        true
                    } else {
                        false
                    }
                })
        } else {
            text(active_name.clone().unwrap_or_else(|| "Drawings".into()))
                .font(type_::TITLE)
                .color(MC.text_strong)
                .grow(1.0)
                .truncate()
        };
    let canvas_or_empty: El = if active_name.is_some() {
        canvas(drawing_shape(
            &s.drawing.strokes,
            &s.drawing.current,
            s.drawing.tool,
            s.drawing.selected_stroke.filter(|_| s.drawing.selecting),
            s.drawing.zoom,
            s.drawing.pan,
        ))
        .key("drawing-canvas")
        .label("Drawing canvas")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(rgb(33, 33, 33))
        .focusable(true)
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| drawing_space_key(s, ev, tx))
        .on_drag(|s: &mut State, drag: &mut Drag, tx: &mut Tx| s.drawing_drag(drag, tx))
        .on_wheel(|s: &mut State, event, tx: &mut Tx| {
            let factor = if event.dy < 0.0 { 1.12 } else { 1.0 / 1.12 };
            let old_zoom = s.drawing.zoom;
            let new_zoom = (old_zoom * factor).clamp(0.25, 4.0);
            if (new_zoom - old_zoom).abs() > 0.001 {
                // keep the canvas point under the pointer stationary
                let canvas_x = (event.x - s.drawing.pan[0]) / old_zoom.max(0.01);
                let canvas_y = (event.y - s.drawing.pan[1]) / old_zoom.max(0.01);
                s.drawing.zoom = new_zoom;
                s.drawing.pan[0] = event.x - canvas_x * new_zoom;
                s.drawing.pan[1] = event.y - canvas_y * new_zoom;
                tx.instant();
            }
            true
        })
        .into()
    } else {
        col()
            .key("drawing-empty")
            .w_full()
            .grow(1.0)
            .center()
            .gap(8.0)
            .fill(MC.editor)
            .child(text("No drawing selected").font(type_::BODY).color(MC.muted))
            .into()
    };

    row()
        .key("drawings-space")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| drawing_space_key(s, ev, tx))
        .child(
            col()
                .key("drawings-sidebar")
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
                        .key("drawings-sidebar-title")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("Drawings")
                                .font(type_::BODY)
                                .color(MC.text_strong)
                                .grow(1.0),
                        ),
                )
                .child(
                    row()
                        .key("drawings-list-heading")
                        .h(22.0)
                        .px(8.0)
                        .center_y()
                        .child(
                            text("DRAWING LIST")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .grow(1.0),
                        )
                        .child(small_icon_button(
                            "new-drawing".into(),
                            &icons::PLUS,
                            "New drawing",
                            |s: &mut State, _: &mut Tx| s.new_drawing(),
                        )),
                )
                .child(
                    row()
                        .key("drawings-search-row")
                        .h(32.0)
                        .px(7.0)
                        .center_y()
                        .gap(5.0)
                        .child(icon(&icons::SEARCH, 13.0).color(MC.faint))
                        .child(
                            text_input(&s.drawing.query, type_::BODY)
                                .key("drawing-search")
                                .label("Search drawings")
                                .placeholder("Search drawings...", MC.faint)
                                .single_line()
                                .color(MC.text_strong)
                                .grow(1.0)
                                .h(26.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(|s: &mut State| &mut s.drawing.query),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(drawing_rows),
                ),
        )
        .child(resize_handle("sidebar-resize", true))
        .child({
            // upstream: with no drawing selected the canvas chrome (titlebar,
            // toolbar, zoom control) is hidden entirely — only the centered
            // empty state shows
            let mut drawing_main =             col()
                .key("drawing-main")
                .w(0.0)
                .grow(1.0)
                .h_full()
                .fill(MC.editor);
            if active_name.is_some() {
                drawing_main = drawing_main
                .child(
                    row()
                        .key("drawing-titlebar")
                        .h(40.0)
                        .px(12.0)
                        .center_y()
                        .gap(8.0)
                        .child(drawing_title)
                        .child(
                            row()
                                .key("drawing-export-svg")
                                .role("button")
                                .label("Save drawing as SVG")
                                .help("Save drawing as SVG")
                                .focusable(true)
                                .h(24.0)
                                .px(7.0)
                                .center_y()
                                .gap(4.0)
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.border)
                                .on_press(move |s: &mut State, _tx: &mut Tx| {
                                    if s.drawing.selected.is_none() {
                                        return;
                                    }
                                    s.drawing.export_png = false;
                                    s.drawing.export_open = true;
                                })
                                .child(text("SVG").font(type_::LABEL).color(MC.text))
                                .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
                        )
                        .child(
                            row()
                                .key("drawing-export-png")
                                .role("button")
                                .label("Save drawing as PNG")
                                .help("Save drawing as PNG")
                                .focusable(true)
                                .h(24.0)
                                .px(7.0)
                                .center_y()
                                .gap(4.0)
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.border)
                                .on_press(move |s: &mut State, _tx: &mut Tx| {
                                    if s.drawing.selected.is_none() {
                                        return;
                                    }
                                    s.drawing.export_png = true;
                                    s.drawing.export_open = true;
                                })
                                .child(text("PNG").font(type_::LABEL).color(MC.text))
                                .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
                        )
                        .child(
                            text(if s.drawing.dirty {
                                "Saving…"
                            } else {
                                "Saved"
                            })
                            .font(type_::LABEL)
                            .color(if s.drawing.dirty {
                                MC.accent
                            } else {
                                MC.success
                            }),
                        ),
                )
                .child(
                    row()
                        .key("drawing-toolbar-strip")
                        .w_full()
                        .h(36.0)
                        .center()
                        .child(
                            row()
                                .key("drawing-toolbar-pill")
                                .px(6.0)
                                .h(32.0)
                                .center_y()
                                .gap(2.0)
                                .radius(8.0)
                                .fill(MC.list)
                                .border(1.0, MC.border)
                                .child(
                                    row()
                                        .key("drawing-tool-selection")
                                        .role("button")
                                        .label("Selection tool")
                                        .help("Selection (1)")
                                        .focusable(true)
                                        .w(30.0)
                                        .h(28.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(if s.drawing.selecting {
                                            MC.selected
                                        } else {
                                            Color::TRANSPARENT
                                        })
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.drawing_commit_text(tx);
                                            s.drawing.selecting = true;
                                            s.drawing.eraser = false;
                                        })
                                        .child(icon(&icons::MOUSE_POINTER, 14.0).color(
                                            if s.drawing.selecting {
                                                MC.accent
                                            } else {
                                                MC.text
                                            },
                                        ))
                                        .child(
                                            text("1")
                                                .font(rune::tok::TextStyle::new(9.0, 500.0))
                                                .color(MC.muted)
                                                .absolute(21.0, 15.0),
                                        ),
                                )
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Rectangle,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Rectangle
                                        && !s.drawing.selecting,
                                    "rectangle",
                                    "Rectangle",
                                    &icons::RECTANGLE,
                                    "2",
                                ))
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Diamond,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Diamond
                                        && !s.drawing.selecting,
                                    "diamond",
                                    "Diamond",
                                    &icons::DIAMOND,
                                    "3",
                                ))
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Ellipse,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Ellipse
                                        && !s.drawing.selecting,
                                    "ellipse",
                                    "Ellipse",
                                    &icons::CIRCLE,
                                    "4",
                                ))
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Arrow,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Arrow
                                        && !s.drawing.selecting,
                                    "arrow",
                                    "Arrow",
                                    &icons::ARROW_RIGHT,
                                    "5",
                                ))
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Line,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Line
                                        && !s.drawing.selecting,
                                    "line",
                                    "Line",
                                    &icons::MINUS,
                                    "6",
                                ))
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Freedraw,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Freedraw
                                        && !s.drawing.selecting,
                                    "freedraw",
                                    "Draw",
                                    &icons::PEN_TOOL,
                                    "7",
                                ))
                                .child(drawing_tool_button(
                                    scripta_core::DrawingElementKind::Text,
                                    s.drawing.tool == scripta_core::DrawingElementKind::Text
                                        && !s.drawing.selecting,
                                    "text",
                                    "Text",
                                    &icons::TEXT,
                                    "8",
                                ))
                                .child(
                                    row()
                                        .key("drawing-tool-eraser")
                                        .role("button")
                                        .label("Eraser tool")
                                        .help("Eraser (0)")
                                        .focusable(true)
                                        .h(28.0)
                                        .w(30.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(if s.drawing.eraser {
                                            MC.selected
                                        } else {
                                            Color::TRANSPARENT
                                        })
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.drawing_commit_text(tx);
                                            s.drawing.eraser = !s.drawing.eraser;
                                            s.drawing.selecting = false;
                                        })
                                        .child(icon(&icons::ERASER, 14.0).color(MC.text))
                                        .child(
                                            text("0")
                                                .font(rune::tok::TextStyle::new(9.0, 500.0))
                                                .color(MC.muted)
                                                .absolute(21.0, 15.0),
                                        ),
                                ),
                        )
                        .child({
                            // excalidraw's stroke/background swatch rows, compacted beside the tools
                            let mut swatches = row()
                                .key("drawing-color-swatches")
                                .px(5.0)
                                .h(32.0)
                                .center_y()
                                .gap(1.0)
                                .ml(6.0)
                                .radius(8.0)
                                .fill(MC.list)
                                .border(1.0, MC.border);
                            for color in ["#ececf1", "#e03131", "#2f9e44", "#1971c2", "#f08c00"] {
                                let active = s.drawing.stroke_color == color;
                                swatches = swatches.child(drawing_color_swatch(
                                    format!("drawing-stroke-{}", color.trim_start_matches('#')),
                                    color,
                                    active,
                                    false,
                                ));
                            }
                            swatches = swatches.child(
                                col()
                                    .key("drawing-swatch-divider")
                                    .w(1.0)
                                    .h(18.0)
                                    .fill(MC.border)
                                    .mx(3.0),
                            );
                            for color in ["transparent", "#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99"]
                            {
                                let active = s.drawing.fill_color == color;
                                swatches = swatches.child(drawing_color_swatch(
                                    format!("drawing-fill-{}", color.trim_start_matches('#')),
                                    color,
                                    active,
                                    true,
                                ));
                            }
                            swatches
                        }),
                );
            }
            drawing_main = drawing_main
                .child({
                    let mut canvas_area = col()
                        .key("drawing-canvas-area")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .child(canvas_or_empty);
                    if active_name.is_some() {
                        for (image_index, drawing_image) in s.drawing.images.iter().enumerate() {
                            if drawing_image.width <= 0.0 || drawing_image.height <= 0.0 {
                                continue;
                            }
                            let display_width = (drawing_image.width * s.drawing.zoom).max(1.0);
                            let display_height = (drawing_image.height * s.drawing.zoom).max(1.0);
                            let Some(pixels) =
                                drawing_image_pixels(&s.image_cache, drawing_image, display_width)
                            else {
                                continue;
                            };
                            let mut image_el = col()
                                .key(format!("drawing-image-{image_index}"))
                                .size(display_width, display_height)
                                .pixels_fit(&pixels, rune::SurfaceFit::Fit)
                                .absolute(
                                    drawing_image.x * s.drawing.zoom + s.drawing.pan[0],
                                    drawing_image.y * s.drawing.zoom + s.drawing.pan[1],
                                );
                            if drawing_image.angle != 0.0 {
                                image_el = image_el.rotate(drawing_image.angle);
                            }
                            if s.drawing.selected_image == Some(image_index) && s.drawing.selecting
                            {
                                image_el = image_el.border(1.0, MC.accent);
                            }
                            canvas_area = canvas_area.child(image_el);
                        }
                        if s.drawing.selecting
                            && let Some(selected_image) = s.drawing.selected_image
                            && let Some(drawing_image) = s.drawing.images.get(selected_image)
                        {
                            // excalidraw's selection chrome: corner resize handles paint above
                            // the image itself, centered on each corner
                            let handle_size = 8.0_f32;
                            let half = handle_size / 2.0;
                            let display_width = (drawing_image.width * s.drawing.zoom).max(1.0);
                            let display_height = (drawing_image.height * s.drawing.zoom).max(1.0);
                            let base_x = drawing_image.x * s.drawing.zoom + s.drawing.pan[0];
                            let base_y = drawing_image.y * s.drawing.zoom + s.drawing.pan[1];
                            for (corner_index, (cx, cy)) in [
                                (base_x, base_y),
                                (base_x + display_width, base_y),
                                (base_x + display_width, base_y + display_height),
                                (base_x, base_y + display_height),
                            ]
                            .iter()
                            .enumerate()
                            {
                                // handles sit on the rotated corners exactly like excalidraw's
                                // selection frame
                                let (cx, cy) = if drawing_image.angle != 0.0 {
                                    let center_canvas = [
                                        drawing_image.x + drawing_image.width / 2.0,
                                        drawing_image.y + drawing_image.height / 2.0,
                                    ];
                                    let corner_canvas = [
                                        (cx - s.drawing.pan[0]) / s.drawing.zoom.max(0.01),
                                        (cy - s.drawing.pan[1]) / s.drawing.zoom.max(0.01),
                                    ];
                                    let rotated = scripta_core::rotate_point(
                                        corner_canvas,
                                        center_canvas,
                                        drawing_image.angle,
                                    );
                                    (
                                        rotated[0] * s.drawing.zoom + s.drawing.pan[0],
                                        rotated[1] * s.drawing.zoom + s.drawing.pan[1],
                                    )
                                } else {
                                    (*cx, *cy)
                                };
                                canvas_area = canvas_area.child(
                                    col()
                                        .key(format!(
                                            "drawing-resize-handle-{selected_image}-{corner_index}"
                                        ))
                                        .size(handle_size, handle_size)
                                        .fill(MC.list)
                                        .border(1.0, MC.accent)
                                        .radius(2.0)
                                        .absolute(cx - half, cy - half),
                                );
                            }
                        }
                        // excalidraw's rotation handle: the small circle floating above the
                        // selection's top-center along its rotated up direction
                        if s.drawing.selecting
                            && let Some(handle) = s.drawing_rotate_handle_position()
                        {
                            let zoom = s.drawing.zoom.max(0.01);
                            let hx = handle[0] * zoom + s.drawing.pan[0];
                            let hy = handle[1] * zoom + s.drawing.pan[1];
                            canvas_area = canvas_area.child(
                                col()
                                    .key("drawing-rotate-handle")
                                    .size(8.0, 8.0)
                                    .fill(MC.list)
                                    .border(1.0, MC.accent)
                                    .radius(4.0)
                                    .absolute(hx - 4.0, hy - 4.0),
                            );
                        }
                        for (stroke_index, stroke) in s.drawing.strokes.iter().enumerate() {
                            if stroke.kind != scripta_core::DrawingElementKind::Text
                                || stroke.points.is_empty()
                                || s.drawing.editing_text_stroke == Some(stroke_index)
                            {
                                continue;
                            }
                            let color =
                                scripta_core::community_themes::css_color_to_rgba(&stroke.color)
                                    .map(|(red, green, blue, _alpha)| rgb(red, green, blue))
                                    .unwrap_or(MC.text);
                            let mut text_el = text(stroke.text.clone())
                                .key(format!("drawing-text-{stroke_index}"))
                                .font(virgil_font(type_::BODY))
                                .color(color)
                                .absolute(
                                    stroke.points[0][0] * s.drawing.zoom + s.drawing.pan[0],
                                    stroke.points[0][1] * s.drawing.zoom + s.drawing.pan[1],
                                );
                            if stroke.angle != 0.0 {
                                text_el = text_el.rotate(stroke.angle);
                            }
                            canvas_area = canvas_area.child(text_el);
                        }
                        if let Some(position) = s.drawing.text_position {
                            canvas_area = canvas_area.child(
                                text_input(&s.drawing.text_input, virgil_font(type_::BODY))
                                    .key("drawing-text-input")
                                    .label("Drawing text")
                                    .color(MC.text)
                                    .w(220.0)
                                    .px(4.0)
                                    .py(2.0)
                                    .fill(MC.list)
                                    .border(1.0, MC.accent)
                                    .radius(3.0)
                                    .absolute(
                                        position[0] * s.drawing.zoom + s.drawing.pan[0],
                                        position[1] * s.drawing.zoom + s.drawing.pan[1],
                                    )
                                    .on_edit(|s: &mut State| &mut s.drawing.text_input)
                                    .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                        if ev.key == Key::Escape {
                                            s.drawing.text_input.replace_text("");
                                            s.drawing.text_position = None;
                                            let _ = tx;
                                            true
                                        } else {
                                            false
                                        }
                                    }),
                            );
                        }
                    }
                    canvas_area
                });
            if active_name.is_some() {
                drawing_main = drawing_main
                .child(
                    row()
                        .key("drawing-zoombar")
                        .w_full()
                        .h(30.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            row()
                                .key("drawing-zoom-pill")
                                .h(24.0)
                                .px(2.0)
                                .center_y()
                                .radius(6.0)
                                .fill(MC.list)
                                .border(1.0, MC.border)
                                .child(
                                    row()
                                        .key("drawing-zoom-out")
                                        .role("button")
                                        .label("Zoom out")
                                        .help("Zoom out")
                                        .focusable(true)
                                        .w(22.0)
                                        .h(20.0)
                                        .center()
                                        .radius(4.0)
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.drawing.zoom =
                                                (s.drawing.zoom / 1.12).clamp(0.25, 4.0);
                                            tx.instant();
                                        })
                                        .child(icon(&icons::MINUS, 11.0).color(MC.text)),
                                )
                                .child(
                                    row()
                                        .key("drawing-zoom-reset")
                                        .role("button")
                                        .label("Reset zoom")
                                        .help("Reset zoom to 100%")
                                        .focusable(true)
                                        .w(44.0)
                                        .h(20.0)
                                        .center()
                                        .radius(4.0)
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.drawing.zoom = 1.0;
                                            tx.instant();
                                        })
                                        .child(
                                            text(format!("{:.0}%", s.drawing.zoom * 100.0))
                                                .font(type_::LABEL)
                                                .color(MC.text),
                                        ),
                                )
                                .child(
                                    row()
                                        .key("drawing-zoom-in")
                                        .role("button")
                                        .label("Zoom in")
                                        .help("Zoom in")
                                        .focusable(true)
                                        .w(22.0)
                                        .h(20.0)
                                        .center()
                                        .radius(4.0)
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.drawing.zoom =
                                                (s.drawing.zoom * 1.12).clamp(0.25, 4.0);
                                            tx.instant();
                                        })
                                        .child(icon(&icons::PLUS, 11.0).color(MC.text)),
                                ),
                        ),
                );
            }
            drawing_main
        })
}
