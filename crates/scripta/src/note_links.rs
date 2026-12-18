//! Note linking machinery: link picker matching/insertion, internal-link lookup, input transforms, outgoing/external link analysis and rows. Extracted from main.rs.

pub(crate) use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::notes_ui::*;

#[derive(Clone, Debug)]
pub(crate) struct NoteLinkPickerItem {
    pub(crate) kind: NoteLinkItemKind,
    pub(crate) id: Option<Id>,
    pub(crate) name: String,
    pub(crate) location: String,
    pub(crate) folder_path: String,
}

pub(crate) fn note_link_picker_match(text: &str, caret: usize) -> Option<(usize, usize, String)> {
    if caret > text.len() || !text.is_char_boundary(caret) {
        return None;
    }
    let before = &text[..caret];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    let line = &before[line_start..];
    let trigger = line.rfind("[[")?;
    let query = &line[trigger + 2..];
    if query.contains(']') || query.contains('|') {
        return None;
    }
    Some((line_start + trigger, caret, query.to_string()))
}

pub(crate) fn note_link_items(s: &State, query: &str) -> Vec<NoteLinkPickerItem> {
    let needle = query.trim().to_lowercase();
    let matches = |name: &str| needle.is_empty() || name.to_lowercase().contains(&needle);
    let mut items = Vec::new();
    for snippet in s
        .vault_snap
        .snippets()
        .iter()
        .filter(|snippet| snippet.is_deleted == 0 && matches(&snippet.name))
    {
        let location = snippet
            .folder_id
            .and_then(|id| s.vault_snap.folders().iter().find(|folder| folder.id == id))
            .map_or("Inbox".into(), |folder| folder.name.clone());
        items.push(NoteLinkPickerItem {
            kind: NoteLinkItemKind::Snippet,
            id: Some(snippet.id),
            name: snippet.name.clone(),
            location,
            folder_path: String::new(),
        });
    }
    for request in s
        .http_snap
        .requests()
        .iter()
        .filter(|request| request.is_deleted == 0 && matches(&request.name))
    {
        let location = request
            .folder_id
            .and_then(|id| s.http_snap.folders().iter().find(|folder| folder.id == id))
            .map_or("HTTP".into(), |folder| folder.name.clone());
        items.push(NoteLinkPickerItem {
            kind: NoteLinkItemKind::HttpRequest,
            id: Some(request.id),
            name: request.name.clone(),
            location,
            folder_path: http_folder_path(&s.http_snap, request.folder_id),
        });
    }
    for note in s
        .notes_snap
        .notes()
        .iter()
        .filter(|note| note.is_deleted == 0 && matches(&note.name))
    {
        let location = note
            .folder_id
            .and_then(|id| s.notes_snap.folders().iter().find(|folder| folder.id == id))
            .map_or("Inbox".into(), |folder| folder.name.clone());
        items.push(NoteLinkPickerItem {
            kind: NoteLinkItemKind::Note,
            id: Some(note.id),
            name: note.name.clone(),
            location,
            folder_path: note_folder_path(&s.notes_snap, note.folder_id),
        });
    }
    items.truncate(18);
    if !query.trim().is_empty() {
        for (kind, label) in [
            (NoteLinkItemKind::PlannedNote, "note"),
            (NoteLinkItemKind::PlannedSnippet, "snippet"),
            (NoteLinkItemKind::PlannedHttpRequest, "HTTP request"),
        ] {
            items.push(NoteLinkPickerItem {
                kind,
                id: None,
                name: format!("Create {label} \"{}\"", query.trim()),
                location: "Planned link".into(),
                folder_path: String::new(),
            });
        }
    }
    items
}

fn encode_link_part(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace(']', "\\]")
}

pub(crate) fn write_shared_asset(
    vault_root: &std::path::Path,
    bytes: &[u8],
    extension: &str,
) -> std::result::Result<String, String> {
    let assets = vault_root.join("assets");
    std::fs::create_dir_all(&assets)
        .map_err(|error| format!("could not create assets directory: {error}"))?;
    for _ in 0..100 {
        let random = uuid::Uuid::new_v4();
        let id = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&random.as_bytes()[..12]);
        let file_name = format!("{id}{extension}");
        let destination = assets.join(&file_name);
        if destination.exists() {
            continue;
        }
        std::fs::write(&destination, bytes)
            .map_err(|error| format!("could not write shared asset: {error}"))?;
        return Ok(format!("assets/{file_name}"));
    }
    Err("could not allocate a unique shared asset name".into())
}

