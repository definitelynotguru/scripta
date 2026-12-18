//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct CommunityUiState {
    pub(crate) receiver: Option<std::sync::mpsc::Receiver<CommunityEvent>>,
    pub(crate) registry: Vec<scripta_core::community_themes::CommunityThemeEntry>,
    pub(crate) registry_status: String,
    pub(crate) search: TextEdit,
    pub(crate) filter: usize,
    pub(crate) installed: Vec<(String, String, String)>,
    pub(crate) error: String,
}
