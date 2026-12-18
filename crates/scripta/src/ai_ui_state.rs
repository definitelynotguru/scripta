//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct AiUiState {
    pub(crate) store: Option<scripta_core::AiSettingsStore>,
    pub(crate) provider_edit: String,
    pub(crate) base_url_edit: TextEdit,
    pub(crate) model_edit: TextEdit,
    pub(crate) api_key_edit: SecretInput,
    pub(crate) instructions_edit: TextEdit,
    pub(crate) models: Vec<String>,
    pub(crate) models_receiver: Option<std::sync::mpsc::Receiver<std::result::Result<Vec<String>, String>>>,
    pub(crate) panel_open: bool,
    pub(crate) input: TextEdit,
    pub(crate) conversation: scripta_core::AiConversation,
    pub(crate) stream_receiver: Option<std::sync::mpsc::Receiver<AiStreamEvent>>,
    pub(crate) write_sender: std::sync::mpsc::Sender<AiWriteRequest>,
    pub(crate) write_receiver: std::sync::mpsc::Receiver<AiWriteRequest>,
    pub(crate) undo_stack: Vec<Vec<scripta_core::UndoEntry>>,
    pub(crate) pending_edit: Option<AiPendingEdit>,
    pub(crate) streaming: bool,
    pub(crate) cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub(crate) status: String,
    pub(crate) prompt_history: scripta_core::PromptHistory,
}
