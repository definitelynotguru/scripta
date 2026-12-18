//! Feature UI state extracted from the State god object.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use rune::*;
use scripta_core::*;

use crate::*;
use crate::http_scripts;

pub(crate) struct NotesUiState {
    pub(crate) import_dialog: Option<NoteImportDialogState>,
    pub(crate) visible: Vec<Note>,
    pub(crate) query: TextEdit,
    pub(crate) editor: TextEdit,
    pub(crate) name_edit: TextEdit,
    pub(crate) library_mode: NoteLibraryMode,
    pub(crate) create_task: bool,
    pub(crate) sort: ContentSortField,
    pub(crate) order: ContentSortOrder,
    pub(crate) editor_mode: NotesEditorMode,
    pub(crate) live_widget_width: f32,
    pub(crate) preview_width: f32,
    pub(crate) mindmap_open: bool,
    pub(crate) mindmap_zoom: f32,
    pub(crate) presentation_open: bool,
    pub(crate) presentation_zoom: f32,
    pub(crate) presentation_laser: bool,
    pub(crate) presentation_pointer: [f32; 2],
    pub(crate) link_picker_open: bool,
    pub(crate) link_picker_index: usize,
    pub(crate) link_hover: Option<(String, [f32; 4])>,
    pub(crate) link_hover_target: Option<(String, [f32; 4])>,
    pub(crate) link_hover_open_deadline: Option<f64>,
    pub(crate) link_hover_close_deadline: Option<f64>,
    pub(crate) link_hover_popup: bool,
    pub(crate) link_primary_modifier: bool,
    pub(crate) inspector_open: bool,
    pub(crate) inspector_tab: String,
    pub(crate) annotation_filter: String,
    pub(crate) properties_edit: TextEdit,
    pub(crate) tag_edit: TextEdit,
    pub(crate) tag_suggestions_open: bool,
    pub(crate) tag_suggestion_index: isize,
    pub(crate) tag_close_deadline: Option<f64>,
    pub(crate) tag_backspace_armed: bool,
    pub(crate) tag_warning_index: Option<usize>,
    pub(crate) link_occurrence_indexes: BTreeMap<String, usize>,
    pub(crate) outline_collapsed: BTreeSet<usize>,
    pub(crate) outline_content: String,
    pub(crate) link_status_filter: String,
    pub(crate) link_space_filter: String,
    pub(crate) inspector_help_open: bool,
    pub(crate) due_button_rect: Option<[f32; 4]>,
    pub(crate) due_month_rect: Option<[f32; 4]>,
    pub(crate) due_year_rect: Option<[f32; 4]>,
    pub(crate) due_calendar_open: bool,
    pub(crate) due_calendar_month: Option<NaiveDate>,
    pub(crate) dirty: bool,
    pub(crate) dirty_deadline: Option<f64>,
    pub(crate) search_deadline: Option<f64>,
    pub(crate) inspector_width: f32,
}
