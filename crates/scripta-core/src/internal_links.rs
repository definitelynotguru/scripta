//! massCode internal-link parsing, resolution, and backlink rewriting.
//!
//! The syntax is the local-first `[[target|alias]]` format used by massCode
//! notes. Resolution intentionally prefers snippets, then notes, then HTTP
//! requests, and resolves duplicate bare note titles through the linker folder
//! ancestry before falling back to scan order.

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use crate::model::Id;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InternalLinkTargetKind {
    Snippet,
    Note,
    HttpRequest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternalLinkMatch {
    pub from: usize,
    pub to: usize,
    pub target: String,
    pub alias: Option<String>,
    pub basename: String,
    pub path_segments: Vec<String>,
    pub legacy_target: Option<(InternalLinkTargetKind, Id)>,
    pub planned_target: Option<InternalLinkTargetKind>,
}

impl InternalLinkMatch {
    #[must_use]
    pub fn label(&self) -> &str {
        self.alias.as_deref().unwrap_or(&self.target)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InternalLinkLookupItem {
    pub id: Id,
    pub kind: InternalLinkTargetKind,
    pub name: String,
    pub folder_path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteBacklinkLinker {
    pub id: Id,
    pub folder_path: String,
    pub content: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InternalLinkRewrite {
    Target(String),
    TargetAlias { target: String, alias: String },
}

#[must_use]
pub fn normalize_internal_link_lookup_key(value: &str) -> String {
    value.trim().to_lowercase()
}

#[must_use]
pub fn normalize_internal_link_folder_path(path: &str) -> String {
    path.split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

#[must_use]
pub fn escape_internal_link_part(value: &str) -> String {
    let mut result = String::new();
    for char in value.chars() {
        if matches!(char, '\\' | '|' | ']') {
            result.push('\\');
        }
        result.push(char);
    }
    result
}

fn unescape_link_part(value: &str) -> String {
    let mut result = String::new();
    let mut chars = value.chars().peekable();
    while let Some(char) = chars.next() {
        if char == '\\'
            && chars
                .peek()
                .is_some_and(|next| matches!(next, '\\' | '|' | ']'))
        {
            result.push(chars.next().expect("escaped link character"));
        } else {
            result.push(char);
        }
    }
    result
}

fn read_link_part(bytes: &[u8], mut index: usize) -> Option<(String, usize, u8)> {
    let mut raw = Vec::new();
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\n' || byte == b'\r' {
            return None;
        }
        if byte == b'\\' && index + 1 < bytes.len() {
            raw.push(byte);
            raw.push(bytes[index + 1]);
            index += 2;
            continue;
        }
        if byte == b'|' {
            return String::from_utf8(raw)
                .ok()
                .map(|value| (value, index + 1, b'|'));
        }
        if byte == b']' && bytes.get(index + 1) == Some(&b']') {
            return String::from_utf8(raw)
                .ok()
                .map(|value| (value, index + 2, b']'));
        }
        raw.push(byte);
        index += 1;
    }
    None
}

fn planned_link_target(target: &str) -> Option<InternalLinkTargetKind> {
    match target {
        "masscode:planned:note" => Some(InternalLinkTargetKind::Note),
        "masscode:planned:snippet" => Some(InternalLinkTargetKind::Snippet),
        "masscode:planned:http-request" => Some(InternalLinkTargetKind::HttpRequest),
        _ => None,
    }
}

#[must_use]
pub fn split_internal_link_target(target: &str) -> (&str, Vec<&str>) {
    static LEGACY_TARGET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(?:snippet|note|http-request):\d+$").expect("legacy target regex")
    });
    if target.is_empty() || LEGACY_TARGET.is_match(target) {
        return (target, Vec::new());
    }
    let segments = target
        .split('/')
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    let basename = segments.last().copied().unwrap_or("");
    let path_len = segments.len().saturating_sub(1);
    (basename, segments.into_iter().take(path_len).collect())
}

fn parse_internal_link_at(text: &str, from: usize) -> Option<InternalLinkMatch> {
    let bytes = text.as_bytes();
    if bytes.get(from..from + 2) != Some(b"[[") {
        return None;
    }
    let (raw_target, mut to, separator) = read_link_part(bytes, from + 2)?;
    let target = unescape_link_part(&raw_target);
    if target.is_empty() {
        return None;
    }
    let mut alias = None;
    if separator == b'|' {
        let (raw_alias, alias_end, alias_separator) = read_link_part(bytes, to)?;
        if alias_separator != b']' {
            return None;
        }
        let parsed_alias = unescape_link_part(&raw_alias);
        if parsed_alias.is_empty() {
            return None;
        }
        alias = Some(parsed_alias);
        to = alias_end;
    }
    static TYPED_TARGET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(snippet|note|http-request):(\d+)$").expect("typed link regex")
    });
    let legacy_target = TYPED_TARGET.captures(&target).and_then(|captures| {
        let kind = match captures.get(1)?.as_str() {
            "snippet" => InternalLinkTargetKind::Snippet,
            "http-request" => InternalLinkTargetKind::HttpRequest,
            _ => InternalLinkTargetKind::Note,
        };
        Some((kind, captures.get(2)?.as_str().parse::<Id>().ok()?))
    });
    let (basename, path_segments) = split_internal_link_target(&target);
    Some(InternalLinkMatch {
        from,
        to,
        planned_target: planned_link_target(&target),
        basename: basename.to_string(),
        path_segments: path_segments.into_iter().map(str::to_string).collect(),
        legacy_target,
        target,
        alias,
    })
}

