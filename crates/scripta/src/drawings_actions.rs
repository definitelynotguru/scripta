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


    /// Hit-test the corner resize handles of the currently selected image, in canvas
    /// coordinates. Returns the corner index (0=tl, 1=tr, 2=br, 3=bl) within handle reach.
    /// The selected element's rotation pivot, current angle, and unrotated top-center,
    /// in canvas coordinates — images and strokes share Excalidraw's rotation geometry.
    pub(crate) fn drawing_selection_rotation_geometry(&self) -> Option<([f32; 2], f32, [f32; 2])> {
        if let Some(index) = self.drawing_selected_image
            && self.drawing_selecting
            && let Some(image) = self.drawing_images.get(index)
        {
            let center = [image.x + image.width / 2.0, image.y + image.height / 2.0];
            return Some((center, image.angle, [center[0], image.y]));
        }
        if let Some(index) = self.drawing_selected_stroke
            && self.drawing_selecting
            && let Some(stroke) = self.drawing_strokes.get(index)
            && stroke.points.len() >= 2
        {
            let center = scripta_core::points_center(&stroke.points);
            let min_y = stroke
                .points
                .iter()
                .map(|point| point[1])
                .fold(f32::INFINITY, f32::min);
            return Some((center, stroke.angle, [center[0], min_y]));
        }
        None
    }

    /// Excalidraw's rotation handle: a circle above the selection's top-center, offset
    /// along the element's rotated up direction. Returns its canvas-space position.
    pub(crate) fn drawing_rotate_handle_position(&self) -> Option<[f32; 2]> {
        let (center, angle, top_center) = self.drawing_selection_rotation_geometry()?;
        let rotated_top = scripta_core::rotate_point(top_center, center, angle);
        // the handle floats 24 canvas units further along the rotated up direction
        let up = [-(angle).sin(), -(angle).cos()];
        Some([rotated_top[0] + up[0] * 24.0, rotated_top[1] + up[1] * 24.0])
    }

    pub(crate) fn drawing_hit_resize_handle(&self, canvas_x: f32, canvas_y: f32) -> Option<usize> {
        if let Some(corner) = self.drawing_hit_image_resize_handle(canvas_x, canvas_y) {
            return Some(corner);
        }
        // excalidraw resizes shape/line strokes through the same corner handles, scaling
        // the unrotated bbox; text elements are exempt (they scale through font size)
        let index = self.drawing_selected_stroke?;
        let stroke = self.drawing_strokes.get(index)?;
        if stroke.kind == scripta_core::DrawingElementKind::Text || stroke.points.len() < 2 {
            return None;
        }
        let (canvas_x, canvas_y) = if stroke.angle != 0.0 {
            let center = scripta_core::points_center(&stroke.points);
            let rotated = scripta_core::rotate_point([canvas_x, canvas_y], center, -stroke.angle);
            (rotated[0], rotated[1])
        } else {
            (canvas_x, canvas_y)
        };
        let min_x = stroke.points.iter().map(|point| point[0]).fold(f32::INFINITY, f32::min);
        let max_x = stroke.points.iter().map(|point| point[0]).fold(f32::NEG_INFINITY, f32::max);
        let min_y = stroke.points.iter().map(|point| point[1]).fold(f32::INFINITY, f32::min);
        let max_y = stroke.points.iter().map(|point| point[1]).fold(f32::NEG_INFINITY, f32::max);
        let reach = 8.0 / self.drawing_zoom.max(0.01);
        let corners = [
            [min_x, min_y],
            [max_x, min_y],
            [max_x, max_y],
            [min_x, max_y],
        ];
        corners.iter().position(|corner| {
            (canvas_x - corner[0]).abs() <= reach && (canvas_y - corner[1]).abs() <= reach
        })
    }

    pub(crate) fn drawing_hit_image_resize_handle(&self, canvas_x: f32, canvas_y: f32) -> Option<usize> {
        let index = self.drawing_selected_image?;
        let image = self.drawing_images.get(index)?;
        // probe in the image's unrotated frame
        let (canvas_x, canvas_y) = if image.angle != 0.0 {
            let center = [image.x + image.width / 2.0, image.y + image.height / 2.0];
            let rotated = scripta_core::rotate_point([canvas_x, canvas_y], center, -image.angle);
            (rotated[0], rotated[1])
        } else {
            (canvas_x, canvas_y)
        };
        let reach = 8.0 / self.drawing_zoom.max(0.01);
        let corners = [
            [image.x, image.y],
            [image.x + image.width, image.y],
            [image.x + image.width, image.y + image.height],
            [image.x, image.y + image.height],
        ];
        corners.iter().position(|corner| {
            (canvas_x - corner[0]).abs() <= reach && (canvas_y - corner[1]).abs() <= reach
        })
    }

    pub(crate) fn paste_drawing_image(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        if self.active_space != Space::Drawings || self.drawing_selected.is_none() {
            return false;
        }
        if content.has_plain() {
            return false;
        }
        let Some(image) = content.image() else {
            return false;
        };
        use base64::Engine as _;
        let data_url = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(image.png())
        );
        let (natural_width, natural_height) = image.size();
        let mut width = natural_width.max(1) as f32;
        let mut height = natural_height.max(1) as f32;
        // excalidraw pastes at natural size; cap oversized bitmaps to keep the canvas navigable
        if width > 600.0 {
            height *= 600.0 / width;
            width = 600.0;
        }
        // paste at the center of the visible viewport, in canvas coordinates
        let zoom = self.drawing_zoom.max(0.01);
        let view_width = 800.0_f32;
        let view_height = 500.0_f32;
        let center_x = (view_width / 2.0 - self.drawing_pan[0]) / zoom - width / 2.0;
        let center_y = (view_height / 2.0 - self.drawing_pan[1]) / zoom - height / 2.0;
        self.drawing_snapshot();
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        self.drawing_images.push(scripta_core::DrawingImage {
            file_id: format!("file-{stamp}"),
            x: center_x,
            y: center_y,
            width,
            height,
            mime: "image/png".into(),
            data_url,
            angle: 0.0,
        });
        self.mark_drawing_dirty(tx);
        self.status = "Pasted image into drawing".into();
        tx.instant();
        true
    }

    pub(crate) fn refresh_drawings(&mut self) {
        self.drawing_items = self.drawings.list().unwrap_or_default();
        // upstream pruneViewports: stored viewport entries die with their drawing
        let ids: std::collections::BTreeSet<String> = self
            .drawing_items
            .iter()
            .map(|drawing| drawing.id.clone())
            .collect();
        self.drawing_viewports.retain(|id, _| ids.contains(id));
        // upstream normalizeSelection: an absent or dangling selection falls
        // back to the first drawing, and the active drawing's content loads
        let valid = self
            .drawing_selected
            .as_deref()
            .is_some_and(|selected| ids.contains(selected));
        if !valid {
            let fallback = self.drawing_items.first().map(|drawing| drawing.id.clone());
            if fallback != self.drawing_selected {
                self.drawing_selected = fallback;
                self.load_drawing();
            }
        }
    }

    pub(crate) fn load_drawing(&mut self) {
        let content = self
            .drawing_selected
            .as_deref()
            .and_then(|id| self.drawings.read(id).ok());
        self.drawing_strokes = content
            .as_deref()
            .map(scripta_core::parse_drawing_strokes)
            .unwrap_or_default();
        self.drawing_images = content
            .as_deref()
            .map(scripta_core::parse_drawing_images)
            .unwrap_or_default();
        self.drawing_current.clear();
        self.drawing_dirty = false;
        self.drawing_dirty_deadline = None;
        // upstream drawings.viewport restore, falling back to the scene file's
        // legacy appState viewport (readLegacyFileViewport) exactly like massCode
        let viewport = self
            .drawing_selected
            .as_deref()
            .and_then(|id| self.drawing_viewports.get(id).copied())
            .map(|stored| (stored[0], stored[1], stored[2]))
            .or_else(|| {
                content
                    .as_deref()
                    .and_then(scripta_core::drawing_file_viewport)
            });
        if let Some((scroll_x, scroll_y, zoom)) = viewport {
            self.drawing_zoom = zoom;
            self.drawing_pan = [scroll_x * zoom, scroll_y * zoom];
        } else {
            self.drawing_zoom = 1.0;
            self.drawing_pan = [0.0, 0.0];
        }
        self.drawing_last_flushed_view = (self.drawing_zoom, self.drawing_pan);
        self.drawing_viewport_dirty_deadline = None;
    }

    pub(crate) fn new_drawing(&mut self) {
        match self.drawings.create(None) {
            Ok(drawing) => {
                self.refresh_drawings();
                self.drawing_selected = Some(drawing.id);
                self.load_drawing();
                self.persist_ui();
                self.donation_created("drawings");
            }
            Err(error) => self.status = format!("Drawing failed: {error}"),
        }
    }

    // upstream flushes the pending viewport save on canvas unmount; scripta's
    // switch point is select_drawing, so the outgoing drawing keeps its pan/zoom
    pub(crate) fn flush_drawing_viewport(&mut self) {
        if self.drawing_viewport_dirty_deadline.is_none() {
            return;
        }
        self.drawing_viewport_dirty_deadline = None;
        if let Some(id) = self.drawing_selected.clone() {
            let zoom = self.drawing_zoom.max(0.01);
            self.drawing_viewports.insert(
                id,
                [
                    self.drawing_pan[0] / zoom,
                    self.drawing_pan[1] / zoom,
                    self.drawing_zoom,
                ],
            );
            self.persist_ui();
        }
    }

    pub(crate) fn select_drawing(&mut self, id: String) {
        self.drawing_text_input.replace_text("");
        self.drawing_text_position = None;
        if self.drawing_dirty {
            self.save_drawing_current();
        }
        self.flush_drawing_viewport();
        self.drawing_selected = Some(id);
        self.load_drawing();
        self.persist_ui();
    }

    pub(crate) fn export_drawing_image(&mut self, _tx: &mut Tx) {
        // upstream exportDrawingImage opens Excalidraw's image export dialog
        if self.drawing_selected.is_some() {
            self.drawing_export_open = true;
        }
    }

    pub(crate) fn confirm_drawing_export(&mut self, tx: &mut Tx) {
        self.drawing_export_open = false;
        let Some(id) = self.drawing_selected.clone() else {
            return;
        };
        let name = self
            .drawing_items
            .iter()
            .find(|drawing| drawing.id == id)
            .map(|drawing| drawing.name.clone())
            .unwrap_or_else(|| "drawing".into());
        let svg = scripta_core::drawing_strokes_svg_with_background(
            &self.drawing_strokes,
            &self.drawing_images,
            self.drawing_export_background,
        );
        if !self.drawing_export_png {
            let mut options = FileDialogOptions::default().filter("SVG", &["svg"]);
            options.title = "Export drawing image".into();
            options.file_name = Some(format!("{name}.svg"));
            tx.save_file(options, move |s: &mut State, result, _| {
                if let Ok(Some(path)) = result {
                    match std::fs::write(&path, svg.as_bytes()) {
                        Ok(()) => {
                            s.status = format!("Saved drawing image to {}", path.display());
                            let toast_message = format!("Export saved to {}", path.display());
                            s.toast(ToastKind::Success, toast_message);
                        }
                        Err(error) => {
                            s.status = format!("Drawing export failed: {error}");
                            let toast_message = s.status.clone();
                            s.toast(ToastKind::Error, toast_message);
                        }
                    }
                }
            });
            return;
        }
        let png = match mindmap_svg_to_png_scaled(&svg, self.drawing_export_scale as f32) {
            Ok(png) => png,
            Err(error) => {
                self.status = format!("Drawing export failed: {error}");
                let toast_message = self.status.clone();
                self.toast(ToastKind::Error, toast_message);
                return;
            }
        };
        let mut options = FileDialogOptions::default().filter("PNG", &["png"]);
        options.title = "Export drawing image".into();
        options.file_name = Some(format!("{name}.png"));
        tx.save_file(options, move |s: &mut State, result, _| {
            if let Ok(Some(path)) = result {
                match std::fs::write(&path, &png) {
                    Ok(()) => {
                        s.status = format!("Saved drawing image to {}", path.display());
                        let toast_message = format!("Export saved to {}", path.display());
                        s.toast(ToastKind::Success, toast_message);
                    }
                    Err(error) => {
                        s.status = format!("Drawing export failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                    }
                }
            }
        });
    }

    pub(crate) fn duplicate_drawing(&mut self, id: String) {
        match self.drawings.duplicate(&id) {
            Ok(drawing) => {
                self.refresh_drawings();
                self.drawing_selected = Some(drawing.id);
                self.load_drawing();
            }
            Err(error) => self.status = format!("Drawing duplicate failed: {error}"),
        }
    }

    pub(crate) fn delete_drawing(&mut self, id: String) {
        match self.drawings.delete(&id) {
            Ok(()) => {
                self.refresh_drawings();
                if self.drawing_selected.as_deref() == Some(id.as_str()) {
                    self.drawing_selected =
                        self.drawing_items.first().map(|drawing| drawing.id.clone());
                    self.load_drawing();
                }
                self.persist_ui();
            }
            Err(error) => self.status = format!("Drawing delete failed: {error}"),
        }
    }

    pub(crate) fn start_rename_drawing(&mut self, id: String, tx: &mut Tx) {
        let Some(drawing_name) = self
            .drawing_items
            .iter()
            .find(|drawing| drawing.id == id)
            .map(|drawing| drawing.name.clone())
        else {
            return;
        };
        if self.drawing_selected.as_deref() != Some(id.as_str()) {
            self.select_drawing(id.clone());
        }
        self.editing_drawing = Some(id);
        self.drawing_name_edit.replace_text(drawing_name);
        tx.focus("drawing-rename-input", true);
    }

    pub(crate) fn submit_rename_drawing(&mut self) {
        let Some(id) = self.editing_drawing.clone() else {
            return;
        };
        let name = self.drawing_name_edit.text.trim().to_string();
        match self.drawings.rename(&id, &name) {
            Ok(drawing) => {
                self.editing_drawing = None;
                self.refresh_drawings();
                if self.drawing_selected.as_deref() == Some(id.as_str()) {
                    self.drawing_selected = Some(drawing.id.clone());
                    self.load_drawing();
                }
                self.status = format!("Renamed drawing to {}", drawing.name);
            }
            Err(error) => self.status = format!("Drawing rename failed: {error}"),
        }
    }

    pub(crate) fn save_drawing_current(&mut self) {
        let Some(id) = self.drawing_selected.clone() else {
            self.drawing_dirty = false;
            self.drawing_dirty_deadline = None;
            return;
        };
        let content =
            scripta_core::serialize_drawing_strokes(&self.drawing_strokes, &self.drawing_images);
        match self.drawings.write(&id, &content) {
            Ok(()) => {
                self.drawing_dirty = false;
                self.drawing_dirty_deadline = None;
                self.refresh_drawings();
            }
            Err(error) => self.status = format!("Drawing save failed: {error}"),
        }
    }

    pub(crate) fn mark_drawing_dirty(&mut self, tx: &mut Tx) {
        self.drawing_dirty = true;
        let deadline = tx.clock() + 0.4;
        self.drawing_dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }

    pub(crate) fn drawing_snapshot(&mut self) {
        self.drawing_undo
            .push((self.drawing_strokes.clone(), self.drawing_images.clone()));
        if self.drawing_undo.len() > 50 {
            self.drawing_undo.remove(0);
        }
        self.drawing_redo.clear();
    }

    pub(crate) fn drawing_undo(&mut self, tx: &mut Tx) {
        if let Some((strokes, images)) = self.drawing_undo.pop() {
            self.drawing_redo
                .push((self.drawing_strokes.clone(), self.drawing_images.clone()));
            self.drawing_strokes = strokes;
            self.drawing_images = images;
            self.drawing_selected_stroke = None;
            self.drawing_editing_text_stroke = None;
            self.mark_drawing_dirty(tx);
        }
    }

    pub(crate) fn drawing_redo(&mut self, tx: &mut Tx) {
        if let Some((strokes, images)) = self.drawing_redo.pop() {
            self.drawing_undo
                .push((self.drawing_strokes.clone(), self.drawing_images.clone()));
            self.drawing_strokes = strokes;
            self.drawing_images = images;
            self.drawing_selected_stroke = None;
            self.drawing_editing_text_stroke = None;
            self.mark_drawing_dirty(tx);
        }
    }

    pub(crate) fn drawing_erase_at(&mut self, x: f32, y: f32, tx: &mut Tx) {
        const RADIUS: f32 = 12.0;
        let hit = |stroke: &scripta_core::DrawingStroke| {
            let (x, y) = if stroke.angle != 0.0 {
                let center = scripta_core::points_center(&stroke.points);
                let rotated = scripta_core::rotate_point([x, y], center, -stroke.angle);
                (rotated[0], rotated[1])
            } else {
                (x, y)
            };
            if stroke.kind == scripta_core::DrawingElementKind::Text && stroke.points.len() >= 2 {
                let min_x = stroke.points[0][0].min(stroke.points[1][0]) - RADIUS;
                let max_x = stroke.points[0][0].max(stroke.points[1][0]) + RADIUS;
                let min_y = stroke.points[0][1].min(stroke.points[1][1]) - RADIUS;
                let max_y = stroke.points[0][1].max(stroke.points[1][1]) + RADIUS;
                return x >= min_x && x <= max_x && y >= min_y && y <= max_y;
            }
            stroke
                .points
                .iter()
                .any(|point| (point[0] - x).powi(2) + (point[1] - y).powi(2) <= RADIUS * RADIUS)
        };
        let image_hit = |image: &scripta_core::DrawingImage| {
            let (x, y) = if image.angle != 0.0 {
                let center = [image.x + image.width / 2.0, image.y + image.height / 2.0];
                let rotated = scripta_core::rotate_point([x, y], center, -image.angle);
                (rotated[0], rotated[1])
            } else {
                (x, y)
            };
            x >= image.x - RADIUS
                && x <= image.x + image.width + RADIUS
                && y >= image.y - RADIUS
                && y <= image.y + image.height + RADIUS
        };
        if self.drawing_strokes.iter().any(hit) || self.drawing_images.iter().any(image_hit) {
            if self.drawing_undo.last().is_none_or(|snapshot| {
                *snapshot != (self.drawing_strokes.clone(), self.drawing_images.clone())
            }) {
                self.drawing_undo
                    .push((self.drawing_strokes.clone(), self.drawing_images.clone()));
            }
            self.drawing_strokes.retain(|stroke| !hit(stroke));
            self.drawing_images.retain(|image| !image_hit(image));
            self.drawing_redo.clear();
            self.mark_drawing_dirty(tx);
        }
    }

    pub(crate) fn drawing_commit_text(&mut self, tx: &mut Tx) {
        let Some(position) = self.drawing_text_position.take() else {
            return;
        };
        let content = self.drawing_text_input.text.trim_end().to_string();
        self.drawing_text_input.replace_text("");
        if let Some(editing) = self.drawing_editing_text_stroke.take() {
            if content.is_empty() {
                return;
            }
            let changed = self
                .drawing_strokes
                .get(editing)
                .is_some_and(|stroke| stroke.text != content);
            if changed {
                self.drawing_snapshot();
                let line_count = content.split('\n').count() as f32;
                let longest = content
                    .split('\n')
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or(1) as f32;
                if let Some(stroke) = self.drawing_strokes.get_mut(editing) {
                    stroke.text = content;
                    stroke.points[1] = [
                        stroke.points[0][0] + (longest * 10.0).max(20.0),
                        stroke.points[0][1] + (line_count * 25.0).max(25.0),
                    ];
                }
                self.mark_drawing_dirty(tx);
            }
            return;
        }
        if content.is_empty() {
            return;
        }
        let line_count = content.split('\n').count() as f32;
        let longest = content
            .split('\n')
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(1) as f32;
        let width = (longest * 10.0).max(20.0);
        let height = (line_count * 25.0).max(25.0);
        self.drawing_snapshot();
        self.drawing_strokes.push(scripta_core::DrawingStroke {
            kind: scripta_core::DrawingElementKind::Text,
            points: [position, [position[0] + width, position[1] + height]].into(),
            color: self.drawing_stroke_color.clone(),
            text: content,
            fill: "transparent".into(),
            angle: 0.0,
        });
        self.mark_drawing_dirty(tx);
    }

    pub(crate) fn drawing_hit_image(&self, x: f32, y: f32) -> Option<usize> {
        self.drawing_images
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, image)| {
                let (x, y) = if image.angle != 0.0 {
                    let center = [image.x + image.width / 2.0, image.y + image.height / 2.0];
                    let rotated = scripta_core::rotate_point([x, y], center, -image.angle);
                    (rotated[0], rotated[1])
                } else {
                    (x, y)
                };
                (x >= image.x
                    && x <= image.x + image.width
                    && y >= image.y
                    && y <= image.y + image.height)
                    .then_some(index)
            })
    }

    pub(crate) fn drawing_hit_stroke(&self, x: f32, y: f32) -> Option<usize> {
        const RADIUS: f32 = 12.0;
        self.drawing_strokes
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, stroke)| {
                // inverse-rotate the probe into the element's unrotated frame
                let (x, y) = if stroke.angle != 0.0 {
                    let center = scripta_core::points_center(&stroke.points);
                    let rotated = scripta_core::rotate_point([x, y], center, -stroke.angle);
                    (rotated[0], rotated[1])
                } else {
                    (x, y)
                };
                // closed shapes and text select from anywhere inside their bounding box,
                // open strokes (line/arrow/freedraw) from proximity to their path points
                if stroke.points.len() >= 2 {
                    let min_x = stroke
                        .points
                        .iter()
                        .map(|point| point[0])
                        .fold(f32::INFINITY, f32::min);
                    let max_x = stroke
                        .points
                        .iter()
                        .map(|point| point[0])
                        .fold(f32::NEG_INFINITY, f32::max);
                    let min_y = stroke
                        .points
                        .iter()
                        .map(|point| point[1])
                        .fold(f32::INFINITY, f32::min);
                    let max_y = stroke
                        .points
                        .iter()
                        .map(|point| point[1])
                        .fold(f32::NEG_INFINITY, f32::max);
                    let interior = matches!(
                        stroke.kind,
                        scripta_core::DrawingElementKind::Rectangle
                            | scripta_core::DrawingElementKind::Diamond
                            | scripta_core::DrawingElementKind::Ellipse
                            | scripta_core::DrawingElementKind::Text
                    );
                    if interior && x >= min_x && x <= max_x && y >= min_y && y <= max_y {
                        return Some(index);
                    }
                }
                stroke
                    .points
                    .iter()
                    .any(|point| (point[0] - x).powi(2) + (point[1] - y).powi(2) <= RADIUS * RADIUS)
                    .then_some(index)
            })
    }

    pub(crate) fn drawing_drag(&mut self, drag: &mut Drag, tx: &mut Tx) {
        if self.drawing_selected.is_none() {
            return;
        }
        // screen coordinates arrive already zoomed/panned; convert to canvas space
        let zoom = self.drawing_zoom.max(0.01);
        let canvas_x = (drag.x - self.drawing_pan[0]) / zoom;
        let canvas_y = (drag.y - self.drawing_pan[1]) / zoom;
        if self.drawing_selecting {
            if self.drawing_pan_last.is_some() && !matches!(drag.phase, Phase::Down) {
                match drag.phase {
                    Phase::Move => {
                        if let Some(last) = self.drawing_pan_last {
                            self.drawing_pan[0] += drag.x - last[0];
                            self.drawing_pan[1] += drag.y - last[1];
                            self.drawing_pan_last = Some([drag.x, drag.y]);
                            tx.instant();
                        }
                        return;
                    }
                    Phase::Up => {
                        self.drawing_pan_last = None;
                        return;
                    }
                    Phase::Down => {}
                }
            }
            match drag.phase {
                Phase::Down => {
                    // upstream excalidraw: dragging the rotation handle rotates the element
                    // about its center; the grab stores pivot, pointer-start and element-start
                    // angles so the delta applies cleanly across the ±π wrap
                    if let Some(handle) = self.drawing_rotate_handle_position()
                        && let Some((center, angle, _)) = self.drawing_selection_rotation_geometry()
                    {
                        let reach = 10.0 / zoom;
                        if (canvas_x - handle[0]).powi(2) + (canvas_y - handle[1]).powi(2)
                            <= reach * reach
                        {
                            self.drawing_commit_text(tx);
                            self.drawing_snapshot();
                            let pointer_angle = (canvas_y - center[1]).atan2(canvas_x - center[0]);
                            self.drawing_rotate_grab = Some((center, pointer_angle, angle));
                            tx.instant();
                            return;
                        }
                    }
                    // upstream excalidraw: dragging a corner handle of the selected element
                    // resizes it instead of re-selecting or moving
                    if let Some(corner) = self.drawing_hit_resize_handle(canvas_x, canvas_y) {
                        self.drawing_commit_text(tx);
                        self.drawing_snapshot();
                        self.drawing_resize_corner = Some(corner);
                        self.drawing_move_last = Some([canvas_x, canvas_y]);
                        tx.instant();
                        return;
                    }
                    let image_hit = self.drawing_hit_image(canvas_x, canvas_y);
                    let hit = if image_hit.is_some() {
                        None
                    } else {
                        self.drawing_hit_stroke(canvas_x, canvas_y)
                    };
                    self.drawing_selected_image = image_hit;
                    self.drawing_commit_text(tx);
                    // a clean click on the already-selected text element edits it in place,
                    // but a drag still moves — the decision lands on release
                    self.drawing_text_edit_candidate = if hit.is_some()
                        && hit == self.drawing_selected_stroke
                        && self
                            .drawing_strokes
                            .get(hit.unwrap_or(usize::MAX))
                            .is_some_and(|stroke| {
                                stroke.kind == scripta_core::DrawingElementKind::Text
                            }) {
                        hit
                    } else {
                        None
                    };
                    self.drawing_selected_stroke = hit;
                    if self.drawing_selected_stroke.is_some()
                        || self.drawing_selected_image.is_some()
                    {
                        self.drawing_snapshot();
                        self.drawing_move_last = Some([canvas_x, canvas_y]);
                    } else {
                        self.drawing_pan_last = Some([drag.x, drag.y]);
                    }
                    tx.instant();
                }
                Phase::Move => {
                    if let Some((center, grab_angle, element_angle)) = self.drawing_rotate_grab {
                        let pointer_angle = (canvas_y - center[1]).atan2(canvas_x - center[0]);
                        let mut angle = element_angle + pointer_angle - grab_angle;
                        // excalidraw snaps rotation to 15° increments while shift is held
                        if tx.mods().shift {
                            let snap = std::f32::consts::PI / 12.0;
                            angle = (angle / snap).round() * snap;
                        }
                        // normalize into (-π, π] like excalidraw's own stored angles
                        while angle > std::f32::consts::PI {
                            angle -= 2.0 * std::f32::consts::PI;
                        }
                        while angle <= -std::f32::consts::PI {
                            angle += 2.0 * std::f32::consts::PI;
                        }
                        if let Some(index) = self.drawing_selected_image {
                            if let Some(image) = self.drawing_images.get_mut(index) {
                                image.angle = angle;
                            }
                        } else if let Some(index) = self.drawing_selected_stroke {
                            if let Some(stroke) = self.drawing_strokes.get_mut(index) {
                                stroke.angle = angle;
                            }
                        }
                        tx.instant();
                        return;
                    }
                    if let (Some(corner), Some(index)) =
                        (self.drawing_resize_corner, self.drawing_selected_image)
                    {
                        // resize operates in the image's unrotated frame: the pointer
                        // inverse-rotates about the center exactly like the hit-test probe
                        let (canvas_x, canvas_y) = {
                            let image = &self.drawing_images[index];
                            if image.angle != 0.0 {
                                let center = [
                                    image.x + image.width / 2.0,
                                    image.y + image.height / 2.0,
                                ];
                                let rotated = scripta_core::rotate_point(
                                    [canvas_x, canvas_y],
                                    center,
                                    -image.angle,
                                );
                                (rotated[0], rotated[1])
                            } else {
                                (canvas_x, canvas_y)
                            }
                        };
                        if let Some(image) = self.drawing_images.get_mut(index) {
                            // the opposite corner anchors; the dragged corner follows the cursor,
                            // clamped to a minimum extent so the image never inverts or vanishes
                            let min_extent = 8.0;
                            let right = image.x + image.width;
                            let bottom = image.y + image.height;
                            match corner {
                                0 => {
                                    image.x = canvas_x.min(right - min_extent);
                                    image.y = canvas_y.min(bottom - min_extent);
                                    image.width = right - image.x;
                                    image.height = bottom - image.y;
                                }
                                1 => {
                                    image.y = canvas_y.min(bottom - min_extent);
                                    image.width = (canvas_x - image.x).max(min_extent);
                                    image.height = bottom - image.y;
                                }
                                2 => {
                                    image.width = (canvas_x - image.x).max(min_extent);
                                    image.height = (canvas_y - image.y).max(min_extent);
                                }
                                _ => {
                                    image.x = canvas_x.min(right - min_extent);
                                    image.width = right - image.x;
                                    image.height = (canvas_y - image.y).max(min_extent);
                                }
                            }
                            tx.instant();
                        }
                        return;
                    }
                    if let (Some(corner), Some(index)) =
                        (self.drawing_resize_corner, self.drawing_selected_stroke)
                    {
                        // excalidraw resizes strokes by scaling the unrotated bbox: the
                        // opposite corner anchors, every point scales linearly toward it
                        let (canvas_x, canvas_y) = {
                            let stroke = &self.drawing_strokes[index];
                            if stroke.angle != 0.0 {
                                let center = scripta_core::points_center(&stroke.points);
                                let rotated = scripta_core::rotate_point(
                                    [canvas_x, canvas_y],
                                    center,
                                    -stroke.angle,
                                );
                                (rotated[0], rotated[1])
                            } else {
                                (canvas_x, canvas_y)
                            }
                        };
                        if let Some(stroke) = self.drawing_strokes.get_mut(index) {
                            let min_x = stroke.points.iter().map(|point| point[0]).fold(f32::INFINITY, f32::min);
                            let max_x = stroke.points.iter().map(|point| point[0]).fold(f32::NEG_INFINITY, f32::max);
                            let min_y = stroke.points.iter().map(|point| point[1]).fold(f32::INFINITY, f32::min);
                            let max_y = stroke.points.iter().map(|point| point[1]).fold(f32::NEG_INFINITY, f32::max);
                            let min_extent = 8.0_f32;
                            let (anchor_x, anchor_y) = match corner {
                                0 => (max_x, max_y),
                                1 => (min_x, max_y),
                                2 => (min_x, min_y),
                                _ => (max_x, min_y),
                            };
                            let new_width = match corner {
                                0 | 3 => (anchor_x - canvas_x).max(min_extent),
                                _ => (canvas_x - anchor_x).max(min_extent),
                            };
                            let new_height = match corner {
                                0 | 1 => (anchor_y - canvas_y).max(min_extent),
                                _ => (canvas_y - anchor_y).max(min_extent),
                            };
                            let old_width = (max_x - min_x).max(0.01);
                            let old_height = (max_y - min_y).max(0.01);
                            let scale_x = new_width / old_width;
                            let scale_y = new_height / old_height;
                            for point in &mut stroke.points {
                                point[0] = anchor_x + (point[0] - anchor_x) * scale_x;
                                point[1] = anchor_y + (point[1] - anchor_y) * scale_y;
                            }
                            tx.instant();
                        }
                        return;
                    }
                    if let (Some(index), Some(last)) =
                        (self.drawing_selected_image, self.drawing_move_last)
                    {
                        let delta = [canvas_x - last[0], canvas_y - last[1]];
                        if delta[0].abs() > 0.01 || delta[1].abs() > 0.01 {
                            if let Some(image) = self.drawing_images.get_mut(index) {
                                image.x += delta[0];
                                image.y += delta[1];
                            }
                            self.drawing_move_last = Some([canvas_x, canvas_y]);
                            tx.instant();
                        }
                        return;
                    }
                    if let (Some(index), Some(last)) =
                        (self.drawing_selected_stroke, self.drawing_move_last)
                    {
                        let delta = [canvas_x - last[0], canvas_y - last[1]];
                        if delta[0].abs() > 0.5 || delta[1].abs() > 0.5 {
                            self.drawing_text_edit_candidate = None;
                        }
                        if delta[0].abs() > 0.01 || delta[1].abs() > 0.01 {
                            if let Some(stroke) = self.drawing_strokes.get_mut(index) {
                                for point in &mut stroke.points {
                                    point[0] += delta[0];
                                    point[1] += delta[1];
                                }
                            }
                            self.drawing_move_last = Some([canvas_x, canvas_y]);
                            tx.instant();
                        }
                    }
                }
                Phase::Up => {
                    let rotated = self.drawing_rotate_grab.take().is_some();
                    if rotated {
                        self.mark_drawing_dirty(tx);
                    }
                    let moved = self.drawing_undo.last().is_some_and(|snapshot| {
                        snapshot.0 != self.drawing_strokes || snapshot.1 != self.drawing_images
                    });
                    if (self.drawing_selected_stroke.is_some()
                        || self.drawing_selected_image.is_some())
                        && self.drawing_move_last.is_some()
                        && moved
                    {
                        self.mark_drawing_dirty(tx);
                    } else if self.drawing_undo.last().is_some_and(|snapshot| {
                        snapshot.0 == self.drawing_strokes && snapshot.1 == self.drawing_images
                    }) && (self.drawing_selected_stroke.is_some()
                        || self.drawing_selected_image.is_some())
                    {
                        self.drawing_undo.pop();
                    }
                    self.drawing_move_last = None;
                    self.drawing_resize_corner = None;
                    if !moved
                        && let Some(index) = self.drawing_text_edit_candidate.take()
                        && let Some(stroke) = self.drawing_strokes.get(index)
                    {
                        self.drawing_text_input.replace_text(stroke.text.clone());
                        self.drawing_text_position = Some(stroke.points[0]);
                        self.drawing_editing_text_stroke = Some(index);
                        tx.focus("drawing-text-input", true);
                        tx.instant();
                    } else {
                        self.drawing_text_edit_candidate = None;
                    }
                }
            }
            return;
        }
        if self.drawing_tool == scripta_core::DrawingElementKind::Text {
            if drag.phase == Phase::Down {
                self.drawing_commit_text(tx);
                self.drawing_text_position = Some([canvas_x, canvas_y]);
                tx.focus("drawing-text-input", true);
            }
            return;
        }
        if self.drawing_eraser {
            if matches!(drag.phase, Phase::Down | Phase::Move) {
                self.drawing_erase_at(canvas_x, canvas_y, tx);
            }
            return;
        }
        let shape_tool = !matches!(
            self.drawing_tool,
            scripta_core::DrawingElementKind::Freedraw
        );
        match drag.phase {
            Phase::Down => {
                self.drawing_shape_start = Some([canvas_x, canvas_y]);
                self.drawing_current = vec![[canvas_x, canvas_y]];
            }
            Phase::Move => {
                if shape_tool {
                    if let Some(start) = self.drawing_shape_start {
                        self.drawing_current = scripta_core::drawing_shape_points(
                            self.drawing_tool,
                            start,
                            [canvas_x, canvas_y],
                        );
                        tx.instant();
                    }
                } else if self.drawing_current.last().is_none_or(|point| {
                    (point[0] - canvas_x).abs() + (point[1] - canvas_y).abs() > 1.0
                }) {
                    self.drawing_current.push([canvas_x, canvas_y]);
                    tx.instant();
                }
            }
            Phase::Up => {
                let enough_shape = !shape_tool
                    || self.drawing_shape_start.is_some_and(|start| {
                        (start[0] - canvas_x).abs() > 2.0 || (start[1] - canvas_y).abs() > 2.0
                    });
                if self.drawing_current.len() >= 2 && enough_shape {
                    if shape_tool && let Some(start) = self.drawing_shape_start {
                        self.drawing_current = scripta_core::drawing_shape_points(
                            self.drawing_tool,
                            start,
                            [canvas_x, canvas_y],
                        );
                    }
                    self.drawing_snapshot();
                    self.drawing_strokes.push(scripta_core::DrawingStroke {
                        kind: self.drawing_tool,
                        points: self.drawing_current.clone(),
                        color: self.drawing_stroke_color.clone(),
                        text: String::new(),
                        fill: self.drawing_fill_color.clone(),
                        angle: 0.0,
                    });
                    self.mark_drawing_dirty(tx);
                }
                self.drawing_current.clear();
                self.drawing_shape_start = None;
            }
        }
    }
}
