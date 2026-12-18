//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct LicenseUiState {
    pub(crate) store: Option<scripta_core::LicenseStore>,
    pub(crate) input: TextEdit,
    pub(crate) feedback: Option<String>,
}