#[must_use]
pub fn find_internal_links(text: &str) -> Vec<InternalLinkMatch> {
    let bytes = text.as_bytes();
    let mut matches = Vec::new();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] != b'[' || bytes[index + 1] != b'[' {
            index += 1;
            continue;
        }
        if let Some(link) = parse_internal_link_at(text, index) {
            index = link.to;
            matches.push(link);
        } else {
            index += 1;
        }
    }
    matches
}

#[must_use]
pub fn build_internal_link_markdown(target: &str, label: Option<&str>) -> String {
    let escaped_target = escape_internal_link_part(target);
    if label.is_none_or(|label| label.is_empty() || label == target) {
        format!("[[{escaped_target}]]")
    } else {
        format!(
            "[[{escaped_target}|{}]]",
            escape_internal_link_part(label.expect("checked"))
        )
    }
}

pub fn rewrite_internal_links(
    text: &str,
    mut map_match: impl FnMut(&InternalLinkMatch) -> Option<InternalLinkRewrite>,
) -> Option<String> {
    let matches = find_internal_links(text);
    let mut result = String::new();
    let mut cursor = 0;
    let mut changed = false;
    for link in matches {
        if link.planned_target.is_some() {
            continue;
        }
        let Some(rewrite) = map_match(&link) else {
            continue;
        };
        result.push_str(&text[cursor..link.from]);
        match rewrite {
            InternalLinkRewrite::Target(target) => {
                result.push_str(&build_internal_link_markdown(
                    &target,
                    link.alias.as_deref(),
                ));
            }
            InternalLinkRewrite::TargetAlias { target, alias } => {
                result.push_str(&build_internal_link_markdown(&target, Some(&alias)));
            }
        }
        cursor = link.to;
        changed = true;
    }
    if !changed {
        return None;
    }
    result.push_str(&text[cursor..]);
    Some(result)
}

fn link_path_key<'a>(segments: impl IntoIterator<Item = &'a str>, basename: &'a str) -> String {
    segments
        .into_iter()
        .chain(std::iter::once(basename))
        .map(normalize_internal_link_lookup_key)
        .collect::<Vec<_>>()
        .join("/")
}

fn candidate_link_path_key(item: &InternalLinkLookupItem) -> String {
    let normalized = normalize_internal_link_folder_path(&item.folder_path);
    let segments = normalized
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    link_path_key(segments, &item.name)
}

fn folder_ancestor_walk(folder_path: &str) -> Vec<String> {
    let normalized = normalize_internal_link_folder_path(folder_path);
    if normalized.is_empty() {
        return vec![String::new()];
    }
    let segments = normalized.split('/').collect::<Vec<_>>();
    (0..=segments.len())
        .rev()
        .map(|len| segments[..len].join("/"))
        .collect()
}

#[must_use]
pub fn resolve_internal_link_target(
    target: &str,
    items: &[InternalLinkLookupItem],
    linker_folder_path: &str,
) -> Option<(InternalLinkTargetKind, Id)> {
    if planned_link_target(target).is_some() {
        return None;
    }
    let (basename, path_segments) = split_internal_link_target(target);
    if basename.is_empty() {
        return None;
    }
    if !path_segments.is_empty() {
        let target_path = link_path_key(path_segments, basename);
        return items
            .iter()
            .find(|item| {
                matches!(
                    item.kind,
                    InternalLinkTargetKind::Note | InternalLinkTargetKind::HttpRequest
                ) && candidate_link_path_key(item) == target_path
            })
            .map(|item| (item.kind, item.id));
    }
    let normalized = normalize_internal_link_lookup_key(basename);
    if let Some(snippet) = items.iter().find(|item| {
        item.kind == InternalLinkTargetKind::Snippet
            && normalize_internal_link_lookup_key(&item.name) == normalized
    }) {
        return Some((snippet.kind, snippet.id));
    }
    let note_candidates = items
        .iter()
        .filter(|item| {
            item.kind == InternalLinkTargetKind::Note
                && normalize_internal_link_lookup_key(&item.name) == normalized
        })
        .collect::<Vec<_>>();
    if note_candidates.is_empty() {
        return items
            .iter()
            .find(|item| {
                item.kind == InternalLinkTargetKind::HttpRequest
                    && normalize_internal_link_lookup_key(&item.name) == normalized
            })
            .map(|item| (item.kind, item.id));
    }
    if note_candidates.len() == 1 {
        return Some((note_candidates[0].kind, note_candidates[0].id));
    }
    for ancestor in folder_ancestor_walk(linker_folder_path) {
        if let Some(candidate) = note_candidates.iter().find(|candidate| {
            normalize_internal_link_folder_path(&candidate.folder_path) == ancestor
        }) {
            return Some((candidate.kind, candidate.id));
        }
    }
    Some((note_candidates[0].kind, note_candidates[0].id))
}