pub(crate) fn note_link_insert_text(item: &NoteLinkPickerItem, items: &[NoteLinkPickerItem]) -> String {
    if item.id.is_none() {
        let kind = match item.kind {
            NoteLinkItemKind::PlannedSnippet => "snippet",
            NoteLinkItemKind::PlannedHttpRequest => "http-request",
            _ => "note",
        };
        let title = item
            .name
            .strip_prefix("Create note \"")
            .or_else(|| item.name.strip_prefix("Create snippet \""))
            .or_else(|| item.name.strip_prefix("Create HTTP request \""))
            .and_then(|name| name.strip_suffix('"'))
            .unwrap_or(&item.name);
        return format!("[[masscode:planned:{kind}|{}]]", encode_link_part(title));
    }
    let id = item.id.expect("stored internal link id");
    if item.kind == NoteLinkItemKind::HttpRequest {
        return format!("[[http-request:{}|{}]]", id, encode_link_part(&item.name));
    }
    let normalized = item.name.trim().to_lowercase();
    let cross_type_collision = items.iter().any(|candidate| {
        candidate.id != item.id
            && candidate.id.is_some()
            && candidate.kind != item.kind
            && candidate.name.trim().eq_ignore_ascii_case(&normalized)
    });
    if item.kind == NoteLinkItemKind::Note && cross_type_collision {
        return format!("[[note:{}|{}]]", id, encode_link_part(&item.name));
    }
    let same_type_collision = items.iter().any(|candidate| {
        candidate.id != item.id
            && candidate.id.is_some()
            && candidate.kind == item.kind
            && candidate.name.trim().eq_ignore_ascii_case(&normalized)
    });
    if item.kind == NoteLinkItemKind::Note && same_type_collision && !item.folder_path.is_empty() {
        return format!(
            "[[{}/{}]]",
            encode_link_part(&item.folder_path),
            encode_link_part(&item.name)
        );
    }
    format!("[[{}]]", encode_link_part(&item.name))
}

