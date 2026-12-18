//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct MathUiState {
    pub(crate) editor: TextEdit,
    pub(crate) search_edit: TextEdit,
    pub(crate) name_edit: TextEdit,
    pub(crate) dirty: bool,
    pub(crate) dirty_deadline: Option<f64>,
    pub(crate) total_visible: bool,
    pub(crate) sort: ContentSortField,
    pub(crate) order: ContentSortOrder,
}
