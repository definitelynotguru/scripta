//! HTTP collection importers. The initial implementation covers Postman
//! Collection v2.1 JSON while preserving massCode's Markdown Vault layout.

use base64::Engine;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;

use crate::error::{CoreError, Result};
use crate::http::{
    HttpAuth, HttpCollectionConfig, HttpFormDataEntry, HttpKeyValue, HttpRequestPatch, HttpVault,
};
use crate::model::Id;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportSummary {
    pub root_folder: Option<Id>,
    pub first_request: Option<Id>,
    pub collections: usize,
    pub folders: usize,
    pub requests: usize,
    pub environments: usize,
    pub warnings: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HttpImportKind {
    Postman,
    PostmanEnvironment,
    OpenApi,
    Bruno,
    Curl,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HttpImportEncoding {
    #[default]
    Text,
    Base64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportFile {
    pub name: String,
    pub content: String,
    pub encoding: HttpImportEncoding,
}

const HTTP_IMPORT_FILE_LIMIT: usize = 2 * 1024 * 1024;
const HTTP_IMPORT_TOTAL_LIMIT: usize = 16 * 1024 * 1024;
const HTTP_IMPORT_COUNT_LIMIT: usize = 1000;

/// Build a massCode-shaped import file from picked bytes. ZIP payloads use
/// base64 because that is what massCode's renderer sends to its main process.
#[must_use]
pub fn http_import_file_from_bytes(name: impl Into<String>, bytes: &[u8]) -> HttpImportFile {
    let name = name.into();
    if name.to_ascii_lowercase().ends_with(".zip") {
        HttpImportFile {
            name,
            content: base64::engine::general_purpose::STANDARD.encode(bytes),
            encoding: HttpImportEncoding::Base64,
        }
    } else {
        HttpImportFile {
            name,
            content: String::from_utf8_lossy(bytes).into_owned(),
            encoding: HttpImportEncoding::Text,
        }
    }
}

fn validate_http_import_files(files: &[HttpImportFile]) -> Result<()> {
    if files.len() > HTTP_IMPORT_COUNT_LIMIT {
        return Err(CoreError::InvalidInput("HTTP import file limit exceeded"));
    }
    let mut total = 0_usize;
    for file in files {
        let size = file.content.len();
        total += size;
        let limit = if file.name.to_ascii_lowercase().ends_with(".zip") {
            HTTP_IMPORT_TOTAL_LIMIT
        } else {
            HTTP_IMPORT_FILE_LIMIT
        };
        if size > limit || total > HTTP_IMPORT_TOTAL_LIMIT {
            return Err(CoreError::InvalidInput("HTTP import file limit exceeded"));
        }
    }
    Ok(())
}

fn expand_http_import_files(files: &[HttpImportFile]) -> Result<Vec<HttpImportFile>> {
    validate_http_import_files(files)?;
    let mut expanded = Vec::new();
    let mut unpacked_size = 0_usize;
    for file in files {
        if !file.name.to_ascii_lowercase().ends_with(".zip") {
            expanded.push(file.clone());
            continue;
        }
        let bytes = match file.encoding {
            HttpImportEncoding::Base64 => base64::engine::general_purpose::STANDARD
                .decode(file.content.as_bytes())
                .map_err(|_| CoreError::InvalidInput("invalid HTTP import archive"))?,
            HttpImportEncoding::Text => file.content.as_bytes().to_vec(),
        };
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
            .map_err(|_| CoreError::InvalidInput("invalid HTTP import archive"))?;
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|_| CoreError::InvalidInput("invalid HTTP import archive"))?;
            if entry.is_dir() {
                continue;
            }
            let path = entry.name().replace('\\', "/");
            let lower = path.to_ascii_lowercase();
            if !(lower.ends_with(".json") || lower.ends_with(".yaml") || lower.ends_with(".yml")) {
                continue;
            }
            if expanded.len() >= HTTP_IMPORT_COUNT_LIMIT {
                return Err(CoreError::InvalidInput("HTTP import file limit exceeded"));
            }
            let mut bytes = Vec::new();
            entry
                .read_to_end(&mut bytes)
                .map_err(|_| CoreError::InvalidInput("invalid HTTP import archive"))?;
            unpacked_size += bytes.len();
            if bytes.len() > HTTP_IMPORT_FILE_LIMIT || unpacked_size > HTTP_IMPORT_TOTAL_LIMIT {
                return Err(CoreError::InvalidInput("invalid HTTP import archive"));
            }
            expanded.push(HttpImportFile {
                name: format!("{}/{}", file.name, path),
                content: String::from_utf8_lossy(&bytes).into_owned(),
                encoding: HttpImportEncoding::Text,
            });
        }
    }
    Ok(expanded)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportPreviewRequest {
    pub collection: String,
    pub name: String,
    pub assertions: usize,
    pub scripts: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportPreviewCollection {
    pub name: String,
    pub folders: usize,
    pub requests: usize,
    pub runtime: Vec<HttpImportPreviewRequest>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportPreviewEnvironment {
    pub name: String,
    pub variables: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportPreview {
    pub collections: Vec<HttpImportPreviewCollection>,
    pub environments: Vec<HttpImportPreviewEnvironment>,
    pub warnings: Vec<String>,
}

/// Apply one supported import document to a vault.
///
/// # Errors
/// Returns parser or vault persistence errors from the selected importer.
pub fn apply_http_import(
    vault: &mut HttpVault,
    kind: HttpImportKind,
    source: &str,
) -> Result<HttpImportSummary> {
    match kind {
        HttpImportKind::Postman => import_postman_collection(vault, source),
        HttpImportKind::PostmanEnvironment => import_postman_environment(vault, source),
        HttpImportKind::OpenApi => import_openapi_document(vault, source),
        HttpImportKind::Bruno => import_bruno_opencollection(vault, source),
        HttpImportKind::Curl => import_curl_document(vault, source),
    }
}

/// Import cURL command text as a flat collection, upstream's parseCurlText + persist
/// pipeline: one root folder named after the single host (or `cURL Import`), with
/// each parsed command becoming one request carrying method/url/query/headers/body/auth.
///
/// # Errors
/// Returns `CoreError::Parse` with upstream's exact error keys for empty/non-cURL
/// input, or vault persistence errors.
pub fn import_curl_document(vault: &mut HttpVault, source: &str) -> Result<HttpImportSummary> {
    let parsed = crate::curl_import::parse_curl_command_list(source, "cURL")
        .map_err(crate::error::CoreError::Parse)?;
    let mut summary = HttpImportSummary::default();
    let collection_name = crate::curl_import::derive_collection_name(&parsed.requests);
    let folder_name = unique_folder_name(vault, None, &collection_name);
    let folder_id = vault.create_folder(&folder_name, None)?;
    summary.root_folder = Some(folder_id);
    summary.collections = 1;
    summary.folders += 1;
    for request in &parsed.requests {
        let name = unique_request_name(vault, Some(folder_id), &request.name);
        let id = vault.create_request(&name, Some(folder_id))?;
        if summary.first_request.is_none() {
            summary.first_request = Some(id);
        }
        vault.update_request(
            id,
            crate::http::HttpRequestPatch {
                method: Some(request.method.clone()),
                url: Some(request.url.clone()),
                headers: Some(request.headers.clone()),
                query: Some(request.query.clone()),
                body_type: Some(request.body_type.clone()),
                body: Some(request.body.clone()),
                form_data: Some(request.form_data.clone()),
                auth: Some(request.auth.clone()),
                ..crate::http::HttpRequestPatch::default()
            },
        )?;
        summary.requests += 1;
    }
    for warning in &parsed.warnings {
        summary
            .warnings
            .push(format!("{}: {}", warning.source, warning.message));
    }
    Ok(summary)
}

fn preview_folder_descendants(
    folders: &[crate::http::HttpFolder],
    root: Id,
) -> BTreeSet<Id> {
    let mut descendants = BTreeSet::from([root]);
    let mut index = 0;
    let mut ordered = vec![root];
    while index < ordered.len() {
        let current = ordered[index];
        for folder in folders.iter().filter(|folder| folder.parent_id == Some(current)) {
            if descendants.insert(folder.id) {
                ordered.push(folder.id);
            }
        }
        index += 1;
    }
    descendants
}

fn summarize_import_preview(vault: &HttpVault, warnings: Vec<String>) -> HttpImportPreview {
    let folders = vault.folders();
    let requests = vault.requests();
    let mut collections = Vec::new();
    for root_folder in folders.iter().filter(|folder| folder.parent_id.is_none()) {
        let descendants = preview_folder_descendants(folders, root_folder.id);
        let collection_requests = requests
            .iter()
            .filter(|request| {
                request
                    .folder_id
                    .is_some_and(|folder| descendants.contains(&folder))
            })
            .collect::<Vec<_>>();
        let runtime = collection_requests
            .iter()
            .filter(|request| request.runtime.is_some())
            .map(|request| {
                let (_, assertions) =
                    crate::http::read_http_runtime_rules(request.runtime.as_ref());
                let (pre_request, post_response) =
                    crate::http::read_http_runtime_scripts(request.runtime.as_ref());
                let scripts = if pre_request.contains("IMPORT_REQUIRES_ADAPTATION")
                    || post_response.contains("IMPORT_REQUIRES_ADAPTATION")
                {
                    "blocked"
                } else if pre_request.trim().is_empty() && post_response.trim().is_empty() {
                    "none"
                } else {
                    "converted"
                };
                HttpImportPreviewRequest {
                    collection: root_folder.name.clone(),
                    name: request.name.clone(),
                    assertions: assertions.len(),
                    scripts: scripts.into(),
                }
            })
            .collect::<Vec<_>>();
        collections.push(HttpImportPreviewCollection {
            name: root_folder.name.clone(),
            folders: descendants.len().saturating_sub(1),
            requests: collection_requests.len(),
            runtime,
        });
    }
    HttpImportPreview {
        collections,
        environments: vault
            .environments()
            .iter()
            .map(|environment| HttpImportPreviewEnvironment {
                name: environment.name.clone(),
                variables: environment.variables.len(),
            })
            .collect(),
        warnings,
    }
}

fn yaml_mapping(source: &str) -> Option<serde_yaml::Mapping> {
    match serde_yaml::from_str::<serde_yaml::Value>(source).ok()? {
        serde_yaml::Value::Mapping(mapping) => Some(mapping),
        _ => None,
    }
}

fn yaml_text(mapping: &serde_yaml::Mapping, key: &str) -> String {
    mapping
        .get(serde_yaml::Value::String(key.into()))
        .and_then(serde_yaml::Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn yaml_value<'a>(mapping: &'a serde_yaml::Mapping, key: &str) -> Option<&'a serde_yaml::Value> {
    mapping.get(serde_yaml::Value::String(key.into()))
}

/// Detect a supported single-file HTTP import document.
#[must_use]
pub fn detect_http_import_kind(name: &str, source: &str) -> Option<HttpImportKind> {
    let lower = name.to_ascii_lowercase();
    if (lower.ends_with(".curl") || lower.ends_with(".sh") || lower.ends_with(".txt"))
        && crate::curl_import::looks_like_curl_command(source)
    {
        return Some(HttpImportKind::Curl);
    }
    if !(lower.ends_with(".json") || lower.ends_with(".yaml") || lower.ends_with(".yml")) {
        return None;
    }
    let mapping = yaml_mapping(source)?;
    let info = yaml_value(&mapping, "info").and_then(serde_yaml::Value::as_mapping);
    let schema = info.map(|info| yaml_text(info, "schema")).unwrap_or_default();
    if schema.to_ascii_lowercase().contains("postman")
        && yaml_value(&mapping, "item").is_some_and(serde_yaml::Value::is_sequence)
    {
        return Some(HttpImportKind::Postman);
    }
    if lower.ends_with(".json")
        && yaml_value(&mapping, "values").is_some_and(serde_yaml::Value::is_sequence)
        && !yaml_value(&mapping, "item").is_some_and(serde_yaml::Value::is_sequence)
    {
        return Some(HttpImportKind::PostmanEnvironment);
    }
    if yaml_value(&mapping, "opencollection").is_some() {
        return Some(HttpImportKind::Bruno);
    }
    if yaml_value(&mapping, "paths").is_some()
        && (yaml_value(&mapping, "openapi").is_some() || yaml_value(&mapping, "swagger").is_some())
    {
        return Some(HttpImportKind::OpenApi);
    }
    None
}

fn import_warning(error: &CoreError) -> bool {
    matches!(error, CoreError::Parse(_) | CoreError::InvalidInput(_))
}

fn merge_import_summary(target: &mut HttpImportSummary, summary: HttpImportSummary) {
    if target.root_folder.is_none() {
        target.root_folder = summary.root_folder;
    }
    if target.first_request.is_none() {
        target.first_request = summary.first_request;
    }
    target.collections += summary.collections;
    target.folders += summary.folders;
    target.requests += summary.requests;
    target.environments += summary.environments;
    target.warnings.extend(summary.warnings);
}

/// Apply supported files with massCode-style format auto-detection.
///
/// Unsupported or malformed documents become warnings; filesystem and vault
/// persistence failures remain hard errors.
///
/// # Errors
/// Returns vault persistence errors.
pub fn apply_http_import_files(
    vault: &mut HttpVault,
    files: &[HttpImportFile],
) -> Result<HttpImportSummary> {
    let files = expand_http_import_files(files)?;
    let mut combined = HttpImportSummary::default();
    let mut handled = vec![false; files.len()];

    for root_index in 0..files.len() {
        if !is_opencollection_root_file(&files[root_index].name) {
            continue;
        }
        let Ok(root_raw) = parse_import_yaml_file(&files[root_index]) else {
            combined.warnings.push(format!(
                "{}: invalid OpenCollection YAML skipped",
                files[root_index].name
            ));
            handled[root_index] = true;
            continue;
        };
        if root_raw.get("items").is_some_and(Value::is_array) {
            continue;
        }
        match import_bruno_directory(vault, &files, root_index) {
            Ok((summary, indexes)) => {
                for index in indexes {
                    handled[index] = true;
                }
                merge_import_summary(&mut combined, summary);
            }
            Err(error) if import_warning(&error) => {
                handled[root_index] = true;
                combined
                    .warnings
                    .push(format!("{}: {error}", files[root_index].name));
            }
            Err(error) => return Err(error),
        }
    }

    for (index, file) in files.iter().enumerate() {
        if handled[index] {
            continue;
        }
        let Some(kind) = detect_http_import_kind(&file.name, &file.content) else {
            combined
                .warnings
                .push(format!("{}: Unsupported import file skipped", file.name));
            continue;
        };
        match apply_http_import(vault, kind, &file.content) {
            Ok(summary) => merge_import_summary(&mut combined, summary),
            Err(error) if import_warning(&error) => combined
                .warnings
                .push(format!("{}: {error}", file.name)),
            Err(error) => return Err(error),
        }
    }
    Ok(combined)
}

/// Preview supported files in one temporary vault without writing to the user's vault.
///
/// # Errors
/// Returns temporary-vault persistence errors.
pub fn preview_http_import_files(files: &[HttpImportFile]) -> Result<HttpImportPreview> {
    let root = std::env::temp_dir().join(format!(
        "scripta-import-preview-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&root).map_err(|error| CoreError::io(&root, error))?;
    let result = (|| {
        let mut vault = HttpVault::open(&root)?;
        let summary = apply_http_import_files(&mut vault, files)?;
        Ok(summarize_import_preview(&vault, summary.warnings))
    })();
    let _ = fs::remove_dir_all(&root);
    result
}

/// Parse an import document in a temporary vault and return massCode-shaped
/// collection/environment counts without writing to the user's vault.
///
/// # Errors
/// Returns parser or temporary-vault errors from the selected importer.
pub fn preview_http_import(kind: HttpImportKind, source: &str) -> Result<HttpImportPreview> {
    let root = std::env::temp_dir().join(format!(
        "scripta-import-preview-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(&root).map_err(|error| CoreError::io(&root, error))?;
    let result = (|| {
        let mut vault = HttpVault::open(&root)?;
        let summary = apply_http_import(&mut vault, kind, source)?;
        Ok(summarize_import_preview(&vault, summary.warnings))
    })();
    let _ = fs::remove_dir_all(&root);
    result
}

fn object(value: Option<&Value>) -> Option<&serde_json::Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn description(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Object(value)) => text(value.get("content")),
        _ => String::new(),
    }
}

fn entries(value: Option<&Value>) -> Vec<HttpKeyValue> {
    value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_object)
                .map(|entry| HttpKeyValue {
                    key: text(entry.get("key")),
                    value: text(entry.get("value")),
                    description: match description(entry.get("description")) {
                        value if value.is_empty() => None,
                        value => Some(value),
                    },
                    enabled: (entry.get("disabled").and_then(Value::as_bool) == Some(true)
                        || entry.get("enabled").and_then(Value::as_bool) == Some(false))
                    .then_some(false),
                })
                .filter(|entry| !entry.key.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn auth_key_value(values: Option<&Value>, wanted: &str) -> Option<String> {
    values.and_then(Value::as_array).and_then(|entries| {
        entries
            .iter()
            .filter_map(Value::as_object)
            .find_map(|entry| {
                (entry.get("key").and_then(Value::as_str) == Some(wanted))
                    .then(|| text(entry.get("value")))
            })
    })
}

fn parse_auth(value: Option<&Value>, warnings: &mut Vec<String>, source: &str) -> HttpAuth {
    let Some(auth) = object(value) else {
        return HttpAuth::default();
    };
    match text(auth.get("type")).to_ascii_lowercase().as_str() {
        "" | "noauth" | "none" => HttpAuth::default(),
        "inherit" => HttpAuth {
            kind: "inherit".into(),
            ..HttpAuth::default()
        },
        "bearer" => HttpAuth {
            kind: "bearer".into(),
            token: Some(auth_key_value(auth.get("bearer"), "token").unwrap_or_default()),
            ..HttpAuth::default()
        },
        "basic" => HttpAuth {
            kind: "basic".into(),
            username: Some(auth_key_value(auth.get("basic"), "username").unwrap_or_default()),
            password: Some(auth_key_value(auth.get("basic"), "password").unwrap_or_default()),
            ..HttpAuth::default()
        },
        "apikey" => HttpAuth {
            kind: "apikey".into(),
            key: Some(auth_key_value(auth.get("apikey"), "key").unwrap_or_default()),
            value: Some(auth_key_value(auth.get("apikey"), "value").unwrap_or_default()),
            location: Some(
                if auth_key_value(auth.get("apikey"), "in").as_deref() == Some("query") {
                    "query"
                } else {
                    "header"
                }
                .into(),
            ),
            ..HttpAuth::default()
        },
        unsupported => {
            warnings.push(format!(
                "{source}: unsupported auth type {unsupported} skipped"
            ));
            HttpAuth::default()
        }
    }
}

fn split_url(raw: &str) -> (String, Vec<HttpKeyValue>) {
    let Some((base, query)) = raw.split_once('?') else {
        return (raw.to_string(), Vec::new());
    };
    let query = query
        .split('&')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            HttpKeyValue {
                key: key.into(),
                value: value.into(),
                ..HttpKeyValue::default()
            }
        })
        .collect();
    (base.to_string(), query)
}

fn parse_url(value: Option<&Value>) -> (String, Vec<HttpKeyValue>) {
    match value {
        Some(Value::String(raw)) => split_url(raw),
        Some(Value::Object(url)) => {
            let (base, fallback_query) = split_url(&text(url.get("raw")));
            let query = entries(url.get("query"));
            (
                base,
                if query.is_empty() {
                    fallback_query
                } else {
                    query
                },
            )
        }
        _ => (String::new(), Vec::new()),
    }
}

fn form_entries(value: Option<&Value>, files: bool) -> Vec<HttpFormDataEntry> {
    value
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(Value::as_object)
                .map(|entry| {
                    let kind = entry.get("type").and_then(Value::as_str).unwrap_or("text");
                    let value = if kind == "file" {
                        match entry.get("src") {
                            Some(Value::String(path)) => path.clone(),
                            Some(Value::Array(paths)) => paths
                                .first()
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            _ => text(entry.get("value")),
                        }
                    } else {
                        text(entry.get("value"))
                    };
                    HttpFormDataEntry {
                        key: text(entry.get("key")),
                        value,
                        kind: (files || kind == "file").then(|| kind.to_string()),
                        description: match description(entry.get("description")) {
                            value if value.is_empty() => None,
                            value => Some(value),
                        },
                        enabled: (entry.get("disabled").and_then(Value::as_bool) == Some(true)
                            || entry.get("enabled").and_then(Value::as_bool) == Some(false))
                        .then_some(false),
                    }
                })
                .filter(|entry| !entry.key.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn parse_body(
    value: Option<&Value>,
    warnings: &mut Vec<String>,
    source: &str,
) -> (String, Option<String>, Vec<HttpFormDataEntry>) {
    let Some(body) = object(value) else {
        return ("none".into(), None, Vec::new());
    };
    match text(body.get("mode")).as_str() {
        "" | "none" => ("none".into(), None, Vec::new()),
        "raw" => {
            let is_json = body
                .get("options")
                .and_then(Value::as_object)
                .and_then(|options| options.get("raw"))
                .and_then(Value::as_object)
                .and_then(|raw| raw.get("language"))
                .and_then(Value::as_str)
                == Some("json");
            (
                if is_json { "json" } else { "text" }.into(),
                Some(text(body.get("raw"))),
                Vec::new(),
            )
        }
        "urlencoded" => (
            "form-urlencoded".into(),
            None,
            form_entries(body.get("urlencoded"), false),
        ),
        "formdata" => (
            "multipart".into(),
            None,
            form_entries(body.get("formdata"), true),
        ),
        "graphql" => {
            let graphql = body.get("graphql").cloned().unwrap_or(Value::Null);
            (
                "graphql".into(),
                Some(serde_json::to_string_pretty(&graphql).unwrap_or_default()),
                Vec::new(),
            )
        }
        "file" => (
            "binary".into(),
            object(body.get("file")).map(|file| text(file.get("src"))),
            Vec::new(),
        ),
        unsupported => {
            warnings.push(format!(
                "{source}: unsupported body mode {unsupported} skipped"
            ));
            ("none".into(), None, Vec::new())
        }
    }
}

/// upstream `normalizeImportName` verbatim: invalid/control chars become `-`,
/// leading dots and trailing dots/spaces are stripped, empty falls back, and
/// Windows reserved names gain an ` item` suffix.
fn normalize_import_name(value: &str, fallback: &str) -> String {
    let mut name: String = value
        .trim()
        .chars()
        .map(|char| {
            if matches!(char, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
                || (char as u32) <= 0x1F
            {
                '-'
            } else {
                char
            }
        })
        .collect();
    while name.starts_with('.') {
        name = name.trim_start_matches('.').to_string();
    }
    while name.ends_with('.') || name.ends_with(' ') {
        name = name.trim_end_matches(['.', ' ']).to_string();
    }
    let name = name.trim().to_string();
    if name.is_empty() || name == "." || name == ".." {
        return fallback.to_string();
    }
    if crate::entry_name::is_windows_reserved(&name) {
        return format!("{name} item");
    }
    name
}

fn unique_folder_name(vault: &HttpVault, parent: Option<Id>, base: &str) -> String {
    let base = normalize_import_name(base, "Imported");
    let mut name = base.clone();
    for suffix in 1.. {
        if !vault
            .folders()
            .iter()
            .any(|folder| folder.parent_id == parent && folder.name.eq_ignore_ascii_case(&name))
        {
            return name;
        }
        name = format!("{base} {suffix}");
    }
    unreachable!()
}

fn unique_request_name(vault: &HttpVault, parent: Option<Id>, base: &str) -> String {
    let base = normalize_import_name(base, "Imported request");
    let mut name = base.clone();
    for suffix in 1.. {
        if !vault
            .requests()
            .iter()
            .any(|request| request.folder_id == parent && request.name.eq_ignore_ascii_case(&name))
        {
            return name;
        }
        name = format!("{base} {suffix}");
    }
    unreachable!()
}

fn import_items(
    vault: &mut HttpVault,
    items: &[Value],
    folder_id: Id,
    collection_has_auth: bool,
    summary: &mut HttpImportSummary,
) -> Result<()> {
    for item in items.iter().filter_map(Value::as_object) {
        let name = text(item.get("name"));
        let name = if name.trim().is_empty() {
            "Imported"
        } else {
            name.trim()
        };
        if let Some(children) = item.get("item").and_then(Value::as_array) {
            let child_name = unique_folder_name(vault, Some(folder_id), name);
            let child_id = vault.create_folder(&child_name, Some(folder_id))?;
            summary.folders += 1;
            import_items(vault, children, child_id, collection_has_auth, summary)?;
            continue;
        }
        let Some(request) = object(item.get("request")) else {
            continue;
        };
        let request_name = unique_request_name(vault, Some(folder_id), name);
        let id = vault.create_request(&request_name, Some(folder_id))?;
        if summary.first_request.is_none() {
            summary.first_request = Some(id);
        }
        let source = format!("request {request_name}");
        let (url, query) = parse_url(request.get("url"));
        let headers = entries(request.get("header"));
        let mut auth = parse_auth(request.get("auth"), &mut summary.warnings, &source);
        if auth.kind == "none" && collection_has_auth {
            auth.kind = "inherit".into();
        }
        if auth.kind != "none"
            && auth.kind != "apikey"
            && headers.iter().any(|header| {
                header.enabled != Some(false) && header.key.eq_ignore_ascii_case("authorization")
            })
        {
            summary.warnings.push(format!(
                "{source}: Authorization header kept; imported auth helper skipped"
            ));
            auth = HttpAuth::default();
        }
        let (body_type, body, form_data) =
            parse_body(request.get("body"), &mut summary.warnings, &source);
        if object(item.get("event")).is_some() || object(request.get("event")).is_some() {
            summary.warnings.push(format!(
                "{source}: Postman scripts require adaptation and were not imported"
            ));
        }
        vault.update_request(
            id,
            HttpRequestPatch {
                method: Some(
                    match text(request.get("method")).to_ascii_uppercase().as_str() {
                        "" => "GET".into(),
                        method => method.into(),
                    },
                ),
                url: Some(url),
                headers: Some(headers),
                query: Some(query),
                body_type: Some(body_type),
                body: Some(body),
                form_data: Some(form_data),
                auth: Some(auth),
                description: Some(description(item.get("description"))),
                ..HttpRequestPatch::default()
            },
        )?;
        summary.requests += 1;
    }
    Ok(())
}


fn import_path_dirname(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(directory, _)| directory)
}

fn import_path_basename(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.strip_suffix(".yaml")
        .or_else(|| name.strip_suffix(".yml"))
        .or_else(|| name.strip_suffix(".json"))
        .unwrap_or(name)
}

fn is_yaml_import_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".yaml") || lower.ends_with(".yml")
}

fn is_opencollection_root_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with("/opencollection.yml")
        || lower.ends_with("/opencollection.yaml")
        || lower == "opencollection.yml"
        || lower == "opencollection.yaml"
}

fn import_path_inside(path: &str, root_dir: &str) -> bool {
    if root_dir.is_empty() {
        return true;
    }
    path.starts_with(&format!("{root_dir}/"))
}

fn strip_import_root(path: &str, root_dir: &str) -> String {
    if !root_dir.is_empty() && path.starts_with(&format!("{root_dir}/")) {
        path[root_dir.len() + 1..].to_string()
    } else {
        path.to_string()
    }
}

#[derive(Default)]
struct OpenCollectionTreeNode {
    meta: Option<Value>,
    children: BTreeMap<String, OpenCollectionTreeNode>,
    requests: Vec<(String, Value)>,
}

fn opencollection_node_at<'a>(
    node: &'a mut OpenCollectionTreeNode,
    segments: &[String],
) -> &'a mut OpenCollectionTreeNode {
    let mut current = node;
    for segment in segments {
        current = current.children.entry(segment.clone()).or_default();
    }
    current
}

fn opencollection_folder_item(
    segment: &str,
    node: &OpenCollectionTreeNode,
    items: Vec<Value>,
) -> Value {
    let mut item = node.meta.clone().unwrap_or_else(|| {
        serde_json::json!({
            "info": {
                "name": segment,
                "type": "folder",
            }
        })
    });
    if !item.is_object() {
        item = serde_json::json!({
            "info": {
                "name": segment,
                "type": "folder",
            }
        });
    }
    let object = item.as_object_mut().expect("folder item object");
    let info = object
        .entry("info".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !info.is_object() {
        *info = serde_json::json!({});
    }
    let info = info.as_object_mut().expect("folder info object");
    info.entry("name".to_string())
        .or_insert_with(|| Value::String(segment.to_string()));
    info.entry("type".to_string())
        .or_insert_with(|| Value::String("folder".into()));
    object.insert("items".into(), Value::Array(items));
    item
}

fn build_opencollection_items(node: &OpenCollectionTreeNode) -> Vec<Value> {
    let mut items = Vec::new();
    for (segment, child) in &node.children {
        let child_items = build_opencollection_items(child);
        items.push(opencollection_folder_item(segment, child, child_items));
    }
    let mut requests = node.requests.clone();
    requests.sort_by(|left, right| left.0.cmp(&right.0));
    items.extend(requests.into_iter().map(|(_, request)| request));
    items
}

fn parse_import_yaml_file(file: &HttpImportFile) -> Result<Value> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(&file.content)
        .map_err(|error| CoreError::Parse(format!("invalid YAML in {}: {error}", file.name)))?;
    serde_json::to_value(yaml)
        .map_err(|error| CoreError::Parse(format!("invalid YAML structure in {}: {error}", file.name)))
}

fn opencollection_environment(
    file: &HttpImportFile,
    raw: &Value,
    relative: &str,
) -> Option<(String, BTreeMap<String, String>)> {
    if !relative
        .replace('\\', "/")
        .starts_with("environments/")
    {
        return None;
    }
    let variables = match raw.get("variables").or_else(|| raw.get("vars")) {
        Some(Value::Object(mapping)) => mapping
            .iter()
            .map(|(key, value)| {
                (
                    key.clone(),
                    value
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| value.as_i64().map(|value| value.to_string()))
                        .or_else(|| value.as_bool().map(|value| value.to_string()))
                        .unwrap_or_default(),
                )
            })
            .collect(),
        Some(Value::Array(entries)) => entries
            .iter()
            .filter_map(Value::as_object)
            .filter(|entry| entry.get("disabled").and_then(Value::as_bool) != Some(true))
            .filter_map(|entry| {
                let key = entry
                    .get("name")
                    .or_else(|| entry.get("key"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if key.is_empty() {
                    None
                } else {
                    Some((
                        key.to_string(),
                        entry
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    ))
                }
            })
            .collect(),
        _ => BTreeMap::new(),
    };
    let name = raw
        .get("info")
        .and_then(Value::as_object)
        .and_then(|info| info.get("name"))
        .or_else(|| raw.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| import_path_basename(&file.name))
        .to_string();
    Some((name, variables))
}

fn import_bruno_directory(
    vault: &mut HttpVault,
    files: &[HttpImportFile],
    root_index: usize,
) -> Result<(HttpImportSummary, Vec<usize>)> {
    let root_file = &files[root_index];
    let root_dir = import_path_dirname(&root_file.name).to_string();
    let root_raw = parse_import_yaml_file(root_file)?;
    let mut tree = OpenCollectionTreeNode::default();
    let mut environments = Vec::new();
    let mut handled = vec![root_index];
    let mut warnings = Vec::new();

    for (index, file) in files.iter().enumerate() {
        if index == root_index || !is_yaml_import_file(&file.name) {
            continue;
        }
        if !import_path_inside(&file.name, &root_dir) {
            continue;
        }
        let relative = strip_import_root(&file.name, &root_dir).replace('\\', "/");
        if relative.is_empty() {
            continue;
        }
        handled.push(index);
        let raw = match parse_import_yaml_file(file) {
            Ok(raw) => raw,
            Err(error) => {
                warnings.push(error.to_string());
                continue;
            }
        };
        if let Some(environment) = opencollection_environment(file, &raw, &relative) {
            environments.push(environment);
            continue;
        }
        let info_type = raw
            .get("info")
            .and_then(Value::as_object)
            .and_then(|info| info.get("type"))
            .and_then(Value::as_str);
        let file_base = import_path_basename(&file.name).to_ascii_lowercase();
        let directory = import_path_dirname(&relative).replace('\\', "/");
        let segments = directory
            .split('/')
            .filter(|segment| !segment.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>();
        if file_base == "folder" || info_type == Some("folder") {
            opencollection_node_at(&mut tree, &segments).meta = Some(raw);
            continue;
        }
        if info_type == Some("http") && raw.get("http").is_some_and(Value::is_object) {
            opencollection_node_at(&mut tree, &segments)
                .requests
                .push((relative.clone(), raw));
        }
    }

    let mut synthesized = root_raw.clone();
    if !synthesized.is_object() {
        synthesized = serde_json::json!({});
    }
    let root_object = synthesized.as_object_mut().expect("root object");
    let info = root_object
        .entry("info".to_string())
        .or_insert_with(|| serde_json::json!({}));
    if !info.is_object() {
        *info = serde_json::json!({});
    }
    let info = info.as_object_mut().expect("root info object");
    info.entry("name".to_string()).or_insert_with(|| {
        let fallback = if root_dir.is_empty() {
            "Imported Bruno collection"
        } else {
            import_path_basename(&root_dir)
        };
        Value::String(fallback.to_string())
    });
    root_object.insert("items".into(), Value::Array(build_opencollection_items(&tree)));

    let serialized = serde_json::to_string(&synthesized)
        .map_err(|error| CoreError::Parse(format!("invalid OpenCollection directory: {error}")))?;
    let mut summary = import_bruno_opencollection(vault, &serialized)?;
    summary.warnings.extend(warnings);
    for (name, variables) in environments {
        import_environment_unique(vault, &name, variables)?;
        summary.environments += 1;
    }
    Ok((summary, handled))
}

fn import_environment_unique(
    vault: &mut HttpVault,
    base_name: &str,
    variables: std::collections::BTreeMap<String, String>,
) -> Result<Id> {
    let base_name = if base_name.trim().is_empty() {
        "Imported environment"
    } else {
        base_name.trim()
    };
    for suffix in 0..=10_000 {
        let candidate = if suffix == 0 {
            base_name.to_string()
        } else {
            format!("{base_name} {suffix}")
        };
        match vault.create_environment(&candidate, variables.clone()) {
            Ok(id) => return Ok(id),
            Err(CoreError::NameConflict(_)) => continue,
            Err(error) => return Err(error),
        }
    }
    Err(CoreError::NameConflict(
        "cannot generate unique environment name".into(),
    ))
}

fn import_postman_environment(vault: &mut HttpVault, source: &str) -> Result<HttpImportSummary> {
    let root: Value = serde_json::from_str(source)
        .map_err(|error| CoreError::Parse(format!("invalid Postman environment JSON: {error}")))?;
    let object = root
        .as_object()
        .ok_or_else(|| CoreError::Parse("Postman environment must be an object".into()))?;
    let values = object
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Parse("Postman environment values missing".into()))?;
    let mut variables = std::collections::BTreeMap::new();
    let mut warnings = Vec::new();
    for value in values {
        let Some(entry) = value.as_object() else {
            continue;
        };
        let key = entry.get("key").and_then(Value::as_str).unwrap_or_default();
        if key.is_empty() {
            continue;
        }
        if entry.get("disabled").and_then(Value::as_bool) == Some(true)
            || entry.get("enabled").and_then(Value::as_bool) == Some(false)
        {
            warnings.push(format!("Disabled variable \"{key}\" skipped"));
            continue;
        }
        variables.insert(
            key.to_string(),
            entry
                .get("value")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        );
    }
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("Imported environment");
    import_environment_unique(vault, name, variables)?;
    Ok(HttpImportSummary {
        environments: 1,
        warnings,
        ..HttpImportSummary::default()
    })
}

/// Import a Postman Collection v2.1 JSON document into the HTTP space.
///
/// # Errors
/// Returns an error for invalid JSON, a non-collection document, or Vault persistence failures.
pub fn import_postman_collection(vault: &mut HttpVault, source: &str) -> Result<HttpImportSummary> {
    let document: Value = serde_json::from_str(source)
        .map_err(|error| CoreError::Parse(format!("invalid Postman JSON: {error}")))?;
    let root = document
        .as_object()
        .ok_or_else(|| CoreError::Parse("Postman collection must be an object".into()))?;
    let info = object(root.get("info"))
        .ok_or_else(|| CoreError::Parse("Postman collection info missing".into()))?;
    let schema = text(info.get("schema")).to_ascii_lowercase();
    if !schema.contains("postman") {
        return Err(CoreError::Parse("not a Postman collection".into()));
    }
    let items = root
        .get("item")
        .and_then(Value::as_array)
        .ok_or_else(|| CoreError::Parse("Postman collection items missing".into()))?;
    let mut summary = HttpImportSummary::default();
    let collection_name = text(info.get("name"));
    let collection_name = if collection_name.trim().is_empty() {
        "Imported collection"
    } else {
        collection_name.trim()
    };
    let folder_name = unique_folder_name(vault, None, collection_name);
    let folder_id = vault.create_folder(&folder_name, None)?;
    summary.root_folder = Some(folder_id);
    summary.collections = 1;
    summary.folders += 1;
    let auth = parse_auth(root.get("auth"), &mut summary.warnings, "collection");
    let variables = entries(root.get("variable"));
    let config = HttpCollectionConfig {
        documentation: description(root.get("description").or(info.get("description"))),
        version: text(info.get("version")),
        variables,
        auth: auth.clone(),
        ..HttpCollectionConfig::default()
    };
    let config = serde_yaml::to_value(config)
        .map_err(|error| CoreError::Serialize(format!("collection config: {error}")))?;
    vault.update_folder(
        folder_id,
        crate::http::HttpFolderPatch {
            collection_config: Some(Some(config)),
            ..crate::http::HttpFolderPatch::default()
        },
    )?;
    import_items(vault, items, folder_id, auth.kind != "none", &mut summary)?;
    Ok(summary)
}

fn resolve_openapi_ref(root: &Value, value: &Value) -> Value {
    let mut current = value.clone();
    for _ in 0..8 {
        let Some(reference) = current.get("$ref").and_then(Value::as_str) else {
            return current;
        };
        let Some(path) = reference.strip_prefix("#/") else {
            return current;
        };
        let mut resolved = root.clone();
        for segment in path.split('/') {
            let key = segment.replace("~1", "/").replace("~0", "~");
            resolved = resolved.get(key).cloned().unwrap_or(Value::Null);
        }
        if resolved == Value::Null {
            return current;
        }
        current = resolved;
    }
    current
}

fn openapi_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(value)) => value.clone(),
        Some(Value::Number(value)) => value.to_string(),
        Some(Value::Bool(value)) => value.to_string(),
        _ => String::new(),
    }
}

fn openapi_template(value: &str) -> String {
    let mut output = String::new();
    let mut rest = value;
    while let Some(start) = rest.find('{') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.find('}') {
            output.push_str("{{");
            output.push_str(&after[..end]);
            output.push_str("}}");
            rest = &after[end + 1..];
        } else {
            output.push('{');
            rest = after;
        }
    }
    output.push_str(rest);
    output
}

