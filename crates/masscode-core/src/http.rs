//! massCode HTTP-space Markdown storage and request execution.
//!
//! HTTP requests are plain `.md` files: YAML frontmatter carries the request
//! model and the Markdown body is the request description. `.state.yaml`
//! carries massCode's folder/environment/index metadata; `.history` carries
//! YAML indexes and JSON response snapshots.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::error::{CoreError, Result};
use crate::model::Id;

const HTTP_SPACE: &str = "http";
const STATE_FILE: &str = ".state.yaml";
const HISTORY_DIR: &str = ".history";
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
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HttpFolder {
    pub id: Id,
    pub name: String,
    pub icon: Option<String>,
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
            parent_id: None,
            is_open: 1,
            order_index: 0,
            created_at: 0,
            updated_at: 0,
        }
    }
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
pub struct HttpResponseSnapshot {
    pub status: Option<u16>,
    pub headers: Vec<HttpKeyValue>,
    pub body: String,
    pub body_kind: String,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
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
    is_deleted: Option<u8>,
    is_favorites: Option<u8>,
    created_at: Option<u64>,
    updated_at: Option<u64>,
}

/// A massCode HTTP-space vault.
/// Execute an already materialized request outside the vault. This function is
/// pure with respect to vault files, so callers can run it on a worker thread
/// and persist history back on the UI thread.
#[must_use]
pub fn execute_http_request(
    request: &HttpRequest,
    variables: &BTreeMap<String, String>,
) -> (HttpResponseSnapshot, String, u64) {
    let url = interpolate(&request.url, variables);
    let started = Instant::now();
    if url.trim().is_empty() {
        return (
            HttpResponseSnapshot {
                status: None,
                headers: Vec::new(),
                body: String::new(),
                body_kind: "text".into(),
                truncated: false,
                error: Some("request URL is empty".into()),
            },
            url,
            0,
        );
    }
    let method = normalize_method(&request.method);
    let body = interpolate(request.body.as_deref().unwrap_or_default(), variables);
    macro_rules! configure {
        ($builder:expr) => {{
            let mut builder = $builder;
            for header in &request.headers {
                if header.enabled.unwrap_or(true) && !header.key.trim().is_empty() {
                    builder = builder.header(
                        interpolate(&header.key, variables),
                        interpolate(&header.value, variables),
                    );
                }
            }
            for entry in &request.query {
                if entry.enabled.unwrap_or(true) && !entry.key.trim().is_empty() {
                    builder = builder.query(
                        interpolate(&entry.key, variables),
                        interpolate(&entry.value, variables),
                    );
                }
            }
            builder
        }};
    }
    let result = match method.as_str() {
        "POST" => configure!(ureq::post(&url)).send(body.as_bytes()),
        "PUT" => configure!(ureq::put(&url)).send(body.as_bytes()),
        "PATCH" => configure!(ureq::patch(&url)).send(body.as_bytes()),
        "DELETE" if request.body_type != "none" => configure!(ureq::delete(&url))
            .force_send_body()
            .send(body.as_bytes()),
        "DELETE" => configure!(ureq::delete(&url)).call(),
        "HEAD" => configure!(ureq::head(&url)).call(),
        "OPTIONS" => configure!(ureq::options(&url)).call(),
        _ if request.body_type != "none" => configure!(ureq::get(&url))
            .force_send_body()
            .send(body.as_bytes()),
        _ => configure!(ureq::get(&url)).call(),
    };
    let duration_ms = started.elapsed().as_millis() as u64;
    let snapshot = match result {
        Ok(mut response) => {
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
            let body = response.body_mut().read_to_string().unwrap_or_default();
            HttpResponseSnapshot {
                status: Some(status),
                headers,
                body_kind: if serde_json::from_str::<serde_json::Value>(&body).is_ok() {
                    "json"
                } else {
                    "text"
                }
                .into(),
                body,
                truncated: false,
                error: None,
            }
        }
        Err(error) => HttpResponseSnapshot {
            status: None,
            headers: Vec::new(),
            body: String::new(),
            body_kind: "text".into(),
            truncated: false,
            error: Some(error.to_string()),
        },
    };
    (snapshot, url, duration_ms)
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
    #[must_use]
    pub fn folders(&self) -> &[HttpFolder] {
        &self.folders
    }
    #[must_use]
    pub fn requests(&self) -> &[HttpRequest] {
        &self.requests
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
        if let Some(description) = patch.description {
            next.description = description;
        }
        if let Some(is_favorites) = patch.is_favorites {
            next.is_favorites = is_favorites;
        }
        if let Some(is_deleted) = patch.is_deleted {
            next.is_deleted = is_deleted;
        }
        if let Some(folder_id) = next.folder_id
            && !self.folders.iter().any(|folder| folder.id == folder_id)
        {
            return Err(CoreError::FolderNotFound(folder_id));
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
                            || request.url.to_lowercase().contains(needle)
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        result.sort_by(|left, right| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then(left.name.cmp(&right.name))
        });
        result
    }

    /// Read a request's history index in reverse chronological order.
    #[must_use]
    pub fn history_entries(&self, request_id: Id) -> Vec<HttpHistoryRecord> {
        let path = self
            .http_root
            .join(HISTORY_DIR)
            .join(request_id.to_string())
            .join("index.yaml");
        if !path.exists() {
            return Vec::new();
        }
        fs::read_to_string(path)
            .ok()
            .and_then(|source| serde_yaml::from_str::<Vec<HttpHistoryRecord>>(&source).ok())
            .unwrap_or_default()
    }

    /// Execute one HTTP request with active-environment `{{variable}}` interpolation.
    ///
    /// # Errors
    /// Returns an error when the request is missing or the transport fails before
    /// any HTTP response exists.
    pub fn execute_request(&mut self, id: Id) -> Result<HttpResponseSnapshot> {
        let request = self
            .request(id)
            .cloned()
            .ok_or(CoreError::InvalidInput("request not found"))?;
        let variables = self.active_environment_variables();
        let (response, final_url, duration_ms) = execute_http_request(&request, &variables);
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

    /// Variables from the active environment, or an empty map when none is active.
    #[must_use]
    pub fn active_environment_variables(&self) -> BTreeMap<String, String> {
        self.active_environment_id
            .and_then(|active| {
                self.environments
                    .iter()
                    .find(|environment| environment.id == active)
            })
            .map(|environment| environment.variables.clone())
            .unwrap_or_default()
    }

    /// Append a compatible `.history/<request>/index.yaml` record and snapshot.
    pub fn record_history(
        &self,
        request: &HttpRequest,
        response: &HttpResponseSnapshot,
        duration_ms: u64,
        error: Option<String>,
    ) -> Result<Id> {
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
        entries.truncate(20);
        write_atomic(
            index_path,
            serde_yaml::to_string(&entries).unwrap_or_default(),
        )?;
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
            requests.push(parse_http_request_markdown(&source, &relative, fallback)?);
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

fn interpolate(input: &str, variables: &BTreeMap<String, String>) -> String {
    let mut output = input.to_string();
    for (key, value) in variables {
        output = output.replace(&format!("{{{{{key}}}}}"), value);
    }
    output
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
    let path = path.as_ref();
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, contents).map_err(|error| CoreError::io(&temporary, error))?;
    fs::rename(&temporary, path).map_err(|error| CoreError::io(path, error))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