fn lookup_key_counts(items: &[InternalLinkLookupItem]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for item in items {
        *counts
            .entry(normalize_internal_link_lookup_key(&item.name))
            .or_insert(0) += 1;
    }
    counts
}

fn shortest_unique_link_target(
    name: &str,
    folder_path: &str,
    counts: &HashMap<String, usize>,
) -> String {
    let collision = counts
        .get(&normalize_internal_link_lookup_key(name))
        .copied()
        .unwrap_or(0)
        > 1;
    if !collision || folder_path.is_empty() {
        name.to_string()
    } else {
        format!("{folder_path}/{name}")
    }
}

fn linker_content<'a>(
    linkers: &'a [NoteBacklinkLinker],
    rewritten: &'a BTreeMap<Id, String>,
    id: Id,
) -> Option<&'a str> {
    rewritten.get(&id).map(String::as_str).or_else(|| {
        linkers
            .iter()
            .find(|linker| linker.id == id)
            .map(|linker| linker.content.as_str())
    })
}

/// Rewrite backlinks after a note rename or folder move. `pre_items` must
/// contain the updated note under its previous name/path, while `post_items`
/// and `linkers` describe the post-update state.
#[must_use]
pub fn rewrite_backlinks_after_note_update(
    pre_items: &[InternalLinkLookupItem],
    post_items: &[InternalLinkLookupItem],
    linkers: &[NoteBacklinkLinker],
    updated_note_id: Id,
    previous_name: &str,
    next_name: &str,
    previous_folder_path: &str,
    next_folder_path: &str,
) -> BTreeMap<Id, String> {
    let previous_key = normalize_internal_link_lookup_key(previous_name);
    if previous_key.is_empty() {
        return BTreeMap::new();
    }
    let name_changed = previous_key != normalize_internal_link_lookup_key(next_name);
    let folder_changed = normalize_internal_link_folder_path(previous_folder_path)
        != normalize_internal_link_folder_path(next_folder_path);
    if !name_changed && !folder_changed {
        return BTreeMap::new();
    }

    let counts = lookup_key_counts(post_items);
    let updated_target = shortest_unique_link_target(next_name, next_folder_path, &counts);
    let mut rewritten = BTreeMap::new();
    for linker in linkers {
        if linker.id == updated_note_id {
            continue;
        }
        let next = rewrite_internal_links(&linker.content, |link| {
            if link.legacy_target.is_some() {
                return None;
            }
            let resolved =
                resolve_internal_link_target(&link.target, pre_items, &linker.folder_path)?;
            (resolved.0 == InternalLinkTargetKind::Note && resolved.1 == updated_note_id)
                .then(|| InternalLinkRewrite::Target(updated_target.clone()))
        });
        if let Some(content) = next {
            rewritten.insert(linker.id, content);
        }
    }

    if name_changed {
        let next_key = normalize_internal_link_lookup_key(next_name);
        let conflict_ids = post_items
            .iter()
            .filter(|item| {
                item.kind == InternalLinkTargetKind::Note
                    && item.id != updated_note_id
                    && normalize_internal_link_lookup_key(&item.name) == next_key
            })
            .map(|item| item.id)
            .collect::<Vec<_>>();
        promote_bare_backlinks_on_conflict(
            pre_items,
            post_items,
            linkers,
            &conflict_ids,
            &mut rewritten,
        );
    }
    rewritten
}

