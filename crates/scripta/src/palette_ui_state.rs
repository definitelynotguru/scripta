//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct PaletteUiState {
    pub(crate) open: bool,
    pub(crate) query: TextEdit,
    pub(crate) index: usize,
    pub(crate) recent: Vec<CommandPaletteTarget>,
    pub(crate) usage: BTreeMap<String, u32>,
    pub(crate) focus_pending: bool,
}
