//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct SemanticUiState {
    pub(crate) sender: Option<std::sync::mpsc::Sender<SemanticJob>>,
    pub(crate) event_receiver: Option<std::sync::mpsc::Receiver<SemanticEvent>>,
    pub(crate) status: String,
    pub(crate) indexed: usize,
    pub(crate) progress_done: usize,
    pub(crate) progress_total: usize,
    pub(crate) palette_hits: Vec<(String, String, u64, String, f32, String)>,
    pub(crate) last_query: String,
    pub(crate) query_seq: u64,
}
