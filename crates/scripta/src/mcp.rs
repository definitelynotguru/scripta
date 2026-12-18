//! MCP (Model Context Protocol) server compatible with massCode's `/mcp` surface.
//!
//! Implements the streamable-HTTP JSON-RPC subset massCode exposes: `initialize`,
//! `ping`, `tools/list` and `tools/call` over POST, with integration-token auth,
//! origin validation and the 2 MiB request limit. Sessionless: GET returns 405
//! per the MCP streamable-HTTP specification for servers without SSE streams.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use scripta_core::json_canon::{canonical_json, canonical_sha256};
use scripta_core::{
    FragmentPatch, HttpRequest, HttpVault, InternalLinkLookupItem, NotePatch, NotesVault,
    SnippetPatch, Vault, find_internal_links, resolve_internal_link_target,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tiny_http::Method;

use crate::api::{ApiIntegrationConfig, error_response, json_response};

const CONTENT_LIMIT: usize = 256 * 1024;
const RESULT_LIMIT: usize = 2 * 1024 * 1024;
const REQUEST_LIMIT: usize = 2 * 1024 * 1024;

pub struct McpConfig {
    pub enabled: bool,
    pub allow_edits: bool,
}


fn failure(code: &str, message: &str, retryable: bool, extra: Value) -> Value {
    let mut payload = json!({ "code": code, "message": message, "retryable": retryable });
    if let (Some(target), Value::Object(extra)) = (payload.as_object_mut(), extra) {
        for (key, value) in extra {
            target.insert(key, value);
        }
    }
    json!({
        "isError": true,
        "content": [{ "type": "text", "text": payload.to_string() }],
    })
}

fn tool_result(value: Value) -> Value {
    let text = value.to_string();
    if text.len() > RESULT_LIMIT {
        return failure(
            "CONTENT_TOO_LARGE",
            "Result JSON exceeds the 2 MiB limit.",
            false,
            json!({}),
        );
    }
    json!({ "content": [{ "type": "text", "text": text }] })
}

/// upstream `nameConflictFailure` verbatim: per-type message with the folder
/// name resolved live (null/Inbox for root), extras carry folderId+folderName.
fn item_name_conflict_failure(
    item_type: &str,
    name: &str,
    folder_id: Option<u64>,
    folder_name: Option<&str>,
) -> Value {
    failure(
        "NAME_CONFLICT",
        &format!(
            "A {item_type} named \"{name}\" already exists in {}.",
            folder_name.unwrap_or("Inbox")
        ),
        false,
        json!({ "folderId": folder_id, "folderName": folder_name }),
    )
}

fn storage_failure(code: &str) -> Value {
    match code {
        "CONTENT_TOO_LARGE" => failure(
            "CONTENT_TOO_LARGE",
            "Combined item content exceeds the 256 KiB UTF-8 limit.",
            false,
            json!({}),
        ),
        "HTTP_REQUEST_NOT_FOUND" | "NOTE_NOT_FOUND" | "SNIPPET_NOT_FOUND" => {
            failure("NOT_FOUND", "Item not found.", false, json!({}))
        }
        "FOLDER_NOT_FOUND" => failure(
            "NOT_FOUND",
            "Folder not found. Use list_structure (notes, snippets) or list_http_collections (HTTP) to get folder IDs.",
            false,
            json!({}),
        ),
        hydration @ ("VAULT_HYDRATING" | "CLOUD_FILE_NOT_DOWNLOADED") => failure(
            hydration,
            "Content is not locally available yet. Retry after download completes.",
            true,
            json!({}),
        ),
        "HISTORY_SNAPSHOT_UNAVAILABLE" => failure(
            "HISTORY_SNAPSHOT_UNAVAILABLE",
            "The saved history snapshot is unavailable. Inspect history in massCode.",
            false,
            json!({}),
        ),
        "UNSUPPORTED_BODY_TYPE" => failure(
            "UNSUPPORTED_BODY_TYPE",
            "Set a supported text bodyType before changing this request body.",
            false,
            json!({}),
        ),
        "HTTP_RUNTIME_UNAVAILABLE" => failure(
            "HTTP_RUNTIME_UNAVAILABLE",
            "Resolve the saved runtime configuration in massCode before previewing.",
            false,
            json!({}),
        ),
        "CONFLICT" => failure(
            "CONFLICT",
            "The request changed. Read it again and reconcile your changes before retrying.",
            false,
            json!({}),
        ),
        "NAME_CONFLICT" => failure("NAME_CONFLICT", "An item with this name already exists.", false, json!({})),
        "INVALID_NAME" => failure("INVALID_NAME", "The item name is invalid.", false, json!({})),
        "RESERVED_NAME" => failure("RESERVED_NAME", "This folder name is reserved by massCode.", false, json!({})),
        _ => failure("STORAGE_ERROR", "The storage operation failed.", false, json!({})),
    }
}

fn invalid_input(message: &str) -> Value {
    failure("INVALID_INPUT", message, false, json!({}))
}

fn editing_disabled(config: &McpConfig) -> Option<Value> {
    if !config.allow_edits {
        return Some(failure(
            "EDITING_DISABLED",
            "Modifying existing items is disabled. Enable \"Allow MCP to modify existing items\" in massCode Preferences → API.",
            false,
            json!({}),
        ));
    }
    None
}

/// massCode entry-name validation: empty, leading/trailing dot, forbidden
/// characters, control characters and Windows reserved names are rejected.
fn entry_name_issue(name: &str) -> Option<&'static str> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Some("empty");
    }
    if trimmed.starts_with('.') {
        return Some("leadingDot");
    }
    if trimmed.ends_with('.') {
        return Some("trailingDot");
    }
    let stem = trimmed.split('.').next().unwrap_or(trimmed).to_ascii_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.starts_with("COM") && stem.len() == 4 && stem.chars().last().is_some_and(|ch| ch.is_ascii_digit()))
        || (stem.starts_with("LPT") && stem.len() == 4 && stem.chars().last().is_some_and(|ch| ch.is_ascii_digit()))
    {
        return Some("windowsReserved");
    }
    if trimmed
        .chars()
        .any(|ch| ch.is_control() || matches!(ch, '#' | '<' | '>' | ':' | '"' | '/' | '\\' | '[' | ']' | '^' | '|' | '?' | '*'))
    {
        return Some("invalidChars");
    }
    None
}

fn invalid_name_failure(issue: &str) -> Value {
    let message = match issue {
        "empty" => "The name is empty.".to_string(),
        "leadingDot" => "The name cannot start with a dot: it would become a hidden file in the vault.".to_string(),
        "trailingDot" => "The name cannot end with a dot.".to_string(),
        "windowsReserved" => "The name is reserved on Windows (CON, PRN, AUX, NUL, COM1-9, LPT1-9).".to_string(),
        _ => "The name contains forbidden characters. Names are vault file names: # < > : \" / \\ [ ] ^ | ? * and control characters are not allowed; # [ ] ^ | are reserved by wiki-link syntax.".to_string(),
    };
    failure("INVALID_NAME", &message, false, json!({ "reason": issue }))
}

fn get_string<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn get_id(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(Value::as_u64)
}

fn content_bytes_limit_snippet(snippet: &scripta_core::Snippet) -> usize {
    snippet.fragments.iter().map(|fragment| fragment.value.len()).sum()
}

fn snippet_revision(snippet: &scripta_core::Snippet, tags: &[scripta_core::Tag]) -> String {
    let tag_list = snippet
        .tags
        .iter()
        .filter_map(|id| tags.iter().find(|tag| &tag.id == id))
        .map(|tag| json!({ "id": tag.id, "name": tag.name }))
        .collect::<Vec<_>>();
    let contents = snippet
        .fragments
        .iter()
        .map(|fragment| json!({ "id": fragment.id, "label": fragment.label, "language": fragment.language, "value": fragment.value }))
        .collect::<Vec<_>>();
    canonical_sha256(&json!({
        "id": snippet.id,
        "name": snippet.name,
        "folderId": snippet.folder_id,
        "tags": tag_list,
        "contents": contents,
        "isDeleted": snippet.is_deleted,
    }))
}

fn note_revision(note: &scripta_core::Note, tags: &[scripta_core::Tag]) -> String {
    let tag_list = note
        .tags
        .iter()
        .filter_map(|id| tags.iter().find(|tag| &tag.id == id))
        .map(|tag| json!({ "id": tag.id, "name": tag.name }))
        .collect::<Vec<_>>();
    canonical_sha256(&json!({
        "id": note.id,
        "name": note.name,
        "folderId": note.folder_id,
        "tags": tag_list,
        "content": note.content,
        "isDeleted": note.is_deleted,
    }))
}

fn http_request_content_revision(request: &HttpRequest) -> String {
    canonical_sha256(&json!({
        "id": request.id,
        "createdAt": request.created_at,
        "name": request.name,
        "folderId": request.folder_id,
        "protocol": request.protocol.clone().unwrap_or_else(|| "http".into()),
        "method": request.method,
        "url": request.url,
        "headers": request.headers,
        "query": request.query,
        "bodyType": request.body_type,
        "body": request.body,
        "formData": request.form_data,
        "auth": request.auth,
        "description": request.description,
        "isDeleted": request.is_deleted,
    }))
}

fn snippet_metadata(snippet: &scripta_core::Snippet, vault: &Vault) -> Value {
    let languages = snippet
        .fragments
        .iter()
        .map(|fragment| fragment.language.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    json!({
        "type": "snippet",
        "id": snippet.id,
        "name": snippet.name,
        "folder": snippet.folder_id.and_then(|id| vault.folders().iter().find(|folder| folder.id == id)).map(|folder| json!({ "id": folder.id, "name": folder.name })),
        "tags": snippet.tags.iter().filter_map(|id| vault.tags().iter().find(|tag| &tag.id == id)).map(|tag| json!({ "id": tag.id, "name": tag.name })).collect::<Vec<_>>(),
        "createdAt": snippet.created_at,
        "updatedAt": snippet.updated_at,
        "languages": languages,
        "pendingCloudDownload": false,
    })
}

fn note_metadata(note: &scripta_core::Note, notes: &NotesVault) -> Value {
    json!({
        "type": "note",
        "id": note.id,
        "name": note.name,
        "folder": note.folder_id.and_then(|id| notes.folders().iter().find(|folder| folder.id == id)).map(|folder| json!({ "id": folder.id, "name": folder.name })),
        "tags": note.tags.iter().filter_map(|id| notes.tags().iter().find(|tag| &tag.id == id)).map(|tag| json!({ "id": tag.id, "name": tag.name })).collect::<Vec<_>>(),
        "createdAt": note.created_at,
        "updatedAt": note.updated_at,
        "languages": ["markdown"],
        "pendingCloudDownload": false,
    })
}

fn http_metadata(request: &HttpRequest) -> Value {
    json!({
        "type": "http_request",
        "id": request.id,
        "name": request.name,
        "method": request.method,
        "url": request.url,
        "folderId": request.folder_id,
        "createdAt": request.created_at,
        "updatedAt": request.updated_at,
        "pendingCloudDownload": false,
    })
}

// ---------- shared vault access helpers ----------

/// Borrow the canonical shared vaults under their mutexes. Guards deref to
/// the vault types, so handlers read and mutate exactly as before, except no
/// per-request disk scan happens. Locks are always acquired in this fixed
/// order (snippets, notes, http), so concurrent MCP operations cannot
/// deadlock.
fn open_vaults<'a>(
    service: &'a scripta_core::vault_service::VaultService,
) -> Result<
    (
        scripta_core::vault_service::ServiceGuard<'a, Vault>,
        scripta_core::vault_service::ServiceGuard<'a, NotesVault>,
        scripta_core::vault_service::ServiceGuard<'a, HttpVault>,
    ),
    Value,
