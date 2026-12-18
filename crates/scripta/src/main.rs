//! Scripta: a native massCode rewrite with Markdown Vault storage in Rust and a Rune desktop UI.
//! Run with `cargo run -p scripta`; headless proof: `cargo run -p scripta -- --scene demo --snap masscode.png`.

#![forbid(unsafe_code)]

mod api;
mod detached_console;
mod folder_icon_catalog;
mod picker;
use detached_console::{
    append_console_entry, append_console_entry_pending, clear_console_entries, console_entries,
    update_console_entry,
};
mod http_execution;
use http_execution::{execute_http_job, http_runner_result_failed, http_script_runs_succeeded, mcp_execute_http_scripted, HttpExecutionInput, HttpJobResult, HttpRunnerResult};
mod cli;
mod http_scripts;
mod icons;
mod languages;
mod lorem_words;
mod markdown_render;
mod theme;
mod detached_console_ui_state;
use detached_console_ui_state::DetachedConsoleUiState;
mod code_preview_ui_state;
use code_preview_ui_state::CodePreviewUiState;
mod payload_hover_ui_state;
use payload_hover_ui_state::PayloadHoverUiState;
mod snippet_import_ui_state;
use snippet_import_ui_state::SnippetImportUiState;
mod icon_picker_ui_state;
use icon_picker_ui_state::IconPickerUiState;
mod language_picker_ui_state;
use language_picker_ui_state::LanguagePickerUiState;
mod cloud_ui_state;
use cloud_ui_state::CloudUiState;
mod license_ui_state;
use license_ui_state::LicenseUiState;
mod notes_graph_state;
use notes_graph_state::NotesGraphState;
mod code_image_ui_state;
use code_image_ui_state::CodeImageUiState;
mod json_ui_state;
use json_ui_state::JsonUiState;
mod settings_ui_state;
use settings_ui_state::SettingsUiState;
mod nav_ui_state;
use nav_ui_state::NavUiState;
mod fragments_ui_state;
use fragments_ui_state::FragmentsUiState;
mod picker_ui_state;
use picker_ui_state::PickerUiState;
mod tags_ui_state;
use tags_ui_state::TagsUiState;
mod diff_ui_state;
use diff_ui_state::DiffUiState;
mod tools_ui_state;
use tools_ui_state::ToolsUiState;
mod search_ui_state;
use search_ui_state::SearchUiState;
mod palette_ui_state;
use palette_ui_state::PaletteUiState;
mod community_ui_state;
use community_ui_state::CommunityUiState;
mod update_ui_state;
use update_ui_state::UpdateUiState;
mod semantic_ui_state;
use semantic_ui_state::SemanticUiState;
mod math_ui_state;
use math_ui_state::MathUiState;
mod ai_ui_state;
use ai_ui_state::AiUiState;
mod drawings_ui_state;
use drawings_ui_state::DrawingsUiState;
mod notes_ui_state;
use notes_ui_state::NotesUiState;
mod http_ui_state;
use http_ui_state::HttpUiState;
mod misc_actions;
mod palette_actions;
mod devtools_actions;
mod math_actions;
mod settings_actions;
mod semantic_actions;
mod pickers_actions;
mod vault_actions;
mod ai_actions;
mod snippets_actions;
mod drawings_actions;
mod http_actions;
mod notes_actions;
mod nav_actions;
mod menu_actions;
pub(crate) use menu_actions::*;
use menu_actions::{AiPendingEdit, AiStreamEvent, AiWriteRequest, CommunityEvent, SemanticEvent, SemanticJob, UpdateCheckResult, app_menu_items, load_ai_prompt_history, percent_decode, save_ai_prompt_history, spawn_semantic_worker, tr, vault_fingerprint};
mod poll_loop;
use poll_loop::{format_recorded_shortcut, poll, terminal_dimensions};
mod seed_data;
use seed_data::{seed_demo};
mod ai_panel_ui;
use ai_panel_ui::{ai_panel_overlay, toast_overlay};
mod overlays_ui;
use overlays_ui::{command_palette_overlay, confirmation_overlay, cookie_display_fields, drawing_export_dialog_overlay, http_cookie_dialog_overlay, http_history_dialog_overlay, http_import_dialog_overlay, icon_picker_overlay, json_node_dialog_overlay, language_picker_overlay, note_due_calendar_overlay, note_import_dialog_overlay, snippet_import_dialog_overlay, tag_suggestions_overlay};
mod tool_logic;
use tool_logic::{LoremType, format_color_fields, lorem_tool_output, parse_color_any, password_tool_output, transform_tool};
mod devtools_ui;
use devtools_ui::{math_space, tools_space};
mod settings_ui;
use settings_ui::{settings_space};
mod drawings_ui;
use drawings_ui::{drawings_space};
mod http_ui;
use http_ui::{formatted_http_response_body, http_space};
mod note_editor_ui;
use note_editor_ui::{notes_space};
mod notes_detail_ui;
use notes_detail_ui::{mindmap_svg_to_png, mindmap_svg_to_png_scaled, note_inspector, note_inspector_help_overlay, note_link_hover_content, note_link_hover_overlay, note_link_picker_overlay, note_mindmap, note_task_metadata_bar, notes_dashboard, notes_graph_view};
mod note_links;
use note_links::{NoteLinkPickerItem, decode_note_link_text, group_note_external_links, http_folder_path, internal_link_lookup_items, internal_link_markdown_replacement, note_folder_path, note_link_insert_text, note_link_items, note_link_picker_match, note_link_targets, note_link_transform, note_links_inspector_content, outgoing_internal_links, write_shared_asset};
mod notes_ui;
use notes_ui::{NoteLinkItemKind, notes_list, notes_sidebar};
mod editor_chrome;
use editor_chrome::{detail};
mod editor_render;
use editor_render::{code_image_gradient, code_image_view, code_preview_available, code_preview_view, color_hex, editor_description, editor_tags, fragment_tab};
mod syntax_highlight;
use syntax_highlight::{bracket_pair_at, line_col, syntax_spans};
mod snippet_list_ui;
use snippet_list_ui::{snippet_list};
mod sidebar;
use sidebar::{divider_horizontal, divider_vertical, drop_position_line, note_inspector_resize_handle, resize_handle, sidebar, sidebar_row, small_icon_button, space_rail};
use theme::{hsl_to_rgb, hsv_to_rgb, rgb_to_hsl_hsv, apply_community_theme, apply_community_theme_tracked, channel, mc_is_dark, rgb, scripta_config_dir, Mc, MC, APPLIED_COMMUNITY_THEME, EDITOR_TOKEN_OVERRIDE, HIGHLIGHT_GENERATION, MC_IS_DARK};
use markdown_render::{drawing_image_pixels, embedded_note_image_for_source, folder_icon_el, internal_link_pill_spans, markdown_editor_span_styles, markdown_editor_spans, markdown_external_url_at, markdown_live_blocks, markdown_live_image_widget, markdown_live_line_active, markdown_live_mermaid_widget, markdown_live_preview_projection, markdown_live_table_widget, markdown_task_marker_at, percent_decode_path, write_notes_asset_png, MarkdownLiveBlock, MarkdownLiveBlockKind, REMOTE_IMAGE_WAKER};
use markdown_render::emoji_catalog;
mod mcp;
mod typebox;

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::io::Read as _;
use std::io::Write as _;
use std::num::NonZeroU8;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine as _;
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use rune::tok::type_;
use rune::{
    AppSpec, Block, CodeBlockStyle, Color, Cursor, Cx, Drag, DragPayload, El, FileDialogOptions,
    GrowthSpec, Icon, Key, KeyEvent, MenuItem, PayloadHoverPhase, Phase, PillStyle, PopupItem,
    PopupMenu, PopupMenuRequest, RichStyle, ScrollSpec, SecretInput, Shape, Span, TextEdit,
    TextHighlight, Tx, canvas, col, el, icon, row, secret_input, spacer, text, text_input,
};
use rune_highlights::{Highlighter, Lang};
use rune_kit::{
    InputEdit, InputTransform, Kit, Markdown, MarkdownStyle, Menu, MenubarState, PopupList,
    native_menu_bar,
};
use scripta_core::{
    ContentSortField, ContentSortOrder, FolderPatch, FragmentPatch, HttpAuth, HttpHistorySnapshot,
    HttpImportFile, HttpImportPreview, HttpKeyValue, HttpRequest, HttpRequestPatch,
    HttpResponseSnapshot, HttpRuntimeEvaluation, HttpVault, Id, InternalLinkLookupItem,
    InternalLinkMatch, InternalLinkTargetKind, MathFormatSettings, MathHighlightKind, NewFragment,
    Note, NoteBacklinkLinker, NoteImportFile, NoteImportParseResult, NoteImportPreview,
    NoteOutlineMove, NotePatch, NoteQuery, NotesGraphLayoutNode, NotesGraphViewportPadding,
    NotesVault, Snippet, SnippetImportFile, SnippetImportParseResult, SnippetImportPreview,
    SnippetImportSource, SnippetPatch, SnippetQuery, Vault, compare_math_sheets,
    create_note_outline_move, evaluate_http_runtime, evaluate_math_lines,
    execute_http_request_with_cookie_control, export_notes_folder_site_with_previews,
    find_internal_links, format_math_output, math_highlight_tokens,
    normalize_internal_link_lookup_key, notes_graph_node_radius,
    notes_graph_reset_viewport_transform, notes_graph_zoom,
    promote_bare_backlinks_after_note_create, remap_collapsed_note_headings,
    resolve_internal_link_target, rewrite_backlinks_after_folder_update,
    rewrite_backlinks_after_note_update, run_note_editor_command, run_note_table_command,
    split_internal_link_target,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const APP_ID: &str = "dev.scripta.app";
const NOTE_LINK_PREVIEW_OPEN_WAKE: rune::WakeKey = rune::WakeKey::new(0x4e4c_485f_4f50_454e);
const NOTE_LINK_PREVIEW_CLOSE_WAKE: rune::WakeKey = rune::WakeKey::new(0x4e4c_485f_434c_4f53);


fn note_export_diagram_previews<'a>(
    contents: impl Iterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let mut previews = BTreeMap::new();
    for content in contents {
        for code in scripta_core::note_mermaid_code_blocks(content) {
            if previews.contains_key(&code) {
                continue;
            }
            let mut style = rune_mermaid::DiagramStyle::neutral(false).min_scale(0.0);
            style.max_width = 680.0;
            if let Ok(svg) = rune_mermaid::try_render_svg(&code, &style) {
                previews.insert(code, svg);
            }
        }
    }
    previews
}

fn note_folder_scope_ids(notes: &scripta_core::NotesSnapshot, root: Id) -> Vec<Id> {
    let mut scope = vec![root];
    let mut index = 0;
    while index < scope.len() && scope.len() < 512 {
        let current = scope[index];
        for folder in notes
            .folders()
            .iter()
            .filter(|folder| folder.parent_id == Some(current))
        {
            if !scope.contains(&folder.id) {
                scope.push(folder.id);
            }
        }
        index += 1;
    }
    scope
}

fn virgil_font(base: rune::tok::TextStyle) -> rune::tok::TextStyle {
    base.family(rune::tok::Family::Named("Virgil"))
}

fn cached_font_family(family: &str) -> rune::tok::Family {
    static CACHE: LazyLock<Mutex<BTreeMap<String, &'static str>>> =
        LazyLock::new(|| Mutex::new(BTreeMap::new()));
    let family = family.trim();
    if family.is_empty() {
        return rune::tok::Family::Sans;
    }
    let mut cache = CACHE.lock().expect("font family cache");
    if let Some(cached) = cache.get(family) {
        return rune::tok::Family::Named(cached);
    }
    let leaked: &'static str = Box::leak(family.to_string().into_boxed_str());
    cache.insert(family.to_string(), leaked);
    rune::tok::Family::Named(leaked)
}

fn math_editor_spans(source: &str) -> Vec<Span> {
    math_highlight_tokens(source)
        .into_iter()
        .map(|token| {
            let color = match token.kind {
                MathHighlightKind::Variable => rgb(86, 211, 134),
                MathHighlightKind::Builtin => rgb(174, 132, 226),
                MathHighlightKind::Unit => rgb(222, 118, 196),
                MathHighlightKind::Keyword => rgb(128, 116, 154),
            };
            Span::new(token.start, token.end).color(color)
        })
        .collect()
}

