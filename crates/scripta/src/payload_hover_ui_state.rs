//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct PayloadHoverUiState {
    pub(crate) folder: Option<Id>,
    pub(crate) folder_position: FolderDropPosition,
    pub(crate) note_folder_position: FolderDropPosition,
    pub(crate) note_folder: Option<Id>,
}
