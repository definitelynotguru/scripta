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


    pub(crate) fn semantic_corpus(&self) -> Vec<scripta_core::CorpusEntry> {
        let mut entries = Vec::new();
        for snippet in self.vault_snap.snippets() {
            if snippet.is_deleted != 0 {
                continue;
            }
            let mut text = snippet.description.clone().unwrap_or_default();
            for fragment in &snippet.fragments {
                text.push('\n');
                text.push_str(&fragment.label);
                text.push('\n');
                text.push_str(
                    fragment
                        .value
                        .chars()
                        .take(2000)
                        .collect::<String>()
                        .as_str(),
                );
            }
            entries.push(scripta_core::CorpusEntry::new(
                "snippet",
                snippet.id,
                &snippet.name,
                &text,
            ));
        }
        for note in self.notes_snap.notes() {
            if note.is_deleted != 0 {
                continue;
            }
            let text: String = note.content.chars().take(4000).collect();
            entries.push(scripta_core::CorpusEntry::new(
                "note", note.id, &note.name, &text,
            ));
        }
        for request in self.http.snap.requests() {
            let text = format!(
                "{} {} {}",
                request.method,
                request.url,
                request.description.clone()
            );
            entries.push(scripta_core::CorpusEntry::new(
                "http",
                request.id,
                &request.name,
                &text,
            ));
        }
        entries
    }

    pub(crate) fn semantic_start(&mut self) {
        if self.semantic_sender.is_some() {
            return;
        }
        let (sender, receiver) = spawn_semantic_worker();
        let corpus = self.semantic_corpus();
        let _ = sender.send(SemanticJob::Reindex(corpus));
        self.semantic_sender = Some(sender);
        self.semantic_event_receiver = Some(receiver);
        self.semantic_status = "loading".into();
    }

    pub(crate) fn semantic_stop(&mut self) {
        self.semantic_sender = None;
        self.semantic_event_receiver = None;
        self.semantic_status = "off".into();
        self.semantic_palette_hits = Vec::new();
    }

    pub(crate) fn semantic_reindex(&mut self) {
        if let Some(sender) = &self.semantic_sender {
            let corpus = self.semantic_corpus();
            let _ = sender.send(SemanticJob::Reindex(corpus));
            if self.semantic_status == "ready" {
                self.semantic_status = "indexing".into();
            }
        }
    }
}
