//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct ToolsUiState {
    pub(crate) selected: usize,
    pub(crate) input: TextEdit,
    pub(crate) secret_input: TextEdit,
    pub(crate) output: TextEdit,
    pub(crate) password_length: TextEdit,
    pub(crate) password_numbers: bool,
    pub(crate) password_symbols: bool,
    pub(crate) password_uppercase: bool,
    pub(crate) password_lowercase: bool,
    pub(crate) lorem_count: TextEdit,
    pub(crate) lorem_type: usize,
    pub(crate) unicode_decode: bool,
    pub(crate) ascii_decode: bool,
    pub(crate) base64_decode: bool,
    pub(crate) url_decode: bool,
    pub(crate) html_decode: bool,
    pub(crate) color_hex: TextEdit,
    pub(crate) color_rgb: TextEdit,
    pub(crate) color_hsl: TextEdit,
    pub(crate) color_hsv: TextEdit,
    pub(crate) color_syncing: bool,
}
