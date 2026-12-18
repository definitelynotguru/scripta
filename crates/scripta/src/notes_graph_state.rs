//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct NotesGraphState {
    pub(crate) pan: [f32; 2],
    pub(crate) pan_start: [f32; 2],
    pub(crate) zoom: f32,
    pub(crate) viewport_manipulated: bool,
    pub(crate) node_positions: BTreeMap<Id, (f32, f32)>,
    pub(crate) node_drag: Option<(Id, (f32, f32), bool)>,
    pub(crate) hover: Option<Id>,
}
