use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::CoreError;
use crate::model::{Fragment, Id, Snippet};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SnippetFrontmatter {
    contents: Vec<Fragment>,
    created_at: Option<u64>,
    description: Option<String>,
    folder_id: Option<Id>,
    id: Option<Id>,
    is_deleted: Option<u8>,
    is_favorites: Option<u8>,
    name: Option<String>,
    tags: Vec<Id>,
    updated_at: Option<u64>,
}

fn split_frontmatter(source: &str) -> Result<(SnippetFrontmatter, String, bool), CoreError> {
    if !source.starts_with("---\n") && !source.starts_with("---\r\n") {
        return Ok((SnippetFrontmatter::default(), source.to_string(), false));
    }

    let normalized = source.replace("\r\n", "\n");
    let rest = &normalized[4..];
    let Some(end) = rest.find("\n---") else {
        return Err(CoreError::Parse("unterminated frontmatter".into()));
    };
    let yaml = &rest[..end];
    let mut body_start = 4 + end + "\n---".len();
    if normalized[body_start..].starts_with('\n') {
        body_start += 1;
    }
    let body = normalized[body_start..].to_string();
    let frontmatter = serde_yaml::from_str::<SnippetFrontmatter>(yaml)
        .map_err(|error| CoreError::Parse(format!("invalid snippet frontmatter: {error}")))?;
    Ok((frontmatter, body, true))
}

fn fragment_label(line: &str) -> Option<String> {
    line.strip_prefix("## Fragment:")
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(str::to_string)
        .or_else(|| {
            line.starts_with("## Fragment:")
                .then(|| "Fragment".to_string())
        })
}

fn fence_len(line: &str) -> usize {
    line.bytes().take_while(|byte| *byte == b'`').count()
}

fn parse_body_fragments(body: &str) -> Vec<(String, String, String)> {
    let lines: Vec<&str> = body.split('\n').collect();
    let mut fragments = Vec::new();
    let mut index = 0;

    while index < lines.len() {
        let Some(label) = fragment_label(lines[index]) else {
            index += 1;
            continue;
        };
        index += 1;
        if index >= lines.len() {
            continue;
        }

        let fence_line = lines[index];
        let len = fence_len(fence_line);
        if len < 3 {
            continue;
        }
        let fence = "`".repeat(len);
        let language = fence_line[len..].trim();
        let language = if language.is_empty() {
            "plain_text"
        } else {
            language
        }
        .to_string();
        index += 1;

        let start = index;
        while index < lines.len() && lines[index].trim_end() != fence {
            index += 1;
        }
        let value = lines[start..index].join("\n");
        if index < lines.len() {
            index += 1;
        }
        fragments.push((label, language, value));
    }

    if fragments.is_empty() && !body.trim().is_empty() {
        fragments.push((
            "Fragment 1".into(),
            "plain_text".into(),
            body.trim_end().to_string(),
        ));
    }

    fragments
}

fn is_trash_path(path: &Path) -> bool {
    let normalized = path.to_string_lossy().replace('\\', "/");
    normalized.starts_with(".masscode/trash/") || normalized.starts_with("trash/")
}

/// Parse one massCode Markdown snippet. `fallback_id` is used only when the
/// file has no frontmatter id, mirroring massCode's scan-time id allocation.
///
/// # Errors
/// Returns an error when frontmatter is unterminated or contains invalid YAML.
pub fn parse_snippet_markdown(
    source: &str,
    path: impl AsRef<Path>,
    fallback_id: Id,
) -> Result<Snippet, CoreError> {
    let path = path.as_ref().to_path_buf();
    let (frontmatter, body, _) = split_frontmatter(source)?;
    let parsed_fragments = parse_body_fragments(&body);

    let fragments = if parsed_fragments.is_empty() {
        frontmatter
            .contents
            .iter()
            .enumerate()
            .map(|(index, meta)| Fragment {
                id: if meta.id > 0 {
                    meta.id
                } else {
                    index as Id + 1
                },
                label: if meta.label.is_empty() {
                    format!("Fragment {}", index + 1)
                } else {
                    meta.label.clone()
                },
                language: if meta.language.is_empty() {
                    "plain_text".into()
                } else {
                    meta.language.clone()
                },
                value: String::new(),
            })
            .collect()
    } else {
        parsed_fragments
            .into_iter()
            .enumerate()
            .map(|(index, (label, language, value))| {
                let meta = frontmatter.contents.get(index);
                Fragment {
                    id: meta
                        .map(|meta| meta.id)
                        .filter(|id| *id > 0)
                        .unwrap_or(index as Id + 1),
                    label,
                    language,
                    value,
                }
            })
            .collect()
    };

    let inferred_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Untitled")
        .to_string();
    let now = 0;

    Ok(Snippet {
        id: frontmatter.id.filter(|id| *id > 0).unwrap_or(fallback_id),
        name: frontmatter
            .name
            .filter(|name| !name.is_empty())
            .unwrap_or(inferred_name),
        description: frontmatter.description,
        folder_id: frontmatter.folder_id,
        tags: frontmatter.tags.into_iter().filter(|id| *id > 0).collect(),
        fragments,
        is_favorites: frontmatter.is_favorites.unwrap_or(0),
        is_deleted: if is_trash_path(&path) {
            1
        } else {
            frontmatter.is_deleted.unwrap_or(0)
        },
        created_at: frontmatter.created_at.unwrap_or(now),
        pending_cloud_download: false,
        updated_at: frontmatter.updated_at.unwrap_or(now),
        path,
    })
}

