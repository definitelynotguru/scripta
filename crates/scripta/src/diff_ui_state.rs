//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct DiffUiState {
    pub(crate) nodes: Vec<scripta_core::json_diff::DiffNode>,
    pub(crate) expanded: BTreeMap<String, bool>,
    pub(crate) filter_added: bool,
    pub(crate) filter_removed: bool,
    pub(crate) filter_modified: bool,
    pub(crate) error: String,
}