fn encode_note_link_text(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

pub(crate) fn decode_note_link_text(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(&value[index + 1..index + 3], 16)
        {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).unwrap_or_else(|_| value.into())
}

pub(crate) fn note_folder_path(notes: &scripta_core::NotesSnapshot, folder_id: Option<Id>) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..32 {
        let Some(id) = current else { break };
        let Some(folder) = notes.folders().iter().find(|folder| folder.id == id) else {
            break;
        };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

pub(crate) fn http_folder_path(http: &scripta_core::HttpSnapshot, folder_id: Option<Id>) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..32 {
        let Some(id) = current else { break };
        let Some(folder) = http.folders().iter().find(|folder| folder.id == id) else {
            break;
        };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

fn snippet_folder_path(vault: &scripta_core::VaultSnapshot, folder_id: Option<Id>) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..32 {
        let Some(id) = current else { break };
        let Some(folder) = vault.folders().iter().find(|folder| folder.id == id) else {
            break;
        };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join("/")
}

pub(crate) fn internal_link_lookup_items(s: &State) -> Vec<InternalLinkLookupItem> {
    let mut items = Vec::new();
    for snippet in s
        .vault_snap
        .snippets()
        .iter()
        .filter(|snippet| snippet.is_deleted == 0)
    {
        items.push(InternalLinkLookupItem {
            id: snippet.id,
            kind: InternalLinkTargetKind::Snippet,
            name: snippet.name.clone(),
            folder_path: snippet_folder_path(&s.vault_snap, snippet.folder_id),
        });
    }
    for request in s
        .http_snap
        .requests()
        .iter()
        .filter(|request| request.is_deleted == 0)
    {
        items.push(InternalLinkLookupItem {
            id: request.id,
            kind: InternalLinkTargetKind::HttpRequest,
            name: request.name.clone(),
            folder_path: http_folder_path(&s.http_snap, request.folder_id),
        });
    }
    for note in s.notes_snap.notes().iter().filter(|note| note.is_deleted == 0) {
        items.push(InternalLinkLookupItem {
            id: note.id,
            kind: InternalLinkTargetKind::Note,
            name: note.name.clone(),
            folder_path: note_folder_path(&s.notes_snap, note.folder_id),
        });
    }
    items
}

pub(crate) fn internal_link_markdown_replacement(
    link: &InternalLinkMatch,
    items: &[InternalLinkLookupItem],
    linker_folder_path: &str,
) -> String {
    static TYPED_TARGET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^(snippet|note|http-request):(\d+)$").expect("typed link regex")
    });
    let label = link.alias.clone().unwrap_or_else(|| link.target.clone());
    if let Some(kind) = link
        .target
        .strip_prefix("masscode:planned:")
        .filter(|kind| matches!(*kind, "note" | "snippet" | "http-request"))
    {
        format!(
            "[{label}](masscode-planned:{kind}:{})",
            encode_note_link_text(&label)
        )
    } else if let Some(typed) = TYPED_TARGET.captures(&link.target) {
        let kind = typed.get(1).map_or("", |kind| kind.as_str());
        let id = typed.get(2).map_or("", |id| id.as_str());
        let scheme = match kind {
            "snippet" => "masscode-snippet",
            "http-request" => "masscode-http",
            _ => "masscode-note",
        };
        format!("[{label}]({scheme}:{id})")
    } else if let Some((kind, id)) =
        resolve_internal_link_target(&link.target, items, linker_folder_path)
    {
        let scheme = match kind {
            InternalLinkTargetKind::Snippet => "masscode-snippet",
            InternalLinkTargetKind::HttpRequest => "masscode-http",
            InternalLinkTargetKind::Note => "masscode-note",
        };
        format!("[{label}]({scheme}:{id})")
    } else {
        let (basename, _) = split_internal_link_target(&link.target);
        let missing_label = if link.alias.is_some() {
            label.as_str()
        } else {
            basename
        };
        format!(
            "[{label}](masscode-note:missing:{})",
            encode_note_link_text(missing_label)
        )
    }
}

pub(crate) fn note_link_transform(s: &State) -> (InputTransform, String) {
    let items = internal_link_lookup_items(s);
    let linker_folder_path = s
        .selected_note_obj()
        .map(|note| note_folder_path(&s.notes_snap, note.folder_id))
        .unwrap_or_default();
    let item_count = items.len();
    let key = format!("links:{item_count}");
    let transform = InputTransform::new(move |source| {
        static CALLOUT: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?im)^\s*>\s*(\[!(NOTE|IMPORTANT|WARNING|TODO)\])")
                .expect("callout transform regex")
        });
        let mut edits = Vec::new();
        for link in find_internal_links(source) {
            let replacement =
                internal_link_markdown_replacement(&link, &items, &linker_folder_path);
            edits.push(InputEdit::new(link.from..link.to, replacement));
        }
        for captures in CALLOUT.captures_iter(source) {
            let Some(marker) = captures.get(1) else {
                continue;
            };
            let title = match captures
                .get(2)
                .map(|kind| kind.as_str().to_ascii_uppercase())
                .as_deref()
            {
                Some("TODO") => "Todo",
                Some("IMPORTANT") => "Important",
                Some("WARNING") => "Warning",
                _ => "Note",
            };
            edits.push(InputEdit::new(marker.start()..marker.end(), title));
        }
        edits
    })
    .key(key.clone());
    (transform, key)
}

pub(crate) fn note_link_targets(content: &str, notes: &scripta_core::NotesSnapshot) -> Vec<Id> {
    static MARKDOWN_NOTE_LINK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"masscode-note:(\d+)").expect("note markdown link regex")
    });
    let mut targets = Vec::new();
    for link in find_internal_links(content) {
        let resolved = link
            .target
            .strip_prefix("note:")
            .and_then(|id| id.parse::<Id>().ok())
            .filter(|id| notes.note(*id).is_some())
            .or_else(|| {
                let (basename, _) = split_internal_link_target(&link.target);
                notes
                    .notes()
                    .iter()
                    .find(|note| note.name.eq_ignore_ascii_case(basename))
                    .map(|note| note.id)
            });
        if let Some(id) = resolved
            && !targets.contains(&id)
        {
            targets.push(id);
        }
    }
    for capture in MARKDOWN_NOTE_LINK.captures_iter(content) {
        if let Some(id) = capture.get(1).and_then(|id| id.as_str().parse::<Id>().ok())
            && notes.note(id).is_some()
            && !targets.contains(&id)
        {
            targets.push(id);
        }
    }
    targets
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoteOutgoingStatus {
    Linked,
    Planned,
    Missing,
}

