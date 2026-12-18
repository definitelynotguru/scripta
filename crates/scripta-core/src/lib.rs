//! massCode-compatible local-first vault domain and storage engine.
//!
//! The crate keeps UI-independent behavior behind one deep interface: open a
//! Markdown Vault, mutate domain records, query them, and let the storage
//! engine own frontmatter, folders, inbox, trash, atomic writes, and state.

#![forbid(unsafe_code)]

pub mod move_vault;
pub mod vault_service;
pub mod writetrack;
pub mod community_themes;
pub mod curl_import;
pub mod currency;
pub mod folder_icons;
mod global_picker;
pub mod sse;
#[allow(unused_imports)]
pub use community_themes::CommunityThemes;
pub mod ai;
mod cloud;
pub mod diff;
mod doctor;
pub mod donations;
mod drawings;
pub mod entry_name;
mod error;
pub mod faker_data;
mod formatter;
mod http;
mod http_import;
mod http_ws;
mod i18n;
mod internal_links;
pub mod aws_sigv4;
pub mod oauth2;
pub mod graphql_completion;
pub mod graphql_validate;
pub mod graphql_introspect;
pub mod devtools_extra;
pub mod json_canon;
pub mod json_diff;
pub mod json_generator;
mod license;
pub mod locale_data;
pub mod lorem;
pub mod lorem_words;
mod markdown;
mod math;
mod math_date_data;
mod model;
mod note_editor_commands;
mod note_import;
mod notes;
mod notes_export;
mod notes_graph;
mod notes_inspect;
mod preferences;
mod prompt_history;
mod semantic;
pub mod slugify;
pub mod slugify_charmap;
mod snippet_import;
pub mod terminal_text;
mod vault;
pub mod workspace_ai;

