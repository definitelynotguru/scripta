//! Snippet-library importers for massCode-compatible Markdown vaults.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

use crate::NewFragment;
use crate::error::Result;
use crate::model::Id;
use crate::vault::Vault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnippetImportSource {
    VSCode,
    Raycast,
    SnippetsLab,
    GitHubGist,
}

impl SnippetImportSource {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::VSCode => "VS Code",
            Self::Raycast => "Raycast",
            Self::SnippetsLab => "SnippetsLab",
            Self::GitHubGist => "GitHub Gists",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetImportFile {
    pub name: String,
    pub relative_path: String,
    pub content: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetImportContent {
    pub label: String,
    pub language: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetImportCandidate {
    pub contents: Vec<SnippetImportContent>,
    pub description: Option<String>,
    pub folder_path: Vec<String>,
    pub name: String,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetImportParseResult {
    pub snippets: Vec<SnippetImportCandidate>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetImportPreview {
    pub folders: Vec<(String, usize)>,
    pub snippets: usize,
    pub tags: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetImportSummary {
    pub root_folder: Option<Id>,
    pub first_snippet: Option<Id>,
    pub folders: usize,
    pub snippets: usize,
    pub tags: usize,
    pub warnings: Vec<String>,
}

fn invalid_import_chars(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if matches!(
                character,
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '#' | '[' | ']' | '^' | '|'
            ) || character <= '\u{1f}'
            {
                '-'
            } else {
                character
            }
        })
        .collect()
}

pub(crate) fn normalize_import_entry_name(value: Option<&str>, fallback: &str) -> String {
    let mut name = invalid_import_chars(value.unwrap_or_default().trim());
    while name.starts_with('.') {
        name.remove(0);
    }
    while name.ends_with('.') || name.ends_with(' ') {
        name.pop();
    }
    let mut name = name.trim().to_string();
    if name.is_empty() || name == "." || name == ".." {
        name = fallback.into();
    }
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or(&lower);
    if matches!(
        stem,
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
    ) {
        name = format!("{name} item");
    }
    name
}

pub(crate) fn normalize_import_tag(value: Option<&str>) -> Option<String> {
    let normalized = value?
        .trim()
        .trim_start_matches('#')
        .replace(['\\', '/'], "-")
        .trim()
        .to_string();
    (!normalized.is_empty()).then_some(normalized)
}

pub(crate) fn unique_strings(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut output = Vec::new();
    for value in values {
        if seen.insert(value.to_lowercase()) {
            output.push(value);
        }
    }
    output
}

fn parse_json_object(source: &str) -> Option<serde_json::Map<String, Value>> {
    serde_json::from_str::<Value>(source)
        .ok()
        .and_then(|value| value.as_object().cloned())
}

fn json_string(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
}

fn import_file_display_name(file: &SnippetImportFile) -> &str {
    if file.relative_path.is_empty() {
        &file.name
    } else {
        &file.relative_path
    }
}

fn vscode_body(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(body)) => Some(body.clone()),
        Some(Value::Array(lines)) if lines.iter().all(|line| line.is_string()) => Some(
            lines
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        _ => None,
    }
}

fn vscode_language(file_name: &str, snippet: &serde_json::Map<String, Value>) -> String {
    if let Some(scope) = json_string(snippet.get("scope")) {
        return scope
            .split(',')
            .next()
            .unwrap_or("plain_text")
            .trim()
            .to_string();
    }
    let base = file_name.rsplit('/').next().unwrap_or(file_name);
    if base.ends_with(".code-snippets") {
        return "plain_text".into();
    }
    if let Some(language) = base.strip_suffix(".json") {
        let language = language.rsplit('/').next().unwrap_or(language);
        if matches!(
            language,
            "bash"
                | "c"
                | "cpp"
                | "csharp"
                | "css"
                | "dart"
                | "dockerfile"
                | "go"
                | "html"
                | "java"
                | "javascript"
                | "json"
                | "kotlin"
                | "less"
                | "markdown"
                | "php"
                | "python"
                | "ruby"
                | "rust"
                | "scss"
                | "sh"
                | "shellscript"
                | "sql"
                | "swift"
                | "typescript"
                | "vue"
                | "xml"
                | "yaml"
        ) {
            return language.into();
        }
    }
    "plain_text".into()
}

/// Parse VS Code `.json`/`.code-snippets` files with massCode warning semantics.
#[must_use]
pub fn parse_vscode_snippet_files(files: &[SnippetImportFile]) -> SnippetImportParseResult {
    let mut result = SnippetImportParseResult::default();
    for file in files {
        let source_name = import_file_display_name(file).to_string();
        let Some(parsed) = parse_json_object(&file.content) else {
            result
                .warnings
                .push(format!("{source_name}: invalid VS Code JSON skipped"));
            continue;
        };
        for (key, value) in parsed {
            let source = format!("{source_name}/{key}");
            let Some(snippet) = value.as_object() else {
                result
                    .warnings
                    .push(format!("{source}: snippet entry is not an object"));
                continue;
            };
            let Some(body) = vscode_body(snippet.get("body")) else {
                result
                    .warnings
                    .push(format!("{source}: invalid snippet body skipped"));
                continue;
            };
            let prefix_tags = match snippet.get("prefix") {
                Some(Value::String(prefix)) => {
                    normalize_import_tag(Some(prefix)).into_iter().collect()
                }
                Some(Value::Array(prefixes)) => unique_strings(
                    prefixes
                        .iter()
                        .filter_map(Value::as_str)
                        .filter_map(|prefix| normalize_import_tag(Some(prefix))),
                ),
                _ => Vec::new(),
            };
            result.snippets.push(SnippetImportCandidate {
                contents: vec![SnippetImportContent {
                    label: "Fragment 1".into(),
                    language: vscode_language(&source_name, snippet),
                    value: body,
                }],
                description: snippet
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                folder_path: Vec::new(),
                name: normalize_import_entry_name(Some(&key), "Untitled snippet"),
                tags: prefix_tags,
            });
        }
    }
    result
}

fn raycast_records(parsed: Value) -> Option<Vec<serde_json::Map<String, Value>>> {
    let records = if parsed.is_array() {
        parsed.as_array().cloned().unwrap_or_default()
    } else {
        let object = parsed.as_object()?;
        object
            .get("snippets")
            .or_else(|| object.get("items"))
            .and_then(Value::as_array)
            .cloned()?
    };
    Some(
        records
            .into_iter()
            .filter_map(|value| value.as_object().cloned())
            .collect(),
    )
}

fn read_record_string(record: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .filter_map(|key| json_string(record.get(*key)))
        .next()
        .map(str::to_string)
}

/// Parse Raycast snippet JSON exports.
#[must_use]
pub fn parse_raycast_snippet_files(files: &[SnippetImportFile]) -> SnippetImportParseResult {
    let mut result = SnippetImportParseResult::default();
    for file in files {
        let source_name = import_file_display_name(file).to_string();
        let records = serde_json::from_str::<Value>(&file.content)
            .ok()
            .and_then(raycast_records);
        let Some(records) = records else {
            result
                .warnings
                .push(format!("{source_name}: invalid Raycast export skipped"));
            continue;
        };
        for (index, record) in records.iter().enumerate() {
            let content = read_record_string(record, &["text", "content", "snippet"]);
            let Some(content) = content else {
                result.warnings.push(format!(
                    "{source_name}/{}: empty Raycast snippet skipped",
                    index + 1
                ));
                continue;
            };
            let folder_path = read_record_string(record, &["folder", "group", "collection"])
                .map(|folder| {
                    folder
                        .split('/')
                        .map(|part| normalize_import_entry_name(Some(part), "Imported"))
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let tags = record
                .get("tags")
                .and_then(Value::as_array)
                .map(|tags| {
                    unique_strings(
                        tags.iter()
                            .filter_map(Value::as_str)
                            .filter_map(|tag| normalize_import_tag(Some(tag))),
                    )
                })
                .unwrap_or_default();
            result.snippets.push(SnippetImportCandidate {
                contents: vec![SnippetImportContent {
                    label: "Fragment 1".into(),
                    language: "plain_text".into(),
                    value: content,
                }],
                description: read_record_string(record, &["description"]),
                folder_path,
                name: normalize_import_entry_name(
                    read_record_string(record, &["name", "title"]).as_deref(),
                    &format!("Raycast snippet {}", index + 1),
                ),
                tags,
            });
        }
    }
    result
}

fn record_array<'a>(
    record: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Vec<&'a serde_json::Map<String, Value>> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn snippetslab_language(value: Option<&Value>) -> String {
    match value.and_then(Value::as_str).unwrap_or_default() {
        "ApacheConfLexer" => "apache_conf",
        "BashLexer" => "sh",
        "CssLexer" => "css",
        "HtmlLexer" => "html",
        "JavascriptLexer" => "javascript",
        "JsonLexer" => "json",
        "MarkdownLexer" => "markdown",
        "NginxConfLexer" => "nginx",
        "PhpLexer" => "php",
        "RubyLexer" => "ruby",
        "ScssLexer" => "scss",
        "SwiftLexer" => "swift",
        "TextLexer" => "plain_text",
        "TypeScriptLexer" => "typescript",
        _ => "plain_text",
    }
    .into()
}

fn build_snippetslab_folder_paths(
    folders: &[&serde_json::Map<String, Value>],
) -> BTreeMap<String, Vec<String>> {
    fn visit(
        folder: &serde_json::Map<String, Value>,
        parent: &[String],
        output: &mut BTreeMap<String, Vec<String>>,
    ) {
        let title = normalize_import_entry_name(json_string(folder.get("title")), "Imported");
        let mut path = parent.to_vec();
        path.push(title);
        if let Some(uuid) = json_string(folder.get("uuid")) {
            output.insert(uuid.to_string(), path.clone());
        }
        for child in record_array(folder, "children") {
            visit(child, &path, output);
        }
    }
    let mut output = BTreeMap::new();
    for folder in folders {
        visit(folder, &[], &mut output);
    }
    output
}

/// Parse SnippetsLab JSON exports, including folders, tags, descriptions, and fragments.
#[must_use]
pub fn parse_snippetslab_files(files: &[SnippetImportFile]) -> SnippetImportParseResult {
    let mut result = SnippetImportParseResult::default();
    for file in files {
        let source_name = import_file_display_name(file).to_string();
        let parsed = serde_json::from_str::<Value>(&file.content).ok();
        let contents = parsed
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|root| root.get("contents"))
            .and_then(Value::as_object);
        let Some(contents) = contents else {
            result
                .warnings
                .push(format!("{source_name}: invalid SnippetsLab export skipped"));
            continue;
        };
        if record_array(contents, "snippets").is_empty()
            || (json_string(
                parsed
                    .as_ref()
                    .and_then(Value::as_object)
                    .and_then(|root| root.get("schema")),
            )
            .is_none()
                && json_string(
                    parsed
                        .as_ref()
                        .and_then(Value::as_object)
                        .and_then(|root| root.get("app")),
                )
                .is_none())
        {
            result
                .warnings
                .push(format!("{source_name}: invalid SnippetsLab export skipped"));
            continue;
        }
        let folder_paths = build_snippetslab_folder_paths(&record_array(contents, "folders"));
        let tag_map = record_array(contents, "tags")
            .into_iter()
            .filter_map(|tag| {
                Some((
                    json_string(tag.get("uuid"))?.to_string(),
                    normalize_import_tag(json_string(tag.get("title")))?,
                ))
            })
            .collect::<BTreeMap<_, _>>();
        if !record_array(contents, "smartGroups").is_empty() {
            result
                .warnings
                .push(format!("{source_name}: smart groups skipped"));
        }
        for (index, record) in record_array(contents, "snippets").into_iter().enumerate() {
            let source_id = json_string(record.get("uuid"))
                .map(str::to_string)
                .unwrap_or_else(|| format!("{source_name}:{}", index + 1));
            let mut fragment_notes = Vec::new();
            let mut fragments_out = Vec::new();
            for (fragment_index, fragment) in
                record_array(record, "fragments").into_iter().enumerate()
            {
                if fragment
                    .get("attachments")
                    .and_then(Value::as_array)
                    .is_some_and(|attachments| !attachments.is_empty())
                {
                    result.warnings.push(format!(
                        "{source_name}/{source_id}: fragment attachments skipped"
                    ));
                }
                if let Some(note) = json_string(fragment.get("note")) {
                    let title = json_string(fragment.get("title"));
                    fragment_notes.push(if title.is_some_and(|title| title != "Fragment") {
                        format!("{}:\n{}", title.unwrap_or_default(), note)
                    } else {
                        note.to_string()
                    });
                }
                let Some(value) = json_string(fragment.get("content")) else {
                    continue;
                };
                fragments_out.push(SnippetImportContent {
                    label: normalize_import_entry_name(
                        json_string(fragment.get("title")),
                        &format!("Fragment {}", fragment_index + 1),
                    ),
                    language: snippetslab_language(fragment.get("language")),
                    value: value.to_string(),
                });
            }
            if fragments_out.is_empty() {
                result
                    .warnings
                    .push(format!("{source_name}/{source_id}: empty snippet skipped"));
                continue;
            }
            let mut description_parts = Vec::new();
            if let Some(url) = json_string(record.get("githubHTMLURL")) {
                description_parts.push(url.to_string());
            }
            description_parts.extend(unique_strings(fragment_notes));
            let tags = record
                .get("tags")
                .and_then(Value::as_array)
                .map(|tags| {
                    unique_strings(tags.iter().filter_map(Value::as_str).filter_map(|tag| {
                        tag_map
                            .get(tag)
                            .cloned()
                            .or_else(|| normalize_import_tag(Some(tag)))
                    }))
                })
                .unwrap_or_default();
            result.snippets.push(SnippetImportCandidate {
                contents: fragments_out,
                description: (!description_parts.is_empty())
                    .then(|| description_parts.join("\n\n")),
                folder_path: json_string(record.get("folder"))
                    .and_then(|folder| folder_paths.get(folder).cloned())
                    .unwrap_or_default(),
                name: normalize_import_entry_name(
                    json_string(record.get("title")),
                    &format!("SnippetsLab snippet {}", index + 1),
                ),
                tags,
            });
        }
    }
    result
}

fn gist_hex(value: &str) -> bool {
    (20..=64).contains(&value.len()) && value.chars().all(|character| character.is_ascii_hexdigit())
}

fn gist_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if gist_hex(trimmed) {
        return Some(trimmed.to_string());
    }
    let marker = trimmed.to_ascii_lowercase().find("gist.github.com/")?;
    let suffix = &trimmed[marker + "gist.github.com/".len()..];
    suffix
        .split(['/', '?', '#'])
        .find(|part| gist_hex(part))
        .map(str::to_string)
}

fn gist_language(file: &serde_json::Map<String, Value>) -> String {
    if let Some(language) = json_string(file.get("language")) {
        return language.to_lowercase().replace(' ', "_");
    }
    json_string(file.get("filename"))
        .and_then(|name| name.rsplit_once('.'))
        .map(|(_, extension)| extension.to_string())
        .filter(|extension| !extension.is_empty())
        .unwrap_or_else(|| "plain_text".into())
}

fn gist_file_stem(name: &str) -> &str {
    let base = name.rsplit('/').next().unwrap_or(name);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem)
}

/// Parse a GitHub Gist API response into one multi-file snippet candidate.
#[must_use]
pub fn parse_github_gist_response_json(source: &str, body: &str) -> SnippetImportParseResult {
    let mut result = SnippetImportParseResult::default();
    let parsed = serde_json::from_str::<Value>(body).ok();
    let Some(gist) = parsed.as_ref().and_then(Value::as_object) else {
        result
            .warnings
            .push(format!("{source}: invalid GitHub Gist response"));
        return result;
    };
    let files = gist
        .get("files")
        .and_then(Value::as_object)
        .map(|files| {
            files
                .values()
                .filter_map(Value::as_object)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if files.is_empty() {
        result.warnings.push(format!("{source}: Gist has no files"));
        return result;
    }
    let mut contents = Vec::new();
    for file in &files {
        let filename = json_string(file.get("filename")).unwrap_or("gist-file");
        if file
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            result
                .warnings
                .push(format!("{source}/{filename}: truncated Gist file skipped"));
            continue;
        }
        let Some(content) = json_string(file.get("content")) else {
            result
                .warnings
                .push(format!("{source}/{filename}: Gist file content missing"));
            continue;
        };
        contents.push(SnippetImportContent {
            label: normalize_import_entry_name(Some(filename), "Fragment"),
            language: gist_language(file),
            value: content.to_string(),
        });
    }
    if contents.is_empty() {
        return result;
    }
    let name = json_string(gist.get("description"))
        .map(|description| normalize_import_entry_name(Some(description), "GitHub Gist"))
        .or_else(|| {
            files
                .iter()
                .find_map(|file| json_string(file.get("filename")))
                .map(|filename| {
                    normalize_import_entry_name(Some(gist_file_stem(filename)), "GitHub Gist")
                })
        })
        .unwrap_or_else(|| "GitHub Gist".into());
    result.snippets.push(SnippetImportCandidate {
        contents,
        description: json_string(gist.get("html_url")).map(str::to_string),
        folder_path: Vec::new(),
        name,
        tags: vec!["gist".into()],
    });
    result
}

/// Fetch and parse a public GitHub Gist using massCode's public-only API behavior.
///
/// # Errors
/// Returns invalid URL, transport, HTTP status, or JSON errors.
pub fn fetch_github_gist_import(url_or_id: &str) -> Result<SnippetImportParseResult> {
    let Some(id) = gist_id(url_or_id) else {
        return Err(crate::error::CoreError::InvalidInput(
            "invalid GitHub Gist URL",
        ));
    };
    let url = format!("https://api.github.com/gists/{id}");
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build();
    let agent = ureq::Agent::new_with_config(config);
    let response = match agent
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", "massCode")
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::StatusCode(status)) => {
            let message = match status {
                401 | 403 => format!(
                    "GitHub Gist import supports public Gists only; private or rate-limited Gists require authentication ({status})"
                ),
                404 => "GitHub Gist was not found or is not public".into(),
                _ => format!("GitHub Gist request failed with status {status}"),
            };
            return Err(crate::error::CoreError::Parse(message));
        }
        Err(error) => return Err(crate::error::CoreError::Parse(error.to_string())),
    };
    let body = response
        .into_body()
        .read_to_string()
        .map_err(|error| crate::error::CoreError::Parse(error.to_string()))?;
    Ok(parse_github_gist_response_json(url_or_id, &body))
}

