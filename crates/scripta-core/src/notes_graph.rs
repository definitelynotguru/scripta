#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NotesGraphLayoutNode {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NotesGraphViewportPadding {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NotesGraphBounds {
    pub width: f32,
    pub height: f32,
    pub max_x: f32,
    pub max_y: f32,
    pub min_x: f32,
    pub min_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NotesGraphViewportTransform {
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
}

pub fn notes_graph_node_radius(connected_count: usize, compact: bool) -> f32 {
    let min_radius = if compact { 2.6 } else { 3.2 };
    let max_radius = if compact { 8.0 } else { 12.0 };
    let growth = (connected_count as f32).sqrt() * if compact { 1.0 } else { 1.35 };
    (min_radius + growth).min(max_radius)
}

pub fn notes_graph_bounds(nodes: &[NotesGraphLayoutNode], padding: f32) -> NotesGraphBounds {
    if nodes.is_empty() {
        return NotesGraphBounds {
            width: 0.0,
            height: 0.0,
            max_x: 0.0,
            max_y: 0.0,
            min_x: 0.0,
            min_y: 0.0,
        };
    }
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    for node in nodes {
        max_x = max_x.max(node.x + node.radius);
        max_y = max_y.max(node.y + node.radius);
        min_x = min_x.min(node.x - node.radius);
        min_y = min_y.min(node.y - node.radius);
    }
    NotesGraphBounds {
        width: (max_x - min_x + padding * 2.0).max(240.0),
        height: (max_y - min_y + padding * 2.0).max(160.0),
        max_x,
        max_y,
        min_x,
        min_y,
    }
}

pub fn notes_graph_viewport_focus_point(nodes: &[NotesGraphLayoutNode]) -> Option<(f32, f32)> {
    if nodes.is_empty() {
        return None;
    }
    let mut total_weight = 0.0;
    let mut x = 0.0;
    let mut y = 0.0;
    for node in nodes {
        let weight = node.radius.max(1.0);
        total_weight += weight;
        x += node.x * weight;
        y += node.y * weight;
    }
    (total_weight > 0.0).then_some((x / total_weight, y / total_weight))
}

pub fn notes_graph_zoom(next_zoom: f32, fitted_zoom: f32, compact: bool) -> f32 {
    let minimum = (if compact { 0.58_f32 } else { 0.35_f32 }).min(fitted_zoom * 0.5);
    next_zoom.clamp(minimum, if compact { 2.4 } else { 2.8 })
}

pub fn notes_graph_viewport_transform(
    bounds: NotesGraphBounds,
    compact: bool,
    width: f32,
    height: f32,
    padding: NotesGraphViewportPadding,
    focus_point: Option<(f32, f32)>,
) -> NotesGraphViewportTransform {
    let available_width = width - padding.left - padding.right;
    let available_height = height - padding.top - padding.bottom;
    let fitted_zoom = if compact {
        1.1_f32
            .min(available_width / (bounds.width + 28.0))
            .min(available_height / (bounds.height + 28.0))
    } else {
        1.28_f32.min(
            0.42_f32.max(
                (available_width / (bounds.width + 80.0))
                    .min(available_height / (bounds.height + 80.0)),
            ),
        )
    };
    let zoom = if compact {
        fitted_zoom
    } else {
        (fitted_zoom * 100.0).round() / 100.0
    };
    let graph_width = (bounds.max_x - bounds.min_x).max(0.0);
    let graph_height = (bounds.max_y - bounds.min_y).max(0.0);
    let effective_min_x = bounds.min_x - (bounds.width - graph_width) / 2.0;
    let effective_min_y = bounds.min_y - (bounds.height - graph_height) / 2.0;
    let effective_max_x = effective_min_x + bounds.width;
    let effective_max_y = effective_min_y + bounds.height;
    let focus_point = focus_point.unwrap_or((
        effective_min_x + bounds.width / 2.0,
        effective_min_y + bounds.height / 2.0,
    ));
    let target_center_x = padding.left + available_width / 2.0;
    let target_center_y = padding.top + available_height / 2.0;
    let min_pan_x = padding.left - effective_min_x * zoom;
    let max_pan_x = padding.left + available_width - effective_max_x * zoom;
    let min_pan_y = padding.top - effective_min_y * zoom;
    let max_pan_y = padding.top + available_height - effective_max_y * zoom;
    let unclamped_pan_x = target_center_x - focus_point.0 * zoom;
    let unclamped_pan_y = target_center_y - focus_point.1 * zoom;
    NotesGraphViewportTransform {
        pan_x: round2(unclamped_pan_x.clamp(min_pan_x, max_pan_x)),
        pan_y: round2(unclamped_pan_y.clamp(min_pan_y, max_pan_y)),
        zoom,
    }
}

pub fn notes_graph_reset_viewport_transform(
    nodes: &[NotesGraphLayoutNode],
    compact: bool,
    width: f32,
    height: f32,
    padding: NotesGraphViewportPadding,
) -> NotesGraphViewportTransform {
    if nodes.is_empty() {
        return NotesGraphViewportTransform {
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
        };
    }
    notes_graph_viewport_transform(
        notes_graph_bounds(nodes, if compact { 28.0 } else { 56.0 }),
        compact,
        width,
        height,
        padding,
        notes_graph_viewport_focus_point(nodes),
    )
}

fn round2(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}
