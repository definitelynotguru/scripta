//! Loopback HTTP API compatible with massCode's local integration surface.
//!
//! The server intentionally binds only to localhost. Vault access goes through the same core
//! storage implementation as the desktop UI; each request opens the Markdown vault fresh so API
//! writes never bypass frontmatter/state persistence rules.

use std::io::Read as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use scripta_core::{
    ContentSortField, ContentSortOrder, CoreError, Folder, FolderPatch, FragmentPatch,
    HttpRequestPatch, HttpVault, NewFragment, Note, NotePatch, NoteQuery, NotesVault, Snippet,
    SnippetPatch, SnippetQuery, Vault,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use tiny_http::{Header, Method, Response, Server, StatusCode};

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

fn json_response(status: u16, value: serde_json::Value) -> Response<std::io::Cursor<Vec<u8>>> {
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

fn error_response(status: u16, message: impl Into<String>) -> Response<std::io::Cursor<Vec<u8>>> {
    json_response(status, json!({ "message": message.into() }))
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
    let mut vault = Vault::open(root)?;
    action(&mut vault)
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
    let mut vault = NotesVault::open(root)?;
    action(&mut vault)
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
        sort: query_pairs
            .get("sort")
            .and_then(|value| match value.as_ref() {
                "name" => Some(ContentSortField::Name),
                "updatedAt" => Some(ContentSortField::UpdatedAt),
                "createdAt" => Some(ContentSortField::CreatedAt),
                _ => None,
            }),
        order: query_pairs
            .get("order")
            .and_then(|value| match value.as_ref() {
                "asc" => Some(ContentSortOrder::Asc),
                "desc" => Some(ContentSortOrder::Desc),
                _ => None,
            }),
    }
}

fn read_json_body(
    request: &mut tiny_http::Request,
) -> Result<serde_json::Value, Response<std::io::Cursor<Vec<u8>>>> {
    let mut body = String::new();
    if request
        .as_reader()
        .take(1024 * 1024)
        .read_to_string(&mut body)
        .is_err()
    {
        return Err(error_response(400, "Request body could not be read"));
    }
    serde_json::from_str(&body)
        .map_err(|error| error_response(400, format!("Invalid JSON body: {error}")))
}

fn parse_bool_number(value: Option<&str>) -> Option<u8> {
    value.and_then(|value| match value {
        "1" | "true" => Some(1),
        "0" | "false" => Some(0),
        _ => None,
    })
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

fn handle_request(
    mut request: tiny_http::Request,
    root: &PathBuf,
    port: u16,
    session_token: &str,
    integration: &Arc<Mutex<ApiIntegrationConfig>>,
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
    if is_capture {
        if !integration_authorized(&request, integration) {
            let _ = request.respond(json_cors_response(
                401,
                json!({ "message": "Unauthorized integration request" }),
            ));
            return;
        }
    } else {
        let integration_snippets_request = method == Method::Get
            && (segments_for(path) == ["snippets"]
                || (segments_for(path).len() == 2
                    && segments_for(path)[0] == "snippets"
                    && segments_for(path)[1].parse::<u64>().is_ok()));
        if !session_authorized(&request, session_token)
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
        ("POST", ["folders"]) => match read_json_body(&mut request) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let parent_id = body.get("parentId").and_then(|value| value.as_u64());
                match with_vault(root, |vault| vault.create_folder(name, parent_id)) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => core_error_response(error),
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["folders", id]) => match (id.parse::<u64>(), read_json_body(&mut request)) {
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
                match with_vault(root, |vault| vault.update_folder(id, patch)) {
                    Ok(()) => json_response(200, json!({ "message": "Folder updated" })),
                    Err(error) => core_error_response(error),
                }
            }
            (Err(_), _) => error_response(404, "Folder not found"),
            (_, Err(response)) => response,
        },
        ("DELETE", ["folders", id]) => match id.parse::<u64>() {
            Ok(id) => match with_vault(root, |vault| vault.delete_folder(id)) {
                Ok(()) => json_response(200, json!({ "message": "Folder deleted" })),
                Err(error) => core_error_response(error),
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
        ("POST", ["tags"]) => match read_json_body(&mut request) {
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
        ("GET", ["notes"]) => {
            let query_pairs = parsed
                .query_pairs()
                .collect::<std::collections::HashMap<_, _>>();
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
        ("POST", ["notes"]) => match read_json_body(&mut request) {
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
                match result {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => core_error_response(error),
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["notes", id, "content"]) => {
            match (id.parse::<u64>(), read_json_body(&mut request)) {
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
            match (id.parse::<u64>(), read_json_body(&mut request)) {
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
        ("PATCH", ["notes", id]) => match (id.parse::<u64>(), read_json_body(&mut request)) {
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
                match with_notes_vault(root, |vault| {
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
                }) {
                    Ok(()) => json_response(200, json!({ "message": "Note updated" })),
                    Err(error) => core_error_response(error),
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
        ("POST", ["note-folders"]) => match read_json_body(&mut request) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let parent_id = body.get("parentId").and_then(|value| value.as_u64());
                match with_notes_vault(root, |vault| vault.create_folder(name, parent_id)) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => core_error_response(error),
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["note-folders", id]) => {
            match (id.parse::<u64>(), read_json_body(&mut request)) {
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
                    match with_notes_vault(root, |vault| vault.update_folder(id, patch)) {
                        Ok(()) => json_response(200, json!({ "message": "Folder updated" })),
                        Err(error) => core_error_response(error),
                    }
                }
                (Err(_), _) => error_response(404, "Folder not found"),
                (_, Err(response)) => response,
            }
        }
        ("DELETE", ["note-folders", id]) => match id.parse::<u64>() {
            Ok(id) => match with_notes_vault(root, |vault| vault.delete_folder(id)) {
                Ok(()) => json_response(200, json!({ "message": "Folder deleted" })),
                Err(error) => core_error_response(error),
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
        ("POST", ["note-tags"]) => match read_json_body(&mut request) {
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
        ("PATCH", ["note-tags", id]) => match (id.parse::<u64>(), read_json_body(&mut request)) {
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
                ),
                is_inbox: parse_bool_number(query_pairs.get("isInbox").map(|value| value.as_ref()))
                    .map(|value| value == 1),
                sort: query_pairs
                    .get("sort")
                    .and_then(|value| match value.as_ref() {
                        "name" => Some(ContentSortField::Name),
                        "updatedAt" => Some(ContentSortField::UpdatedAt),
                        "createdAt" => Some(ContentSortField::CreatedAt),
                        _ => None,
                    }),
                order: query_pairs
                    .get("order")
                    .and_then(|value| match value.as_ref() {
                        "asc" => Some(ContentSortOrder::Asc),
                        "desc" => Some(ContentSortOrder::Desc),
                        _ => None,
                    }),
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
        ("POST", ["snippets"]) => match read_json_body(&mut request) {
            Ok(body) => {
                let name = body
                    .get("name")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default();
                let folder_id = body.get("folderId").and_then(|value| value.as_u64());
                match with_vault(root, |vault| vault.create_snippet(name, folder_id, None)) {
                    Ok(id) => json_response(200, json!({ "id": id })),
                    Err(error) => core_error_response(error),
                }
            }
            Err(response) => response,
        },
        ("PATCH", ["snippets", id]) => match (id.parse::<u64>(), read_json_body(&mut request)) {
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
                match with_vault(root, |vault| {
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
                }) {
                    Ok(()) => json_response(200, json!({ "message": "Snippet updated" })),
                    Err(error) => core_error_response(error),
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
            match (id.parse::<u64>(), read_json_body(&mut request)) {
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
            match (id.parse::<u64>(), read_json_body(&mut request)) {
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
                read_json_body(&mut request),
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
        ("POST", ["captures"]) => match read_json_body(&mut request) {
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
                        "notes" => (|| {
                            let mut notes = NotesVault::open(root)?;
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
                        })(),
                        _ => (|| {
                            let mut http = HttpVault::open(root)?;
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
                        })(),
                    };
                    match result {
                        Ok(id) => json_cors_response(200, json!({ "target": target, "id": id })),
                        Err(error) => core_error_response(error),
                    }
                }
            }
            Err(response) => response,
        },
        _ => error_response(404, "Not found"),
    };
    let _ = request.respond(response);
}

pub fn start_api_server(
    root: PathBuf,
    port: u16,
    session_token: String,
    integration: Arc<Mutex<ApiIntegrationConfig>>,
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
            let listener_integration = Arc::clone(&integration);
            std::thread::spawn(move || {
                for request in server.incoming_requests() {
                    handle_request(request, &root, port, &session_token, &listener_integration);
                }
            });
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