#[derive(Clone, Debug)]
pub(crate) struct NoteOutgoingLink {
    key: String,
    status: NoteOutgoingStatus,
    kind: Option<InternalLinkTargetKind>,
    id: Option<Id>,
    name: String,
    path: String,
    encoded_name: String,
    aliases: Vec<String>,
    occurrences: Vec<InternalLinkMatch>,
}

pub(crate) fn outgoing_internal_links(s: &State, note: &Note, content: &str) -> Vec<NoteOutgoingLink> {
    let items = internal_link_lookup_items(s);
    let linker_folder_path = note_folder_path(&s.notes_snap, note.folder_id);
    let mut rows: Vec<NoteOutgoingLink> = Vec::new();
    for link in find_internal_links(content) {
        let mut row = if let Some(kind_name) = link
            .target
            .strip_prefix("masscode:planned:")
            .filter(|kind| matches!(*kind, "note" | "snippet" | "http-request"))
        {
            let kind = match kind_name {
                "snippet" => InternalLinkTargetKind::Snippet,
                "http-request" => InternalLinkTargetKind::HttpRequest,
                _ => InternalLinkTargetKind::Note,
            };
            let name = link.alias.clone().unwrap_or_else(|| kind_name.to_string());
            NoteOutgoingLink {
                key: String::new(),
                status: NoteOutgoingStatus::Planned,
                kind: Some(kind),
                id: None,
                encoded_name: encode_note_link_text(&name),
                name,
                path: "Planned link".into(),
                aliases: Vec::new(),
                occurrences: Vec::new(),
            }
        } else if let Some((kind_name, id_text)) = link.target.split_once(':')
            && matches!(kind_name, "note" | "snippet" | "http-request")
            && let Ok(id) = id_text.parse::<Id>()
        {
            let kind = match kind_name {
                "snippet" => InternalLinkTargetKind::Snippet,
                "http-request" => InternalLinkTargetKind::HttpRequest,
                _ => InternalLinkTargetKind::Note,
            };
            if let Some(item) = items.iter().find(|item| item.kind == kind && item.id == id) {
                NoteOutgoingLink {
                    key: String::new(),
                    status: NoteOutgoingStatus::Linked,
                    kind: Some(kind),
                    id: Some(id),
                    name: item.name.clone(),
                    path: item.folder_path.clone(),
                    encoded_name: String::new(),
                    aliases: Vec::new(),
                    occurrences: Vec::new(),
                }
            } else {
                NoteOutgoingLink {
                    key: String::new(),
                    status: NoteOutgoingStatus::Missing,
                    kind: Some(kind),
                    id: None,
                    name: link.alias.clone().unwrap_or_else(|| link.target.clone()),
                    path: String::new(),
                    encoded_name: String::new(),
                    aliases: Vec::new(),
                    occurrences: Vec::new(),
                }
            }
        } else if let Some((kind, id)) =
            resolve_internal_link_target(&link.target, &items, &linker_folder_path)
        {
            let item = items
                .iter()
                .find(|item| item.kind == kind && item.id == id)
                .expect("resolved internal link item");
            NoteOutgoingLink {
                key: String::new(),
                status: NoteOutgoingStatus::Linked,
                kind: Some(kind),
                id: Some(id),
                name: item.name.clone(),
                path: item.folder_path.clone(),
                encoded_name: String::new(),
                aliases: Vec::new(),
                occurrences: Vec::new(),
            }
        } else {
            let (basename, _) = split_internal_link_target(&link.target);
            NoteOutgoingLink {
                key: String::new(),
                status: NoteOutgoingStatus::Missing,
                kind: None,
                id: None,
                name: link.alias.clone().unwrap_or_else(|| basename.to_string()),
                path: String::new(),
                encoded_name: String::new(),
                aliases: Vec::new(),
                occurrences: Vec::new(),
            }
        };
        row.key = match row.status {
            NoteOutgoingStatus::Linked => {
                format!("linked:{:?}:{}", row.kind, row.id.unwrap_or_default())
            }
            NoteOutgoingStatus::Planned => format!(
                "planned:{}:{}",
                link.target,
                link.alias.clone().unwrap_or_default()
            ),
            NoteOutgoingStatus::Missing => format!("missing:{}", link.target),
        };
        if row.status != NoteOutgoingStatus::Planned
            && let Some(alias) = &link.alias
            && alias != &row.name
        {
            row.aliases.push(alias.clone());
        }
        row.occurrences.push(link.clone());
        if let Some(existing) = rows.iter_mut().find(|existing| existing.key == row.key) {
            if let Some(alias) = &link.alias
                && existing.status != NoteOutgoingStatus::Planned
                && alias != &existing.name
                && !existing.aliases.contains(alias)
            {
                existing.aliases.push(alias.clone());
            }
            existing.occurrences.push(link);
            continue;
        }
        rows.push(row);
    }
    rows
}