fn openapi_sample(schema: &Value, root: &Value) -> Value {
    let schema = resolve_openapi_ref(root, schema);
    if let Some(example) = schema.get("example") {
        return example.clone();
    }
    if let Some(default) = schema.get("default") {
        return default.clone();
    }
    if let Some(first) = schema
        .get("enum")
        .and_then(Value::as_array)
        .and_then(|v| v.first())
    {
        return first.clone();
    }
    match schema.get("type").and_then(Value::as_str).unwrap_or("") {
        "object" => {
            let mut object = serde_json::Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (key, property) in properties {
                    object.insert(key.clone(), openapi_sample(property, root));
                }
            }
            Value::Object(object)
        }
        "array" => Value::Array(vec![openapi_sample(
            schema.get("items").unwrap_or(&Value::Null),
            root,
        )]),
        "integer" | "number" => Value::Number(0.into()),
        "boolean" => Value::Bool(false),
        _ if schema.get("properties").is_some() => {
            let mut object = serde_json::Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (key, property) in properties {
                    object.insert(key.clone(), openapi_sample(property, root));
                }
            }
            Value::Object(object)
        }
        _ => Value::String(String::new()),
    }
}

fn openapi_parameters(
    root: &Value,
    raw: Option<&Value>,
) -> (
    Vec<HttpKeyValue>,
    Vec<HttpKeyValue>,
    std::collections::BTreeMap<String, String>,
) {
    let mut headers = Vec::new();
    let mut query = Vec::new();
    let mut path_examples = std::collections::BTreeMap::new();
    for raw_parameter in raw.and_then(Value::as_array).into_iter().flatten() {
        let parameter = resolve_openapi_ref(root, raw_parameter);
        let Some(parameter) = parameter.as_object() else {
            continue;
        };
        let name = openapi_text(parameter.get("name"));
        if name.is_empty() {
            continue;
        }
        let value = if parameter.contains_key("example") {
            openapi_text(parameter.get("example"))
        } else {
            let schema = resolve_openapi_ref(root, parameter.get("schema").unwrap_or(&Value::Null));
            if let Some(schema) = schema.as_object() {
                openapi_text(schema.get("default").or_else(|| schema.get("example")))
            } else {
                String::new()
            }
        };
        let entry = HttpKeyValue {
            key: name.clone(),
            value: value.clone(),
            description: match openapi_text(parameter.get("description")) {
                value if value.is_empty() => None,
                value => Some(value),
            },
            ..HttpKeyValue::default()
        };
        match parameter.get("in").and_then(Value::as_str).unwrap_or("") {
            "query" => query.push(entry),
            "header" => headers.push(entry),
            "path" => {
                path_examples.insert(name, value);
            }
            _ => {}
        }
    }
    (headers, query, path_examples)
}