> {
    let vault = service
        .vault_lock()
        .map_err(|_| storage_failure("STORAGE_ERROR"))?;
    let notes = service
        .notes_lock()
        .map_err(|_| storage_failure("STORAGE_ERROR"))?;
    let http = service
        .http_lock()
        .map_err(|_| storage_failure("STORAGE_ERROR"))?;
    Ok((vault, notes, http))
}

fn pagination(args: &Value) -> (usize, usize) {
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20).clamp(1, 100) as usize;
    (offset, limit)
}

fn page_result(items: &[Value], offset: usize, limit: usize) -> (Vec<Value>, bool, Value) {
    let page = items.iter().skip(offset).take(limit).cloned().collect::<Vec<_>>();
    let has_more = offset + page.len() < items.len();
    let next = if has_more { json!(offset + page.len()) } else { Value::Null };
    (page, has_more, next)
}

// ---------- tool: search ----------

fn tool_search(root: &PathBuf, args: &Value) -> Value {
    let Some(query) = get_string(args, "query") else {
        return invalid_input("query is required");
    };
    let kind = get_string(args, "type").unwrap_or("all");
    let (offset, limit) = pagination(args);
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let mut items = Vec::new();
    if kind == "snippet" || kind == "all" {
        for snippet in vault.search(&scripta_core::SnippetQuery {
            search: Some(query.to_string()),
            is_deleted: Some(0),
            ..Default::default()
        }) {
            if snippet.is_deleted == 0 {
                items.push((snippet.updated_at, snippet_metadata(&snippet, &vault)));
            }
        }
    }
    if kind == "note" || kind == "all" {
        for note in notes.search(&scripta_core::NoteQuery {
            search: Some(query.to_string()),
            is_deleted: Some(0),
            ..Default::default()
        }) {
            if note.is_deleted == 0 {
                items.push((note.updated_at, note_metadata(&note, &notes)));
            }
        }
    }
    if kind == "http_request" || kind == "all" {
        for request in http.search(&scripta_core::HttpRequestQuery {
            search: Some(query.to_string()),
            is_deleted: Some(0),
            ..Default::default()
        }) {
            if request.is_deleted == 0 && request.protocol.as_deref() != Some("websocket") {
                items.push((request.updated_at, http_metadata(&request)));
            }
        }
    }
    items.sort_by(|left, right| {
        right.0.cmp(&left.0).then_with(|| {
            let lt = left.1.get("type").and_then(Value::as_str).unwrap_or("");
            let rt = right.1.get("type").and_then(Value::as_str).unwrap_or("");
            lt.cmp(rt).then_with(|| {
                let li = left.1.get("id").and_then(Value::as_u64).unwrap_or(0);
                let ri = right.1.get("id").and_then(Value::as_u64).unwrap_or(0);
                li.cmp(&ri)
            })
        })
    });
    let all = items.into_iter().map(|(_, item)| item).collect::<Vec<_>>();
    let (page, has_more, next) = page_result(&all, offset, limit);
    tool_result(json!({ "items": page, "hasMore": has_more, "nextOffset": next }))
}

// ---------- tool: get_item ----------

fn snippet_detail(snippet: &scripta_core::Snippet, vault: &Vault) -> Value {
    let mut detail = snippet_metadata(snippet, vault);
    if let Some(map) = detail.as_object_mut() {
        map.insert("folderId".into(), snippet.folder_id.map_or(Value::Null, |id| json!(id)));
        map.insert("description".into(), snippet.description.clone().map_or(Value::Null, Value::String));
        map.insert("isFavorites".into(), json!(snippet.is_favorites));
        map.insert("isDeleted".into(), json!(snippet.is_deleted));
        map.insert(
            "contents".into(),
            json!(snippet.fragments.iter().map(|fragment| json!({
                "id": fragment.id,
                "label": fragment.label,
                "language": fragment.language,
                "value": fragment.value,
            })).collect::<Vec<_>>()),
        );
        map.insert("contentRevision".into(), json!(snippet_revision(snippet, vault.tags())));
    }
    detail
}

fn note_detail(note: &scripta_core::Note, notes: &NotesVault) -> Value {
    let mut detail = note_metadata(note, notes);
    if let Some(map) = detail.as_object_mut() {
        map.insert("folderId".into(), note.folder_id.map_or(Value::Null, |id| json!(id)));
        map.insert("description".into(), note.description.clone().map_or(Value::Null, Value::String));
        map.insert("isFavorites".into(), json!(note.is_favorites));
        map.insert("isDeleted".into(), json!(note.is_deleted));
        map.insert("content".into(), json!(note.content));
        map.insert("contentRevision".into(), json!(note_revision(note, notes.tags())));
    }
    detail
}

fn http_detail(request: &HttpRequest) -> Value {
    let mut detail = http_metadata(request);
    if let Some(map) = detail.as_object_mut() {
        map.insert("protocol".into(), json!(request.protocol.clone().unwrap_or_else(|| "http".into())));
        map.insert("headers".into(), json!(request.headers));
        map.insert("query".into(), json!(request.query));
        map.insert("bodyType".into(), json!(request.body_type));
        map.insert("body".into(), request.body.clone().map_or(Value::Null, Value::String));
        map.insert("formData".into(), json!(request.form_data));
        map.insert("auth".into(), json!(request.auth));
        map.insert("description".into(), json!(request.description));
        map.insert("isDeleted".into(), json!(request.is_deleted));
        map.insert(
            "runtime".into(),
            request
                .runtime
                .clone()
                .map_or(Value::Null, |runtime| serde_json::to_value(runtime).unwrap_or(Value::Null)),
        );
        map.insert("contentRevision".into(), json!(http_request_content_revision(request)));
    }
    detail
}

fn tool_get_item(root: &PathBuf, args: &Value) -> Value {
    let Some(kind) = get_string(args, "type") else {
        return invalid_input("type is required");
    };
    let Some(id) = get_id(args, "id") else {
        return invalid_input("id is required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((vault, notes, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    match kind {
        "snippet" => match vault.snippet(id) {
            Some(snippet) if snippet.is_deleted == 0 => {
                if content_bytes_limit_snippet(snippet) > CONTENT_LIMIT {
                    return storage_failure("CONTENT_TOO_LARGE");
                }
                tool_result(snippet_detail(snippet, &vault))
            }
            _ => storage_failure("SNIPPET_NOT_FOUND"),
        },
        "note" => match notes.note(id) {
            Some(note) if note.is_deleted == 0 => {
                if note.content.len() > CONTENT_LIMIT {
                    return storage_failure("CONTENT_TOO_LARGE");
                }
                tool_result(note_detail(note, &notes))
            }
            _ => storage_failure("NOTE_NOT_FOUND"),
        },
        "http_request" => match http.request(id) {
            Some(request) if request.is_deleted == 0 && request.protocol.as_deref() != Some("websocket") => {
                let size = request.body.as_deref().unwrap_or("").len() + request.description.len();
                if size > CONTENT_LIMIT {
                    return storage_failure("CONTENT_TOO_LARGE");
                }
                tool_result(http_detail(request))
            }
            _ => storage_failure("HTTP_REQUEST_NOT_FOUND"),
        },
        _ => invalid_input("type must be snippet, note or http_request"),
    }
}

// ---------- tool: list_structure ----------

fn tool_list_structure(root: &PathBuf, args: &Value) -> Value {
    let Some(space) = get_string(args, "space") else {
        return invalid_input("space is required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((vault, notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let (folders, tags) = if space == "code" {
        (vault.folders().to_vec(), vault.tags().to_vec())
    } else {
        (notes.folders().to_vec(), notes.tags().to_vec())
    };
    tool_result(json!({
        "folders": folders.iter().map(|folder| json!({ "id": folder.id, "name": folder.name, "parentId": folder.parent_id })).collect::<Vec<_>>(),
        "tags": tags.iter().map(|tag| json!({ "id": tag.id, "name": tag.name })).collect::<Vec<_>>(),
    }))
}

// ---------- tags ----------

/// Replace the whole tag set of a snippet or note, creating missing tags,
/// matching massCode's applyTagNames semantics: case-insensitive matching,
/// attached-tag preference, dedupe by lowercase key.
fn apply_tag_names_snippet(
    vault: &mut Vault,
    snippet_id: u64,
    names: &[String],
    created_tags: &mut Vec<String>,
) -> Result<Vec<Value>, &'static str> {
    let Some(snippet) = vault.snippet(snippet_id).cloned() else {
        return Err("SNIPPET_NOT_FOUND");
    };
    let mut target_tags: Vec<(u64, String)> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for raw in names {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        let key = name.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.insert(key.clone());
        let existing = snippet
            .tags
            .iter()
            .filter_map(|id| vault.tags().iter().find(|tag| &tag.id == id))
            .find(|tag| tag.name.to_lowercase() == key)
            .or_else(|| vault.tags().iter().find(|tag| tag.name == name))
            .or_else(|| vault.tags().iter().find(|tag| tag.name.to_lowercase() == key))
            .map(|tag| (tag.id, tag.name.clone()));
        let tag = match existing {
            Some(tag) => tag,
            None => {
                let id = vault.create_tag(name).map_err(|_| "STORAGE_ERROR")?;
                created_tags.push(name.to_string());
                (id, name.to_string())
            }
        };
        target_tags.push(tag);
    }
    let next_ids = target_tags.iter().map(|(id, _)| *id).collect::<std::collections::BTreeSet<_>>();
    let current_ids = snippet.tags.iter().copied().collect::<std::collections::BTreeSet<_>>();
    for tag_id in current_ids.difference(&next_ids) {
        vault.remove_tag_from_snippet(snippet_id, *tag_id).map_err(|_| "SNIPPET_NOT_FOUND")?;
    }
    for tag_id in next_ids.difference(&current_ids) {
        vault.add_tag_to_snippet(snippet_id, *tag_id).map_err(|_| "SNIPPET_NOT_FOUND")?;
    }
    Ok(target_tags
        .iter()
        .map(|(id, name)| json!({ "id": id, "name": name }))
        .collect())
}

fn apply_tag_names_note(
    notes: &mut NotesVault,
    note_id: u64,
    names: &[String],
    created_tags: &mut Vec<String>,
) -> Result<Vec<Value>, &'static str> {
    let Some(note) = notes.note(note_id).cloned() else {
        return Err("NOTE_NOT_FOUND");
    };
    let mut ids = Vec::new();
    let mut result_tags = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for raw in names {
        let name = raw.trim();
        if name.is_empty() {
            continue;
        }
        let key = name.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.insert(key.clone());
        let existing = note
            .tags
            .iter()
            .filter_map(|id| notes.tags().iter().find(|tag| &tag.id == id))
            .find(|tag| tag.name.to_lowercase() == key)
            .or_else(|| notes.tags().iter().find(|tag| tag.name == name))
            .or_else(|| notes.tags().iter().find(|tag| tag.name.to_lowercase() == key))
            .map(|tag| (tag.id, tag.name.clone()));
        let (id, tag_name) = match existing {
            Some(tag) => tag,
            None => {
                let id = notes.create_tag(name).map_err(|_| "STORAGE_ERROR")?;
                created_tags.push(name.to_string());
                (id, name.to_string())
            }
        };
        ids.push(id);
        result_tags.push(json!({ "id": id, "name": tag_name }));
    }
    notes
        .update_note(note_id, NotePatch { tags: Some(ids), ..Default::default() })
        .map_err(|_| "NOTE_NOT_FOUND")?;
    Ok(result_tags)
}

