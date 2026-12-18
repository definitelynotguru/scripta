//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct CodeImageUiState {
    pub(crate) open: bool,
    pub(crate) dark: bool,
    pub(crate) background: bool,
    pub(crate) gradient: usize,
    pub(crate) width: f32,
}
