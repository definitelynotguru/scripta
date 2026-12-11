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
        match vault.create_environment(&environment_name, environment_variables) {
            Ok(_) | Err(CoreError::NameConflict(_)) => {}
            Err(error) => return Err(error),
        }
    }
    if summary.requests == 0 {
        return Err(CoreError::Parse(
            "OpenAPI document has no importable operations".into(),
        ));
    }
    Ok(summary)
}
