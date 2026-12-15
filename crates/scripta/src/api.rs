//! Loopback HTTP API compatible with massCode's local integration surface.
//!
//! The server intentionally binds only to localhost. Vault access goes through the same core
//! storage implementation as the desktop UI; each request opens the Markdown vault fresh so API
//! writes never bypass frontmatter/state persistence rules.

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use scripta_core::{
    ContentSortField, ContentSortOrder, CoreError, Folder, FolderPatch, FragmentPatch,
    HttpAuth, HttpFolder, HttpFolderPatch, HttpFormDataEntry, HttpImportEncoding, HttpImportFile,
    HttpKeyValue, HttpRequest, HttpRequestPatch, HttpRequestQuery, HttpVault,
    InternalLinkLookupItem, InternalLinkTargetKind, NewFragment, Note, NoteImportFile, NotePatch,
    NoteQuery, NotesVault, Snippet, SnippetImportFile, SnippetImportSource, SnippetPatch,
    SnippetQuery, Vault, apply_http_import_files, apply_obsidian_import, apply_vault_doctor,
    apply_vault_doctor_duplicate_decision, scan_vault_doctor, apply_snippet_import_result, build_internal_link_markdown, detect_snippet_import_source,
    fetch_github_gist_import, find_internal_links, preview_http_import_files,
    preview_obsidian_import, preview_snippet_import_result,
    resolve_internal_link_target,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use tiny_http::{Header, Method, Response, Server, StatusCode};

use crate::typebox::{self, Tb};

#[derive(Clone, Debug, Default)]
pub struct ApiIntegrationConfig {
    pub enabled: bool,
    pub token_hash: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ApiServerHandle {
    pub bound_port: Option<u16>,
    pub error: Option<String>,
}

pub fn generate_session_token() -> String {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    format!(
        "mc_session_{}",
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    )
}

pub fn generate_integration_token() -> (String, String, String) {
    let mut bytes = Vec::with_capacity(32);
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let token = format!(
        "mc_{}",
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, bytes)
    );
    let hash = format!("{:x}", Sha256::digest(token.as_bytes()));
    let preview = format!("{}...{}", &token[..5], &token[token.len() - 4..]);
    (token, hash, preview)
}

fn constant_time_eq(left: &str, right: &str) -> bool {
    let left = left.as_bytes();
    let right = right.as_bytes();
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0_u8, |acc, (left, right)| acc | (left ^ right))
        == 0
}

fn bearer_token(request: &tiny_http::Request) -> Option<&str> {
    request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Authorization"))
        .and_then(|header| {
            let value = header.value.as_str();
            (value.len() >= "bearer ".len()
                && value[.."bearer ".len()].eq_ignore_ascii_case("bearer "))
            .then(|| value["bearer ".len()..].trim())
        })
        .filter(|token| !token.is_empty())
}

fn session_authorized(request: &tiny_http::Request, session_token: &str) -> bool {
    bearer_token(request).is_some_and(|token| {
        constant_time_eq(
            &format!("{:x}", Sha256::digest(token.as_bytes())),
            &format!("{:x}", Sha256::digest(session_token.as_bytes())),
        )
    })
}

pub fn integration_authorized_pub(
    request: &tiny_http::Request,
    integration: &Arc<Mutex<ApiIntegrationConfig>>,
) -> bool {
    integration_authorized(request, integration)
}

fn integration_authorized(
    request: &tiny_http::Request,
    integration: &Arc<Mutex<ApiIntegrationConfig>>,
) -> bool {
    let Some(token) = bearer_token(request) else {
        return false;
    };
    let config = integration.lock().expect("API integration config");
    config.enabled
        && config.token_hash.as_deref().is_some_and(|hash| {
            constant_time_eq(&format!("{:x}", Sha256::digest(token.as_bytes())), hash)
        })
}

fn segments_for(path: &str) -> Vec<&str> {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .collect()
}

fn allowed_host(request: &tiny_http::Request, port: u16) -> bool {
    let Some(host) = request
        .headers()
        .iter()
        .find(|header| header.field.equiv("Host"))
        .map(|header| header.value.as_str().to_ascii_lowercase())
    else {
        return false;
    };
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

pub fn json_response(status: u16, value: serde_json::Value) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(value.to_string())
        .with_status_code(StatusCode(status))
        .with_header(
            Header::from_bytes(
                &b"Content-Type"[..],
                &b"application/json; charset=utf-8"[..],
            )
            .expect("content type header"),
        )
}

fn html_response(status: u16, body: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(body)
        .with_status_code(StatusCode(status))
        .with_header(
            Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..])
                .expect("content type header"),
        )
}

fn empty_cors_response(status: u16) -> Response<std::io::Empty> {
    Response::empty(StatusCode(status))
        .with_header(
            Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..])
                .expect("cors header"),
        )
        .with_header(
            Header::from_bytes(
                &b"Access-Control-Allow-Headers"[..],
                &b"Authorization, Content-Type"[..],
            )
            .expect("cors header"),
        )
        .with_header(
            Header::from_bytes(&b"Access-Control-Allow-Methods"[..], &b"POST, OPTIONS"[..])
                .expect("cors header"),
        )
}

fn json_cors_response(status: u16, value: serde_json::Value) -> Response<std::io::Cursor<Vec<u8>>> {
    json_response(status, value)
        .with_header(
            Header::from_bytes(&b"Access-Control-Allow-Origin"[..], &b"*"[..])
                .expect("cors header"),
        )
        .with_header(
            Header::from_bytes(
                &b"Access-Control-Allow-Headers"[..],
                &b"Authorization, Content-Type"[..],
            )
            .expect("cors header"),
        )
        .with_header(
            Header::from_bytes(&b"Access-Control-Allow-Methods"[..], &b"POST, OPTIONS"[..])
                .expect("cors header"),
        )
}

pub fn error_response(status: u16, message: impl Into<String>) -> Response<std::io::Cursor<Vec<u8>>> {
    json_response(status, json!({ "message": message.into() }))
}

/// upstream parity: Elysia emits validation failures as HTTP 422 with
/// `text/plain` content type carrying a pretty-printed JSON envelope.
fn validation_response(envelope: String) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(envelope)
        .with_status_code(StatusCode(422))
        .with_header(
            Header::from_bytes(&b"Content-Type"[..], &b"text/plain"[..])
                .expect("content type header"),
        )
}

/// upstream parity: malformed JSON bodies get a bare 400 "Bad Request".
fn bad_request_response() -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string("Bad Request")
        .with_status_code(StatusCode(400))
        .with_header(
            Header::from_bytes(&b"Content-Type"[..], &b"text/plain"[..])
                .expect("content type header"),
        )
}

/// read + clean + schema-validate a request body against an upstream
/// typebox-equivalent schema; on failure the caller responds with the
/// exact upstream 422 envelope.
fn read_schema_body(
    request: &mut tiny_http::Request,
    schema: &'static Tb,
) -> Result<serde_json::Value, Response<std::io::Cursor<Vec<u8>>>> {
    let value = read_json_body(request)?;
    match typebox::validate_or_clean("body", schema, value) {
        Ok(cleaned) => Ok(cleaned),
        Err(envelope) => Err(validation_response(envelope)),
    }
}

/// validate query params against an upstream query schema; params are
/// stringly-typed so number-typed slots are coerced first (elysia decode).
fn validate_query(
    schema: &'static Tb,
    params: &serde_json::Map<String, serde_json::Value>,
) -> Result<(), Response<std::io::Cursor<Vec<u8>>>> {
    match typebox::validate_query_body(schema, params) {
        Ok(()) => Ok(()),
        Err(envelope) => Err(validation_response(envelope)),
    }
}

/// upstream parity: `validateEntryName` from the markdown storage runtime,
/// verbatim per-kind messages. Returns the error response when invalid.
fn validate_api_entry_name(
    name: &str,
    kind: &str,
) -> Option<Response<std::io::Cursor<Vec<u8>>>> {
    use scripta_core::entry_name::{find_invalid_entry_name_chars, is_windows_reserved};
    let normalized = name.trim();
    if normalized.is_empty() || normalized == "." || normalized == ".." {
        return Some(error_response(400, format!("{kind} name is empty or invalid")));
    }
    if normalized.starts_with('.') {
        return Some(error_response(400, format!("{kind} name cannot start with a dot")));
    }
    if !find_invalid_entry_name_chars(normalized).is_empty() {
        return Some(error_response(400, format!("{kind} name contains invalid characters")));
    }
    if normalized.ends_with('.') || normalized.ends_with(' ') {
        return Some(error_response(400, format!("{kind} name cannot end with a space or dot")));
    }
    if is_windows_reserved(normalized) {
        return Some(error_response(400, format!("{kind} name is reserved on Windows")));
    }
    None
}

/// upstream parity: `assertNotReservedRootFolderName` — applies to the code
/// and notes folder spaces only; http collections skip it entirely.
fn reserved_root_folder_response(
    parent_id: Option<u64>,
    name: &str,
) -> Option<Response<std::io::Cursor<Vec<u8>>>> {
    let normalized = name.to_lowercase();
    if normalized == ".masscode" {
        return Some(error_response(400, "This folder name is reserved"));
    }
    const RESERVED_ROOT_NAMES: [&str; 7] =
        ["inbox", "trash", "code", "math", "notes", "http", "drawings"];
    if parent_id.is_none() && RESERVED_ROOT_NAMES.contains(&normalized.as_str()) {
        return Some(error_response(400, "This folder name is reserved for technical folder"));
    }
    None
}

/// upstream parity: the REST storage-error taxonomy — name conflicts map to
/// per-entity verbatim messages at 409, not-found variants to capitalized
/// bare entity messages at 404, everything else falls through to the
/// generic core mapping.
fn storage_error_response(error: CoreError, conflict_message: &str) -> Response<std::io::Cursor<Vec<u8>>> {
    match error {
        CoreError::NameConflict(_) => error_response(409, conflict_message),
        CoreError::FolderNotFound(_) => error_response(404, "Folder not found"),
        CoreError::SnippetNotFound(_) => error_response(404, "Snippet not found"),
        CoreError::NoteNotFound(_) => error_response(404, "Note not found"),
        CoreError::FragmentNotFound(_) => error_response(404, "Fragment not found"),
        CoreError::TagNotFound(_) => error_response(404, "Tag not found"),
        other => core_error_response(other),
    }
}

fn core_error_response(error: CoreError) -> Response<std::io::Cursor<Vec<u8>>> {
    match error {
        CoreError::NameConflict(message) => error_response(409, message),
        CoreError::FolderNotFound(_)
        | CoreError::SnippetNotFound(_)
        | CoreError::FragmentNotFound(_)
        | CoreError::TagNotFound(_)
        | CoreError::NoteNotFound(_) => error_response(404, error.to_string()),
        CoreError::InvalidInput(message) if message.starts_with("need at least one field") => {
            error_response(400, "Need at least one field to update")
        }
        CoreError::InvalidInput(message) => error_response(400, message),
        CoreError::InvalidName(message) => error_response(400, message),
        other => error_response(500, other.to_string()),
    }
}

fn with_vault<T>(
    root: &PathBuf,
    action: impl FnOnce(&mut Vault) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    // the shared service scans once per process instead of per request;
    // on the 1000-snippet benchmark corpus this removes a measured 155 ms
    // floor from every operation.
    let service = scripta_core::vault_service::shared_vault_service(root)?;
    service.with_vault(action)
}

fn snippet_json(vault: &Vault, snippet: &Snippet, include_values: bool) -> serde_json::Value {
    let tags = snippet
        .tags
        .iter()
        .filter_map(|id| vault.tags().iter().find(|tag| tag.id == *id))
        .map(|tag| json!({ "id": tag.id, "name": tag.name }))
        .collect::<Vec<_>>();
    let folder = snippet.folder_id.and_then(|id| {
        vault
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .map(|folder| json!({ "id": folder.id, "name": folder.name }))
    });
    let contents = snippet
        .fragments
        .iter()
        .map(|fragment| {
            if include_values {
                json!({
                    "id": fragment.id,
                    "label": fragment.label,
                    "value": fragment.value,
                    "language": fragment.language,
                })
            } else {
                json!({
                    "id": fragment.id,
                    "label": fragment.label,
                    "language": fragment.language,
                })
            }
        })
        .collect::<Vec<_>>();
    json!({
        "id": snippet.id,
        "name": snippet.name,
        "description": snippet.description,
        "tags": tags,
        "folder": folder,
        "isFavorites": snippet.is_favorites,
        "isDeleted": snippet.is_deleted,
        "createdAt": snippet.created_at,
        "updatedAt": snippet.updated_at,
        "contents": contents,
    })
}

fn folder_json(folder: &Folder) -> serde_json::Value {
    json!({
        "id": folder.id,
        "name": folder.name,
        "createdAt": folder.created_at,
        "updatedAt": folder.updated_at,
        "icon": folder.icon,
        "parentId": folder.parent_id,
        "isOpen": folder.is_open,
        "defaultLanguage": folder.default_language,
        "orderIndex": folder.order_index,
    })
}

fn folder_tree_json(folders: &[Folder], parent_id: Option<u64>) -> Vec<serde_json::Value> {
    let mut children = folders
        .iter()
        .filter(|folder| folder.parent_id == parent_id)
        .collect::<Vec<_>>();
    children.sort_by_key(|folder| (folder.order_index, folder.id));
    children
        .into_iter()
        .map(|folder| {
            let mut value = folder_json(folder);
            value["children"] =
                serde_json::Value::Array(folder_tree_json(folders, Some(folder.id)));
            value
        })
        .collect()
}

fn with_notes_vault<T>(
    root: &PathBuf,
    action: impl FnOnce(&mut NotesVault) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    let service = scripta_core::vault_service::shared_vault_service(root)?;
    service.with_notes(action)
}

fn yaml_to_json(value: &serde_yaml::Value) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

fn json_to_yaml(value: &serde_json::Value) -> serde_yaml::Value {
    serde_yaml::to_value(value).unwrap_or(serde_yaml::Value::Null)
}

fn note_json(notes: &NotesVault, note: &Note, include_content: bool) -> serde_json::Value {
    let tags = note
        .tags
        .iter()
        .filter_map(|id| notes.tags().iter().find(|tag| tag.id == *id))
        .map(|tag| json!({ "id": tag.id, "name": tag.name }))
        .collect::<Vec<_>>();
    let folder = note.folder_id.and_then(|id| {
        notes
            .folders()
            .iter()
            .find(|folder| folder.id == id)
            .map(|folder| json!({ "id": folder.id, "name": folder.name }))
    });
    let properties = note
        .properties
        .iter()
        .map(|(key, value)| (key.clone(), yaml_to_json(value)))
        .collect::<serde_json::Map<_, _>>();
    let mut value = json!({
        "id": note.id,
        "name": note.name,
        "description": note.description,
        "properties": properties,
        "tags": tags,
        "folder": folder,
        "isFavorites": note.is_favorites,
        "isDeleted": note.is_deleted,
        "createdAt": note.created_at,
        "updatedAt": note.updated_at,
    });
    if include_content {
        value["content"] = serde_json::Value::String(note.content.clone());
    }
    value
}

fn note_folder_json(folder: &Folder) -> serde_json::Value {
    json!({
        "id": folder.id,
        "name": folder.name,
        "createdAt": folder.created_at,
        "updatedAt": folder.updated_at,
        "icon": folder.icon,
        "parentId": folder.parent_id,
        "isOpen": folder.is_open,
        "orderIndex": folder.order_index,
    })
}

fn note_folder_tree_json(folders: &[Folder], parent_id: Option<u64>) -> Vec<serde_json::Value> {
    let mut children = folders
        .iter()
        .filter(|folder| folder.parent_id == parent_id)
        .collect::<Vec<_>>();
    children.sort_by_key(|folder| (folder.order_index, folder.id));
    children
        .into_iter()
        .map(|folder| {
            let mut value = note_folder_json(folder);
            value["children"] =
                serde_json::Value::Array(note_folder_tree_json(folders, Some(folder.id)));
            value
        })
        .collect()
}

fn note_system_frontmatter_key(key: &str) -> bool {
    matches!(
        key,
        "createdAt"
            | "description"
            | "folderId"
            | "id"
            | "isDeleted"
            | "isFavorites"
            | "name"
            | "tags"
            | "updatedAt"
    )
}