fn fence_for(value: &str) -> String {
    let mut max_run = 0;
    let mut current = 0;
    for byte in value.bytes() {
        if byte == b'`' {
            current += 1;
            max_run = max_run.max(current);
        } else {
            current = 0;
        }
    }
    "`".repeat((max_run + 1).max(3))
}

fn yaml_without_document_marker<T: Serialize>(value: &T) -> Result<String, CoreError> {
    let yaml = serde_yaml::to_string(value)
        .map_err(|error| CoreError::Serialize(format!("could not serialize yaml: {error}")))?;
    Ok(yaml
        .strip_prefix("---\n")
        .unwrap_or(&yaml)
        .trim_end()
        .to_string())
}

/// Serialize a snippet in massCode's Markdown Vault format.
#[must_use]
pub fn serialize_snippet_markdown(snippet: &Snippet) -> String {
    let frontmatter = SnippetFrontmatter {
        contents: snippet
            .fragments
            .iter()
            .map(|fragment| Fragment {
                id: fragment.id,
                label: fragment.label.clone(),
                language: fragment.language.clone(),
                value: String::new(),
            })
            .collect(),
        created_at: Some(snippet.created_at),
        description: snippet.description.clone(),
        folder_id: snippet.folder_id,
        id: Some(snippet.id),
        is_deleted: Some(snippet.is_deleted),
        is_favorites: Some(snippet.is_favorites),
        name: Some(snippet.name.clone()),
        tags: snippet.tags.clone(),
        updated_at: Some(snippet.updated_at),
    };

    let yaml = yaml_without_document_marker(&frontmatter).unwrap_or_else(|_| "id: 0".into());
    let body = snippet
        .fragments
        .iter()
        .map(|fragment| {
            let label = fragment.label.replace(['\r', '\n'], " ");
            let label = if label.trim().is_empty() {
                "Fragment"
            } else {
                label.trim()
            };
            let language = if fragment.language.trim().is_empty() {
                "plain_text"
            } else {
                fragment.language.trim()
            };
            let fence = fence_for(&fragment.value);
            format!(
                "## Fragment: {label}\n{fence}{language}\n{}\n{fence}",
                fragment.value
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");

    if body.is_empty() {
        format!("---\n{yaml}\n---\n")
    } else {
        format!("---\n{yaml}\n---\n\n{body}\n")
    }
}

pub(crate) fn serialize_folder_metadata(folder: &crate::Folder) -> Result<String, CoreError> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct FolderMetadata<'a> {
        id: Id,
        created_at: u64,
        default_language: &'a str,
        icon: Option<&'a str>,
        name: &'a str,
        order_index: u64,
        updated_at: u64,
    }

    yaml_without_document_marker(&FolderMetadata {
        id: folder.id,
        created_at: folder.created_at,
        default_language: &folder.default_language,
        icon: folder.icon.as_deref(),
        name: &folder.name,
        order_index: folder.order_index,
        updated_at: folder.updated_at,
    })
    .map(|yaml| format!("{yaml}\n"))
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct FolderMetadataFile {
    pub created_at: Option<u64>,
    pub default_language: Option<String>,
    pub icon: Option<String>,
    pub id: Option<Id>,
    pub masscode_id: Option<Id>,
    pub name: Option<String>,
    pub order_index: Option<u64>,
    pub updated_at: Option<u64>,
}

pub(crate) fn parse_folder_metadata(source: &str) -> Result<FolderMetadataFile, CoreError> {
    serde_yaml::from_str(source)
        .map_err(|error| CoreError::Parse(format!("invalid folder metadata: {error}")))
}