pub use ai::{
    AI_PROVIDERS, AiConversation, AiMessage, AiProfile, AiSettings, AiSettingsStore, AiToolCall,
    StreamOutcome, default_url as ai_default_url, execute_vault_tool, is_local_provider,
    list_models as ai_list_models, provider_label as ai_provider_label,
    stream_chat as ai_stream_chat, stream_chat_anthropic, stream_chat_gemini, stream_chat_provider,
    stream_chat_with_tools, vault_tools_schema,
};
pub use cloud::{
    CloudDownloadQueue, CloudDownloadStatus, CloudProbe, FileAvailability, set_simulation_for_tests,
};
pub use doctor::{
    VaultDoctorConflictGroup, VaultDoctorFingerprint, VaultDoctorItem, VaultDoctorReport,
    VaultDoctorSummary, VaultDoctorWarning, apply_vault_doctor,
    apply_vault_doctor_duplicate_decision, scan_vault_doctor,
};
pub use drawings::{
    DrawingElementKind, DrawingImage, DrawingRecord, DrawingStroke, DrawingsVault,
    drawing_file_viewport, drawing_shape_points, drawing_strokes_svg,
    drawing_strokes_svg_with_background, empty_drawing_content, hachure_segments,
    parse_drawing_images, parse_drawing_strokes, points_center, rotate_point, rotated_points,
    serialize_drawing_strokes,
};
pub use error::{CoreError, Result};
pub use formatter::{
    FormatOutcome, format_code, format_json_native, is_formattable_language, parser_for_language,
};
pub use global_picker::{
    DEFAULT_GLOBAL_PICKER_SHORTCUT, GlobalPickerActionMode, GlobalPickerSettings,
    GlobalPickerUsageEntry, apply_usage_tie_break, load_usage, normalize_shortcut,
    record_snippet_usage, save_usage, usage_rank_score,
};
pub use http::{
    HttpAuth, HttpAwsSigV4Auth, HttpCollectionConfig, HttpCollectionResolution, HttpCollectionScope,
    HttpCookieFields, HttpCookieRecord, HttpEnvironment, HttpFolder, HttpFolderPatch,
    HttpFormDataEntry, HttpHistoryRecord, HttpHistoryRequestSnapshot, HttpHistorySnapshot,
    HttpKeyValue, HttpRequest, HttpRequestPatch, HttpRequestQuery, HttpResponseSnapshot,
    HttpRuntimeAssertion, HttpRuntimeEvaluation, HttpRuntimeExtraction, HttpRuntimeResult,
    HttpSnapshot, HttpVault, SseStreamState, apply_http_collection, build_http_axios_preview,
    build_http_curl_preview, build_http_fetch_preview, build_http_raw_preview,
    build_http_websocket_connect_input, clear_http_cookies, delete_http_cookie_record,
    evaluate_http_runtime, execute_http_request, execute_http_request_streaming,
    execute_http_request_with_cookie_control, execute_http_request_with_cookies,
    graphql_operation_names, graphql_response_state, http_collection_variables,
    http_cookie_header_for_url, http_cookies_enabled, http_h2_hop_for_test,
    interpolate_http_variables, list_http_cookie_records, merge_http_collection_runtime,
    parse_bulk_entries, parse_http_cookie_fields, parse_http_request_markdown,
    read_http_runtime_rules, read_http_runtime_scripts, save_http_cookie_record,
    serialize_bulk_entries, serialize_http_cookie_fields, serialize_http_request_markdown,
    set_http_cookies_enabled, write_http_runtime_rules, write_http_runtime_scripts,
};
pub use http_import::{
    HttpImportEncoding, HttpImportFile, HttpImportKind, HttpImportPreview,
    HttpImportPreviewCollection, HttpImportPreviewEnvironment, HttpImportPreviewRequest,
    HttpImportSummary, apply_http_import, apply_http_import_files, detect_http_import_kind,
    http_import_file_from_bytes, import_bruno_opencollection, import_openapi_document,
    import_postman_collection, preview_http_import, preview_http_import_files,
};
pub use http_ws::{
    HttpWebSocketConnection, HttpWebSocketEvent, WS_MESSAGE_LIMIT, WS_PREVIEW_LIMIT,
    connect_http_websocket, connect_http_websocket_with_headers,
};
pub use i18n::{locale_names, resolve_locale, system_locale, translate, translate_with};
pub use internal_links::{
    InternalLinkLookupItem, InternalLinkMatch, InternalLinkRewrite, InternalLinkTargetKind,
    NoteBacklinkLinker, build_internal_link_markdown, escape_internal_link_part,
    find_internal_links, normalize_internal_link_folder_path, normalize_internal_link_lookup_key,
    promote_bare_backlinks_after_note_create, resolve_internal_link_target,
    rewrite_backlinks_after_folder_update, rewrite_backlinks_after_note_update,
    rewrite_internal_links, split_internal_link_target,
};
pub use license::{LicensePayload, LicenseStore, StoredLicense, verify_license_key};
pub use markdown::{parse_snippet_markdown, serialize_snippet_markdown};
pub use math::{
    MathFormatSettings, MathHighlightKind, MathHighlightToken, MathLineResult, MathNotebook,
    MathSheet, compare_math_sheets, evaluate_math_lines, format_math_output, math_highlight_tokens,
};
pub use model::{
    ContentSortField, ContentSortOrder, Folder, FolderPatch, Fragment, FragmentPatch, Id,
    NewFragment, Snippet, SnippetPatch, SnippetQuery, Tag,
};
pub use note_editor_commands::{
    NoteEditorCommandResult, NoteTableCellContext, NoteTableColumnAlignment,
    note_editor_heading_level, note_table_cell_context, run_note_editor_command,
    run_note_table_command,
};
pub use note_import::{
    NoteImportCandidate, NoteImportFile, NoteImportParseResult, NoteImportPreview,
    NoteImportSummary, apply_obsidian_import, apply_obsidian_import_result,
    parse_obsidian_markdown_files, preview_obsidian_import, preview_obsidian_import_result,
};
pub use notes::{
    Note, NotePatch, NoteQuery, NotesSnapshot, NotesVault, parse_note_markdown,
    serialize_note_markdown,
};
pub use notes_export::{
    NoteExportWarnings, NotesFolderSiteExport, export_notes_folder_site,
    export_notes_folder_site_with_drawings, export_notes_folder_site_with_previews,
    note_export_warnings, note_html_document, note_html_document_with_drawings,
    note_html_document_with_previews, note_mermaid_code_blocks, note_pdf_bytes,
};
pub use notes_graph::{
    NotesGraphBounds, NotesGraphLayoutNode, NotesGraphViewportPadding, NotesGraphViewportTransform,
    notes_graph_bounds, notes_graph_node_radius, notes_graph_reset_viewport_transform,
    notes_graph_viewport_focus_point, notes_graph_viewport_transform, notes_graph_zoom,
};
pub use notes_inspect::{
    NoteAnnotation, NoteExternalLink, NoteOutlineHeading, NoteOutlineMove,
    create_note_outline_move, note_annotations, note_external_links, note_outline,
    remap_collapsed_note_headings,
};
pub use preferences::{AppPreferences, PreferencesStore};
pub use prompt_history::{AI_PROMPT_HISTORY_DEFAULT_LIMIT, PromptHistory};
pub use semantic::{
    CorpusEntry, Embedder, FastEmbedder, ScoredHit, ScoringOptions, SemanticIndex, chunk_text,
    keyword_evidence, keyword_score, meaning_gate, rank_scored,
};
pub use workspace_ai::{
    UndoEntry, WriteOutcome, apply_undo as ai_apply_undo, execute_workspace_write,
    workspace_write_tools_schema,
};

/// Install the aws-lc-rs rustls crypto provider once per process. With both
/// `ring` and `aws-lc-rs` in the dependency tree (ureq 2.x via hf-hub uses
/// ring, ureq 3.x uses aws-lc-rs), rustls cannot pick a default and panics.
pub fn install_crypto_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}
pub use diff::{DiffLine, collapse_context, diff_lines};
pub use snippet_import::{
    SnippetImportContent, SnippetImportFile, SnippetImportParseResult, SnippetImportPreview,
    SnippetImportSource, SnippetImportSummary, apply_snippet_import, apply_snippet_import_result,
    detect_snippet_import_source, fetch_github_gist_import, parse_github_gist_response_json,
    parse_raycast_snippet_files, parse_snippet_import_files, parse_snippetslab_files,
    parse_vscode_snippet_files, preview_snippet_import, preview_snippet_import_result,
};
pub mod http_variable_inspection;
pub use vault::{Vault, VaultSnapshot};
pub mod search_index;