fn outgoing_internal_link_rows(rows_data: &[NoteOutgoingLink], section: &str) -> El {
    let mut rows = col()
        .key(format!("note-{section}-internal-rows"))
        .w_full()
        .gap(1.0);
    if rows_data.is_empty() {
        rows = rows.child(
            text("No outgoing links")
                .font(type_::LABEL)
                .color(MC.faint)
                .px(2.0),
        );
    }
    for (index, link) in rows_data.iter().enumerate() {
        let status = link.status;
        let kind = link.kind;
        let encoded_name = link.encoded_name.clone();
        let reveal_key = link.key.clone();
        let positions = link
            .occurrences
            .iter()
            .map(|occurrence| occurrence.from)
            .collect::<Vec<_>>();
        let glyph = match kind.unwrap_or(InternalLinkTargetKind::Note) {
            InternalLinkTargetKind::Snippet => &icons::CODE,
            InternalLinkTargetKind::HttpRequest => &icons::SEND,
            InternalLinkTargetKind::Note => &icons::NOTEBOOK,
        };
        let status_label = match status {
            NoteOutgoingStatus::Linked => {
                if link.path.is_empty() {
                    "Inbox".to_string()
                } else {
                    link.path.clone()
                }
            }
            NoteOutgoingStatus::Planned => match kind.unwrap_or(InternalLinkTargetKind::Note) {
                InternalLinkTargetKind::Snippet => "Snippet".into(),
                InternalLinkTargetKind::HttpRequest => "HTTP request".into(),
                InternalLinkTargetKind::Note => "Note".into(),
            },
            NoteOutgoingStatus::Missing => match kind {
                Some(InternalLinkTargetKind::Snippet) => "Snippet".into(),
                Some(InternalLinkTargetKind::HttpRequest) => "HTTP request".into(),
                Some(InternalLinkTargetKind::Note) => "Note".into(),
                None => link.name.clone(),
            },
        };
        let mut text_column = col()
            .key(format!("note-{section}-internal-text-{index}"))
            .w(0.0)
            .grow(1.0)
            .gap(1.0)
            .child(
                text(link.name.clone())
                    .font(type_::LABEL)
                    .color(MC.text)
                    .truncate(),
            );
        for alias in &link.aliases {
            text_column = text_column.child(
                text(format!("Label in note: {alias}"))
                    .font(type_::SECTION)
                    .color(MC.faint)
                    .truncate(),
            );
        }
        text_column = text_column.child(
            text(status_label)
                .font(type_::SECTION)
                .color(if status == NoteOutgoingStatus::Missing {
                    MC.danger
                } else {
                    MC.faint
                })
                .truncate(),
        );
        rows = rows.child(
            row()
                .key(format!("note-{section}-internal-{index}"))
                .w_full()
                .min_h(36.0)
                .px(4.0)
                .py(4.0)
                .center_y()
                .gap(4.0)
                .border_sides([0.0, 0.0, 0.5, 0.0], MC.border)
                .child(
                    row()
                        .key(format!("note-{section}-internal-content-{index}"))
                        .w(0.0)
                        .grow(1.0)
                        .min_h(28.0)
                        .px(4.0)
                        .center_y()
                        .gap(5.0)
                        .child(
                            icon(glyph, 11.0).color(if status == NoteOutgoingStatus::Missing {
                                MC.danger
                            } else {
                                MC.accent
                            }),
                        )
                        .child(text_column),
                )
                .child(
                    row()
                        .key(format!("note-{section}-internal-actions-{index}"))
                        .shrink()
                        .center_y()
                        .gap(1.0)
                        .child(
                            text(format!("×{}", link.occurrences.len()))
                                .font(type_::SECTION)
                                .color(MC.faint),
                        )
                        .child(
                            row()
                                .key(format!("note-{section}-internal-reveal-{index}"))
                                .role("button")
                                .label(format!("Find {} in note", link.name))
                                .focusable(true)
                                .w(24.0)
                                .h(24.0)
                                .center()
                                .radius(4.0)
                                .fill(Color::TRANSPARENT)
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    if status == NoteOutgoingStatus::Planned && tx.mods().cmd {
                                        s.activate_planned_internal_link(
                                            match kind.unwrap_or(InternalLinkTargetKind::Note) {
                                                InternalLinkTargetKind::Snippet => "snippet",
                                                InternalLinkTargetKind::HttpRequest => {
                                                    "http-request"
                                                }
                                                InternalLinkTargetKind::Note => "note",
                                            },
                                            &encoded_name,
                                            tx,
                                        );
                                        return;
                                    }
                                    if positions.is_empty() {
                                        return;
                                    }
                                    let occurrence_index = s
                                        .note_link_occurrence_indexes
                                        .get(&reveal_key)
                                        .copied()
                                        .unwrap_or(0)
                                        % positions.len();
                                    s.reveal_note_editor_position(positions[occurrence_index], tx);
                                    s.note_link_occurrence_indexes
                                        .insert(reveal_key.clone(), occurrence_index + 1);
                                })
                                .child(icon(&icons::LOCATE_FIXED, 11.0).color(MC.faint)),
                        ),
                ),
        );
    }
    rows.into()
}