/// Detect a snippet import format using massCode's parser-count heuristic.
#[must_use]
pub fn detect_snippet_import_source(files: &[SnippetImportFile]) -> Option<SnippetImportSource> {
    if !parse_snippetslab_files(files).snippets.is_empty() {
        return Some(SnippetImportSource::SnippetsLab);
    }
    let raycast = parse_raycast_snippet_files(files).snippets.len();
    let vscode = parse_vscode_snippet_files(files).snippets.len();
    if raycast > 0 || vscode > 0 {
        return Some(if raycast >= vscode {
            SnippetImportSource::Raycast
        } else {
            SnippetImportSource::VSCode
        });
    }
    None
}

/// Parse files for the selected source.
#[must_use]
pub fn parse_snippet_import_files(
    source: SnippetImportSource,
    files: &[SnippetImportFile],
) -> SnippetImportParseResult {
    match source {
        SnippetImportSource::VSCode => parse_vscode_snippet_files(files),
        SnippetImportSource::Raycast => parse_raycast_snippet_files(files),
        SnippetImportSource::SnippetsLab => parse_snippetslab_files(files),
        SnippetImportSource::GitHubGist => SnippetImportParseResult::default(),
    }
}

/// Build a no-write massCode-shaped import preview.
#[must_use]
pub fn preview_snippet_import(
    source: SnippetImportSource,
    files: &[SnippetImportFile],
) -> SnippetImportPreview {
    let result = parse_snippet_import_files(source, files);
    let mut folders = BTreeMap::<String, usize>::new();
    let mut tags = BTreeMap::<String, String>::new();
    for snippet in &result.snippets {
        if !snippet.folder_path.is_empty() {
            *folders.entry(snippet.folder_path.join("/")).or_default() += 1;
        }
        for tag in &snippet.tags {
            tags.entry(tag.to_lowercase())
                .or_insert_with(|| tag.clone());
        }
    }
    SnippetImportPreview {
        folders: folders.into_iter().collect(),
        snippets: result.snippets.len(),
        tags: tags.into_values().collect(),
        warnings: result.warnings,
    }
}

