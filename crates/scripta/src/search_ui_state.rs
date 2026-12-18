//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct SearchUiState {
    pub(crate) open: bool,
    pub(crate) query: TextEdit,
    pub(crate) matches: Vec<(usize, usize)>,
    pub(crate) index: Option<usize>,
}
