//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct JsonUiState {
    pub(crate) visualizer_open: bool,
    pub(crate) visualizer_zoom: f32,
    pub(crate) visualizer_pan: [f32; 2],
    pub(crate) visualizer_pan_start: [f32; 2],
    /// upstream parity: vue-flow starts non-interactive (`setInteractive(false)`);
    /// the lock toggle enables node dragging.
    pub(crate) visualizer_interactive: bool,
    /// user-dragged node world positions keyed by graph node index; applied over
    /// the tree layout exactly like vue-flow's freeform node positions.
    pub(crate) node_positions: std::collections::HashMap<usize, [f32; 2]>,
    pub(crate) drag_node: Option<(usize, [f32; 2], bool)>,
    pub(crate) node_dialog: Option<String>,
    pub(crate) node_dialog_edit: TextEdit,
}
