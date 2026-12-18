//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct DrawingsUiState {
    pub(crate) query: TextEdit,
    pub(crate) export_open: bool,
    pub(crate) export_png: bool,
    pub(crate) export_scale: u32,
    pub(crate) export_background: bool,
    pub(crate) sort: ContentSortField,
    pub(crate) order: ContentSortOrder,
    pub(crate) items: Vec<scripta_core::DrawingRecord>,
    pub(crate) selected: Option<String>,
    pub(crate) name_edit: TextEdit,
    pub(crate) strokes: Vec<scripta_core::DrawingStroke>,
    pub(crate) images: Vec<scripta_core::DrawingImage>,
    pub(crate) current: Vec<[f32; 2]>,
    pub(crate) tool: scripta_core::DrawingElementKind,
    pub(crate) shape_start: Option<[f32; 2]>,
    pub(crate) eraser: bool,
    pub(crate) text_input: TextEdit,
    pub(crate) text_position: Option<[f32; 2]>,
    pub(crate) selecting: bool,
    pub(crate) selected_stroke: Option<usize>,
    pub(crate) stroke_color: String,
    pub(crate) fill_color: String,
    pub(crate) selected_image: Option<usize>,
    pub(crate) resize_corner: Option<usize>,
    pub(crate) rotate_grab: Option<([f32; 2], f32, f32)>,
    pub(crate) editing_text_stroke: Option<usize>,
    pub(crate) text_edit_candidate: Option<usize>,
    pub(crate) move_last: Option<[f32; 2]>,
    pub(crate) zoom: f32,
    pub(crate) pan: [f32; 2],
    pub(crate) viewports: std::collections::BTreeMap<String, [f32; 3]>,
    pub(crate) viewport_dirty_deadline: Option<f64>,
    pub(crate) last_flushed_view: (f32, [f32; 2]),
    pub(crate) pan_last: Option<[f32; 2]>,
    pub(crate) undo: Vec<(
        Vec<scripta_core::DrawingStroke>,
        Vec<scripta_core::DrawingImage>,
    )>,
    pub(crate) redo: Vec<(
        Vec<scripta_core::DrawingStroke>,
        Vec<scripta_core::DrawingImage>,
    )>,
    pub(crate) dirty: bool,
    pub(crate) dirty_deadline: Option<f64>,
}
