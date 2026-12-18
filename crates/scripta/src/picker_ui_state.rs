//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct PickerUiState {
    pub(crate) shortcut_edit: TextEdit,
    pub(crate) shortcut_recording: bool,
    pub(crate) shortcut_invalid: bool,
}