fn openapi_body(
    root: &Value,
    operation: &serde_json::Map<String, Value>,
) -> (String, Option<String>, Vec<HttpFormDataEntry>) {
    let request_body =
        resolve_openapi_ref(root, operation.get("requestBody").unwrap_or(&Value::Null));
    let Some(content) = request_body.get("content").and_then(Value::as_object) else {
        return ("none".into(), None, Vec::new());
    };
    let preferred = [
        "application/json",
        "application/x-www-form-urlencoded",
        "multipart/form-data",
        "text/plain",
    ];
    let (media_type, media) = preferred
        .iter()
        .find_map(|media_type| {
            content
                .get(*media_type)
                .and_then(Value::as_object)
                .map(|media| ((*media_type).to_string(), media.clone()))
        })
        .or_else(|| {
            content.iter().next().and_then(|(media_type, media)| {
                media
                    .as_object()
                    .map(|media| (media_type.clone(), media.clone()))
            })
        })
        .unwrap_or_else(|| (String::new(), serde_json::Map::new()));
    if media_type.is_empty() {
        return ("none".into(), None, Vec::new());
    }
    let value = media
        .get("example")
        .cloned()
        .unwrap_or_else(|| openapi_sample(media.get("schema").unwrap_or(&Value::Null), root));
    match media_type.as_str() {
        "application/json" => (
            "json".into(),
            Some(match value {
                Value::String(value) => value,
                value => serde_json::to_string_pretty(&value).unwrap_or_default(),
            }),
            Vec::new(),
        ),
        "application/x-www-form-urlencoded" => {
            let entries = value
                .as_object()
                .map(|object| {
                    object
                        .iter()
                        .map(|(key, value)| HttpFormDataEntry {
                            key: key.clone(),
                            value: openapi_text(Some(value)),
                            kind: None,
                            description: None,
                            enabled: None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            ("form-urlencoded".into(), None, entries)
        }
        "multipart/form-data" => {
            let entries = value
                .as_object()
                .map(|object| {
                    object
                        .iter()
                        .map(|(key, value)| HttpFormDataEntry {
                            key: key.clone(),
                            value: openapi_text(Some(value)),
                            kind: Some("text".into()),
                            description: None,
                            enabled: None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            ("multipart".into(), None, entries)
        }
        media if media.starts_with("text/") => {
            ("text".into(), Some(openapi_text(Some(&value))), Vec::new())
        }
        _ => (
            "text".into(),
            Some(match value {
                Value::String(value) => value,
                value => serde_json::to_string_pretty(&value).unwrap_or_default(),
            }),
            Vec::new(),
        ),
    }
}

/// Import one OpenAPI 2/3 JSON or YAML document into a massCode-compatible
/// collection. Schema examples become executable request examples and example
/// values are collected into an environment, matching upstream behavior.
///
/// # Errors
/// Returns an error for invalid documents or persistence failures.
pub fn import_openapi_document(vault: &mut HttpVault, source: &str) -> Result<HttpImportSummary> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(source)
        .map_err(|error| CoreError::Parse(format!("invalid OpenAPI YAML/JSON: {error}")))?;
    let root = serde_json::to_value(yaml)
        .map_err(|error| CoreError::Parse(format!("invalid OpenAPI structure: {error}")))?;
    let root_object = root
        .as_object()
        .ok_or_else(|| CoreError::Parse("OpenAPI document must be an object".into()))?;
    if root_object
        .get("paths")
        .and_then(Value::as_object)
        .is_none()
        || !(root_object.get("openapi").is_some() || root_object.get("swagger").is_some())
    {
        return Err(CoreError::Parse("not an OpenAPI/Swagger document".into()));
    }
    let info = root_object.get("info").and_then(Value::as_object);
    let title = info
        .and_then(|info| info.get("title"))
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .unwrap_or("Imported OpenAPI");
    let documentation = info
        .and_then(|info| info.get("description"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let root_name = unique_folder_name(vault, None, title);
    let root_folder = vault.create_folder(&root_name, None)?;
    let mut summary = HttpImportSummary {
        root_folder: Some(root_folder),
        collections: 1,
        folders: 1,
        ..HttpImportSummary::default()
    };
    let mut environment_variables = std::collections::BTreeMap::new();
    let mut tag_folders = std::collections::BTreeMap::<String, Id>::new();
    let server_url = root_object
        .get("servers")
        .and_then(Value::as_array)
        .and_then(|servers| servers.first())
        .and_then(|server| server.get("url"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            root_object.get("host").and_then(Value::as_str).map(|host| {
                let scheme = root_object
                    .get("schemes")
                    .and_then(Value::as_array)
                    .and_then(|schemes| schemes.first())
                    .and_then(Value::as_str)
                    .unwrap_or("https");
                let base = root_object
                    .get("basePath")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                format!("{scheme}://{host}{base}")
            })
        })
        .unwrap_or_default();
    let methods = ["get", "post", "put", "patch", "delete", "head", "options"];
    for (path, raw_path_item) in root_object
        .get("paths")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
    {
        let path_item = resolve_openapi_ref(&root, raw_path_item);
        let Some(path_item) = path_item.as_object() else {
            continue;
        };
        for method in methods {
            let Some(raw_operation) = path_item.get(method) else {
                continue;
            };
            let operation = resolve_openapi_ref(&root, raw_operation);
            let Some(operation) = operation.as_object() else {
                continue;
            };
            let folder = if let Some(tag) = operation
                .get("tags")
                .and_then(Value::as_array)
                .and_then(|tags| tags.first())
                .and_then(Value::as_str)
                .filter(|tag| !tag.trim().is_empty())
            {
                if let Some(folder) = tag_folders.get(tag) {
                    Some(*folder)
                } else {
                    let name = unique_folder_name(vault, Some(root_folder), tag);
                    let folder = vault.create_folder(&name, Some(root_folder))?;
                    tag_folders.insert(tag.to_string(), folder);
                    Some(folder)
                }
            } else {
                None
            };
            let parent = folder.unwrap_or(root_folder);
            let name = operation
                .get("summary")
                .or_else(|| operation.get("operationId"))
                .and_then(Value::as_str)
                .filter(|name| !name.trim().is_empty())
                .map(str::trim)
                .map(str::to_string)
                .unwrap_or_else(|| format!("{} {}", method.to_uppercase(), path));
            let name = unique_request_name(vault, Some(parent), &name);
            let request_id = vault.create_request(&name, Some(parent))?;
            if summary.first_request.is_none() {
                summary.first_request = Some(request_id);
            }
            let mut parameters_raw = Vec::new();
            if let Some(items) = path_item.get("parameters").and_then(Value::as_array) {
                parameters_raw.extend(items.iter().cloned());
            }
            if let Some(items) = operation.get("parameters").and_then(Value::as_array) {
                parameters_raw.extend(items.iter().cloned());
            }
            let (headers, mut query, path_examples) =
                openapi_parameters(&root, Some(&Value::Array(parameters_raw)));
            environment_variables.extend(path_examples);
            let server = operation
                .get("servers")
                .and_then(Value::as_array)
                .and_then(|servers| servers.first())
                .and_then(|server| server.get("url"))
                .and_then(Value::as_str)
                .or_else(|| {
                    path_item
                        .get("servers")
                        .and_then(Value::as_array)
                        .and_then(|servers| servers.first())
                        .and_then(|server| server.get("url"))
                        .and_then(Value::as_str)
                })
                .unwrap_or(server_url.as_str());
            let joined = if server.trim().is_empty() {
                openapi_template(path)
            } else {
                format!(
                    "{}/{}",
                    openapi_template(server).trim_end_matches('/'),
                    openapi_template(path).trim_start_matches('/')
                )
            };
            let (url, url_query) = split_url(&joined);
            for entry in url_query {
                if !query.iter().any(|existing| existing.key == entry.key) {
                    query.push(entry);
                }
            }
            let (body_type, body, form_data) = openapi_body(&root, operation);
            let security_schemes = root_object
                .get("components")
                .and_then(|components| components.get("securitySchemes"))
                .or_else(|| root_object.get("securityDefinitions"))
                .and_then(Value::as_object);
            let requirement = operation
                .get("security")
                .or_else(|| root_object.get("security"))
                .and_then(Value::as_array)
                .and_then(|requirements| requirements.first())
                .and_then(Value::as_object);
            let mut auth = HttpAuth::default();
            let mut security_headers = Vec::new();
            let mut security_query = Vec::new();
            if let (Some(requirement), Some(schemes)) = (requirement, security_schemes)
                && let Some(name) = requirement.keys().next()
                && let Some(scheme_value) = schemes.get(name)
            {
                let scheme = resolve_openapi_ref(&root, scheme_value);
                let scheme = scheme.as_object();
                let kind = scheme
                    .and_then(|scheme| scheme.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let mode = scheme
                    .and_then(|scheme| scheme.get("scheme"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if kind == "http" && mode == "bearer" {
                    environment_variables.insert(name.clone(), String::new());
                    auth = HttpAuth {
                        kind: "bearer".into(),
                        token: Some(format!("{{{{{name}}}}}")),
                        ..HttpAuth::default()
                    };
                } else if kind == "http" && mode == "basic" {
                    environment_variables.insert(format!("{name}Username"), String::new());
                    environment_variables.insert(format!("{name}Password"), String::new());
                    auth = HttpAuth {
                        kind: "basic".into(),
                        username: Some(format!("{{{{{name}Username}}}}")),
                        password: Some(format!("{{{{{name}Password}}}}")),
                        ..HttpAuth::default()
                    };
                } else if kind == "apiKey" {
                    environment_variables.insert(name.clone(), String::new());
                    if let (Some(key), Some(location)) = (
                        scheme
                            .and_then(|scheme| scheme.get("name"))
                            .and_then(Value::as_str),
                        scheme
                            .and_then(|scheme| scheme.get("in"))
                            .and_then(Value::as_str),
                    ) {
                        let entry = HttpKeyValue {
                            key: key.into(),
                            value: format!("{{{{{name}}}}}"),
                            ..HttpKeyValue::default()
                        };
                        if location == "query" {
                            security_query.push(entry);
                        } else {
                            security_headers.push(entry);
                        }
                    }
                } else if !kind.is_empty() {
                    summary.warnings.push(format!(
                        "{name}: unsupported security scheme {kind} skipped"
                    ));
                }
            }
            let mut headers = headers;
            headers.extend(security_headers);
            query.extend(security_query);
            vault.update_request(
                request_id,
                HttpRequestPatch {
                    method: Some(method.to_uppercase()),
                    url: Some(url),
                    headers: Some(headers),
                    query: Some(query),
                    body_type: Some(body_type),
                    body: Some(body),
                    form_data: Some(form_data),
                    auth: Some(auth),
                    description: Some(
                        operation
                            .get("description")
                            .or_else(|| operation.get("summary"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    ),
                    ..HttpRequestPatch::default()
                },
            )?;
            summary.requests += 1;
        }
    }
    summary.folders += tag_folders.len();
    vault.update_folder(
        root_folder,
        crate::http::HttpFolderPatch {
            collection_config: Some(Some(
                serde_yaml::to_value(HttpCollectionConfig {
                    documentation: documentation.into(),
                    version: info
                        .and_then(|info| info.get("version"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .into(),
                    ..HttpCollectionConfig::default()
                })
                .map_err(|error| CoreError::Parse(error.to_string()))?,
            )),
            ..crate::http::HttpFolderPatch::default()
        },
    )?;
    if !environment_variables.is_empty() {
        let environment_name = format!("{title} Examples");
        import_environment_unique(vault, &environment_name, environment_variables)?;
        summary.environments += 1;
    }
    if summary.requests == 0 {
        return Err(CoreError::Parse(
            "OpenAPI document has no importable operations".into(),
        ));
    }
    Ok(summary)
}

fn bruno_literal(value: Option<&Value>) -> Option<serde_json::Value> {
    match value {
        Some(Value::Bool(value)) => Some((*value).into()),
        Some(Value::Number(value)) => Some(serde_json::Value::Number(value.clone())),
        Some(Value::Null) => Some(serde_json::Value::Null),
        Some(Value::String(value)) => {
            let text = value.trim();
            if (text.starts_with('"') && text.ends_with('"'))
                || (text.starts_with('\'') && text.ends_with('\''))
            {
                return Some(text[1..text.len() - 1].into());
            }
            match text {
                "true" => return Some(true.into()),
                "false" => return Some(false.into()),
                "null" => return Some(serde_json::Value::Null),
                "undefined" => return None,
                _ => {}
            }
            if let Ok(number) = text.parse::<i64>() {
                return Some(number.into());
            }
            if let Ok(number) = text.parse::<f64>() {
                return Some(number.into());
            }
            (!text.is_empty() && !text.contains("{{") && !text.contains("${")).then(|| text.into())
        }
        _ => None,
    }
}

fn bruno_source_path(expression: &str) -> Option<(String, Option<String>)> {
    let expression = expression.trim();
    if expression == "res.status" {
        return Some(("status".into(), None));
    }
    if expression == "res.responseTime" {
        return Some(("durationMs".into(), None));
    }
    if let Some(path) = expression.strip_prefix("res.body.") {
        if path.split('.').all(|part| {
            !part.is_empty() && !matches!(part, "__proto__" | "constructor" | "prototype")
        }) {
            let pointer = path
                .split('.')
                .map(|part| format!("/{}", part.replace('~', "~0").replace('/', "~1")))
                .collect::<String>();
            return Some(("json".into(), Some(pointer)));
        }
    }
    if expression == "res.body" {
        return Some(("json".into(), Some(String::new())));
    }
    if let Some(header) = expression.strip_prefix("res.headers.") {
        if !header.is_empty() && !header.contains('.') {
            return Some(("header".into(), Some(header.into())));
        }
    }
    None
}

fn bruno_assertions(
    runtime: Option<&Value>,
    source: &str,
    warnings: &mut Vec<String>,
) -> Vec<crate::http::HttpRuntimeAssertion> {
    let Some(assertions) = runtime
        .and_then(|runtime| runtime.get("assertions"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut output = Vec::new();
    for (index, raw) in assertions.iter().enumerate() {
        let Some(entry) = raw.as_object() else {
            warnings.push(format!(
                "{source}: unsupported assertion {} skipped",
                index + 1
            ));
            continue;
        };
        if entry.get("disabled").and_then(Value::as_bool) == Some(true) {
            warnings.push(format!(
                "{source}: disabled assertion {} skipped",
                index + 1
            ));
            continue;
        }
        let expression = entry
            .get("expression")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let operator = entry
            .get("operator")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let valid_operator = matches!(
            operator,
            "eq" | "neq"
                | "gt"
                | "gte"
                | "lt"
                | "lte"
                | "isString"
                | "isNumber"
                | "isBoolean"
                | "isArray"
                | "isNull"
        );
        let Some((source_name, path)) = bruno_source_path(expression) else {
            warnings.push(format!(
                "{source}: unsupported assertion expression {expression} skipped"
            ));
            continue;
        };
        if !valid_operator {
            warnings.push(format!(
                "{source}: unsupported assertion operator {operator} skipped"
            ));
            continue;
        }
        let needs_expected = matches!(operator, "eq" | "neq" | "gt" | "gte" | "lt" | "lte");
        let expected = if needs_expected {
            let Some(expected) = bruno_literal(entry.get("value")) else {
                warnings.push(format!(
                    "{source}: unsupported assertion value for {expression} skipped"
                ));
                continue;
            };
            Some(expected)
        } else {
            None
        };
        output.push(crate::http::HttpRuntimeAssertion {
            name: expression.chars().take(256).collect(),
            source: source_name,
            path,
            operator: operator.into(),
            expected,
        });
    }
    output
}

fn bruno_headers(value: Option<&Value>) -> Vec<HttpKeyValue> {
    value
        .and_then(Value::as_array)
        .map(|headers| {
            headers
                .iter()
                .filter_map(Value::as_object)
                .map(|entry| HttpKeyValue {
                    key: openapi_text(entry.get("name").or_else(|| entry.get("key"))),
                    value: openapi_text(entry.get("value")),
                    enabled: (entry.get("disabled").and_then(Value::as_bool) == Some(true))
                        .then_some(false),
                    ..HttpKeyValue::default()
                })
                .filter(|entry| !entry.key.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn bruno_params(value: Option<&Value>) -> (Vec<(String, String)>, Vec<HttpKeyValue>) {
    let mut path = Vec::new();
    let mut query = Vec::new();
    for entry in value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
    {
        let name = openapi_text(entry.get("name").or_else(|| entry.get("key")));
        if name.is_empty() {
            continue;
        }
        let value = openapi_text(entry.get("value"));
        match entry.get("type").and_then(Value::as_str).unwrap_or("") {
            "path" => path.push((name, value)),
            "query" => query.push(HttpKeyValue {
                key: name,
                value,
                enabled: (entry.get("disabled").and_then(Value::as_bool) == Some(true))
                    .then_some(false),
                ..HttpKeyValue::default()
            }),
            _ => {}
        }
    }
    (path, query)
}

fn bruno_auth(
    value: Option<&Value>,
    source: &str,
    warnings: &mut Vec<String>,
) -> (HttpAuth, Vec<HttpKeyValue>, Vec<HttpKeyValue>) {
    let Some(auth) = value.and_then(Value::as_object) else {
        return (HttpAuth::default(), Vec::new(), Vec::new());
    };
    match openapi_text(auth.get("type")).to_ascii_lowercase().as_str() {
        "" | "none" | "inherit" => (HttpAuth::default(), Vec::new(), Vec::new()),
        "bearer" => (
            HttpAuth {
                kind: "bearer".into(),
                token: Some(openapi_text(auth.get("token"))),
                ..HttpAuth::default()
            },
            Vec::new(),
            Vec::new(),
        ),
        "basic" => (
            HttpAuth {
                kind: "basic".into(),
                username: Some(openapi_text(auth.get("username"))),
                password: Some(openapi_text(auth.get("password"))),
                ..HttpAuth::default()
            },
            Vec::new(),
            Vec::new(),
        ),
        "apikey" => {
            warnings.push(format!("{source}: API key auth imported as request entry"));
            let key = openapi_text(auth.get("key"));
            let value = openapi_text(auth.get("value"));
            let entry = HttpKeyValue {
                key,
                value,
                ..HttpKeyValue::default()
            };
            if openapi_text(auth.get("placement")) == "query" {
                (HttpAuth::default(), Vec::new(), vec![entry])
            } else {
                (HttpAuth::default(), vec![entry], Vec::new())
            }
        }
        unsupported => {
            warnings.push(format!(
                "{source}: unsupported auth type {unsupported} skipped"
            ));
            (HttpAuth::default(), Vec::new(), Vec::new())
        }
    }
}

fn bruno_body(
    value: Option<&Value>,
    source: &str,
    warnings: &mut Vec<String>,
) -> (String, Option<String>, Vec<HttpFormDataEntry>) {
    let Some(body) = value.and_then(Value::as_object) else {
        return ("none".into(), None, Vec::new());
    };
    match openapi_text(body.get("type")).as_str() {
        "json" => (
            "json".into(),
            Some(openapi_text(body.get("data"))),
            Vec::new(),
        ),
        "text" | "xml" => (
            "text".into(),
            Some(openapi_text(body.get("data"))),
            Vec::new(),
        ),
        "form-urlencoded" => {
            let encoded = body
                .get("data")
                .and_then(Value::as_array)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(Value::as_object)
                        .filter(|entry| {
                            entry.get("disabled").and_then(Value::as_bool) != Some(true)
                        })
                        .map(|entry| {
                            format!(
                                "{}={}",
                                openapi_text(entry.get("name").or_else(|| entry.get("key"))),
                                openapi_text(entry.get("value"))
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("&")
                })
                .unwrap_or_default();
            ("form-urlencoded".into(), Some(encoded), Vec::new())
        }
        "multipart-form" => {
            let entries = body
                .get("data")
                .and_then(Value::as_array)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(Value::as_object)
                        .filter(|entry| {
                            entry.get("disabled").and_then(Value::as_bool) != Some(true)
                        })
                        .map(|entry| HttpFormDataEntry {
                            key: openapi_text(entry.get("name").or_else(|| entry.get("key"))),
                            value: openapi_text(entry.get("value")),
                            kind: Some(
                                if openapi_text(entry.get("type")) == "file" {
                                    "file"
                                } else {
                                    "text"
                                }
                                .into(),
                            ),
                            ..HttpFormDataEntry::default()
                        })
                        .filter(|entry| !entry.key.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            ("multipart".into(), None, entries)
        }
        "graphql" => {
            warnings.push(format!("{source}: GraphQL body imported as JSON"));
            (
                "json".into(),
                Some(
                    serde_json::to_string_pretty(body.get("data").unwrap_or(&Value::Null))
                        .unwrap_or_default(),
                ),
                Vec::new(),
            )
        }
        _ => ("none".into(), None, Vec::new()),
    }
}

fn bruno_runtime(
    item: &serde_json::Map<String, Value>,
    source: &str,
    warnings: &mut Vec<String>,
) -> Option<serde_yaml::Value> {
    let runtime_json = item.get("runtime");
    let assertions = bruno_assertions(runtime_json, source, warnings);
    let scripts_present = runtime_json
        .and_then(|runtime| runtime.get("scripts"))
        .and_then(Value::as_array)
        .is_some_and(|scripts| {
            scripts.iter().any(|script| {
                script
                    .get("code")
                    .and_then(Value::as_str)
                    .is_some_and(|code| !code.trim().is_empty())
            })
        });
    if scripts_present {
        warnings.push(format!(
            "{source}: Bruno scripts require adaptation and are blocked for safety"
        ));
    }
    if assertions.is_empty() && !scripts_present {
        return None;
    }
    let mut runtime = crate::http::write_http_runtime_rules(None, &[], &assertions);
    if scripts_present {
        runtime = crate::http::write_http_runtime_scripts(
            Some(&runtime),
            "mc.assert(false); // IMPORT_REQUIRES_ADAPTATION",
            "",
        );
    }
    Some(runtime)
}

fn import_bruno_items(
    vault: &mut HttpVault,
    items: &[Value],
    parent: Id,
    source: &str,
    summary: &mut HttpImportSummary,
) -> Result<()> {
    for (index, item) in items.iter().filter_map(Value::as_object).enumerate() {
        let info = item.get("info").and_then(Value::as_object);
        let name = info
            .and_then(|info| info.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .map(str::trim)
            .map(str::to_string)
            .unwrap_or_else(|| format!("Item {}", index + 1));
        let children = item.get("items").and_then(Value::as_array);
        if info
            .and_then(|info| info.get("type"))
            .and_then(Value::as_str)
            == Some("folder")
            || children.is_some_and(|children| !children.is_empty())
        {
            let folder_name = unique_folder_name(vault, Some(parent), &name);
            let folder = vault.create_folder(&folder_name, Some(parent))?;
            summary.folders += 1;
            if item.get("request").is_some() {
                summary.warnings.push(format!(
                    "{source}/{name}: folder-scoped Bruno scripts require adaptation"
                ));
            }
            if let Some(children) = children {
                import_bruno_items(
                    vault,
                    children,
                    folder,
                    &format!("{source}/{name}"),
                    summary,
                )?;
            }
            continue;
        }
        if info
            .and_then(|info| info.get("type"))
            .and_then(Value::as_str)
            != Some("http")
        {
            continue;
        }
        let Some(http) = item.get("http").and_then(Value::as_object) else {
            continue;
        };
        let request_name = unique_request_name(vault, Some(parent), &name);
        let request_id = vault.create_request(&request_name, Some(parent))?;
        if summary.first_request.is_none() {
            summary.first_request = Some(request_id);
        }
        let request_source = format!("{source}/{name}");
        let (path_params, mut query) = bruno_params(http.get("params"));
        let mut url = openapi_text(http.get("url"));
        for (name, _) in &path_params {
            url = url.replace(&format!(":{name}"), &format!("{{{{{name}}}}}"));
        }
        let (url, url_query) = split_url(&url);
        for entry in url_query {
            if !query.iter().any(|existing| existing.key == entry.key) {
                query.push(entry);
            }
        }
        let (mut auth, auth_headers, auth_query) =
            bruno_auth(http.get("auth"), &request_source, &mut summary.warnings);
        if auth.kind == "none" {
            auth.kind = "inherit".into();
        }
        let mut headers = bruno_headers(http.get("headers"));
        headers.extend(auth_headers);
        query.extend(auth_query);
        let (body_type, body, form_data) =
            bruno_body(http.get("body"), &request_source, &mut summary.warnings);
        let runtime = bruno_runtime(item, &request_source, &mut summary.warnings);
        vault.update_request(
            request_id,
            HttpRequestPatch {
                method: Some(openapi_text(http.get("method")).to_ascii_uppercase().into()),
                url: Some(url),
                headers: Some(headers),
                query: Some(query),
                body_type: Some(body_type),
                body: Some(body),
                form_data: Some(form_data),
                auth: Some(auth),
                runtime: Some(runtime),
                description: Some(openapi_text(item.get("docs"))),
                ..HttpRequestPatch::default()
            },
        )?;
        summary.requests += 1;
    }
    Ok(())
}

/// Import a bundled Bruno/OpenCollection YAML document. Multi-file ZIP/directory
/// import is intentionally not part of this single-file entry point yet.
///
/// # Errors
/// Returns an error for invalid documents or persistence failures.
pub fn import_bruno_opencollection(
    vault: &mut HttpVault,
    source: &str,
) -> Result<HttpImportSummary> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(source)
        .map_err(|error| CoreError::Parse(format!("invalid Bruno/OpenCollection YAML: {error}")))?;
    let root = serde_json::to_value(yaml)
        .map_err(|error| CoreError::Parse(format!("invalid OpenCollection structure: {error}")))?;
    let root_object = root
        .as_object()
        .ok_or_else(|| CoreError::Parse("OpenCollection document must be an object".into()))?;
    let Some(items) = root_object.get("items").and_then(Value::as_array) else {
        return Err(CoreError::Parse(
            "not a bundled Bruno/OpenCollection document".into(),
        ));
    };
    let info = root_object.get("info").and_then(Value::as_object);
    let title = info
        .and_then(|info| info.get("name"))
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("Imported Bruno collection");
    let root_name = unique_folder_name(vault, None, title);
    let root_folder = vault.create_folder(&root_name, None)?;
    let mut summary = HttpImportSummary {
        root_folder: Some(root_folder),
        collections: 1,
        folders: 1,
        ..HttpImportSummary::default()
    };
    if root_object.get("request").is_some() {
        summary.warnings.push(format!(
            "{title}: collection-scoped Bruno scripts require adaptation"
        ));
    }
    import_bruno_items(vault, items, root_folder, title, &mut summary)?;
    let variables = root_object
        .get("variables")
        .or_else(|| root_object.get("vars"))
        .and_then(Value::as_object)
        .map(|variables| {
            variables
                .iter()
                .map(|(key, value)| (key.clone(), openapi_text(Some(value))))
                .collect::<std::collections::BTreeMap<_, _>>()
        })
        .unwrap_or_default();
    if !variables.is_empty() {
        import_environment_unique(vault, &format!("{title} Variables"), variables)?;
        summary.environments += 1;
    }
    if summary.requests == 0 {
        return Err(CoreError::Parse(
            "Bruno/OpenCollection document has no importable requests".into(),
        ));
    }
    Ok(summary)
}
