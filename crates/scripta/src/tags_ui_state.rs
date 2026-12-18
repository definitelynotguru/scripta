//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct TagsUiState {
    pub(crate) edit: TextEdit,
    pub(crate) input_focused: bool,
    pub(crate) suggestions_open: bool,
    pub(crate) close_deadline: Option<f64>,
    pub(crate) backspace_armed: bool,
}