fn fallback_unique_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

fn unique_folder_name(vault: &Vault, parent: Option<Id>, base: &str) -> String {
    let siblings = vault
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .map(|folder| folder.name.to_lowercase())
        .collect::<BTreeSet<_>>();
    if !siblings.contains(&base.to_lowercase()) {
        return base.into();
    }
    for suffix in 1..=10_000 {
        let candidate = format!("{base} {suffix}");
        if !siblings.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{base} {}", fallback_unique_suffix())
}

fn unique_snippet_name(vault: &Vault, folder: Option<Id>, base: &str) -> String {
    let names = vault
        .snippets()
        .iter()
        .filter(|snippet| snippet.folder_id == folder && snippet.is_deleted == 0)
        .map(|snippet| snippet.name.to_lowercase())
        .collect::<BTreeSet<_>>();
    if !names.contains(&base.to_lowercase()) {
        return base.into();
    }
    for suffix in 1..=10_000 {
        let candidate = format!("{base} {suffix}");
        if !names.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    format!("{base} {}", fallback_unique_suffix())
}

fn ensure_import_folder_path(
    vault: &mut Vault,
    root: Id,
    path: &[String],
    created: &mut usize,
) -> Result<Id> {
    let mut parent = root;
    for part in path {
        let name = normalize_import_entry_name(Some(part), "Imported");
        if let Some(existing) = vault
            .folders()
            .iter()
            .find(|folder| {
                folder.parent_id == Some(parent) && folder.name.eq_ignore_ascii_case(&name)
            })
            .map(|folder| folder.id)
        {
            parent = existing;
        } else {
            parent = vault.create_folder(&name, Some(parent))?;
            *created += 1;
        }
    }
    Ok(parent)
}

fn get_or_create_import_tag(
    vault: &mut Vault,
    name: &str,
    created: &mut usize,
) -> Result<Option<Id>> {
    let Some(name) = normalize_import_tag(Some(name)) else {
        return Ok(None);
    };
    if let Some(existing) = vault
        .tags()
        .iter()
        .find(|tag| tag.name.eq_ignore_ascii_case(&name))
        .map(|tag| tag.id)
    {
        return Ok(Some(existing));
    }
    let id = vault.create_tag(&name)?;
    *created += 1;
    Ok(Some(id))
}

/// Apply a parsed snippet import into a massCode-compatible code vault.
///
/// # Errors
/// Returns vault persistence errors. Invalid source entries are warnings.
pub fn apply_snippet_import_result(
    vault: &mut Vault,
    source: SnippetImportSource,
    result: SnippetImportParseResult,
) -> Result<SnippetImportSummary> {
    let mut summary = SnippetImportSummary {
        warnings: result.warnings,
        ..SnippetImportSummary::default()
    };
    if result.snippets.is_empty() {
        return Ok(summary);
    }
    let root_name = unique_folder_name(vault, None, source.label());
    let root = vault.create_folder(&root_name, None)?;
    summary.root_folder = Some(root);
    summary.folders = 1;
    for candidate in result.snippets {
        let folder =
            ensure_import_folder_path(vault, root, &candidate.folder_path, &mut summary.folders)?;
        let name = unique_snippet_name(
            vault,
            Some(folder),
            &normalize_import_entry_name(Some(&candidate.name), "Untitled snippet"),
        );
        let snippet_id = vault.create_snippet(&name, Some(folder), None)?;
        if summary.first_snippet.is_none() {
            summary.first_snippet = Some(snippet_id);
        }
        if candidate.description.is_some() {
            vault.update_snippet(
                snippet_id,
                crate::SnippetPatch {
                    description: Some(candidate.description.clone()),
                    ..crate::SnippetPatch::default()
                },
            )?;
        }
        for content in candidate.contents {
            vault.create_fragment(
                snippet_id,
                NewFragment {
                    label: normalize_import_entry_name(Some(&content.label), "Fragment"),
                    language: if content.language.is_empty() {
                        "plain_text".into()
                    } else {
                        content.language
                    },
                    value: content.value,
                },
            )?;
        }
        for tag in candidate.tags {
            if let Some(tag_id) = get_or_create_import_tag(vault, &tag, &mut summary.tags)? {
                vault.add_tag_to_snippet(snippet_id, tag_id)?;
            }
        }
        summary.snippets += 1;
    }
    Ok(summary)
}

/// Apply files for a source-backed snippet import.
///
/// # Errors
/// Returns vault persistence errors. Invalid source entries are warnings.
pub fn apply_snippet_import(
    vault: &mut Vault,
    source: SnippetImportSource,
    files: &[SnippetImportFile],
) -> Result<SnippetImportSummary> {
    apply_snippet_import_result(vault, source, parse_snippet_import_files(source, files))
}

/// Preview a fetched GitHub Gist parse result without writing.
#[must_use]
pub fn preview_snippet_import_result(result: &SnippetImportParseResult) -> SnippetImportPreview {
    let mut folders = BTreeMap::<String, usize>::new();
    let mut tags = BTreeMap::<String, String>::new();
    for snippet in &result.snippets {
        if !snippet.folder_path.is_empty() {
            *folders.entry(snippet.folder_path.join("/")).or_default() += 1;
        }
        for tag in &snippet.tags {
            tags.entry(tag.to_lowercase())
                .or_insert_with(|| tag.clone());
        }
    }
    SnippetImportPreview {
        folders: folders.into_iter().collect(),
        snippets: result.snippets.len(),
        tags: tags.into_values().collect(),
        warnings: result.warnings.clone(),
    }
}
