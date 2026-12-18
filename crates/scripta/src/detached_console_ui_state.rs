//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct DetachedConsoleUiState {
    pub(crate) open_count: u64,
    pub(crate) filter: TextEdit,
    pub(crate) selected: Option<u64>,
}
