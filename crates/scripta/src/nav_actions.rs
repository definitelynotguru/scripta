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


    /// upstream useNavigationHistory captureCurrentLocation
    pub(crate) fn capture_nav_location(&self) -> Option<NavEntry> {
        match self.active_space {
            Space::Code => self.selected_snippet.map(NavEntry::Snippet),
            Space::Notes => match self.notes_view {
                NotesView::Dashboard => Some(NavEntry::NotesDashboard),
                NotesView::Graph => Some(NavEntry::NotesGraph),
                NotesView::Workspace => self.selected_note.map(NavEntry::Note),
            },
            Space::Http => {
                if self.http.folder_panel_open {
                    self.http.selected_folder.map(NavEntry::HttpFolder)
                } else {
                    self.http.selected.map(NavEntry::HttpRequest)
                }
            }
            Space::Drawings => self.drawing_selected.clone().map(NavEntry::Drawing),
            _ => None,
        }
    }

    /// upstream recordNavigation: push-or-replace on the cursor position,
    /// truncating the forward entries, capped at MAX_HISTORY_SIZE
    pub(crate) fn nav_record(&mut self) {
        let Some(location) = self.capture_nav_location() else {
            return;
        };
        if std::env::var("SCRIPTA_NAV_DEBUG").is_ok() {
            let current = self.nav_entries.get(self.nav_cursor);
            if current.map(|record| &record.entry) != Some(&location) {
                eprintln!("nav record: {:?} (cursor {} len {})", location, self.nav_cursor, self.nav_entries.len());
            }
        }
        let current = if self.nav_entries.is_empty() {
            None
        } else {
            self.nav_entries.get(self.nav_cursor)
        };
        if current.map(|record| &record.entry) == Some(&location) {
            // still on the same entry: keep its captured scroll current so
            // leaving it later replays the last position, upstream's live capture
            if let Some(key) = nav_list_scroll_key(&location)
                && let Some(y) = list_scroll_y(key)
                && let Some(record) = self.nav_entries.get_mut(self.nav_cursor)
            {
                record.scroll_y = Some(y);
            }
            return;
        }
        // before moving on, capture the outgoing entry's final scroll position
        if let Some(record) = self.nav_entries.get_mut(self.nav_cursor)
            && let Some(key) = nav_list_scroll_key(&record.entry)
            && let Some(y) = list_scroll_y(key)
        {
            record.scroll_y = Some(y);
        }
        self.nav_entries.truncate(if self.nav_entries.is_empty() { 0 } else { self.nav_cursor + 1 });
        // same-as-top replaces rather than duplicates
        if self.nav_entries.last().map(|record| &record.entry) == Some(&location) {
            self.nav_cursor = self.nav_entries.len().saturating_sub(1);
            return;
        }
        let scroll_y = nav_list_scroll_key(&location).and_then(list_scroll_y);
        self.nav_entries.push(NavRecord { entry: location, scroll_y });
        if self.nav_entries.len() > NAV_HISTORY_SIZE {
            let overflow = self.nav_entries.len() - NAV_HISTORY_SIZE;
            self.nav_entries.drain(..overflow);
        }
        self.nav_cursor = self.nav_entries.len() - 1;
    }

    pub(crate) fn nav_can_back(&self) -> bool {
        !self.nav_entries.is_empty() && self.nav_cursor > 0
    }

    pub(crate) fn nav_can_forward(&self) -> bool {
        !self.nav_entries.is_empty() && self.nav_cursor + 1 < self.nav_entries.len()
    }

    /// upstream navigateBack/navigateForward: move the cursor and replay the entry
    pub(crate) fn nav_go(&mut self, delta: isize, tx: &mut Tx) {
        let next = self.nav_cursor as isize + delta;
        if next < 0 || next >= self.nav_entries.len() as isize {
            return;
        }
        // capture the outgoing entry's scroll before leaving it
        if let Some(record) = self.nav_entries.get_mut(self.nav_cursor)
            && let Some(key) = nav_list_scroll_key(&record.entry)
            && let Some(y) = list_scroll_y(key)
        {
            record.scroll_y = Some(y);
        }
        self.nav_cursor = next as usize;
        let record = self.nav_entries[self.nav_cursor].clone();
        if std::env::var("SCRIPTA_NAV_DEBUG").is_ok() {
            eprintln!("nav go: cursor {} entry {:?}", self.nav_cursor, record.entry);
        }
        self.apply_nav_entry(&record.entry, tx);
        // upstream restores the captured per-entry UI state after replay
        if let (Some(key), Some(y)) = (nav_list_scroll_key(&record.entry), record.scroll_y) {
            tx.scroll_to_y(key, y);
        }
    }

    pub(crate) fn apply_nav_entry(&mut self, entry: &NavEntry, _tx: &mut Tx) {
        match entry {
            NavEntry::Snippet(id) => {
                if self.vault_snap.snippet(*id).is_some() {
                    self.select_space(Space::Code);
                    self.select_snippet(*id);
                }
            }
            NavEntry::Note(id) => {
                if self.notes_snap.note(*id).is_some() {
                    self.select_space(Space::Notes);
                    self.select_note(*id);
                }
            }
            NavEntry::NotesDashboard => {
                self.select_space(Space::Notes);
                self.notes_view = NotesView::Dashboard;
            }
            NavEntry::NotesGraph => {
                self.select_space(Space::Notes);
                self.notes_view = NotesView::Graph;
            }
            NavEntry::HttpRequest(id) => {
                if self.http.snap.request(*id).is_some() {
                    self.select_space(Space::Http);
                    self.select_http_request(*id);
                }
            }
            NavEntry::HttpFolder(id) => {
                if self.http.snap.folders().iter().any(|folder| folder.id == *id) {
                    self.select_space(Space::Http);
                    self.select_http_folder(Some(*id));
                }
            }
            NavEntry::Drawing(id) => {
                if self.drawing_items.iter().any(|drawing| drawing.id == *id) {
                    self.select_space(Space::Drawings);
                    self.drawing_selected = Some(id.clone());
                }
            }
        }
    }
}