fn format_math_total(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.10}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn notes_editor_text_style(preferences: &scripta_core::AppPreferences) -> rune::tok::TextStyle {
    let size = preferences.notes_editor_font_size.max(1.0);
    rune::tok::TextStyle::new(size, 400.0)
        .family(cached_font_family(&preferences.notes_editor_font_family))
        .lh((size * preferences.notes_editor_line_height.max(1.0)).max(size + 1.0))
}

fn code_editor_text_style(preferences: &scripta_core::AppPreferences) -> rune::tok::TextStyle {
    let size = preferences.editor_font_size.max(1.0);
    rune::tok::TextStyle::new(size, 400.0)
        .family(cached_font_family(&preferences.editor_font_family))
        .lh((size * 1.43).max(size + 1.0))
}

/// Rounded-chip spans over authored `[[internal link]]` ranges in live preview, so the
/// replacement labels read as massCode's blue link pills. The caret's own line is skipped:
/// there the raw markdown shows through, as upstream's live preview does.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Space {
    Code,
    Notes,
    Http,
    Math,
    Drawings,
    Tools,
    Settings,
}

/// upstream useNavigationHistory entries: routes capture the notes subroute,
/// entities capture the selection across spaces
#[derive(Clone, Debug, PartialEq)]
enum NavEntry {
    NotesDashboard,
    NotesGraph,
    Snippet(Id),
    Note(Id),
    HttpRequest(Id),
    HttpFolder(Id),
    Drawing(String),
}

/// latest observed y-offset of each tracked entity-list scroll viewport, fed by
/// on_scroll_offset handlers for nav-history UI-state capture
thread_local! {
    static NAV_LIST_SCROLLS: RefCell<BTreeMap<&'static str, f32>> = RefCell::new(BTreeMap::new());
}

pub(crate) fn track_list_scroll(key: &'static str, y: f32) {
    NAV_LIST_SCROLLS.with(|map| {
        map.borrow_mut().insert(key, y);
    });
}

fn list_scroll_y(key: &'static str) -> Option<f32> {
    NAV_LIST_SCROLLS.with(|map| map.borrow().get(key).copied())
}

/// spaces with upstream `{space}.layout.threePanel` panel persistence
fn panel_space_key(space: Space) -> Option<&'static str> {
    match space {
        Space::Code => Some("code"),
        Space::Notes => Some("notes"),
        Space::Http => Some("http"),
        _ => None,
    }
}

fn nav_list_scroll_key(entry: &NavEntry) -> Option<&'static str> {
    match entry {
        NavEntry::Snippet(_) => Some("snippet-rows"),
        NavEntry::Note(_) => Some("note-rows"),
        // upstream route scroll capture: the notes dashboard/graph subroutes
        // restore their own viewport positions on history replay
        NavEntry::NotesDashboard => Some("notes-dashboard-scroll"),
        NavEntry::NotesGraph => Some("notes-graph-scroll"),
        _ => None,
    }
}

/// a history entry plus the list scroll position captured when it was last current,
/// mirroring upstream's per-entry navigation UI-state capture
#[derive(Clone)]
struct NavRecord {
    entry: NavEntry,
    scroll_y: Option<f32>,
}

