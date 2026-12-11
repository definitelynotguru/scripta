//! HTTP collection importers. The initial implementation covers Postman
//! Collection v2.1 JSON while preserving massCode's Markdown Vault layout.

use serde_json::Value;

use crate::error::{CoreError, Result};
use crate::http::{
    HttpAuth, HttpCollectionConfig, HttpFormDataEntry, HttpKeyValue, HttpRequestPatch, HttpVault,
};
use crate::model::Id;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HttpImportSummary {
    pub root_folder: Option<Id>,
    pub first_request: Option<Id>,
    pub folders: usize,
    pub requests: usize,
    pub warnings: Vec<String>,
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

fn unique_folder_name(vault: &HttpVault, parent: Option<Id>, base: &str) -> String {
    let mut name = base.to_string();
    for suffix in 2.. {
        if !vault
            .folders()
            .iter()
            .any(|folder| folder.parent_id == parent && folder.name.eq_ignore_ascii_case(&name))
        {
            return name;
        }
        name = format!("{base} ({suffix})");
    }
    unreachable!()
}

fn unique_request_name(vault: &HttpVault, parent: Option<Id>, base: &str) -> String {
    let mut name = base.to_string();
    for suffix in 2.. {
        if !vault
            .requests()
            .iter()
            .any(|request| request.folder_id == parent && request.name.eq_ignore_ascii_case(&name))
        {
            return name;
        }
        name = format!("{base} ({suffix})");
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