fn note_query_from_pairs(
    query_pairs: &std::collections::HashMap<std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>>,
) -> NoteQuery {
    NoteQuery {
        search: query_pairs.get("search").map(|value| value.to_string()),
        search_name_only: parse_bool_number(
            query_pairs
                .get("searchNameOnly")
                .map(|value| value.as_ref()),
        ) == Some(1),
        folder_id: query_pairs
            .get("folderId")
            .and_then(|value| value.parse().ok()),
        tag_id: query_pairs
            .get("tagId")
            .and_then(|value| value.parse().ok()),
        is_favorites: parse_bool_number(query_pairs.get("isFavorites").map(|value| value.as_ref())),
        is_deleted: parse_bool_number(query_pairs.get("isDeleted").map(|value| value.as_ref())),
        is_inbox: parse_bool_number(query_pairs.get("isInbox").map(|value| value.as_ref()))
            .map(|value| value == 1),
        property_type: query_pairs
            .get("propertyType")
            .map(|value| value.to_string()),
        property_status: query_pairs
            .get("propertyStatus")
            .map(|value| value.to_string()),
        property_status_not: query_pairs
            .get("propertyStatusNot")
            .map(|value| value.to_string()),
        property_due: query_pairs
            .get("propertyDue")
            .and_then(|value| match value.as_ref() {
                "today" | "upcoming" => Some(value.to_string()),
                _ => None,
            }),
        hide_completed_tasks: parse_bool_number(
            query_pairs
                .get("hideCompletedTasks")
                .map(|value| value.as_ref()),
        ),
        sort: query_sort_field(query_pairs.get("sort").map(|value| value.as_ref())),
        order: query_sort_order(query_pairs.get("order").map(|value| value.as_ref())),
    }
}

fn with_http_vault<T>(
    root: &PathBuf,
    action: impl FnOnce(&mut HttpVault) -> Result<T, CoreError>,
) -> Result<T, CoreError> {
    let service = scripta_core::vault_service::shared_vault_service(root)?;
    service.with_http(action)
}

fn json_sha256(value: &serde_json::Value) -> String {
    let serialized = serde_json::to_string(value).unwrap_or_default();
    format!("{:x}", Sha256::digest(serialized.as_bytes()))
}

