//! massCode HTTP-space Markdown storage and request execution.
//!
//! HTTP requests are plain `.md` files: YAML frontmatter carries the request
//! model and the Markdown body is the request description. `.state.yaml`
//! carries massCode's folder/environment/index metadata; `.history` carries
//! YAML indexes and JSON response snapshots.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::error::{CoreError, Result};
use crate::model::{ContentSortField, ContentSortOrder, Id};

const HTTP_SPACE: &str = "http";
const STATE_FILE: &str = ".state.yaml";
const HISTORY_DIR: &str = ".history";
const HTTP_HISTORY_DEFAULT_LIMIT: u32 = 20;
const HTTP_HISTORY_LIMITS: [u32; 5] = [0, 10, 20, 50, 100];

fn valid_history_limit(value: u32) -> u32 {
    if HTTP_HISTORY_LIMITS.contains(&value) {
        value
    } else {
        HTTP_HISTORY_DEFAULT_LIMIT
    }
}
const STATE_VERSION: u64 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpKeyValue {
    pub key: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpFormDataEntry {
    pub key: String,
    pub value: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpAuth {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(rename = "awsSigV4", skip_serializing_if = "Option::is_none")]
    pub aws_sig_v4: Option<HttpAwsSigV4Auth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oauth2: Option<crate::oauth2::HttpOAuth2Auth>,
}

/// upstream massCode v6.5.0 `HttpAwsSigV4Config` — camelCase wire shape is a
/// massCode vault compatibility surface
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HttpAwsSigV4Auth {
    #[serde(rename = "accessKeyId", default)]
    pub access_key_id: String,
    #[serde(rename = "secretAccessKey", default)]
    pub secret_access_key: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub service: String,
    #[serde(rename = "sessionToken", skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
}

impl Default for HttpAuth {
    fn default() -> Self {
        Self {
            kind: "none".into(),
            key: None,
            value: None,
            location: None,
            token: None,
            username: None,
            password: None,
            aws_sig_v4: None,
            oauth2: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    pub id: Id,
    pub name: String,
    pub folder_id: Option<Id>,
    pub protocol: Option<String>,
    pub method: String,
    pub url: String,
    pub headers: Vec<HttpKeyValue>,
    pub query: Vec<HttpKeyValue>,
    pub body_type: String,
    pub body: Option<String>,
    pub form_data: Vec<HttpFormDataEntry>,
    pub auth: HttpAuth,
    pub runtime: Option<serde_yaml::Value>,
    pub description: String,
    pub path: PathBuf,
    pub is_favorites: u8,
    pub is_deleted: u8,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HttpRequestPatch {
    pub name: Option<String>,
    pub folder_id: Option<Option<Id>>,
    pub protocol: Option<Option<String>>,
    pub method: Option<String>,
    pub url: Option<String>,
    pub headers: Option<Vec<HttpKeyValue>>,
    pub query: Option<Vec<HttpKeyValue>>,
    pub body_type: Option<String>,
    pub body: Option<Option<String>>,
    pub form_data: Option<Vec<HttpFormDataEntry>>,
    pub auth: Option<HttpAuth>,
    pub runtime: Option<Option<serde_yaml::Value>>,
    pub description: Option<String>,
    pub is_favorites: Option<u8>,
    pub is_deleted: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpRequestQuery {
    pub folder_id: Option<Id>,
    pub is_favorites: Option<u8>,
    pub is_deleted: Option<u8>,
    pub is_inbox: Option<bool>,
    pub search: Option<String>,
    pub search_name_only: bool,
    pub sort: Option<ContentSortField>,
    pub order: Option<ContentSortOrder>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpFolder {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_config: Option<serde_yaml::Value>,
    pub parent_id: Option<Id>,
    pub is_open: u8,
    pub order_index: u64,
    pub created_at: u64,
    pub updated_at: u64,
}

impl Default for HttpFolder {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            icon: None,
            collection_config: None,
            parent_id: None,
            is_open: 1,
            order_index: 0,
            created_at: 0,
            updated_at: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HttpFolderPatch {
    pub name: Option<String>,
    pub icon: Option<Option<String>>,
    pub collection_config: Option<Option<serde_yaml::Value>>,
    pub parent_id: Option<Option<Id>>,
    pub is_open: Option<u8>,
    pub order_index: Option<u64>,
}

/// Parsed massCode collection configuration stored in folder frontmatter/state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpCollectionConfig {
    pub post_response_order: Option<String>,
    pub documentation: String,
    pub version: String,
    pub headers: Vec<HttpKeyValue>,
    pub variables: Vec<HttpKeyValue>,
    pub auth: HttpAuth,
    pub runtime: Option<serde_yaml::Value>,
}

/// One collection scope in root-to-leaf order. Scripts execute per scope even
/// when closer folders override other collection configuration.
#[derive(Clone, Debug, PartialEq)]
pub struct HttpCollectionScope {
    pub id: Id,
    pub created_at: u64,
    pub config: Option<HttpCollectionConfig>,
}

/// Resolved collection chain for a request folder.
#[derive(Clone, Debug, PartialEq)]
pub struct HttpCollectionResolution {
    pub id: Id,
    pub created_at: u64,
    pub config: Option<HttpCollectionConfig>,
    pub scopes: Vec<HttpCollectionScope>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpEnvironment {
    pub id: Id,
    pub secret_storage_id: Option<String>,
    pub name: String,
    pub variables: BTreeMap<String, String>,
    pub secret_keys: Vec<String>,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpHistoryRecord {
    pub id: Id,
    pub request_id: Option<Id>,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub duration_ms: u64,
    pub size_bytes: u64,
    pub requested_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpHistoryRequestSnapshot {
    pub method: String,
    pub url: String,
    pub headers: Vec<HttpKeyValue>,
    pub body: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpHistorySnapshot {
    pub request: HttpHistoryRequestSnapshot,
    pub response: HttpResponseSnapshot,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpResponseSnapshot {
    pub status: Option<u16>,
    pub headers: Vec<HttpKeyValue>,
    pub body: String,
    pub body_kind: String,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// SSE streams: total events received over the connection's lifetime
    /// (upstream `HttpSseResult.totalEvents`), present iff body_kind is `sse`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sse_total_events: Option<u64>,
    /// SSE streams: older events trimmed beyond the 5000-event retention cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sse_dropped_events: Option<u64>,
    /// SSE streams: the user stopped the stream before the server closed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sse_stopped: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HttpCounters {
    folder_id: Id,
    request_id: Id,
    environment_id: Id,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HttpRequestIndexItem {
    file_path: String,
    id: Id,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HttpStateFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    history: Option<serde_yaml::Value>,
    version: u64,
    counters: HttpCounters,
    folders: Vec<HttpFolder>,
    requests: Vec<HttpRequestIndexItem>,
    environments: Vec<HttpEnvironment>,
    active_environment_id: Option<Id>,
}

impl Default for HttpStateFile {
    fn default() -> Self {
        Self {
            history: None,
            version: STATE_VERSION,
            counters: HttpCounters::default(),
            folders: Vec::new(),
            requests: Vec::new(),
            environments: Vec::new(),
            active_environment_id: None,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct HttpRequestFrontmatter {
    id: Option<Id>,
    name: Option<String>,
    folder_id: Option<Id>,
    protocol: Option<String>,
    method: Option<String>,
    url: Option<String>,
    headers: Vec<HttpKeyValue>,
    query: Vec<HttpKeyValue>,
    body_type: Option<String>,
    body: Option<String>,
    form_data: Vec<HttpFormDataEntry>,
    auth: Option<HttpAuth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runtime: Option<serde_yaml::Value>,
    is_deleted: Option<u8>,
    is_favorites: Option<u8>,
    created_at: Option<u64>,
    updated_at: Option<u64>,
}

/// A massCode HTTP-space vault.
fn transport_error_snapshot(message: String) -> HttpResponseSnapshot {
    HttpResponseSnapshot {
        status: None,
        headers: Vec::new(),
        body: String::new(),
        body_kind: "text".into(),
        truncated: false,
        error: Some(message),
        ..Default::default()
    }
}

fn graphql_operation_name<'a>(
    operation: &'a graphql_parser::query::OperationDefinition<'a, &'a str>,
) -> Option<&'a str> {
    match operation {
        graphql_parser::query::OperationDefinition::Query(query) => query.name,
        graphql_parser::query::OperationDefinition::Mutation(mutation) => mutation.name,
        graphql_parser::query::OperationDefinition::Subscription(subscription) => subscription.name,
        graphql_parser::query::OperationDefinition::SelectionSet(_) => None,
    }
}

fn validate_graphql_operation(
    query: &str,
    operation_name: &str,
) -> std::result::Result<(), String> {
    let document =
        graphql_parser::parse_query::<&str>(query).map_err(|_| "GRAPHQL_DOCUMENT".to_string())?;
    let operations = document
        .definitions
        .iter()
        .filter_map(|definition| match definition {
            graphql_parser::query::Definition::Operation(operation) => Some(operation),
            graphql_parser::query::Definition::Fragment(_) => None,
        })
        .collect::<Vec<_>>();
    if operations.is_empty() {
        return Err("GRAPHQL_OPERATION".into());
    }
    let names = operations
        .iter()
        .map(|operation| graphql_operation_name(operation))
        .collect::<Vec<_>>();
    if names
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != names.len()
        || (operations.len() > 1 && names.iter().any(Option::is_none))
    {
        return Err("GRAPHQL_OPERATION".into());
    }
    let selected = if operation_name.is_empty() {
        (operations.len() == 1).then_some(operations[0])
    } else {
        operations
            .iter()
            .copied()
            .find(|operation| graphql_operation_name(operation) == Some(operation_name))
    };
    let Some(selected) = selected else {
        return Err("GRAPHQL_OPERATION".into());
    };
    if matches!(
        selected,
        graphql_parser::query::OperationDefinition::Subscription(_)
    ) {
        return Err("GRAPHQL_SUBSCRIPTION".into());
    }
    Ok(())
}

/// List named and anonymous GraphQL operation names after massCode validation.
pub fn graphql_operation_names(query: &str) -> std::result::Result<Vec<String>, String> {
    validate_graphql_operation(query, "")?;
    let document =
        graphql_parser::parse_query::<&str>(query).map_err(|_| "GRAPHQL_DOCUMENT".to_string())?;
    Ok(document
        .definitions
        .iter()
        .filter_map(|definition| match definition {
            graphql_parser::query::Definition::Operation(operation) => Some(
                graphql_operation_name(operation)
                    .unwrap_or_default()
                    .to_string(),
            ),
            graphql_parser::query::Definition::Fragment(_) => None,
        })
        .collect())
}

/// Classify a GraphQL response body using massCode's response contract.
#[must_use]
pub fn graphql_response_state(body: &str, truncated: bool) -> &'static str {
    if truncated {
        return "invalid";
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return "invalid";
    };
    let Some(object) = value.as_object() else {
        return "invalid";
    };
    if let Some(errors) = object.get("errors") {
        let valid_errors = errors.as_array().is_some_and(|errors| {
            !errors.is_empty()
                && errors.iter().all(|error| {
                    error
                        .as_object()
                        .and_then(|error| error.get("message"))
                        .and_then(serde_json::Value::as_str)
                        .is_some()
                })
        });
        return if valid_errors { "errors" } else { "invalid" };
    }
    match object.get("data") {
        Some(serde_json::Value::Null) => "success",
        Some(value) if value.is_object() => "success",
        _ => "invalid",
    }
}

fn build_http_body(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
) -> std::result::Result<(Vec<u8>, Option<String>), String> {
    match request.body_type.as_str() {
        "none" => Ok((Vec::new(), None)),
        "binary" => {
            let path = interpolate(request.body.as_deref().unwrap_or_default(), variables);
            fs::read(&path)
                .map(|body| (body, Some("application/octet-stream".into())))
                .map_err(|_| "HTTP_BODY_FILE_UNAVAILABLE".into())
        }
        "graphql" => {
            if normalize_method(&request.method) != "POST" {
                return Err("GRAPHQL_METHOD".into());
            }
            let source = request.body.as_deref().unwrap_or_default();
            let draft: serde_json::Value =
                serde_json::from_str(source).map_err(|_| "GRAPHQL_DRAFT".to_string())?;
            let draft_query = draft
                .get("query")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "GRAPHQL_DRAFT".to_string())?;
            let draft_variables = draft
                .get("variables")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "GRAPHQL_DRAFT".to_string())?;
            let operation_name = draft
                .get("operationName")
                .and_then(|value| value.as_str())
                .ok_or_else(|| "GRAPHQL_DRAFT".to_string())?
                .trim()
                .to_string();
            let query = interpolate(draft_query, variables);
            validate_graphql_operation(&query, &operation_name)?;
            let variables_source = interpolate(draft_variables, variables);
            let parsed_variables: serde_json::Value =
                serde_json::from_str(if variables_source.trim().is_empty() {
                    "{}"
                } else {
                    &variables_source
                })
                .map_err(|_| "GRAPHQL_VARIABLES".to_string())?;
            if !parsed_variables.is_object() || parsed_variables.is_array() {
                return Err("GRAPHQL_VARIABLES".into());
            }
            let mut body = serde_json::json!({
                "query": query,
                "variables": parsed_variables,
            });
            if !operation_name.is_empty() {
                body["operationName"] = serde_json::Value::String(operation_name);
            }
            Ok((
                serde_json::to_vec(&body).unwrap_or_default(),
                Some("application/json".into()),
            ))
        }
        "form-urlencoded" => {
            let body = if let Some(raw) = &request.body {
                interpolate_form(raw, variables)
            } else {
                request
                    .form_data
                    .iter()
                    .filter(|entry| entry.enabled.unwrap_or(true) && !entry.key.is_empty())
                    .map(|entry| {
                        format!(
                            "{}={}",
                            percent_encode(&interpolate(&entry.key, variables)),
                            percent_encode(&interpolate(&entry.value, variables))
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("&")
            };
            Ok((
                body.into_bytes(),
                Some("application/x-www-form-urlencoded".into()),
            ))
        }
        "multipart" => {
            let boundary = "masscode-boundary";
            let mut body = Vec::new();
            for entry in &request.form_data {
                if !entry.enabled.unwrap_or(true) || entry.key.is_empty() {
                    continue;
                }
                let key = interpolate(&entry.key, variables);
                body.extend(
                    format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"")
                        .as_bytes(),
                );
                if entry.kind.as_deref() == Some("file") {
                    let path = entry.value.clone();
                    let bytes =
                        fs::read(&path).map_err(|_| "HTTP_BODY_FILE_UNAVAILABLE".to_string())?;
                    let filename = Path::new(&path)
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "file".into());
                    body.extend(
                        format!("; filename=\"{filename}\"\r\nContent-Type: application/octet-stream\r\n\r\n")
                            .as_bytes(),
                    );
                    body.extend(bytes);
                    body.extend(b"\r\n");
                } else {
                    body.extend(b"\r\n\r\n");
                    body.extend(interpolate(&entry.value, variables).as_bytes());
                    body.extend(b"\r\n");
                }
            }
            body.extend(format!("--{boundary}--\r\n").as_bytes());
            Ok((
                body,
                Some(format!("multipart/form-data; boundary={boundary}")),
            ))
        }
        "json" => Ok((
            interpolate(request.body.as_deref().unwrap_or_default(), variables).into_bytes(),
            Some("application/json".into()),
        )),
        _ => Ok((
            interpolate(request.body.as_deref().unwrap_or_default(), variables).into_bytes(),
            Some("text/plain".into()),
        )),
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        output.push(TABLE[(first >> 2) as usize] as char);
        output.push(TABLE[(((first & 0b11) << 4) | (second >> 4)) as usize] as char);
        if chunk.len() > 1 {
            output.push(TABLE[(((second & 0b1111) << 2) | (third >> 6)) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(TABLE[(third & 0b111111) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HttpTransportOptions {
    protocol_version: Option<String>,
    timeout_ms: Option<u64>,
    max_response_bytes: Option<u64>,
    follow_redirects: Option<bool>,
    max_redirects: Option<u32>,
    follow_original_http_method: Option<bool>,
    follow_authorization_header: Option<bool>,
    remove_referer_header_on_redirect: Option<bool>,
    skip_certificate_verification: Option<bool>,
    encode_url: Option<bool>,
}

fn transport_options(runtime: Option<&serde_yaml::Value>) -> HttpTransportOptions {
    runtime
        .and_then(|runtime| runtime.get("transport"))
        .and_then(|transport| serde_json::from_value(yaml_to_json(transport)).ok())
        .unwrap_or(HttpTransportOptions {
            protocol_version: None,
            timeout_ms: None,
            max_response_bytes: None,
            follow_redirects: None,
            max_redirects: None,
            follow_original_http_method: None,
            follow_authorization_header: None,
            remove_referer_header_on_redirect: None,
            skip_certificate_verification: None,
            encode_url: None,
        })
}

fn response_body_kind(content_type: Option<&str>) -> &'static str {
    let content_type = content_type.unwrap_or_default().to_lowercase();
    if content_type.is_empty() {
        "text"
    } else if content_type.contains("json") {
        "json"
    } else if content_type.starts_with("text/")
        || content_type.contains("xml")
        || content_type.contains("javascript")
        || content_type.contains("html")
        || content_type.contains("x-www-form-urlencoded")
    {
        "text"
    } else {
        "binary"
    }
}

/// Interpolate massCode `{{variable}}` placeholders using the caller-provided scope.
#[must_use]
pub fn interpolate_http_variables(template: &str, variables: &BTreeMap<String, String>) -> String {
    interpolate(template, variables)
}

/// Execute an already materialized request outside the vault. This function is
/// pure with respect to vault files, so callers can run it on a worker thread
/// and persist history back on the UI thread.
#[must_use]
/// Shared state an SSE streaming execution reports through: events append as they
/// arrive (capped per upstream's retention), `done` flips when the stream ends or is
/// stopped, and `cancel` (the stop-stream control) ends the connection early while
/// preserving everything received so far.
pub struct SseStreamState {
    pub events: std::sync::Mutex<Vec<crate::sse::SseEvent>>,
    pub total_events: std::sync::atomic::AtomicU64,
    pub dropped_events: std::sync::atomic::AtomicU64,
    pub done: std::sync::atomic::AtomicBool,
    pub stopped: std::sync::atomic::AtomicBool,
    pub status: std::sync::atomic::AtomicU64,
    pub cancel: std::sync::atomic::AtomicBool,
}

impl Default for SseStreamState {
    fn default() -> Self {
        Self {
            events: std::sync::Mutex::new(Vec::new()),
            total_events: std::sync::atomic::AtomicU64::new(0),
            dropped_events: std::sync::atomic::AtomicU64::new(0),
            done: std::sync::atomic::AtomicBool::new(false),
            stopped: std::sync::atomic::AtomicBool::new(false),
            status: std::sync::atomic::AtomicU64::new(0),
            cancel: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

fn execute_http_request_inner(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    cookie_scope: Option<&str>,
    sse: Option<&SseStreamState>,
) -> (HttpResponseSnapshot, String, u64) {
    let initial_url = interpolate(&request.url, variables);
    let started = Instant::now();
    if initial_url.trim().is_empty() {
        return (
            HttpResponseSnapshot {
                status: None,
                headers: Vec::new(),
                body: String::new(),
                body_kind: "text".into(),
                truncated: false,
                error: Some("request URL is empty".into()),
                ..Default::default()
            },
            initial_url,
            0,
        );
    }
    let initial_method = normalize_method(&request.method);
    let (initial_body, content_type) = match build_http_body(request, variables) {
        Ok(body) => body,
        Err(message) => return (transport_error_snapshot(message), initial_url, 0),
    };
    let transport = transport_options(request.runtime.as_ref());
    let timeout_ms = transport.timeout_ms.unwrap_or(30_000);
    let max_response_bytes = transport.max_response_bytes.unwrap_or(10 * 1024 * 1024);
    let max_redirects = if transport.follow_redirects.unwrap_or(true) {
        transport.max_redirects.unwrap_or(5)
    } else {
        0
    };
    let insecure_tls = (transport.skip_certificate_verification == Some(true)).then(|| {
        ureq::tls::TlsConfig::builder()
            .disable_verification(true)
            .build()
    });
    let encode_url = transport.encode_url.unwrap_or(true);

    let mut initial_headers = Vec::<(String, String)>::new();
    for header in &request.headers {
        if header.enabled.unwrap_or(true) && !header.key.trim().is_empty() {
            initial_headers.push((header.key.clone(), interpolate(&header.value, variables)));
        }
    }
    match request.auth.kind.as_str() {
        "bearer" | "oauth2" => {
            // oauth2 reaches the wire exactly like upstream's applyAuth: the
            // token resolved before execution, prefix from the oauth2 config
            if let Some(token) = &request.auth.token {
                let prefix = if request.auth.kind == "oauth2" {
                    request
                        .auth
                        .oauth2
                        .as_ref()
                        .map(|config| {
                            let interpolated =
                                crate::oauth2::interpolate_oauth2_config(config, variables);
                            crate::oauth2::oauth2_header_prefix(&interpolated)
                        })
                        .unwrap_or_else(|| crate::oauth2::DEFAULT_OAUTH2_HEADER_PREFIX.to_string())
                } else {
                    "Bearer".to_string()
                };
                initial_headers.push((
                    "authorization".into(),
                    format!("{} {}", prefix, interpolate(token, variables)),
                ));
            }
        }
        "basic" => {
            let username = interpolate(
                request.auth.username.as_deref().unwrap_or_default(),
                variables,
            );
            let password = interpolate(
                request.auth.password.as_deref().unwrap_or_default(),
                variables,
            );
            initial_headers.push((
                "authorization".into(),
                format!(
                    "Basic {}",
                    base64_encode(format!("{username}:{password}").as_bytes())
                ),
            ));
        }
        "apikey" if request.auth.location.as_deref() != Some("query") => {
            let key = interpolate(request.auth.key.as_deref().unwrap_or_default(), variables);
            let value = interpolate(request.auth.value.as_deref().unwrap_or_default(), variables);
            if !key.is_empty() {
                initial_headers.push((key, value));
            }
        }
        _ => {}
    }
    if let Some(content_type) = &content_type
        && !initial_headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("content-type"))
    {
        initial_headers.push(("content-type".into(), content_type.clone()));
    }
    if request.body_type == "graphql"
        && !initial_headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("accept"))
    {
        initial_headers.push((
            "accept".into(),
            "application/graphql-response+json, application/json;q=0.9".into(),
        ));
    }

    let agent = cookie_scope.map_or_else(
        || {
            { crate::install_crypto_provider(); }
            ureq::Agent::config_builder()
                .max_redirects(0)
                .build()
                .into()
        },
        cookie_agent_for_scope,
    );

    let mut initial_query = request.query.clone();
    if request.auth.kind == "apikey" && request.auth.location.as_deref() == Some("query") {
        initial_query.push(HttpKeyValue {
            key: request.auth.key.clone().unwrap_or_default(),
            value: request.auth.value.clone().unwrap_or_default(),
            description: None,
            enabled: Some(true),
        });
    }
    let use_h2 = transport.protocol_version.as_deref() == Some("http2");
    let mut target = append_query_entries(&initial_url, &initial_query, variables, encode_url);
    let mut method = initial_method;
    let mut body = initial_body;
    let mut send_body = request.body_type != "none";
    let mut headers = initial_headers;
    // upstream v6.5.0: aws sigv4 signs the fully-built request once, before the
    // redirect loop, with the auth config itself variable-interpolated
    if request.auth.kind == "awssigv4"
        && let Some(config) = &request.auth.aws_sig_v4
    {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let interpolated = crate::aws_sigv4::AwsSigV4Config {
            access_key_id: interpolate(&config.access_key_id, variables),
            secret_access_key: interpolate(&config.secret_access_key, variables),
            region: interpolate(&config.region, variables),
            service: interpolate(&config.service, variables),
            session_token: config.session_token.as_ref().map(|t| interpolate(t, variables)),
        };
        if let Ok(signed) = crate::aws_sigv4::sign_aws_sigv4(
            &method,
            &target,
            &headers,
            &body,
            &interpolated,
            now_ms,
            true,
        ) {
            headers = signed;
        }
    }
    let mut redirects = 0_u32;
    let final_response_url;

    loop {
        let automatic_cookie = cookie_scope
            .map(|scope| http_cookie_header_for_url(scope, &target))
            .unwrap_or_default();
        let manual_cookies = headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case("cookie"))
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>();
        let mut hop_headers = headers
            .iter()
            .filter(|(key, _)| !key.eq_ignore_ascii_case("cookie"))
            .cloned()
            .collect::<Vec<_>>();
        let cookie_header = std::iter::once(automatic_cookie)
            .chain(manual_cookies)
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        if !cookie_header.is_empty() {
            hop_headers.push(("Cookie".into(), cookie_header));
        }

        macro_rules! prepare {
            ($builder:expr) => {{
                // upstream #1032: interactive SSE streams stay open past the request
                // timeout once headers arrive, so the end-to-end budget only governs
                // non-interactive execution; interactive streams bound just the
                // time-to-headers phase instead
                let config = $builder.config().max_redirects(0);
                let mut config = if sse.is_some() {
                    config.timeout_recv_response(Some(Duration::from_millis(timeout_ms)))
                } else {
                    config.timeout_global(Some(Duration::from_millis(timeout_ms)))
                };
                if let Some(tls_config) = &insecure_tls {
                    config = config.tls_config(tls_config.clone());
                }
                let mut builder = config.build();
                for (key, value) in &hop_headers {
                    builder = builder.header(key.clone(), value.clone());
                }
                builder
            }};
        }
        let has_body =
            !matches!(method.as_str(), "HEAD" | "OPTIONS") && (!body.is_empty() || send_body);
        enum Hop {
            Ureq(ureq::http::Response<ureq::Body>),
            H2(H2HopResult),
        }
        let hop = if use_h2 {
            match execute_h2_hop(&target, &method, &hop_headers, body.as_slice(), send_body, insecure_tls.is_some(), timeout_ms) {
                Ok(result) => Hop::H2(result),
                Err(error) => {
                    return (
                        HttpResponseSnapshot {
                            status: None,
                            headers: Vec::new(),
                            body: String::new(),
                            body_kind: "text".into(),
                            truncated: false,
                            error: Some(error),
                            ..Default::default()
                        },
                        target,
                        started.elapsed().as_millis() as u64,
                    );
                }
            }
        } else {
            let result = match method.as_str() {
                "POST" => prepare!(agent.post(&target)).send(body.as_slice()),
                "PUT" => prepare!(agent.put(&target)).send(body.as_slice()),
                "PATCH" => prepare!(agent.patch(&target)).send(body.as_slice()),
                "DELETE" if has_body => prepare!(agent.delete(&target))
                    .force_send_body()
                    .send(body.as_slice()),
                "DELETE" => prepare!(agent.delete(&target)).call(),
                "HEAD" => prepare!(agent.head(&target)).call(),
                "OPTIONS" => prepare!(agent.options(&target)).call(),
                _ if has_body => prepare!(agent.get(&target))
                    .force_send_body()
                    .send(body.as_slice()),
                _ => prepare!(agent.get(&target)).call(),
            };
            match result {
                Ok(response) => Hop::Ureq(response),
                Err(error) => {
                    return (
                        HttpResponseSnapshot {
                            status: None,
                            headers: Vec::new(),
                            body: String::new(),
                            body_kind: "text".into(),
                            truncated: false,
                            error: Some(error.to_string()),
                            ..Default::default()
                        },
                        target,
                        started.elapsed().as_millis() as u64,
                    );
                }
            }
        };
        let (status, response_headers) = match &hop {
            Hop::Ureq(response) => {
                let status = response.status().as_u16();
                let headers = response
                    .headers()
                    .iter()
                    .map(|(name, value)| HttpKeyValue {
                        key: name.to_string(),
                        value: value.to_str().unwrap_or_default().to_string(),
                        ..HttpKeyValue::default()
                    })
                    .collect::<Vec<_>>();
                (status, headers)
            }
            Hop::H2(result) => {
                let headers = result
                    .headers
                    .iter()
                    .map(|(key, value)| HttpKeyValue {
                        key: key.clone(),
                        value: value.clone(),
                        ..HttpKeyValue::default()
                    })
                    .collect::<Vec<_>>();
                (result.status, headers)
            }
        };
        if let Some(scope) = cookie_scope {
            persist_cookie_records(scope, &target, &response_headers);
        }

        let location = response_headers
            .iter()
            .find(|header| header.key.eq_ignore_ascii_case("location"))
            .map(|header| header.value.clone());
        let is_redirect = matches!(status, 300 | 301 | 302 | 303 | 307 | 308);
        if !is_redirect || location.is_none() || max_redirects == 0 {
            final_response_url = target;
            let content_type = response_headers
                .iter()
                .find(|header| header.key.eq_ignore_ascii_case("content-type"))
                .map(|header| header.value.clone());
            let body_kind = response_body_kind(content_type.as_deref());
            // upstream #1032: text/event-stream responses stream incrementally — chunks
            // parse into events as they arrive, the connection stays open past the
            // request timeout once streaming begins, and the stop-stream cancel flag
            // ends it early preserving everything received. Non-SSE bodies enforce the
            // total timeout manually in the same chunked loop.
            let is_sse = crate::sse::is_sse_content_type(content_type.as_deref());
            let sse_active = is_sse && sse.is_some();
            if sse_active && let Some(state) = sse {
                state
                    .status
                    .store(u64::from(status), std::sync::atomic::Ordering::Relaxed);
            }
            let mut sse_parser = sse_active.then(crate::sse::SseStreamParser::default);
            let mut read_error: Option<String> = None;
            let stream_stopped = std::sync::atomic::AtomicBool::new(false);
            let bytes = match hop {
                Hop::Ureq(mut response) => {
                    let mut bytes: Vec<u8> = Vec::new();
                    let mut reader = response.body_mut().with_config().reader();
                    let mut chunk = [0u8; 8192];
                    let cap = max_response_bytes.saturating_add(1) as usize;
                    loop {
                        if sse_active
                            && sse.is_some_and(|state| {
                                state.cancel.load(std::sync::atomic::Ordering::Relaxed)
                            })
                        {
                            stream_stopped.store(true, std::sync::atomic::Ordering::Relaxed);
                            break;
                        }
                        // non-SSE bodies enforce the total timeout; interactive SSE
                        // streams are exempt once headers arrive (upstream's exact rule)
                        if !sse_active && started.elapsed().as_millis() as u64 > timeout_ms {
                            read_error = Some("timeout".into());
                            break;
                        }
                        let remaining = cap.saturating_sub(bytes.len());
                        if remaining == 0 {
                            // over the byte cap: drain no further, truncation reports below
                            break;
                        }
                        let limit = remaining.min(chunk.len());
                        match std::io::Read::read(&mut reader, &mut chunk[..limit]) {
                            Ok(0) => break,
                            Ok(n) => {
                                let incoming = &chunk[..n];
                                bytes.extend_from_slice(incoming);
                                if let (Some(state), Some(parser)) = (sse, sse_parser.as_mut())
                                {
                                    let events = parser.push_bytes(incoming);
                                    if !events.is_empty() {
                                        let count = events.len() as u64;
                                        state
                                            .total_events
                                            .fetch_add(count, std::sync::atomic::Ordering::Relaxed);
                                        let mut guard = state
                                            .events
                                            .lock()
                                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                                        let (kept, dropped) = crate::sse::append_bounded_sse_events(
                                            &guard,
                                            &events,
                                            crate::sse::HTTP_SSE_MAX_EVENTS,
                                        );
                                        if dropped > 0 {
                                            state.dropped_events.fetch_add(
                                                dropped as u64,
                                                std::sync::atomic::Ordering::Relaxed,
                                            );
                                        }
                                        *guard = kept;
                                    }
                                }
                            }
                            Err(error) => {
                                // a stopped stream surfaces as a connection error on some
                                // platforms; it is not an execution failure
                                if stream_stopped.load(std::sync::atomic::Ordering::Relaxed) {
                                    break;
                                }
                                read_error = Some(error.to_string());
                                break;
                            }
                        }
                    }
                    bytes
                }
                Hop::H2(result) => {
                    let mut bytes = result.body;
                    bytes.truncate(max_response_bytes.saturating_add(1) as usize);
                    if let (Some(state), Some(parser)) = (sse, sse_parser.as_mut()) {
                        // h2 bodies arrive buffered: parse after the fact so the events
                        // view/history still populate, without incremental streaming
                        let events = parser.push_bytes(&bytes);
                        if !events.is_empty() {
                            state
                                .total_events
                                .store(events.len() as u64, std::sync::atomic::Ordering::Relaxed);
                            let mut guard = state
                                .events
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            *guard = events;
                        }
                    }
                    bytes
                }
            };
            if let (Some(state), Some(parser)) = (sse, sse_parser.as_mut()) {
                let tail_events = parser.finish();
                if !tail_events.is_empty() {
                    state.total_events.fetch_add(
                        tail_events.len() as u64,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    let mut guard = state
                        .events
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    guard.extend(tail_events);
                }
                if stream_stopped.load(std::sync::atomic::Ordering::Relaxed) {
                    state
                        .stopped
                        .store(true, std::sync::atomic::Ordering::Relaxed);
                }
                state
                    .done
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
            let mut bytes = bytes;
            let truncated = bytes.len() as u64 > max_response_bytes;
            bytes.truncate(max_response_bytes as usize);
            let response_body = if body_kind == "binary" {
                String::new()
            } else {
                String::from_utf8_lossy(&bytes).into_owned()
            };
            let (sse_total, sse_dropped, sse_stop) = if is_sse && sse.is_some() {
                let state = sse.expect("sse state present when sse active");
                (
                    Some(state.total_events.load(std::sync::atomic::Ordering::Relaxed)),
                    Some(state.dropped_events.load(std::sync::atomic::Ordering::Relaxed)),
                    Some(stream_stopped.load(std::sync::atomic::Ordering::Relaxed)),
                )
            } else {
                (None, None, None)
            };
            return (
                HttpResponseSnapshot {
                    status: Some(status),
                    headers: response_headers,
                    body_kind: if is_sse { "sse".into() } else { body_kind.into() },
                    body: response_body,
                    truncated,
                    error: read_error,
                    sse_total_events: sse_total,
                    sse_dropped_events: sse_dropped,
                    sse_stopped: sse_stop,
                    ..Default::default()
                },
                final_response_url,
                started.elapsed().as_millis() as u64,
            );
        }
        if redirects >= max_redirects {
            return (
                transport_error_snapshot("HTTP_REDIRECT_LIMIT".to_string()),
                target,
                started.elapsed().as_millis() as u64,
            );
        }
        let Some(location) = location else {
            unreachable!()
        };
        let Ok(base) = target.parse::<url::Url>() else {
            return (
                transport_error_snapshot("HTTP_REDIRECT_URL".to_string()),
                target,
                started.elapsed().as_millis() as u64,
            );
        };
        let Ok(next) = base.join(&location) else {
            return (
                transport_error_snapshot("HTTP_REDIRECT_URL".to_string()),
                target,
                started.elapsed().as_millis() as u64,
            );
        };
        if !matches!(next.scheme(), "http" | "https") {
            return (
                transport_error_snapshot("HTTP_REDIRECT_PROTOCOL".to_string()),
                target,
                started.elapsed().as_millis() as u64,
            );
        }

        redirects = redirects.saturating_add(1);
        let rewrite = transport.follow_original_http_method != Some(true)
            && ((status == 303 && method != "HEAD")
                || (transport.follow_original_http_method == Some(false)
                    && matches!(status, 301 | 302)
                    && method == "POST"));
        let same_origin = base.origin() == next.origin();
        headers.retain(|(key, _)| {
            let lower = key.to_ascii_lowercase();
            if lower == "host" || (rewrite && lower.starts_with("content-")) {
                return false;
            }
            if transport.remove_referer_header_on_redirect == Some(true) && lower == "referer" {
                return false;
            }
            if !same_origin {
                if lower == "cookie" || lower == "proxy-authorization" {
                    return false;
                }
                if lower == "authorization" && transport.follow_authorization_header != Some(true) {
                    return false;
                }
            }
            true
        });
        if rewrite {
            method = "GET".into();
            body.clear();
            send_body = false;
        }
        target = next.to_string();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpCookieFields {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub expires: String,
    pub max_age: String,
    pub secure: bool,
    pub http_only: bool,
    pub host_only: bool,
    pub extra: Vec<String>,
}

/// Parse a raw `Set-Cookie` value into massCode's editable field model.
///
/// # Errors
/// Returns invalid input when the first pair is not `name=value`.
pub fn parse_http_cookie_fields(raw: &str, domain: &str) -> Result<HttpCookieFields> {
    let mut parts = raw.split(';');
    let pair = parts.next().unwrap_or_default();
    let Some(separator) = pair.find('=') else {
        return Err(CoreError::InvalidInput("invalid cookie"));
    };
    if separator == 0 {
        return Err(CoreError::InvalidInput("invalid cookie"));
    }
    let mut fields = HttpCookieFields {
        name: pair[..separator].trim().to_string(),
        value: pair[separator + 1..].trim().to_string(),
        domain: domain.to_string(),
        path: "/".into(),
        host_only: true,
        ..HttpCookieFields::default()
    };
    for attribute in parts {
        let (key, value) = attribute
            .split_once('=')
            .map_or((attribute.trim(), ""), |(key, value)| {
                (key.trim(), value.trim())
            });
        match key.to_ascii_lowercase().as_str() {
            "domain" => {
                fields.domain = value.trim_start_matches('.').to_string();
                fields.host_only = false;
            }
            "path" => fields.path = value.to_string(),
            "expires" => fields.expires = value.to_string(),
            "max-age" => fields.max_age = value.to_string(),
            "secure" => fields.secure = true,
            "httponly" => fields.http_only = true,
            _ if !attribute.trim().is_empty() => fields.extra.push(attribute.trim().to_string()),
            _ => {}
        }
    }
    Ok(fields)
}

/// Serialize massCode's editable cookie field model into a `Set-Cookie` value.
///
/// # Errors
/// Returns invalid input when a field cannot produce a safe cookie string.
pub fn serialize_http_cookie_fields(fields: &HttpCookieFields) -> Result<String> {
    let valid_name = !fields.name.trim().is_empty()
        && !fields
            .name
            .chars()
            .any(|character| character == '=' || character == ';' || character.is_whitespace());
    let valid_value = !fields
        .value
        .chars()
        .any(|character| character == ';' || character == '\r' || character == '\n');
    let valid_domain = !fields.domain.trim().is_empty()
        && !fields
            .domain
            .chars()
            .any(|character| character == ';' || character == '\r' || character == '\n');
    let valid_path = fields.path.starts_with('/')
        && !fields
            .path
            .chars()
            .any(|character| character == ';' || character == '\r' || character == '\n');
    let valid_expiry = !fields
        .expires
        .chars()
        .any(|character| character == ';' || character == '\r' || character == '\n')
        && (fields.max_age.is_empty() || fields.max_age.parse::<i64>().is_ok());
    if !(valid_name && valid_value && valid_domain && valid_path && valid_expiry) {
        return Err(CoreError::InvalidInput("invalid cookie"));
    }
    let mut parts = vec![
        format!("{}={}", fields.name.trim(), fields.value.trim()),
        format!("Path={}", fields.path.trim()),
    ];
    if !fields.host_only {
        parts.push(format!("Domain={}", fields.domain.trim()));
    }
    if !fields.expires.trim().is_empty() {
        parts.push(format!("Expires={}", fields.expires.trim()));
    }
    if !fields.max_age.trim().is_empty() {
        parts.push(format!("Max-Age={}", fields.max_age.trim()));
    }
    if fields.secure {
        parts.push("Secure".into());
    }
    if fields.http_only {
        parts.push("HttpOnly".into());
    }
    parts.extend(fields.extra.iter().cloned());
    Ok(parts.join("; "))
}

/// One persisted cookie receipt used to rebuild a vault cookie jar.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HttpCookieRecord {
    /// URL whose response carried the cookie.
    pub url: String,
    /// Raw `Set-Cookie` value.
    pub cookie: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct HttpCookieStoreFile {
    #[serde(default)]
    cookies: Vec<HttpCookieRecord>,
    #[serde(default)]
    disabled_requests: Vec<String>,
}

struct HttpCookieAgent {
    agent: ureq::Agent,
    records: Vec<HttpCookieRecord>,
    disabled_requests: Vec<String>,
}

static HTTP_COOKIE_AGENTS: OnceLock<Mutex<HashMap<String, HttpCookieAgent>>> = OnceLock::new();

fn http_cookie_agents() -> &'static Mutex<HashMap<String, HttpCookieAgent>> {
    HTTP_COOKIE_AGENTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cookie_agent_for_scope(scope: &str) -> ureq::Agent {
    crate::install_crypto_provider();
    let agents = http_cookie_agents();
    if let Some(agent) = agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(scope)
        .map(|entry| entry.agent.clone())
    {
        return agent;
    }
    let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
    let path = cookie_store_path(scope);
    let file = fs::read_to_string(&path)
        .ok()
        .and_then(|source| serde_json::from_str::<HttpCookieStoreFile>(&source).ok())
        .unwrap_or_default();
    let records = file.cookies;
    let disabled_requests = file.disabled_requests;
    agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            scope.to_string(),
            HttpCookieAgent {
                agent: agent.clone(),
                records,
                disabled_requests,
            },
        );
    agent
}

fn persist_cookie_records(scope: &str, url: &str, headers: &[HttpKeyValue]) {
    let received = headers
        .iter()
        .filter(|header| header.key.eq_ignore_ascii_case("set-cookie"))
        .map(|header| HttpCookieRecord {
            url: url.to_string(),
            cookie: header.value.clone(),
        })
        .collect::<Vec<_>>();
    let agents = http_cookie_agents();
    let mut agents = agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(entry) = agents.get_mut(scope) else {
        return;
    };
    for record in received {
        if !entry
            .records
            .iter()
            .any(|existing| existing.url == record.url && existing.cookie == record.cookie)
        {
            entry.records.push(record);
        }
    }
    let records = entry.records.clone();
    let disabled_requests = entry.disabled_requests.clone();
    drop(agents);
    write_cookie_records(scope, &records, &disabled_requests);
}

fn write_cookie_records(scope: &str, records: &[HttpCookieRecord], disabled_requests: &[String]) {
    let path = cookie_store_path(scope);
    let Some(parent) = path.parent() else {
        return;
    };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let temporary = path.with_extension("json.tmp");
    if let Ok(json) = serde_json::to_string_pretty(&HttpCookieStoreFile {
        cookies: records.to_vec(),
        disabled_requests: disabled_requests.to_vec(),
    }) && fs::write(&temporary, json).is_ok()
    {
        let _ = fs::rename(&temporary, &path);
    }
}

fn cookie_store_from_records(records: &[HttpCookieRecord]) -> cookie_store::CookieStore {
    let mut store = cookie_store::CookieStore::default();
    for record in records {
        if let Ok(url) = record.url.parse::<url::Url>()
            && let Ok(cookie) = cookie_store::Cookie::parse(record.cookie.clone(), &url)
        {
            let _ = store.insert(cookie, &url);
        }
    }
    store
}

/// Compose the automatic `Cookie` header value for a URL from a vault cookie jar.
#[must_use]
pub fn http_cookie_header_for_url(scope: &str, url: &str) -> String {
    let _ = cookie_agent_for_scope(scope);
    let records = http_cookie_agents()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(scope)
        .map(|entry| entry.records.clone())
        .unwrap_or_default();
    let Ok(url) = url.parse::<url::Url>() else {
        return String::new();
    };
    let store = cookie_store_from_records(&records);
    store
        .get_request_values(&url)
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// List persisted cookie receipts for one vault scope.
#[must_use]
pub fn list_http_cookie_records(scope: &str) -> Vec<HttpCookieRecord> {
    let _ = cookie_agent_for_scope(scope);
    http_cookie_agents()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(scope)
        .map(|entry| entry.records.clone())
        .unwrap_or_default()
}

fn normalized_cookie_domain(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return None;
    }
    let candidate = if input.contains("://") {
        input.to_string()
    } else {
        format!("http://{input}")
    };
    let url = candidate.parse::<url::Url>().ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?.trim_start_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

fn cookie_record_identity(record: &HttpCookieRecord) -> Option<(String, String, String)> {
    let url = record.url.parse::<url::Url>().ok()?;
    let cookie = cookie_store::Cookie::parse(record.cookie.clone(), &url).ok()?;
    let domain = cookie.domain.as_cow()?.into_owned();
    Some((domain, cookie.path.to_string(), cookie.name().to_string()))
}

/// Validate and save a raw cookie in one vault scope, replacing an existing record when given.
///
/// `domain` follows massCode's cookie editor semantics: either a bare host or an HTTP(S) URL.
/// The raw value is a `Set-Cookie` string. Saving deduplicates cookies by domain/path/name so
/// editing a cookie cannot leave the old value shadowing the new one.
#[must_use]
pub fn save_http_cookie_record(
    scope: &str,
    domain: &str,
    raw: &str,
    original_index: Option<usize>,
) -> bool {
    let _ = cookie_agent_for_scope(scope);
    let Some(domain) = normalized_cookie_domain(domain) else {
        return false;
    };
    let url = format!("https://{domain}/");
    let Ok(parsed_url) = url.parse::<url::Url>() else {
        return false;
    };
    if cookie_store::Cookie::parse(raw.to_string(), &parsed_url).is_err() {
        return false;
    }
    let record = HttpCookieRecord {
        url,
        cookie: raw.trim().to_string(),
    };
    let Some(identity) = cookie_record_identity(&record) else {
        return false;
    };
    let agents = http_cookie_agents();
    let mut agents = agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(entry) = agents.get_mut(scope) else {
        return false;
    };
    if let Some(index) = original_index {
        if index >= entry.records.len() {
            return false;
        }
        entry.records.remove(index);
    }
    entry.records.retain(|existing| {
        cookie_record_identity(existing)
            .is_none_or(|existing_identity| existing_identity != identity)
    });
    entry.records.push(record);
    let records = entry.records.clone();
    let disabled_requests = entry.disabled_requests.clone();
    drop(agents);
    write_cookie_records(scope, &records, &disabled_requests);
    true
}

/// Delete one persisted cookie receipt and rebuild the live jar from the rest.
pub fn delete_http_cookie_record(scope: &str, index: usize) -> bool {
    let _ = cookie_agent_for_scope(scope);
    let agents = http_cookie_agents();
    let mut agents = agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(entry) = agents.get_mut(scope) else {
        return false;
    };
    if index >= entry.records.len() {
        return false;
    }
    entry.records.remove(index);
    let records = entry.records.clone();
    let disabled_requests = entry.disabled_requests.clone();
    drop(agents);
    write_cookie_records(scope, &records, &disabled_requests);
    true
}

/// Clear all cookies for one vault scope.
pub fn clear_http_cookies(scope: &str) -> bool {
    let _ = cookie_agent_for_scope(scope);
    let agents = http_cookie_agents();
    let mut agents = agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(entry) = agents.get_mut(scope) else {
        return false;
    };
    entry.records.clear();
    let disabled_requests = entry.disabled_requests.clone();
    drop(agents);
    write_cookie_records(scope, &[], &disabled_requests);
    true
}

/// Whether automatic cookies are enabled for one request in this vault scope.
#[must_use]
pub fn http_cookies_enabled(scope: &str, request_id: &str) -> bool {
    let _ = cookie_agent_for_scope(scope);
    !http_cookie_agents()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(scope)
        .is_some_and(|entry| entry.disabled_requests.iter().any(|id| id == request_id))
}

/// Enable or disable the automatic cookie jar for one request in this vault scope.
pub fn set_http_cookies_enabled(scope: &str, request_id: &str, enabled: bool) -> bool {
    let _ = cookie_agent_for_scope(scope);
    let agents = http_cookie_agents();
    let mut agents = agents
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(entry) = agents.get_mut(scope) else {
        return false;
    };
    entry.disabled_requests.retain(|id| id != request_id);
    if !enabled {
        entry.disabled_requests.push(request_id.to_string());
    }
    let records = entry.records.clone();
    let disabled_requests = entry.disabled_requests.clone();
    drop(agents);
    write_cookie_records(scope, &records, &disabled_requests);
    true
}

fn cookie_store_path(scope: &str) -> PathBuf {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in scope.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let file = format!("{hash:016x}.json");
    if let Some(root) = std::env::var_os("SCRIPTA_COOKIE_ROOT") {
        return PathBuf::from(root).join(file);
    }
    scripta_config_root().join("http-cookies").join(file)
}

fn scripta_config_root() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(root) = std::env::var_os("APPDATA") {
            return PathBuf::from(root).join("scripta");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("scripta");
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(root) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(root).join("scripta");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("scripta");
        }
    }
    PathBuf::from(".scripta")
}

/// Execute an HTTP request without a persistent cookie jar.
#[must_use]
pub fn execute_http_request(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
) -> (HttpResponseSnapshot, String, u64) {
    execute_http_request_inner(request, variables, None, None)
}

/// Execute an HTTP request using the persistent cookie jar for one vault scope.
#[must_use]
pub fn execute_http_request_with_cookies(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    cookie_scope: &str,
) -> (HttpResponseSnapshot, String, u64) {
    execute_http_request_inner(request, variables, Some(cookie_scope), None)
}

/// Execute an HTTP request using a vault cookie jar only when enabled for it.
#[must_use]
pub fn execute_http_request_with_cookie_control(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    cookie_scope: &str,
    cookies_enabled: bool,
) -> (HttpResponseSnapshot, String, u64) {
    execute_http_request_inner(request, variables, cookies_enabled.then_some(cookie_scope), None)
}

/// Execute an HTTP request with interactive SSE streaming: `text/event-stream`
/// responses stream events into the shared state as they arrive instead of buffering
/// to completion, honor the stop-stream cancel flag, and stay open past the request
/// timeout once streaming — upstream #1032's interactive semantics. Non-interactive
/// callers (runner, MCP) use the plain executors, which keep enforcing the timeout.
#[must_use]
pub fn execute_http_request_streaming(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    cookie_scope: Option<&str>,
    sse: &SseStreamState,
) -> (HttpResponseSnapshot, String, u64) {
    execute_http_request_inner(request, variables, cookie_scope, Some(sse))
}

#[derive(Debug)]
pub struct HttpVault {
    root: PathBuf,
    http_root: PathBuf,
    counters: HttpCounters,
    folders: Vec<HttpFolder>,
    requests: Vec<HttpRequest>,
    environments: Vec<HttpEnvironment>,
    active_environment_id: Option<Id>,
    legacy_history: Option<serde_yaml::Value>,
    history_limit: u32,
    session_variables: BTreeMap<String, String>,
    oauth2_tokens: BTreeMap<String, crate::oauth2::OAuth2TokenRecord>,
    graphql_schemas: BTreeMap<Id, crate::graphql_introspect::GraphqlSchemaIndex>,
    session_environment_id: Option<Id>,
}

/// Immutable copy-on-read snapshot of the HTTP vault's readable state.
pub struct HttpSnapshot {
    pub folders: Vec<HttpFolder>,
    pub requests: Vec<HttpRequest>,
    pub environments: Vec<HttpEnvironment>,
    pub active_environment_id: Option<Id>,
    pub session_variables: std::collections::BTreeMap<String, String>,
}

impl HttpSnapshot {
    #[must_use]
    pub fn request(&self, id: Id) -> Option<&HttpRequest> {
        self.requests.iter().find(|request| request.id == id)
    }

    #[must_use]
    pub fn requests(&self) -> &[HttpRequest] {
        &self.requests
    }

    #[must_use]
    pub fn folders(&self) -> &[HttpFolder] {
        &self.folders
    }

    #[must_use]
    pub fn environments(&self) -> &[HttpEnvironment] {
        &self.environments
    }

    #[must_use]
    pub fn active_environment_id(&self) -> Option<Id> {
        self.active_environment_id
    }

    #[must_use]
    pub fn session_variables(&self) -> &std::collections::BTreeMap<String, String> {
        &self.session_variables
    }
}

impl HttpVault {
    /// Open or initialize `<root>/http`.
    ///
    /// # Errors
    /// Returns an error when the HTTP space cannot be created or scanned.
    pub fn open(root: impl AsRef<Path>) -> Result<Self> {
        let root = root.as_ref().to_path_buf();
        let http_root = root.join(HTTP_SPACE);
        fs::create_dir_all(&http_root).map_err(|error| CoreError::io(&http_root, error))?;
        let mut vault = Self {
            root,
            http_root,
            counters: HttpCounters::default(),
            folders: Vec::new(),
            requests: Vec::new(),
            environments: Vec::new(),
            active_environment_id: None,
            legacy_history: None,
            history_limit: HTTP_HISTORY_DEFAULT_LIMIT,
            session_variables: BTreeMap::new(),
            oauth2_tokens: BTreeMap::new(),
            graphql_schemas: BTreeMap::new(),
            session_environment_id: None,
        };
        vault.reload()?;
        Ok(vault)
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }
    #[must_use]
    pub fn http_root(&self) -> &Path {
        &self.http_root
    }

    /// Set the per-request history retention count. massCode accepts
    /// 0 (do not record new entries), 10, 20, 50, or 100; invalid values fall
    /// back to the default of 20.
    pub fn set_history_limit(&mut self, value: u32) {
        self.history_limit = valid_history_limit(value);
    }

    #[must_use]
    pub fn history_limit(&self) -> u32 {
        self.history_limit
    }
    #[must_use]
    pub fn folders(&self) -> &[HttpFolder] {
        &self.folders
    }
    #[must_use]
    pub fn requests(&self) -> &[HttpRequest] {
        &self.requests
    }

    /// Deep-clone the readable state for copy-on-read snapshot publication.
    #[must_use]
    pub fn snapshot(&self) -> HttpSnapshot {
        HttpSnapshot {
            folders: self.folders.clone(),
            requests: self.requests.clone(),
            environments: self.environments.clone(),
            active_environment_id: self.active_environment_id,
            session_variables: self.session_variables.clone(),
        }
    }
    #[must_use]
    pub fn environments(&self) -> &[HttpEnvironment] {
        &self.environments
    }
    #[must_use]
    pub fn active_environment_id(&self) -> Option<Id> {
        self.active_environment_id
    }

    #[must_use]
    pub fn request(&self, id: Id) -> Option<&HttpRequest> {
        self.requests.iter().find(|request| request.id == id)
    }

    /// Rescan requests while preserving ids through `.state.yaml` and frontmatter.
    ///
    /// # Errors
    /// Returns an error when malformed state/request files or I/O failures are found.
    pub fn reload(&mut self) -> Result<()> {
        let state = self.read_state().unwrap_or_default();
        self.counters = state.counters.clone();
        self.folders = state.folders.clone();
        self.environments = state.environments.clone();
        self.active_environment_id = state.active_environment_id;
        self.legacy_history = state.history.clone();
        self.requests = self.scan_requests(&state)?;
        self.counters.request_id = self.counters.request_id.max(
            self.requests
                .iter()
                .map(|request| request.id)
                .max()
                .unwrap_or(0),
        );
        self.counters.folder_id = self.counters.folder_id.max(
            self.folders
                .iter()
                .map(|folder| folder.id)
                .max()
                .unwrap_or(0),
        );
        self.counters.environment_id = self.counters.environment_id.max(
            self.environments
                .iter()
                .map(|environment| environment.id)
                .max()
                .unwrap_or(0),
        );
        self.persist()
    }

    /// Resolve a collection chain in root-to-leaf order, including inherited
    /// variables, headers, authentication, and runtime rules.
    pub fn resolve_collection(
        &self,
        folder_id: Option<Id>,
    ) -> Result<Option<HttpCollectionResolution>> {
        let Some(mut current_id) = folder_id else {
            return Ok(None);
        };
        let mut chain = Vec::new();
        let mut visited = std::collections::BTreeSet::new();
        loop {
            if !visited.insert(current_id) {
                return Err(CoreError::InvalidInput("HTTP collection cycle"));
            }
            let Some(folder) = self.folders.iter().find(|folder| folder.id == current_id) else {
                return Err(CoreError::InvalidInput("HTTP collection invalid"));
            };
            chain.insert(0, folder.clone());
            match folder.parent_id {
                Some(parent) => current_id = parent,
                None => break,
            }
        }
        let mut effective = None::<HttpCollectionConfig>;
        let mut scopes = Vec::new();
        for folder in &chain {
            let config = read_collection_config(folder.collection_config.as_ref())
                .map_err(CoreError::Parse)?;
            effective = match (effective, config.clone()) {
                (outer, Some(inner)) => Some(merge_collection_config(outer, inner)),
                (outer, None) => outer,
            };
            scopes.push(HttpCollectionScope {
                id: folder.id,
                created_at: folder.created_at,
                config,
            });
        }
        let Some(root) = chain.first() else {
            return Ok(None);
        };
        Ok(Some(HttpCollectionResolution {
            id: root.id,
            created_at: root.created_at,
            config: effective,
            scopes,
        }))
    }

    /// Create a collection folder.
    ///
    /// # Errors
    /// Returns an error for invalid/conflicting names or filesystem failures.
    pub fn create_folder(&mut self, name: &str, parent_id: Option<Id>) -> Result<Id> {
        let name = validate_name(name, "collection")?;
        if parent_id.is_some_and(|id| !self.folders.iter().any(|folder| folder.id == id)) {
            return Err(CoreError::FolderNotFound(parent_id.expect("checked")));
        }
        if self.folders.iter().any(|folder| {
            folder.parent_id == parent_id && folder.name.to_lowercase() == name.to_lowercase()
        }) {
            return Err(CoreError::NameConflict(format!(
                "collection named {name} already exists"
            )));
        }
        let id = {
            self.counters.folder_id += 1;
            self.counters.folder_id
        };
        let now = now_ms();
        let order_index = self
            .folders
            .iter()
            .filter(|folder| folder.parent_id == parent_id)
            .map(|folder| folder.order_index)
            .max()
            .map_or(0, |order| order + 1);
        self.folders.push(HttpFolder {
            id,
            name,
            icon: None,
            collection_config: None,
            parent_id,
            is_open: 1,
            order_index,
            created_at: now,
            updated_at: now,
        });
        let path = self.http_root.join(self.folder_path(Some(id)));
        fs::create_dir_all(&path).map_err(|error| CoreError::io(&path, error))?;
        self.persist()?;
        Ok(id)
    }

    /// Create an empty request.
    ///
    /// # Errors
    /// Returns an error for invalid input or filesystem failures.
    pub fn create_request(&mut self, name: &str, folder_id: Option<Id>) -> Result<Id> {
        let name = validate_name(name, "request")?;
        if let Some(id) = folder_id
            && !self.folders.iter().any(|folder| folder.id == id)
        {
            return Err(CoreError::FolderNotFound(id));
        }
        self.assert_unique_request_name(folder_id, &name, None)?;
        let id = {
            self.counters.request_id += 1;
            self.counters.request_id
        };
        let now = now_ms();
        let path = self.request_path(folder_id, &name);
        let request = HttpRequest {
            id,
            name,
            folder_id,
            protocol: None,
            method: "GET".into(),
            url: String::new(),
            headers: Vec::new(),
            query: Vec::new(),
            body_type: "none".into(),
            body: None,
            form_data: Vec::new(),
            auth: HttpAuth::default(),
            runtime: None,
            description: String::new(),
            path,
            is_favorites: 0,
            is_deleted: 0,
            created_at: now,
            updated_at: now,
        };
        self.write_request_file(&request)?;
        self.requests.push(request);
        self.persist()?;
        Ok(id)
    }

    /// upstream parity: `assertUniqueSiblingEntryName` — a non-deleted request
    /// may not share its (case-insensitive) name with a sibling in the same
    /// folder.
    fn assert_unique_request_name(
        &self,
        folder_id: Option<Id>,
        name: &str,
        exclude: Option<Id>,
    ) -> Result<()> {
        let normalized = name.to_lowercase();
        if self.requests.iter().any(|request| {
            Some(request.id) != exclude
                && request.is_deleted == 0
                && request.folder_id == folder_id
                && request.name.to_lowercase() == normalized
        }) {
            return Err(CoreError::NameConflict(
                "Request with this name already exists in this folder".into(),
            ));
        }
        Ok(())
    }

    /// Update collection metadata, physically renaming/moving its directory and
    /// rewriting contained request paths when the location changes.
    ///
    /// # Errors
    /// Returns an error for missing folders, invalid names, cycles, conflicts, or I/O failures.
    pub fn update_folder(&mut self, id: Id, patch: HttpFolderPatch) -> Result<()> {
        let index = self
            .folders
            .iter()
            .position(|folder| folder.id == id)
            .ok_or(CoreError::FolderNotFound(id))?;
        let current = self.folders[index].clone();
        let mut next = current.clone();
        if let Some(name) = patch.name {
            next.name = validate_name(&name, "collection")?;
        }
        if let Some(icon) = patch.icon {
            next.icon = icon;
        }
        if let Some(config) = patch.collection_config {
            next.collection_config = config;
        }
        if let Some(parent_id) = patch.parent_id {
            next.parent_id = parent_id;
        }
        if let Some(is_open) = patch.is_open {
            next.is_open = is_open;
        }
        if let Some(order_index) = patch.order_index {
            next.order_index = order_index;
        }
        if next.parent_id == Some(id) || self.is_descendant_folder(id, next.parent_id) {
            return Err(CoreError::InvalidInput(
                "collection move would create a cycle",
            ));
        }
        if let Some(parent_id) = next.parent_id
            && !self.folders.iter().any(|folder| folder.id == parent_id)
        {
            return Err(CoreError::FolderNotFound(parent_id));
        }
        if self.folders.iter().any(|folder| {
            folder.id != id
                && folder.parent_id == next.parent_id
                && folder.name.to_lowercase() == next.name.to_lowercase()
        }) {
            return Err(CoreError::NameConflict(format!(
                "collection named {} already exists",
                next.name
            )));
        }

        let old_path = self.folder_path(Some(id));
        next.updated_at = now_ms();
        self.folders[index] = next.clone();
        let new_path = self.folder_path(Some(id));
        if old_path != new_path {
            let old_absolute = self.http_root.join(&old_path);
            let new_absolute = self.http_root.join(&new_path);
            if let Some(parent) = new_absolute.parent() {
                fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
            }
            if old_absolute.exists() {
                fs::rename(&old_absolute, &new_absolute)
                    .map_err(|error| CoreError::io(&old_absolute, error))?;
            }
            for request in &mut self.requests {
                if let Ok(relative) = request.path.strip_prefix(&old_path) {
                    request.path = new_path.join(relative);
                    request.updated_at = now_ms();
                }
            }
        }
        self.persist()
    }

    /// Delete a collection subtree. massCode trash semantics move every contained
    /// request to the HTTP root, clear folder ownership, and mark it deleted;
    /// only collection directories themselves are removed permanently.
    ///
    /// # Errors
    /// Returns filesystem or persistence errors.
    pub fn delete_folder(&mut self, id: Id) -> Result<()> {
        if !self.folders.iter().any(|folder| folder.id == id) {
            return Err(CoreError::FolderNotFound(id));
        }
        let mut descendants = vec![id];
        let mut cursor = 0;
        while cursor < descendants.len() {
            let parent = descendants[cursor];
            cursor += 1;
            for folder in self.folders.clone() {
                if folder.parent_id == Some(parent) && !descendants.contains(&folder.id) {
                    descendants.push(folder.id);
                }
            }
        }
        let affected = self
            .requests
            .iter()
            .filter(|request| {
                request
                    .folder_id
                    .is_some_and(|folder_id| descendants.contains(&folder_id))
            })
            .map(|request| request.id)
            .collect::<Vec<_>>();
        for request_id in affected {
            let index = self
                .requests
                .iter()
                .position(|request| request.id == request_id)
                .expect("affected request");
            let mut request = self.requests[index].clone();
            let old_absolute = self.http_root.join(&request.path);
            let new_path = self.unique_request_path(None, &request.name, Some(&request.path));
            let new_absolute = self.http_root.join(&new_path);
            if old_absolute.exists() && old_absolute != new_absolute {
                fs::rename(&old_absolute, &new_absolute)
                    .map_err(|error| CoreError::io(&old_absolute, error))?;
            }
            request.path = new_path;
            request.folder_id = None;
            request.is_deleted = 1;
            request.updated_at = now_ms();
            self.write_request_file(&request)?;
            self.requests[index] = request;
        }
        let top = self.http_root.join(self.folder_path(Some(id)));
        if top.exists() {
            crate::writetrack::record_delete(&top);
            fs::remove_dir_all(&top).map_err(|error| CoreError::io(&top, error))?;
        }
        self.folders
            .retain(|folder| !descendants.contains(&folder.id));
        self.persist()
    }

    fn is_descendant_folder(&self, ancestor: Id, mut current: Option<Id>) -> bool {
        while let Some(id) = current {
            if id == ancestor {
                return true;
            }
            current = self
                .folders
                .iter()
                .find(|folder| folder.id == id)
                .and_then(|folder| folder.parent_id);
        }
        false
    }

    /// Duplicate a request using massCode's `<name> - copy` sibling naming,
    /// including body, tables, auth, description, and runtime rules.
    ///
    /// # Errors
    /// Returns an error when the source is missing or persistence fails.
    pub fn duplicate_request(&mut self, id: Id) -> Result<Id> {
        let source = self
            .request(id)
            .cloned()
            .ok_or(CoreError::InvalidInput("request not found"))?;
        let sibling_names = self
            .requests
            .iter()
            .filter(|request| request.folder_id == source.folder_id)
            .map(|request| request.name.to_lowercase())
            .collect::<Vec<_>>();
        let base = format!("{} - copy", source.name);
        let mut name = base.clone();
        if sibling_names.contains(&base.to_lowercase()) {
            for index in 1..10_000 {
                let candidate = format!("{base} {index}");
                if !sibling_names.contains(&candidate.to_lowercase()) {
                    name = candidate;
                    break;
                }
            }
        }
        let duplicate = self.create_request(&name, source.folder_id)?;
        self.update_request(
            duplicate,
            HttpRequestPatch {
                protocol: Some(source.protocol.clone()),
                method: Some(source.method.clone()),
                url: Some(source.url.clone()),
                headers: Some(source.headers.clone()),
                query: Some(source.query.clone()),
                body_type: Some(source.body_type.clone()),
                body: Some(source.body.clone()),
                form_data: Some(source.form_data.clone()),
                auth: Some(source.auth.clone()),
                runtime: Some(source.runtime.clone()),
                description: Some(source.description.clone()),
                ..HttpRequestPatch::default()
            },
        )?;
        Ok(duplicate)
    }

    /// Update a request and move its real Markdown file when name/folder changes.
    ///
    /// # Errors
    /// Returns an error for missing/invalid records or filesystem failures.
    pub fn update_request(&mut self, id: Id, patch: HttpRequestPatch) -> Result<()> {
        if patch == HttpRequestPatch::default() {
            return Err(CoreError::InvalidInput("need at least one field to update"));
        }
        let index = self
            .requests
            .iter()
            .position(|request| request.id == id)
            .ok_or(CoreError::InvalidInput("request not found"))?;
        let current = self.requests[index].clone();
        let mut next = current.clone();
        if let Some(name) = patch.name {
            next.name = validate_name(&name, "request")?;
        }
        if let Some(folder_id) = patch.folder_id {
            next.folder_id = folder_id;
        }
        if let Some(protocol) = patch.protocol {
            next.protocol = protocol;
        }
        if let Some(method) = patch.method {
            next.method = normalize_method(&method);
        }
        if let Some(url) = patch.url {
            next.url = url;
        }
        if let Some(headers) = patch.headers {
            next.headers = headers;
        }
        if let Some(query) = patch.query {
            next.query = query;
        }
        if let Some(body_type) = patch.body_type {
            next.body_type = normalize_body_type(&body_type);
        }
        if let Some(body) = patch.body {
            next.body = body;
        }
        if let Some(form_data) = patch.form_data {
            next.form_data = form_data;
        }
        if let Some(auth) = patch.auth {
            next.auth = auth;
        }
        if let Some(runtime) = patch.runtime {
            next.runtime = runtime;
        }
        if let Some(description) = patch.description {
            next.description = description;
        }
        if let Some(is_favorites) = patch.is_favorites {
            next.is_favorites = is_favorites;
        }
        if let Some(is_deleted) = patch.is_deleted {
            next.is_deleted = is_deleted;
        }
        if next.is_deleted == 1 {
            next.folder_id = None;
        }
        if let Some(folder_id) = next.folder_id
            && !self.folders.iter().any(|folder| folder.id == folder_id)
        {
            return Err(CoreError::FolderNotFound(folder_id));
        }
        if next.is_deleted == 0 {
            self.assert_unique_request_name(next.folder_id, &next.name, Some(id))?;
        }
        next.updated_at = now_ms();
        if next.name != current.name || next.folder_id != current.folder_id {
            let new_path =
                self.unique_request_path(next.folder_id, &next.name, Some(&current.path));
            let old_absolute = self.http_root.join(&current.path);
            let new_absolute = self.http_root.join(&new_path);
            if let Some(parent) = new_absolute.parent() {
                fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
            }
            if old_absolute != new_absolute && old_absolute.exists() {
                fs::rename(&old_absolute, &new_absolute)
                    .map_err(|error| CoreError::io(&old_absolute, error))?;
            }
            next.path = new_path;
        }
        self.write_request_file(&next)?;
        self.requests[index] = next;
        self.persist()
    }

    /// Permanently delete a request file.
    ///
    /// # Errors
    /// Returns an error when deletion or state persistence fails.
    pub fn delete_request_permanently(&mut self, id: Id) -> Result<()> {
        let Some(index) = self.requests.iter().position(|request| request.id == id) else {
            return Ok(());
        };
        let request = self.requests.remove(index);
        let path = self.http_root.join(&request.path);
        if path.exists() {
            crate::writetrack::record_delete(&path);
            fs::remove_file(&path).map_err(|error| CoreError::io(&path, error))?;
        }
        self.persist()
    }

    /// Create an environment. Secret values intentionally do not enter the vault.
    ///
    /// # Errors
    /// Returns an error for invalid/conflicting names or persistence failures.
    pub fn create_environment(
        &mut self,
        name: &str,
        variables: BTreeMap<String, String>,
    ) -> Result<Id> {
        let name = validate_name(name, "environment")?;
        if self
            .environments
            .iter()
            .any(|environment| environment.name.to_lowercase() == name.to_lowercase())
        {
            return Err(CoreError::NameConflict(format!(
                "environment named {name} already exists"
            )));
        }
        let id = {
            self.counters.environment_id += 1;
            self.counters.environment_id
        };
        let now = now_ms();
        self.environments.push(HttpEnvironment {
            id,
            secret_storage_id: Some(id.to_string()),
            name,
            variables,
            secret_keys: Vec::new(),
            created_at: now,
            updated_at: now,
        });
        if self.active_environment_id.is_none() {
            self.active_environment_id = Some(id);
        }
        self.persist()?;
        Ok(id)
    }

    /// Update a nonsecret environment's name or plain variables. Keys listed in
    /// `secret_keys` are always stripped so secret values cannot enter `.state.yaml`.
    ///
    /// # Errors
    /// Returns an error for missing environments, invalid/conflicting names, or persistence failures.
    pub fn update_environment(
        &mut self,
        id: Id,
        name: Option<String>,
        variables: Option<BTreeMap<String, String>>,
    ) -> Result<()> {
        let index = self
            .environments
            .iter()
            .position(|environment| environment.id == id)
            .ok_or(CoreError::InvalidInput("environment not found"))?;
        if let Some(name) = name {
            let name = validate_name(&name, "environment")?;
            if self.environments.iter().any(|environment| {
                environment.id != id && environment.name.to_lowercase() == name.to_lowercase()
            }) {
                return Err(CoreError::NameConflict(format!(
                    "environment named {name} already exists"
                )));
            }
            self.environments[index].name = name;
        }
        if let Some(variables) = variables {
            let secret_keys = self.environments[index]
                .secret_keys
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            self.environments[index].variables = variables
                .into_iter()
                .filter(|(key, _)| !key.trim().is_empty() && !secret_keys.contains(key))
                .collect();
        }
        self.environments[index].updated_at = now_ms();
        self.persist()
    }

    /// Mark or unmark an environment variable as secret. Marking strips its plain
    /// value from `.state.yaml`; the actual secret value is owned by the local OS
    /// secret store in the application layer.
    ///
    /// # Errors
    /// Returns an error when the environment does not exist, the key is invalid,
    /// or persistence fails.
    pub fn set_environment_secret_key(&mut self, id: Id, key: &str, secret: bool) -> Result<()> {
        let key = validate_name(key, "environment variable")?;
        let index = self
            .environments
            .iter()
            .position(|environment| environment.id == id)
            .ok_or(CoreError::InvalidInput("environment not found"))?;
        let environment = &mut self.environments[index];
        if secret {
            if !environment.secret_keys.iter().any(|item| item == &key) {
                environment.secret_keys.push(key.clone());
                environment.secret_keys.sort();
            }
            environment.variables.remove(&key);
        } else {
            environment.secret_keys.retain(|item| item != &key);
        }
        environment.updated_at = now_ms();
        self.persist()
    }

    /// Delete an environment and clear it as active when needed.
    ///
    /// Secret cleanup belongs to the local secret store and is intentionally not
    /// attempted here because secret values must never pass through vault storage.
    pub fn delete_environment(&mut self, id: Id) -> Result<()> {
        let before = self.environments.len();
        self.environments.retain(|environment| environment.id != id);
        if self.environments.len() == before {
            return Err(CoreError::InvalidInput("environment not found"));
        }
        if self.active_environment_id == Some(id) {
            self.active_environment_id = None;
            self.session_variables.clear();
            self.session_environment_id = None;
        }
        self.persist()
    }

    /// Select the active environment.
    ///
    /// # Errors
    /// Returns an error when the environment does not exist.
    pub fn select_environment(&mut self, id: Option<Id>) -> Result<()> {
        if let Some(id) = id
            && !self
                .environments
                .iter()
                .any(|environment| environment.id == id)
        {
            return Err(CoreError::InvalidInput("environment not found"));
        }
        self.active_environment_id = id;
        if self.session_environment_id != self.active_environment_id {
            self.session_variables.clear();
            self.session_environment_id = self.active_environment_id;
        }
        self.persist()
    }

    #[must_use]
    pub fn search(&self, query: &HttpRequestQuery) -> Vec<HttpRequest> {
        let needle = query.search.as_deref().map(str::to_lowercase);
        let mut result = self
            .requests
            .iter()
            .filter(|request| {
                query
                    .folder_id
                    .is_none_or(|id| request.folder_id == Some(id))
                    && query
                        .is_favorites
                        .is_none_or(|flag| request.is_favorites == flag)
                    && query
                        .is_deleted
                        .is_none_or(|flag| request.is_deleted == flag)
                    && query
                        .is_inbox
                        .is_none_or(|inbox| request.folder_id.is_none() == inbox)
                    && needle.as_ref().is_none_or(|needle| {
                        request.name.to_lowercase().contains(needle)
                            || (!query.search_name_only
                                && request.url.to_lowercase().contains(needle))
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        let sort = query.sort.unwrap_or(ContentSortField::CreatedAt);
        let order = query.order.unwrap_or(ContentSortOrder::Desc);
        result.sort_by(|left, right| {
            let ordering = match sort {
                ContentSortField::CreatedAt => left.created_at.cmp(&right.created_at),
                ContentSortField::UpdatedAt => left.updated_at.cmp(&right.updated_at),
                ContentSortField::Name => left.name.to_lowercase().cmp(&right.name.to_lowercase()),
            };
            let ordering = match order {
                ContentSortOrder::Asc => ordering,
                ContentSortOrder::Desc => ordering.reverse(),
            };
            ordering.then(left.name.cmp(&right.name))
        });
        result
    }

    /// Read every persisted HTTP history record in reverse chronological order.
    #[must_use]
    pub fn all_history_entries(&self) -> Vec<HttpHistoryRecord> {
        let root = self.http_root.join(HISTORY_DIR);
        let mut entries = Vec::new();
        if let Ok(children) = fs::read_dir(root) {
            for child in children.flatten() {
                if !child.file_type().is_ok_and(|kind| kind.is_dir()) {
                    continue;
                }
                let index = child.path().join("index.yaml");
                if let Ok(source) = fs::read_to_string(index)
                    && let Ok(mut group) = serde_yaml::from_str::<Vec<HttpHistoryRecord>>(&source)
                {
                    entries.append(&mut group);
                }
            }
        }
        let limit = self.history_limit as usize;
        if limit != 0 {
            let mut counts = HashMap::<Option<Id>, usize>::new();
            entries.retain(|entry| {
                let count = counts.entry(entry.request_id).or_insert(0);
                *count += 1;
                *count <= limit
            });
        }
        entries.sort_by(|left, right| {
            right
                .requested_at
                .cmp(&left.requested_at)
                .then(right.id.cmp(&left.id))
        });
        entries
    }

    /// Clear all persisted HTTP history metadata and snapshots.
    ///
    /// # Errors
    /// Returns an error when the history directory cannot be removed.
    pub fn clear_history(&mut self) -> Result<()> {
        let root = self.http_root.join(HISTORY_DIR);
        if root.exists() {
            crate::writetrack::record_delete(&root);
            fs::remove_dir_all(&root).map_err(|error| CoreError::io(&root, error))?;
        }
        Ok(())
    }

    /// Read a request's history index in reverse chronological order.
    #[must_use]
    pub fn history_entries(&self, request_id: Id) -> Vec<HttpHistoryRecord> {
        let directory = self.http_root.join(HISTORY_DIR).join(request_id.to_string());
        let path = directory.join("index.yaml");
        if !path.exists() {
            return Vec::new();
        }
        let mut entries = fs::read_to_string(&path)
            .ok()
            .and_then(|source| serde_yaml::from_str::<Vec<HttpHistoryRecord>>(&source).ok())
            .unwrap_or_default();
        entries.sort_by(|left, right| {
            right
                .requested_at
                .cmp(&left.requested_at)
                .then(right.id.cmp(&left.id))
        });
        let limit = self.history_limit as usize;
        if limit != 0 && entries.len() > limit {
            let overflow = entries.split_off(limit);
            let _ = write_atomic(
                &path,
                serde_yaml::to_string(&entries).unwrap_or_default(),
            );
            for entry in overflow {
                if let Some(file) = entry.snapshot_file {
                    if !file.contains('/') && !file.contains('\\') && file != ".." {
                        let _ = fs::remove_file(directory.join(file));
                    }
                }
            }
        }
        entries
    }

    /// Read a persisted request/response snapshot for a history record.
    ///
    /// # Errors
    /// Returns an error when the referenced snapshot cannot be read or decoded.
    pub fn history_full_snapshot(&self, entry: &HttpHistoryRecord) -> Result<HttpHistorySnapshot> {
        let request_id = entry
            .request_id
            .ok_or(CoreError::InvalidInput("history record has no request id"))?;
        let file = entry
            .snapshot_file
            .as_deref()
            .ok_or(CoreError::InvalidInput(
                "history record has no snapshot file",
            ))?;
        if file.contains('/') || file.contains('\\') || file == ".." {
            return Err(CoreError::InvalidInput("invalid history snapshot file"));
        }
        let path = self
            .http_root
            .join(HISTORY_DIR)
            .join(request_id.to_string())
            .join(file);
        let source = fs::read_to_string(&path).map_err(|error| CoreError::io(&path, error))?;
        serde_json::from_str(&source)
            .map_err(|error| CoreError::Serialize(format!("{}: {error}", path.display())))
    }

    /// Read a persisted response snapshot for a history record.
    ///
    /// # Errors
    /// Returns an error when the referenced snapshot cannot be read or decoded.
    pub fn history_snapshot(&self, entry: &HttpHistoryRecord) -> Result<HttpResponseSnapshot> {
        Ok(self.history_full_snapshot(entry)?.response)
    }

    /// Execute one HTTP request with active-environment `{{variable}}` interpolation.
    ///
    /// # Errors
    /// Returns an error when the request is missing or the transport fails before
    /// any HTTP response exists.
    pub fn execute_request(&mut self, id: Id) -> Result<HttpResponseSnapshot> {
        self.execute_request_with_runtime(id, None)
    }

    /// Execute with a one-shot runtime overlay (used by the MCP surface to enforce
    /// its transport caps without persisting them into the vault).
    pub fn execute_request_with_runtime(
        &mut self,
        id: Id,
        runtime_override: Option<serde_yaml::Value>,
    ) -> Result<HttpResponseSnapshot> {
        let mut request = self
            .request(id)
            .cloned()
            .ok_or(CoreError::InvalidInput("request not found"))?;
        if let Some(runtime) = runtime_override {
            request.runtime = Some(runtime);
        }
        let mut variables = self.active_environment_variables();
        if request.auth.kind == "oauth2" {
            match self.resolve_oauth2_token(&request, &mut variables) {
                Ok(token) => request.auth.token = Some(token),
                Err(error) => {
                    return Err(CoreError::InvalidInput(Box::leak(error.into_boxed_str())));
                }
            }
        }
        let cookie_scope = self.root.to_string_lossy().into_owned();
        let cookies_enabled = http_cookies_enabled(&cookie_scope, &request.id.to_string());
        let (response, final_url, duration_ms) = execute_http_request_with_cookie_control(
            &request,
            &variables,
            &cookie_scope,
            cookies_enabled,
        );
        let evaluation = evaluate_http_runtime(request.runtime.as_ref(), &response, duration_ms);
        self.commit_session_values(evaluation.values);
        let mut history_request = request;
        history_request.url = final_url;
        let error = response.error.clone();
        self.record_history(&history_request, &response, duration_ms, error.clone())?;
        if error.is_some() {
            Err(CoreError::InvalidInput("request transport failed"))
        } else {
            Ok(response)
        }
    }


    /// upstream massCode v6.5.0 `resolveOAuth2TokenForExecution`: reuse a
    /// session-cached token while valid, refresh when possible, otherwise
    /// fetch client_credentials, then commit the token into the session so
    /// `{{oauth2_access_token}}` interpolates everywhere downstream.
    fn resolve_oauth2_token(
        &mut self,
        request: &HttpRequest,
        variables: &mut BTreeMap<String, String>,
    ) -> std::result::Result<String, String> {
        use crate::oauth2::{
            fetch_client_credentials, interpolate_oauth2_config, is_token_expired,
            normalize_oauth2_token_variable, refresh_with_token,
        };
        let raw_config = request
            .auth
            .oauth2
            .clone()
            .ok_or_else(|| "HTTP_OAUTH2_CONFIG_MISSING".to_string())?;
        let config = interpolate_oauth2_config(&raw_config, variables);
        let token_variable = normalize_oauth2_token_variable(config.token_variable.as_deref());
        let environment_key = self
            .session_environment_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "null".into());
        let metadata_key = format!("{environment_key}\0{token_variable}");
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or_default();

        let record = self.oauth2_tokens.get(&metadata_key).cloned();
        if let Some(existing) = variables.get(&token_variable) {
            if !is_token_expired(record.as_ref().and_then(|r| r.expires_at), now_ms) {
                return Ok(existing.clone());
            }
        }

        let mut secrets: Vec<String> = Vec::new();
        if let Some(secret) = &config.client_secret {
            if !secret.is_empty() {
                secrets.push(secret.clone());
            }
        }

        let mut token_data = None;
        if let Some(refresh) = record.as_ref().and_then(|r| r.refresh_token.clone()) {
            match refresh_with_token(&config, &refresh, &secrets) {
                Ok(data) => token_data = Some(data),
                // upstream: refresh failure falls through to a fresh
                // client_credentials fetch for that grant type only
                Err(error) if config.grant_type != "client_credentials" => return Err(error),
                Err(_) => {}
            }
        }
        let token_data = match token_data {
            Some(data) => data,
            None => {
                if config.grant_type == "client_credentials" {
                    fetch_client_credentials(&config, &secrets)?
                } else {
                    return Err("HTTP_OAUTH2_TOKEN_REQUIRED".to_string());
                }
            }
        };

        let expires_at = token_data
            .expires_in
            .filter(|value| *value >= 0.0)
            .map(|value| now_ms + (value * 1000.0) as i64);
        self.oauth2_tokens.insert(
            metadata_key,
            crate::oauth2::OAuth2TokenRecord {
                token_type: token_data
                    .token_type
                    .clone()
                    .unwrap_or_else(|| crate::oauth2::DEFAULT_OAUTH2_HEADER_PREFIX.to_string()),
                scope: token_data.scope.clone(),
                expires_at,
                fetched_at: now_ms,
                refresh_token: token_data
                    .refresh_token
                    .clone()
                    .or_else(|| record.as_ref().and_then(|r| r.refresh_token.clone())),
            },
        );
        self.commit_session_write_values(
            [(token_variable.clone(), Some(token_data.access_token.clone()))]
                .into_iter()
                .collect(),
        );
        variables.insert(token_variable, token_data.access_token.clone());
        Ok(token_data.access_token)
    }

    /// upstream massCode v6.5.0 `introspectGraphqlSchema`: POST the
    /// introspection query to the request's own URL with its own auth,
    /// retry legacy when the server rejects extended fields, cache the
    /// parsed schema index per request.
    pub fn introspect_graphql(&mut self, id: Id) -> std::result::Result<crate::graphql_introspect::GraphqlSchemaIndex, String> {
        let request = self
            .request(id)
            .cloned()
            .ok_or_else(|| "request not found".to_string())?;
        let mut variables = self.active_environment_variables();
        if request.auth.kind == "oauth2" {
            match self.resolve_oauth2_token(&request, &mut variables) {
                Ok(token) => {
                    let mut authed = request.clone();
                    authed.auth.token = Some(token);
                    return self.introspect_with_request(&authed, &variables, id);
                }
                Err(error) => return Err(error),
            }
        }
        self.introspect_with_request(&request, &variables, id)
    }

    fn introspect_with_request(
        &mut self,
        request: &HttpRequest,
        variables: &BTreeMap<String, String>,
        id: Id,
    ) -> std::result::Result<crate::graphql_introspect::GraphqlSchemaIndex, String> {
        use crate::graphql_introspect::{
            parse_introspection_response, should_fallback_to_legacy, GraphqlSchemaIndex,
            INTROSPECTION_QUERY_EXTENDED, INTROSPECTION_QUERY_LEGACY,
        };
        let cookie_scope = self.root.to_string_lossy().into_owned();
        let run_query = |query: &str| {
            let mut probe = request.clone();
            probe.method = "POST".into();
            probe.body_type = "raw".into();
            probe.body = Some(
                serde_json::json!({ "query": query, "operationName": "IntrospectionQuery" })
                    .to_string(),
            );
            // introspection always speaks json — upstream forces the content
            // type and strips anything user-defined that conflicts
            probe.headers.retain(|header| {
                !header.key.eq_ignore_ascii_case("content-type")
                    && !header.key.eq_ignore_ascii_case("accept")
            });
            probe.headers.push(crate::http::HttpKeyValue {
                key: "Content-Type".into(),
                value: "application/json".into(),
                enabled: Some(true),
                description: None,
            });
            probe.headers.push(crate::http::HttpKeyValue {
                key: "Accept".into(),
                value: "application/json".into(),
                enabled: Some(true),
                description: None,
            });
            execute_http_request_with_cookie_control(&probe, variables, &cookie_scope, true)
        };

        let (response, _, _) = run_query(INTROSPECTION_QUERY_EXTENDED);
        if let Some(error) = &response.error {
            return Err(error.clone());
        }
        let status = response.status.unwrap_or_default();
        let body = if should_fallback_to_legacy(status, &response.body) {
            let (retry, _, _) = run_query(INTROSPECTION_QUERY_LEGACY);
            if let Some(error) = &retry.error {
                return Err(error.clone());
            }
            retry.body
        } else {
            response.body
        };
        let data = parse_introspection_response(&body)?;
        let index = GraphqlSchemaIndex::from_introspection(&data)?;
        self.graphql_schemas.insert(id, index.clone());
        Ok(index)
    }

    /// interactive PKCE authorization (upstream v6.5.0): runs the browser
    /// dance on the caller's thread and stores the resulting token exactly
    /// like the silent resolver — session variable plus metadata record
    pub fn perform_oauth2_pkce(&mut self, request_id: Id) -> std::result::Result<String, String> {
        let request = self
            .request(request_id)
            .cloned()
            .ok_or_else(|| "request not found".to_string())?;
        let raw_config = request
            .auth
            .oauth2
            .clone()
            .ok_or_else(|| "HTTP_OAUTH2_CONFIG_MISSING".to_string())?;
        let variables = self.active_environment_variables();
        let config = crate::oauth2::interpolate_oauth2_config(&raw_config, &variables);
        let mut secrets: Vec<String> = Vec::new();
        if let Some(secret) = &config.client_secret {
            if !secret.is_empty() {
                secrets.push(secret.clone());
            }
        }
        let token_data = crate::oauth2::perform_pkce_authorization(
            &config,
            &secrets,
            crate::oauth2::open_external_url,
            std::time::Duration::from_secs(300),
        )?;
        let token_variable = crate::oauth2::normalize_oauth2_token_variable(config.token_variable.as_deref());
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or_default();
        let expires_at = token_data
            .expires_in
            .filter(|value| *value >= 0.0)
            .map(|value| now_ms + (value * 1000.0) as i64);
        let environment_key = self
            .session_environment_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "null".into());
        self.oauth2_tokens.insert(
            format!("{environment_key}\0{token_variable}"),
            crate::oauth2::OAuth2TokenRecord {
                token_type: token_data
                    .token_type
                    .clone()
                    .unwrap_or_else(|| crate::oauth2::DEFAULT_OAUTH2_HEADER_PREFIX.to_string()),
                scope: token_data.scope.clone(),
                expires_at,
                fetched_at: now_ms,
                refresh_token: token_data.refresh_token.clone(),
            },
        );
        self.commit_session_write_values(
            [(token_variable, Some(token_data.access_token.clone()))]
                .into_iter()
                .collect(),
        );
        Ok(token_data.access_token)
    }

    /// cached schema index for a request, if introspection has run
    #[must_use]
    pub fn graphql_schema(&self, id: Id) -> Option<&crate::graphql_introspect::GraphqlSchemaIndex> {
        self.graphql_schemas.get(&id)
    }

    /// drop the cached schema (upstream re-introspects on demand)
    pub fn clear_graphql_schema(&mut self, id: Id) {
        self.graphql_schemas.remove(&id);
    }

    /// Variables from the active environment, or an empty map when none is active.
    #[must_use]
    pub fn active_environment_variables(&self) -> BTreeMap<String, String> {
        // upstream merges session variables regardless of whether an
        // environment is active: the session keyed under a null environment
        // is still the session. Without this, runtime-extracted values (and
        // oauth tokens) vanish for vaults that use no environments.
        let mut variables = self
            .active_environment_id
            .and_then(|active| {
                self.environments
                    .iter()
                    .find(|environment| environment.id == active)
            })
            .map(|environment| environment.variables.clone())
            .unwrap_or_default();
        if self.session_environment_id == self.active_environment_id {
            variables.extend(self.session_variables.clone());
        }
        variables
    }

    /// Commit data-only runtime extraction values to the volatile HTTP session.
    /// Session variables intentionally live in memory, matching massCode: they are
    /// interpolated into later requests but are never written into the synced vault.
    pub fn commit_session_values(&mut self, values: BTreeMap<String, String>) {
        self.commit_session_write_values(
            values
                .into_iter()
                .map(|(name, value)| (name, Some(value)))
                .collect(),
        );
    }

    /// Commit volatile script writes for the active environment. `None` unsets a value.
    pub fn commit_session_write_values(&mut self, values: BTreeMap<String, Option<String>>) {
        if self.session_environment_id != self.active_environment_id {
            self.session_variables.clear();
            self.session_environment_id = self.active_environment_id;
        }
        for (name, value) in values {
            if let Some(value) = value {
                self.session_variables.insert(name, value);
            } else {
                self.session_variables.remove(&name);
            }
        }
        // session state is memory-only by design, so no filesystem write
        // records it — but canonical memory did change, and snapshot
        // consumers (previews, session-variable readouts) must rebuild.
        crate::writetrack::bump_space_epoch(crate::writetrack::Space::Http);
    }

    /// Adopt volatile runtime state from a previous instance after a staged
    /// reload swap. Session variables are memory-only: a rescan must not
    /// silently drop values extracted by earlier requests in the session.
    pub fn adopt_runtime_state(&mut self, previous: &Self) {
        self.session_variables = previous.session_variables.clone();
        self.oauth2_tokens = previous.oauth2_tokens.clone();
        self.graphql_schemas = previous.graphql_schemas.clone();
        self.session_environment_id = previous.session_environment_id;
        self.history_limit = previous.history_limit;
    }

    /// Current volatile session values for the active environment.
    #[must_use]
    pub fn session_variables(&self) -> &BTreeMap<String, String> {
        &self.session_variables
    }

    /// Append a compatible `.history/<request>/index.yaml` record and snapshot.
    pub fn record_history(
        &self,
        request: &HttpRequest,
        response: &HttpResponseSnapshot,
        duration_ms: u64,
        error: Option<String>,
    ) -> Result<Id> {
        if self.history_limit == 0 {
            return Ok(0);
        }
        let owner = request.id.to_string();
        let directory = self.http_root.join(HISTORY_DIR).join(&owner);
        fs::create_dir_all(&directory).map_err(|error| CoreError::io(&directory, error))?;
        let index_path = directory.join("index.yaml");
        let mut entries = if index_path.exists() {
            serde_yaml::from_str::<Vec<HttpHistoryRecord>>(
                &fs::read_to_string(&index_path)
                    .map_err(|error| CoreError::io(&index_path, error))?,
            )
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        let id = entries
            .iter()
            .map(|entry| entry.id)
            .max()
            .unwrap_or(0)
            .max(now_ms().saturating_sub(1))
            + 1;
        let snapshot_file = format!("{id}.json");
        let record = HttpHistoryRecord {
            id,
            request_id: Some(request.id),
            method: request.method.clone(),
            url: request.url.clone(),
            status: response.status,
            duration_ms,
            size_bytes: response.body.len() as u64,
            requested_at: now_ms(),
            error,
            snapshot_file: Some(snapshot_file.clone()),
        };
        let snapshot = serde_json::json!({
            "request": {
                "method": request.method,
                "url": request.url,
                "headers": request.headers,
                "body": request.body.clone().unwrap_or_default(),
                "truncated": false,
            },
            "response": response,
        });
        let snapshot_path = directory.join(&snapshot_file);
        fs::write(
            &snapshot_path,
            serde_json::to_vec_pretty(&snapshot).unwrap_or_default(),
        )
        .map_err(|error| CoreError::io(&snapshot_path, error))?;
        entries.insert(0, record);
        entries.sort_by(|left, right| {
            right
                .requested_at
                .cmp(&left.requested_at)
                .then(right.id.cmp(&left.id))
        });
        let limit = self.history_limit as usize;
        let overflow = if entries.len() > limit {
            entries.split_off(limit)
        } else {
            Vec::new()
        };
        write_atomic(
            index_path,
            serde_yaml::to_string(&entries).unwrap_or_default(),
        )?;
        for entry in overflow {
            if let Some(file) = entry.snapshot_file {
                if !file.contains('/') && !file.contains('\\') && file != ".." {
                    let _ = fs::remove_file(directory.join(file));
                }
            }
        }
        Ok(id)
    }

    fn scan_requests(&self, state: &HttpStateFile) -> Result<Vec<HttpRequest>> {
        let index = state
            .requests
            .iter()
            .map(|item| (item.file_path.clone(), item.id))
            .collect::<HashMap<_, _>>();
        let mut requests = Vec::new();
        for entry in WalkDir::new(&self.http_root)
            .min_depth(1)
            .sort_by_file_name()
        {
            let entry = entry
                .map_err(|error| CoreError::Parse(format!("could not scan HTTP space: {error}")))?;
            if !entry.file_type().is_file()
                || entry.path().extension().is_none_or(|ext| ext != "md")
            {
                continue;
            }
            let relative = entry
                .path()
                .strip_prefix(&self.http_root)
                .map_err(|error| CoreError::Parse(format!("bad HTTP request path: {error}")))?
                .to_path_buf();
            if relative
                .components()
                .next()
                .is_some_and(|part| part.as_os_str().to_string_lossy().starts_with('.'))
            {
                continue;
            }
            let key = relative.to_string_lossy().replace('\\', "/");
            let fallback = index.get(&key).copied().unwrap_or_else(|| {
                self.counters.request_id.max(
                    requests
                        .iter()
                        .map(|request: &HttpRequest| request.id)
                        .max()
                        .unwrap_or(0),
                ) + 1
            });
            let source = fs::read_to_string(entry.path())
                .map_err(|error| CoreError::io(entry.path(), error))?;
            if let Ok(request) = parse_http_request_markdown(&source, &relative, fallback) {
                requests.push(request);
            }
        }
        Ok(requests)
    }

    fn read_state(&self) -> Result<HttpStateFile> {
        let path = self.http_root.join(STATE_FILE);
        if !path.exists() {
            return Ok(HttpStateFile::default());
        }
        serde_yaml::from_str(
            &fs::read_to_string(&path).map_err(|error| CoreError::io(&path, error))?,
        )
        .map_err(|error| CoreError::Parse(format!("invalid HTTP state: {error}")))
    }

    fn persist(&self) -> Result<()> {
        let state = HttpStateFile {
            history: self.legacy_history.clone(),
            version: STATE_VERSION,
            counters: self.counters.clone(),
            folders: self.folders.clone(),
            requests: self
                .requests
                .iter()
                .map(|request| HttpRequestIndexItem {
                    file_path: request.path.to_string_lossy().replace('\\', "/"),
                    id: request.id,
                })
                .collect(),
            environments: self.environments.clone(),
            active_environment_id: self.active_environment_id,
        };
        write_atomic(
            self.http_root.join(STATE_FILE),
            serde_yaml::to_string(&state).map_err(|error| {
                CoreError::Serialize(format!("could not serialize HTTP state: {error}"))
            })?,
        )
    }

    fn write_request_file(&self, request: &HttpRequest) -> Result<()> {
        let path = self.http_root.join(&request.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| CoreError::io(parent, error))?;
        }
        write_atomic(path, serialize_http_request_markdown(request))
    }

    /// Filesystem directory backing a collection, for content stored inside it
    /// such as custom folder icon images.
    pub fn folder_dir(&self, folder_id: Id) -> PathBuf {
        self.http_root.join(self.folder_path(Some(folder_id)))
    }

    fn folder_path(&self, folder_id: Option<Id>) -> PathBuf {
        let mut names = Vec::new();
        let mut current = folder_id;
        while let Some(id) = current {
            let Some(folder) = self.folders.iter().find(|folder| folder.id == id) else {
                break;
            };
            names.push(folder.name.clone());
            current = folder.parent_id;
        }
        names.iter().rev().collect()
    }

    fn request_path(&self, folder_id: Option<Id>, name: &str) -> PathBuf {
        self.folder_path(folder_id).join(format!("{name}.md"))
    }

    fn unique_request_path(
        &self,
        folder_id: Option<Id>,
        name: &str,
        current: Option<&Path>,
    ) -> PathBuf {
        let desired = self.request_path(folder_id, name);
        if !self.http_root.join(&desired).exists()
            || current.is_some_and(|current| current == desired)
        {
            return desired;
        }
        let stem = name;
        for index in 1..10_000 {
            let candidate = self.request_path(folder_id, &format!("{stem} {index}"));
            if !self.http_root.join(&candidate).exists() {
                return candidate;
            }
        }
        desired
    }
}

/// Parse one massCode HTTP request Markdown file.
///
/// # Errors
/// Returns an error when frontmatter is malformed.
pub fn parse_http_request_markdown(
    source: &str,
    path: &Path,
    fallback_id: Id,
) -> Result<HttpRequest> {
    let (frontmatter, description) = split_http_frontmatter(source)?;
    let file_name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled request".into());
    let now = now_ms();
    Ok(HttpRequest {
        id: frontmatter.id.filter(|id| *id > 0).unwrap_or(fallback_id),
        name: frontmatter
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or(file_name),
        folder_id: frontmatter.folder_id,
        protocol: frontmatter
            .protocol
            .filter(|protocol| protocol == "websocket"),
        method: normalize_method(frontmatter.method.as_deref().unwrap_or("GET")),
        url: frontmatter.url.unwrap_or_default(),
        headers: frontmatter.headers,
        query: frontmatter.query,
        body_type: normalize_body_type(frontmatter.body_type.as_deref().unwrap_or("none")),
        body: frontmatter.body,
        form_data: frontmatter.form_data,
        auth: frontmatter.auth.unwrap_or_default(),
        runtime: frontmatter.runtime,
        description,
        path: path.to_path_buf(),
        is_favorites: frontmatter.is_favorites.unwrap_or(0),
        is_deleted: frontmatter.is_deleted.unwrap_or(0),
        created_at: frontmatter.created_at.unwrap_or(now),
        updated_at: frontmatter.updated_at.unwrap_or(now),
    })
}

/// Serialize a request in massCode's HTTP Markdown format.
#[must_use]
pub fn serialize_http_request_markdown(request: &HttpRequest) -> String {
    let frontmatter = HttpRequestFrontmatter {
        id: Some(request.id),
        name: Some(request.name.clone()),
        folder_id: request.folder_id,
        protocol: request.protocol.clone(),
        method: Some(request.method.clone()),
        url: Some(request.url.clone()),
        headers: request.headers.clone(),
        query: request.query.clone(),
        body_type: Some(request.body_type.clone()),
        body: request.body.clone(),
        form_data: request.form_data.clone(),
        auth: Some(request.auth.clone()),
        runtime: request.runtime.clone(),
        is_deleted: Some(request.is_deleted),
        is_favorites: Some(request.is_favorites),
        created_at: Some(request.created_at),
        updated_at: Some(request.updated_at),
    };
    let yaml = serde_yaml::to_string(&frontmatter)
        .unwrap_or_else(|_| "id: 0\n".into())
        .trim_end()
        .to_string();
    if request.description.is_empty() {
        format!("---\n{yaml}\n---\n")
    } else {
        format!("---\n{yaml}\n---\n{}", request.description)
    }
}

fn split_http_frontmatter(source: &str) -> Result<(HttpRequestFrontmatter, String)> {
    if !source.starts_with("---\n") && !source.starts_with("---\r\n") {
        return Ok((HttpRequestFrontmatter::default(), source.to_string()));
    }
    let normalized = source.replace("\r\n", "\n");
    let rest = &normalized[4..];
    let Some(end) = rest.find("\n---") else {
        return Err(CoreError::Parse("unterminated HTTP frontmatter".into()));
    };
    let yaml = &rest[..end];
    let mut body_start = 4 + end + "\n---".len();
    if normalized[body_start..].starts_with('\n') {
        body_start += 1;
    }
    Ok((
        serde_yaml::from_str(yaml)
            .map_err(|error| CoreError::Parse(format!("invalid HTTP frontmatter: {error}")))?,
        normalized[body_start..].to_string(),
    ))
}

fn normalize_method(method: &str) -> String {
    let upper = method.to_uppercase();
    if matches!(
        upper.as_str(),
        "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS"
    ) {
        upper
    } else {
        "GET".into()
    }
}

fn normalize_body_type(body_type: &str) -> String {
    if matches!(
        body_type,
        "json" | "graphql" | "text" | "form-urlencoded" | "multipart" | "binary"
    ) {
        body_type.into()
    } else {
        "none".into()
    }
}

fn interpolate_with(
    input: &str,
    variables: &BTreeMap<String, String>,
    encode_values: bool,
) -> String {
    static PATTERN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"\{\{\s*([\w.-]+)\s*\}\}").expect("HTTP variable regex")
    });
    PATTERN
        .replace_all(input, |captures: &regex::Captures<'_>| {
            let key = captures.get(1).map_or("", |key| key.as_str());
            variables.get(key).map_or_else(
                || {
                    captures
                        .get(0)
                        .map_or("", |whole| whole.as_str())
                        .to_string()
                },
                |value| {
                    if encode_values {
                        percent_encode(value)
                    } else {
                        value.clone()
                    }
                },
            )
        })
        .into_owned()
}

fn interpolate(input: &str, variables: &BTreeMap<String, String>) -> String {
    interpolate_with(input, variables, false)
}

fn percent_encode(input: &str) -> String {
    input
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn interpolate_form(input: &str, variables: &BTreeMap<String, String>) -> String {
    interpolate_with(input, variables, true)
}

fn shell_double_quote(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('$', "\\$")
            .replace('`', "\\`")
    )
}

fn shell_single_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn shell_ansi_c_quote(value: &str) -> String {
    format!("$'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn percent_encode_query_component(input: &str) -> String {
    let variables = Regex::new(r"\{\{[^{}]*\}\}").expect("variable token regex");
    let mut output = String::new();
    let mut last = 0;
    for token in variables.find_iter(input) {
        output.push_str(&percent_encode(&input[last..token.start()]));
        output.push_str(token.as_str());
        last = token.end();
    }
    output.push_str(&percent_encode(&input[last..]));
    output
}

fn append_query_entries(
    url: &str,
    query: &[HttpKeyValue],
    variables: &BTreeMap<String, String>,
    encode_url: bool,
) -> String {
    let entries = query
        .iter()
        .filter(|entry| entry.enabled.unwrap_or(true) && !entry.key.trim().is_empty())
        .map(|entry| {
            let key = interpolate(&entry.key, variables);
            let value = interpolate(&entry.value, variables);
            if encode_url {
                format!(
                    "{}={}",
                    percent_encode_query_component(&key),
                    percent_encode_query_component(&value)
                )
            } else {
                format!("{key}={value}")
            }
        })
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return interpolate(url, variables);
    }
    let (without_fragment, fragment) = interpolate(url, variables).split_once('#').map_or(
        (interpolate(url, variables), String::new()),
        |(path, fragment)| (path.to_string(), format!("#{fragment}")),
    );
    let path = without_fragment
        .split_once('?')
        .map_or(without_fragment.as_str(), |(path, _)| path);
    format!("{}?{}{}", path, entries.join("&"), fragment)
}

/// Build the validated URL and handshake headers for a massCode WebSocket request.
///
/// Handshake-critical headers are rejected for the same reason as upstream: the
/// WebSocket transport owns framing, upgrade negotiation, host and payload length.
pub fn build_http_websocket_connect_input(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
) -> std::result::Result<(String, Vec<(String, String)>), String> {
    let mut query = request.query.clone();
    if request.auth.kind == "apikey" && request.auth.location.as_deref() == Some("query") {
        query.push(HttpKeyValue {
            key: request.auth.key.clone().unwrap_or_default(),
            value: request.auth.value.clone().unwrap_or_default(),
            description: None,
            enabled: Some(true),
        });
    }
    let transport = transport_options(request.runtime.as_ref());
    let url = append_query_entries(
        &request.url,
        &query,
        variables,
        transport.encode_url.unwrap_or(true),
    );
    let parsed = url::Url::parse(&url).map_err(|_| "WS_INVALID".to_string())?;
    if !matches!(parsed.scheme(), "ws" | "wss")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.fragment().is_some()
        || Regex::new(r"\{\{.*?\}\}")
            .expect("unresolved variable regex")
            .is_match(&url)
    {
        return Err("WS_INVALID".into());
    }
    let mut headers = request
        .headers
        .iter()
        .filter(|header| header.enabled.unwrap_or(true) && !header.key.trim().is_empty())
        .map(|header| {
            (
                interpolate(&header.key, variables).to_ascii_lowercase(),
                interpolate(&header.value, variables),
            )
        })
        .collect::<Vec<_>>();
    match request.auth.kind.as_str() {
        "bearer" => {
            if let Some(token) = &request.auth.token {
                headers.push((
                    "authorization".into(),
                    format!("Bearer {}", interpolate(token, variables)),
                ));
            }
        }
        "basic" => {
            let username = interpolate(
                request.auth.username.as_deref().unwrap_or_default(),
                variables,
            );
            let password = interpolate(
                request.auth.password.as_deref().unwrap_or_default(),
                variables,
            );
            headers.push((
                "authorization".into(),
                format!(
                    "Basic {}",
                    base64_encode(format!("{username}:{password}").as_bytes())
                ),
            ));
        }
        "apikey" if request.auth.location.as_deref() != Some("query") => {
            let key = interpolate(request.auth.key.as_deref().unwrap_or_default(), variables);
            let value = interpolate(request.auth.value.as_deref().unwrap_or_default(), variables);
            if !key.is_empty() {
                headers.push((key.to_ascii_lowercase(), value));
            }
        }
        _ => {}
    }
    for (key, _) in &headers {
        if matches!(
            key.as_str(),
            "host" | "connection" | "upgrade" | "content-length" | "transfer-encoding"
        ) || key.starts_with("sec-websocket-")
        {
            return Err("WS_INVALID".into());
        }
    }
    Ok((url, headers))
}

struct HttpPreviewParts {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn http_preview_parts(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    automatic_cookie: Option<&str>,
) -> std::result::Result<HttpPreviewParts, String> {
    if request.body_type == "binary" {
        return Err("HTTP_PREVIEW_BINARY_UNSUPPORTED".into());
    }
    let (body, content_type) = build_http_body(request, variables)?;
    let method = normalize_method(&request.method);
    let mut query = request.query.clone();
    if request.auth.kind == "apikey" && request.auth.location.as_deref() == Some("query") {
        query.push(HttpKeyValue {
            key: request.auth.key.clone().unwrap_or_default(),
            value: request.auth.value.clone().unwrap_or_default(),
            description: None,
            enabled: Some(true),
        });
    }
    let transport = transport_options(request.runtime.as_ref());
    let url = append_query_entries(
        &request.url,
        &query,
        variables,
        transport.encode_url.unwrap_or(true),
    );
    let mut headers = request
        .headers
        .iter()
        .filter(|header| header.enabled.unwrap_or(true) && !header.key.trim().is_empty())
        .map(|header| {
            (
                interpolate(&header.key, variables),
                interpolate(&header.value, variables),
            )
        })
        .collect::<Vec<_>>();
    let mut generated_auth = Vec::new();
    match request.auth.kind.as_str() {
        "bearer" => {
            if let Some(token) = &request.auth.token {
                generated_auth.push((
                    "Authorization".into(),
                    format!("Bearer {}", interpolate(token, variables)),
                ));
            }
        }
        "basic" => {
            let username = interpolate(
                request.auth.username.as_deref().unwrap_or_default(),
                variables,
            );
            let password = interpolate(
                request.auth.password.as_deref().unwrap_or_default(),
                variables,
            );
            generated_auth.push((
                "Authorization".into(),
                format!(
                    "Basic {}",
                    base64_encode(format!("{username}:{password}").as_bytes())
                ),
            ));
        }
        "apikey" if request.auth.location.as_deref() != Some("query") => {
            let key = interpolate(request.auth.key.as_deref().unwrap_or_default(), variables);
            let value = interpolate(request.auth.value.as_deref().unwrap_or_default(), variables);
            if !key.is_empty() {
                generated_auth.push((key, value));
            }
        }
        _ => {}
    }
    if !generated_auth.is_empty() {
        headers.retain(|(key, _)| !key.eq_ignore_ascii_case("authorization"));
        headers.extend(generated_auth);
    }
    if request.body_type == "graphql"
        && !headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("accept"))
    {
        headers.push((
            "Accept".into(),
            "application/graphql-response+json, application/json;q=0.9".into(),
        ));
    }
    if let Some(automatic_cookie) = automatic_cookie.filter(|value| !value.is_empty()) {
        let manual = headers
            .iter()
            .filter(|(key, _)| key.eq_ignore_ascii_case("cookie"))
            .map(|(_, value)| value.clone())
            .collect::<Vec<_>>();
        headers.retain(|(key, _)| !key.eq_ignore_ascii_case("cookie"));
        let value = std::iter::once(automatic_cookie.to_string())
            .chain(manual)
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>()
            .join("; ");
        headers.push(("Cookie".into(), value));
    }
    if let Some(content_type) = content_type
        && request.body_type != "multipart"
        && !headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("content-type"))
    {
        headers.push(("Content-Type".into(), content_type));
    }
    Ok(HttpPreviewParts {
        method,
        url,
        headers,
        body,
    })
}

fn preview_url_parts(url: &str) -> (String, String) {
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let (host, target) = match without_scheme.find('/') {
        Some(index) => (
            without_scheme[..index].to_string(),
            without_scheme[index..].to_string(),
        ),
        None => (without_scheme.to_string(), "/".to_string()),
    };
    if url.starts_with("http://") || url.starts_with("https://") {
        (host, target)
    } else {
        (String::new(), url.to_string())
    }
}

/// Build massCode's raw HTTP request preview.
pub fn build_http_raw_preview(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    automatic_cookie: Option<&str>,
) -> std::result::Result<String, String> {
    let parts = http_preview_parts(request, variables, automatic_cookie)?;
    let (host, target) = preview_url_parts(&parts.url);
    let mut lines = vec![format!("{} {} HTTP/1.1", parts.method, target)];
    if !host.is_empty()
        && !parts
            .headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("host"))
    {
        lines.push(format!("Host: {host}"));
    }
    for (key, value) in parts.headers {
        lines.push(format!("{key}: {value}"));
    }
    if request.body_type == "multipart" {
        let body = request
            .form_data
            .iter()
            .filter(|entry| entry.enabled.unwrap_or(true) && !entry.key.trim().is_empty())
            .map(|entry| {
                let key = interpolate(&entry.key, variables);
                let value = interpolate(&entry.value, variables);
                if entry.kind.as_deref() == Some("file") {
                    format!("{key}=@{value}")
                } else {
                    format!("{key}={value}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        if !body.is_empty() {
            lines.push(String::new());
            lines.extend(body.lines().map(str::to_string));
        }
    } else if request.body_type != "none" && !parts.body.is_empty() {
        lines.push(String::new());
        lines.extend(
            String::from_utf8_lossy(&parts.body)
                .lines()
                .map(str::to_string),
        );
    }
    Ok(lines.join("\n"))
}

/// Build massCode's Paw-style cURL preview for a request. Binary bodies are
/// intentionally unsupported, matching the upstream preview contract.
pub fn build_http_curl_preview(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    automatic_cookie: Option<&str>,
) -> std::result::Result<String, String> {
    let parts = http_preview_parts(request, variables, automatic_cookie)?;
    let mut lines = vec![format!(
        "curl -X {} {}",
        shell_double_quote(&parts.method),
        shell_double_quote(&parts.url)
    )];
    for (key, value) in parts.headers {
        lines.push(format!(
            "     -H {}",
            shell_single_quote(&format!("{key}: {value}"))
        ));
    }
    if request.body_type == "multipart" {
        for entry in request
            .form_data
            .iter()
            .filter(|entry| entry.enabled.unwrap_or(true) && !entry.key.trim().is_empty())
        {
            let key = interpolate(&entry.key, variables);
            let value = interpolate(&entry.value, variables);
            if entry.kind.as_deref() == Some("file") {
                let path = value.replace('\\', "\\\\").replace('"', "\\\"");
                lines.push(format!(
                    "     -F {}",
                    shell_single_quote(&format!("{key}=@\"{path}\""))
                ));
            } else {
                lines.push(format!(
                    "     --form-string {}",
                    shell_single_quote(&format!("{key}={value}"))
                ));
            }
        }
    } else if request.body_type != "none" && !parts.body.is_empty() {
        let body = String::from_utf8_lossy(&parts.body);
        lines.push(format!("     --data-raw {}", shell_ansi_c_quote(&body)));
    }
    Ok(lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            if index + 1 == lines.len() {
                line.clone()
            } else {
                format!("{line} \\")
            }
        })
        .collect::<Vec<_>>()
        .join("\n"))
}

fn js_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

fn build_http_javascript_preview(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    automatic_cookie: Option<&str>,
    axios: bool,
) -> std::result::Result<String, String> {
    let parts = http_preview_parts(request, variables, automatic_cookie)?;
    let multipart = request.body_type == "multipart";
    let mut headers = Vec::<(String, String)>::new();
    for (key, value) in parts.headers {
        if multipart && key.eq_ignore_ascii_case("content-type") {
            continue;
        }
        if let Some((_, existing)) = headers
            .iter_mut()
            .find(|(existing, _)| existing.eq_ignore_ascii_case(&key))
        {
            *existing = value;
        } else {
            headers.push((key, value));
        }
    }
    let mut lines = Vec::new();
    let mut file_count = 0usize;
    if multipart {
        lines.push("const body = new FormData();".into());
        for entry in request
            .form_data
            .iter()
            .filter(|entry| entry.enabled.unwrap_or(true) && !entry.key.trim().is_empty())
        {
            let key = interpolate(&entry.key, variables);
            let value = interpolate(&entry.value, variables);
            let value = if entry.kind.as_deref() == Some("file") {
                file_count += 1;
                format!("file{file_count}")
            } else {
                js_string(&value)
            };
            lines.push(format!("body.append({}, {value});", js_string(&key)));
        }
        lines.push(String::new());
    }
    let mut config = format!(
        "{{\n  \"method\": {},\n  \"headers\": {{\n{}\n  }}",
        js_string(&parts.method),
        headers
            .iter()
            .map(|(key, value)| format!("    {}: {}", js_string(key), js_string(value)))
            .collect::<Vec<_>>()
            .join(",\n")
    );
    if axios {
        config = format!(
            "{{\n  \"url\": {},\n  \"method\": {},\n  \"headers\": {{\n{}\n  }}",
            js_string(&parts.url),
            js_string(&parts.method),
            headers
                .iter()
                .map(|(key, value)| format!("    {}: {}", js_string(key), js_string(value)))
                .collect::<Vec<_>>()
                .join(",\n")
        );
    }
    if request.body_type != "none" && (multipart || !parts.body.is_empty()) {
        let body = if multipart {
            "body".into()
        } else {
            js_string(&String::from_utf8_lossy(&parts.body))
        };
        config.push_str(&format!(
            ",\n  \"{}\": {body}\n}}",
            if axios { "data" } else { "body" }
        ));
    } else {
        config.push_str("\n}");
    }
    let call = if axios {
        format!("axios({config})")
    } else {
        format!("fetch({}, {config})", js_string(&parts.url))
    };
    lines.push(format!("const response = await {call};"));
    let imports = if axios {
        "import axios from \"axios\";\n\n"
    } else {
        ""
    };
    if file_count > 0 {
        let files = (1..=file_count)
            .map(|index| format!("file{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push("return response;".into());
        let body = lines
            .join("\n")
            .lines()
            .map(|line| {
                if line.is_empty() {
                    String::new()
                } else {
                    format!("  {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        return Ok(format!(
            "{imports}async function sendRequest({files}) {{\n{body}\n}}"
        ));
    }
    Ok(format!("{imports}{}", lines.join("\n")))
}

/// Build massCode's browser fetch preview.
pub fn build_http_fetch_preview(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    automatic_cookie: Option<&str>,
) -> std::result::Result<String, String> {
    build_http_javascript_preview(request, variables, automatic_cookie, false)
}

/// Build massCode's Axios preview.
pub fn build_http_axios_preview(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
    automatic_cookie: Option<&str>,
) -> std::result::Result<String, String> {
    build_http_javascript_preview(request, variables, automatic_cookie, true)
}

fn read_collection_config(
    value: Option<&serde_yaml::Value>,
) -> std::result::Result<Option<HttpCollectionConfig>, String> {
    value
        .map(|value| {
            serde_yaml::from_value::<HttpCollectionConfig>(value.clone())
                .map(Some)
                .map_err(|error| format!("invalid HTTP collection config: {error}"))
        })
        .unwrap_or(Ok(None))
}

fn merge_header_scope(outer: &[HttpKeyValue], inner: &[HttpKeyValue]) -> Vec<HttpKeyValue> {
    let mut merged = Vec::<HttpKeyValue>::new();
    for entries in [outer, inner] {
        let mut seen = std::collections::BTreeSet::new();
        for entry in entries {
            if entry.enabled == Some(false) || entry.key.trim().is_empty() {
                continue;
            }
            let key = entry.key.to_lowercase();
            if seen.contains(&key)
                && let Some(previous) = merged
                    .iter_mut()
                    .find(|item| item.key.to_lowercase() == key)
            {
                let separator = if key == "cookie" { "; " } else { ", " };
                previous.value = format!("{}{}{}", previous.value, separator, entry.value);
            } else if let Some(position) = merged
                .iter()
                .position(|item| item.key.to_lowercase() == key)
            {
                merged[position] = entry.clone();
            } else {
                merged.push(entry.clone());
            }
            seen.insert(key);
        }
    }
    merged
}

fn collection_variable_map(config: Option<&HttpCollectionConfig>) -> BTreeMap<String, String> {
    config
        .map(|config| {
            config
                .variables
                .iter()
                .filter(|entry| entry.enabled != Some(false) && !entry.key.trim().is_empty())
                .map(|entry| (entry.key.clone(), entry.value.clone()))
                .collect()
        })
        .unwrap_or_default()
}

fn merge_runtime_values(
    request: Option<&serde_yaml::Value>,
    collection: Option<&serde_yaml::Value>,
) -> Option<serde_yaml::Value> {
    let Some(collection) = collection else {
        return request.cloned();
    };
    let mut result = match collection {
        serde_yaml::Value::Mapping(mapping) => mapping.clone(),
        _ => serde_yaml::Mapping::new(),
    };
    if let Some(serde_yaml::Value::Mapping(request_mapping)) = request {
        for (key, value) in request_mapping {
            if key != "extractions" && key != "assertions" && key != "transport" {
                result.insert(key.clone(), value.clone());
            }
        }
        let mut transport = match result.get("transport") {
            Some(serde_yaml::Value::Mapping(mapping)) => mapping.clone(),
            _ => serde_yaml::Mapping::new(),
        };
        if let Some(serde_yaml::Value::Mapping(request_transport)) =
            request_mapping.get("transport")
        {
            for (key, value) in request_transport {
                transport.insert(key.clone(), value.clone());
            }
        }
        if !transport.is_empty() {
            result.insert("transport".into(), serde_yaml::Value::Mapping(transport));
        }
        let collection_extractions = result
            .get("extractions")
            .and_then(serde_yaml::Value::as_sequence)
            .cloned()
            .unwrap_or_default();
        let request_extractions = request_mapping
            .get("extractions")
            .and_then(serde_yaml::Value::as_sequence)
            .cloned()
            .unwrap_or_default();
        let request_names = request_extractions
            .iter()
            .filter_map(|rule| rule.get("name").and_then(serde_yaml::Value::as_str))
            .collect::<std::collections::BTreeSet<_>>();
        let mut extractions = collection_extractions
            .into_iter()
            .filter(|rule| {
                rule.get("name")
                    .and_then(serde_yaml::Value::as_str)
                    .is_none_or(|name| !request_names.contains(name))
            })
            .collect::<Vec<_>>();
        extractions.extend(request_extractions);
        result.insert("extractions".into(), extractions.into());
        let mut assertions = result
            .get("assertions")
            .and_then(serde_yaml::Value::as_sequence)
            .cloned()
            .unwrap_or_default();
        assertions.extend(
            request_mapping
                .get("assertions")
                .and_then(serde_yaml::Value::as_sequence)
                .cloned()
                .unwrap_or_default(),
        );
        result.insert("assertions".into(), assertions.into());
    }
    Some(serde_yaml::Value::Mapping(result))
}

fn merge_collection_config(
    outer: Option<HttpCollectionConfig>,
    inner: HttpCollectionConfig,
) -> HttpCollectionConfig {
    let mut variables = BTreeMap::new();
    if let Some(outer) = &outer {
        for entry in &outer.variables {
            if entry.enabled != Some(false) && !entry.key.trim().is_empty() {
                variables.insert(entry.key.clone(), entry.clone());
            }
        }
    }
    for entry in &inner.variables {
        if entry.enabled != Some(false) && !entry.key.trim().is_empty() {
            variables.insert(entry.key.clone(), entry.clone());
        }
    }
    let runtime = merge_runtime_values(
        inner.runtime.as_ref(),
        outer.as_ref().and_then(|outer| outer.runtime.as_ref()),
    );
    HttpCollectionConfig {
        post_response_order: inner.post_response_order.clone().or_else(|| {
            outer
                .as_ref()
                .and_then(|outer| outer.post_response_order.clone())
        }),
        documentation: if inner.documentation.is_empty() {
            outer
                .as_ref()
                .map_or_else(String::new, |outer| outer.documentation.clone())
        } else {
            inner.documentation
        },
        version: if inner.version.is_empty() {
            outer
                .as_ref()
                .map_or_else(String::new, |outer| outer.version.clone())
        } else {
            inner.version
        },
        headers: merge_header_scope(
            outer.as_ref().map_or(&[], |outer| outer.headers.as_slice()),
            &inner.headers,
        ),
        variables: variables.into_values().collect(),
        auth: if inner.auth.kind == "inherit" {
            outer.map_or(inner.auth, |outer| outer.auth)
        } else {
            inner.auth
        },
        runtime,
    }
}

/// Apply a collection's effective headers and authentication inheritance to a request.
pub fn apply_http_collection(request: &mut HttpRequest, config: Option<&HttpCollectionConfig>) {
    let Some(config) = config else {
        return;
    };
    request.headers = merge_header_scope(&config.headers, &request.headers);
    if request.auth.kind == "inherit" {
        request.auth = if config.auth.kind == "inherit" {
            HttpAuth::default()
        } else {
            config.auth.clone()
        };
    }
}

/// Merge collection and request runtime values using massCode's extraction/assertion rules.
pub fn merge_http_collection_runtime(
    request: Option<&serde_yaml::Value>,
    collection: Option<&serde_yaml::Value>,
) -> Option<serde_yaml::Value> {
    merge_runtime_values(request, collection)
}

/// Variables contributed by an effective collection configuration.
pub fn http_collection_variables(
    config: Option<&HttpCollectionConfig>,
) -> BTreeMap<String, String> {
    collection_variable_map(config)
}

fn validate_name(name: &str, kind: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::InvalidName(format!("{kind} name is empty")));
    }
    if name.starts_with('.')
        || name.ends_with('.')
        || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
    {
        return Err(CoreError::InvalidName(format!(
            "{kind} name contains forbidden characters"
        )));
    }
    Ok(name.to_string())
}

fn write_atomic(path: impl AsRef<Path>, contents: String) -> Result<()> {
    crate::writetrack::write_atomic(path, contents)
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRuntimeResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub index: usize,
    pub name: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HttpRuntimeEvaluation {
    pub values: BTreeMap<String, String>,
    pub extractions: Vec<HttpRuntimeResult>,
    pub assertions: Vec<HttpRuntimeResult>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RuntimeDocument {
    extractions: Vec<HttpRuntimeExtraction>,
    assertions: Vec<HttpRuntimeAssertion>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HttpRuntimeExtraction {
    pub name: String,
    pub source: String,
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HttpRuntimeAssertion {
    pub name: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub operator: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<serde_json::Value>,
}

fn yaml_to_json(value: &serde_yaml::Value) -> serde_json::Value {
    match value {
        serde_yaml::Value::Null => serde_json::Value::Null,
        serde_yaml::Value::Bool(value) => serde_json::Value::Bool(*value),
        serde_yaml::Value::Number(number) => {
            if let Some(value) = number.as_i64() {
                serde_json::Value::from(value)
            } else if let Some(value) = number.as_u64() {
                serde_json::Value::from(value)
            } else {
                serde_json::Value::from(number.as_f64().unwrap_or_default())
            }
        }
        serde_yaml::Value::String(value) => serde_json::Value::String(value.clone()),
        serde_yaml::Value::Sequence(values) => {
            serde_json::Value::Array(values.iter().map(yaml_to_json).collect())
        }
        serde_yaml::Value::Mapping(values) => serde_json::Value::Object(
            values
                .iter()
                .filter_map(|(key, value)| {
                    key.as_str()
                        .map(|key| (key.to_string(), yaml_to_json(value)))
                })
                .collect(),
        ),
        serde_yaml::Value::Tagged(tagged) => yaml_to_json(&tagged.value),
    }
}

fn runtime_json_string(value: &serde_json::Value) -> Option<String> {
    let text = if value.is_object() || value.is_array() {
        serde_json::to_string(value).ok()?
    } else {
        match value {
            serde_json::Value::Null => "null".into(),
            serde_json::Value::Bool(value) => value.to_string(),
            serde_json::Value::Number(value) => value.to_string(),
            serde_json::Value::String(value) => value.clone(),
            _ => return None,
        }
    };
    (text.len() <= 256 * 1024).then_some(text)
}

fn read_runtime_value<'a>(
    source: &str,
    path: &str,
    response: &'a HttpResponseSnapshot,
    duration_ms: u64,
    json: Option<&'a serde_json::Value>,
) -> std::result::Result<serde_json::Value, Option<serde_json::Value>> {
    match source {
        "status" => response.status.map(serde_json::Value::from).ok_or(None),
        "durationMs" => Ok(serde_json::Value::from(duration_ms)),
        "header" => response
            .headers
            .iter()
            .find(|header| header.key.eq_ignore_ascii_case(path))
            .map(|header| serde_json::Value::String(header.value.clone()))
            .ok_or(None),
        "json" => json
            .and_then(|json| json.pointer(path).cloned())
            .ok_or(None),
        _ => Err(None),
    }
}

fn scalar_equal(left: &serde_json::Value, right: &serde_json::Value) -> bool {
    left == right
}

fn evaluate_assertion(
    operator: &str,
    actual: &serde_json::Value,
    expected: Option<&serde_json::Value>,
) -> bool {
    match operator {
        "exists" => true,
        "eq" => expected.is_some_and(|expected| scalar_equal(actual, expected)),
        "neq" => expected.is_some_and(|expected| !scalar_equal(actual, expected)),
        "contains" => match (
            actual.as_str(),
            expected.and_then(serde_json::Value::as_str),
        ) {
            (Some(actual), Some(expected)) => actual.contains(expected),
            _ => false,
        },
        "notContains" => match (
            actual.as_str(),
            expected.and_then(serde_json::Value::as_str),
        ) {
            (Some(actual), Some(expected)) => !actual.contains(expected),
            _ => false,
        },
        "startsWith" => match (
            actual.as_str(),
            expected.and_then(serde_json::Value::as_str),
        ) {
            (Some(actual), Some(expected)) => actual.starts_with(expected),
            _ => false,
        },
        "endsWith" => match (
            actual.as_str(),
            expected.and_then(serde_json::Value::as_str),
        ) {
            (Some(actual), Some(expected)) => actual.ends_with(expected),
            _ => false,
        },
        "matches" | "notMatches" => {
            let matched = match (
                actual.as_str(),
                expected.and_then(serde_json::Value::as_str),
            ) {
                (Some(actual), Some(pattern))
                    if actual.len() <= 1_000_000 && pattern.len() <= 1024 =>
                {
                    regex::Regex::new(pattern).is_ok_and(|regex| regex.is_match(actual))
                }
                _ => false,
            };
            if operator == "matches" {
                matched
            } else {
                !matched
            }
        }
        "length" => {
            let expected = expected.and_then(serde_json::Value::as_u64);
            expected.is_some_and(|expected| {
                actual
                    .as_str()
                    .is_some_and(|value| value.chars().count() as u64 == expected)
                    || actual
                        .as_array()
                        .is_some_and(|value| value.len() as u64 == expected)
            })
        }
        "gt" | "gte" | "lt" | "lte" => {
            match (
                actual.as_f64(),
                expected.and_then(serde_json::Value::as_f64),
            ) {
                (Some(actual), Some(expected)) => match operator {
                    "gt" => actual > expected,
                    "gte" => actual >= expected,
                    "lt" => actual < expected,
                    _ => actual <= expected,
                },
                _ => false,
            }
        }
        "between" => {
            let bounds = expected.and_then(serde_json::Value::as_array);
            match (actual.as_f64(), bounds) {
                (Some(actual), Some(bounds)) if bounds.len() == 2 => {
                    match (bounds[0].as_f64(), bounds[1].as_f64()) {
                        (Some(min), Some(max)) => actual >= min && actual <= max,
                        _ => false,
                    }
                }
                _ => false,
            }
        }
        "in" | "notIn" => {
            let included = expected
                .and_then(serde_json::Value::as_array)
                .is_some_and(|values| values.iter().any(|value| scalar_equal(actual, value)));
            if operator == "in" {
                included
            } else {
                !included
            }
        }
        "isString" => actual.is_string(),
        "isNumber" => actual.is_number(),
        "isBoolean" => actual.is_boolean(),
        "isArray" => actual.is_array(),
        "isObject" => actual.is_object(),
        "isNull" => actual.is_null(),
        _ => false,
    }
}

/// Read the data-only extraction/assertion rules from a massCode runtime value.
/// Scripts, transport settings, unknown fields, and schema versioning remain in
/// the original YAML value and are not normalized away.
#[must_use]
pub fn read_http_runtime_rules(
    runtime: Option<&serde_yaml::Value>,
) -> (Vec<HttpRuntimeExtraction>, Vec<HttpRuntimeAssertion>) {
    let Some(runtime) = runtime else {
        return (Vec::new(), Vec::new());
    };
    let Ok(document) = serde_json::from_value::<RuntimeDocument>(yaml_to_json(runtime)) else {
        return (Vec::new(), Vec::new());
    };
    (document.extractions, document.assertions)
}

/// Read massCode request scripts from a runtime value.
#[must_use]
pub fn read_http_runtime_scripts(runtime: Option<&serde_yaml::Value>) -> (String, String) {
    let scripts = runtime.and_then(|runtime| runtime.get("scripts"));
    (
        scripts
            .and_then(|scripts| scripts.get("preRequest"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        scripts
            .and_then(|scripts| scripts.get("postResponse"))
            .and_then(serde_yaml::Value::as_str)
            .unwrap_or_default()
            .to_string(),
    )
}

/// Return a copy of `runtime` with pre/post request scripts replaced while
/// preserving transport, rules, version, and unknown YAML keys.
#[must_use]
pub fn write_http_runtime_scripts(
    runtime: Option<&serde_yaml::Value>,
    pre_request: &str,
    post_response: &str,
) -> serde_yaml::Value {
    let mut mapping = match runtime {
        Some(serde_yaml::Value::Mapping(mapping)) => mapping.clone(),
        _ => serde_yaml::Mapping::new(),
    };
    let mut scripts = serde_yaml::Mapping::new();
    scripts.insert("preRequest".into(), pre_request.into());
    scripts.insert("postResponse".into(), post_response.into());
    mapping.insert("scripts".into(), serde_yaml::Value::Mapping(scripts));
    serde_yaml::Value::Mapping(mapping)
}

/// Return a copy of `runtime` with extractions/assertions replaced while
/// preserving scripts, transport, version, and unknown YAML keys.
#[must_use]
pub fn write_http_runtime_rules(
    runtime: Option<&serde_yaml::Value>,
    extractions: &[HttpRuntimeExtraction],
    assertions: &[HttpRuntimeAssertion],
) -> serde_yaml::Value {
    let mut mapping = match runtime {
        Some(serde_yaml::Value::Mapping(mapping)) => mapping.clone(),
        _ => serde_yaml::Mapping::new(),
    };
    if !mapping.contains_key("version") {
        mapping.insert("version".into(), 1.into());
    }
    let extraction_json = serde_json::to_value(extractions).unwrap_or_default();
    let assertion_json = serde_json::to_value(assertions).unwrap_or_default();
    mapping.insert(
        "extractions".into(),
        serde_yaml::to_value(extraction_json).unwrap_or_default(),
    );
    mapping.insert(
        "assertions".into(),
        serde_yaml::to_value(assertion_json).unwrap_or_default(),
    );
    serde_yaml::Value::Mapping(mapping)
}

/// Evaluate massCode runtime extractions/assertions against a response.
///
/// JSON uses RFC 6901 pointers, headers compare case-insensitively, and extracted
/// values use the same scalar/JSON stringification rules as massCode. JavaScript
/// scripts are intentionally outside this data-only evaluator.
#[must_use]
pub fn evaluate_http_runtime(
    runtime: Option<&serde_yaml::Value>,
    response: &HttpResponseSnapshot,
    duration_ms: u64,
) -> HttpRuntimeEvaluation {
    let Some(runtime) = runtime else {
        return HttpRuntimeEvaluation::default();
    };
    let json_runtime = yaml_to_json(runtime);
    let Ok(document) = serde_json::from_value::<RuntimeDocument>(json_runtime) else {
        return HttpRuntimeEvaluation::default();
    };
    let json = if response.truncated || response.body_kind == "binary" || response.status.is_none()
    {
        None
    } else {
        serde_json::from_str::<serde_json::Value>(&response.body).ok()
    };
    let mut evaluation = HttpRuntimeEvaluation::default();
    let mut scope_bytes = 0usize;
    let mut scope_limited = false;
    for (index, rule) in document.extractions.iter().enumerate() {
        let extracted = read_runtime_value(
            &rule.source,
            &rule.path,
            response,
            duration_ms,
            json.as_ref(),
        )
        .ok()
        .filter(|value| !value.is_null())
        .and_then(|value| runtime_json_string(&value));
        let mut error = None;
        if let Some(text) = extracted {
            if text.len() > 256 * 1024 {
                error = Some("valueLimit");
            } else {
                scope_bytes += rule.name.len() + text.len();
                if scope_bytes > 2 * 1024 * 1024 {
                    error = Some("scopeLimit");
                    scope_limited = true;
                } else {
                    evaluation.values.insert(rule.name.clone(), text);
                }
            }
        } else if !scope_limited {
            error = Some(if rule.source == "json" {
                if json.is_none() && response.body_kind != "binary" && !response.body.is_empty() {
                    "invalidJson"
                } else if response.truncated
                    || response.body_kind == "binary"
                    || response.status.is_none()
                {
                    "unavailableBody"
                } else {
                    "missing"
                }
            } else {
                "missing"
            });
        }
        if scope_limited {
            error = Some("scopeLimit");
        }
        evaluation.extractions.push(HttpRuntimeResult {
            source: Some("request".into()),
            index,
            name: rule.name.clone(),
            ok: error.is_none(),
            error_code: error.map(str::to_string),
        });
    }
    if scope_limited {
        evaluation.values.clear();
    }
    for (index, rule) in document.assertions.iter().enumerate() {
        let path = rule.path.as_deref().unwrap_or("");
        let actual = read_runtime_value(&rule.source, path, response, duration_ms, json.as_ref());
        let (ok, error) = match actual {
            Ok(actual) => (
                evaluate_assertion(&rule.operator, &actual, rule.expected.as_ref()),
                if evaluate_assertion(&rule.operator, &actual, rule.expected.as_ref()) {
                    None
                } else {
                    Some("mismatch")
                },
            ),
            Err(_) => (
                false,
                Some(if rule.source == "json" {
                    if json.is_none() && response.body_kind != "binary" && !response.body.is_empty()
                    {
                        "invalidJson"
                    } else if response.truncated
                        || response.body_kind == "binary"
                        || response.status.is_none()
                    {
                        "unavailableBody"
                    } else {
                        "missing"
                    }
                } else {
                    "missing"
                }),
            ),
        };
        evaluation.assertions.push(HttpRuntimeResult {
            source: Some("request".into()),
            index,
            name: rule.name.clone(),
            ok,
            error_code: error.map(str::to_string),
        });
    }
    evaluation
}

// --- HTTP/2 transport -------------------------------------------------------
//
// massCode forces HTTP/2 through undici's allowH2 with ALPN verification:
// non-https targets fail HTTP2_HTTPS_REQUIRED and servers that don't
// negotiate h2 fail HTTP2_NOT_NEGOTIATED. ureq is HTTP/1.1-only, so forced-h2
// requests go through a hyper hop here instead; redirect and cookie handling
// stays shared with the HTTP/1.1 path.

struct H2HopResult {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

mod h2_insecure_verify {
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{DigitallySignedStruct, Error, SignatureScheme};

    #[derive(Debug)]
    pub struct NoVerify;

    impl ServerCertVerifier for NoVerify {
        fn verify_server_cert(
            &self,
            _end_entity: &CertificateDer<'_>,
            _intermediates: &[CertificateDer<'_>],
            _server_name: &ServerName<'_>,
            _ocsp_response: &[u8],
            _now: UnixTime,
        ) -> std::result::Result<ServerCertVerified, Error> {
            Ok(ServerCertVerified::assertion())
        }

        fn verify_tls12_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn verify_tls13_signature(
            &self,
            _message: &[u8],
            _cert: &CertificateDer<'_>,
            _dss: &DigitallySignedStruct,
        ) -> std::result::Result<HandshakeSignatureValid, Error> {
            Ok(HandshakeSignatureValid::assertion())
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            vec![
                SignatureScheme::ECDSA_NISTP256_SHA256,
                SignatureScheme::ECDSA_NISTP384_SHA384,
                SignatureScheme::ED25519,
                SignatureScheme::RSA_PSS_SHA256,
                SignatureScheme::RSA_PSS_SHA384,
                SignatureScheme::RSA_PSS_SHA512,
                SignatureScheme::RSA_PKCS1_SHA256,
                SignatureScheme::RSA_PKCS1_SHA384,
                SignatureScheme::RSA_PKCS1_SHA512,
            ]
        }
    }
}

fn execute_h2_hop(
    target: &str,
    method: &str,
    headers: &[(String, String)],
    body: &[u8],
    send_body: bool,
    insecure: bool,
    timeout_ms: u64,
) -> std::result::Result<H2HopResult, String> {
    let parsed = target.parse::<url::Url>().map_err(|error| format!("invalid URL: {error}"))?;
    if parsed.scheme() != "https" {
        return Err("HTTP2_HTTPS_REQUIRED".into());
    }
    let host = parsed.host_str().ok_or_else(|| "missing host".to_string())?.to_string();
    let port = parsed.port().unwrap_or(443);
    crate::install_crypto_provider();
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    if insecure {
        config
            .dangerous()
            .set_certificate_verifier(std::sync::Arc::new(h2_insecure_verify::NoVerify));
    }
    config.alpn_protocols = vec![b"h2".to_vec()];
    let connector = tokio_rustls::TlsConnector::from(std::sync::Arc::new(config));
    let server_name = rustls::pki_types::ServerName::try_from(host.clone())
        .map_err(|error| format!("invalid server name: {error}"))?
        .to_owned();
    let method = method.to_string();
    let headers = headers.to_vec();
    let body = body.to_vec();
    let authority = format!("{host}:{port}");

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("runtime: {error}"))?;
    runtime.block_on(async move {
        let connect = async {
            let tcp = tokio::net::TcpStream::connect(&authority)
                .await
                .map_err(|error| format!("connect failed: {error}"))?;
            let tls = connector
                .connect(server_name, tcp)
                .await
                .map_err(|error| format!("tls failed: {error}"))?;
            let (_, session) = tls.get_ref();
            if session.alpn_protocol() != Some(b"h2") {
                return Err("HTTP2_NOT_NEGOTIATED".to_string());
            }
            Ok::<_, String>(tls)
        };
        let tls = match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), connect).await {
            Ok(result) => result?,
            Err(_) => return Err("HTTP2_CONNECT_TIMEOUT".into()),
        };
        let io = hyper_util::rt::TokioIo::new(tls);
        let (mut sender, connection) = hyper::client::conn::http2::handshake(
            hyper_util::rt::TokioExecutor::new(),
            io,
        )
        .await
        .map_err(|error| format!("h2 handshake failed: {error}"))?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        let mut request = hyper::Request::builder()
            .method(method.as_str())
            .uri(target);
        for (key, value) in &headers {
            request = request.header(key, value);
        }
        let payload = if send_body { body } else { Vec::new() };
        let request = request
            .body(http_body_util::Full::new(bytes::Bytes::from(payload)))
            .map_err(|error| format!("request build failed: {error}"))?;
        let exchange = sender.send_request(request);
        let response = match tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), exchange).await {
            Ok(result) => result.map_err(|error| format!("h2 request failed: {error}"))?,
            Err(_) => return Err("HTTP2_RESPONSE_TIMEOUT".into()),
        };
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    value.to_str().unwrap_or_default().to_string(),
                )
            })
            .collect();
        let collected = match tokio::time::timeout(
            std::time::Duration::from_millis(timeout_ms),
            http_body_util::BodyExt::collect(response.into_body()),
        )
        .await
        {
            Ok(result) => result.map_err(|error| format!("h2 body failed: {error}"))?,
            Err(_) => return Err("HTTP2_BODY_TIMEOUT".into()),
        };
        Ok(H2HopResult {
            status,
            headers,
            body: collected.to_bytes().to_vec(),
        })
    })
}

/// test-only surface for the h2 hop error semantics
#[doc(hidden)]
pub fn http_h2_hop_for_test(
    target: &str,
    method: &str,
    headers: &[(String, String)],
    body: &[u8],
    send_body: bool,
    insecure: bool,
    timeout_ms: u64,
) -> std::result::Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    execute_h2_hop(target, method, headers, body, send_body, insecure, timeout_ms)
        .map(|result| (result.status, result.headers, result.body))
}

/// Serialize key-value rows to massCode's bulk-edit text format:
/// one `key:value` per line, disabled rows prefixed with `//`.
#[must_use]
pub fn serialize_bulk_entries(entries: &[HttpKeyValue]) -> String {
    entries
        .iter()
        .map(|entry| {
            format!(
                "{}{}:{}",
                if entry.enabled == Some(false) { "//" } else { "" },
                entry.key,
                entry.value
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Parse bulk-edit text back into rows, matching massCode's semantics:
/// lines starting with `//` are disabled, the first `:` separates key and
/// value, and existing entries are matched (exact key+value first, then by
/// key occurrence) so descriptions survive the round trip.
#[must_use]
pub fn parse_bulk_entries(text: &str, previous: &[HttpKeyValue]) -> Vec<HttpKeyValue> {
    let mut available: Vec<HttpKeyValue> = previous.to_vec();
    text.split('\n')
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let enabled = !line.starts_with("//");
            let content = if enabled { line } else { &line[2..] };
            let (key, value) = match content.find(':') {
                Some(separator) => (&content[..separator], &content[separator + 1..]),
                None => (content, ""),
            };
            let exact = available
                .iter()
                .position(|entry| entry.key == key && entry.value == value)
                .or_else(|| available.iter().position(|entry| entry.key == key));
            let mut entry = exact
                .map(|index| available.remove(index))
                .unwrap_or_default();
            entry.key = key.to_string();
            entry.value = value.to_string();
            entry.enabled = Some(enabled);
            entry
        })
        .collect()
}