fn read_tags(args: &Value) -> Option<Vec<String>> {
    args.get("tags").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(Value::as_str).map(str::to_string).collect()
    })
}

// ---------- create / update / trash ----------

fn saved_snippet_result(vault: &Vault, id: u64, created_tags: &[String]) -> Value {
    if let Some(snippet) = vault.snippet(id) {
        json!({
            "type": "snippet",
            "id": id,
            "name": snippet.name,
            "folderId": snippet.folder_id,
            "tags": snippet.tags.iter().filter_map(|tag_id| vault.tags().iter().find(|tag| &tag.id == tag_id)).map(|tag| json!({ "id": tag.id, "name": tag.name })).collect::<Vec<_>>(),
            "createdTags": created_tags,
            "contentRevision": snippet_revision(snippet, vault.tags()),
        })
    } else {
        if created_tags.is_empty() { json!({ "type": "snippet", "id": id }) } else { json!({ "type": "snippet", "id": id, "createdTags": created_tags }) }
    }
}

fn saved_note_result(notes: &NotesVault, id: u64, created_tags: &[String]) -> Value {
    if let Some(note) = notes.note(id) {
        json!({
            "type": "note",
            "id": id,
            "name": note.name,
            "folderId": note.folder_id,
            "tags": note.tags.iter().filter_map(|tag_id| notes.tags().iter().find(|tag| &tag.id == tag_id)).map(|tag| json!({ "id": tag.id, "name": tag.name })).collect::<Vec<_>>(),
            "createdTags": created_tags,
            "contentRevision": note_revision(note, notes.tags()),
        })
    } else {
        if created_tags.is_empty() { json!({ "type": "note", "id": id }) } else { json!({ "type": "note", "id": id, "createdTags": created_tags }) }
    }
}

