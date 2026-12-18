//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct CloudUiState {
    pub(crate) next_check: f64,
    pub(crate) last_busy: usize,
}
