//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct SettingsUiState {
    pub(crate) section: usize,
    pub(crate) http_timeout_edit: TextEdit,
    pub(crate) http_redirects_edit: TextEdit,
    pub(crate) editor_font_size_edit: TextEdit,
    pub(crate) editor_font_family_edit: TextEdit,
    pub(crate) editor_tab_size_edit: TextEdit,
    pub(crate) api_port_edit: TextEdit,
    pub(crate) notes_font_size_edit: TextEdit,
    pub(crate) notes_font_family_edit: TextEdit,
    pub(crate) notes_code_font_family_edit: TextEdit,
    pub(crate) notes_indent_size_edit: TextEdit,
    pub(crate) return_space: Space,
}
