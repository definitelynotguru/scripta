//! Feature actions extracted from the monolithic impl State block in main.rs.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::notes_ui::*;
use crate::note_links::*;
use crate::notes_detail_ui::*;
use crate::note_editor_ui::*;
use crate::http_ui::*;
use crate::drawings_ui::*;
use crate::settings_ui::*;
use crate::devtools_ui::*;
use crate::overlays_ui::*;
use crate::snippet_list_ui::*;
use crate::editor_render::*;
use crate::editor_chrome::*;
use crate::syntax_highlight::*;
use crate::menu_actions::*;
use crate::poll_loop::*;
use crate::tool_logic::*;
use crate::ai_panel_ui::*;

impl State {


    pub(crate) fn open_command_palette(&mut self, tx: &mut Tx) {
        self.command_palette_open = true;
        self.command_palette_query.replace_text("");
        self.command_palette_index = 0;
        self.command_palette_focus_pending = true;
        tx.focus("command-palette-search", true);
    }

    pub(crate) fn close_command_palette(&mut self, tx: &mut Tx) {
        tx.blur();
        self.command_palette_query.focused = false;
        self.command_palette_open = false;
        self.command_palette_focus_pending = false;
    }

    pub(crate) fn command_palette_result_for_target(
        &self,
        target: &CommandPaletteTarget,
    ) -> Option<CommandPaletteResult> {
        match target {
            CommandPaletteTarget::Space(space) => {
                let name = match space {
                    Space::Code => "Code snippets",
                    Space::Notes => "Notes",
                    Space::Http => "HTTP client",
                    Space::Math => "Math",
                    Space::Drawings => "Drawings",
                    Space::Tools => "Tools",
                    Space::Settings => "Preferences",
                };
                Some(CommandPaletteResult {
                    title: format!("Go to {name}"),
                    subtitle: "Spaces".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Snippet(id) => {
                self.vault_snap.snippet(*id).map(|snippet| CommandPaletteResult {
                    title: snippet.name.clone(),
                    subtitle: snippet
                        .fragments
                        .first()
                        .map_or("Snippets".into(), |fragment| fragment.language.clone()),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Note(id) => {
                self.notes_snap.note(*id).map(|note| CommandPaletteResult {
                    title: note.name.clone(),
                    subtitle: "Notes".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::HttpRequest(id) => {
                self.http.snap.request(*id).map(|request| CommandPaletteResult {
                    title: request.name.clone(),
                    subtitle: format!("{} · HTTP client", request.method),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::Drawing(id) => self
                .drawing.items
                .iter()
                .find(|drawing| drawing.id == *id)
                .map(|drawing| CommandPaletteResult {
                    title: drawing.name.clone(),
                    subtitle: "Drawings".into(),
                    target: target.clone(),
                }),
            CommandPaletteTarget::Tool(index) => {
                DEV_TOOLS.get(*index).map(|name| CommandPaletteResult {
                    title: (*name).to_string(),
                    subtitle: "Tools".into(),
                    target: target.clone(),
                })
            }
            CommandPaletteTarget::NewSnippet => Some(CommandPaletteResult {
                title: "New snippet".into(),
                subtitle: "Create a snippet".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewNote => Some(CommandPaletteResult {
                title: "New note".into(),
                subtitle: "Create a note".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpRequest => Some(CommandPaletteResult {
                title: "New HTTP request".into(),
                subtitle: "Create an HTTP request".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewSnippetWithTitle(title) => Some(CommandPaletteResult {
                title: format!("Create snippet \"{title}\""),
                subtitle: "Create in Code".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewNoteWithTitle(title) => Some(CommandPaletteResult {
                title: format!("Create note \"{title}\""),
                subtitle: "Create in Notes".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpRequestWithTitle(title) => Some(CommandPaletteResult {
                title: format!("Create HTTP request \"{title}\""),
                subtitle: "Create in HTTP".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpRequestWithUrl(url) => Some(CommandPaletteResult {
                title: format!("Create HTTP request for {url}"),
                subtitle: "Create in HTTP with this URL".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpCollection => Some(CommandPaletteResult {
                title: "New HTTP collection".into(),
                subtitle: "Create a collection for requests and folders".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpWebSocket => Some(CommandPaletteResult {
                title: "New HTTP WebSocket".into(),
                subtitle: "Create a WebSocket request".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpSettings => Some(CommandPaletteResult {
                title: "Open HTTP settings".into(),
                subtitle: "HTTP transport preferences".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpEnvironments => Some(CommandPaletteResult {
                title: "Open HTTP environments".into(),
                subtitle: "Environment variables".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpConsole => Some(CommandPaletteResult {
                title: "Open HTTP console".into(),
                subtitle: "Network and script logs".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpTerminal => Some(CommandPaletteResult {
                title: "Open HTTP terminal".into(),
                subtitle: "Integrated shell".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewHttpFolder => Some(CommandPaletteResult {
                title: "New HTTP folder".into(),
                subtitle: "Create a folder inside the current HTTP collection or folder".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpRunner => Some(CommandPaletteResult {
                title: "Open HTTP collection runner".into(),
                subtitle: "Prepare requests in the current collection or folder for a run".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpRequestSettings => Some(CommandPaletteResult {
                title: "Current HTTP request settings".into(),
                subtitle: "Open transport overrides for the current request".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::OpenHttpCookies => Some(CommandPaletteResult {
                title: "Open HTTP cookies".into(),
                subtitle: "Cookie jar".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportPostman => Some(CommandPaletteResult {
                title: "Import Postman collection".into(),
                subtitle: "Import a Postman v2.1 collection file".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportOpenApi => Some(CommandPaletteResult {
                title: "Import OpenAPI collection".into(),
                subtitle: "Import an OpenAPI JSON or YAML document".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportBruno => Some(CommandPaletteResult {
                title: "Import Bruno collection".into(),
                subtitle: "Import a bundled Bruno/OpenCollection file".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportVSCodeSnippets => Some(CommandPaletteResult {
                title: "Import VS Code snippets".into(),
                subtitle: "Import .json or .code-snippets files".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportRaycastSnippets => Some(CommandPaletteResult {
                title: "Import Raycast snippets".into(),
                subtitle: "Import a Raycast snippet export".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportSnippetsLab => Some(CommandPaletteResult {
                title: "Import SnippetsLab snippets".into(),
                subtitle: "Import a SnippetsLab JSON export".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportGitHubGist => Some(CommandPaletteResult {
                title: "Import GitHub Gist".into(),
                subtitle: "Import a public Gist by URL".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ImportObsidian => Some(CommandPaletteResult {
                title: "Import Obsidian notes".into(),
                subtitle: "Import a Markdown folder".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewMathSheet => Some(CommandPaletteResult {
                title: "New math sheet".into(),
                subtitle: "Create a math notebook sheet".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortCreated => Some(CommandPaletteResult {
                title: "Sort math sheets by created date".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortUpdated => Some(CommandPaletteResult {
                title: "Sort math sheets by updated date".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortName => Some(CommandPaletteResult {
                title: "Sort math sheets by name".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortAscending => Some(CommandPaletteResult {
                title: "Sort math sheets ascending".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::MathSortDescending => Some(CommandPaletteResult {
                title: "Sort math sheets descending".into(),
                subtitle: "Math content sorting".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::NewDrawing => Some(CommandPaletteResult {
                title: "New drawing".into(),
                subtitle: "Create a drawing".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::Preferences => Some(CommandPaletteResult {
                title: "Open preferences".into(),
                subtitle: "Application settings".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::LayoutAllPanels => Some(CommandPaletteResult {
                title: "Layout: all panels".into(),
                subtitle: "Show sidebar, list, and editor".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::LayoutListEditor => Some(CommandPaletteResult {
                title: "Layout: list + editor".into(),
                subtitle: "Hide the primary sidebar".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::LayoutEditorOnly => Some(CommandPaletteResult {
                title: "Layout: editor only".into(),
                subtitle: "Hide sidebar and list panels".into(),
                target: target.clone(),
            }),
            CommandPaletteTarget::ToggleCompactList => Some(CommandPaletteResult {
                title: if self.preferences.preferences().compact_list_mode {
                    "Disable compact list".into()
                } else {
                    "Enable compact list".into()
                },
                subtitle: "Toggle single-line snippet and note rows".into(),
                target: target.clone(),
            }),
        }
    }

    pub(crate) fn command_palette_results(&self) -> Vec<CommandPaletteResult> {
        let display_query = self.command_palette_query.text.trim().to_string();
        let raw_query = display_query.to_lowercase();
        let command_mode = raw_query.starts_with('>');
        let display_modeless = if command_mode {
            display_query.trim_start_matches('>').trim().to_string()
        } else {
            display_query.clone()
        };
        let modeless_query = if command_mode {
            raw_query.trim_start_matches('>').trim().to_string()
        } else {
            raw_query.clone()
        };
        let mut scope_space = None;
        let mut scoped_query = modeless_query.clone();
        let mut display_scoped_query = display_modeless.clone();
        if !command_mode {
            let mut words = modeless_query.split_whitespace();
            if let Some(first) = words.next()
                && first.starts_with('@')
                && first.len() > 1
            {
                let token = &first[1..];
                scope_space = match token {
                    "code" | "snippets" => Some(Space::Code),
                    "notes" => Some(Space::Notes),
                    "http" => Some(Space::Http),
                    _ => None,
                };
                if scope_space.is_some() {
                    scoped_query = words.collect::<Vec<_>>().join(" ");
                    let mut display_words = display_modeless.split_whitespace();
                    display_words.next();
                    display_scoped_query = display_words.collect::<Vec<_>>().join(" ");
                }
            }
        }
        let mut tag_filter = None;
        let mut folder_filter = None;
        let mut display_filter_query = display_scoped_query.clone();
        let query = if scope_space.is_some() {
            let tag_options = self
                .vault_snap
                .tags()
                .iter()
                .map(|tag| (Space::Code, tag.id, tag.name.to_lowercase()))
                .chain(
                    self.notes_snap
                        .tags()
                        .iter()
                        .map(|tag| (Space::Notes, tag.id, tag.name.to_lowercase())),
                )
                .collect::<Vec<_>>();
            let mut folder_options = self
                .vault_snap
                .folders()
                .iter()
                .map(|folder| {
                    (
                        Space::Code,
                        folder.id,
                        folder.name.to_lowercase(),
                        folder.path.display().to_string().to_lowercase(),
                    )
                })
                .chain(self.notes_snap.folders().iter().map(|folder| {
                    (
                        Space::Notes,
                        folder.id,
                        folder.name.to_lowercase(),
                        folder.path.display().to_string().to_lowercase(),
                    )
                }))
                .collect::<Vec<_>>();
            folder_options.extend(self.http.snap.folders().iter().map(|folder| {
                (
                    Space::Http,
                    folder.id,
                    folder.name.to_lowercase(),
                    http_palette_folder_path(self.http.snap.folders(), folder).to_lowercase(),
                )
            }));
            let mut query_words = Vec::new();
            let mut display_words_kept = Vec::new();
            let display_words = display_scoped_query.split_whitespace().collect::<Vec<_>>();
            for (word_index, word) in scoped_query.split_whitespace().enumerate() {
                let display_word = display_words.get(word_index).copied().unwrap_or(word);
                if word.starts_with('#') && word.len() > 1 {
                    let token = &word[1..];
                    if let Some((space, id, _)) = tag_options
                        .iter()
                        .find(|(space, _, name)| Some(*space) == scope_space && name == token)
                    {
                        tag_filter = Some((*space, *id));
                        continue;
                    }
                }
                if word.starts_with('/') && word.len() > 1 {
                    let token = &word[1..];
                    if let Some((space, id, _, _)) =
                        folder_options.iter().find(|(space, _, name, path)| {
                            Some(*space) == scope_space && (name == token || path == token)
                        })
                    {
                        folder_filter = Some((*space, *id));
                        continue;
                    }
                }
                query_words.push(word);
                display_words_kept.push(display_word);
            }
            display_filter_query = display_words_kept.join(" ");
            query_words.join(" ")
        } else {
            scoped_query
        };
        let score = |text: &str| -> Option<usize> {
            if query.is_empty() {
                return Some(100);
            }
            let text = text.to_lowercase();
            if text == query {
                return Some(0);
            }
            if text.starts_with(&query) {
                return Some(2 + text.len().saturating_sub(query.len()));
            }
            if let Some(index) = text.find(&query) {
                return Some(10 + index);
            }
            let mut chars = text.chars();
            if query
                .chars()
                .all(|needle| chars.any(|candidate| candidate == needle))
            {
                return Some(80 + text.len());
            }
            None
        };
        let mut scored = Vec::new();
        let push = |result: CommandPaletteResult,
                    scored: &mut Vec<(usize, CommandPaletteResult)>| {
            let best = [
                score(&result.title),
                score(&result.subtitle).map(|score| score + 20),
                score(&format!("{} {}", result.title, result.subtitle)),
            ]
            .into_iter()
            .flatten()
            .min();
            if let Some(score) = best {
                let usage = self
                    .command_palette_usage
                    .get(&command_palette_target_key(&result.target))
                    .copied()
                    .unwrap_or(0);
                scored.push((score.saturating_sub((usage.min(25) * 3) as usize), result));
            }
        };

        if query.is_empty() && !command_mode {
            for (index, target) in self.command_palette_recent.iter().enumerate() {
                if let Some(result) = self.command_palette_result_for_target(target) {
                    scored.push((index, result));
                }
            }
        }

        for target in [
            CommandPaletteTarget::NewSnippet,
            CommandPaletteTarget::NewNote,
            CommandPaletteTarget::NewHttpRequest,
            CommandPaletteTarget::NewHttpCollection,
            CommandPaletteTarget::NewHttpWebSocket,
            CommandPaletteTarget::OpenHttpSettings,
            CommandPaletteTarget::OpenHttpEnvironments,
            CommandPaletteTarget::OpenHttpConsole,
            CommandPaletteTarget::OpenHttpTerminal,
            CommandPaletteTarget::OpenHttpCookies,
            CommandPaletteTarget::ImportPostman,
            CommandPaletteTarget::ImportOpenApi,
            CommandPaletteTarget::ImportBruno,
            CommandPaletteTarget::ImportVSCodeSnippets,
            CommandPaletteTarget::ImportRaycastSnippets,
            CommandPaletteTarget::ImportSnippetsLab,
            CommandPaletteTarget::ImportGitHubGist,
            CommandPaletteTarget::ImportObsidian,
            CommandPaletteTarget::NewMathSheet,
            CommandPaletteTarget::MathSortCreated,
            CommandPaletteTarget::MathSortUpdated,
            CommandPaletteTarget::MathSortName,
            CommandPaletteTarget::MathSortAscending,
            CommandPaletteTarget::MathSortDescending,
            CommandPaletteTarget::NewDrawing,
            CommandPaletteTarget::Preferences,
            CommandPaletteTarget::LayoutAllPanels,
            CommandPaletteTarget::LayoutListEditor,
            CommandPaletteTarget::LayoutEditorOnly,
            CommandPaletteTarget::ToggleCompactList,
        ] {
            if let Some(result) = self.command_palette_result_for_target(&target) {
                push(result, &mut scored);
            }
        }
        // upstream getHttpCommands: folder-scoped commands appear only inside a
        // collection, the runner hides while preparing or in flight, and request
        // settings only for a non-websocket current request
        if self.active_space == Space::Http && self.http.selected_folder.is_some() {
            for target in [CommandPaletteTarget::NewHttpFolder] {
                if let Some(result) = self.command_palette_result_for_target(&target) {
                    push(result, &mut scored);
                }
            }
            if self.http.runner_receiver.is_none() && self.http.runner_prepared_folder.is_none() {
                if let Some(result) =
                    self.command_palette_result_for_target(&CommandPaletteTarget::OpenHttpRunner)
                {
                    push(result, &mut scored);
                }
            }
        }
        if self.active_space == Space::Http
            && let Some(request) = self.http.selected.and_then(|id| self.http.snap.request(id))
            && request.protocol.as_deref() != Some("websocket")
        {
            if let Some(result) = self
                .command_palette_result_for_target(&CommandPaletteTarget::OpenHttpRequestSettings)
            {
                push(result, &mut scored);
            }
        }
        for space in if command_mode || scope_space.is_some() {
            [].as_slice()
        } else {
            [
                Space::Code,
                Space::Notes,
                Space::Http,
                Space::Math,
                Space::Drawings,
                Space::Tools,
            ]
            .as_slice()
        } {
            if let Some(result) =
                self.command_palette_result_for_target(&CommandPaletteTarget::Space(*space))
            {
                push(result, &mut scored);
            }
        }
        for snippet in self.vault_snap.snippets().iter().filter(|snippet| {
            snippet.is_deleted == 0
                && !command_mode
                && scope_space.is_none_or(|space| space == Space::Code)
                && tag_filter
                    .is_none_or(|(space, id)| space != Space::Code || snippet.tags.contains(&id))
                && folder_filter
                    .is_none_or(|(space, id)| space != Space::Code || snippet.folder_id == Some(id))
        }) {
            push(
                CommandPaletteResult {
                    title: snippet.name.clone(),
                    subtitle: snippet
                        .fragments
                        .first()
                        .map_or("Snippets".into(), |fragment| fragment.language.clone()),
                    target: CommandPaletteTarget::Snippet(snippet.id),
                },
                &mut scored,
            );
        }
        for note in self.notes_snap.notes().iter().filter(|note| {
            note.is_deleted == 0
                && !command_mode
                && scope_space.is_none_or(|space| space == Space::Notes)
                && tag_filter
                    .is_none_or(|(space, id)| space != Space::Notes || note.tags.contains(&id))
                && folder_filter
                    .is_none_or(|(space, id)| space != Space::Notes || note.folder_id == Some(id))
        }) {
            push(
                CommandPaletteResult {
                    title: note.name.clone(),
                    subtitle: "Notes".into(),
                    target: CommandPaletteTarget::Note(note.id),
                },
                &mut scored,
            );
        }
        for request in self.http.snap.requests().iter().filter(|request| {
            request.is_deleted == 0
                && !command_mode
                && scope_space.is_none_or(|space| space == Space::Http)
                && folder_filter
                    .is_none_or(|(space, id)| space != Space::Http || request.folder_id == Some(id))
        }) {
            push(
                CommandPaletteResult {
                    title: request.name.clone(),
                    subtitle: format!("{} · {}", request.method, request.url),
                    target: CommandPaletteTarget::HttpRequest(request.id),
                },
                &mut scored,
            );
        }
        for drawing in &self.drawing.items {
            if command_mode || scope_space.is_some() {
                break;
            }
            push(
                CommandPaletteResult {
                    title: drawing.name.clone(),
                    subtitle: "Drawings".into(),
                    target: CommandPaletteTarget::Drawing(drawing.id.clone()),
                },
                &mut scored,
            );
        }
        for (index, name) in DEV_TOOLS.iter().enumerate() {
            if command_mode || scope_space.is_some() {
                break;
            }
            push(
                CommandPaletteResult {
                    title: (*name).to_string(),
                    subtitle: "Tools".into(),
                    target: CommandPaletteTarget::Tool(index),
                },
                &mut scored,
            );
        }
        if !command_mode && !query.is_empty() {
            let title_query = display_filter_query.chars().take(80).collect::<String>();
            let is_url = !title_query.chars().any(char::is_whitespace)
                && (title_query.to_lowercase().starts_with("http://")
                    || title_query.to_lowercase().starts_with("https://"))
                && url::Url::parse(&title_query)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned))
                    .is_some();
            let create_http = is_url
                .then(|| {
                    (
                        "Create HTTP request from URL".to_string(),
                        "Create in HTTP".to_string(),
                        CommandPaletteTarget::NewHttpRequestWithUrl(title_query.clone()),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        format!("Create HTTP request \"{title_query}\""),
                        "Create in HTTP".to_string(),
                        CommandPaletteTarget::NewHttpRequestWithTitle(title_query.clone()),
                    )
                });
            let create_snippet = (
                format!("Create snippet \"{title_query}\""),
                "Create in Code".to_string(),
                CommandPaletteTarget::NewSnippetWithTitle(title_query.clone()),
            );
            let create_note = (
                format!("Create note \"{title_query}\""),
                "Create in Notes".to_string(),
                CommandPaletteTarget::NewNoteWithTitle(title_query.clone()),
            );
            let fallbacks = match scope_space {
                Some(Space::Code) => vec![create_snippet],
                Some(Space::Notes) => vec![create_note],
                Some(Space::Http) => vec![create_http],
                _ if is_url => vec![create_http, create_snippet, create_note],
                _ => vec![create_snippet, create_note, create_http],
            };
            for (index, (title, subtitle, target)) in fallbacks.into_iter().enumerate() {
                scored.push((
                    30 + index,
                    CommandPaletteResult {
                        title,
                        subtitle,
                        target,
                    },
                ));
            }
        }

        if self.semantic_status == "ready"
            && self.semantic_last_query == display_query
            && !self.semantic_palette_hits.is_empty()
        {
            let top = self
                .semantic_palette_hits
                .first()
                .map(|(_, _, _, _, score, _)| *score)
                .unwrap_or(1.0)
                .max(f32::EPSILON);
            for (rank, (key, kind, id, title, meaning, excerpt)) in
                self.semantic_palette_hits.iter().enumerate()
            {
                // z-score gating already dropped noise hits upstream-style; the
                // percentage is confidence relative to the strongest hit.
                let meaning = *meaning / top;
                let target = match kind.as_str() {
                    "snippet" => CommandPaletteTarget::Snippet(*id),
                    "note" => CommandPaletteTarget::Note(*id),
                    "http" => CommandPaletteTarget::HttpRequest(*id),
                    _ => continue,
                };
                let _ = key;
                scored.push((
                    6 + rank,
                    CommandPaletteResult {
                        title: title.clone(),
                        subtitle: if excerpt.is_empty() {
                            format!("✦ meaning match ({:.0}%)", meaning.min(1.0) * 100.0)
                        } else {
                            format!("✦ {:.0}% · {}", meaning.min(1.0) * 100.0, excerpt)
                        },
                        target,
                    },
                ));
            }
        }

        scored.sort_by(|(left_score, left), (right_score, right)| {
            left_score
                .cmp(right_score)
                .then_with(|| left.title.to_lowercase().cmp(&right.title.to_lowercase()))
        });
        let mut seen = std::collections::HashSet::new();
        scored
            .into_iter()
            .map(|(_, result)| result)
            .filter(|result| seen.insert(command_palette_target_key(&result.target)))
            .take(if query.is_empty() { 12 } else { 18 })
            .collect()
    }

    pub(crate) fn move_command_palette_selection(&mut self, delta: isize) {
        let len = self.command_palette_results().len();
        if len == 0 {
            self.command_palette_index = 0;
            return;
        }
        let current = self.command_palette_index.min(len - 1) as isize;
        self.command_palette_index = (current + delta).rem_euclid(len as isize) as usize;
    }

    pub(crate) fn execute_command_palette_index(&mut self, index: usize, tx: &mut Tx) {
        let Some(result) = self.command_palette_results().get(index).cloned() else {
            return;
        };
        self.execute_command_palette_target(result.target, tx);
    }

    pub(crate) fn execute_command_palette_target(&mut self, target: CommandPaletteTarget, tx: &mut Tx) {
        self.close_command_palette(tx);
        *self
            .command_palette_usage
            .entry(command_palette_target_key(&target))
            .or_insert(0) += 1;
        if !matches!(target, CommandPaletteTarget::Space(_)) {
            self.command_palette_recent.retain(|entry| *entry != target);
            self.command_palette_recent.insert(0, target.clone());
            self.command_palette_recent.truncate(8);
        }
        self.save_command_palette_history();
        match target {
            CommandPaletteTarget::Space(space) => self.select_space(space),
            CommandPaletteTarget::Snippet(id) => {
                self.select_space(Space::Code);
                self.select_snippet(id);
            }
            CommandPaletteTarget::Note(id) => {
                self.select_space(Space::Notes);
                self.select_note(id);
            }
            CommandPaletteTarget::HttpRequest(id) => {
                self.select_space(Space::Http);
                self.select_http_request(id);
            }
            CommandPaletteTarget::Drawing(id) => {
                self.select_space(Space::Drawings);
                self.select_drawing(id);
            }
            CommandPaletteTarget::Tool(index) => {
                self.select_space(Space::Tools);
                self.tool_selected = index;
            }
            CommandPaletteTarget::NewSnippet => {
                self.select_space(Space::Code);
                self.new_snippet();
            }
            CommandPaletteTarget::NewNote => {
                self.select_space(Space::Notes);
                self.new_note();
            }
            CommandPaletteTarget::NewHttpRequest => {
                self.select_space(Space::Http);
                self.new_http_request();
            }
            CommandPaletteTarget::NewSnippetWithTitle(title) => {
                self.select_space(Space::Code);
                self.new_snippet();
                if let Some(id) = self.selected_snippet {
                    match self.svc_vault(|v| v.update_snippet(
                        id,
                        SnippetPatch {
                            name: Some(title.clone()),
                            ..SnippetPatch::default()
                        },
                    )) {
                        Ok(()) => {
                            self.refresh_visible();
                            self.selected_snippet = Some(id);
                            self.selected_snippets = vec![id];
                            self.load_editor_from_selection();
                            self.status = format!("Created {title}");
                        }
                        Err(error) => self.status = format!("Create snippet failed: {error}"),
                    }
                }
            }
            CommandPaletteTarget::NewNoteWithTitle(title) => {
                self.select_space(Space::Notes);
                match self.create_note_with_backlinks(&title, self.selected_note_folder, None) {
                    Ok(id) => {
                        self.refresh_note_visible();
                        self.select_note(id);
                        self.notes.editor_mode = NotesEditorMode::LivePreview;
                        self.status = format!("Created {title}");
                    }
                    Err(error) => self.status = format!("Create note failed: {error}"),
                }
            }
            CommandPaletteTarget::NewHttpRequestWithTitle(title) => {
                self.select_space(Space::Http);
                let folder = self.http.selected_folder;
                match self.svc_http(|v| v.create_request(&title, folder)) {
                    Ok(id) => {
                        self.select_http_request(id);
                        self.status = format!("Created {title}");
                    }
                    Err(error) => self.status = format!("Create request failed: {error}"),
                }
            }
            CommandPaletteTarget::NewHttpRequestWithUrl(url) => {
                self.select_space(Space::Http);
                self.new_http_request_with_url(url);
            }
            CommandPaletteTarget::NewHttpCollection => {
                self.select_space(Space::Http);
                match self
                    .service().with_http(|v| v.create_folder("New collection", self.http.selected_folder))
                {
                    Ok(id) => self.select_http_folder(Some(id)),
                    Err(error) => self.status = format!("Create collection failed: {error}"),
                }
            }
            CommandPaletteTarget::NewHttpWebSocket => {
                self.select_space(Space::Http);
                self.new_http_websocket_request();
            }
            CommandPaletteTarget::OpenHttpSettings => {
                self.settings_return_space = if self.active_space != Space::Settings {
                    self.active_space
                } else {
                    self.settings_return_space
                };
                self.select_space(Space::Settings);
                self.settings_section = 1;
            }
            CommandPaletteTarget::OpenHttpEnvironments => {
                self.select_space(Space::Http);
                if self.http.snap.active_environment_id().is_none()
                    && let Some(environment) = self.http.snap.environments().first()
                {
                    let id = environment.id;
                    if let Err(error) = self.svc_http(|v| v.select_environment(Some(id))) {
                        self.status = format!("Environment select failed: {error}");
                        let toast_message = self.status.clone();
                        self.toast(ToastKind::Error, toast_message);
                    } else {
                        self.load_http_environment_editor();
                    }
                }
            }
            CommandPaletteTarget::OpenHttpConsole => {
                self.select_space(Space::Http);
                if !self.http.devtools_open || self.http.devtools_tab != 0 {
                    self.toggle_http_devtools(0);
                }
            }
            CommandPaletteTarget::OpenHttpTerminal => {
                self.select_space(Space::Http);
                if !self.http.devtools_open || self.http.devtools_tab != 1 {
                    self.toggle_http_devtools(1);
                }
            }
            CommandPaletteTarget::NewHttpFolder => {
                self.select_space(Space::Http);
                let parent = self.http.selected_folder;
                match self.svc_http(|v| v.create_folder("New folder", parent)) {
                    Ok(id) => {
                        self.select_http_folder(Some(id));
                        self.status = "Created folder".into();
                    }
                    Err(error) => {
                        self.status = format!("Create folder failed: {error}");
                        let toast_message = self.status.clone();
                        self.toast(ToastKind::Error, toast_message);
                    }
                }
            }
            CommandPaletteTarget::OpenHttpRunner => {
                self.select_space(Space::Http);
                self.prepare_http_collection();
            }
            CommandPaletteTarget::OpenHttpRequestSettings => {
                self.select_space(Space::Http);
                self.http.editor_tab = HttpEditorTab::Settings;
            }
            CommandPaletteTarget::OpenHttpCookies => {
                self.select_space(Space::Http);
                self.open_http_cookie_dialog();
            }
            CommandPaletteTarget::ImportPostman => {
                self.select_space(Space::Http);
                self.import_http_postman(tx);
            }
            CommandPaletteTarget::ImportOpenApi => {
                self.select_space(Space::Http);
                self.import_http_openapi(tx);
            }
            CommandPaletteTarget::ImportBruno => {
                self.select_space(Space::Http);
                self.import_http_bruno(tx);
            }
            CommandPaletteTarget::ImportVSCodeSnippets => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.set_snippet_import_source(SnippetImportSource::VSCode);
            }
            CommandPaletteTarget::ImportRaycastSnippets => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.set_snippet_import_source(SnippetImportSource::Raycast);
            }
            CommandPaletteTarget::ImportSnippetsLab => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.set_snippet_import_source(SnippetImportSource::SnippetsLab);
            }
            CommandPaletteTarget::ImportGitHubGist => {
                self.select_space(Space::Code);
                self.open_snippet_import_dialog();
                self.status = "Paste a public GitHub Gist URL".into();
            }
            CommandPaletteTarget::ImportObsidian => {
                self.select_space(Space::Notes);
                self.open_note_import_dialog();
            }
            CommandPaletteTarget::NewMathSheet => {
                self.select_space(Space::Math);
                self.new_math_sheet();
            }
            CommandPaletteTarget::MathSortCreated
            | CommandPaletteTarget::MathSortUpdated
            | CommandPaletteTarget::MathSortName => {
                self.math_sort = match target {
                    CommandPaletteTarget::MathSortCreated => ContentSortField::CreatedAt,
                    CommandPaletteTarget::MathSortUpdated => ContentSortField::UpdatedAt,
                    _ => ContentSortField::Name,
                };
                self.status = "Math sheet sorting updated".into();
                self.persist_ui();
            }
            CommandPaletteTarget::MathSortAscending | CommandPaletteTarget::MathSortDescending => {
                self.math_order = if matches!(target, CommandPaletteTarget::MathSortAscending) {
                    ContentSortOrder::Asc
                } else {
                    ContentSortOrder::Desc
                };
                self.status = "Math sheet sort order updated".into();
                self.persist_ui();
            }
            CommandPaletteTarget::NewDrawing => {
                self.select_space(Space::Drawings);
                self.new_drawing();
            }
            CommandPaletteTarget::Preferences => {
                self.settings_return_space = if self.active_space != Space::Settings {
                    self.active_space
                } else {
                    self.settings_return_space
                };
                self.select_space(Space::Settings);
            }
            CommandPaletteTarget::LayoutAllPanels => {
                self.set_layout_mode(LayoutMode::AllPanels);
            }
            CommandPaletteTarget::LayoutListEditor => {
                self.set_layout_mode(LayoutMode::ListEditor);
            }
            CommandPaletteTarget::LayoutEditorOnly => {
                self.set_layout_mode(LayoutMode::EditorOnly);
            }
            CommandPaletteTarget::ToggleCompactList => {
                self.toggle_compact_list_mode();
            }
        }
    }
}
