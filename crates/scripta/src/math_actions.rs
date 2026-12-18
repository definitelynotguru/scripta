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


    pub(crate) fn load_math_editor(&mut self) {
        let content = self
            .math
            .active_sheet_id()
            .and_then(|id| self.math.sheet(id))
            .map(|sheet| sheet.content.clone())
            .unwrap_or_default();
        let line_count = content.bytes().filter(|byte| *byte == b'\n').count() + 1;
        self.math_state.editor.replace_text(content);
        self.math_state.editor.set_blocks(vec![Block::Code; line_count]);
        self.math_state.dirty = false;
        self.math_state.dirty_deadline = None;
    }

    pub(crate) fn new_math_sheet(&mut self) {
        if self.math_state.dirty {
            self.save_math_current();
        }
        match self.math.create_sheet() {
            Ok(_) => {
                self.load_math_editor();
                self.donation_created("math");
            }
            Err(error) => self.status = format!("Math sheet failed: {error}"),
        }
    }

    pub(crate) fn select_math_sheet(&mut self, id: String) {
        if self.math_state.dirty {
            self.save_math_current();
        }
        match self.math.select_sheet(Some(id)) {
            Ok(()) => self.load_math_editor(),
            Err(error) => self.status = format!("Math sheet failed: {error}"),
        }
    }

    pub(crate) fn delete_math_sheet(&mut self, id: String) {
        match self.math.delete_sheet(&id) {
            Ok(()) => self.load_math_editor(),
            Err(error) => self.status = format!("Math delete failed: {error}"),
        }
    }

    pub(crate) fn start_rename_math_sheet(&mut self, id: String, tx: &mut Tx) {
        let Some(sheet_name) = self.math.sheet(&id).map(|sheet| sheet.name.clone()) else {
            return;
        };
        if self.math.active_sheet_id() != Some(id.as_str()) {
            self.select_math_sheet(id.clone());
        }
        self.editing_math_sheet = Some(id);
        self.math_state.name_edit.replace_text(sheet_name);
        tx.focus("math-rename-input", true);
    }

    pub(crate) fn submit_rename_math_sheet(&mut self) {
        let Some(id) = self.editing_math_sheet.clone() else {
            return;
        };
        let name = self.math_state.name_edit.text.trim().to_string();
        match self.math.rename_sheet(&id, name.clone()) {
            Ok(()) => {
                self.editing_math_sheet = None;
                self.load_math_editor();
                self.status = format!("Renamed math sheet to {name}");
            }
            Err(error) => self.status = format!("Math rename failed: {error}"),
        }
    }

    pub(crate) fn mark_math_dirty(&mut self, tx: &mut Tx) {
        self.math_state.dirty = true;
        let deadline = tx.clock() + 0.5;
        self.math_state.dirty_deadline = Some(deadline);
        tx.wake_at(deadline);
    }
}