#[derive(Clone, Debug)]
pub(crate) struct NoteExternalLinkRow {
    url: String,
    name: String,
    aliases: Vec<String>,
    occurrences: Vec<scripta_core::NoteExternalLink>,
}

pub(crate) fn group_note_external_links(content: &str) -> Vec<NoteExternalLinkRow> {
    let mut rows: Vec<NoteExternalLinkRow> = Vec::new();
    for link in scripta_core::note_external_links(content) {
        if let Some(row) = rows.iter_mut().find(|row| row.url == link.url) {
            if let Some(alias) = &link.alias
                && alias != &row.name
                && !row.aliases.contains(alias)
            {
                row.aliases.push(alias.clone());
            }
            row.occurrences.push(link);
        } else {
            rows.push(NoteExternalLinkRow {
                name: link.alias.clone().unwrap_or_else(|| link.url.clone()),
                url: link.url.clone(),
                aliases: Vec::new(),
                occurrences: vec![link],
            });
        }
    }
    rows
}

fn note_external_link_rows(rows_data: &[NoteExternalLinkRow], section: &str) -> El {
    let mut rows = col()
        .key(format!("note-{section}-external-rows"))
        .w_full()
        .gap(1.0);
    if rows_data.is_empty() {
        rows = rows.child(
            text("No external links")
                .font(type_::LABEL)
                .color(MC.faint)
                .px(2.0),
        );
    }
    for (index, link) in rows_data.iter().enumerate() {
        let reveal_key = link.url.clone();
        let positions = link
            .occurrences
            .iter()
            .map(|occurrence| occurrence.cursor)
            .collect::<Vec<_>>();
        let open_url = link.url.clone();
        let mut content_column = col()
            .key(format!("note-{section}-external-text-{index}"))
            .w(0.0)
            .grow(1.0)
            .gap(1.0)
            .child(
                text(link.name.clone())
                    .font(type_::LABEL)
                    .color(MC.text)
                    .truncate(),
            );
        for alias in &link.aliases {
            content_column = content_column.child(
                text(format!("Label in note: {alias}"))
                    .font(type_::SECTION)
                    .color(MC.faint)
                    .truncate(),
            );
        }
        content_column = content_column.child(
            text(link.url.clone())
                .font(type_::SECTION)
                .color(MC.faint)
                .truncate(),
        );
        rows = rows.child(
            row()
                .key(format!("note-{section}-external-{index}"))
                .w_full()
                .min_h(38.0)
                .px(4.0)
                .py(4.0)
                .center_y()
                .gap(4.0)
                .border_sides([0.0, 0.0, 0.5, 0.0], MC.border)
                .child(
                    row()
                        .key(format!("note-{section}-external-content-{index}"))
                        .w(0.0)
                        .grow(1.0)
                        .min_h(30.0)
                        .px(4.0)
                        .center_y()
                        .gap(5.0)
                        .child(icon(&icons::GLOBE, 11.0).color(MC.accent))
                        .child(content_column),
                )
                .child(
                    row()
                        .key(format!("note-{section}-external-actions-{index}"))
                        .shrink()
                        .center_y()
                        .gap(1.0)
                        .child(
                            text(format!("×{}", link.occurrences.len()))
                                .font(type_::SECTION)
                                .color(MC.faint),
                        )
                        .child(
                            row()
                                .key(format!("note-{section}-external-open-{index}"))
                                .role("button")
                                .label(format!("Open external link {}", link.url))
                                .focusable(true)
                                .w(24.0)
                                .h(24.0)
                                .center()
                                .radius(4.0)
                                .fill(Color::TRANSPARENT)
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    if let Err(error) = tx.open_url(&open_url) {
                                        s.status = format!("Open external link failed: {error}");
                                        let toast_message = s.status.clone();
                                        s.toast(ToastKind::Error, toast_message);
                                    }
                                })
                                .child(icon(&icons::EXTERNAL_LINK, 11.0).color(MC.faint)),
                        )
                        .child(
                            row()
                                .key(format!("note-{section}-external-reveal-{index}"))
                                .role("button")
                                .label(format!("Find {} in note", link.name))
                                .focusable(true)
                                .w(24.0)
                                .h(24.0)
                                .center()
                                .radius(4.0)
                                .fill(Color::TRANSPARENT)
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    if positions.is_empty() {
                                        return;
                                    }
                                    let occurrence_index = s
                                        .note_link_occurrence_indexes
                                        .get(&reveal_key)
                                        .copied()
                                        .unwrap_or(0)
                                        % positions.len();
                                    s.reveal_note_editor_position(positions[occurrence_index], tx);
                                    s.note_link_occurrence_indexes
                                        .insert(reveal_key.clone(), occurrence_index + 1);
                                })
                                .child(icon(&icons::LOCATE_FIXED, 11.0).color(MC.faint)),
                        ),
                ),
        );
    }
    rows.into()
}