fn http_request_content_revision(request: &HttpRequest) -> String {
    json_sha256(&json!({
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

fn empty_http_runtime_json() -> serde_json::Value {
    json!({ "version": 1, "extractions": [], "assertions": [] })
}

fn http_runtime_revision(value: &serde_yaml::Value) -> String {
    let serialized = serde_yaml::to_string(value).unwrap_or_default();
    format!("{:x}", Sha256::digest(serialized.as_bytes()))
}

fn http_runtime_read(request: &HttpRequest) -> (serde_json::Value, &'static str, Option<String>) {
    let Some(runtime) = &request.runtime else {
        return (
            empty_http_runtime_json(),
            "ready",
            Some("missing".into()),
        );
    };
    let version = runtime
        .as_mapping()
        .and_then(|mapping| {
            mapping.get(serde_yaml::Value::String("version".into()))
        })
        .and_then(|value| value.as_u64().or_else(|| value.as_i64().map(|value| value as u64)));
    if version.is_some_and(|version| version != 1 && version != 2) {
        return (serde_json::Value::Null, "unsupported", None);
    }
    if version.is_none() {
        return (serde_json::Value::Null, "invalid", None);
    }
    (
        yaml_to_json(runtime),
        "ready",
        Some(http_runtime_revision(runtime)),
    )
}

fn http_request_json(request: &HttpRequest, include_content: bool) -> serde_json::Value {
    let path = request.path.to_string_lossy().replace('\\', "/");
    let mut value = json!({
        "id": request.id,
        "name": request.name,
        "folderId": request.folder_id,
        "method": request.method,
        "url": request.url,
        "headers": request.headers,
        "query": request.query,
        "bodyType": request.body_type,
        "formData": request.form_data,
        "auth": request.auth,
        "description": request.description,
        "filePath": path,
        "isFavorites": request.is_favorites,
        "isDeleted": request.is_deleted,
        "createdAt": request.created_at,
        "updatedAt": request.updated_at,
    });
    if let Some(protocol) = &request.protocol {
        value["protocol"] = serde_json::Value::String(protocol.clone());
    }
    if include_content {
        let (runtime, runtime_state, runtime_revision) = http_runtime_read(request);
        value["contentRevision"] = serde_json::Value::String(http_request_content_revision(request));
        value["runtimeRevision"] = runtime_revision
            .map(serde_json::Value::String)
            .unwrap_or(serde_json::Value::Null);
        value["runtime"] = runtime;
        value["runtimeState"] = serde_json::Value::String(runtime_state.into());
        value["body"] = request
            .body
            .clone()
            .map(serde_json::Value::String)
            .unwrap_or(serde_json::Value::Null);
    }
    value
}

fn valid_http_runtime_shape(value: &serde_json::Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let version_valid = matches!(object.get("version").and_then(|value| value.as_u64()), Some(1 | 2));
    let extractions_valid = object
        .get("extractions")
        .and_then(|value| value.as_array())
        .is_some_and(|items| {
            items.len() <= 100
                && items.iter().all(|item| {
                    item.get("name").and_then(|value| value.as_str()).is_some_and(|value| !value.trim().is_empty())
                        && matches!(item.get("source").and_then(|value| value.as_str()), Some("json" | "header"))
                        && item.get("path").and_then(|value| value.as_str()).is_some()
                })
        });
    let assertions_valid = object
        .get("assertions")
        .and_then(|value| value.as_array())
        .is_some_and(|items| {
            items.len() <= 100
                && items.iter().all(|item| {
                    item.get("name").and_then(|value| value.as_str()).is_some_and(|value| !value.trim().is_empty())
                        && matches!(
                            item.get("source").and_then(|value| value.as_str()),
                            Some("json" | "header" | "status" | "durationMs")
                        )
                        && item.get("operator").and_then(|value| value.as_str()).is_some()
                })
        });
    let scripts_valid = !object.contains_key("scripts")
        || matches!(object.get("version").and_then(|value| value.as_u64()), Some(2));
    version_valid && extractions_valid && assertions_valid && scripts_valid
}

fn http_folder_json(folder: &HttpFolder) -> serde_json::Value {
    let mut value = json!({
        "id": folder.id,
        "name": folder.name,
        "icon": folder.icon,
        "createdAt": folder.created_at,
        "updatedAt": folder.updated_at,
        "parentId": folder.parent_id,
        "isOpen": folder.is_open,
        "orderIndex": folder.order_index,
    });
    if let Some(config) = &folder.collection_config {
        value["collectionConfig"] = yaml_to_json(config);
        value["collectionConfigState"] = serde_json::Value::String(
            if config.as_mapping().is_some() { "ready" } else { "invalid" }.into(),
        );
    }
    value
}

fn http_folder_tree_json(folders: &[HttpFolder], parent_id: Option<u64>) -> Vec<serde_json::Value> {
    let mut children = folders
        .iter()
        .filter(|folder| folder.parent_id == parent_id)
        .collect::<Vec<_>>();
    children.sort_by_key(|folder| (folder.order_index, folder.id));
    children
        .into_iter()
        .map(|folder| {
            let mut value = http_folder_json(folder);
            value["children"] =
                serde_json::Value::Array(http_folder_tree_json(folders, Some(folder.id)));
            value
        })
        .collect()
}

/// Upstream `GET /http-environments` semantics: secret values never leave the
/// process — secret-keyed variables are stripped from the listing, and
/// `missingSecretKeys` reports keys with nothing usable in the keyring.
fn http_environment_json(
    root: &std::path::Path,
    environment: &scripta_core::HttpEnvironment,
) -> serde_json::Value {
    let variables: serde_json::Map<String, serde_json::Value> = environment
        .variables
        .iter()
        .filter(|(key, _)| !environment.secret_keys.iter().any(|secret| secret == *key))
        .map(|(key, value)| (key.clone(), serde_json::Value::String(value.clone())))
        .collect();
    let service = format!(
        "scripta-http-secrets-{}",
        format!("{:x}", Sha256::digest(
            std::fs::canonicalize(root)
                .unwrap_or_else(|_| root.to_path_buf())
                .display()
                .to_string()
                .as_bytes()
        ))
    );
    let storage = environment
        .secret_storage_id
        .clone()
        .unwrap_or_else(|| environment.id.to_string());
    let missing: Vec<String> = environment
        .secret_keys
        .iter()
        .filter(|key| {
            keyring::Entry::new(&service, &format!("{storage}/{key}"))
                .and_then(|entry| entry.get_password())
                .is_err()
        })
        .cloned()
        .collect();
    json!({
        "id": environment.id,
        "name": environment.name,
        "variables": variables,
        "secretKeys": environment.secret_keys,
        "missingSecretKeys": missing,
        "createdAt": environment.created_at,
        "updatedAt": environment.updated_at,
    })
}

fn http_query_from_pairs(
    query_pairs: &std::collections::HashMap<std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>>,
) -> HttpRequestQuery {
    HttpRequestQuery {
        folder_id: query_pairs
            .get("folderId")
            .and_then(|value| value.parse().ok()),
        is_favorites: parse_bool_number(
            query_pairs.get("isFavorites").map(|value| value.as_ref()),
        ),
        is_deleted: parse_bool_number(query_pairs.get("isDeleted").map(|value| value.as_ref()))
            .or(Some(0)),
        is_inbox: parse_bool_number(query_pairs.get("isInbox").map(|value| value.as_ref()))
            .map(|value| value == 1),
        search: query_pairs.get("search").map(|value| value.to_string()),
        search_name_only: parse_bool_number(
            query_pairs
                .get("searchNameOnly")
                .map(|value| value.as_ref()),
        ) == Some(1),
        sort: query_sort_field(query_pairs.get("sort").map(|value| value.as_ref())),
        order: query_sort_order(query_pairs.get("order").map(|value| value.as_ref())),
    }
}

fn folder_path_map(entries: &[(u64, String, Option<u64>)]) -> std::collections::HashMap<u64, String> {
    let by_id = entries
        .iter()
        .map(|(id, name, parent)| (*id, (name.clone(), *parent)))
        .collect::<std::collections::HashMap<_, _>>();
    let mut paths = std::collections::HashMap::new();
    for (id, _) in &by_id {
        let mut parts = Vec::new();
        let mut cursor = Some(*id);
        let mut guard = 0usize;
        while let Some(current) = cursor {
            guard += 1;
            if guard > entries.len() + 1 {
                break;
            }
            let Some((name, parent)) = by_id.get(&current) else {
                break;
            };
            parts.push(name.clone());
            cursor = *parent;
        }
        parts.reverse();
        paths.insert(*id, parts.join("/"));
    }
    paths
}

fn note_folder_ref_json(folders: &[(u64, String, Option<u64>)], folder_id: Option<u64>) -> serde_json::Value {
    folder_id
        .and_then(|id| folders.iter().find(|folder| folder.0 == id))
        .map(|folder| json!({ "id": folder.0, "name": folder.1 }))
        .unwrap_or(serde_json::Value::Null)
}

struct NotesGraphData {
    nodes: Vec<serde_json::Value>,
    edges: Vec<serde_json::Value>,
    incoming: std::collections::HashMap<u64, u64>,
}

fn build_notes_graph_data(
    notes: &[Note],
    note_folder_paths: &std::collections::HashMap<u64, String>,
    http_requests: &[HttpRequest],
    http_folder_paths: &std::collections::HashMap<u64, String>,
    snippet_items: &[(u64, String)],
) -> NotesGraphData {
    let mut items = Vec::new();
    for (id, name) in snippet_items {
        items.push(InternalLinkLookupItem {
            id: *id,
            kind: InternalLinkTargetKind::Snippet,
            name: name.clone(),
            folder_path: String::new(),
        });
    }
    for note in notes {
        items.push(InternalLinkLookupItem {
            id: note.id,
            kind: InternalLinkTargetKind::Note,
            name: note.name.clone(),
            folder_path: note
                .folder_id
                .and_then(|id| note_folder_paths.get(&id).cloned())
                .unwrap_or_default(),
        });
    }
    for request in http_requests {
        items.push(InternalLinkLookupItem {
            id: request.id,
            kind: InternalLinkTargetKind::HttpRequest,
            name: request.name.clone(),
            folder_path: request
                .folder_id
                .and_then(|id| http_folder_paths.get(&id).cloned())
                .unwrap_or_default(),
        });
    }

    let note_ids = notes.iter().map(|note| note.id).collect::<std::collections::HashSet<_>>();
    let mut incoming = std::collections::HashMap::<u64, u64>::new();
    let mut edge_keys = std::collections::HashSet::new();
    let mut edges = Vec::new();
    for note in notes {
        let linker_path = note
            .folder_id
            .and_then(|id| note_folder_paths.get(&id).cloned())
            .unwrap_or_default();
        for link in find_internal_links(&note.content) {
            if link.planned_target.is_some() {
                continue;
            }
            let target = if let Some((kind, id)) = link.legacy_target {
                (kind == InternalLinkTargetKind::Note && note_ids.contains(&id)).then_some(id)
            } else {
                resolve_internal_link_target(&link.target, &items, &linker_path).and_then(
                    |(kind, id)| (kind == InternalLinkTargetKind::Note).then_some(id),
                )
            };
            let Some(target_id) = target else {
                continue;
            };
            if target_id == note.id || !edge_keys.insert((note.id, target_id)) {
                continue;
            }
            edges.push(json!({ "source": note.id, "target": target_id }));
            *incoming.entry(target_id).or_insert(0) += 1;
        }
    }

    let nodes = notes
        .iter()
        .map(|note| {
            json!({
                "id": note.id,
                "name": note.name,
                "folderId": note.folder_id,
                "incomingLinksCount": incoming.get(&note.id).copied().unwrap_or(0),
                "tagIds": note.tags,
            })
        })
        .collect();
    NotesGraphData { nodes, edges, incoming }
}

type NoteFolderTuple = (u64, String, Option<u64>);

fn graph_notes_and_items(root: &PathBuf) -> Result<(Vec<Note>, Vec<(u64, String)>, Vec<HttpRequest>, Vec<NoteFolderTuple>), CoreError> {
    let (notes, note_folders) = with_notes_vault(root, |vault| {
        Ok((
            vault
                .notes()
                .iter()
                .filter(|note| note.is_deleted == 0)
                .cloned()
                .collect::<Vec<_>>(),
            vault
                .folders()
                .iter()
                .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
                .collect::<Vec<_>>(),
        ))
    })?;
    let snippets = with_vault(root, |vault| {
        Ok(vault
            .snippets()
            .iter()
            .filter(|snippet| snippet.is_deleted == 0)
            .map(|snippet| (snippet.id, snippet.name.clone()))
            .collect::<Vec<_>>())
    })?;
    let http_requests = with_http_vault(root, |vault| {
        Ok(vault
            .requests()
            .iter()
            .filter(|request| request.is_deleted == 0)
            .cloned()
            .collect::<Vec<_>>())
    })?;
    Ok((notes, snippets, http_requests, note_folders))
}

fn import_warning_json(warning: &str) -> serde_json::Value {
    if let Some((source, message)) = warning.split_once(": ") {
        json!({ "message": message, "source": source })
    } else {
        json!({ "message": warning, "source": "" })
    }
}

fn structured_import_warning_json(warning: &str) -> serde_json::Value {
    if let Some((source, message)) = warning.split_once(": ") {
        json!({ "code": "import-warning", "source": source, "details": { "message": message } })
    } else {
        json!({ "code": "import-warning", "source": "", "details": { "message": warning } })
    }
}

fn body_import_files(body: &serde_json::Value) -> Vec<(String, String, bool, String)> {
    body.get("files")
        .and_then(|value| value.as_array())
        .map(|files| {
            files
                .iter()
                .filter_map(|file| {
                    let name = file.get("name").and_then(|value| value.as_str())?.to_string();
                    let content = file
                        .get("content")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string();
                    let base64 =
                        file.get("encoding").and_then(|value| value.as_str()) == Some("base64");
                    let relative_path = file
                        .get("relativePath")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string();
                    Some((name, content, base64, relative_path))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn http_import_files_from_body(body: &serde_json::Value) -> Result<Vec<HttpImportFile>, String> {
    let mut files = Vec::new();
    for (name, content, base64, _relative) in body_import_files(body) {
        let is_zip = name.to_ascii_lowercase().ends_with(".zip");
        if base64 && !is_zip {
            let bytes = base64::Engine::decode(
                &base64::engine::general_purpose::STANDARD,
                content.as_bytes(),
            )
            .map_err(|_| format!("{name}: invalid base64 import content"))?;
            files.push(HttpImportFile {
                name,
                content: String::from_utf8_lossy(&bytes).to_string(),
                encoding: HttpImportEncoding::Text,
            });
        } else {
            files.push(HttpImportFile {
                name,
                content,
                encoding: if base64 {
                    HttpImportEncoding::Base64
                } else {
                    HttpImportEncoding::Text
                },
            });
        }
    }
    Ok(files)
}

fn unique_http_child_name(
    vault: &HttpVault,
    parent_id: Option<u64>,
    base: &str,
    folder: bool,
) -> String {
    // upstream `withSuffix`: plain name first, then `name 1`, `name 2`, ...
    let mut name = base.to_string();
    let mut suffix = 1u32;
    loop {
        let conflict = if folder {
            vault.folders().iter().any(|item| {
                item.parent_id == parent_id && item.name.eq_ignore_ascii_case(&name)
            })
        } else {
            vault.requests().iter().any(|item| {
                item.folder_id == parent_id
                    && item.is_deleted == 0
                    && item.name.eq_ignore_ascii_case(&name)
            })
        };
        if !conflict {
            return name;
        }
        name = format!("{base} {suffix}");
        suffix += 1;
    }
}

fn copy_http_request_into(
    temp: &HttpVault,
    real: &mut HttpVault,
    request_id: u64,
    folder_id: Option<u64>,
) -> Result<(), CoreError> {
    let request = temp
        .requests()
        .iter()
        .find(|request| request.id == request_id)
        .ok_or(CoreError::InvalidInput("imported request missing"))?
        .clone();
    let name = unique_http_child_name(real, folder_id, &request.name, false);
    let id = real.create_request(&name, folder_id)?;
    real.update_request(
        id,
        HttpRequestPatch {
            protocol: Some(request.protocol.clone()),
            method: Some(request.method.clone()),
            url: Some(request.url.clone()),
            headers: Some(request.headers.clone()),
            query: Some(request.query.clone()),
            body_type: Some(request.body_type.clone()),
            body: Some(request.body.clone()),
            form_data: Some(request.form_data.clone()),
            auth: Some(request.auth.clone()),
            runtime: Some(request.runtime.clone()),
            description: Some(request.description.clone()),
            is_favorites: Some(request.is_favorites),
            ..HttpRequestPatch::default()
        },
    )
}

fn copy_http_folder_into(
    temp: &HttpVault,
    real: &mut HttpVault,
    temp_folder_id: u64,
    real_parent: Option<u64>,
    counts: &mut (usize, usize),
) -> Result<u64, CoreError> {
    let folder = temp
        .folders()
        .iter()
        .find(|folder| folder.id == temp_folder_id)
        .ok_or(CoreError::InvalidInput("imported folder missing"))?
        .clone();
    let name = unique_http_child_name(real, real_parent, &folder.name, true);
    let new_id = real.create_folder(&name, real_parent)?;
    let mut patch = HttpFolderPatch::default();
    if folder.icon.is_some() {
        patch.icon = Some(folder.icon.clone());
    }
    if folder.collection_config.is_some() {
        patch.collection_config = Some(folder.collection_config.clone());
    }
    if patch != HttpFolderPatch::default() {
        real.update_folder(new_id, patch)?;
    }
    counts.0 += 1;
    for request in temp
        .requests()
        .iter()
        .filter(|request| request.folder_id == Some(temp_folder_id))
        .map(|request| request.id)
        .collect::<Vec<_>>()
    {
        copy_http_request_into(temp, real, request, Some(new_id))?;
        counts.1 += 1;
    }
    for child in temp
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == Some(temp_folder_id))
        .map(|folder| folder.id)
        .collect::<Vec<_>>()
    {
        copy_http_folder_into(temp, real, child, Some(new_id), counts)?;
    }
    Ok(new_id)
}

fn apply_http_import_api(
    root: &PathBuf,
    files: &[HttpImportFile],
    selected_collections: Option<&Vec<u64>>,
    selected_environments: Option<&Vec<u64>>,
) -> Result<serde_json::Value, CoreError> {
    let temp_root = std::env::temp_dir().join(format!(
        "scripta-api-import-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_root).map_err(|_error| CoreError::InvalidInput("import preview workspace unavailable"))?;
    let result = (|| {
        let mut temp = HttpVault::open(&temp_root)?;
        let summary = apply_http_import_files(&mut temp, files)?;
        let collection_ids = temp
            .folders()
            .iter()
            .filter(|folder| folder.parent_id.is_none())
            .map(|folder| folder.id)
            .collect::<Vec<_>>();
        let environment_ids = temp
            .environments()
            .iter()
            .map(|environment| environment.id)
            .collect::<Vec<_>>();
        with_http_vault(root, |real| {
        let mut counts = (0usize, 0usize);
        let mut collections_created = 0usize;
        let mut created_names = Vec::new();
        for (index, folder_id) in collection_ids.iter().enumerate() {
            let selected = selected_collections
                .is_none_or(|selection| selection.contains(&(index as u64)));
            if !selected {
                continue;
            }
            let copied_id = copy_http_folder_into(&temp, real, *folder_id, None, &mut counts)?;
            collections_created += 1;
            if let Some(folder) = real.folders().iter().find(|folder| folder.id == copied_id) {
                created_names.push(folder.name.clone());
            }
        }
        let mut environments_created = 0usize;
        for (index, environment_id) in environment_ids.iter().enumerate() {
            let selected = selected_environments
                .is_none_or(|selection| selection.contains(&(index as u64)));
            if !selected {
                continue;
            }
            if let Some(environment) = temp
                .environments()
                .iter()
                .find(|environment| environment.id == *environment_id)
            {
                // upstream createUniqueEnvironment: `name 1`-style dedupe on conflict
                let mut candidate = environment.name.clone();
                for suffix in 1..=10_000u32 {
                    if real
                        .create_environment(&candidate, environment.variables.clone())
                        .is_ok()
                    {
                        environments_created += 1;
                        break;
                    }
                    candidate = format!("{} {suffix}", environment.name);
                }
            }
        }
        Ok(json!({
            "collections": collections_created,
            "createdCollectionNames": created_names,
            "environments": environments_created,
            "folders": counts.0,
            "requests": counts.1,
            "warnings": summary
                .warnings
                .iter()
                .map(|warning| import_warning_json(warning))
                .collect::<Vec<_>>(),
        }))
        })
    })();
    let _ = std::fs::remove_dir_all(&temp_root);
    result
}

fn http_import_preview_json(preview: scripta_core::HttpImportPreview) -> serde_json::Value {
    json!({
        "collections": preview
            .collections
            .iter()
            .enumerate()
            .map(|(index, collection)| {
                json!({
                    "index": index,
                    "name": collection.name,
                    "folders": collection.folders,
                    "requests": collection.requests,
                    "runtime": collection
                        .runtime
                        .iter()
                        .map(|request| {
                            json!({
                                "name": request.name,
                                "assertions": request.assertions,
                                "scripts": request.scripts,
                            })
                        })
                        .collect::<Vec<_>>(),
                })
            })
            .collect::<Vec<_>>(),
        "environments": preview
            .environments
            .iter()
            .enumerate()
            .map(|(index, environment)| {
                json!({
                    "index": index,
                    "name": environment.name,
                    "variables": environment.variables,
                })
            })
            .collect::<Vec<_>>(),
        "warnings": preview
            .warnings
            .iter()
            .map(|warning| import_warning_json(warning))
            .collect::<Vec<_>>(),
    })
}

fn read_json_body(
    request: &mut tiny_http::Request,
) -> Result<serde_json::Value, Response<std::io::Cursor<Vec<u8>>>> {
    let mut body = String::new();
    // read one byte past the limit so an oversized body is detected rather
    // than silently truncated into invalid JSON, matching the MCP handler.
    if request
        .as_reader()
        .take(1024 * 1024 + 1)
        .read_to_string(&mut body)
        .is_err()
    {
        return Err(error_response(400, "Request body could not be read"));
    }
    if body.len() > 1024 * 1024 {
        return Err(error_response(413, "Request body too large"));
    }
    serde_json::from_str(&body).map_err(|_| bad_request_response())
}

fn parse_bool_number(value: Option<&str>) -> Option<u8> {
    value.and_then(|value| match value {
        "1" | "true" => Some(1),
        "0" | "false" => Some(0),
        _ => None,
    })
}

fn query_sort_field(value: Option<&str>) -> Option<ContentSortField> {
    match value {
        Some("name") => Some(ContentSortField::Name),
        Some("updatedAt") => Some(ContentSortField::UpdatedAt),
        Some("createdAt") => Some(ContentSortField::CreatedAt),
        _ => None,
    }
}

fn query_sort_order(value: Option<&str>) -> Option<ContentSortOrder> {
    match value {
        Some("ASC") | Some("asc") => Some(ContentSortOrder::Asc),
        Some("DESC") | Some("desc") => Some(ContentSortOrder::Desc),
        _ => None,
    }
}

fn trimmed_body_string<'a>(body: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    body.get(key)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn source_string<'a>(body: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    body.get("source")
        .and_then(|source| source.get(key))
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn capture_source_title(body: &serde_json::Value) -> Option<&str> {
    trimmed_body_string(body, "sourceTitle")
        .or_else(|| source_string(body, "title"))
        .or_else(|| trimmed_body_string(body, "pageTitle"))
}

fn capture_source_url(body: &serde_json::Value) -> Option<&str> {
    trimmed_body_string(body, "sourceUrl")
        .or_else(|| source_string(body, "url"))
        .or_else(|| trimmed_body_string(body, "url"))
}

fn capture_url_host(url: Option<&str>) -> Option<String> {
    url::Url::parse(url?)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
}

fn http_capture_name_from_url(url: Option<&str>, method: &str) -> Option<String> {
    let url = url?;
    let parsed = url::Url::parse(url).ok()?;
    let path = if parsed.path() == "/" {
        parsed.host_str()?.to_string()
    } else {
        parsed.path().to_string()
    };
    Some(format!("{method} {path}"))
}

fn capture_name(body: &serde_json::Value, target: &str) -> String {
    if let Some(name) = trimmed_body_string(body, "name") {
        return name.to_string();
    }
    let source_title = capture_source_title(body);
    let source_url = if target == "http" {
        trimmed_body_string(body, "url").or_else(|| capture_source_url(body))
    } else {
        capture_source_url(body)
    };
    if let Some(name) = trimmed_body_string(body, "suggestedName") {
        return name.to_string();
    }
    if target == "http" {
        let method = trimmed_body_string(body, "method").unwrap_or("GET");
        if let Some(name) = http_capture_name_from_url(source_url, method) {
            return name;
        }
    }
    if target == "notes" {
        if let Some(title) = source_title {
            return title.to_string();
        }
        if let Some(context) = trimmed_body_string(body, "contextLabel") {
            return context.to_string();
        }
    } else {
        if target == "code"
            && let Some(context) = trimmed_body_string(body, "contextLabel")
        {
            return context.to_string();
        }
        if target == "code"
            && let Some(title) = source_title
        {
            return title.to_string();
        }
        if target == "http"
            && let Some(context) = trimmed_body_string(body, "contextLabel")
        {
            return context.to_string();
        }
    }
    if let Some(host) = capture_url_host(source_url) {
        return host;
    }
    match target {
        "notes" => "Captured note".into(),
        "http" => "Captured request".into(),
        _ => "Captured snippet".into(),
    }
}

fn sanitize_capture_name(name: &str, fallback: &str) -> String {
    let invalid = [
        '#', '[', ']', '<', '>', ':', '"', '/', '\\', '^', '|', '?', '*',
    ];
    let mut sanitized = name
        .chars()
        .map(|character| {
            if invalid.contains(&character) || (character as u32) <= 0x1f {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    while sanitized.starts_with('.') {
        sanitized.remove(0);
    }
    while sanitized.ends_with('.') {
        sanitized.pop();
    }
    sanitized = sanitized.trim().to_string();
    if sanitized.is_empty() || sanitized == "." || sanitized == ".." {
        sanitized = fallback.to_string();
    }
    let lowercase = sanitized.to_ascii_lowercase();
    let windows_reserved = matches!(
        lowercase.split('.').next().unwrap_or_default(),
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    );
    if windows_reserved {
        format!("{sanitized} capture")
    } else {
        sanitized
    }
}

fn unique_capture_name(existing: &[String], desired: &str) -> String {
    let desired = sanitize_capture_name(desired, "Captured item");
    if !existing
        .iter()
        .any(|name| name.trim().eq_ignore_ascii_case(&desired))
    {
        return desired;
    }
    let mut max_index = 0_u64;
    for name in existing {
        let trimmed = name.trim();
        if trimmed.eq_ignore_ascii_case(&desired) {
            max_index = max_index.max(0);
            continue;
        }
        if trimmed.len() > desired.len()
            && trimmed[..desired.len()].eq_ignore_ascii_case(&desired)
            && trimmed[desired.len()..].starts_with(char::is_whitespace)
            && let Ok(index) = trimmed[desired.len()..].trim().parse::<u64>()
        {
            max_index = max_index.max(index);
        }
    }
    format!("{desired} {}", max_index + 1)
}

fn capture_description(body: &serde_json::Value) -> Option<String> {
    let title = capture_source_title(body);
    let url = capture_source_url(body);
    let context = body
        .get("contextLabel")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let mut lines = Vec::new();
    if let Some(url) = url {
        lines.push(match title {
            Some(title) => format!("Captured from: {title} ({url})"),
            None => format!("Captured from: {url}"),
        });
    }
    if let Some(context) = context {
        lines.push(format!("Context: {context}"));
    }
    lines.push(format!("Captured at: {}", capture_timestamp(body)));
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn capture_timestamp(body: &serde_json::Value) -> String {
    let captured_at = body
        .get("source")
        .and_then(|source| source.get("capturedAt"))
        .and_then(|value| value.as_i64());
    let date = captured_at
        .and_then(|milliseconds| {
            chrono::DateTime::from_timestamp_millis(milliseconds)
                .map(|date| date.with_timezone(&chrono::Local))
        })
        .unwrap_or_else(chrono::Local::now);
    let zone = if date.offset().local_minus_utc() == 0 {
        "UTC".to_string()
    } else {
        date.format("%Z").to_string()
    };
    format!("{} {}", date.format("%d %b %Y, %H:%M:%S"), zone)
}

fn markdown_fence(text: &str) -> String {
    let mut run = 0_usize;
    let mut max_run = 0_usize;
    for character in text.chars() {
        if character == '`' {
            run += 1;
            max_run = max_run.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((max_run + 1).max(3))
}

fn markdown_fence_language(body: &serde_json::Value) -> Option<&'static str> {
    let source_name = trimmed_body_string(body, "contextLabel")
        .or_else(|| trimmed_body_string(body, "sourceTitle"))
        .or_else(|| source_string(body, "title"))
        .or_else(|| trimmed_body_string(body, "pageTitle"))?;
    let extension = source_name.rsplit_once('.').map(|(_, extension)| {
        extension
            .split(|character: char| !(character.is_ascii_alphanumeric()))
            .next()
            .unwrap_or(extension)
            .to_ascii_lowercase()
    })?;
    Some(match extension.as_str() {
        "cjs" | "js" | "mjs" => "js",
        "jsx" => "jsx",
        "css" => "css",
        "html" => "html",
        "json" => "json",
        "md" => "md",
        "sh" => "sh",
        "ts" => "ts",
        "tsx" => "tsx",
        "vue" => "vue",
        "yaml" | "yml" => "yaml",
        _ => return None,
    })
}

fn note_capture_content(body: &serde_json::Value) -> String {
    let text = trimmed_body_string(body, "text");
    let markdown = trimmed_body_string(body, "markdown");
    let mut lines = Vec::new();
    if let Some(markdown) = markdown {
        lines.push(markdown.to_string());
        lines.push(String::new());
    } else if let Some(text) = text {
        if let Some(language) = markdown_fence_language(body) {
            let fence = markdown_fence(text);
            lines.push(format!("{fence}{language}"));
            lines.push(text.to_string());
            lines.push(fence);
        } else {
            lines.push(text.to_string());
        }
        lines.push(String::new());
    }

    let title = capture_source_title(body);
    let url = capture_source_url(body);
    let mut source_lines = Vec::new();
    if let Some(url) = url {
        if let Some(title) = title {
            source_lines.push(format!("Source: {title}"));
            source_lines.push(format!("URL: {url}"));
        } else {
            source_lines.push(format!("Source: {url}"));
        }
    }
    if let Some(context) = trimmed_body_string(body, "contextLabel") {
        source_lines.push(format!("Context: {context}"));
    }
    source_lines.push(format!("Captured: {}", capture_timestamp(body)));
    lines.extend(source_lines.into_iter().map(|line| format!("> {line}")));
    lines.join("\n")
}

fn openapi_spec() -> serde_json::Value {
    let endpoints: &[(&str, &str, &str, &str)] = &[
        ("get", "/snippets", "Snippets", "List snippets"),
        ("post", "/snippets", "Snippets", "Create snippet"),
        ("get", "/snippets/counts", "Snippets", "Snippet counts"),
        ("delete", "/snippets/trash", "Snippets", "Empty snippet trash"),
        ("get", "/snippets/{id}", "Snippets", "Get snippet"),
        ("patch", "/snippets/{id}", "Snippets", "Update snippet"),
        ("delete", "/snippets/{id}", "Snippets", "Delete snippet"),
        ("post", "/snippets/{id}/contents", "Snippets", "Add snippet content"),
        ("patch", "/snippets/{id}/contents/order", "Snippets", "Reorder snippet contents"),
        ("patch", "/snippets/{id}/contents/{contentId}", "Snippets", "Update snippet content"),
        ("delete", "/snippets/{id}/contents/{contentId}", "Snippets", "Delete snippet content"),
        ("post", "/snippets/{id}/tags/{tagId}", "Snippets", "Add tag to snippet"),
        ("delete", "/snippets/{id}/tags/{tagId}", "Snippets", "Remove tag from snippet"),
        ("get", "/folders", "Folders", "List folders"),
        ("post", "/folders", "Folders", "Create folder"),
        ("get", "/folders/tree", "Folders", "Folder tree"),
        ("patch", "/folders/{id}", "Folders", "Update folder"),
        ("delete", "/folders/{id}", "Folders", "Delete folder"),
        ("get", "/tags", "Tags", "List tags"),
        ("post", "/tags", "Tags", "Create tag"),
        ("patch", "/tags/{id}", "Tags", "Update tag"),
        ("delete", "/tags/{id}", "Tags", "Delete tag"),
        ("get", "/notes", "Notes", "List notes"),
        ("post", "/notes", "Notes", "Create note"),
        ("get", "/notes/counts", "Notes", "Note counts"),
        ("get", "/notes/dashboard", "Notes Dashboard", "Notes dashboard"),
        ("get", "/notes/graph", "Notes Dashboard", "Notes graph"),
        ("delete", "/notes/trash", "Notes", "Empty notes trash"),
        ("post", "/notes/tasks/cleanup", "Notes", "Clean up completed tasks"),
        ("get", "/notes/{id}", "Notes", "Get note"),
        ("patch", "/notes/{id}", "Notes", "Update note"),
        ("delete", "/notes/{id}", "Notes", "Delete note"),
        ("patch", "/notes/{id}/content", "Notes", "Update note content"),
        ("patch", "/notes/{id}/properties", "Notes", "Update note properties"),
        ("post", "/notes/{id}/tags/{tagId}", "Notes", "Add tag to note"),
        ("delete", "/notes/{id}/tags/{tagId}", "Notes", "Remove tag from note"),
        ("get", "/note-folders", "Note Folders", "List note folders"),
        ("post", "/note-folders", "Note Folders", "Create note folder"),
        ("get", "/note-folders/tree", "Note Folders", "Note folder tree"),
        ("patch", "/note-folders/{id}", "Note Folders", "Update note folder"),
        ("delete", "/note-folders/{id}", "Note Folders", "Delete note folder"),
        ("get", "/note-tags", "Note Tags", "List note tags"),
        ("post", "/note-tags", "Note Tags", "Create note tag"),
        ("patch", "/note-tags/{id}", "Note Tags", "Update note tag"),
        ("delete", "/note-tags/{id}", "Note Tags", "Delete note tag"),
        ("post", "/internal-links/resolve", "InternalLinks", "Resolve internal links"),
        ("get", "/http-requests", "HTTP Requests", "List HTTP requests"),
        ("post", "/http-requests", "HTTP Requests", "Create HTTP request"),
        ("delete", "/http-requests/trash", "HTTP Requests", "Empty HTTP trash"),
        ("get", "/http-requests/{id}", "HTTP Requests", "Get HTTP request"),
        ("patch", "/http-requests/{id}", "HTTP Requests", "Update HTTP request"),
        ("delete", "/http-requests/{id}", "HTTP Requests", "Delete HTTP request"),
        ("put", "/http-requests/{id}/runtime", "HTTP Requests", "Save HTTP runtime rules"),
        ("get", "/http-folders", "HTTP Folders", "List HTTP folders"),
        ("post", "/http-folders", "HTTP Folders", "Create HTTP folder"),
        ("get", "/http-folders/tree", "HTTP Folders", "HTTP folder tree"),
        ("patch", "/http-folders/{id}", "HTTP Folders", "Update HTTP folder"),
        ("delete", "/http-folders/{id}", "HTTP Folders", "Delete HTTP folder"),
        ("get", "/http-environments", "HTTP Environments", "List HTTP environments"),
        ("post", "/http-environments", "HTTP Environments", "Create HTTP environment"),
        ("post", "/http-environments/active", "HTTP Environments", "Set active environment"),
        ("patch", "/http-environments/{id}", "HTTP Environments", "Update HTTP environment"),
        ("delete", "/http-environments/{id}", "HTTP Environments", "Delete HTTP environment"),
        ("get", "/http-history", "HTTP History", "List HTTP history"),
        ("delete", "/http-history", "HTTP History", "Clear HTTP history"),
        ("post", "/http-import/preview", "HTTP Import", "Preview HTTP import"),
        ("post", "/http-import/apply", "HTTP Import", "Apply HTTP import"),
        ("post", "/imports/preview", "Imports", "Preview vault import"),
        ("post", "/imports/apply", "Imports", "Apply vault import"),
        ("post", "/captures", "Captures", "Capture external content"),
        ("get", "/system/storage-vault-path", "System", "Storage vault path"),
        ("post", "/system/storage-cache/reset", "System", "Reset storage cache"),
        ("post", "/system/vault-doctor/preview", "System", "Preview vault doctor scan"),
        ("post", "/system/vault-doctor/apply", "System", "Apply vault doctor repairs"),
    ];
    let mut paths = serde_json::Map::new();
    for (method, path, tag, summary) in endpoints {
        let path_item = paths
            .entry((*path).to_string())
            .or_insert_with(|| json!({}));
        let operation = json!({
            "summary": summary,
            "tags": [tag],
            "responses": {
                "200": { "description": "Successful response" },
            },
        });
        path_item
            .as_object_mut()
            .expect("path item object")
            .insert((*method).to_string(), operation);
    }
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "scripta API",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "paths": serde_json::Value::Object(paths),
    })
}

const SWAGGER_HTML: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>scripta API</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css">
</head>
<body>
<div id="swagger-ui"></div>
<script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
<script>
window.onload = function () {
  window.ui = SwaggerUIBundle({
    url: '/swagger/json',
    domNode: document.getElementById('swagger-ui'),
    deepLinking: true,
  })
}
</script>
</body>
</html>
"##;

fn finish_request(
    request: tiny_http::Request,
    response: Response<std::io::Cursor<Vec<u8>>>,
) {
    let _ = request.respond(response);
}

fn handle_request(
    mut request: tiny_http::Request,
    root: &PathBuf,
    port: u16,
    session_token: &str,
    integration: &Arc<Mutex<ApiIntegrationConfig>>,
    mcp_config: &Arc<Mutex<crate::mcp::McpConfig>>,
) {
    let method = request.method().clone();
    let raw_url = request.url().to_string();
    let parsed = url::Url::parse(&format!("http://127.0.0.1:{port}{raw_url}"))
        .unwrap_or_else(|_| url::Url::parse("http://127.0.0.1/").expect("fallback URL"));
    let path = parsed.path().trim_end_matches('/');
    let path = if path.is_empty() { "/" } else { path };
    let is_capture = path == "/captures";

    if is_capture && method == Method::Options {
        let _ = request.respond(empty_cors_response(204));
        return;
    }
    if !allowed_host(&request, port) {
        let _ = request.respond(error_response(403, "Forbidden request host"));
        return;
    }
    if path == "/mcp" {
        crate::mcp::handle_mcp_request(request, root, port, integration, mcp_config);
        return;
    }
    if is_capture {
        if !integration_authorized(&request, integration) {
            let _ = request.respond(json_cors_response(
                401,
                json!({ "message": "Unauthorized integration request" }),
            ));
            return;
        }
    } else {
        let swagger_request = matches!(method, Method::Get | Method::Head)
            && (path == "/swagger" || path.starts_with("/swagger/"));
        let integration_snippets_request = method == Method::Get
            && (segments_for(path) == ["snippets"]
                || (segments_for(path).len() == 2
                    && segments_for(path)[0] == "snippets"
                    && segments_for(path)[1].parse::<u64>().is_ok()));
        if !swagger_request
            && !session_authorized(&request, session_token)
            && !(integration_snippets_request && integration_authorized(&request, integration))
        {
            let _ = request.respond(error_response(401, "Unauthorized request"));
            return;
        }
    }

    let segments = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let response = match (method.as_str(), segments.as_slice()) {
        ("GET", ["folders"]) => match with_vault(root, |vault| {
            let mut folders = vault.folders().to_vec();
            folders.sort_by(|left, right| right.created_at.cmp(&left.created_at));
            Ok(folders.iter().map(folder_json).collect::<Vec<_>>())
        }) {
            Ok(items) => json_response(200, serde_json::Value::Array(items)),
            Err(error) => core_error_response(error),
        },
        ("GET", ["folders", "tree"]) => {
            match with_vault(root, |vault| Ok(folder_tree_json(vault.folders(), None))) {
                Ok(items) => json_response(200, serde_json::Value::Array(items)),
                Err(error) => core_error_response(error),
            }
        }
        ("POST", ["folders"]) => match read_schema_body(&mut request, &crate::typebox::dto::FOLDERS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let parent_id = body.get("parentId").and_then(|value| value.as_u64());
                if let Some(response) = validate_api_entry_name(name, "folder") {
                    response
                } else if let Some(response) = reserved_root_folder_response(parent_id, name) {
                    response
                } else {
                    match with_vault(root, |vault| vault.create_folder(name, parent_id)) {
                        Ok(id) => json_response(200, json!({ "id": id })),
                        Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
                    }
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["folders", id]) => match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::FOLDERS_UPDATE)) {
            (Ok(id), Ok(body)) => {
                let patch = FolderPatch {
                    name: body
                        .get("name")
                        .and_then(|value| value.as_str())
                        .map(str::to_string),
                    icon: body.get("icon").map(|value| {
                        if value.is_null() {
                            None
                        } else {
                            value.as_str().map(str::to_string)
                        }
                    }),
                    parent_id: body.get("parentId").map(|value| value.as_u64()),
                    is_open: body
                        .get("isOpen")
                        .and_then(|value| value.as_u64())
                        .map(|value| value.min(1) as u8),
                    default_language: body
                        .get("defaultLanguage")
                        .and_then(|value| value.as_str())
                        .map(str::to_string),
                    order_index: body.get("orderIndex").and_then(|value| value.as_u64()),
                };
                if let Some(invalid) = patch
                    .name
                    .as_deref()
                    .and_then(|name| validate_api_entry_name(name, "folder"))
                {
                    invalid
                } else if let Some(invalid) = patch.name.as_deref().and_then(|name| {
                    reserved_root_folder_response(patch.parent_id.unwrap_or(None), name)
                }) {
                    invalid
                } else {
                    match with_vault(root, |vault| vault.update_folder(id, patch)) {
                        Ok(()) => json_response(200, json!({ "message": "Folder updated" })),
                        Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
                    }
                }
            }
            (Err(_), _) => error_response(404, "Folder not found"),
            (_, Err(response)) => response,
        },
        ("DELETE", ["folders", id]) => match id.parse::<u64>() {
            Ok(id) => match with_vault(root, |vault| vault.delete_folder(id)) {
                Ok(()) => json_response(200, json!({ "message": "Folder deleted" })),
                Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
            },
            Err(_) => error_response(404, "Folder not found"),
        },
        ("GET", ["tags"]) => match with_vault(root, |vault| {
            Ok(vault
                .tags()
                .iter()
                .map(|tag| json!({ "id": tag.id, "name": tag.name }))
                .collect::<Vec<_>>())
        }) {
            Ok(items) => json_response(200, serde_json::Value::Array(items)),
            Err(error) => core_error_response(error),
        },
        ("POST", ["tags"]) => match read_schema_body(&mut request, &crate::typebox::dto::TAGS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                match with_vault(root, |vault| vault.create_tag(name)) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => core_error_response(error),
                }
            }
            Err(response) => response,
        },
        ("DELETE", ["tags", id]) => match id.parse::<u64>() {
            Ok(id) => match with_vault(root, |vault| vault.delete_tag(id)) {
                Ok(()) => json_response(200, json!({ "message": "Tag deleted" })),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Tag not found"),
        },
        ("GET", ["notes", "counts"]) => match with_notes_vault(root, |vault| {
            Ok(json!({
                "total": vault.notes().iter().filter(|note| note.is_deleted == 0).count(),
                "trash": vault.notes().iter().filter(|note| note.is_deleted == 1).count(),
            }))
        }) {
            Ok(value) => json_response(200, value),
            Err(error) => core_error_response(error),
        },
        ("POST", ["notes", "tasks", "cleanup"]) => {
            match with_notes_vault(root, |vault| vault.cleanup_completed_tasks()) {
                Ok(count) => json_response(200, json!({ "count": count })),
                Err(error) => core_error_response(error),
            }
        }
        ("DELETE", ["notes", "trash"]) => {
            match with_notes_vault(root, |vault| vault.empty_trash()) {
                Ok(0) => error_response(404, "No notes in trash"),
                Ok(deleted_count) => json_response(
                    200,
                    json!({ "message": format!("Successfully emptied trash: {deleted_count} note(s) deleted") }),
                ),
                Err(error) => core_error_response(error),
            }
        }
        ("GET", ["notes", "dashboard"]) => {
            match graph_notes_and_items(root).and_then(
                |(notes, snippet_items, http_requests, note_folders)| {
                    let note_folder_paths = folder_path_map(&note_folders);
                    let http_folder_paths = with_http_vault(root, |http| {
                        Ok(folder_path_map(
                            &http
                                .folders()
                                .iter()
                                .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
                                .collect::<Vec<_>>(),
                        ))
                    })?;
                    let graph = build_notes_graph_data(
                        &notes,
                        &note_folder_paths,
                        &http_requests,
                        &http_folder_paths,
                        &snippet_items,
                    );
                    let words = notes
                        .iter()
                        .map(|note| note.content.split_whitespace().count() as u64)
                        .sum::<u64>();
                    let mut days = serde_json::Map::new();
                    let mut today_count = 0u64;
                    let mut week_count = 0u64;
                    let now = chrono::Local::now();
                    let today_start = now
                        .date_naive()
                        .and_hms_opt(0, 0, 0)
                        .map(|time| {
                            chrono::DateTime::<chrono::Local>::from_naive_utc_and_offset(
                                time,
                                *chrono::Local::now().offset(),
                            )
                            .timestamp_millis()
                        })
                        .unwrap_or(0);
                    let week_start = today_start - 6 * 24 * 60 * 60 * 1000;
                    for note in &notes {
                        let Some(datetime) =
                            chrono::DateTime::from_timestamp_millis(note.updated_at as i64)
                        else {
                            continue;
                        };
                        let key = datetime
                            .with_timezone(&chrono::Local)
                            .format("%Y-%m-%d")
                            .to_string();
                        let entry = days.entry(key).or_insert(json!(0));
                        if let Some(count) = entry.as_u64() {
                            *entry = json!(count + 1);
                        }
                        if note.updated_at as i64 >= today_start {
                            today_count += 1;
                        }
                        if note.updated_at as i64 >= week_start {
                            week_count += 1;
                        }
                    }
                    let mut recent = notes.clone();
                    recent.sort_by(|left, right| right.updated_at.cmp(&left.updated_at));
                    let recent = recent
                        .iter()
                        .take(6)
                        .map(|note| {
                            json!({
                                "id": note.id,
                                "name": note.name,
                                "folder": note_folder_ref_json(&note_folders, note.folder_id),
                                "updatedAt": note.updated_at,
                            })
                        })
                        .collect::<Vec<_>>();
                    let mut top_linked = notes
                        .iter()
                        .filter_map(|note| {
                            let count = graph.incoming.get(&note.id).copied().unwrap_or(0);
                            (count > 0).then(|| {
                                (note.id, note.name.clone(), count)
                            })
                        })
                        .collect::<Vec<_>>();
                    top_linked.sort_by(|left, right| right.2.cmp(&left.2));
                    let top_linked = top_linked
                        .iter()
                        .take(6)
                        .map(|(id, name, count)| {
                            json!({ "id": id, "name": name, "incomingLinksCount": count })
                        })
                        .collect::<Vec<_>>();
                    let preview_nodes = graph
                        .nodes
                        .iter()
                        .map(|node| {
                            json!({
                                "id": node["id"],
                                "name": node["name"],
                                "folderId": node["folderId"],
                                "incomingLinksCount": node["incomingLinksCount"],
                            })
                        })
                        .collect::<Vec<_>>();
                    Ok(json!({
                        "stats": {
                            "notesCount": notes.len(),
                            "wordsCount": words,
                            "foldersCount": note_folders.len(),
                            "tagsCount": with_notes_vault(root, |vault| Ok(vault.tags().len()))?,
                        },
                        "activity": {
                            "days": serde_json::Value::Object(days),
                            "notesUpdatedToday": today_count,
                            "notesUpdatedLast7Days": week_count,
                        },
                        "recent": recent,
                        "topLinked": top_linked,
                        "graphPreview": {
                            "nodes": preview_nodes,
                            "edges": graph.edges,
                        },
                    }))
                },
            ) {
                Ok(value) => json_response(200, value),
                Err(error) => core_error_response(error),
            }
        }
        ("GET", ["notes", "graph"]) => {
            match graph_notes_and_items(root).and_then(
                |(notes, snippet_items, http_requests, note_folders)| {
                    let note_folder_paths = folder_path_map(&note_folders);
                    let http_folder_paths = with_http_vault(root, |http| {
                        Ok(folder_path_map(
                            &http
                                .folders()
                                .iter()
                                .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
                                .collect::<Vec<_>>(),
                        ))
                    })?;
                    let graph = build_notes_graph_data(
                        &notes,
                        &note_folder_paths,
                        &http_requests,
                        &http_folder_paths,
                        &snippet_items,
                    );
                    Ok(json!({ "nodes": graph.nodes, "edges": graph.edges }))
                },
            ) {
                Ok(value) => json_response(200, value),
                Err(error) => core_error_response(error),
            }
        }
        ("POST", ["internal-links", "resolve"]) => match read_schema_body(&mut request, &crate::typebox::dto::INTERNAL_LINKS_RESOLVE) {
            Ok(body) => {
                let mut titles = Vec::new();
                if let Some(items) = body.get("titles").and_then(|value| value.as_array()) {
                    for title in items.iter().filter_map(|value| value.as_str()) {
                        let trimmed = title.trim();
                        if !trimmed.is_empty() && !titles.iter().any(|item| item == trimmed) {
                            titles.push(trimmed.to_string());
                        }
                        if titles.len() >= 500 {
                            break;
                        }
                    }
                }
                if titles.is_empty() {
                    json_response(200, serde_json::Value::Array(Vec::new()))
                } else {
                    let result = (|| -> Result<Vec<serde_json::Value>, CoreError> {
                        let (snippets, snippet_folder_tuples) = with_vault(root, |vault| {
                            Ok((
                                vault
                                    .snippets()
                                    .iter()
                                    .filter(|snippet| snippet.is_deleted == 0)
                                    .cloned()
                                    .collect::<Vec<_>>(),
                                vault
                                    .folders()
                                    .iter()
                                    .map(|folder| (folder.id, folder.name.clone()))
                                    .collect::<Vec<_>>(),
                            ))
                        })?;
                        let (notes, note_folder_tuples) = with_notes_vault(root, |vault| {
                            Ok((
                                vault
                                    .notes()
                                    .iter()
                                    .filter(|note| note.is_deleted == 0)
                                    .cloned()
                                    .collect::<Vec<_>>(),
                                vault
                                    .folders()
                                    .iter()
                                    .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
                                    .collect::<Vec<_>>(),
                            ))
                        })?;
                        let (http_requests, http_folder_tuples) = with_http_vault(root, |vault| {
                            Ok((
                                vault
                                    .requests()
                                    .iter()
                                    .filter(|request| request.is_deleted == 0)
                                    .cloned()
                                    .collect::<Vec<_>>(),
                                vault
                                    .folders()
                                    .iter()
                                    .map(|folder| (folder.id, folder.name.clone(), folder.parent_id))
                                    .collect::<Vec<_>>(),
                            ))
                        })?;
                        let note_folder_paths = folder_path_map(&note_folder_tuples);
                        let http_folder_paths = folder_path_map(&http_folder_tuples);
                        let mut items = Vec::new();
                        for snippet in &snippets {
                            items.push(InternalLinkLookupItem {
                                id: snippet.id,
                                kind: InternalLinkTargetKind::Snippet,
                                name: snippet.name.clone(),
                                folder_path: String::new(),
                            });
                        }
                        for note in &notes {
                            items.push(InternalLinkLookupItem {
                                id: note.id,
                                kind: InternalLinkTargetKind::Note,
                                name: note.name.clone(),
                                folder_path: note
                                    .folder_id
                                    .and_then(|id| note_folder_paths.get(&id).cloned())
                                    .unwrap_or_default(),
                            });
                        }
                        for request in &http_requests {
                            items.push(InternalLinkLookupItem {
                                id: request.id,
                                kind: InternalLinkTargetKind::HttpRequest,
                                name: request.name.clone(),
                                folder_path: request
                                    .folder_id
                                    .and_then(|id| http_folder_paths.get(&id).cloned())
                                    .unwrap_or_default(),
                            });
                        }
                        let responses = titles
                            .iter()
                            .map(|title| {
                                let markdown = build_internal_link_markdown(title, None);
                                let legacy = find_internal_links(&markdown)
                                    .first()
                                    .and_then(|link| link.legacy_target);
                                let target = legacy.or_else(|| {
                                    resolve_internal_link_target(title, &items, "")
                                });
                                let Some((kind, id)) = target else {
                                    return json!({ "title": title, "resolved": null });
                                };
                                match kind {
                                    InternalLinkTargetKind::Snippet => {
                                        let Some(snippet) =
                                            snippets.iter().find(|s| s.id == id)
                                        else {
                                            return json!({ "title": title, "resolved": null });
                                        };
                                        let folder = snippet
                                            .folder_id
                                            .and_then(|fid| {
                                                snippet_folder_tuples
                                                    .iter()
                                                    .find(|folder| folder.0 == fid)
                                            })
                                            .map(|folder| {
                                                json!({ "id": folder.0, "name": folder.1 })
                                            })
                                            .unwrap_or(serde_json::Value::Null);
                                        let first_content = snippet
                                            .fragments
                                            .first()
                                            .map(|fragment| {
                                                json!({
                                                    "language": fragment.language,
                                                    "value": fragment.value,
                                                })
                                            })
                                            .unwrap_or(serde_json::Value::Null);
                                        json!({
                                            "title": title,
                                            "resolved": {
                                                "type": "snippet",
                                                "id": snippet.id,
                                                "name": snippet.name,
                                                "folder": folder,
                                                "isDeleted": snippet.is_deleted,
                                                "firstContent": first_content,
                                            },
                                        })
                                    }
                                    InternalLinkTargetKind::HttpRequest => {
                                        let Some(request) =
                                            http_requests.iter().find(|r| r.id == id)
                                        else {
                                            return json!({ "title": title, "resolved": null });
                                        };
                                        json!({
                                            "title": title,
                                            "resolved": {
                                                "type": "http-request",
                                                "id": request.id,
                                                "name": request.name,
                                                "folder": null,
                                                "isDeleted": request.is_deleted,
                                                "request": {
                                                    "method": request.method,
                                                    "url": request.url,
                                                    "description": request.description,
                                                },
                                            },
                                        })
                                    }
                                    InternalLinkTargetKind::Note => {
                                        let Some(note) =
                                            notes.iter().find(|n| n.id == id)
                                        else {
                                            return json!({ "title": title, "resolved": null });
                                        };
                                        let folder = note
                                            .folder_id
                                            .and_then(|fid| {
                                                note_folder_tuples
                                                    .iter()
                                                    .find(|folder| folder.0 == fid)
                                            })
                                            .map(|folder| {
                                                json!({ "id": folder.0, "name": folder.1 })
                                            })
                                            .unwrap_or(serde_json::Value::Null);
                                        let excerpt = note
                                            .content
                                            .chars()
                                            .take(400)
                                            .collect::<String>()
                                            .trim()
                                            .to_string();
                                        json!({
                                            "title": title,
                                            "resolved": {
                                                "type": "note",
                                                "id": note.id,
                                                "name": note.name,
                                                "folder": folder,
                                                "isDeleted": note.is_deleted,
                                                "contentExcerpt": excerpt,
                                            },
                                        })
                                    }
                                }
                            })
                            .collect();
                        Ok(responses)
                    })();
                    match result {
                        Ok(items) => json_response(200, serde_json::Value::Array(items)),
                        Err(error) => core_error_response(error),
                    }
                }
            }
            Err(response) => response,
        },
        ("GET", ["notes"]) => {
            let query_pairs = parsed
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            let query_params: serde_json::Map<String, serde_json::Value> = query_pairs
                .iter()
                .map(|(key, value)| (key.to_string(), serde_json::Value::String(value.to_string())))
                .collect();
            if let Err(response) = validate_query(&crate::typebox::dto::NOTES_QUERY, &query_params) {
                let _ = request.respond(response);
                return;
            }
            let query = note_query_from_pairs(&query_pairs);
            match with_notes_vault(root, |vault| {
                Ok(vault
                    .search(&query)
                    .iter()
                    .map(|note| note_json(vault, note, false))
                    .collect::<Vec<_>>())
            }) {
                Ok(items) => json_response(200, serde_json::Value::Array(items)),
                Err(error) => core_error_response(error),
            }
        }
        ("POST", ["notes"]) => match read_schema_body(&mut request, &crate::typebox::dto::NOTES_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let folder_id = body.get("folderId").and_then(|value| value.as_u64());
                let result = with_notes_vault(root, |vault| {
                    let id = vault.create_note(name, folder_id, None)?;
                    if let Some(input_properties) =
                        body.get("properties").and_then(|value| value.as_object())
                    {
                        let properties = input_properties
                            .iter()
                            .filter(|(key, _)| !note_system_frontmatter_key(key))
                            .map(|(key, value)| (key.clone(), json_to_yaml(value)))
                            .collect::<std::collections::BTreeMap<_, _>>();
                        if !properties.is_empty() {
                            vault.update_note(
                                id,
                                NotePatch {
                                    properties: Some(properties),
                                    ..NotePatch::default()
                                },
                            )?;
                        }
                    }
                    Ok(id)
                });
                if let Some(invalid) = validate_api_entry_name(name, "note") {
                    invalid
                } else {
                    match result {
                        Ok(id) => json_response(200, json!({ "id": id })),
                        Err(error) => storage_error_response(error, "Note with this name already exists in this folder"),
                    }
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["notes", id, "content"]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::NOTES_CONTENT_UPDATE)) {
                (Ok(id), Ok(body)) => {
                    let content = body
                        .get("content")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .to_string();
                    match with_notes_vault(root, |vault| {
                        vault.update_note(
                            id,
                            NotePatch {
                                content: Some(content),
                                ..NotePatch::default()
                            },
                        )
                    }) {
                        Ok(()) => json_response(200, json!({ "message": "Note content updated" })),
                        Err(error) => core_error_response(error),
                    }
                }
                (Err(_), _) => error_response(404, "Note not found"),
                (_, Err(response)) => response,
            }
        }
        ("PATCH", ["notes", id, "properties"]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::NOTE_PROPERTIES_UPDATE)) {
                (Ok(id), Ok(body)) => {
                    match with_notes_vault(root, |vault| {
                        let note = vault.note(id).ok_or(CoreError::NoteNotFound(id))?.clone();
                        let mut properties = note.properties.clone();
                        let mut has_any_field = false;
                        if let Some(input_properties) =
                            body.get("properties").and_then(|value| value.as_object())
                        {
                            for (key, value) in input_properties {
                                if note_system_frontmatter_key(key) {
                                    continue;
                                }
                                properties.insert(key.clone(), json_to_yaml(value));
                                has_any_field = true;
                            }
                        }
                        if let Some(unset) = body.get("unset").and_then(|value| value.as_array()) {
                            for key in unset.iter().filter_map(|value| value.as_str()) {
                                if note_system_frontmatter_key(key) {
                                    continue;
                                }
                                if properties.remove(key).is_some() {
                                    has_any_field = true;
                                }
                            }
                        }
                        if !has_any_field {
                            return Err(CoreError::InvalidInput(
                                "need at least one field to update",
                            ));
                        }
                        vault.update_note(
                            id,
                            NotePatch {
                                properties: Some(properties),
                                ..NotePatch::default()
                            },
                        )
                    }) {
                        Ok(()) => {
                            json_response(200, json!({ "message": "Note properties updated" }))
                        }
                        Err(error) => core_error_response(error),
                    }
                }
                (Err(_), _) => error_response(404, "Note not found"),
                (_, Err(response)) => response,
            }
        }
        ("POST", ["notes", id, "tags", tag_id]) => {
            match (id.parse::<u64>(), tag_id.parse::<u64>()) {
                (Ok(id), Ok(tag_id)) => match with_notes_vault(root, |vault| {
                    let note = vault.note(id).ok_or(CoreError::NoteNotFound(id))?.clone();
                    if vault.tags().iter().all(|tag| tag.id != tag_id) {
                        return Err(CoreError::TagNotFound(tag_id));
                    }
                    let mut tags = note.tags.clone();
                    if !tags.contains(&tag_id) {
                        tags.push(tag_id);
                    }
                    vault.update_note(
                        id,
                        NotePatch {
                            tags: Some(tags),
                            ..NotePatch::default()
                        },
                    )
                }) {
                    Ok(()) => json_response(200, json!({ "message": "Tag added to note" })),
                    Err(error) => core_error_response(error),
                },
                _ => error_response(404, "Note not found"),
            }
        }
        ("DELETE", ["notes", id, "tags", tag_id]) => {
            match (id.parse::<u64>(), tag_id.parse::<u64>()) {
                (Ok(id), Ok(tag_id)) => match with_notes_vault(root, |vault| {
                    let note = vault.note(id).ok_or(CoreError::NoteNotFound(id))?.clone();
                    if vault.tags().iter().all(|tag| tag.id != tag_id) {
                        return Err(CoreError::TagNotFound(tag_id));
                    }
                    if !note.tags.contains(&tag_id) {
                        return Ok(false);
                    }
                    let tags = note
                        .tags
                        .iter()
                        .copied()
                        .filter(|existing| *existing != tag_id)
                        .collect::<Vec<_>>();
                    vault.update_note(
                        id,
                        NotePatch {
                            tags: Some(tags),
                            ..NotePatch::default()
                        },
                    )?;
                    Ok(true)
                }) {
                    Ok(true) => json_response(200, json!({ "message": "Tag removed from note" })),
                    Ok(false) => error_response(404, "Tag is not associated with this note"),
                    Err(error) => core_error_response(error),
                },
                _ => error_response(404, "Note not found"),
            }
        }
        ("PATCH", ["notes", id]) => match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::NOTES_UPDATE)) {
            (Ok(id), Ok(body)) => {
                let mut patch = NotePatch {
                    name: body
                        .get("name")
                        .and_then(|value| value.as_str())
                        .map(str::to_string),
                    description: body.get("description").map(|value| {
                        if value.is_null() {
                            None
                        } else {
                            value.as_str().map(str::to_string)
                        }
                    }),
                    folder_id: body.get("folderId").map(|value| value.as_u64()),
                    tags: None,
                    is_favorites: body
                        .get("isFavorites")
                        .and_then(|value| value.as_u64())
                        .map(|value| value.min(1) as u8),
                    is_deleted: body
                        .get("isDeleted")
                        .and_then(|value| value.as_u64())
                        .map(|value| value.min(1) as u8),
                    content: None,
                    properties: None,
                };
                let name_invalid = patch
                    .name
                    .as_deref()
                    .and_then(|name| validate_api_entry_name(name, "note"));
                let update_result = if name_invalid.is_some() {
                    None
                } else {
                    Some(with_notes_vault(root, |vault| {
                    let current_deleted = vault
                        .note(id)
                        .ok_or(CoreError::NoteNotFound(id))?
                        .is_deleted;
                    let requested_deleted = patch.is_deleted;
                    if requested_deleted.is_some_and(|deleted| deleted != current_deleted) {
                        patch.is_deleted = None;
                        if patch != NotePatch::default() {
                            vault.update_note(id, patch)?;
                        }
                        if requested_deleted == Some(1) {
                            vault.trash_note(id)?;
                        } else {
                            vault.restore_note(id)?;
                        }
                    } else {
                        vault.update_note(id, patch)?;
                    }
                    Ok(())
                    }))
                };
                if let Some(invalid) = name_invalid {
                    invalid
                } else {
                    match update_result.expect("update result present when name valid") {
                        Ok(()) => json_response(200, json!({ "message": "Note updated" })),
                        Err(error) => storage_error_response(error, "Note with this name already exists in this folder"),
                    }
                }
            }
            (Err(_), _) => error_response(404, "Note not found"),
            (_, Err(response)) => response,
        },
        ("GET", ["notes", id]) => match id.parse::<u64>() {
            Ok(id) => match with_notes_vault(root, |vault| {
                vault
                    .note(id)
                    .map(|note| note_json(vault, note, true))
                    .ok_or(CoreError::NoteNotFound(id))
            }) {
                Ok(value) => json_response(200, value),
                Err(CoreError::NoteNotFound(_)) => error_response(404, "Note not found"),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Note not found"),
        },
        ("DELETE", ["notes", id]) => match id.parse::<u64>() {
            Ok(id) => match with_notes_vault(root, |vault| vault.delete_note_permanently(id)) {
                Ok(()) => json_response(200, json!({ "message": "Note deleted" })),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Note not found"),
        },
        ("GET", ["note-folders"]) => match with_notes_vault(root, |vault| {
            let mut folders = vault.folders().to_vec();
            folders.sort_by(|left, right| right.created_at.cmp(&left.created_at));
            Ok(folders.iter().map(note_folder_json).collect::<Vec<_>>())
        }) {
            Ok(items) => json_response(200, serde_json::Value::Array(items)),
            Err(error) => core_error_response(error),
        },
        ("GET", ["note-folders", "tree"]) => {
            match with_notes_vault(root, |vault| {
                Ok(note_folder_tree_json(vault.folders(), None))
            }) {
                Ok(items) => json_response(200, serde_json::Value::Array(items)),
                Err(error) => core_error_response(error),
            }
        }
        ("POST", ["note-folders"]) => match read_schema_body(&mut request, &crate::typebox::dto::NOTE_FOLDERS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let parent_id = body.get("parentId").and_then(|value| value.as_u64());
                if let Some(invalid) = validate_api_entry_name(name, "folder") {
                    invalid
                } else if let Some(invalid) = reserved_root_folder_response(parent_id, name) {
                    invalid
                } else {
                    match with_notes_vault(root, |vault| vault.create_folder(name, parent_id)) {
                        Ok(id) => json_response(200, json!({ "id": id })),
                        Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
                    }
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["note-folders", id]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::NOTE_FOLDERS_UPDATE)) {
                (Ok(id), Ok(body)) => {
                    let patch = FolderPatch {
                        name: body
                            .get("name")
                            .and_then(|value| value.as_str())
                            .map(str::to_string),
                        icon: body.get("icon").map(|value| {
                            if value.is_null() {
                                None
                            } else {
                                value.as_str().map(str::to_string)
                            }
                        }),
                        parent_id: body.get("parentId").map(|value| value.as_u64()),
                        is_open: body
                            .get("isOpen")
                            .and_then(|value| value.as_u64())
                            .map(|value| value.min(1) as u8),
                        default_language: None,
                        order_index: body.get("orderIndex").and_then(|value| value.as_u64()),
                    };
                    if let Some(invalid) = patch
                        .name
                        .as_deref()
                        .and_then(|name| validate_api_entry_name(name, "folder"))
                    {
                        invalid
                    } else if let Some(invalid) = patch.name.as_deref().and_then(|name| {
                        reserved_root_folder_response(patch.parent_id.unwrap_or(None), name)
                    }) {
                        invalid
                    } else {
                        match with_notes_vault(root, |vault| vault.update_folder(id, patch)) {
                            Ok(()) => json_response(200, json!({ "message": "Folder updated" })),
                            Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
                        }
                    }
                }
                (Err(_), _) => error_response(404, "Folder not found"),
                (_, Err(response)) => response,
            }
        }
        ("DELETE", ["note-folders", id]) => match id.parse::<u64>() {
            Ok(id) => match with_notes_vault(root, |vault| vault.delete_folder(id)) {
                Ok(()) => json_response(200, json!({ "message": "Folder deleted" })),
                Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
            },
            Err(_) => error_response(404, "Folder not found"),
        },
        ("GET", ["note-tags"]) => match with_notes_vault(root, |vault| {
            Ok(vault
                .tags()
                .iter()
                .map(|tag| json!({ "id": tag.id, "name": tag.name }))
                .collect::<Vec<_>>())
        }) {
            Ok(items) => json_response(200, serde_json::Value::Array(items)),
            Err(error) => core_error_response(error),
        },
        ("POST", ["note-tags"]) => match read_schema_body(&mut request, &crate::typebox::dto::NOTE_TAGS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                match with_notes_vault(root, |vault| vault.create_tag(name)) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => core_error_response(error),
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["note-tags", id]) => match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::NOTE_TAGS_UPDATE)) {
            (Ok(id), Ok(body)) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                match with_notes_vault(root, |vault| vault.update_tag(id, name)) {
                    Ok(()) => json_response(200, json!({ "message": "Tag updated" })),
                    Err(error) => core_error_response(error),
                }
            }
            (Err(_), _) => error_response(404, "Tag not found"),
            (_, Err(response)) => response,
        },
        ("DELETE", ["note-tags", id]) => match id.parse::<u64>() {
            Ok(id) => match with_notes_vault(root, |vault| vault.delete_tag(id)) {
                Ok(()) => json_response(200, json!({ "message": "Tag deleted" })),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Tag not found"),
        },
        ("GET", ["system", "storage-vault-path"]) => {
            json_response(200, json!({ "vaultPath": root }))
        }
        ("POST", ["system", "storage-cache", "reset"]) => {
            // Scripta opens the Markdown vault fresh for every request, so there is no
            // long-lived runtime cache to invalidate; the route is kept for client
            // compatibility and always reports a successful reset.
            json_response(200, json!({ "reset": true }))
        }
        ("POST", ["system", "vault-doctor", "preview"]) => {
            let report = scan_vault_doctor(root);
            json_response(
                200,
                serde_json::to_value(report).unwrap_or_else(|_| json!({ "error": "scan failed" })),
            )
        }
        ("POST", ["system", "vault-doctor", "apply"]) => match read_schema_body(&mut request, &crate::typebox::dto::VAULT_DOCTOR_INPUT) {
            Ok(body) => {
                let decisions = body
                    .get("decisions")
                    .and_then(|value| value.as_array())
                    .cloned()
                    .unwrap_or_default();
                let report = if decisions.is_empty() {
                    apply_vault_doctor(root)
                } else {
                    let mut report = scan_vault_doctor(root);
                    for decision in decisions {
                        let group_id = decision
                            .get("groupId")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default();
                        let keep_path = decision
                            .get("keepPath")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default();
                        if !group_id.is_empty() && !keep_path.is_empty() {
                            report = apply_vault_doctor_duplicate_decision(root, group_id, keep_path);
                        }
                    }
                    report
                };
                json_response(
                    200,
                    serde_json::to_value(report)
                        .unwrap_or_else(|_| json!({ "error": "apply failed" })),
                )
            }
            Err(response) => response,
        }
        ("GET", ["snippets", "counts"]) => match with_vault(root, |vault| {
            Ok(json!({
                "total": vault.snippets().len(),
                "trash": vault.snippets().iter().filter(|snippet| snippet.is_deleted == 1).count(),
            }))
        }) {
            Ok(value) => json_response(200, value),
            Err(error) => core_error_response(error),
        },
        ("GET", ["snippets"]) => {
            let query_pairs = parsed
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            let query_params: serde_json::Map<String, serde_json::Value> = query_pairs
                .iter()
                .map(|(key, value)| (key.to_string(), serde_json::Value::String(value.to_string())))
                .collect();
            if let Err(response) = validate_query(&crate::typebox::dto::SNIPPETS_QUERY, &query_params) {
                let _ = request.respond(response);
                return;
            }
            let query = SnippetQuery {
                search: query_pairs.get("search").map(|value| value.to_string()),
                search_name_only: parse_bool_number(
                    query_pairs
                        .get("searchNameOnly")
                        .map(|value| value.as_ref()),
                ) == Some(1),
                folder_id: query_pairs
                    .get("folderId")
                    .and_then(|value| value.parse().ok()),
                tag_id: query_pairs
                    .get("tagId")
                    .and_then(|value| value.parse().ok()),
                is_favorites: parse_bool_number(
                    query_pairs.get("isFavorites").map(|value| value.as_ref()),
                ),
                is_deleted: parse_bool_number(
                    query_pairs.get("isDeleted").map(|value| value.as_ref()),
                )
                .or(Some(0)),
                is_inbox: parse_bool_number(query_pairs.get("isInbox").map(|value| value.as_ref()))
                    .map(|value| value == 1),
                sort: query_sort_field(query_pairs.get("sort").map(|value| value.as_ref())),
                order: query_sort_order(query_pairs.get("order").map(|value| value.as_ref())),
            };
            match with_vault(root, |vault| {
                Ok(vault
                    .search(&query)
                    .iter()
                    .map(|snippet| snippet_json(vault, snippet, false))
                    .collect::<Vec<_>>())
            }) {
                Ok(items) => json_response(200, serde_json::Value::Array(items)),
                Err(error) => core_error_response(error),
            }
        }
        ("GET", ["snippets", id]) => match id.parse::<u64>() {
            Ok(id) => match with_vault(root, |vault| {
                vault
                    .snippet(id)
                    .map(|snippet| snippet_json(vault, snippet, true))
                    .ok_or(CoreError::SnippetNotFound(id))
            }) {
                Ok(value) => json_response(200, value),
                Err(CoreError::SnippetNotFound(_)) => error_response(404, "Snippet not found"),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Snippet not found"),
        },
        ("POST", ["snippets"]) => match read_schema_body(&mut request, &crate::typebox::dto::SNIPPETS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let folder_id = body.get("folderId").and_then(|value| value.as_u64());
                if let Some(invalid) = validate_api_entry_name(name, "snippet") {
                    invalid
                } else {
                    match with_vault(root, |vault| vault.create_snippet(name, folder_id, None)) {
                        Ok(id) => json_response(200, json!({ "id": id })),
                        Err(error) => storage_error_response(error, "Snippet with this name already exists in this folder"),
                    }
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["snippets", id]) => match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::SNIPPETS_UPDATE)) {
            (Ok(id), Ok(body)) => {
                let mut patch = SnippetPatch {
                    name: body
                        .get("name")
                        .and_then(|value| value.as_str())
                        .map(str::to_string),
                    folder_id: body.get("folderId").map(|value| value.as_u64()),
                    description: body.get("description").map(|value| {
                        if value.is_null() {
                            None
                        } else {
                            value.as_str().map(str::to_string)
                        }
                    }),
                    is_deleted: body
                        .get("isDeleted")
                        .and_then(|value| value.as_u64())
                        .map(|value| value.min(1) as u8),
                    is_favorites: body
                        .get("isFavorites")
                        .and_then(|value| value.as_u64())
                        .map(|value| value.min(1) as u8),
                };
                let name_invalid = patch
                    .name
                    .as_deref()
                    .and_then(|name| validate_api_entry_name(name, "snippet"));
                let update_result = if name_invalid.is_some() {
                    None
                } else {
                    Some(with_vault(root, |vault| {
                    let current_deleted = vault
                        .snippet(id)
                        .ok_or(CoreError::SnippetNotFound(id))?
                        .is_deleted;
                    let requested_deleted = patch.is_deleted;
                    if requested_deleted.is_some_and(|deleted| deleted != current_deleted) {
                        patch.is_deleted = None;
                        if patch != SnippetPatch::default() {
                            vault.update_snippet(id, patch)?;
                        }
                        if requested_deleted == Some(1) {
                            vault.trash_snippet(id)?;
                        } else {
                            vault.restore_snippet(id)?;
                        }
                    } else {
                        vault.update_snippet(id, patch)?;
                    }
                    Ok(())
                    }))
                };
                if let Some(invalid) = name_invalid {
                    invalid
                } else {
                    match update_result.expect("update result present when name valid") {
                        Ok(()) => json_response(200, json!({ "message": "Snippet updated" })),
                        Err(error) => storage_error_response(error, "Snippet with this name already exists in this folder"),
                    }
                }
            }
            (Err(_), _) => error_response(404, "Snippet not found"),
            (_, Err(response)) => response,
        },
        ("POST", ["snippets", id, "tags", tag_id]) => {
            match (id.parse::<u64>(), tag_id.parse::<u64>()) {
                (Ok(id), Ok(tag_id)) => match with_vault(root, |vault| {
                    if vault.snippet(id).is_none() {
                        return Err(CoreError::SnippetNotFound(id));
                    }
                    vault.add_tag_to_snippet(id, tag_id)
                }) {
                    Ok(()) => json_response(200, json!({ "message": "Tag added to snippet" })),
                    Err(error) => core_error_response(error),
                },
                _ => error_response(404, "Snippet not found"),
            }
        }
        ("DELETE", ["snippets", "trash"]) => match with_vault(root, |vault| {
            let deleted_count = vault
                .snippets()
                .iter()
                .filter(|snippet| snippet.is_deleted == 1)
                .count();
            if deleted_count == 0 {
                return Ok(0_usize);
            }
            vault.empty_trash()?;
            Ok(deleted_count)
        }) {
            Ok(0) => error_response(404, "No snippets in trash"),
            Ok(deleted_count) => json_response(
                200,
                json!({ "message": format!("Successfully emptied trash: {deleted_count} snippet(s) deleted") }),
            ),
            Err(error) => core_error_response(error),
        },
        ("DELETE", ["snippets", id, "tags", tag_id]) => {
            match (id.parse::<u64>(), tag_id.parse::<u64>()) {
                (Ok(id), Ok(tag_id)) => match with_vault(root, |vault| {
                    let snippet = vault.snippet(id).ok_or(CoreError::SnippetNotFound(id))?;
                    if vault.tags().iter().all(|tag| tag.id != tag_id) {
                        return Err(CoreError::TagNotFound(tag_id));
                    }
                    if !snippet.tags.contains(&tag_id) {
                        return Ok(false);
                    }
                    vault.remove_tag_from_snippet(id, tag_id)?;
                    Ok(true)
                }) {
                    Ok(true) => {
                        json_response(200, json!({ "message": "Tag removed from snippet" }))
                    }
                    Ok(false) => error_response(404, "Tag is not associated with this snippet"),
                    Err(error) => core_error_response(error),
                },
                _ => error_response(404, "Snippet not found"),
            }
        }
        ("DELETE", ["snippets", id, "contents", content_id]) => {
            match (id.parse::<u64>(), content_id.parse::<u64>()) {
                (Ok(id), Ok(content_id)) => {
                    match with_vault(root, |vault| vault.delete_fragment(id, content_id)) {
                        Ok(()) => {
                            json_response(200, json!({ "message": "Snippet content deleted" }))
                        }
                        Err(error) => core_error_response(error),
                    }
                }
                _ => error_response(404, "Snippet content not found"),
            }
        }
        ("DELETE", ["snippets", id]) => match id.parse::<u64>() {
            Ok(id) => match with_vault(root, |vault| vault.delete_snippet_permanently(id)) {
                Ok(()) => json_response(200, json!({ "message": "Snippet deleted" })),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Snippet not found"),
        },
        ("POST", ["snippets", id, "contents"]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::SNIPPET_CONTENTS_ADD)) {
                (Ok(id), Ok(body)) => {
                    let input = NewFragment {
                        label: body
                            .get("label")
                            .and_then(|value| value.as_str())
                            .unwrap_or("Fragment")
                            .to_string(),
                        language: body
                            .get("language")
                            .and_then(|value| value.as_str())
                            .unwrap_or("plain_text")
                            .to_string(),
                        value: body
                            .get("value")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                    };
                    match with_vault(root, |vault| vault.create_fragment(id, input)) {
                        Ok(id) => json_response(200, json!({ "id": id })),
                        Err(error) => core_error_response(error),
                    }
                }
                (Err(_), _) => error_response(404, "Snippet not found"),
                (_, Err(response)) => response,
            }
        }
        ("PATCH", ["snippets", id, "contents", "order"]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::SNIPPET_CONTENTS_ORDER)) {
                (Ok(id), Ok(body)) => {
                    let content_ids = body
                        .get("contentIds")
                        .and_then(|value| value.as_array())
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|value| value.as_u64())
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    if content_ids.is_empty() {
                        error_response(400, "Expected positive integer content IDs")
                    } else {
                        match with_vault(root, |vault| vault.reorder_fragments(id, &content_ids)) {
                            Ok(()) => json_response(
                                200,
                                json!({ "message": "Snippet contents reordered" }),
                            ),
                            Err(error) => core_error_response(error),
                        }
                    }
                }
                (Err(_), _) => error_response(404, "Snippet not found"),
                (_, Err(response)) => response,
            }
        }
        ("PATCH", ["snippets", id, "contents", content_id]) => {
            match (
                id.parse::<u64>(),
                content_id.parse::<u64>(),
                read_schema_body(&mut request, &crate::typebox::dto::SNIPPET_CONTENTS_UPDATE),
            ) {
                (Ok(id), Ok(content_id), Ok(body)) => {
                    let patch = FragmentPatch {
                        label: body
                            .get("label")
                            .and_then(|value| value.as_str())
                            .map(str::to_string),
                        language: body
                            .get("language")
                            .and_then(|value| value.as_str())
                            .map(str::to_string),
                        value: body
                            .get("value")
                            .and_then(|value| value.as_str())
                            .map(str::to_string),
                    };
                    match with_vault(root, |vault| vault.update_fragment(id, content_id, patch)) {
                        Ok(()) => {
                            json_response(200, json!({ "message": "Snippet content updated" }))
                        }
                        Err(error) => core_error_response(error),
                    }
                }
                (Err(_), _, _) | (_, Err(_), _) => error_response(404, "Snippet content not found"),
                (_, _, Err(response)) => response,
            }
        }
        ("GET", ["swagger"]) | ("HEAD", ["swagger"]) => html_response(200, SWAGGER_HTML),
        ("GET", ["swagger", "json"]) | ("HEAD", ["swagger", "json"]) => {
            json_response(200, openapi_spec())
        }
        ("POST", ["captures"]) => match read_schema_body(&mut request, &crate::typebox::dto::CAPTURE_REQUEST) {
            Ok(body) => {
                let target = body
                    .get("target")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let validation = match target {
                    "code" if trimmed_body_string(&body, "text").is_none() => {
                        Some("Code capture requires selected text")
                    }
                    "notes"
                        if trimmed_body_string(&body, "text").is_none()
                            && trimmed_body_string(&body, "markdown").is_none() =>
                    {
                        Some("Notes capture requires text or markdown content")
                    }
                    "code" | "notes" | "http" => None,
                    _ => Some("Capture target must be code, notes, or http"),
                };
                if let Some(message) = validation {
                    json_cors_response(400, json!({ "message": message }))
                } else {
                    let folder_id = body.get("folderId").and_then(|value| value.as_u64());
                    let result = match target {
                        "code" => with_vault(root, |vault| {
                            let existing = vault
                                .snippets()
                                .iter()
                                .filter(|snippet| {
                                    snippet.is_deleted == 0 && snippet.folder_id == folder_id
                                })
                                .map(|snippet| snippet.name.clone())
                                .collect::<Vec<_>>();
                            let name = unique_capture_name(&existing, &capture_name(&body, target));
                            let id = vault.create_snippet(&name, folder_id, None)?;
                            vault.create_fragment(
                                id,
                                NewFragment {
                                    label: name.clone(),
                                    language: trimmed_body_string(&body, "language")
                                        .unwrap_or("plain_text")
                                        .to_string(),
                                    value: body
                                        .get("text")
                                        .and_then(|value| value.as_str())
                                        .unwrap_or_default()
                                        .to_string(),
                                },
                            )?;
                            if let Some(description) = capture_description(&body) {
                                vault.update_snippet(
                                    id,
                                    SnippetPatch {
                                        description: Some(Some(description)),
                                        ..SnippetPatch::default()
                                    },
                                )?;
                            }
                            Ok(id)
                        }),
                        "notes" => with_notes_vault(root, |notes| {
                            let existing = notes
                                .notes()
                                .iter()
                                .filter(|note| note.is_deleted == 0 && note.folder_id == folder_id)
                                .map(|note| note.name.clone())
                                .collect::<Vec<_>>();
                            let name = unique_capture_name(&existing, &capture_name(&body, target));
                            notes.create_note(&name, folder_id, None).and_then(|id| {
                                notes.update_note(
                                    id,
                                    NotePatch {
                                        content: Some(note_capture_content(&body)),
                                        ..NotePatch::default()
                                    },
                                )?;
                                Ok(id)
                            })
                        }),
                        _ => with_http_vault(root, |http| {
                            let existing = http
                                .requests()
                                .iter()
                                .filter(|request| {
                                    request.is_deleted == 0 && request.folder_id == folder_id
                                })
                                .map(|request| request.name.clone())
                                .collect::<Vec<_>>();
                            let name = unique_capture_name(&existing, &capture_name(&body, target));
                            http.create_request(&name, folder_id).and_then(|id| {
                                http.update_request(
                                    id,
                                    HttpRequestPatch {
                                        method: trimmed_body_string(&body, "method")
                                            .unwrap_or("GET")
                                            .to_string()
                                            .into(),
                                        url: trimmed_body_string(&body, "url")
                                            .or_else(|| source_string(&body, "url"))
                                            .unwrap_or_default()
                                            .to_string()
                                            .into(),
                                        description: capture_description(&body)
                                            .unwrap_or_default()
                                            .into(),
                                        ..HttpRequestPatch::default()
                                    },
                                )?;
                                Ok(id)
                            })
                        }),
                    };
                    match result {
                        Ok(id) => json_cors_response(200, json!({ "target": target, "id": id })),
                        Err(error) => core_error_response(error),
                    }
                }
            }
            Err(response) => response,
        },
        ("POST", ["http-import", "preview"]) => match read_schema_body(&mut request, &crate::typebox::dto::HTTP_IMPORT_PREVIEW) {
            Ok(body) => match http_import_files_from_body(&body) {
                Ok(files) => match preview_http_import_files(&files) {
                    Ok(preview) => json_response(200, http_import_preview_json(preview)),
                    Err(error) => core_error_response(error),
                },
                Err(message) => error_response(400, &message),
            },
            Err(response) => response,
        },
        ("POST", ["http-import", "apply"]) => match read_schema_body(&mut request, &crate::typebox::dto::HTTP_IMPORT_APPLY) {
            Ok(body) => match http_import_files_from_body(&body) {
                Ok(files) => {
                    let selected_collections = body
                        .get("selectedCollectionIndexes")
                        .and_then(|value| value.as_array())
                        .map(|items| items.iter().filter_map(|value| value.as_u64()).collect::<Vec<_>>());
                    let selected_environments = body
                        .get("selectedEnvironmentIndexes")
                        .and_then(|value| value.as_array())
                        .map(|items| items.iter().filter_map(|value| value.as_u64()).collect::<Vec<_>>());
                    match apply_http_import_api(
                        root,
                        &files,
                        selected_collections.as_ref(),
                        selected_environments.as_ref(),
                    ) {
                        Ok(value) => json_response(200, value),
                        Err(error) => core_error_response(error),
                    }
                }
                Err(message) => error_response(400, &message),
            },
            Err(response) => response,
        },
        ("POST", ["imports", "preview"]) | ("POST", ["imports", "apply"]) => {
            let applying = segments.as_slice() == ["imports", "apply"];
            match read_schema_body(&mut request, &crate::typebox::dto::IMPORT_INPUT) {
                Ok(body) => {
                    let files = body_import_files(&body)
                        .iter()
                        .map(|(name, content, base64, relative)| {
                            let decoded = if *base64 {
                                base64::Engine::decode(
                                    &base64::engine::general_purpose::STANDARD,
                                    content.as_bytes(),
                                )
                                .map(|bytes| String::from_utf8_lossy(&bytes).to_string())
                                .unwrap_or_else(|_| content.clone())
                            } else {
                                content.clone()
                            };
                            (name.clone(), decoded, relative.clone())
                        })
                        .collect::<Vec<_>>();
                    let explicit_source = body.get("source").and_then(|value| value.as_str());
                    let space = body.get("space").and_then(|value| value.as_str());
                    let url = body
                        .get("url")
                        .and_then(|value| value.as_str())
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                    let snippet_files = files
                        .iter()
                        .map(|(name, content, relative)| SnippetImportFile {
                            name: name.clone(),
                            content: content.clone(),
                            relative_path: relative.clone(),
                        })
                        .collect::<Vec<_>>();
                    let note_files = files
                        .iter()
                        .map(|(name, content, relative)| NoteImportFile {
                            name: name.clone(),
                            content: content.clone(),
                            relative_path: relative.clone(),
                        })
                        .collect::<Vec<_>>();
                    let has_markdown = files.iter().any(|(name, _, relative)| {
                        let path = if relative.is_empty() { name } else { relative };
                        path.to_ascii_lowercase().ends_with(".md")
                    });
                    let detected = explicit_source.map(|value| value.to_string()).or_else(|| {
                        if space == Some("notes") {
                            Some("obsidian".into())
                        } else if !url.is_empty() {
                            Some("github-gists".into())
                        } else if space == Some("code") {
                            detect_snippet_import_source(&snippet_files).map(|source| match source {
                                SnippetImportSource::VSCode => "vscode-snippets".into(),
                                SnippetImportSource::Raycast => "raycast-snippets".into(),
                                SnippetImportSource::SnippetsLab => "snippetslab".into(),
                                SnippetImportSource::GitHubGist => "github-gists".into(),
                            })
                        } else if has_markdown {
                            Some("obsidian".into())
                        } else {
                            detect_snippet_import_source(&snippet_files).map(|source| match source {
                                SnippetImportSource::VSCode => "vscode-snippets".into(),
                                SnippetImportSource::Raycast => "raycast-snippets".into(),
                                SnippetImportSource::SnippetsLab => "snippetslab".into(),
                                SnippetImportSource::GitHubGist => "github-gists".into(),
                            })
                        }
                    });
                    let Some(source) = detected else {
                        return finish_request(
                            request,
                            error_response(400, "Import format could not be detected"),
                        );
                    };
                    let snippet_source = match source.as_str() {
                        "vscode-snippets" => Some(SnippetImportSource::VSCode),
                        "raycast-snippets" => Some(SnippetImportSource::Raycast),
                        "snippetslab" => Some(SnippetImportSource::SnippetsLab),
                        "github-gists" => Some(SnippetImportSource::GitHubGist),
                        _ => None,
                    };
                    if source == "obsidian" {
                        if applying {
                            let result = with_notes_vault(root, |vault| {
                                let before = vault
                                    .notes()
                                    .iter()
                                    .map(|note| note.id)
                                    .collect::<std::collections::HashSet<_>>();
                                let summary = apply_obsidian_import(vault, &note_files)?;
                                let created = vault
                                    .notes()
                                    .iter()
                                    .filter(|note| !before.contains(&note.id))
                                    .map(|note| note.name.clone())
                                    .collect::<Vec<_>>();
                                let root_name = summary
                                    .root_folder
                                    .and_then(|id| {
                                        vault.folders().iter().find(|folder| folder.id == id)
                                    })
                                    .map(|folder| folder.name.clone())
                                    .unwrap_or_default();
                                Ok(json!({
                                    "createdRootFolderName": root_name,
                                    "createdSnippetNames": created,
                                    "folders": summary.folders,
                                    "notes": summary.notes,
                                    "snippets": 0,
                                    "source": "obsidian",
                                    "tags": summary.tags,
                                    "warnings": summary
                                        .warnings
                                        .iter()
                                        .map(|warning| structured_import_warning_json(warning))
                                        .collect::<Vec<_>>(),
                                }))
                            });
                            match result {
                                Ok(value) => json_response(200, value),
                                Err(error) => core_error_response(error),
                            }
                        } else {
                            let preview = preview_obsidian_import(&note_files);
                            json_response(
                                200,
                                json!({
                                    "folders": preview
                                        .folders
                                        .iter()
                                        .map(|(path, count)| json!({ "path": path, "snippets": count }))
                                        .collect::<Vec<_>>(),
                                    "groups": [],
                                    "notes": preview.notes,
                                    "snippets": 0,
                                    "source": "obsidian",
                                    "tags": preview.tags,
                                    "warnings": preview
                                        .warnings
                                        .iter()
                                        .map(|warning| structured_import_warning_json(warning))
                                        .collect::<Vec<_>>(),
                                }),
                            )
                        }
                    } else if let Some(snippet_source) = snippet_source {
                        let parsed = if snippet_source == SnippetImportSource::GitHubGist {
                            match fetch_github_gist_import(&url) {
                                Ok(result) => Some(result),
                                Err(_) => None,
                            }
                        } else {
                            Some(scripta_core::parse_snippet_import_files(
                                snippet_source,
                                &snippet_files,
                            ))
                        };
                        let Some(parsed) = parsed else {
                            return finish_request(
                                request,
                                error_response(400, "GitHub Gist import failed"),
                            );
                        };
                        if applying {
                            let result = with_vault(root, |vault| {
                                let before = vault
                                    .snippets()
                                    .iter()
                                    .map(|snippet| snippet.id)
                                    .collect::<std::collections::HashSet<_>>();
                                let summary = apply_snippet_import_result(
                                    vault,
                                    snippet_source,
                                    parsed,
                                )?;
                                let created = vault
                                    .snippets()
                                    .iter()
                                    .filter(|snippet| !before.contains(&snippet.id))
                                    .map(|snippet| snippet.name.clone())
                                    .collect::<Vec<_>>();
                                let root_name = summary
                                    .root_folder
                                    .and_then(|id| {
                                        vault.folders().iter().find(|folder| folder.id == id)
                                    })
                                    .map(|folder| folder.name.clone())
                                    .unwrap_or_default();
                                Ok(json!({
                                    "createdRootFolderName": root_name,
                                    "createdSnippetNames": created,
                                    "folders": summary.folders,
                                    "notes": 0,
                                    "snippets": summary.snippets,
                                    "source": source,
                                    "tags": summary.tags,
                                    "warnings": summary
                                        .warnings
                                        .iter()
                                        .map(|warning| structured_import_warning_json(warning))
                                        .collect::<Vec<_>>(),
                                }))
                            });
                            match result {
                                Ok(value) => json_response(200, value),
                                Err(error) => core_error_response(error),
                            }
                        } else {
                            let preview = preview_snippet_import_result(&parsed);
                            json_response(
                                200,
                                json!({
                                    "folders": preview
                                        .folders
                                        .iter()
                                        .map(|(path, count)| json!({ "path": path, "snippets": count }))
                                        .collect::<Vec<_>>(),
                                    "groups": [],
                                    "notes": 0,
                                    "snippets": preview.snippets,
                                    "source": source,
                                    "tags": preview.tags,
                                    "warnings": preview
                                        .warnings
                                        .iter()
                                        .map(|warning| structured_import_warning_json(warning))
                                        .collect::<Vec<_>>(),
                                }),
                            )
                        }
                    } else {
                        error_response(400, "Import format could not be detected")
                    }
                }
                Err(response) => response,
            }
        }
        ("GET", ["http-requests"]) => {
            let query_pairs = parsed
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
            let query_params: serde_json::Map<String, serde_json::Value> = query_pairs
                .iter()
                .map(|(key, value)| (key.to_string(), serde_json::Value::String(value.to_string())))
                .collect();
            if let Err(response) = validate_query(&crate::typebox::dto::HTTP_REQUESTS_QUERY, &query_params) {
                let _ = request.respond(response);
                return;
            }
            let query = http_query_from_pairs(&query_pairs);
            match with_http_vault(root, |vault| {
                Ok(vault
                    .search(&query)
                    .iter()
                    .map(|request| http_request_json(request, false))
                    .collect::<Vec<_>>())
            }) {
                Ok(items) => json_response(200, serde_json::Value::Array(items)),
                Err(error) => core_error_response(error),
            }
        }
        ("GET", ["http-requests", id]) => match id.parse::<u64>() {
            Ok(id) => match with_http_vault(root, |vault| {
                vault
                    .request(id)
                    .map(|request| http_request_json(request, true))
                    .ok_or(CoreError::InvalidInput("request not found"))
            }) {
                Ok(value) => json_response(200, value),
                Err(CoreError::InvalidInput(_)) => error_response(404, "Request not found"),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Request not found"),
        },
        ("POST", ["http-requests"]) => match read_schema_body(&mut request, &crate::typebox::dto::HTTP_REQUESTS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let folder_id = body.get("folderId").and_then(|value| value.as_u64());
                let mut patch = HttpRequestPatch::default();
                if let Some(protocol) = body.get("protocol").and_then(|value| value.as_str()) {
                    patch.protocol = Some(Some(protocol.to_string()));
                }
                if let Some(method) = body.get("method").and_then(|value| value.as_str()) {
                    patch.method = Some(method.to_string());
                }
                if let Some(url) = body.get("url").and_then(|value| value.as_str()) {
                    patch.url = Some(url.to_string());
                }
                if let Some(invalid) = validate_api_entry_name(name, "request") {
                    invalid
                } else {
                match with_http_vault(root, |vault| {
                    let id = vault.create_request(name, folder_id)?;
                    if patch != HttpRequestPatch::default() {
                        vault.update_request(id, patch)?;
                    }
                    Ok(id)
                }) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => storage_error_response(error, "Request with this name already exists in this folder"),
                }
                }
            }
            Err(response) => response,
        },
        ("PUT", ["http-requests", id, "runtime"]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::HTTP_RUNTIME_SAVE)) {
                (Ok(id), Ok(body)) => {
                    let runtime_json = body
                        .get("runtime")
                        .cloned()
                        .unwrap_or(serde_json::Value::Null);
                    if !valid_http_runtime_shape(&runtime_json) {
                        error_response(400, "Invalid runtime rules")
                    } else {
                        let expected = body
                            .get("expectedRevision")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string();
                        match with_http_vault(root, |vault| {
                            let Some(existing) = vault.request(id) else {
                                return Ok(Err(404u16));
                            };
                            let (_runtime, state, revision) = http_runtime_read(existing);
                            if state != "ready"
                                || revision.as_deref() != Some(expected.as_str())
                            {
                                return Ok(Err(409));
                            }
                            let runtime_yaml = json_to_yaml(&runtime_json);
                            vault.update_request(
                                id,
                                HttpRequestPatch {
                                    runtime: Some(Some(runtime_yaml.clone())),
                                    ..HttpRequestPatch::default()
                                },
                            )?;
                            Ok(Ok(http_runtime_revision(&runtime_yaml)))
                        }) {
                            Ok(Ok(runtime_revision)) => {
                                json_response(200, json!({ "runtimeRevision": runtime_revision }))
                            }
                            Ok(Err(404)) => error_response(404, "Request not found"),
                            Ok(Err(_)) => {
                                error_response(409, "Runtime unavailable or changed on disk")
                            }
                            Err(error) => core_error_response(error),
                        }
                    }
                }
                (Err(_), _) => error_response(404, "Request not found"),
                (_, Err(response)) => response,
            }
        }
        ("PATCH", ["http-requests", id]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::HTTP_REQUESTS_UPDATE)) {
                (Ok(id), Ok(body)) => {
                    let mut patch = HttpRequestPatch::default();
                    if let Some(name) = body.get("name").and_then(|value| value.as_str()) {
                        patch.name = Some(name.to_string());
                    }
                    if body.get("folderId").is_some() {
                        patch.folder_id = Some(body["folderId"].as_u64());
                    }
                    if let Some(protocol) = body.get("protocol").and_then(|value| value.as_str()) {
                        patch.protocol = Some(Some(protocol.to_string()));
                    }
                    if let Some(method) = body.get("method").and_then(|value| value.as_str()) {
                        patch.method = Some(method.to_string());
                    }
                    if let Some(url) = body.get("url").and_then(|value| value.as_str()) {
                        patch.url = Some(url.to_string());
                    }
                    if let Some(headers) = body.get("headers") {
                        patch.headers = serde_json::from_value::<Vec<HttpKeyValue>>(headers.clone()).ok();
                    }
                    if let Some(query) = body.get("query") {
                        patch.query = serde_json::from_value::<Vec<HttpKeyValue>>(query.clone()).ok();
                    }
                    if let Some(body_type) = body.get("bodyType").and_then(|value| value.as_str()) {
                        patch.body_type = Some(body_type.to_string());
                    }
                    if body.get("body").is_some() {
                        patch.body = Some(
                            body["body"].as_str().map(|value| value.to_string()),
                        );
                    }
                    if let Some(form_data) = body.get("formData") {
                        patch.form_data =
                            serde_json::from_value::<Vec<HttpFormDataEntry>>(form_data.clone()).ok();
                    }
                    if let Some(auth) = body.get("auth") {
                        patch.auth = serde_json::from_value::<HttpAuth>(auth.clone()).ok();
                    }
                    if let Some(description) =
                        body.get("description").and_then(|value| value.as_str())
                    {
                        patch.description = Some(description.to_string());
                    }
                    if let Some(is_favorites) =
                        body.get("isFavorites").and_then(|value| value.as_u64())
                    {
                        patch.is_favorites = Some(is_favorites as u8);
                    }
                    if let Some(is_deleted) = body.get("isDeleted").and_then(|value| value.as_u64())
                    {
                        patch.is_deleted = Some(is_deleted as u8);
                    }
                    if patch == HttpRequestPatch::default() {
                        error_response(400, "Need at least one field to update")
                    } else if let Some(invalid) = patch
                        .name
                        .as_deref()
                        .and_then(|name| validate_api_entry_name(name, "request"))
                    {
                        invalid
                    } else {
                        let expected_revision = body
                            .get("expectedRevision")
                            .and_then(|value| value.as_str())
                            .map(|value| value.to_string());
                        match with_http_vault(root, |vault| {
                            let Some(existing) = vault.request(id) else {
                                return Ok(Err(404u16));
                            };
                            if let Some(expected) = &expected_revision
                                && http_request_content_revision(existing) != *expected
                            {
                                return Ok(Err(409));
                            }
                            vault.update_request(id, patch)?;
                            let revision = vault
                                .request(id)
                                .map(http_request_content_revision)
                                .unwrap_or_default();
                            Ok(Ok(revision))
                        }) {
                            Ok(Ok(content_revision)) => json_response(
                                200,
                                json!({ "message": "Request updated", "contentRevision": content_revision }),
                            ),
                            Ok(Err(404)) => error_response(404, "Request not found"),
                            Ok(Err(_)) => error_response(409, "Request changed on disk"),
                            Err(error) => storage_error_response(error, "Request with this name already exists in this folder"),
                        }
                    }
                }
                (Err(_), _) => error_response(404, "Request not found"),
                (_, Err(response)) => response,
            }
        }
        ("DELETE", ["http-requests", "trash"]) => {
            match with_http_vault(root, |vault| {
                let trashed = vault
                    .requests()
                    .iter()
                    .filter(|request| request.is_deleted == 1)
                    .map(|request| request.id)
                    .collect::<Vec<_>>();
                for id in &trashed {
                    vault.delete_request_permanently(*id)?;
                }
                Ok(trashed.len())
            }) {
                Ok(0) => error_response(404, "No HTTP requests in trash"),
                Ok(count) => json_response(
                    200,
                    json!({ "message": format!("Successfully emptied trash: {count} request(s) deleted") }),
                ),
                Err(error) => core_error_response(error),
            }
        }
        ("DELETE", ["http-requests", id]) => match id.parse::<u64>() {
            Ok(id) => match with_http_vault(root, |vault| {
                if vault.request(id).is_none() {
                    return Err(CoreError::InvalidInput("request not found"));
                }
                vault.delete_request_permanently(id)
            }) {
                Ok(()) => json_response(200, json!({ "message": "Request deleted" })),
                Err(CoreError::InvalidInput(_)) => error_response(404, "Request not found"),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Request not found"),
        },
        ("GET", ["http-folders"]) => match with_http_vault(root, |vault| {
            Ok(vault
                .folders()
                .iter()
                .map(http_folder_json)
                .collect::<Vec<_>>())
        }) {
            Ok(items) => json_response(200, serde_json::Value::Array(items)),
            Err(error) => core_error_response(error),
        },
        ("GET", ["http-folders", "tree"]) => {
            match with_http_vault(root, |vault| Ok(http_folder_tree_json(vault.folders(), None))) {
                Ok(items) => json_response(200, serde_json::Value::Array(items)),
                Err(error) => core_error_response(error),
            }
        }
        ("POST", ["http-folders"]) => match read_schema_body(&mut request, &crate::typebox::dto::HTTP_FOLDERS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let parent_id = body.get("parentId").and_then(|value| value.as_u64());
                let icon = body
                    .get("icon")
                    .and_then(|value| value.as_str())
                    .map(|value| value.to_string());
                if let Some(invalid) = validate_api_entry_name(name, "folder") {
                    invalid
                } else {
                match with_http_vault(root, |vault| {
                    let id = vault.create_folder(name, parent_id)?;
                    if let Some(icon) = icon {
                        vault.update_folder(
                            id,
                            HttpFolderPatch {
                                icon: Some(Some(icon)),
                                ..HttpFolderPatch::default()
                            },
                        )?;
                    }
                    Ok(id)
                }) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
                }
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["http-folders", id]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::HTTP_FOLDERS_UPDATE)) {
                (Ok(id), Ok(body)) => {
                    let mut patch = HttpFolderPatch::default();
                    if let Some(name) = body.get("name").and_then(|value| value.as_str()) {
                        patch.name = Some(name.to_string());
                    }
                    if body.get("icon").is_some() {
                        patch.icon =
                            Some(body["icon"].as_str().map(|value| value.to_string()));
                    }
                    if body.get("parentId").is_some() {
                        patch.parent_id = Some(body["parentId"].as_u64());
                    }
                    if let Some(is_open) = body.get("isOpen").and_then(|value| value.as_u64()) {
                        patch.is_open = Some(is_open as u8);
                    }
                    if let Some(order_index) =
                        body.get("orderIndex").and_then(|value| value.as_u64())
                    {
                        patch.order_index = Some(order_index);
                    }
                    if let Some(config) = body.get("collectionConfig") {
                        patch.collection_config = if config.is_null() {
                            Some(None)
                        } else {
                            Some(Some(json_to_yaml(config)))
                        };
                    }
                    if patch == HttpFolderPatch::default() {
                        error_response(400, "Need at least one field to update")
                    } else if let Some(invalid) = patch
                        .name
                        .as_deref()
                        .and_then(|name| validate_api_entry_name(name, "folder"))
                    {
                        invalid
                    } else {
                        match with_http_vault(root, |vault| vault.update_folder(id, patch)) {
                            Ok(()) => {
                                json_response(200, json!({ "message": "Folder updated" }))
                            }
                            Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
                        }
                    }
                }
                (Err(_), _) => error_response(404, "Folder not found"),
                (_, Err(response)) => response,
            }
        }
        ("DELETE", ["http-folders", id]) => match id.parse::<u64>() {
            Ok(id) => match with_http_vault(root, |vault| vault.delete_folder(id)) {
                Ok(()) => json_response(200, json!({ "message": "Folder deleted" })),
                Err(error) => storage_error_response(error, "Folder with this name already exists on this level"),
            },
            Err(_) => error_response(404, "Folder not found"),
        },
        ("GET", ["http-environments"]) => match with_http_vault(root, |vault| {
            Ok(json!({
                "activeId": vault.active_environment_id(),
                "items": vault
                    .environments()
                    .iter()
                    .map(|environment| http_environment_json(root, environment))
                    .collect::<Vec<_>>(),
            }))
        }) {
            Ok(value) => json_response(200, value),
            Err(error) => core_error_response(error),
        },
        ("POST", ["http-environments"]) => match read_schema_body(&mut request, &crate::typebox::dto::HTTP_ENVIRONMENTS_ADD) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let variables = body
                    .get("variables")
                    .and_then(|value| value.as_object())
                    .map(|object| {
                        object
                            .iter()
                            .filter_map(|(key, value)| {
                                value.as_str().map(|value| (key.clone(), value.to_string()))
                            })
                            .collect::<std::collections::BTreeMap<_, _>>()
                    })
                    .unwrap_or_default();
                if let Some(invalid) = validate_api_entry_name(name, "folder") {
                    invalid
                } else {
                match with_http_vault(root, |vault| vault.create_environment(name, variables)) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => storage_error_response(error, "Environment with this name already exists"),
                }
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["http-environments", id]) => {
            match (id.parse::<u64>(), read_schema_body(&mut request, &crate::typebox::dto::HTTP_ENVIRONMENTS_UPDATE)) {
                (Ok(id), Ok(body)) => {
                    let name = body
                        .get("name")
                        .and_then(|value| value.as_str())
                        .map(|value| value.to_string());
                    let variables = body
                        .get("variables")
                        .and_then(|value| value.as_object())
                        .map(|object| {
                            object
                                .iter()
                                .filter_map(|(key, value)| {
                                    value.as_str().map(|value| (key.clone(), value.to_string()))
                                })
                                .collect::<std::collections::BTreeMap<_, _>>()
                        });
                    if name.is_none() && variables.is_none() {
                        error_response(400, "Need at least one field to update")
                    } else if let Some(invalid) =
                        name.as_deref().and_then(|name| validate_api_entry_name(name, "folder"))
                    {
                        invalid
                    } else {
                        match with_http_vault(root, |vault| {
                            vault.update_environment(id, name, variables)
                        }) {
                            Ok(()) => {
                                json_response(200, json!({ "message": "Environment updated" }))
                            }
                            Err(CoreError::InvalidInput(_)) => {
                                error_response(404, "Environment not found")
                            }
                            Err(error) => storage_error_response(error, "Environment with this name already exists"),
                        }
                    }
                }
                (Err(_), _) => error_response(404, "Environment not found"),
                (_, Err(response)) => response,
            }
        }
        ("DELETE", ["http-environments", id]) => match id.parse::<u64>() {
            Ok(id) => match with_http_vault(root, |vault| vault.delete_environment(id)) {
                Ok(()) => json_response(200, json!({ "message": "Environment deleted" })),
                Err(CoreError::InvalidInput(_)) => error_response(404, "Environment not found"),
                Err(error) => core_error_response(error),
            },
            Err(_) => error_response(404, "Environment not found"),
        },
        ("POST", ["http-environments", "active"]) => match read_schema_body(&mut request, &crate::typebox::dto::HTTP_ENVIRONMENTS_SET_ACTIVE) {
            Ok(body) => {
                let id = if body.get("id").is_some_and(|value| value.is_null()) {
                    None
                } else {
                    body.get("id").and_then(|value| value.as_u64())
                };
                let missing = body.get("id").is_some() && !body["id"].is_null() && id.is_none();
                if missing {
                    error_response(404, "Environment not found")
                } else {
                    match with_http_vault(root, |vault| vault.select_environment(id)) {
                        Ok(()) => {
                            json_response(200, json!({ "message": "Active environment set" }))
                        }
                        Err(CoreError::InvalidInput(_)) => {
                            error_response(404, "Environment not found")
                        }
                        Err(error) => core_error_response(error),
                    }
                }
            }
            Err(response) => response,
        },
        ("GET", ["http-history"]) => match with_http_vault(root, |vault| {
            Ok(vault
                .all_history_entries()
                .iter()
                .map(|entry| {
                    let mut value = json!({
                        "id": entry.id,
                        "requestId": entry.request_id,
                        "method": entry.method,
                        "url": entry.url,
                        "status": entry.status,
                        "durationMs": entry.duration_ms,
                        "sizeBytes": entry.size_bytes,
                        "requestedAt": entry.requested_at,
                        "hasResponse": entry.snapshot_file.is_some() && entry.status.is_some(),
                    });
                    if let Some(error) = &entry.error {
                        value["error"] = serde_json::Value::String(error.clone());
                    }
                    if let Some(snapshot_file) = &entry.snapshot_file {
                        value["snapshotFile"] =
                            serde_json::Value::String(snapshot_file.clone());
                    }
                    value
                })
                .collect::<Vec<_>>())
        }) {
            Ok(items) => json_response(200, serde_json::Value::Array(items)),
            Err(error) => core_error_response(error),
        },
        ("DELETE", ["http-history"]) => {
            match with_http_vault(root, |vault| vault.clear_history()) {
                Ok(()) => json_response(200, json!({ "message": "History cleared" })),
                Err(error) => core_error_response(error),
            }
        }
        _ => error_response(404, "Not found"),
    };
    let _ = request.respond(response);
}