/// upstream MAX_HISTORY_SIZE
const NAV_HISTORY_SIZE: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum LibraryMode {
    /// upstream state.libraryFilter === undefined — fresh-install default:
    /// no library row active, unfiltered non-deleted set, generic placeholder
    None,
    Inbox,
    Favorites,
    All,
    Trash,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum NoteLibraryMode {
    /// upstream notesState.libraryFilter === undefined — fresh-install default:
    /// no library row active, the list is the unfiltered non-deleted set
    None,
    Inbox,
    Favorites,
    All,
    Trash,
    Tasks,
    Today,
    Upcoming,
    Completed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum NotesView {
    #[default]
    Workspace,
    Dashboard,
    Graph,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum NotesEditorMode {
    Raw,
    #[default]
    LivePreview,
    Preview,
}

impl NotesEditorMode {
    fn label(self) -> &'static str {
        match self {
            Self::Raw => "Raw",
            Self::LivePreview => "Live Preview",
            Self::Preview => "Preview",
        }
    }

    fn editable(self) -> bool {
        !matches!(self, Self::Preview)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpEditorTab {
    Message,
    Params,
    Headers,
    Body,
    Auth,
    Variables,
    Scripts,
    Assertions,
    Description,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpResponseTab {
    Preview,
    Response,
    Cookies,
    History,
    Events,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpResponseSection {
    Tests,
    Body,
    Headers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HttpTableKind {
    Params,
    Headers,
    FormData,
}

#[derive(Clone, Debug)]
struct SnippetDrag(Vec<Id>);

#[derive(Clone, Debug)]
struct FolderDrag(Vec<Id>);

struct HttpRequestDrag(Id);

#[derive(Clone, Debug)]
struct NoteDrag(Vec<Id>);

#[derive(Clone, Debug)]
struct NoteFolderDrag(Vec<Id>);

#[derive(Clone, Debug)]
struct NoteOutlineDrag {
    from: usize,
    content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FolderDropPosition {
    Before,
    After,
    Center,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum LayoutMode {
    #[default]
    AllPanels,
    ListEditor,
    EditorOnly,
}

static WINDOW_SIZE_BITS: AtomicU64 = AtomicU64::new(0);

type SavedPlacementTuple = (
    (i32, i32),
    (u32, u32),
    f64,
    bool,
    bool,
    Option<((i32, i32), (u32, u32))>,
);

static LATEST_PLACEMENT: std::sync::Mutex<Option<SavedPlacementTuple>> =
    std::sync::Mutex::new(None);

fn default_vault_root() -> PathBuf {
    std::env::var_os("MASSCODE_VAULT")
        .map(PathBuf::from)
        .or_else(stored_vault_root)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| {
                PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("scripta")
                    .join("markdown-vault")
            })
        })
        .unwrap_or_else(|| PathBuf::from("masscode-vault"))
}

/// Upstream `storage.vaultPath`: a relocation target chosen in Settings →
/// Storage persists here and the next launch opens the vault there.
fn stored_vault_root() -> Option<PathBuf> {
    let path = std::env::var_os("HOME")
        .map(PathBuf::from)?
        .join(".config/scripta/preferences.json");
    let source = std::fs::read_to_string(path).ok()?;
    let json: serde_json::Value = serde_json::from_str(&source).ok()?;
    let value = json.get("vaultPath")?.as_str()?;
    if value.is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}

fn encode_placement(p: rune::WindowPlacement) -> SavedPlacementTuple {
    (
        p.position,
        p.content_size,
        p.scale,
        p.maximized,
        p.full_screen,
        p.restore,
    )
}

fn decode_placement(s: SavedPlacementTuple) -> rune::WindowPlacement {
    rune::WindowPlacement {
        position: s.0,
        content_size: s.1,
        scale: s.2,
        maximized: s.3,
        full_screen: s.4,
        restore: s.5,
        ..rune::WindowPlacement::default()
    }
}

fn store_window_size(size: (f32, f32)) {
    let bits = ((size.0.to_bits() as u64) << 32) | size.1.to_bits() as u64;
    WINDOW_SIZE_BITS.store(bits, Ordering::Relaxed);
}

fn load_window_size() -> (f32, f32) {
    let bits = WINDOW_SIZE_BITS.load(Ordering::Relaxed);
    (
        f32::from_bits((bits >> 32) as u32),
        f32::from_bits(bits as u32),
    )
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PersistedUi {
    active_space: Option<Space>,
    library_mode: Option<LibraryMode>,
    sidebar_hidden: bool,
    code_layout_mode: Option<LayoutMode>,
    notes_layout_mode: Option<LayoutMode>,
    http_layout_mode: Option<LayoutMode>,
    sidebar_width: Option<f32>,
    list_width: Option<f32>,
    /// upstream `{space}.layout.threePanel`: per-space (sidebar, list) width
    /// pairs keyed by space name; legacy sidebar_width/list_width remain as
    /// the pre-migration fallback
    space_panel_widths: Option<std::collections::BTreeMap<String, (f32, f32)>>,
    window_size: Option<(f32, f32)>,
    /// upstream's windowBounds+isMaximized persistence: the full placement
    /// tuple in rune's SavedPlacement shape (position, content size, scale,
    /// maximized, full screen, restore frame)
    window_placement: Option<(
        (i32, i32),
        (u32, u32),
        f64,
        bool,
        bool,
        Option<((i32, i32), (u32, u32))>,
    )>,
    note_inspector_width: Option<f32>,
    http_devtools_height: Option<f32>,
    selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_note: Option<Id>,
    note_library_mode: Option<NoteLibraryMode>,
    selected_note_folder: Option<Id>,
    selected_note_tag: Option<Id>,
    note_create_task: bool,
    notes_hide_completed_tasks_in_folder: bool,
    note_inspector_open: Option<bool>,
    note_inspector_tab: Option<String>,
    note_editor_mode: Option<NotesEditorMode>,
    notes_view: Option<NotesView>,
    note_sort: Option<ContentSortField>,
    note_order: Option<ContentSortOrder>,
    math_sort: Option<ContentSortField>,
    math_order: Option<ContentSortOrder>,
    http_sort: Option<ContentSortField>,
    http_order: Option<ContentSortOrder>,
    drawing_sort: Option<ContentSortField>,
    drawing_order: Option<ContentSortOrder>,
    selected_http_request: Option<Id>,
    selected_http_folder: Option<Id>,
    selected_drawing: Option<String>,
    drawing_viewports: std::collections::BTreeMap<String, [f32; 3]>,
    fragment_index: usize,
    sort: Option<ContentSortField>,
    order: Option<ContentSortOrder>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ConfirmAction {
    DeleteSnippets(Vec<Id>),
    EmptyTrash,
    DeleteFolder(Id),
    DeleteTag(Id),
    DeleteFragment(Id),
    DeleteNotes(Vec<Id>),
    DeleteNoteFolder(Id),
    CleanupCompletedTasks,
    EmptyNoteTrash,
    DeleteHttpEnvironment(Id),
    DeleteMathSheet(String),
    OverwriteCommunityTheme {
        id: String,
        name: String,
        untracked: bool,
        expected_sha: String,
    },
    UninstallCommunityTheme {
        id: String,
        name: String,
        expected_sha: String,
    },
    MoveVault {
        target: PathBuf,
    },
}

#[derive(Clone, Debug)]
struct HttpWsMessageView {
    outgoing: bool,
    body: String,
    binary: bool,
    bytes: usize,
    truncated: bool,
    time_ms: u64,
}

struct HttpTerminalSession {
    _master: Box<dyn portable_pty::MasterPty>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn std::io::Write + Send>,
    receiver: std::sync::mpsc::Receiver<Vec<u8>>,
    parser: vt100::Parser,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum CommandPaletteTarget {
    Space(Space),
    Snippet(Id),
    Note(Id),
    HttpRequest(Id),
    Drawing(String),
    Tool(usize),
    NewSnippet,
    NewNote,
    NewHttpRequest,
    NewSnippetWithTitle(String),
    NewNoteWithTitle(String),
    NewHttpRequestWithTitle(String),
    NewHttpRequestWithUrl(String),
    NewHttpCollection,
    NewHttpWebSocket,
    NewHttpFolder,
    OpenHttpRunner,
    OpenHttpRequestSettings,
    OpenHttpSettings,
    OpenHttpEnvironments,
    OpenHttpConsole,
    OpenHttpTerminal,
    OpenHttpCookies,
    ImportPostman,
    ImportOpenApi,
    ImportBruno,
    ImportVSCodeSnippets,
    ImportRaycastSnippets,
    ImportSnippetsLab,
    ImportGitHubGist,
    ImportObsidian,
    NewMathSheet,
    MathSortCreated,
    MathSortUpdated,
    MathSortName,
    MathSortAscending,
    MathSortDescending,
    NewDrawing,
    Preferences,
    LayoutAllPanels,
    LayoutListEditor,
    LayoutEditorOnly,
    ToggleCompactList,
}

#[derive(Clone, Debug, Default)]
struct HttpImportDialogState {
    files: Vec<HttpImportFile>,
    preview: HttpImportPreview,
}

#[derive(Clone, Debug)]
struct SnippetImportDialogState {
    source: SnippetImportSource,
    files: Vec<SnippetImportFile>,
    parsed: Option<SnippetImportParseResult>,
    source_selected: bool,
    preview: SnippetImportPreview,
}

#[derive(Clone, Debug, Default)]
struct NoteImportDialogState {
    files: Vec<NoteImportFile>,
    parsed: Option<NoteImportParseResult>,
    preview: NoteImportPreview,
}

impl Default for SnippetImportDialogState {
    fn default() -> Self {
        Self {
            source: SnippetImportSource::VSCode,
            files: Vec::new(),
            parsed: None,
            source_selected: false,
            preview: SnippetImportPreview::default(),
        }
    }
}

#[derive(Clone, Debug)]
struct CommandPaletteResult {
    title: String,
    subtitle: String,
    target: CommandPaletteTarget,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct CommandPaletteHistory {
    recent: Vec<CommandPaletteTarget>,
    usage: BTreeMap<String, u32>,
}

#[derive(Clone, Debug)]
struct TaskCleanupReceiptEntry {
    id: Id,
    folder_id: Option<Id>,
    undone: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastKind {
    Success,
    Error,
    Warning,
    Info,
}
struct Toast {
    id: u64,
    kind: ToastKind,
    message: String,
    expires_at_ms: u64,
    /// Donation toasts are sticky (upstream's `duration: Infinity`) and carry
    /// the support body plus a Support action opening the donate page.
    body: Option<String>,
    action_label: Option<String>,
    action_url: Option<String>,
}
fn app_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn tasks_auto_cleanup_interval_ms(value: &str) -> Option<u64> {
    const DAY_MS: u64 = 24 * 60 * 60 * 1000;
    match value {
        "1d" => Some(DAY_MS),
        "7d" => Some(7 * DAY_MS),
        "30d" => Some(30 * DAY_MS),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IconPickerSpace {
    Code,
    Notes,
    Http,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum IconPickerTab {
    Icons,
    Emoji,
}

struct IconPickerState {
    space: IconPickerSpace,
    folder_id: Id,
    index: usize,
    tab: IconPickerTab,
}

struct GenFieldRow {
    id: usize,
    name: TextEdit,
    type_index: usize,
}

struct State {
    api_root: std::sync::Arc<std::sync::RwLock<PathBuf>>,
    pub(crate) detached_console: DetachedConsoleUiState,
    pub(crate) code_preview: CodePreviewUiState,
    pub(crate) payload_hover: PayloadHoverUiState,
    pub(crate) snippet_import: SnippetImportUiState,
    pub(crate) icon_picker_state: IconPickerUiState,
    pub(crate) language_picker: LanguagePickerUiState,
    pub(crate) cloud: CloudUiState,
    pub(crate) license: LicenseUiState,
    pub(crate) notes_graph: NotesGraphState,
    pub(crate) code_image: CodeImageUiState,
    pub(crate) json: JsonUiState,
    pub(crate) settings: SettingsUiState,
    pub(crate) nav: NavUiState,
    pub(crate) fragments: FragmentsUiState,
    pub(crate) picker: PickerUiState,
    pub(crate) tags: TagsUiState,
    pub(crate) diff: DiffUiState,
    pub(crate) tools: ToolsUiState,
    pub(crate) search: SearchUiState,
    pub(crate) palette: PaletteUiState,
    pub(crate) community: CommunityUiState,
    pub(crate) updates: UpdateUiState,
    pub(crate) semantic: SemanticUiState,
    pub(crate) math_state: MathUiState,
    pub(crate) ai: AiUiState,
    pub(crate) drawing: DrawingsUiState,
    pub(crate) notes: NotesUiState,
    pub(crate) http: HttpUiState,
    root: PathBuf,
    vault_snap: Arc<scripta_core::VaultSnapshot>,
    notes_snap: Arc<scripta_core::NotesSnapshot>,
    image_cache: Option<Arc<rune::ImageCache>>,
    visible: Vec<Snippet>,
    gen_fields: Vec<GenFieldRow>,
    gen_next_id: usize,
    gen_count: TextEdit,
    sponsor_index: usize,
    me: Option<rune::AppHandle<State>>,
    toasts: Vec<Toast>,
    donations: scripta_core::donations::DonationsState,
    next_toast_id: u64,
    icon_picker: Option<IconPickerState>,
    preferences: scripta_core::PreferencesStore,
    api_integration: Arc<Mutex<api::ApiIntegrationConfig>>,
    mcp_config: Arc<Mutex<mcp::McpConfig>>,
    api_bound_port: Option<u16>,
    api_error: Option<String>,
    generated_api_token: String,
    vault_doctor_report: Option<scripta_core::VaultDoctorReport>,
    math: scripta_core::MathNotebook,
    editing_math_sheet: Option<String>,
    drawings: scripta_core::DrawingsVault,
    editing_drawing: Option<String>,
    selected_note: Option<Id>,
    selected_note_ids: Vec<Id>,
    last_selected_note_id: Option<Id>,
    selected_note_folder: Option<Id>,
    selected_note_folders: Vec<Id>,
    last_selected_note_folder: Option<Id>,
    editing_note_folder: Option<Id>,
    selected_note_tag: Option<Id>,
    notes_hide_completed_tasks_in_folder: bool,
    task_cleanup_receipt: Vec<TaskCleanupReceiptEntry>,
    next_task_cleanup_check: f64,
    notes_view: NotesView,
    notes_dashboard_settings_open: bool,
    query: TextEdit,
    editor: TextEdit,
    name_edit: TextEdit,
    description_edit: TextEdit,
    folder_name_edit: TextEdit,
    language_query: TextEdit,
    active_space: Space,
    library_mode: LibraryMode,
    sidebar_hidden: bool,
    code_layout_mode: LayoutMode,
    notes_layout_mode: LayoutMode,
    sidebar_width: f32,
    restore_window_size: Option<(f32, f32)>,
    last_flushed_placement: Option<SavedPlacementTuple>,
    window_size_restored: bool,
    watch_fingerprint: u64,
    watch_next_check: f64,
    list_width: f32,
    /// per-space panel widths, upstream's `{space}.layout.threePanel` keys;
    /// the live sidebar_width/list_width hold the active space's values
    space_panel_widths: std::collections::BTreeMap<&'static str, (f32, f32)>,
    notes_workspace_width: f32,
    selected_folder: Option<Id>,
    selected_folders: Vec<Id>,
    last_selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_snippets: Vec<Id>,
    last_selected_snippet: Option<Id>,
    selected_fragment: Option<Id>,
    editing_fragment: Option<Id>,
    popup_menu: Option<PopupMenuRequest>,
    menubar_state: MenubarState,
    confirm_action: Option<ConfirmAction>,
    editing_folder: Option<Id>,
    folder_expand_deadline: Option<(Id, f64)>,
    show_description: bool,
    dirty: bool,
    dirty_deadline: Option<f64>,
    search_deadline: Option<f64>,
    save_retry_attempts: u32,
    sort: ContentSortField,
    order: ContentSortOrder,
    status: String,
}

fn command_palette_history_path(root: &std::path::Path) -> PathBuf {
    let digest = Sha256::digest(root.to_string_lossy().as_bytes());
    let suffix = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config/scripta")
        .join(format!("command-palette-{suffix}.json"))
}

fn load_command_palette_history(root: &std::path::Path) -> CommandPaletteHistory {
    std::fs::read(command_palette_history_path(root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn command_palette_target_key(target: &CommandPaletteTarget) -> String {
    serde_json::to_string(target).unwrap_or_else(|_| format!("{target:?}"))
}

fn http_palette_folder_path(
    folders: &[scripta_core::HttpFolder],
    folder: &scripta_core::HttpFolder,
) -> String {
    let mut parts = vec![folder.name.clone()];
    let mut parent_id = folder.parent_id;
    while let Some(id) = parent_id {
        let Some(parent) = folders.iter().find(|candidate| candidate.id == id) else {
            break;
        };
        parts.push(parent.name.clone());
        parent_id = parent.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

fn load_persisted_ui(root: &std::path::Path) -> PersistedUi {
    std::fs::read(root.join("code").join(".masscode").join("ui-state.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn http_history_headers_text(headers: &[HttpKeyValue]) -> String {
    headers
        .iter()
        .map(|header| format!("{}: {}", header.key, header.value))
        .collect::<Vec<_>>()
        .join("\n")
}

fn http_history_snapshot_content(request_tab: bool, snapshot: &HttpHistorySnapshot) -> String {
    if request_tab {
        format!(
            "{} {}\n{}\n\n{}",
            snapshot.request.method,
            snapshot.request.url,
            http_history_headers_text(&snapshot.request.headers),
            snapshot.request.body
        )
    } else {
        format!(
            "{}\n{}\n\n{}",
            snapshot
                .response
                .status
                .map_or_else(String::new, |status| status.to_string()),
            http_history_headers_text(&snapshot.response.headers),
            snapshot
                .response
                .error
                .as_deref()
                .unwrap_or(&snapshot.response.body)
        )
    }
}

fn http_wrapped_editor(input: El, wrap_lines: bool) -> El {
    if wrap_lines {
        input.wrap()
    } else {
        input.nowrap()
    }
}

fn collect_http_import_dir(
    root: &std::path::Path,
    current: &std::path::Path,
    root_name: &str,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(current)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            collect_http_import_dir(root, &path, root_name, output)?;
        } else if path.is_file() {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let relative = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            output.push((format!("{root_name}/{relative}"), std::fs::read(&path)?));
        }
    }
    Ok(())
}

fn collect_http_import_path(
    path: &std::path::Path,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    if path.is_dir() {
        let root_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "folder".into());
        collect_http_import_dir(path, path, &root_name, output)
    } else {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "import".into());
        output.push((name, std::fs::read(path)?));
        Ok(())
    }
}

fn collect_note_import_dir(
    root: &std::path::Path,
    current: &std::path::Path,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    let mut entries = std::fs::read_dir(current)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = std::fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            collect_note_import_dir(root, &path, output)?;
        } else if metadata.is_file()
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        {
            let relative = path.strip_prefix(root).unwrap_or(&path);
            let relative = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            output.push((relative, std::fs::read(&path)?));
        }
    }
    Ok(())
}

fn collect_note_import_path(
    path: &std::path::Path,
    output: &mut Vec<(String, Vec<u8>)>,
) -> std::io::Result<()> {
    if path.is_dir() {
        collect_note_import_dir(path, path, output)
    } else if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
    {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "note.md".into());
        output.push((name, std::fs::read(path)?));
        Ok(())
    } else {
        Ok(())
    }
}

fn move_note_outline_section(
    s: &mut State,
    drag: &NoteOutlineDrag,
    target: usize,
    after: bool,
    inside: bool,
    tx: &mut Tx,
) {
    if drag.content != s.notes.editor.text {
        s.status = "Outline drag is stale after note edits".into();
        return;
    }
    let Some((content, anchor)) = create_note_outline_move(
        &s.notes.editor.text,
        &NoteOutlineMove {
            from: drag.from,
            target,
            after,
            inside,
        },
    ) else {
        s.status = "That outline section cannot be moved there".into();
        return;
    };
    s.notes.editor.replace_text_recorded(content);
    s.notes.editor.set_caret(anchor);
    s.mark_note_dirty(tx);
}

impl State {
    fn open() -> Self {
        let (write_sender, write_receiver) = std::sync::mpsc::channel::<AiWriteRequest>();
        let root = default_vault_root();
        let math = scripta_core::MathNotebook::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Math notebook space at {}: {error}",
                root.display()
            )
        });
        let drawings = scripta_core::DrawingsVault::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Drawings space at {}: {error}",
                root.display()
            )
        });
        let drawing_items = drawings.list().unwrap_or_default();
        let preferences = scripta_core::PreferencesStore::open_default()
            .unwrap_or_else(|error| panic!("could not open Scripta preferences: {error}"));
        let preference_snapshot = preferences.preferences().clone();
        let api_integration = Arc::new(Mutex::new(api::ApiIntegrationConfig {
            enabled: preference_snapshot.api_integrations_enabled,
            token_hash: preference_snapshot.api_integrations_token_hash.clone(),
        }));
        let mcp_config = Arc::new(Mutex::new(mcp::McpConfig {
            enabled: preference_snapshot.api_mcp_enabled,
            allow_edits: preference_snapshot.api_mcp_allow_edits,
        }));
        let api_session_token = std::env::var("SCRIPTA_API_TOKEN")
            .ok()
            .map(|token| token.trim().to_string())
            .filter(|token| !token.is_empty())
            .unwrap_or_else(api::generate_session_token);
        let api_port = if (1024..=65535).contains(&preference_snapshot.api_port) {
            preference_snapshot.api_port as u16
        } else {
            4321
        };
        let api_root = std::sync::Arc::new(std::sync::RwLock::new(root.clone()));
        let api_server = api::start_api_server(
            std::sync::Arc::clone(&api_root),
            api_port,
            api_session_token,
            Arc::clone(&api_integration),
            Arc::clone(&mcp_config),
        );
        let persisted = load_persisted_ui(&root);
        let palette_history = load_command_palette_history(&root);
        let mut state = Self {
            detached_console: DetachedConsoleUiState {
            open_count: 0,
            filter: TextEdit::new(""),
            selected: None,
            },
            code_preview: CodePreviewUiState {
            open: false,
            dark: true,
            },
            payload_hover: PayloadHoverUiState {
            folder: None,
            folder_position: FolderDropPosition::Center,
            note_folder_position: FolderDropPosition::Center,
            note_folder: None,
            },
            snippet_import: SnippetImportUiState {
            dialog: None,
            gist_edit: TextEdit::new(""),
            },
            icon_picker_state: IconPickerUiState {
            _query: TextEdit::new(""),
            },
            language_picker: LanguagePickerUiState {
            open: false,
            index: 0,
            },
            cloud: CloudUiState {
            next_check: 2.0,
            last_busy: 0,
            },
            license: LicenseUiState {
            store: scripta_core::LicenseStore::open_default().ok(),
            input: TextEdit::default(),
            feedback: None,
            },
            notes_graph: NotesGraphState {
            pan: [0.0, 0.0],
            pan_start: [0.0, 0.0],
            zoom: 1.0,
            viewport_manipulated: false,
            node_positions: BTreeMap::new(),
            node_drag: None,
            hover: None,
            },
            code_image: CodeImageUiState {
            open: false,
            dark: true,
            background: true,
            gradient: 0,
            width: 620.0,
            },
            json: JsonUiState {
            visualizer_open: false,
            visualizer_zoom: 1.0,
            visualizer_pan: [0.0, 0.0],
            visualizer_pan_start: [0.0, 0.0],
            visualizer_interactive: false,
            node_positions: std::collections::HashMap::new(),
            drag_node: None,
            node_dialog: None,
            node_dialog_edit: TextEdit::new(""),
            },
            settings: SettingsUiState {
            section: 0,
            http_timeout_edit: TextEdit::new(
                preference_snapshot.http_timeout_ms.to_string(),
            ),
            http_redirects_edit: TextEdit::new(
                preference_snapshot.http_max_redirects.to_string(),
            ),
            editor_font_size_edit: TextEdit::new(
                preference_snapshot.editor_font_size.to_string(),
            ),
            editor_font_family_edit: TextEdit::new(
                preference_snapshot.editor_font_family.clone(),
            ),
            editor_tab_size_edit: TextEdit::new(
                preference_snapshot.editor_tab_size.to_string(),
            ),
            api_port_edit: TextEdit::new(preference_snapshot.api_port.to_string()),
            notes_font_size_edit: TextEdit::new(
                preference_snapshot.notes_editor_font_size.to_string(),
            ),
            notes_font_family_edit: TextEdit::new(
                preference_snapshot.notes_editor_font_family.clone(),
            ),
            notes_code_font_family_edit: TextEdit::new(
                preference_snapshot.notes_editor_code_font_family.clone(),
            ),
            notes_indent_size_edit: TextEdit::new(
                preference_snapshot.notes_editor_indent_size.to_string(),
            ),
            return_space: Space::Code,
            },
            nav: NavUiState {
            entries: Vec::new(),
            cursor: 0,
            },
            fragments: FragmentsUiState {
            label_edit: TextEdit::new(""),
            language_edit: TextEdit::new(""),
            index: persisted.fragment_index,
            },
            picker: PickerUiState {
            shortcut_edit: TextEdit::new(
                &scripta_core::PreferencesStore::open_default()
                    .map(|store| store.preferences().global_picker_shortcut.clone())
                    .unwrap_or_else(|_| scripta_core::DEFAULT_GLOBAL_PICKER_SHORTCUT.to_string()),
            ),
            shortcut_recording: false,
            shortcut_invalid: false,
            },
            tags: TagsUiState {
            edit: TextEdit::new(""),
            input_focused: false,
            suggestions_open: false,
            close_deadline: None,
            backspace_armed: false,
            },
            diff: DiffUiState {
            nodes: Vec::new(),
            expanded: BTreeMap::new(),
            filter_added: false,
            filter_removed: false,
            filter_modified: false,
            error: String::new(),
            },
            tools: ToolsUiState {
                html_decode: false,
            selected: 0,
            input: TextEdit::new(""),
            secret_input: TextEdit::new(""),
            output: TextEdit::new(""),
            password_length: TextEdit::new("12"),
            password_numbers: true,
            password_symbols: true,
            password_uppercase: true,
            password_lowercase: true,
            lorem_count: TextEdit::new("10"),
            lorem_type: 1,
            unicode_decode: false,
            ascii_decode: false,
            base64_decode: false,
            url_decode: false,
            color_hex: TextEdit::new(""),
            color_rgb: TextEdit::new(""),
            color_hsl: TextEdit::new(""),
            color_hsv: TextEdit::new(""),
            color_syncing: false,
            },
            search: SearchUiState {
            open: false,
            query: TextEdit::new(""),
            matches: Vec::new(),
            index: None,
            },
            palette: PaletteUiState {
            open: false,
            query: TextEdit::new(""),
            index: 0,
            recent: palette_history.recent,
            usage: palette_history.usage,
            focus_pending: false,
            },
            community: CommunityUiState {
            receiver: None,
            registry: Vec::new(),
            registry_status: String::new(),
            search: TextEdit::new(""),
            filter: 0,
            installed: Vec::new(),
            error: String::new(),
            },
            updates: UpdateUiState {
            receiver: None,
            result: None,
            download_receiver: None,
            download_status: String::new(),
            manual: false,
            next_check: 5.0,
            },
            semantic: SemanticUiState {
            sender: None,
            event_receiver: None,
            status: "off".into(),
            indexed: 0,
            progress_done: 0,
            progress_total: 0,
            palette_hits: Vec::new(),
            last_query: String::new(),
            query_seq: 0,
            },
            math_state: MathUiState {
            editor: TextEdit::new(""),
            search_edit: TextEdit::new(""),
            name_edit: TextEdit::new(""),
            dirty: false,
            dirty_deadline: None,
            total_visible: true,
            sort: persisted.math_sort.unwrap_or(ContentSortField::CreatedAt),
            order: persisted.math_order.unwrap_or(ContentSortOrder::Desc),
            },
            ai: AiUiState {
            store: None,
            provider_edit: String::new(),
            base_url_edit: TextEdit::new(""),
            model_edit: TextEdit::new(""),
            api_key_edit: SecretInput::empty(),
            instructions_edit: TextEdit::new(""),
            models: Vec::new(),
            models_receiver: None,
            panel_open: false,
            input: TextEdit::new(""),
            conversation: scripta_core::AiConversation::default(),
            stream_receiver: None,
            write_sender: write_sender,
            write_receiver: write_receiver,
            undo_stack: Vec::new(),
            pending_edit: None,
            streaming: false,
            cancel: None,
            status: String::new(),
            prompt_history: scripta_core::PromptHistory::new(load_ai_prompt_history()),
            },
            drawing: DrawingsUiState {
                items: drawing_items,
            query: TextEdit::new(""),
            export_open: false,
            export_png: true,
            export_scale: 2,
            export_background: true,
            sort: persisted
                .drawing_sort
                .unwrap_or(ContentSortField::CreatedAt),
            order: persisted.drawing_order.unwrap_or(ContentSortOrder::Desc),
            selected: None,
            name_edit: TextEdit::new(""),
            strokes: Vec::new(),
            images: Vec::new(),
            current: Vec::new(),
            tool: scripta_core::DrawingElementKind::Freedraw,
            shape_start: None,
            eraser: false,
            text_input: TextEdit::new(""),
            text_position: None,
            selecting: false,
            selected_stroke: None,
            stroke_color: "#ececf1".into(),
            fill_color: "transparent".into(),
            selected_image: None,
            resize_corner: None,
            rotate_grab: None,
            editing_text_stroke: None,
            text_edit_candidate: None,
            move_last: None,
            zoom: 1.0,
            pan: [0.0, 0.0],
            viewports: persisted.drawing_viewports.clone(),
            viewport_dirty_deadline: None,
            last_flushed_view: (1.0, [0.0, 0.0]),
            pan_last: None,
            undo: Vec::new(),
            redo: Vec::new(),
            dirty: false,
            dirty_deadline: None,
            },
            notes: NotesUiState {
                tag_edit: TextEdit::new(""),
                tag_suggestions_open: false,
                tag_close_deadline: None,
                tag_backspace_armed: false,
            import_dialog: None,
            visible: Vec::new(),
            query: TextEdit::new(""),
            editor: TextEdit::new(""),
            name_edit: TextEdit::new(""),
            library_mode: NoteLibraryMode::None,
            create_task: false,
            sort: ContentSortField::CreatedAt,
            order: ContentSortOrder::Desc,
            editor_mode: persisted.note_editor_mode.unwrap_or_default(),
            live_widget_width: 680.0,
            preview_width: 680.0,
            mindmap_open: false,
            mindmap_zoom: 1.0,
            presentation_open: false,
            presentation_zoom: 1.2,
            presentation_laser: false,
            presentation_pointer: [0.0, 0.0],
            link_picker_open: false,
            link_picker_index: 0,
            link_hover: None,
            link_hover_target: None,
            link_hover_open_deadline: None,
            link_hover_close_deadline: None,
            link_hover_popup: false,
            link_primary_modifier: false,
            inspector_open: false,
            inspector_tab: "links".into(),
            annotation_filter: "all".into(),
            properties_edit: TextEdit::new(""),
            tag_suggestion_index: -1,
            tag_warning_index: None,
            link_occurrence_indexes: BTreeMap::new(),
            outline_collapsed: BTreeSet::new(),
            outline_content: String::new(),
            link_status_filter: "all".into(),
            link_space_filter: "all".into(),
            inspector_help_open: false,
            due_button_rect: None,
            due_month_rect: None,
            due_year_rect: None,
            due_calendar_open: false,
            due_calendar_month: None,
            dirty: false,
            dirty_deadline: None,
            search_deadline: None,
            inspector_width: 300.0,
            },
            http: HttpUiState {
                auth_oauth_grant_type_edit: TextEdit::new("client_credentials"),
                auth_oauth_redirect_uri_edit: TextEdit::new(""),
                auth_oauth_token_url_edit: TextEdit::new(""),
                auth_oauth_client_id_edit: TextEdit::new(""),
                auth_oauth_client_secret_edit: TextEdit::new(""),
                auth_oauth_scope_edit: TextEdit::new(""),
                auth_oauth_audience_edit: TextEdit::new(""),
                auth_oauth_client_auth_edit: TextEdit::new(""),
                auth_oauth_header_prefix_edit: TextEdit::new(""),
                auth_oauth_token_variable_edit: TextEdit::new(""),
                auth_aws_access_key_edit: TextEdit::new(""),
                auth_aws_secret_key_edit: TextEdit::new(""),
                auth_aws_region_edit: TextEdit::new(""),
                auth_aws_service_edit: TextEdit::new(""),
                auth_aws_session_token_edit: TextEdit::new(""),
            snap: Arc::new(scripta_core::HttpSnapshot {
                folders: Vec::new(),
                requests: Vec::new(),
                environments: Vec::new(),
                active_environment_id: None,
                session_variables: std::collections::BTreeMap::new(),
            }),
            selected: None,
            selected_folder: None,
            rename_target: None,
            rename_edit: TextEdit::new(""),
            last_row_click: None,
            folder_panel_open: false,
            inspector_open: false,
            inspector_query: TextEdit::new(""),
            collection_config_edit: TextEdit::new(""),
            collection_tab: 0,
            collection_doc_edit: TextEdit::new(""),
            collection_dirty: false,
            collection_dirty_deadline: None,
            library_mode: LibraryMode::All,
            trash_open: false,
            query: TextEdit::new(""),
            name_edit: TextEdit::new(""),
            url_edit: TextEdit::new(""),
            body_edit: TextEdit::new(""),
            graphql_query_edit: TextEdit::new(""),
            graphql_variables_edit: TextEdit::new("{}"),
            graphql_operation_edit: TextEdit::new(""),
            graphql_raw_invalid: false,
            description_edit: TextEdit::new(""),
            body_type: "none".into(),
            auth_kind: "none".into(),
            auth_token_edit: TextEdit::new(""),
            auth_username_edit: TextEdit::new(""),
            auth_password_edit: TextEdit::new(""),
            auth_key_edit: TextEdit::new(""),
            auth_value_edit: TextEdit::new(""),
            auth_location_query: false,
            pre_script_edit: TextEdit::new(""),
            post_script_edit: TextEdit::new(""),
            script_post_phase: false,
            script_trusted: false,
            script_results: Vec::new(),
            transport_timeout_edit: TextEdit::new(""),
            transport_max_response_edit: TextEdit::new(""),
            transport_max_redirects_edit: TextEdit::new(""),
            transport_follow_redirects: 0,
            transport_skip_certificate_verification: 0,
            transport_encode_url: 0,
            transport_protocol_version: 0,
            transport_follow_original_method: 0,
            transport_follow_authorization_header: 0,
            transport_remove_referer_header: 0,
            env_name_edit: TextEdit::new(""),
            env_key_edits: Vec::new(),
            env_value_edits: Vec::new(),
            env_secret: Vec::new(),
            env_secret_edits: Vec::new(),
            form_key_edits: Vec::new(),
            form_value_edits: Vec::new(),
            form_enabled: Vec::new(),
            form_file: Vec::new(),
            extraction_name_edits: Vec::new(),
            extraction_source: Vec::new(),
            extraction_path_edits: Vec::new(),
            assertion_name_edits: Vec::new(),
            assertion_source: Vec::new(),
            assertion_path_edits: Vec::new(),
            assertion_operator: Vec::new(),
            assertion_expected_edits: Vec::new(),
            bulk_edit_kind: None,
            bulk_edit: TextEdit::new(""),
            param_description_edits: Vec::new(),
            header_description_edits: Vec::new(),
            form_description_edits: Vec::new(),
            param_key_edits: Vec::new(),
            param_value_edits: Vec::new(),
            header_key_edits: Vec::new(),
            header_value_edits: Vec::new(),
            param_enabled: Vec::new(),
            header_enabled: Vec::new(),
            editor_scratch: TextEdit::new(""),
            editor_tab: HttpEditorTab::Params,
            response_tab: HttpResponseTab::Preview,
            response_section: HttpResponseSection::Body,
            preview_interpolate: true,
            response: None,
            response_body_edit: TextEdit::new(""),
            history_dialog: None,
            history_dialog_request_tab: false,
            history_dialog_edit: TextEdit::new(""),
            response_duration_ms: None,
            response_size_bytes: None,
            runtime_evaluation: None,
            response_receiver: None,
            oauth_pkce_receiver: None,
            graphql_introspect_receiver: None,
            graphql_schema: None,
            graphql_completion: None,
            graphql_schema_error: None,
            graphql_schema_open: false,
            graphql_schema_selected_type: None,
            cancel: None,
            sse: None,
            sse_format_json: true,
            sse_auto_scroll: true,
            sse_switched: false,
            runner_receiver: None,
            devtools_open: false,
            devtools_tab: 0,
            console_selected: None,
            pending_console_entry: None,
            console_filter: TextEdit::new(""),
            devtools_height: 190.0,
            dock_maximized: false,
            terminal: None,
            terminal_input: TextEdit::new(""),
            cookie_dialog_open: false,
            cookie_query: TextEdit::new(""),
            cookie_edit_index: None,
            cookie_editing_cell: None,
            cookie_cell_edit: TextEdit::new(""),
            cookie_raw_edit: TextEdit::new(""),
            cookie_raw_mode: false,
            cookie_name_edit: TextEdit::new(""),
            cookie_value_edit: TextEdit::new(""),
            cookie_domain_edit: TextEdit::new(""),
            cookie_path_edit: TextEdit::new(""),
            cookie_expires_edit: TextEdit::new(""),
            cookie_max_age: String::new(),
            cookie_secure: false,
            cookie_http_only: false,
            cookie_host_only: true,
            cookie_extra: Vec::new(),
            cookie_error: None,
            import_dialog: None,
            runner_cancel: None,
            runner_prepared_folder: None,
            runner_prepared: Vec::new(),
            runner_context: None,
            runner_total: 0,
            runner_continue_on_failure: false,
            runner_results: Vec::new(),
            ws_connection: None,
            ws_request_id: None,
            ws_state: "closed".into(),
            ws_close_code: None,
            ws_error: None,
            ws_messages: Vec::new(),
            ws_dropped: 0,
            ws_environment_key: None,
            ws_vault_root: None,
            dirty: false,
            dirty_deadline: None,
            search_deadline: None,
            sort: persisted.http_sort.unwrap_or(ContentSortField::CreatedAt),
            order: persisted.http_order.unwrap_or(ContentSortOrder::Desc),
            layout_mode: persisted.http_layout_mode.unwrap_or_default(),
            },
            api_root,
            root,
            vault_snap: Arc::new(scripta_core::VaultSnapshot {
                folders: Vec::new(),
                snippets: Vec::new(),
                tags: Vec::new(),
            }),
            notes_snap: Arc::new(scripta_core::NotesSnapshot {
                folders: Vec::new(),
                notes: Vec::new(),
                tags: Vec::new(),
            }),
            image_cache: None,
            visible: Vec::new(),
            gen_fields: vec![
                GenFieldRow {
                    id: 1,
                    name: TextEdit::new("id"),
                    type_index: 1,
                },
                GenFieldRow {
                    id: 2,
                    name: TextEdit::new("firstName"),
                    type_index: 2,
                },
                GenFieldRow {
                    id: 3,
                    name: TextEdit::new("lastName"),
                    type_index: 3,
                },
                GenFieldRow {
                    id: 4,
                    name: TextEdit::new("email"),
                    type_index: 7,
                },
            ],
            gen_next_id: 5,
            gen_count: TextEdit::new("10"),
            sponsor_index: usize::MAX,
            me: None,
            toasts: Vec::new(),
            donations: scripta_core::donations::DonationsState::load(),
            next_toast_id: 1,
            icon_picker: None,
            preferences,
            api_integration,
            mcp_config: Arc::clone(&mcp_config),
            api_bound_port: api_server.bound_port,
            api_error: api_server.error,
            generated_api_token: String::new(),
            vault_doctor_report: None,
            math,
            editing_math_sheet: None,
            drawings,
            editing_drawing: None,
            selected_note: None,
            selected_note_ids: Vec::new(),
            last_selected_note_id: None,
            selected_note_folder: None,
            selected_note_folders: Vec::new(),
            last_selected_note_folder: None,
            editing_note_folder: None,
            selected_note_tag: None,
            notes_hide_completed_tasks_in_folder: false,
            task_cleanup_receipt: Vec::new(),
            next_task_cleanup_check: 0.0,
            notes_view: NotesView::Workspace,
            notes_dashboard_settings_open: false,
            query: TextEdit::new(""),
            editor: TextEdit::new(""),
            name_edit: TextEdit::new(""),
            description_edit: TextEdit::new(""),
            folder_name_edit: TextEdit::new(""),
            language_query: TextEdit::new(""),
            active_space: Space::Code,
            library_mode: LibraryMode::None,
            sidebar_hidden: false,
            code_layout_mode: persisted
                .code_layout_mode
                .unwrap_or(if persisted.sidebar_hidden {
                    LayoutMode::EditorOnly
                } else {
                    LayoutMode::AllPanels
                }),
            notes_layout_mode: persisted.notes_layout_mode.unwrap_or_default(),
            sidebar_width: 200.0,
            restore_window_size: None,
            last_flushed_placement: None,
            window_size_restored: false,
            watch_fingerprint: 0,
            watch_next_check: 0.0,
            list_width: 300.0,
            space_panel_widths: std::collections::BTreeMap::new(),
            notes_workspace_width: 1180.0,
            selected_folder: None,
            selected_folders: Vec::new(),
            last_selected_folder: None,
            selected_tag: None,
            selected_snippet: None,
            selected_snippets: Vec::new(),
            last_selected_snippet: None,
            selected_fragment: None,
            editing_fragment: None,
            popup_menu: None,
            menubar_state: MenubarState::default(),
            confirm_action: None,
            editing_folder: None,
            folder_expand_deadline: None,
            show_description: preference_snapshot.show_snippet_descriptions,
            dirty: false,
            dirty_deadline: None,
            search_deadline: None,
            save_retry_attempts: 0,
            sort: persisted.sort.unwrap_or(ContentSortField::CreatedAt),
            order: persisted.order.unwrap_or(ContentSortOrder::Desc),
            status: "Ready".into(),
        };
        {
            let history_limit = state
                .preferences
                .preferences()
                .http_history_limit;
            let _ = state.service().with_http(|v| {
                v.set_history_limit(history_limit);
                Ok(())
            });
        }
        if let Some(space) = persisted.active_space {
            state.active_space = space;
        }
        if let Some(mode) = persisted.library_mode {
            state.library_mode = mode;
        }
        state.sidebar_hidden = persisted.sidebar_hidden;
        if persisted.window_placement.is_none()
            && let Some(size) = persisted.window_size
        {
            state.restore_window_size = Some(size);
        }
        state.watch_fingerprint = vault_fingerprint(&state.root);
        state.refresh_installed_themes();
        let persisted_theme = state.preferences.preferences().community_theme.clone();
        if !persisted_theme.is_empty() {
            apply_community_theme_tracked(Some(&persisted_theme));
        }
        if state.preferences.preferences().semantic_search_enabled {
            state.semantic_start();
        }
        if let Some(width) = persisted.sidebar_width {
            state.sidebar_width = width.clamp(160.0, 420.0);
        }
        if let Some(width) = persisted.list_width {
            state.list_width = width.clamp(220.0, 520.0);
        }
        if let Some(widths) = persisted.space_panel_widths {
            state.space_panel_widths = widths
                .iter()
                .filter_map(|(space, pair)| {
                    let key: &'static str = match space.as_str() {
                        "code" => "code",
                        "notes" => "notes",
                        "http" => "http",
                        _ => return None,
                    };
                    Some((key, *pair))
                })
                .collect();
            if let Some(pair) = panel_space_key(state.active_space)
                .and_then(|key| state.space_panel_widths.get(key))
            {
                state.sidebar_width = pair.0.clamp(160.0, 420.0);
                state.list_width = pair.1.clamp(220.0, 520.0);
            }
        }
        if let Some(width) = persisted.note_inspector_width {
            state.notes.inspector_width = width.max(240.0);
        }
        if let Some(height) = persisted.http_devtools_height {
            state.http.devtools_height = height.clamp(120.0, 480.0);
        }
        state.selected_folder = persisted
            .selected_folder
            .filter(|id| state.vault_snap.folders().iter().any(|folder| folder.id == *id));
        state.selected_folders = state.selected_folder.into_iter().collect();
        state.last_selected_folder = state.selected_folder;
        state.selected_tag = persisted
            .selected_tag
            .filter(|id| state.vault_snap.tags().iter().any(|tag| tag.id == *id));
        state.selected_snippet = persisted.selected_snippet.filter(|id| {
            state
                .vault_snap
                .snippets()
                .iter()
                .any(|snippet| snippet.id == *id)
        });
        state.selected_snippets = state.selected_snippet.into_iter().collect();
        state.last_selected_snippet = state.selected_snippet;
        if let Some(mode) = persisted.note_library_mode {
            state.notes.library_mode = mode;
        }
        // upstream store.app `notes.route`: the notes rail icon restores the
        // last active notes subroute (workspace/dashboard/graph)
        if let Some(view) = persisted.notes_view {
            state.notes_view = view;
        }
        state.notes.create_task = persisted.note_create_task;
        state.notes_hide_completed_tasks_in_folder = persisted.notes_hide_completed_tasks_in_folder;
        state.notes.inspector_open = persisted.note_inspector_open.unwrap_or(false);
        state.notes.inspector_tab = persisted
            .note_inspector_tab
            .filter(|tab| matches!(tab.as_str(), "outline" | "links" | "annotations"))
            .unwrap_or_else(|| "links".into());
        state.notes.sort = persisted.note_sort.unwrap_or(ContentSortField::CreatedAt);
        state.notes.order = persisted.note_order.unwrap_or(ContentSortOrder::Desc);
        state.selected_note_folder = persisted
            .selected_note_folder
            .filter(|id| state.notes_snap.folders().iter().any(|folder| folder.id == *id));
        state.selected_note_tag = persisted
            .selected_note_tag
            .filter(|id| state.notes_snap.tags().iter().any(|tag| tag.id == *id));
        state.selected_note = persisted
            .selected_note
            .filter(|id| state.notes_snap.notes().iter().any(|note| note.id == *id));
        state.selected_note_ids = state.selected_note.into_iter().collect();
        state.last_selected_note_id = state.selected_note;
        state.http.selected_folder = persisted
            .selected_http_folder
            .filter(|id| state.http.snap.folders().iter().any(|folder| folder.id == *id));
        state.http.selected = persisted.selected_http_request.filter(|id| {
            state
                .http.snap
                .requests()
                .iter()
                .any(|request| request.id == *id)
        });
        state.load_http_editor();
        state.load_http_environment_editor();
        {
            // mirror massCode's currency service: resolve fiat+crypto rates in
            // the background, publish them to the math evaluator, and wake a
            // frame so open sheets re-render with live conversions.
            let root = state.root.clone();
            std::thread::spawn(move || {
                if let Some(cache) = scripta_core::currency::resolve_currency_rates(&root) {
                    scripta_core::currency::set_active_currency_rates(cache.rates);
                    if let Some(waker) = REMOTE_IMAGE_WAKER
                        .lock()
                        .expect("remote image waker")
                        .as_ref()
                    {
                        waker();
                    }
                }
            });
        }
        state.load_math_editor();
        state.drawing.selected = persisted
            .selected_drawing
            .filter(|id| state.drawing.items.iter().any(|drawing| drawing.id == *id));
        if state.drawing.selected.is_none() {
            state.drawing.selected = state
                .drawing.items
                .first()
                .map(|drawing| drawing.id.clone());
        }
        state.load_drawing();
        state.refresh_visible();
        state.refresh_note_visible();
        state.load_note_editor();
        state.load_editor_from_selection();
        state
    }

    fn ui_state_path(&self) -> PathBuf {
        self.root
            .join("code")
            .join(".masscode")
            .join("ui-state.json")
    }

    fn persist_ui(&self) {
        let path = self.ui_state_path();
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let persisted = PersistedUi {
            active_space: Some(self.active_space),
            library_mode: Some(self.library_mode),
            sidebar_hidden: self.sidebar_hidden,
            code_layout_mode: Some(self.code_layout_mode),
            notes_layout_mode: Some(self.notes_layout_mode),
            http_layout_mode: Some(self.http.layout_mode),
            sidebar_width: Some(self.sidebar_width),
            list_width: Some(self.list_width),
            space_panel_widths: Some({
                let mut widths: std::collections::BTreeMap<String, (f32, f32)> = self
                    .space_panel_widths
                    .iter()
                    .map(|(space, pair)| (space.to_string(), *pair))
                    .collect();
                if let Some(key) = panel_space_key(self.active_space) {
                    widths.insert(key.to_string(), (self.sidebar_width, self.list_width));
                }
                widths
            }),
            window_size: Some(load_window_size()),
            window_placement: LATEST_PLACEMENT
                .lock()
                .ok()
                .and_then(|placement| *placement),
            note_inspector_width: Some(self.notes.inspector_width),
            http_devtools_height: Some(self.http.devtools_height),
            selected_folder: self.selected_folder,
            selected_tag: self.selected_tag,
            selected_snippet: self.selected_snippet,
            selected_note: self.selected_note,
            note_library_mode: Some(self.notes.library_mode),
            selected_note_folder: self.selected_note_folder,
            selected_note_tag: self.selected_note_tag,
            note_create_task: self.notes.create_task,
            notes_hide_completed_tasks_in_folder: self.notes_hide_completed_tasks_in_folder,
            note_inspector_open: Some(self.notes.inspector_open),
            note_inspector_tab: Some(self.notes.inspector_tab.clone()),
            note_editor_mode: Some(self.notes.editor_mode),
            notes_view: Some(self.notes_view),
            note_sort: Some(self.notes.sort),
            note_order: Some(self.notes.order),
            math_sort: Some(self.math_state.sort),
            math_order: Some(self.math_state.order),
            http_sort: Some(self.http.sort),
            http_order: Some(self.http.order),
            drawing_sort: Some(self.drawing.sort),
            drawing_order: Some(self.drawing.order),
            selected_http_request: self.http.selected,
            selected_http_folder: self.http.selected_folder,
            selected_drawing: self.drawing.selected.clone(),
            drawing_viewports: self.drawing.viewports.clone(),
            fragment_index: self.fragments.index,
            sort: Some(self.sort),
            order: Some(self.order),
        };
        if let Ok(json) = serde_json::to_vec_pretty(&persisted) {
            let temporary = path.with_extension("json.tmp");
            if std::fs::write(&temporary, json).is_ok() {
                let _ = std::fs::rename(temporary, path);
            }
        }
    }

    /// The canonical vault service for this root — the same instance the
    /// REST and MCP servers use. Panics mirror the vault-open behavior at
    /// startup: a vault that cannot scan is fatal everywhere.
    fn service(&self) -> Arc<scripta_core::vault_service::VaultService> {
        scripta_core::vault_service::shared_vault_service(&self.root)
            .unwrap_or_else(|error| panic!("could not open shared vault service: {error}"))
    }

    /// Service access for the snippet vault with snapshot republication:
    /// writes through the service bump the write epoch, and any read of
    /// snapshot state in the same tick must see them, so every funnelled
    /// access ends by refreshing snapshots. The refresh is an epoch check —
    /// cheap when the access did not write.
    fn svc_vault<T>(
        &mut self,
        action: impl FnOnce(&mut Vault) -> scripta_core::Result<T>,
    ) -> scripta_core::Result<T> {
        let service = self.service();
        let result = service.with_vault(action);
        self.refresh_snapshots();
        result
    }

    /// Pull fresh copy-on-read snapshots. Cheap per frame: each snapshot is
    /// an Arc clone unless the service write epoch advanced since the last
    /// publication, in which case one deep clone rebuilds it.
    fn refresh_snapshots(&mut self) {
        let service = self.service();
        self.vault_snap = service.vault_snapshot();
        self.notes_snap = service.notes_snapshot();
        self.http.snap = service.http_snapshot();
    }

    fn navigate_deep_link(&mut self, url: &str, tx: &mut Tx) {
        let Some(rest) = url.strip_prefix("masscode://") else {
            self.status = format!("Ignored external link {url}");
            return;
        };
        let (host, query) = rest.split_once('?').unwrap_or((rest, ""));
        if host == "oauth/callback" {
            if scripta_core::oauth2::deliver_deep_link_callback(query) {
                self.status = "Authorization received".into();
            }
            return;
        }
        if host == "activate" {
            self.status = "Supporter licensing is not ported yet".into();
            return;
        }
        if host == "drawing" {
            let drawing = rest.strip_prefix("drawing/").unwrap_or("");
            let drawing = drawing.split('?').next().unwrap_or("");
            if !drawing.is_empty() {
                self.select_space(Space::Drawings);
                self.drawing.selected = Some(percent_decode(drawing));
                self.persist_ui();
            }
            return;
        }
        let params: Vec<(&str, &str)> = query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .collect();
        let param = |name: &str| {
            params
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        if let Some(snippet_id) = param("snippetId").and_then(|value| value.parse::<Id>().ok()) {
            if self.vault_snap.snippet(snippet_id).is_some() {
                self.select_space(Space::Code);
                self.library_mode = LibraryMode::All;
                self.query.replace_text(String::new());
                if let Some(folder_id) =
                    param("folderId").and_then(|value| value.parse::<Id>().ok())
                    && self
                        .vault_snap
                        .folders()
                        .iter()
                        .any(|folder| folder.id == folder_id)
                {
                    self.selected_folder = Some(folder_id);
                } else {
                    self.selected_folder = None;
                }
                self.select_snippet(snippet_id);
                self.persist_ui();
            } else {
                self.status = format!("Deep link snippet {snippet_id} does not exist");
            }
            return;
        }
        if let Some(note_id) = param("noteId").and_then(|value| value.parse::<Id>().ok()) {
            if self.notes_snap.note(note_id).is_some() {
                self.select_space(Space::Notes);
                self.notes.library_mode = NoteLibraryMode::All;
                self.notes.query.replace_text(String::new());
                self.select_note(note_id);
                self.persist_ui();
            } else {
                self.status = format!("Deep link note {note_id} does not exist");
            }
            return;
        }
        if let Some(request_id) = param("httpRequestId").and_then(|value| value.parse::<Id>().ok())
        {
            if self.http.snap.request(request_id).is_some() {
                self.select_space(Space::Http);
                self.http.library_mode = LibraryMode::All;
                self.select_http_request(request_id);
                self.persist_ui();
            } else {
                self.status = format!("Deep link HTTP request {request_id} does not exist");
            }
            return;
        }
        self.status = format!("Unsupported deep link {url}");
        let _ = tx;
    }

    fn select_space(&mut self, space: Space) {
        if !self.flush_dirty_guarded() {
            self.status = "Unsaved changes: save is failing, staying in this space".into();
            return;
        }
        if !self.flush_note_dirty_guarded() {
            self.status = "Unsaved note changes: save is failing, staying in this space".into();
            return;
        }
        if self.http.dirty {
            self.save_http_current();
        }
        // upstream per-space layout persistence: stash the outgoing space's
        // panel widths and restore the incoming space's saved pair
        if let Some(outgoing) = panel_space_key(self.active_space) {
            self.space_panel_widths
                .insert(outgoing, (self.sidebar_width, self.list_width));
        }
        self.active_space = space;
        if let Some(incoming) = panel_space_key(space)
            && let Some(pair) = self.space_panel_widths.get(incoming).copied()
        {
            self.sidebar_width = pair.0.clamp(160.0, 420.0);
            self.list_width = pair.1.clamp(220.0, 520.0);
        }
        if space == Space::Drawings {
            // upstream useDrawings init: entering the space reloads the list and
            // normalizes the active selection before anything renders
            self.refresh_drawings();
        }
        if space == Space::Notes {
            // upstream notes restore: entering the space with no valid selection
            // opens the first visible note rather than the empty placeholder
            self.refresh_note_visible();
            self.select_first_note_if_selection_missing();
        }
        self.persist_ui();
    }

    fn active_layout_mode(&self) -> LayoutMode {
        match self.active_space {
            Space::Code => self.code_layout_mode,
            Space::Notes => self.notes_layout_mode,
            Space::Http => self.http.layout_mode,
            _ => LayoutMode::AllPanels,
        }
    }

    fn set_layout_mode(&mut self, mode: LayoutMode) {
        match self.active_space {
            Space::Code => self.code_layout_mode = mode,
            Space::Notes => self.notes_layout_mode = mode,
            Space::Http => self.http.layout_mode = mode,
            _ => return,
        }
        self.sidebar_hidden = mode != LayoutMode::AllPanels;
        self.status = format!(
            "Layout: {}",
            match mode {
                LayoutMode::AllPanels => "all panels",
                LayoutMode::ListEditor => "list + editor",
                LayoutMode::EditorOnly => "editor only",
            }
        );
        self.persist_ui();
    }

    fn cycle_preferred_preview_format(&mut self) {
        let current = self.preferences.preferences().http_preview_format.clone();
        let next = match current.as_str() {
            "http" => "curl",
            "curl" => "fetch",
            "fetch" => "axios",
            _ => "http",
        };
        self.update_preferences(move |preferences| {
            preferences.http_preview_format = next.into();
        });
    }

    fn refresh_currency_rates(&mut self, crypto_only: bool) {
        let root = self.root.clone();
        std::thread::spawn(move || {
            if let Some(cache) = scripta_core::currency::refresh_currency_rates(&root, crypto_only)
            {
                scripta_core::currency::set_active_currency_rates(cache.rates);
                if let Some(waker) = REMOTE_IMAGE_WAKER
                    .lock()
                    .expect("remote image waker")
                    .as_ref()
                {
                    waker();
                }
            }
        });
    }

    fn sync_color_fields(&mut self, source: usize) {
        if self.tools.color_syncing {
            return;
        }
        let text = match source {
            0 => self.tools.color_hex.text.clone(),
            1 => self.tools.color_rgb.text.clone(),
            2 => self.tools.color_hsl.text.clone(),
            _ => self.tools.color_hsv.text.clone(),
        };
        let Some((r, g, b, a)) = parse_color_any(&text) else {
            return;
        };
        self.tools.color_syncing = true;
        let (hex, rgb, hsl, hsv) = format_color_fields(r, g, b, a);
        if source != 0 {
            self.tools.color_hex.replace_text(hex);
        }
        if source != 1 {
            self.tools.color_rgb.replace_text(rgb);
        }
        if source != 2 {
            self.tools.color_hsl.replace_text(hsl);
        }
        if source != 3 {
            self.tools.color_hsv.replace_text(hsv);
        }
        self.tools.color_syncing = false;
        self.run_tool();
    }
}


/// state through every helper — refreshed whenever preferences load or change.
thread_local! {
    static DATE_FORMAT_PREFS: RefCell<(String, String)> = RefCell::new(("locale".into(), "en_US".into()));
}

fn sync_date_format_prefs(s: &State) {
    let prefs = s.preferences.preferences();
    let stored = prefs.localization_locale.clone();
    let locale = scripta_core::resolve_locale(if stored.is_empty() {
        None
    } else {
        Some(stored.as_str())
    })
    .to_string();
    DATE_FORMAT_PREFS.with(|cache| {
        *cache.borrow_mut() = (prefs.date_format.clone(), locale);
    });
}

fn format_date(ms: u64) -> String {
    DATE_FORMAT_PREFS.with(|cache| {
        let (format, locale) = cache.borrow().clone();
        format_date_with(ms, &format, &locale)
    })
}

/// massCode `useDateFormat`: appearance.dateFormat is one of the five upstream
/// formats; 'locale' formats through the localization locale — en-US-style
/// locales render M/D/YYYY unpadded, everything else DD.MM.YYYY-style padded,
/// matching Intl.DateTimeFormat numeric output for the locales massCode ships.
fn format_date_with(ms: u64, format: &str, locale: &str) -> String {
    let Some(date) = Local.timestamp_millis_opt(ms as i64).single() else {
        return "-".into();
    };
    match format {
        "MM/dd/yyyy" => date.format("%m/%d/%Y").to_string(),
        "dd/MM/yyyy" => date.format("%d/%m/%Y").to_string(),
        "yyyy-MM-dd" => date.format("%Y-%m-%d").to_string(),
        "dd.MM.yyyy" => date.format("%d.%m.%Y").to_string(),
        _ => {
            if locale.starts_with("en_US") || locale.starts_with("en-US") {
                date.format("%-m/%-d/%Y").to_string()
            } else {
                date.format("%d.%m.%Y").to_string()
            }
        }
    }
}

fn space_placeholder(space: Space) -> El {
    let (title, description) = match space {
        Space::Code => ("Code", "Snippet workspace"),
        Space::Notes => ("Notes", "Markdown notes workspace"),
        Space::Http => ("HTTP", "HTTP client workspace"),
        Space::Math => ("Math", "Calculation notebook workspace"),
        Space::Drawings => ("Drawings", "Drawing workspace"),
        Space::Tools => ("Tools", "Developer tools workspace"),
        Space::Settings => ("Settings", "Application preferences"),
    };
    col()
        .key("space-placeholder")
        .w(0.0)
        .grow(1.0)
        .h_full()
        .center()
        .gap(8.0)
        .fill(MC.editor)
        .child(text(title).font(type_::TITLE).color(MC.text_strong))
        .child(
            text(format!("{description} is being ported."))
                .font(type_::BODY)
                .color(MC.muted),
        )
}

const DEV_TOOLS: &[&str] = &[
    "Case Converter",
    "Text to Unicode",
    "Text to ASCII Binary",
    "Line Break Normalizer",
    "Base64 Encoder / Decoder",
    "JSON to YAML",
    "JSON to TOML",
    "JSON to XML",
    "Color Converter",
    "Hash Generator",
    "HMAC Generator",
    "Password Generator",
    "UUID Generator",
    "URL Parser",
    "URL Encoder / Decoder",
    "Slugify",
    "JSON Generator",
    "Lorem Ipsum Generator",
    "JSON Diff",
    "Text Diff",
    "Cron Expression Parser",
    "Timestamp Converter",
    "JSON Formatter",
    "JWT Decoder",
    "RegEx Tester",
    "HTML Entities",
];

const DEV_TOOL_DESCRIPTIONS: &[&str] = &[
    "Transform text to different cases",
    "Convert text to Unicode and vice versa",
    "Convert text to ASCII binary and vice versa",
    "Remove hard line wraps and normalize pasted terminal text",
    "Encode or decode text to Base64",
    "Convert JSON to YAML and vice versa",
    "Convert JSON to TOML and vice versa",
    "Convert JSON to XML and vice versa",
    "Convert color between different formats",
    "Generate hashes from text",
    "Generate hash-based message authentication code (HMAC) composed of a key and a message",
    "Generate a secure password",
    "Generate a universal unique identifier (UUID)",
    "Parse a URL into its components",
    "Encode or decode URL",
    "Convert text to a URL-friendly slug",
    "Generate placeholder text",
    "Generate random JSON data with various field types",
    "Compare and visualize differences between two JSON documents",
    "Compare two plain text blocks side by side or inline",
    "Explain cron expressions in plain English and preview upcoming runs",
    "Convert Unix timestamps and ISO/date strings across Local, UTC, and relative time",
    "Format, minify, sort keys, escape, or unescape JSON payloads",
    "Decode JWT header, payload, signature, and timestamp claims locally",
    "Test regular expressions with live match highlighting and capture groups",
    "Encode or decode HTML character entities",
];
fn view(s: &State, cx: &mut Cx<State>) -> El {
    sync_date_format_prefs(s);
    store_window_size(cx.window_size());
    let system_dark = cx.system_dark();
    let theme_pref = s.preferences.preferences().theme.clone();
    MC_IS_DARK.store(
        match theme_pref.as_str() {
            "light" => false,
            "dark" => true,
            _ => system_dark,
        },
        Ordering::Relaxed,
    );
    // massCode system-theme slots: while following the system, the light /
    // dark slot picks which community theme applies for the current mode,
    // reconciled to the built-in palette when the slot no longer names an
    // installed theme of the matching type. Outside system mode the forced
    // community theme applies as before.
    let desired_override: Option<String> = if theme_pref == "auto" {
        let slot = if system_dark {
            s.preferences.preferences().dark_theme.clone()
        } else {
            s.preferences.preferences().light_theme.clone()
        };
        let wanted_type = if system_dark { "dark" } else { "light" };
        if !slot.is_empty()
            && s.community.installed
                .iter()
                .any(|(id, _, theme_type)| *id == slot && theme_type == wanted_type)
        {
            Some(slot)
        } else {
            None
        }
    } else {
        let forced = s.preferences.preferences().community_theme.clone();
        if forced.is_empty() {
            None
        } else {
            Some(forced)
        }
    };
    {
        let applied = APPLIED_COMMUNITY_THEME.lock().unwrap().clone();
        if applied != desired_override {
            apply_community_theme_tracked(desired_override.as_deref());
        }
    }
    let content = if s.active_space == Space::Notes {
        notes_space(s)
    } else if s.active_space == Space::Http {
        http_space(s)
    } else if s.active_space == Space::Math {
        math_space(s)
    } else if s.active_space == Space::Drawings {
        drawings_space(s)
    } else if s.active_space == Space::Tools {
        tools_space(s)
    } else if s.active_space == Space::Settings {
        settings_space(s)
    } else if s.active_space == Space::Code {
        let mut space = row().key("code-space").w_full().grow(1.0).min_h(0.0);
        if s.code_layout_mode == LayoutMode::AllPanels {
            space = space
                .child(sidebar(s))
                .child(resize_handle("sidebar-resize", true));
        }
        if s.code_layout_mode != LayoutMode::EditorOnly {
            space = space
                .child(snippet_list(s))
                .child(resize_handle("list-resize", false));
        }
        space.child(detail(s))
    } else {
        row()
            .key("unported-space")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(space_placeholder(s.active_space))
    };

    // upstream: preferences is a full-window route — the space rail hides
    let mut frame_inner = row()
        .key("app")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.app_bg);
    if s.active_space != Space::Settings {
        frame_inner = frame_inner
            .child(space_rail(s))
            .child(divider_vertical("rail-divider"));
    }
    let frame_inner = frame_inner.child(content);

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let mut overlays = Vec::new();
    let (window_width, window_height) = cx.window_size();
    let items = app_menu_items(s);
    let menu_row = native_menu_bar(
        "scripta-menubar",
        &items,
        &s.menubar_state,
        |s: &mut State| &mut s.menubar_state,
        cx,
        &KIT,
        &mut overlays,
    );
    let frame = if let Some(menu_row) = menu_row {
        col()
            .key("app-frame")
            .w_full()
            .h_full()
            .fill(MC.app_bg)
            .child(menu_row)
            .child(frame_inner)
    } else {
        col()
            .key("app-frame")
            .w_full()
            .h_full()
            .fill(MC.app_bg)
            .child(frame_inner)
    };
    if let Some(suggestions) = tag_suggestions_overlay(s) {
        overlays.push(suggestions);
    }
    if let Some(node) = json_node_dialog_overlay(s, window_width, window_height) {
        overlays.push(node);
    }
    if let Some(picker) = language_picker_overlay(s, window_height) {
        overlays.push(picker);
    }
    if let Some(help) = note_inspector_help_overlay(s, window_width, window_height) {
        overlays.push(help);
    }
    if let Some(calendar) = note_due_calendar_overlay(s, window_width, window_height) {
        overlays.push(calendar);
    }
    if let Some(import) = note_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(import) = snippet_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(import) = http_import_dialog_overlay(s, window_width, window_height) {
        overlays.push(import);
    }
    if let Some(ai_panel) = ai_panel_overlay(s, window_width, window_height) {
        overlays.push(ai_panel);
    }
    if let Some(cookies) = http_cookie_dialog_overlay(s, window_width, window_height) {
        overlays.push(cookies);
    }
    if let Some(export) = drawing_export_dialog_overlay(s, window_width, window_height) {
        overlays.push(export);
    }
    if let Some(history) = http_history_dialog_overlay(s, window_width, window_height) {
        overlays.push(history);
    }
    if let Some(palette) = command_palette_overlay(s, window_width, window_height) {
        overlays.push(palette);
    }
    if let Some(picker) = icon_picker_overlay(s, window_width, window_height) {
        overlays.push(picker);
    }
    if let Some(confirmation) = confirmation_overlay(s, window_width, window_height) {
        overlays.push(confirmation);
    }
    if let Some(toasts) = toast_overlay(s, window_width, window_height) {
        overlays.push(toasts);
    }
    // upstream codemirror-graphql completion popup: anchored to the editor caret,
    // floating above the content while typing continues in the editor
    if s.active_space == Space::Http {
        if let Some(session) = &s.http.graphql_completion {
            if let Some(caret) = cx.caret("http-graphql-query-editor") {
                let items: Vec<rune_kit::PopupItem> = session
                    .candidates
                    .iter()
                    .take(50)
                    .map(|candidate| {
                        let item = rune_kit::PopupItem::new(
                            format!("gc-{}", candidate.name),
                            candidate.name.clone(),
                        );
                        if candidate.type_display.is_empty() {
                            item
                        } else {
                            item.description(candidate.type_display.clone())
                        }
                    })
                    .collect();
                let mut list = PopupList::<State>::new("graphql-completion", "http-graphql-query-editor")
                    .open(true)
                    .width(320.0)
                    .max_height(240.0)
                    .active(Some(session.selected.min(items.len().saturating_sub(1))))
                    .items(items)
                    .on_choose(|s: &mut State, id, tx: &mut Tx| {
                        if let Some(name) = id.strip_prefix("gc-") {
                            let name = name.to_string();
                            if let Some(session) = s.http.graphql_completion.as_mut() {
                                if let Some(index) =
                                    session.candidates.iter().position(|c| c.name == name)
                                {
                                    session.selected = index;
                                }
                            }
                            crate::http_actions::accept_graphql_completion(s, tx);
                        }
                    })
                    .on_close(|s: &mut State| {
                        s.http.graphql_completion = None;
                    });
                list = list.anchored_rect([caret[0], caret[1], caret[2], caret[3]], rune::Side::Bottom, rune::Align::Start, 2.0);
                list.build(&KIT, &mut overlays);
            }
        }
    }

    if let Some(request) = &s.popup_menu {
        let _ = Menu::from_popup_menu(
            "masscode-popup-menu",
            request,
            |s: &mut State, picked, tx: &mut Tx| {
                s.popup_menu = None;
                tx.resolve_popup_menu(picked);
            },
        )
        .build(&KIT, &mut overlays);
    }
    rune_kit::root(frame, overlays).on_paste_content(|s: &mut State, content, tx: &mut Tx| {
        s.paste_drawing_image(content, tx);
    })
}



fn note_link_modifiers(s: &mut State, mods: rune::Mods, tx: &mut Tx) {
    let primary = mods.cmd;
    if primary == s.notes.link_primary_modifier {
        return;
    }
    s.notes.link_primary_modifier = primary;
    if primary {
        let can_open = s
            .notes.link_hover_target
            .as_ref()
            .is_some_and(|(url, _)| note_link_hover_content(s, url).is_some());
        if can_open {
            s.schedule_note_link_preview_open(tx.clock(), tx);
        }
    } else {
        s.dismiss_note_link_preview(tx);
    }
}


fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if std::env::var_os("SCRIPTA_KEY_DEBUG").is_some() {
        eprintln!("winkey: {:?}", ev.key);
    }
    // Shortcut recording captures every key before any other handling, exactly
    // like upstream's recorder button keydown: Escape cancels, bare modifiers
    // keep recording, valid combos apply.
    if s.picker.shortcut_recording {
        if ev.key == Key::Escape {
            s.picker.shortcut_recording = false;
            s.picker.shortcut_invalid = false;
            return true;
        }
        if matches!(ev.key, Key::Modifier { .. }) {
            return true;
        }
        if let Some(recorded) = format_recorded_shortcut(ev) {
            if let Some(normalized) = scripta_core::normalize_shortcut(&recorded) {
                s.update_preferences(move |preferences| {
                    preferences.global_picker_shortcut = normalized.clone();
                });
                s.picker.shortcut_edit.replace_text(recorded);
                s.picker.shortcut_invalid = false;
                s.picker.shortcut_recording = false;
            } else {
                s.picker.shortcut_invalid = true;
            }
        } else {
            s.picker.shortcut_invalid = true;
        }
        return true;
    }
    // upstream registers ctrl+alt+c on the console owner window to open the
    // detached console
    if ev.mods.cmd
        && ev.mods.alt
        && !ev.mods.shift
        && match &ev.key {
            Key::Command(ch) => ch.eq_ignore_ascii_case(&'c'),
            Key::Text(text) => text.eq_ignore_ascii_case("c"),
            _ => false,
        }
    {
        open_detached_console(s);
        return true;
    }
    if s.palette.open {
        let len = s.command_palette_results().len();
        match ev.key {
            Key::Escape => {
                s.close_command_palette(tx);
                return true;
            }
            Key::Down if len > 0 => {
                s.move_command_palette_selection(1);
                return true;
            }
            Key::Up if len > 0 => {
                s.move_command_palette_selection(-1);
                return true;
            }
            Key::Enter if len > 0 => {
                let index = s.palette.index.min(len - 1);
                s.execute_command_palette_index(index, tx);
                return true;
            }
            _ => {}
        }
    }
    if s.confirm_action.is_some() {
        match ev.key {
            Key::Escape => {
                s.confirm_action = None;
                return true;
            }
            Key::Enter => {
                s.run_confirmed_action();
                return true;
            }
            _ => return true,
        }
    }
    if s.notes.link_picker_open && s.active_space == Space::Notes {
        let item_count = s
            .note_link_picker_state()
            .map_or(0, |(_, items)| items.len());
        match ev.key {
            Key::Escape => {
                s.notes.link_picker_open = false;
                return true;
            }
            Key::Down if item_count > 0 => {
                s.notes.link_picker_index = (s.notes.link_picker_index + 1) % item_count;
                return true;
            }
            Key::Up if item_count > 0 => {
                s.notes.link_picker_index = if s.notes.link_picker_index == 0 {
                    item_count - 1
                } else {
                    s.notes.link_picker_index - 1
                };
                return true;
            }
            Key::Enter if item_count > 0 => {
                let index = s.notes.link_picker_index.min(item_count - 1);
                s.choose_note_link_picker_item(index, tx);
                return true;
            }
            _ => {}
        }
    }
    if s.notes.presentation_open && s.active_space == Space::Notes {
        match ev.key {
            Key::Left => {
                s.presentation_step(-1);
                return true;
            }
            Key::Right => {
                s.presentation_step(1);
                return true;
            }
            Key::Escape => {
                s.notes.presentation_open = false;
                return true;
            }
            Key::Command('l') => {
                s.notes.presentation_laser = !s.notes.presentation_laser;
                return true;
            }
            _ => {}
        }
    }
    match ev.key {
        Key::Command('k') | Key::Command('p') => {
            s.open_command_palette(tx);
            true
        }
        Key::Command('f') => {
            if ev.mods.shift {
                tx.focus("search", true);
            } else {
                s.open_content_search(tx);
            }
            true
        }
        Key::Command('s') => {
            s.save_current();
            true
        }
        Key::Command('n') => {
            if s.active_space == Space::Notes {
                s.new_note();
                tx.focus("note-title", true);
            } else {
                s.new_snippet();
                tx.focus("snippet-name", true);
            }
            true
        }
        Key::Command('t') if s.active_space == Space::Notes => {
            s.new_task();
            tx.focus("note-title", true);
            true
        }
        Key::Command('r') => {
            s.reload();
            true
        }
        Key::Command('b') => {
            s.toggle_primary_sidebar();
            true
        }
        Key::Delete => {
            s.toggle_trash();
            true
        }
        _ => false,
    }
}

// upstream `spaces:http:console:detach`. Shared-window experiment: reopening
// after close fails with a reused key on X11 — testing unique keys per open.
fn open_detached_console(s: &mut State) {
    if let Some(me) = &s.me {
        s.detached_console.open_count += 1;
        let key = format!("detached-console-{}", s.detached_console.open_count);
        let spec = rune::SharedWindowSpec::new(
            key,
            "Console",
            (1000.0, 650.0),
            detached_console::shared_console_view,
        );
        me.open_shared_window(spec);
    }
}

fn close_request(s: &mut State, _: &mut Tx) -> rune::CloseResponse {
    if s.dirty {
        s.save_current();
    }
    if s.dirty {
        rune::CloseResponse::Defer
    } else {
        rune::CloseResponse::Close
    }
}

fn setup(s: &mut State, waker: rune::Waker) {
    *REMOTE_IMAGE_WAKER.lock().expect("remote image waker") = Some(waker.clone());
    s.image_cache = Some(Arc::new(rune::ImageCache::new(waker)));
}

fn quit_request(s: &mut State, _: &mut Tx) -> rune::QuitResponse {
    // Upstream flushes pending snippet and note updates on leave (massCode
    // #1029); deferring until both save paths report clean covers the same
    // transient-failure race.
    if s.dirty {
        s.save_current();
    }
    if s.notes.dirty {
        s.save_note_current();
    }
    if s.dirty || s.notes.dirty {
        rune::QuitResponse::Defer
    } else {
        rune::QuitResponse::Quit
    }
}

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    // upstream v6.5.0 ships a stdio-to-loopback MCP bridge package so MCP
    // clients (Claude Desktop et al) can reach the vault. scripta can do
    // strictly better: the JSON-RPC core is transport-independent, so
    // `--mcp-stdio` serves MCP on stdio in-process — no HTTP hop, no port
    // configuration, no bridge process.
    let args: Vec<String> = std::env::args().collect();
    // upstream v6.5.0 @masscode/cli: `scripta http run <collection> --vault …`
    if args.len() >= 3 && args[1] == "http" && args[2] == "run" {
        std::process::exit(cli::run_http_cli(&args[3..]));
    }
    if let Some(position) = args.iter().position(|arg| arg == "--mcp-stdio") {
        let root = args
            .get(position + 1)
            .filter(|candidate| !candidate.starts_with("--"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(default_vault_root);
        mcp::serve_stdio(&root);
        return;
    }
    for family in rune::text::add_font(include_bytes!("../assets/Virgil-Regular.woff2").to_vec()) {
        eprintln!("scripta: registered drawing font family {family}");
    }
    rune::set_app_id(APP_ID);
    rune::url_schemes(["masscode"]);
    let scripted = std::env::args().any(|arg| {
        arg == "--script" || arg == "--snap" || arg == "--tree" || arg.starts_with("--script=")
    });
    if !scripted && !rune::single_instance(APP_ID) {
        return;
    }
    rune::run_windows(move |_displays| {
        let main_app = rune::App::new(AppSpec::<State> {
            scenes: &[("demo", seed_demo)],
            setup: Some(setup),
            poll: Some(poll),
            on_key: Some(on_key),
            ..AppSpec::new("Scripta", (1180.0, 760.0), State::open, view)
        })
        .app_menu_title("Scripta")
        .on_modifiers(note_link_modifiers)
        .on_popup_menu(|s: &mut State, request, _: &mut Tx| {
            s.popup_menu = Some(request);
        })
        .on_open_url(|s: &mut State, url: &str, tx: &mut Tx| {
            s.navigate_deep_link(url, tx);
        })
        .on_close_request(close_request)
        .on_quit_request(quit_request)
        // upstream's windowBounds+isMaximized persistence: moves/resizes and
        // maximized state record continuously and flush through persist_ui.
        .on_placement(
            |_: &mut State, placement: rune::WindowPlacement, _: &mut Tx| {
                if let Ok(mut slot) = LATEST_PLACEMENT.lock() {
                    *slot = Some(encode_placement(placement));
                }
                false
            },
        );
        let main_handle = main_app.handle();
        let main_app = main_app.init(move || {
            let mut state = State::open();
            state.me = Some(main_handle);
            state
        });
        let main_app = if scripted {
            main_app
        } else {
            let persisted = load_persisted_ui(&default_vault_root());
            if let Some(saved) = persisted.window_placement {
                // rune validates the frame against live displays, upstream's
                // off-screen correction
                main_app.window_placement(decode_placement(saved))
            } else {
                main_app
            }
        };

        let picker_spec = AppSpec::<picker::PickerState> {
            // Multi-window launches apply `--scene` to every window: the picker
            // reloads the vault on each show, so the shared demo scene is a no-op here.
            scenes: &[("demo", |_| {})],
            on_key: Some(picker::picker_on_key),
            poll: Some(picker::picker_poll),
            ..AppSpec::new(
                "Picker",
                (picker::PICKER_WIDTH_F32, picker::PICKER_HEIGHT_F32),
                || unreachable!(),
                picker::picker_view,
            )
        };
        let picker_builder = rune::App::new(picker_spec).windowless();
        let picker_handle = picker_builder.handle();
        let picker_builder = picker_builder
            .init(move || {
                let mut state = picker::PickerState::new();
                state.me = Some(picker_handle);
                state.apply_hotkey_prefs();
                state
            })
            // massCode hides the panel on blur — but blur only exists after
            // focus; a window that never gained focus (focus-follows WM
            // timing, or no WM at all) must not close on its initial
            // unfocused state.
            .on_focus(|s, focused, _tx| {
                if focused {
                    s.ever_focused = true;
                    s.blurred_since = None;
                } else if s.ever_focused {
                    s.blurred_since = Some(app_now_ms());
                }
            });
        let picker_options = rune::WindowOptions::default()
            .visible(false)
            .borderless(true)
            .transparent(std::env::var_os("SCRIPTA_PICKER_OPAQUE").is_none())
            .resizable(false)
            .always_on_top(true);
        let windows: Vec<rune::AnyWindowSpec> = vec![
            rune::WindowSpec::from_app("main", main_app).into(),
            rune::WindowSpec::from_app("picker", picker_builder)
                .options(picker_options)
                .into(),
        ];
        windows
    });
}