fn promote_bare_backlinks_on_conflict(
    pre_items: &[InternalLinkLookupItem],
    post_items: &[InternalLinkLookupItem],
    linkers: &[NoteBacklinkLinker],
    conflict_note_ids: &[Id],
    rewritten: &mut BTreeMap<Id, String>,
) {
    let counts = lookup_key_counts(post_items);
    for conflict_id in conflict_note_ids {
        let Some(target_item) = post_items
            .iter()
            .find(|item| item.kind == InternalLinkTargetKind::Note && item.id == *conflict_id)
        else {
            continue;
        };
        if target_item.folder_path.is_empty() {
            continue;
        }
        let target_key = normalize_internal_link_lookup_key(&target_item.name);
        if counts.get(&target_key).copied().unwrap_or(0) <= 1 {
            continue;
        }
        let new_target = format!("{}/{}", target_item.folder_path, target_item.name);
        for linker in linkers {
            if linker.id == *conflict_id {
                continue;
            }
            let Some(current) = linker_content(linkers, rewritten, linker.id) else {
                continue;
            };
            let next = rewrite_internal_links(current, |link| {
                if link.legacy_target.is_some() || !link.path_segments.is_empty() {
                    return None;
                }
                if normalize_internal_link_lookup_key(&link.basename) != target_key {
                    return None;
                }
                let resolved =
                    resolve_internal_link_target(&link.target, pre_items, &linker.folder_path)?;
                (resolved.0 == InternalLinkTargetKind::Note && resolved.1 == *conflict_id)
                    .then(|| InternalLinkRewrite::Target(new_target.clone()))
            });
            if let Some(content) = next {
                rewritten.insert(linker.id, content);
            }
        }
    }
}

/// Rewrite path-based backlinks after one or more note folder paths changed.
/// `linkers` must carry the pre-update linker folder paths; post-update note
/// identities and paths are inferred by comparing `pre_items` with `post_items`.
#[must_use]
pub fn rewrite_backlinks_after_folder_update(
    pre_items: &[InternalLinkLookupItem],
    post_items: &[InternalLinkLookupItem],
    linkers: &[NoteBacklinkLinker],
) -> BTreeMap<Id, String> {
    let pre_notes = pre_items
        .iter()
        .filter(|item| item.kind == InternalLinkTargetKind::Note)
        .map(|item| (item.id, item))
        .collect::<HashMap<_, _>>();
    let post_notes = post_items
        .iter()
        .filter(|item| item.kind == InternalLinkTargetKind::Note)
        .map(|item| (item.id, item))
        .collect::<HashMap<_, _>>();
    let affected = post_notes
        .iter()
        .filter_map(|(id, post)| {
            pre_notes.get(id).and_then(|pre| {
                (normalize_internal_link_folder_path(&pre.folder_path)
                    != normalize_internal_link_folder_path(&post.folder_path))
                .then_some(*id)
            })
        })
        .collect::<std::collections::BTreeSet<_>>();
    if affected.is_empty() {
        return BTreeMap::new();
    }
    let counts = lookup_key_counts(post_items);
    let mut rewritten = BTreeMap::new();
    for linker in linkers {
        let next = rewrite_internal_links(&linker.content, |link| {
            if link.legacy_target.is_some() || link.path_segments.is_empty() {
                return None;
            }
            let resolved =
                resolve_internal_link_target(&link.target, pre_items, &linker.folder_path)?;
            if resolved.0 != InternalLinkTargetKind::Note || !affected.contains(&resolved.1) {
                return None;
            }
            let target_item = post_notes.get(&resolved.1)?;
            let new_target =
                shortest_unique_link_target(&target_item.name, &target_item.folder_path, &counts);
            (new_target != link.target).then_some(InternalLinkRewrite::Target(new_target))
        });
        if let Some(content) = next {
            rewritten.insert(linker.id, content);
        }
    }
    rewritten
}

/// Promote bare backlinks of pre-existing notes after creating a colliding note.
#[must_use]
pub fn promote_bare_backlinks_after_note_create(
    pre_items: &[InternalLinkLookupItem],
    post_items: &[InternalLinkLookupItem],
    linkers: &[NoteBacklinkLinker],
    new_note_id: Id,
) -> BTreeMap<Id, String> {
    let Some(new_note) = post_items
        .iter()
        .find(|item| item.kind == InternalLinkTargetKind::Note && item.id == new_note_id)
    else {
        return BTreeMap::new();
    };
    let key = normalize_internal_link_lookup_key(&new_note.name);
    let conflict_ids = post_items
        .iter()
        .filter(|item| {
            item.kind == InternalLinkTargetKind::Note
                && item.id != new_note_id
                && normalize_internal_link_lookup_key(&item.name) == key
        })
        .map(|item| item.id)
        .collect::<Vec<_>>();
    let mut rewritten = BTreeMap::new();
    promote_bare_backlinks_on_conflict(
        pre_items,
        post_items,
        linkers,
        &conflict_ids,
        &mut rewritten,
    );
    rewritten
}