pub fn start_api_server(
    root: Arc<RwLock<PathBuf>>,
    port: u16,
    session_token: String,
    integration: Arc<Mutex<ApiIntegrationConfig>>,
    mcp_config: Arc<Mutex<crate::mcp::McpConfig>>,
) -> ApiServerHandle {
    let address = format!("127.0.0.1:{port}");
    match Server::http(&address) {
        Ok(server) => {
            let bound_port = server
                .server_addr()
                .to_string()
                .rsplit(':')
                .next()
                .and_then(|port| port.parse::<u16>().ok());
            // scan the vaults immediately in the background instead of inside
            // the first unlucky request: the one-time disk cost overlaps with
            // application startup, which is when the server comes up
            {
                let warmup_root = Arc::clone(&root);
                std::thread::spawn(move || {
                    let root = warmup_root
                        .read()
                        .map(|guard| guard.clone())
                        .unwrap_or_default();
                    if let Ok(service) = scripta_core::vault_service::shared_vault_service(&root) {
                        // the trigram index tokenizes the whole corpus once;
                        // it belongs in startup, not in the first search
                        let _ = service.with_vault(|vault| {
                            vault.warm_search_index();
                            Ok(())
                        });
                        let _ = service.with_notes(|notes| {
                            let _ = notes.warm_search_index();
                            Ok(())
                        });
                    }
                });
            }
            // bounded worker pool: vault state is mutex-guarded inside the
            // shared vault service, so concurrent requests are safe, and
            // request parsing and response writing now overlap with other
            // requests' vault work instead of queuing behind it on one thread
            let server = Arc::new(server);
            for _ in 0..4 {
                let worker_server = Arc::clone(&server);
                let worker_root = Arc::clone(&root);
                let worker_integration = Arc::clone(&integration);
                let worker_mcp = Arc::clone(&mcp_config);
                let session_token = session_token.clone();
                std::thread::spawn(move || loop {
                    let Ok(request) = worker_server.recv() else {
                        break;
                    };
                    // the vault can be relocated while the server is live; every
                    // request resolves the current root instead of the startup one.
                    let current_root = worker_root
                        .read()
                        .map(|guard| guard.clone())
                        .unwrap_or_default();
                    handle_request(
                        request,
                        &current_root,
                        port,
                        &session_token,
                        &worker_integration,
                        &worker_mcp,
                    );
                });
            }
            ApiServerHandle {
                bound_port,
                error: None,
            }
        }
        Err(error) => ApiServerHandle {
            bound_port: None,
            error: Some(error.to_string()),
        },
    }
}
