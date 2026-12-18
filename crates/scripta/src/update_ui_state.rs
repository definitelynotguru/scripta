//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct UpdateUiState {
    pub(crate) receiver: Option<std::sync::mpsc::Receiver<UpdateCheckResult>>,
    pub(crate) result: Option<UpdateCheckResult>,
    pub(crate) download_receiver:
        Option<std::sync::mpsc::Receiver<std::result::Result<String, String>>>,
    pub(crate) download_status: String,
    pub(crate) manual: bool,
    pub(crate) next_check: f64,
}