fn note_link_kind_space(kind: Option<InternalLinkTargetKind>) -> Option<&'static str> {
    match kind? {
        InternalLinkTargetKind::Snippet => Some("snippet"),
        InternalLinkTargetKind::HttpRequest => Some("http-request"),
        InternalLinkTargetKind::Note => Some("note"),
    }
}

fn note_link_filter_button(
    key: &'static str,
    label: String,
    menu: PopupMenu,
    x: f32,
    apply: fn(&mut State, String),
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(25.0)
        .px(7.0)
        .center()
        .radius(5.0)
        .fill(MC.hover)
        .hover(MC.selected)
        .on_press(move |_s: &mut State, tx: &mut Tx| {
            tx.popup_menu(
                menu.clone(),
                rune::PointerPress { x, y: 142.0 },
                move |s: &mut State, picked, _: &mut Tx| {
                    if let Some(picked) = picked {
                        apply(s, picked.to_string());
                    }
                },
            );
        })
        .child(text(label).font(type_::LABEL).color(MC.text))
        .into()
}

pub(crate) fn note_links_inspector_content(
    s: &State,
    outgoing: &[NoteOutgoingLink],
    external: &[NoteExternalLinkRow],
) -> El {
    let linked_count = outgoing
        .iter()
        .filter(|row| row.status == NoteOutgoingStatus::Linked)
        .count();
    let planned_count = outgoing
        .iter()
        .filter(|row| row.status == NoteOutgoingStatus::Planned)
        .count();
    let missing_count = outgoing
        .iter()
        .filter(|row| row.status == NoteOutgoingStatus::Missing)
        .count();
    let total_count = outgoing.len() + external.len();
    let status_filter = s.note_link_status_filter.as_str();
    let space_filter = s.note_link_space_filter.as_str();

    let status_label = |value: &str| match value {
        "linked" => format!("Linked · {linked_count}"),
        "planned" => format!("Planned · {planned_count}"),
        "missing" => format!("Missing · {missing_count}"),
        _ => format!("All statuses · {total_count}"),
    };
    let space_label = |value: &str| match value {
        "note" => "Notes",
        "snippet" => "Code",
        "http-request" => "HTTP",
        "external" => "External",
        _ => "All spaces",
    };
    let status_menu = PopupMenu::new()
        .item(PopupItem::new("all", status_label("all")).checked(status_filter == "all"))
        .item(PopupItem::new("linked", status_label("linked")).checked(status_filter == "linked"))
        .item(
            PopupItem::new("planned", status_label("planned")).checked(status_filter == "planned"),
        )
        .item(
            PopupItem::new("missing", status_label("missing")).checked(status_filter == "missing"),
        );
    let space_menu = PopupMenu::new()
        .item(PopupItem::new("all", "All spaces").checked(space_filter == "all"))
        .item(PopupItem::new("note", "Notes").checked(space_filter == "note"))
        .item(PopupItem::new("snippet", "Code").checked(space_filter == "snippet"))
        .item(PopupItem::new("http-request", "HTTP").checked(space_filter == "http-request"))
        .item(PopupItem::new("external", "External").checked(space_filter == "external"));

    let internal_matches = |row: &NoteOutgoingLink| {
        let status = match row.status {
            NoteOutgoingStatus::Linked => "linked",
            NoteOutgoingStatus::Planned => "planned",
            NoteOutgoingStatus::Missing => "missing",
        };
        (status_filter == "all" || status_filter == status)
            && (space_filter == "all" || Some(space_filter) == note_link_kind_space(row.kind))
    };
    let external_visible =
        (status_filter == "all") && (space_filter == "all" || space_filter == "external");

    let mut rows = col()
        .key("note-links-content")
        .w_full()
        .gap(10.0)
        .child(
            text(format!(
                "{linked_count} linked · {planned_count} planned · {missing_count} missing · {} external",
                external.len()
            ))
            .font(type_::LABEL)
            .color(MC.faint),
        )
        .child(
            row()
                .key("note-link-filter-row")
                .w_full()
                .gap(5.0)
                .child(note_link_filter_button(
                    "note-link-status-filter",
                    status_label(status_filter),
                    status_menu,
                    1010.0,
                    |s, picked| s.note_link_status_filter = picked,
                ))
                .child(note_link_filter_button(
                    "note-link-space-filter",
                    space_label(space_filter).to_string(),
                    space_menu,
                    1100.0,
                    |s, picked| s.note_link_space_filter = picked,
                )),
        );

    macro_rules! internal_group {
        ($key:expr, $label:expr, $rows:expr) => {{
            let items = $rows;
            if !items.is_empty() {
                rows = rows.child(
                    text(format!("{} · {}", $label, items.len()))
                        .font(type_::LABEL)
                        .color(MC.text_strong)
                        .px(2.0),
                );
                rows = rows.child(outgoing_internal_link_rows(&items, $key));
            }
        }};
    }

    if status_filter != "planned" && status_filter != "missing" {
        for (key, label, kind) in [
            ("note-linked-notes", "Note", InternalLinkTargetKind::Note),
            (
                "note-linked-snippets",
                "Snippet",
                InternalLinkTargetKind::Snippet,
            ),
            (
                "note-linked-http",
                "HTTP request",
                InternalLinkTargetKind::HttpRequest,
            ),
        ] {
            let items = outgoing
                .iter()
                .filter(|row| {
                    row.status == NoteOutgoingStatus::Linked
                        && row.kind == Some(kind)
                        && internal_matches(row)
                })
                .cloned()
                .collect::<Vec<_>>();
            internal_group!(key, label, items);
        }
    }

    let external_items = if external_visible {
        external.to_vec()
    } else {
        Vec::new()
    };
    if !external_items.is_empty() {
        rows = rows.child(
            text(format!("External · {}", external_items.len()))
                .font(type_::LABEL)
                .color(MC.text_strong)
                .px(2.0),
        );
        rows = rows.child(note_external_link_rows(&external_items, "external"));
    }

    for (key, label, status) in [
        ("note-planned-links", "Planned", NoteOutgoingStatus::Planned),
        ("note-missing-links", "Missing", NoteOutgoingStatus::Missing),
    ] {
        let items = outgoing
            .iter()
            .filter(|row| row.status == status && internal_matches(row))
            .cloned()
            .collect::<Vec<_>>();
        internal_group!(key, label, items);
    }

    let has_rows = has_visible_note_links(outgoing, external_items.len(), &internal_matches);
    if !has_rows {
        rows = rows.child(
            text(if total_count == 0 {
                "This note has no links."
            } else {
                "No links match these filters."
            })
            .font(type_::LABEL)
            .color(MC.faint)
            .px(2.0),
        );
    }
    rows.into()
}

fn has_visible_note_links(
    outgoing: &[NoteOutgoingLink],
    external_len: usize,
    internal_matches: &impl Fn(&NoteOutgoingLink) -> bool,
) -> bool {
    external_len > 0 || outgoing.iter().any(|row| internal_matches(row))
}