fn tool_create_snippet(root: &PathBuf, args: &Value) -> Value {
    let Some(name) = get_string(args, "name") else {
        return invalid_input("name is required");
    };
    let name = name.trim();
    if let Some(issue) = entry_name_issue(name) {
        return invalid_name_failure(issue);
    }
    let content = get_string(args, "content").unwrap_or("").to_string();
    if content.len() > CONTENT_LIMIT {
        return failure("CONTENT_TOO_LARGE", "Content exceeds the 256 KiB limit.", false, json!({}));
    }
    let language = get_string(args, "language").unwrap_or("plain_text").to_string();
    let folder_id = if args.get("folderId").is_some_and(|value| value.is_null()) {
        None
    } else {
        args.get("folderId").and_then(Value::as_u64)
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, _notes_guard, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    if let Some(folder) = folder_id {
        if !vault.folders().iter().any(|item| item.id == folder) {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    let id = match vault.create_snippet(name, folder_id, None) {
        Ok(id) => id,
        Err(_) => {
            let folder_name = folder_id.and_then(|id| {
                vault.folders().iter().find(|item| item.id == id).map(|item| item.name.as_str())
            });
            return item_name_conflict_failure("snippet", name, folder_id, folder_name);
        }
    };
    if vault
        .create_fragment(id, scripta_core::NewFragment {
            label: name.to_string(),
            language,
            value: content,
        })
        .is_err()
    {
        return failure(
            "PARTIAL_CREATE",
            "The item was created, but saving did not complete. Inspect this item; do not retry creation automatically.",
            false,
            json!({ "type": "snippet", "id": id }),
        );
    }
    let mut created_tags = Vec::new();
    if let Some(tags) = read_tags(args) {
        if apply_tag_names_snippet(&mut vault, id, &tags, &mut created_tags).is_err() {
            return failure(
                "PARTIAL_CREATE",
                "The item was created, but saving did not complete. Inspect this item; do not retry creation automatically.",
                false,
                if created_tags.is_empty() { json!({ "type": "snippet", "id": id }) } else { json!({ "type": "snippet", "id": id, "createdTags": created_tags }) },
            );
        }
    }
    tool_result(saved_snippet_result(&vault, id, &created_tags))
}

fn tool_create_note(root: &PathBuf, args: &Value) -> Value {
    let Some(name) = get_string(args, "name") else {
        return invalid_input("name is required");
    };
    let name = name.trim();
    if let Some(issue) = entry_name_issue(name) {
        return invalid_name_failure(issue);
    }
    let content = get_string(args, "content").unwrap_or("").to_string();
    if content.len() > CONTENT_LIMIT {
        return failure("CONTENT_TOO_LARGE", "Content exceeds the 256 KiB limit.", false, json!({}));
    }
    let folder_id = if args.get("folderId").is_some_and(|value| value.is_null()) {
        None
    } else {
        args.get("folderId").and_then(Value::as_u64)
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    if let Some(folder) = folder_id {
        if !notes.folders().iter().any(|item| item.id == folder) {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    let id = match notes.create_note(name, folder_id, None) {
        Ok(id) => id,
        Err(_) => {
            let folder_name = folder_id.and_then(|id| {
                notes.folders().iter().find(|item| item.id == id).map(|item| item.name.as_str())
            });
            return item_name_conflict_failure("note", name, folder_id, folder_name);
        }
    };
    if notes
        .update_note(id, NotePatch { content: Some(content), ..Default::default() })
        .is_err()
    {
        return failure(
            "PARTIAL_CREATE",
            "The item was created, but saving did not complete. Inspect this item; do not retry creation automatically.",
            false,
            json!({ "type": "note", "id": id }),
        );
    }
    let mut created_tags = Vec::new();
    if let Some(tags) = read_tags(args) {
        if apply_tag_names_note(&mut notes, id, &tags, &mut created_tags).is_err() {
            return failure(
                "PARTIAL_CREATE",
                "The item was created, but saving did not complete. Inspect this item; do not retry creation automatically.",
                false,
                if created_tags.is_empty() { json!({ "type": "note", "id": id }) } else { json!({ "type": "note", "id": id, "createdTags": created_tags }) },
            );
        }
    }
    tool_result(saved_note_result(&notes, id, &created_tags))
}

const STALE_REVISION_MESSAGE: &str =
    "The item changed. Read it again with get_item and reconcile before retrying.";

fn tool_update_snippet(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(id), Some(expected)) = (get_id(args, "id"), get_string(args, "expectedRevision")) else {
        return invalid_input("id and expectedRevision are required");
    };
    let Some(patch) = args.get("patch") else {
        return invalid_input("patch is required");
    };
    if !patch.as_object().is_some_and(|map| !map.is_empty()) {
        return invalid_input("Provide at least one field");
    }
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, _notes_guard, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(snippet) = vault.snippet(id).cloned() else {
        return storage_failure("SNIPPET_NOT_FOUND");
    };
    if snippet.is_deleted != 0 {
        return storage_failure("SNIPPET_NOT_FOUND");
    }
    if snippet_revision(&snippet, vault.tags()) != expected {
        return failure("CONFLICT", STALE_REVISION_MESSAGE, false, json!({}));
    }
    let folder_patch = patch.get("folderId").map(|value| value.as_u64());
    if let Some(Some(folder)) = folder_patch {
        if !vault.folders().iter().any(|item| item.id == folder) {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    if let Some(name) = patch.get("name").and_then(Value::as_str) {
        if let Some(issue) = entry_name_issue(name.trim()) {
            return invalid_name_failure(issue);
        }
    }
    // upstream updateItem: validate everything before the first write, then
    // execute ordered metadata → content → tags steps with partial-write
    // detection via applied steps + created tags + revision drift.
    let fragment_plan = if let Some(fragment) = patch.get("fragment") {
        if snippet.fragments.is_empty() {
            return failure("NOT_FOUND", "The snippet has no fragments to edit.", false, json!({}));
        }
        let content_id = fragment.get("contentId").and_then(Value::as_u64);
        let target = match content_id {
            Some(cid) => snippet.fragments.iter().find(|item| item.id == cid).cloned(),
            None if snippet.fragments.len() == 1 => snippet.fragments.first().cloned(),
            None => {
                return failure(
                    "FRAGMENT_AMBIGUOUS",
                    &format!("Pass fragment.contentId: the snippet has {} fragments.", snippet.fragments.len()),
                    false,
                    json!({}),
                )
            }
        };
        let Some(target) = target else {
            return failure(
                "NOT_FOUND",
                "Fragment not found. Read the snippet with get_item to get fragment IDs.",
                false,
                json!({}),
            );
        };
        let new_size = snippet
            .fragments
            .iter()
            .map(|item| {
                if item.id == target.id {
                    fragment.get("content").and_then(Value::as_str).map(str::len).unwrap_or(item.value.len())
                } else {
                    item.value.len()
                }
            })
            .sum::<usize>();
        if new_size > CONTENT_LIMIT {
            return storage_failure("CONTENT_TOO_LARGE");
        }
        Some((target.id, FragmentPatch {
            label: fragment.get("label").and_then(Value::as_str).map(str::to_string),
            language: fragment.get("language").and_then(Value::as_str).map(str::to_string),
            value: fragment.get("content").and_then(Value::as_str).map(str::to_string),
        }))
    } else {
        None
    };
    let original_revision = snippet_revision(&snippet, vault.tags());
    let has_metadata = patch.get("name").is_some() || patch.get("folderId").is_some();
    let tag_values = patch.get("tags").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()
    });
    let mut applied: Vec<&str> = Vec::new();
    let mut created_tags: Vec<String> = Vec::new();
    let mut step = "metadata";
    let mut failure_cause: Option<&str> = None;
    if has_metadata {
        let meta = SnippetPatch {
            name: patch.get("name").and_then(Value::as_str).map(|name| name.trim().to_string()),
            folder_id: folder_patch,
            ..Default::default()
        };
        match vault.update_snippet(id, meta) {
            Ok(()) => applied.push("metadata"),
            Err(error) => {
                failure_cause = Some(if matches!(error, scripta_core::CoreError::NameConflict(_)) {
                    "NAME_CONFLICT"
                } else {
                    "STORAGE_ERROR"
                });
            }
        }
    }
    if failure_cause.is_none() && fragment_plan.is_some() {
        step = "content";
        let (target_id, edit) = fragment_plan.expect("checked");
        match vault.update_fragment(id, target_id, edit) {
            Ok(()) => applied.push("content"),
            Err(_) => failure_cause = Some("STORAGE_ERROR"),
        }
    }
    if failure_cause.is_none() && tag_values.is_some() {
        step = "tags";
        if apply_tag_names_snippet(&mut vault, id, &tag_values.expect("checked"), &mut created_tags).is_err() {
            failure_cause = Some("STORAGE_ERROR");
        } else {
            applied.push("tags");
        }
    }
    if let Some(cause) = failure_cause {
        let content_revision = vault
            .snippet(id)
            .map(|item| snippet_revision(&item, vault.tags()));
        let changed = !applied.is_empty()
            || !created_tags.is_empty()
            || content_revision.as_deref() != Some(original_revision.as_str());
        if !changed {
            if cause == "NAME_CONFLICT" {
                let effective_name = patch
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|name| name.trim().to_string())
                    .or_else(|| vault.snippet(id).map(|item| item.name.clone()))
                    .unwrap_or_default();
                let current_folder = vault.snippet(id).and_then(|item| item.folder_id);
                let folder_name = current_folder.and_then(|fid| {
                    vault.folders().iter().find(|item| item.id == fid).map(|item| item.name.as_str())
                });
                return item_name_conflict_failure("snippet", &effective_name, current_folder, folder_name);
            }
            return storage_failure(cause);
        }
        let message = if step == "content" {
            "The item was partly updated. The content change may not be saved. Resend the same content or fragment patch with the returned contentRevision."
        } else {
            "The item was partly updated. Read it again before retrying."
        };
        let mut extra = json!({
            "type": "snippet",
            "id": id,
            "applied": applied,
            "failed": step,
            "cause": cause,
            "contentRevision": content_revision,
            "createdTags": created_tags,
        });
        if step == "content" {
            extra.as_object_mut().expect("object").insert("persisted".into(), Value::Bool(false));
        }
        return failure("PARTIAL_UPDATE", message, false, extra);
    }
    tool_result(saved_snippet_result(&vault, id, &created_tags))
}

fn tool_update_note(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(id), Some(expected)) = (get_id(args, "id"), get_string(args, "expectedRevision")) else {
        return invalid_input("id and expectedRevision are required");
    };
    let Some(patch) = args.get("patch") else {
        return invalid_input("patch is required");
    };
    if !patch.as_object().is_some_and(|map| !map.is_empty()) {
        return invalid_input("Provide at least one field");
    }
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(note) = notes.note(id).cloned() else {
        return storage_failure("NOTE_NOT_FOUND");
    };
    if note.is_deleted != 0 {
        return storage_failure("NOTE_NOT_FOUND");
    }
    if note_revision(&note, notes.tags()) != expected {
        return failure("CONFLICT", STALE_REVISION_MESSAGE, false, json!({}));
    }
    let folder_patch = patch.get("folderId").map(|value| value.as_u64());
    if let Some(Some(folder)) = folder_patch {
        if !notes.folders().iter().any(|item| item.id == folder) {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    if let Some(name) = patch.get("name").and_then(Value::as_str) {
        if let Some(issue) = entry_name_issue(name.trim()) {
            return invalid_name_failure(issue);
        }
    }
    if let Some(content) = patch.get("content").and_then(Value::as_str) {
        if content.len() > CONTENT_LIMIT {
            return storage_failure("CONTENT_TOO_LARGE");
        }
    }
    // upstream updateItem machinery: ordered metadata → content → tags steps,
    // partial-write detection via applied steps + created tags + revision drift.
    let original_revision = note_revision(&note, notes.tags());
    let meta = NotePatch {
        name: patch.get("name").and_then(Value::as_str).map(|name| name.trim().to_string()),
        folder_id: folder_patch,
        ..Default::default()
    };
    let content_value = patch.get("content").and_then(Value::as_str).map(str::to_string);
    let tag_values = patch.get("tags").and_then(Value::as_array).map(|items| {
        items.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>()
    });
    let mut applied: Vec<&str> = Vec::new();
    let mut created_tags: Vec<String> = Vec::new();
    let mut step = "metadata";
    let mut failure_cause: Option<&str> = None;
    if meta.name.is_some() || meta.folder_id.is_some() {
        match notes.update_note(id, meta) {
            Ok(()) => applied.push("metadata"),
            Err(error) => {
                failure_cause = Some(if matches!(error, scripta_core::CoreError::NameConflict(_)) {
                    "NAME_CONFLICT"
                } else {
                    "STORAGE_ERROR"
                });
            }
        }
    }
    if failure_cause.is_none() && content_value.is_some() {
        step = "content";
        match notes.update_note(id, NotePatch { content: content_value, ..Default::default() }) {
            Ok(()) => applied.push("content"),
            Err(_) => failure_cause = Some("STORAGE_ERROR"),
        }
    }
    if failure_cause.is_none() && tag_values.is_some() {
        step = "tags";
        if apply_tag_names_note(&mut notes, id, &tag_values.expect("checked"), &mut created_tags).is_err() {
            failure_cause = Some("STORAGE_ERROR");
        } else {
            applied.push("tags");
        }
    }
    if failure_cause.is_none() {
        return tool_result(saved_note_result(&notes, id, &created_tags));
    }
    let cause = failure_cause.expect("checked");
    let content_revision = notes.note(id).map(|item| note_revision(&item, notes.tags()));
    let changed = !applied.is_empty()
        || !created_tags.is_empty()
        || content_revision.as_deref() != Some(original_revision.as_str());
    if !changed {
        if cause == "NAME_CONFLICT" {
            let effective_name = patch
                .get("name")
                .and_then(Value::as_str)
                .map(|name| name.trim().to_string())
                .or_else(|| notes.note(id).map(|item| item.name.clone()))
                .unwrap_or_default();
            let current_folder = notes.note(id).and_then(|item| item.folder_id);
            let folder_name = current_folder.and_then(|fid| {
                notes.folders().iter().find(|item| item.id == fid).map(|item| item.name.as_str())
            });
            return item_name_conflict_failure("note", &effective_name, current_folder, folder_name);
        }
        return storage_failure(cause);
    }
    let message = if step == "content" {
        "The item was partly updated. The content change may not be saved. Resend the same content or fragment patch with the returned contentRevision."
    } else {
        "The item was partly updated. Read it again before retrying."
    };
    let mut extra = json!({
        "type": "note",
        "id": id,
        "applied": applied,
        "failed": step,
        "cause": cause,
        "contentRevision": content_revision,
        "createdTags": created_tags,
    });
    if step == "content" {
        extra.as_object_mut().expect("object").insert("persisted".into(), Value::Bool(false));
    }
    failure("PARTIAL_UPDATE", message, false, extra)
}

fn tool_trash_item(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(kind), Some(id), Some(expected)) = (
        get_string(args, "type"),
        get_id(args, "id"),
        get_string(args, "expectedRevision"),
    ) else {
        return invalid_input("type, id and expectedRevision are required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, mut http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    match kind {
        "snippet" => {
            let Some(snippet) = vault.snippet(id).cloned() else {
                return storage_failure("SNIPPET_NOT_FOUND");
            };
            if snippet_revision(&snippet, vault.tags()) != expected {
                return failure("CONFLICT", STALE_REVISION_MESSAGE, false, json!({}));
            }
            if vault
                .update_snippet(id, SnippetPatch {
                    is_deleted: Some(1),
                    folder_id: Some(None),
                    ..Default::default()
                })
                .is_err()
            {
                return storage_failure("SNIPPET_NOT_FOUND");
            }
        }
        "note" => {
            let Some(note) = notes.note(id).cloned() else {
                return storage_failure("NOTE_NOT_FOUND");
            };
            if note_revision(&note, notes.tags()) != expected {
                return failure("CONFLICT", STALE_REVISION_MESSAGE, false, json!({}));
            }
            if notes
                .update_note(id, NotePatch {
                    is_deleted: Some(1),
                    folder_id: Some(None),
                    ..Default::default()
                })
                .is_err()
            {
                return storage_failure("NOTE_NOT_FOUND");
            }
        }
        "http_request" => {
            let Some(request) = http.request(id).cloned() else {
                return storage_failure("HTTP_REQUEST_NOT_FOUND");
            };
            if http_request_content_revision(&request) != expected {
                return failure("CONFLICT", STALE_REVISION_MESSAGE, false, json!({}));
            }
            if http
                .update_request(id, scripta_core::HttpRequestPatch {
                    is_deleted: Some(1),
                    folder_id: Some(None),
                    ..Default::default()
                })
                .is_err()
            {
                return storage_failure("HTTP_REQUEST_NOT_FOUND");
            }
        }
        _ => return invalid_input("type must be snippet, note or http_request"),
    }
    tool_result(json!({ "type": kind, "id": id, "trashed": true }))
}

// ---------- restore / organize ----------

fn tool_restore_item(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(kind), Some(id)) = (get_string(args, "type"), get_id(args, "id")) else {
        return invalid_input("type and id are required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, mut http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    match kind {
        "snippet" => {
            let Some(snippet) = vault.snippet(id).cloned() else {
                return storage_failure("SNIPPET_NOT_FOUND");
            };
            if snippet.is_deleted == 0 {
                return failure("NOT_IN_TRASH", "The item is not in Trash.", false, json!({}));
            }
            if vault.restore_snippet(id).is_err() {
                return storage_failure("SNIPPET_NOT_FOUND");
            }
            let revision = vault.snippet(id).map(|item| snippet_revision(item, vault.tags()));
            tool_result(json!({
                "type": kind, "id": id,
                "name": vault.snippet(id).map(|item| item.name.clone()),
                "folderId": Value::Null,
                "contentRevision": revision,
            }))
        }
        "note" => {
            let Some(note) = notes.note(id).cloned() else {
                return storage_failure("NOTE_NOT_FOUND");
            };
            if note.is_deleted == 0 {
                return failure("NOT_IN_TRASH", "The item is not in Trash.", false, json!({}));
            }
            if notes.restore_note(id).is_err() {
                return storage_failure("NOTE_NOT_FOUND");
            }
            let revision = notes.note(id).map(|item| note_revision(item, notes.tags()));
            tool_result(json!({
                "type": kind, "id": id,
                "name": notes.note(id).map(|item| item.name.clone()),
                "folderId": Value::Null,
                "contentRevision": revision,
            }))
        }
        "http_request" => {
            let Some(request) = http.request(id).cloned() else {
                return storage_failure("HTTP_REQUEST_NOT_FOUND");
            };
            if request.is_deleted == 0 {
                return failure("NOT_IN_TRASH", "The item is not in Trash.", false, json!({}));
            }
            if http
                .update_request(id, scripta_core::HttpRequestPatch {
                    is_deleted: Some(0),
                    folder_id: Some(None),
                    ..Default::default()
                })
                .is_err()
            {
                return storage_failure("HTTP_REQUEST_NOT_FOUND");
            }
            let revision = http.request(id).map(|item| http_request_content_revision(item));
            tool_result(json!({
                "type": kind, "id": id,
                "name": http.request(id).map(|item| item.name.clone()),
                "folderId": Value::Null,
                "contentRevision": revision,
            }))
        }
        _ => invalid_input("type must be snippet, note or http_request"),
    }
}

fn tool_list_items(root: &PathBuf, args: &Value) -> Value {
    let Some(space) = get_string(args, "space") else {
        return invalid_input("space is required");
    };
    let status = get_string(args, "status").unwrap_or("active");
    let is_deleted = if status == "trash" { 1u8 } else { 0u8 };
    let (offset, limit) = pagination(args);
    let folder_filter = args.get("folderId");
    let tag_filter = get_string(args, "tag").map(str::to_lowercase);
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let folder_id = match folder_filter {
        None => None,
        Some(value) if value.is_string() && value.as_str() == Some("inbox") => Some(None),
        Some(value) => match value.as_u64() {
            Some(id) => {
                let exists = if space == "code" {
                    vault.folders().iter().any(|folder| folder.id == id)
                } else {
                    notes.folders().iter().any(|folder| folder.id == id)
                };
                if !exists {
                    return storage_failure("FOLDER_NOT_FOUND");
                }
                Some(Some(id))
            }
            None => return invalid_input("folderId must be an id or \"inbox\""),
        },
    };
    let mut items = Vec::new();
    if space == "code" {
        for snippet in vault.search(&scripta_core::SnippetQuery {
            is_deleted: Some(is_deleted),
            ..Default::default()
        }) {
            if snippet.is_deleted != is_deleted {
                continue;
            }
            if let Some(filter) = &folder_id {
                if &snippet.folder_id != filter {
                    continue;
                }
            }
            if let Some(tag) = &tag_filter {
                let has = snippet.tags.iter().filter_map(|id| vault.tags().iter().find(|item| &item.id == id)).any(|item| item.name.to_lowercase() == *tag);
                if !has {
                    continue;
                }
            }
            items.push((snippet.id, snippet_metadata(&snippet, &vault)));
        }
    } else {
        for note in notes.search(&scripta_core::NoteQuery {
            is_deleted: Some(is_deleted),
            ..Default::default()
        }) {
            if note.is_deleted != is_deleted {
                continue;
            }
            if let Some(filter) = &folder_id {
                if &note.folder_id != filter {
                    continue;
                }
            }
            if let Some(tag) = &tag_filter {
                let has = note.tags.iter().filter_map(|id| notes.tags().iter().find(|item| &item.id == id)).any(|item| item.name.to_lowercase() == *tag);
                if !has {
                    continue;
                }
            }
            items.push((note.id, note_metadata(&note, &notes)));
        }
    }
    items.sort_by_key(|(id, _)| *id);
    let all = items.into_iter().map(|(_, item)| item).collect::<Vec<_>>();
    let (page, has_more, next) = page_result(&all, offset, limit);
    tool_result(json!({
        "space": space,
        "status": status,
        "items": page,
        "hasMore": has_more,
        "nextOffset": next,
    }))
}

fn folder_conflict(_space: &str, name: &str, parent_id: Option<u64>, parent_name: Option<&str>) -> Value {
    failure(
        "NAME_CONFLICT",
        &format!("A folder named \"{name}\" already exists in {}.", parent_name.unwrap_or("root")),
        false,
        json!({ "parentId": parent_id, "parentName": parent_name }),
    )
}

fn tool_create_folder(root: &PathBuf, args: &Value) -> Value {
    let (Some(space), Some(name)) = (get_string(args, "space"), get_string(args, "name")) else {
        return invalid_input("space and name are required");
    };
    let name = name.trim();
    if let Some(issue) = entry_name_issue(name) {
        return invalid_name_failure(issue);
    }
    let parent_id = if args.get("parentId").is_some_and(|value| value.is_null()) {
        None
    } else {
        args.get("parentId").and_then(Value::as_u64)
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let code = space == "code";
    let result = if code {
        vault.create_folder(name, parent_id)
    } else {
        notes.create_folder(name, parent_id)
    };
    match result {
        Ok(id) => {
            let (folder_name, folder_parent) = if code {
                vault.folders().iter().find(|item| item.id == id)
                    .map(|item| (item.name.clone(), item.parent_id))
                    .unwrap_or((name.to_string(), parent_id))
            } else {
                notes.folders().iter().find(|item| item.id == id)
                    .map(|item| (item.name.clone(), item.parent_id))
                    .unwrap_or((name.to_string(), parent_id))
            };
            tool_result(json!({ "space": space, "id": id, "name": folder_name, "parentId": folder_parent }))
        }
        Err(_) => folder_conflict(space, name, parent_id, None),
    }
}

fn is_in_subtree(folders: &[scripta_core::Folder], root_id: u64, target_id: u64) -> bool {
    let mut visited = std::collections::BTreeSet::new();
    let mut current = Some(target_id);
    while let Some(id) = current {
        if id == root_id {
            return true;
        }
        if !visited.insert(id) {
            return false;
        }
        current = folders.iter().find(|folder| folder.id == id).and_then(|folder| folder.parent_id);
    }
    false
}

fn tool_update_folder(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(space), Some(id)) = (get_string(args, "space"), get_id(args, "id")) else {
        return invalid_input("space and id are required");
    };
    if args.get("name").is_none() && args.get("parentId").is_none() {
        return invalid_input("Provide name or parentId");
    }
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let code = space == "code";
    let folders = if code { vault.folders().to_vec() } else { notes.folders().to_vec() };
    let Some(folder) = folders.iter().find(|item| item.id == id).cloned() else {
        return storage_failure("FOLDER_NOT_FOUND");
    };
    if let Some(name) = args.get("name").and_then(Value::as_str) {
        if let Some(issue) = entry_name_issue(name.trim()) {
            return invalid_name_failure(issue);
        }
    }
    let parent_patch = args.get("parentId").map(|value| value.as_u64());
    if let Some(Some(parent)) = parent_patch {
        if is_in_subtree(&folders, id, parent) {
            return failure("INVALID_PARENT", "A folder cannot be moved into itself or its own subtree.", false, json!({}));
        }
        if !folders.iter().any(|item| item.id == parent) {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    let patch = scripta_core::FolderPatch {
        name: args.get("name").and_then(Value::as_str).map(|name| name.trim().to_string()),
        parent_id: parent_patch,
        ..Default::default()
    };
    let result = if code {
        vault.update_folder(id, patch)
    } else {
        notes.update_folder(id, patch)
    };
    if result.is_err() {
        return folder_conflict(
            space,
            args.get("name").and_then(Value::as_str).unwrap_or(&folder.name),
            parent_patch.unwrap_or(folder.parent_id),
            None,
        );
    }
    let folders_after = if code { vault.folders().to_vec() } else { notes.folders().to_vec() };
    let actual = folders_after.iter().find(|item| item.id == id);
    tool_result(json!({
        "space": space,
        "id": id,
        "name": actual.map(|item| item.name.clone()).unwrap_or(folder.name),
        "parentId": actual.and_then(|item| item.parent_id),
    }))
}

fn tool_delete_folder(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(space), Some(id)) = (get_string(args, "space"), get_id(args, "id")) else {
        return invalid_input("space and id are required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let code = space == "code";
    let folders = if code { vault.folders().to_vec() } else { notes.folders().to_vec() };
    if !folders.iter().any(|item| item.id == id) {
        return storage_failure("FOLDER_NOT_FOUND");
    }
    let subfolders = folders.iter().filter(|item| item.parent_id == Some(id)).count();
    let items = if code {
        vault.search(&scripta_core::SnippetQuery { folder_id: Some(id), is_deleted: Some(0), ..Default::default() }).len()
    } else {
        notes.search(&scripta_core::NoteQuery { folder_id: Some(id), is_deleted: Some(0), ..Default::default() }).len()
    };
    if subfolders > 0 || items > 0 {
        return failure(
            "FOLDER_NOT_EMPTY",
            "The folder is not empty. Move or trash its contents first.",
            false,
            json!({ "subfolders": subfolders, "items": items, "files": 0 }),
        );
    }
    let result = if code { vault.delete_folder(id) } else { notes.delete_folder(id) };
    match result {
        Ok(()) => tool_result(json!({ "space": space, "id": id, "deleted": true })),
        Err(_) => storage_failure("STORAGE_ERROR"),
    }
}

fn tool_move_items(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let Some(space) = get_string(args, "space") else {
        return invalid_input("space is required");
    };
    let Some(ids) = args.get("ids").and_then(Value::as_array) else {
        return invalid_input("ids is required");
    };
    if ids.is_empty() || ids.len() > 100 {
        return invalid_input("ids must contain 1 to 100 items");
    }
    let folder_id = if args.get("folderId").is_some_and(|value| value.is_null()) {
        None
    } else {
        args.get("folderId").and_then(Value::as_u64)
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, mut notes, _http_guard)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let code = space == "code";
    if let Some(folder) = folder_id {
        let exists = if code {
            vault.folders().iter().any(|item| item.id == folder)
        } else {
            notes.folders().iter().any(|item| item.id == folder)
        };
        if !exists {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    let results = ids
        .iter()
        .filter_map(Value::as_u64)
        .map(|id| {
            let moved = if code {
                if vault.snippet(id).is_none() || vault.snippet(id).is_some_and(|item| item.is_deleted != 0) {
                    return json!({ "id": id, "error": "NOT_FOUND" });
                }
                vault.update_snippet(id, SnippetPatch { folder_id: Some(folder_id), ..Default::default() })
            } else {
                if notes.note(id).is_none() || notes.note(id).is_some_and(|item| item.is_deleted != 0) {
                    return json!({ "id": id, "error": "NOT_FOUND" });
                }
                notes.update_note(id, NotePatch { folder_id: Some(folder_id), ..Default::default() })
            };
            match moved {
                Ok(()) => {
                    let name = if code {
                        vault.snippet(id).map(|item| item.name.clone())
                    } else {
                        notes.note(id).map(|item| item.name.clone())
                    };
                    json!({ "id": id, "ok": true, "name": name })
                }
                Err(_) => json!({ "id": id, "error": "STORAGE_ERROR" }),
            }
        })
        .collect::<Vec<_>>();
    tool_result(json!({ "space": space, "folderId": folder_id, "results": results }))
}

// ---------- tool: get_note_links ----------

fn folder_path_map(folders: &[(u64, String, Option<u64>)]) -> std::collections::HashMap<u64, String> {
    let mut map = std::collections::HashMap::new();
    fn build(
        id: u64,
        folders: &[(u64, String, Option<u64>)],
        map: &mut std::collections::HashMap<u64, String>,
        depth: usize,
    ) -> String {
        if depth > 32 {
            return String::new();
        }
        if let Some(path) = map.get(&id) {
            return path.clone();
        }
        let Some((_, name, parent)) = folders.iter().find(|(fid, _, _)| *fid == id) else {
            return String::new();
        };
        let path = match parent {
            Some(parent_id) => {
                let parent_path = build(*parent_id, folders, map, depth + 1);
                if parent_path.is_empty() {
                    name.clone()
                } else {
                    format!("{parent_path}/{name}")
                }
            }
            None => name.clone(),
        };
        map.insert(id, path.clone());
        path
    }
    for (id, _, _) in folders {
        build(*id, folders, &mut map, 0);
    }
    map
}

fn link_kind_name(kind: scripta_core::InternalLinkTargetKind) -> &'static str {
    match kind {
        scripta_core::InternalLinkTargetKind::Snippet => "snippet",
        scripta_core::InternalLinkTargetKind::Note => "note",
        scripta_core::InternalLinkTargetKind::HttpRequest => "http_request",
    }
}

fn tool_get_note_links(root: &PathBuf, args: &Value) -> Value {
    let Some(id) = get_id(args, "id") else {
        return invalid_input("id is required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((mut vault, notes, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(note) = notes.note(id).cloned() else {
        return storage_failure("NOTE_NOT_FOUND");
    };
    if note.is_deleted != 0 {
        return storage_failure("NOTE_NOT_FOUND");
    }
    let all_notes = notes
        .notes()
        .iter()
        .filter(|item| item.is_deleted == 0)
        .cloned()
        .collect::<Vec<_>>();
    let snippets = vault
        .search(&scripta_core::SnippetQuery { is_deleted: Some(0), ..Default::default() })
        .into_iter()
        .filter(|item| item.is_deleted == 0)
        .collect::<Vec<_>>();
    let requests = http
        .search(&scripta_core::HttpRequestQuery { is_deleted: Some(0), ..Default::default() })
        .into_iter()
        .filter(|item| item.is_deleted == 0)
        .collect::<Vec<_>>();

    let note_folder_paths = folder_path_map(
        &notes
            .folders()
            .iter()
            .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
            .collect::<Vec<_>>(),
    );
    let http_folder_paths = folder_path_map(
        &http
            .folders()
            .iter()
            .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
            .collect::<Vec<_>>(),
    );
    let mut items = Vec::new();
    for snippet in &snippets {
        items.push(InternalLinkLookupItem {
            id: snippet.id,
            kind: scripta_core::InternalLinkTargetKind::Snippet,
            name: snippet.name.clone(),
            folder_path: String::new(),
        });
    }
    for item in &all_notes {
        items.push(InternalLinkLookupItem {
            id: item.id,
            kind: scripta_core::InternalLinkTargetKind::Note,
            name: item.name.clone(),
            folder_path: item
                .folder_id
                .and_then(|fid| note_folder_paths.get(&fid).cloned())
                .unwrap_or_default(),
        });
    }
    for request in &requests {
        items.push(InternalLinkLookupItem {
            id: request.id,
            kind: scripta_core::InternalLinkTargetKind::HttpRequest,
            name: request.name.clone(),
            folder_path: request
                .folder_id
                .and_then(|fid| http_folder_paths.get(&fid).cloned())
                .unwrap_or_default(),
        });
    }
    let note_ids = all_notes.iter().map(|item| item.id).collect::<std::collections::HashSet<_>>();
    let snippet_ids = snippets.iter().map(|item| item.id).collect::<std::collections::HashSet<_>>();
    let request_ids = requests.iter().map(|item| item.id).collect::<std::collections::HashSet<_>>();

    let linker_path = note
        .folder_id
        .and_then(|fid| note_folder_paths.get(&fid).cloned())
        .unwrap_or_default();
    let mut outgoing = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for link in find_internal_links(&note.content) {
        let raw = note.content.get(link.from..link.to).unwrap_or("").to_string();
        if !seen.insert(raw.clone()) {
            continue;
        }
        let label = link.label().to_string();
        if let Some(kind) = &link.planned_target {
            outgoing.push(json!({
                "type": link_kind_name(*kind),
                "id": Value::Null,
                "label": label,
                "raw": raw,
                "status": "planned",
            }));
            continue;
        }
        let target = link
            .legacy_target
            .or_else(|| resolve_internal_link_target(&link.target, &items, &linker_path));
        match target {
            None => outgoing.push(json!({
                "type": Value::Null,
                "id": Value::Null,
                "label": label,
                "raw": raw,
                "status": "missing",
            })),
            Some((kind, target_id)) => {
                let exists = match kind {
                    scripta_core::InternalLinkTargetKind::Note => note_ids.contains(&target_id),
                    scripta_core::InternalLinkTargetKind::Snippet => snippet_ids.contains(&target_id),
                    scripta_core::InternalLinkTargetKind::HttpRequest => request_ids.contains(&target_id),
                };
                outgoing.push(json!({
                    "type": link_kind_name(kind),
                    "id": target_id,
                    "label": label,
                    "raw": raw,
                    "status": if exists { "resolved" } else { "missing" },
                }));
            }
        }
    }

    let mut incoming = Vec::new();
    for other in &all_notes {
        if other.id == id {
            continue;
        }
        let other_path = other
            .folder_id
            .and_then(|fid| note_folder_paths.get(&fid).cloned())
            .unwrap_or_default();
        let links_here = find_internal_links(&other.content).iter().any(|link| {
            if link.planned_target.is_some() {
                return false;
            }
            let target = link
                .legacy_target
                .or_else(|| resolve_internal_link_target(&link.target, &items, &other_path));
            matches!(target, Some((scripta_core::InternalLinkTargetKind::Note, target_id)) if target_id == id)
        });
        if links_here {
            incoming.push(json!({
                "id": other.id,
                "name": other.name,
                "folderId": other.folder_id,
            }));
        }
    }
    tool_result(json!({
        "id": id,
        "outgoing": outgoing,
        "incoming": incoming,
        "skippedPendingNotes": 0,
    }))
}

// ---------- HTTP tools ----------

fn tool_list_http_collections(root: &PathBuf) -> Value {
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    fn tree(folders: &[scripta_core::HttpFolder], parent: Option<u64>) -> Vec<Value> {
        let mut children = folders
            .iter()
            .filter(|folder| folder.parent_id == parent)
            .collect::<Vec<_>>();
        children.sort_by_key(|folder| (folder.order_index, folder.id));
        children
            .iter()
            .map(|folder| {
                json!({
                    "id": folder.id,
                    "name": folder.name,
                    "parentId": folder.parent_id,
                    "children": tree(folders, Some(folder.id)),
                })
            })
            .collect()
    }
    tool_result(Value::Array(tree(http.folders(), None)))
}

fn tool_list_http_requests(root: &PathBuf, args: &Value) -> Value {
    let status = get_string(args, "status").unwrap_or("active");
    let is_deleted = if status == "trash" { 1u8 } else { 0u8 };
    let (offset, limit) = pagination(args);
    let folder_filter = args.get("folderId");
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let mut items = http
        .search(&scripta_core::HttpRequestQuery { is_deleted: Some(is_deleted), ..Default::default() })
        .into_iter()
        .filter(|item| {
            item.is_deleted == is_deleted
                && item.protocol.as_deref() != Some("websocket")
                && match folder_filter {
                    None => true,
                    Some(value) if value.is_null() => item.folder_id.is_none(),
                    Some(value) => value.as_u64() == item.folder_id,
                }
        })
        .collect::<Vec<_>>();
    items.sort_by(|left, right| right.updated_at.cmp(&left.updated_at).then(left.id.cmp(&right.id)));
    let all = items.iter().map(http_metadata).collect::<Vec<_>>();
    let (page, has_more, next) = page_result(&all, offset, limit);
    tool_result(json!({ "items": page, "hasMore": has_more, "nextOffset": next }))
}

fn tool_create_http_collection(root: &PathBuf, args: &Value) -> Value {
    let Some(name) = get_string(args, "name") else {
        return invalid_input("name is required");
    };
    let name = name.trim();
    if let Some(issue) = entry_name_issue(name) {
        return invalid_name_failure(issue);
    }
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, mut http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    match http.create_folder(name, None) {
        Ok(id) => tool_result(json!({ "type": "http_collection", "id": id })),
        Err(_) => storage_failure("NAME_CONFLICT"),
    }
}

fn read_entries(args: &Value, key: &str) -> Vec<scripta_core::HttpKeyValue> {
    args.get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|entry| {
                    Some(scripta_core::HttpKeyValue {
                        key: entry.get("key").and_then(Value::as_str)?.to_string(),
                        value: entry.get("value").and_then(Value::as_str).unwrap_or_default().to_string(),
                        description: entry.get("description").and_then(Value::as_str).map(str::to_string),
                        enabled: entry.get("enabled").and_then(Value::as_bool),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn tool_create_http_request(root: &PathBuf, args: &Value) -> Value {
    let Some(name) = get_string(args, "name") else {
        return invalid_input("name is required");
    };
    let name = name.trim();
    if let Some(issue) = entry_name_issue(name) {
        return invalid_name_failure(issue);
    }
    let Some(url) = get_string(args, "url") else {
        return invalid_input("url is required");
    };
    let body = args.get("body").and_then(Value::as_str).map(str::to_string);
    let description = get_string(args, "description").unwrap_or("").to_string();
    if body.as_deref().unwrap_or("").len() + description.len() > CONTENT_LIMIT {
        return failure("CONTENT_TOO_LARGE", "Body plus description exceeds the 256 KiB limit.", false, json!({}));
    }
    let folder_id = if args.get("folderId").is_some_and(|value| value.is_null()) {
        None
    } else {
        args.get("folderId").and_then(Value::as_u64)
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, mut http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    if let Some(folder) = folder_id {
        if !http.folders().iter().any(|item| item.id == folder) {
            return storage_failure("FOLDER_NOT_FOUND");
        }
    }
    let id = match http.create_request(name, folder_id) {
        Ok(id) => id,
        Err(_) => return storage_failure("NAME_CONFLICT"),
    };
    let patch = scripta_core::HttpRequestPatch {
        method: get_string(args, "method").map(str::to_string),
        url: Some(url.trim().to_string()),
        headers: Some(read_entries(args, "headers")),
        query: Some(read_entries(args, "query")),
        body_type: get_string(args, "bodyType").map(str::to_string),
        body: body.map(Some),
        description: Some(description),
        ..Default::default()
    };
    if http.update_request(id, patch).is_err() {
        return failure(
            "PARTIAL_CREATE",
            "The request was created, but saving did not complete. Inspect this ID; do not retry creation automatically.",
            false,
            json!({ "type": "http_request", "id": id }),
        );
    }
    tool_result(json!({ "type": "http_request", "id": id }))
}

fn tool_update_http_request(root: &PathBuf, args: &Value, config: &McpConfig) -> Value {
    if let Some(disabled) = editing_disabled(config) {
        return disabled;
    }
    let (Some(id), Some(expected)) = (get_id(args, "id"), get_string(args, "expectedRevision")) else {
        return invalid_input("id and expectedRevision are required");
    };
    let Some(patch) = args.get("patch") else {
        return invalid_input("patch is required");
    };
    if !patch.as_object().is_some_and(|map| !map.is_empty()) {
        return invalid_input("Provide at least one field");
    }
    if let Some(name) = patch.get("name").and_then(Value::as_str) {
        if let Some(issue) = entry_name_issue(name.trim()) {
            return invalid_name_failure(issue);
        }
    }
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, mut http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(request) = http.request(id).cloned() else {
        return storage_failure("HTTP_REQUEST_NOT_FOUND");
    };
    if request.is_deleted != 0 || request.protocol.as_deref() == Some("websocket") {
        return storage_failure("HTTP_REQUEST_NOT_FOUND");
    }
    if http_request_content_revision(&request) != expected {
        return failure("CONFLICT", STALE_REVISION_MESSAGE, false, json!({}));
    }
    let body_type = patch
        .get("bodyType")
        .and_then(Value::as_str)
        .unwrap_or(&request.body_type)
        .to_string();
    if patch.get("body").is_some() && matches!(body_type.as_str(), "binary" | "multipart") {
        return failure(
            "UNSUPPORTED_BODY_TYPE",
            "Set a supported text bodyType before changing this request body.",
            false,
            json!({}),
        );
    }
    let final_body = if patch.get("body").is_some() {
        patch.get("body").and_then(Value::as_str).map(str::to_string)
    } else {
        request.body.clone()
    };
    let final_description = patch
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or(&request.description)
        .to_string();
    if final_body.as_deref().unwrap_or("").len() + final_description.len() > CONTENT_LIMIT {
        return storage_failure("CONTENT_TOO_LARGE");
    }
    let edit = scripta_core::HttpRequestPatch {
        name: patch.get("name").and_then(Value::as_str).map(|name| name.trim().to_string()),
        folder_id: patch.get("folderId").map(|value| value.as_u64()),
        method: patch.get("method").and_then(Value::as_str).map(str::to_string),
        url: patch.get("url").and_then(Value::as_str).map(str::to_string),
        headers: patch.get("headers").map(|_| read_entries(patch, "headers")),
        query: patch.get("query").map(|_| read_entries(patch, "query")),
        body_type: patch.get("bodyType").and_then(Value::as_str).map(str::to_string),
        body: patch.get("body").map(|value| value.as_str().map(str::to_string)),
        description: patch.get("description").and_then(Value::as_str).map(str::to_string),
        ..Default::default()
    };
    if http.update_request(id, edit).is_err() {
        return storage_failure("STORAGE_ERROR");
    }
    let actual = http.request(id).cloned();
    tool_result(json!({
        "type": "http_request",
        "id": id,
        "name": actual.as_ref().map(|item| item.name.clone()),
        "folderId": actual.as_ref().and_then(|item| item.folder_id),
        "contentRevision": actual.as_ref().map(|item| http_request_content_revision(item)),
    }))
}

fn tool_preview_http_request(root: &PathBuf, args: &Value) -> Value {
    let Some(id) = get_id(args, "id") else {
        return invalid_input("id is required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(request) = http.request(id).cloned() else {
        return storage_failure("HTTP_REQUEST_NOT_FOUND");
    };
    if request.is_deleted != 0 || request.protocol.as_deref() == Some("websocket") {
        return storage_failure("HTTP_REQUEST_NOT_FOUND");
    }
    let runtime_state = match &request.runtime {
        None => "ready",
        Some(runtime) => {
            let valid = runtime.get("version").and_then(|version| version.as_u64()).is_some_and(|version| version == 1 || version == 2)
                && runtime.get("extractions").map(|items| items.is_sequence()).unwrap_or(false)
                && runtime.get("assertions").map(|items| items.is_sequence()).unwrap_or(false);
            if valid { "ready" } else { "invalid" }
        }
    };
    if runtime_state != "ready" {
        return failure(
            "HTTP_RUNTIME_UNAVAILABLE",
            "Resolve the saved runtime configuration in massCode before previewing.",
            false,
            json!({}),
        );
    }
    let variables = http.active_environment_variables();
    let environment_id = http.active_environment_id();
    let resolved_url = scripta_core::interpolate_http_variables(&request.url, &variables);
    let (pre_request, post_response) = request
        .runtime
        .as_ref()
        .map(|runtime| {
            let pre = runtime.get("scripts").and_then(|scripts| scripts.get("preRequest")).and_then(serde_yaml::Value::as_str).unwrap_or("");
            let post = runtime.get("scripts").and_then(|scripts| scripts.get("postResponse")).and_then(serde_yaml::Value::as_str).unwrap_or("");
            ((!pre.trim().is_empty()), (!post.trim().is_empty()))
        })
        .unwrap_or((false, false));
    let scripts = if pre_request || post_response {
        vec![json!({ "source": "request", "id": id, "preRequest": pre_request, "postResponse": post_response, "trusted": false })]
    } else {
        Vec::new()
    };
    tool_result(json!({
        "contentRevision": http_request_content_revision(&request),
        "folderId": request.folder_id,
        "environmentId": environment_id,
        "method": request.method,
        "url": resolved_url,
        "auth": { "type": request.auth.kind },
        "headers": request.headers.len(),
        "query": request.query.len(),
        "bodyType": request.body_type,
        "bodyBytes": request.body.as_deref().unwrap_or("").len(),
        "transport": { "maxResponseBytes": CONTENT_LIMIT, "timeoutMs": 30_000u64.min(60_000u64) },
        "scripts": scripts,
    }))
}

static MCP_HTTP_EXECUTION_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn tool_execute_http_request(root: &PathBuf, args: &Value) -> Value {
    let Some(id) = get_id(args, "id") else {
        return invalid_input("id is required");
    };
    // upstream beginHttpExecution: one HTTP execution at a time across the app
    if MCP_HTTP_EXECUTION_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return failure(
            "HTTP_REQUEST_RUNNING",
            "Another HTTP request or collection run is in progress.",
            false,
            json!({}),
        );
    }
    let result = tool_execute_http_request_inner(root, args, id);
    MCP_HTTP_EXECUTION_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    result
}

fn tool_execute_http_request_inner(root: &PathBuf, args: &Value, id: u64) -> Value {
    let _ = args;
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, mut http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(request) = http.request(id).cloned() else {
        return storage_failure("HTTP_REQUEST_NOT_FOUND");
    };
    if request.is_deleted != 0 || request.protocol.as_deref() == Some("websocket") {
        return storage_failure("HTTP_REQUEST_NOT_FOUND");
    }
    if request.body_type == "binary"
        || (request.body_type == "multipart"
            && request.form_data.iter().any(|entry| entry.kind.as_deref() == Some("file") && entry.enabled != Some(false)))
    {
        return failure(
            "FILE_UPLOAD_UNSUPPORTED",
            "Send requests that upload local files from the massCode app.",
            false,
            json!({}),
        );
    }
    let (response, script_runs) =
        crate::mcp_execute_http_scripted(root, &mut http, request, 60_000, CONTENT_LIMIT as u64);
    let errored = response.error.is_some();
    let scripts: Vec<Value> = script_runs
        .iter()
        .map(|(label, execution)| {
            json!({
                "label": label,
                "error": execution.error,
                "tests": execution.tests.iter().map(|test| json!({
                    "name": test.name,
                    "ok": test.ok,
                })).collect::<Vec<_>>(),
                "logs": execution.logs,
                "variables": execution.variables.keys().collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut value = json!({
        "type": "http_request",
        "id": id,
        "status": response.status,
        "headers": response.headers,
        "body": response.body,
        "bodyKind": response.body_kind,
        "truncated": response.truncated,
        "error": response.error,
        "scripts": scripts,
        "historyId": Value::Null,
    });
    if errored {
        let mut result = tool_result(value);
        result.as_object_mut().map(|map| map.insert("isError".into(), json!(true)));
        return result;
    }
    value.as_object_mut().map(|map| {
        if let Some(latest) = http.history_entries(id).first() {
            map.insert("historyId".into(), json!(latest.id));
        }
    });
    tool_result(value)
}

fn tool_list_http_history(root: &PathBuf, args: &Value) -> Value {
    let (offset, limit) = pagination(args);
    let request_filter = get_id(args, "requestId");
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let mut entries = http.all_history_entries();
    entries.retain(|entry| request_filter.is_none() || entry.request_id == request_filter);
    entries.sort_by(|left, right| right.requested_at.cmp(&left.requested_at).then(right.id.cmp(&left.id)));
    let all = entries
        .iter()
        .map(|entry| {
            json!({
                "id": entry.id,
                "requestId": entry.request_id,
                "method": entry.method,
                "url": entry.url,
                "status": entry.status,
                "durationMs": entry.duration_ms,
                "sizeBytes": entry.size_bytes,
                "requestedAt": entry.requested_at,
                "error": entry.error,
                "hasResponse": true,
            })
        })
        .collect::<Vec<_>>();
    let (page, has_more, next) = page_result(&all, offset, limit);
    tool_result(json!({ "items": page, "hasMore": has_more, "nextOffset": next }))
}

fn tool_get_http_history(root: &PathBuf, args: &Value) -> Value {
    let Some(id) = get_id(args, "id") else {
        return invalid_input("id is required");
    };
    let Ok(service) = scripta_core::vault_service::shared_vault_service(root) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Ok((_vault_guard, _notes_guard, http)) = open_vaults(&service) else {
        return storage_failure("STORAGE_ERROR");
    };
    let Some(entry) = http.all_history_entries().into_iter().find(|entry| entry.id == id) else {
        return failure(
            "HISTORY_SNAPSHOT_UNAVAILABLE",
            "The saved history snapshot is unavailable. Inspect history in massCode.",
            false,
            json!({}),
        );
    };
    match http.history_full_snapshot(&entry) {
        Ok(snapshot) => tool_result(json!({
            "id": id,
            "request": snapshot.request,
            "response": snapshot.response,
        })),
        Err(_) => failure(
            "HISTORY_SNAPSHOT_UNAVAILABLE",
            "The saved history snapshot is unavailable. Inspect history in massCode.",
            false,
            json!({}),
        ),
    }
}

// ---------- zod-style argument validation ----------
// upstream parity: zod v4 messages verbatim, assembled as
// `Input validation error: Invalid arguments for tool {name}: {path}: {issue}, ...`
// emitted as an isError tool result rather than a JSON-RPC error.

fn zod_received(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn zod_type_matches(schema_type: &str, value: &Value) -> bool {
    match schema_type {
        "string" => value.is_string(),
        "integer" | "number" => value.is_number(),
        "boolean" => value.is_boolean(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        "null" => value.is_null(),
        _ => true,
    }
}

fn zod_display_type(schema_type: &str) -> &str {
    match schema_type {
        "integer" => "number",
        other => other,
    }
}

fn validate_zod_value(schema: &Value, value: &Value, path: &str, issues: &mut Vec<(String, String)>) {
    // nullable / union schemas: valid when any variant matches
    if let Some(variants) = schema.get("anyOf").and_then(Value::as_array) {
        if variants.iter().any(|variant| {
            let mut probe = Vec::new();
            validate_zod_value(variant, value, path, &mut probe);
            probe.is_empty()
        }) {
            return;
        }
        // fall through to validating against the first non-null variant so the
        // message mirrors zod's primary-type wording
        let primary = variants
            .iter()
            .find(|variant| variant.get("type").and_then(Value::as_str) != Some("null"))
            .unwrap_or(&variants[0]);
        validate_zod_value(primary, value, path, issues);
        // keep only the first issue for union mismatches, mirroring zod's
        // single invalid_type report
        issues.truncate(1);
        return;
    }
    let schema_type = schema.get("type").and_then(Value::as_str).unwrap_or("");
    if !schema_type.is_empty() && !zod_type_matches(schema_type, value) {
        issues.push((
            path.to_string(),
            format!(
                "Invalid input: expected {}, received {}",
                zod_display_type(schema_type),
                zod_received(value)
            ),
        ));
        return;
    }
    if let Some(options) = schema.get("enum").and_then(Value::as_array) {
        let matched = value
            .as_str()
            .is_some_and(|text| options.iter().any(|option| option.as_str() == Some(text)));
        if !matched {
            let joined = options
                .iter()
                .filter_map(Value::as_str)
                .map(|option| format!("\"{option}\""))
                .collect::<Vec<_>>()
                .join("|");
            issues.push((path.to_string(), format!("Invalid option: expected one of {joined}")));
            return;
        }
    }
    match schema_type {
        "string" => {
            if let Some(text) = value.as_str() {
                let length = text.chars().count();
                if let Some(min) = schema.get("minLength").and_then(Value::as_u64)
                    && length < min as usize
                {
                    issues.push((
                        path.to_string(),
                        format!("Too small: expected string to have >={min} characters"),
                    ));
                }
                if let Some(max) = schema.get("maxLength").and_then(Value::as_u64)
                    && length > max as usize
                {
                    issues.push((
                        path.to_string(),
                        format!("Too big: expected string to have <={max} characters"),
                    ));
                }
            }
        }
        "integer" | "number" => {
            if let Some(number) = value.as_f64() {
                if schema_type == "integer" && number.fract() != 0.0 {
                    issues.push((
                        path.to_string(),
                        "Invalid input: expected int, received number".to_string(),
                    ));
                    return;
                }
                if let Some(min) = schema.get("minimum").and_then(Value::as_f64)
                    && number < min
                {
                    // upstream ids use z.positive() (">0" wording) while
                    // pagination-style fields use z.min(n) (">=n"); positive
                    // fields are exactly the minimum-1-without-maximum ones.
                    let positive = min == 1.0 && schema.get("maximum").is_none();
                    let rendered = if min.fract() == 0.0 {
                        format!("{}", min as i64)
                    } else {
                        format!("{min}")
                    };
                    let message = if positive {
                        format!("Too small: expected number to be >{}", (rendered.parse::<i64>().unwrap_or(1)) - 1)
                    } else {
                        format!("Too small: expected number to be >={rendered}")
                    };
                    issues.push((path.to_string(), message));
                }
                if let Some(max) = schema.get("maximum").and_then(Value::as_f64)
                    && number > max
                {
                    let rendered = if max.fract() == 0.0 {
                        format!("{}", max as i64)
                    } else {
                        format!("{max}")
                    };
                    issues.push((
                        path.to_string(),
                        format!("Too big: expected number to be <={rendered}"),
                    ));
                }
            }
        }
        "array" => {
            if let Some(items) = value.as_array() {
                if let Some(max) = schema.get("maxItems").and_then(Value::as_u64)
                    && items.len() > max as usize
                {
                    issues.push((
                        path.to_string(),
                        format!("Too big: expected array to have <={max} items"),
                    ));
                }
                if let Some(item_schema) = schema.get("items") {
                    for (index, item) in items.iter().enumerate() {
                        let item_path = if path.is_empty() {
                            index.to_string()
                        } else {
                            format!("{path}.{index}")
                        };
                        validate_zod_value(item_schema, item, &item_path, issues);
                    }
                }
            }
        }
        "object" => validate_zod_object(schema, value, path, issues),
        _ => {}
    }
}

fn validate_zod_object(schema: &Value, value: &Value, path: &str, issues: &mut Vec<(String, String)>) {
    if !value.is_object() {
        issues.push((
            path.to_string(),
            format!("Invalid input: expected object, received {}", zod_received(value)),
        ));
        return;
    }
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return;
    };
    let required = schema
        .get("required")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for (key, prop_schema) in properties {
        let prop_path = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let present = value.get(key);
        match present {
            None if required.iter().any(|entry| entry.as_str() == Some(key)) => {
                let prop_type = prop_schema
                    .get("type")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        prop_schema
                            .get("anyOf")
                            .and_then(Value::as_array)
                            .and_then(|variants| {
                                variants
                                    .iter()
                                    .find(|variant| {
                                        variant.get("type").and_then(Value::as_str) != Some("null")
                                    })
                                    .and_then(|variant| variant.get("type"))
                                    .and_then(Value::as_str)
                            })
                    })
                    .unwrap_or("string");
                issues.push((
                    prop_path,
                    format!(
                        "Invalid input: expected {}, received undefined",
                        zod_display_type(prop_type)
                    ),
                ));
            }
            None => {}
            Some(prop_value) => validate_zod_value(prop_schema, prop_value, &prop_path, issues),
        }
    }
}

/// validate MCP tool arguments against the tool's JSON schema using zod v4
/// verbatim messages. Returns the full upstream error text when invalid.
fn validate_tool_arguments(name: &str, args: &Value) -> Option<String> {
    let schema = tool_schemas()
        .into_iter()
        .find(|tool| tool.get("name").and_then(Value::as_str) == Some(name))?
        .get("inputSchema")
        .cloned()?;
    let mut issues = Vec::new();
    validate_zod_object(&schema, args, "", &mut issues);
    if issues.is_empty() {
        return None;
    }
    let detail = issues
        .iter()
        .map(|(path, message)| {
            if path.is_empty() {
                message.clone()
            } else {
                format!("{path}: {message}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "Input validation error: Invalid arguments for tool {name}: {detail}"
    ))
}

// ---------- dispatch ----------

fn call_tool(root: &PathBuf, name: &str, args: &Value, config: &McpConfig) -> Value {
    match name {
        "search" => tool_search(root, args),
        "get_item" => tool_get_item(root, args),
        "list_structure" => tool_list_structure(root, args),
        "create_snippet" => tool_create_snippet(root, args),
        "create_note" => tool_create_note(root, args),
        "update_snippet" => tool_update_snippet(root, args, config),
        "update_note" => tool_update_note(root, args, config),
        "trash_item" => tool_trash_item(root, args, config),
        "get_note_links" => tool_get_note_links(root, args),
        "list_items" => tool_list_items(root, args),
        "create_folder" => tool_create_folder(root, args),
        "update_folder" => tool_update_folder(root, args, config),
        "delete_folder" => tool_delete_folder(root, args, config),
        "move_items" => tool_move_items(root, args, config),
        "restore_item" => tool_restore_item(root, args, config),
        "list_http_collections" => tool_list_http_collections(root),
        "list_http_requests" => tool_list_http_requests(root, args),
        "create_http_collection" => tool_create_http_collection(root, args),
        "create_http_request" => tool_create_http_request(root, args),
        "execute_http_request" => tool_execute_http_request(root, args),
        "update_http_request" => tool_update_http_request(root, args, config),
        "preview_http_request" => tool_preview_http_request(root, args),
        "list_http_history" => tool_list_http_history(root, args),
        "get_http_history" => tool_get_http_history(root, args),
        _ => failure("INVALID_INPUT", &format!("Unknown tool: {name}"), false, json!({})),
    }
}

include!("mcp_tools_schema.rs");

fn rpc_result(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn handle_jsonrpc(root: &PathBuf, message: &Value, config: &McpConfig) -> Option<Value> {
    let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let is_notification = message.get("id").is_none();
    match method {
        "initialize" => Some(rpc_result(id, json!({
            "protocolVersion": message
                .get("params")
                .and_then(|params| params.get("protocolVersion"))
                .and_then(Value::as_str)
                .unwrap_or("2025-03-26"),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "massCode", "version": env!("CARGO_PKG_VERSION") },
        }))),
        "notifications/initialized" | "notifications/cancelled" => None,
        "ping" => Some(rpc_result(id, json!({}))),
        "tools/list" => Some(rpc_result(id, json!({ "tools": tool_schemas() }))),
        "tools/call" => {
            let params = message.get("params").cloned().unwrap_or(json!({}));
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default();
            let empty = json!({});
            let args = params.get("arguments").unwrap_or(&empty);
            if let Some(message) = validate_tool_arguments(name, args) {
                let result =
                    json!({ "isError": true, "content": [{ "type": "text", "text": message }] });
                return Some(rpc_result(id, result));
            }
            let result = call_tool(root, name, args, config);
            Some(rpc_result(id, result))
        }
        _ if is_notification => None,
        _ => Some(rpc_error(id, -32601, "Method not found")),
    }
}

pub fn handle_mcp_request(
    mut request: tiny_http::Request,
    root: &PathBuf,
    port: u16,
    integration: &Arc<Mutex<ApiIntegrationConfig>>,
    config: &Arc<Mutex<McpConfig>>,
) {
    let config_snapshot = config.lock().expect("MCP config");
    if !config_snapshot.enabled {
        let _ = request.respond(error_response(403, "MCP is disabled"));
        return;
    }
    let allow_edits = config_snapshot.allow_edits;
    drop(config_snapshot);
    if !crate::api::integration_authorized_pub(&request, integration) {
        let _ = request.respond(error_response(401, "Unauthorized integration request"));
        return;
    }
    let origin = request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Origin"))
        .map(|header| header.value.as_str().to_string());
    if let Some(origin) = origin {
        if origin != format!("http://localhost:{port}") && origin != format!("http://127.0.0.1:{port}") {
            let _ = request.respond(error_response(403, "Forbidden request origin"));
            return;
        }
    }
    let method = request.method().clone();
    if !matches!(method, Method::Post | Method::Get | Method::Delete) {
        let response = error_response(405, "Method not allowed")
            .with_header("Allow: POST, GET, DELETE".parse::<tiny_http::Header>().expect("header"));
        let _ = request.respond(response);
        return;
    }
    if method == Method::Get {
        // Sessionless server: no SSE stream is offered, per the MCP
        // streamable-HTTP specification this is a 405.
        let response = error_response(405, "Method not allowed")
            .with_header("Allow: POST, GET, DELETE".parse::<tiny_http::Header>().expect("header"));
        let _ = request.respond(response);
        return;
    }
    if method == Method::Delete {
        let _ = request.respond(json_response(200, json!({})));
        return;
    }
    let mut body = Vec::new();
    let mut reader = request.as_reader();
    let mut buffer = [0u8; 8192];
    loop {
        match std::io::Read::read(&mut reader, &mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                body.extend_from_slice(&buffer[..read]);
                if body.len() > REQUEST_LIMIT {
                    let _ = request.respond(json_response(
                        413,
                        json!({ "code": "CONTENT_TOO_LARGE", "message": "Request exceeds the 2 MiB limit." }),
                    ));
                    return;
                }
            }
            Err(_) => {
                let _ = request.respond(error_response(400, "Invalid request body"));
                return;
            }
        }
    }
    let parsed = serde_json::from_slice::<Value>(&body);
    let scoped = McpConfig { enabled: true, allow_edits };
    match parsed {
        Ok(Value::Array(batch)) => {
            let responses = batch
                .iter()
                .filter_map(|message| handle_jsonrpc(root, message, &scoped))
                .collect::<Vec<_>>();
            if responses.is_empty() {
                let _ = request.respond(json_response(202, Value::Null));
            } else {
                let _ = request.respond(json_response(200, Value::Array(responses)));
            }
        }
        Ok(message) => match handle_jsonrpc(root, &message, &scoped) {
            Some(response) => {
                let _ = request.respond(json_response(200, response));
            }
            None => {
                let _ = request.respond(json_response(202, Value::Null));
            }
        },
        Err(_) => {
            let _ = request.respond(json_response(200, rpc_error(Value::Null, -32700, "Parse error")));
        }
    }
}

/// Serve MCP on stdio: newline-delimited JSON-RPC per the MCP stdio
/// transport spec. Unlike upstream's bridge this talks to the vault
/// in-process — no HTTP, no auth token, stdio is inherently local.
/// Edit capability follows the same default as the app's MCP config:
/// enabled, since a stdio client is exactly as privileged as the user.
pub fn serve_stdio(root: &PathBuf) {
    use std::io::{BufRead as _, Write as _};
    let config = McpConfig { enabled: true, allow_edits: true };
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(trimmed) else {
            let error = rpc_error(Value::Null, -32700, "Parse error");
            let mut out = stdout.lock();
            let _ = writeln!(out, "{error}");
            let _ = out.flush();
            continue;
        };
        // batches are valid JSON-RPC: process element-wise
        if let Value::Array(messages) = &message {
            let mut responses = Vec::new();
            for element in messages {
                if let Some(response) = handle_jsonrpc(root, element, &config) {
                    responses.push(response);
                }
            }
            if !responses.is_empty() {
                let mut out = stdout.lock();
                let _ = writeln!(out, "{}", Value::Array(responses));
                let _ = out.flush();
            }
            continue;
        }
        if let Some(response) = handle_jsonrpc(root, &message, &config) {
            let mut out = stdout.lock();
            let _ = writeln!(out, "{response}");
            let _ = out.flush();
        }
    }
}
