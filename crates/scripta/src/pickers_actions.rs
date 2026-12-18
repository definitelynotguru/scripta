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


    pub(crate) fn open_icon_picker(&mut self, space: IconPickerSpace, folder_id: Id, tx: &mut Tx) {
        self.icon_picker = Some(IconPickerState {
            space,
            folder_id,
            index: 0,
            tab: IconPickerTab::Icons,
        });
        self.icon_picker_state._query.replace_text("");
        tx.focus("icon-picker-search", true);
    }

    pub(crate) fn close_icon_picker(&mut self) {
        self.icon_picker = None;
    }

    pub(crate) fn icon_picker_matches(&self) -> Vec<(&'static str, &'static str)> {
        if self.icon_picker.is_none() {
            return Vec::new();
        }
        let query = self.icon_picker_state._query.text.trim().to_lowercase();
        let filter = |name: &&&str| query.is_empty() || name.contains(&query);
        folder_icon_catalog::MATERIAL_ICON_NAMES
            .iter()
            .filter(filter)
            .map(|name| ("material", *name))
            .chain(
                folder_icon_catalog::LUCIDE_ICON_NAMES
                    .iter()
                    .filter(filter)
                    .map(|name| ("lucide", *name)),
            )
            .collect()
    }

    pub(crate) fn emoji_picker_matches(&self) -> Vec<&'static emoji_catalog::EmojiEntry> {
        if self.icon_picker.is_none() {
            return Vec::new();
        }
        let query = self.icon_picker_state._query.text.trim().to_lowercase();
        emoji_catalog::emojis()
            .iter()
            .filter(|entry| {
                query.is_empty() || entry.emoji.contains(&query) || entry.keywords.contains(&query)
            })
            .collect()
    }

    pub(crate) fn apply_icon_picker_emoji(&mut self, emoji: &str) {
        let Some(picker) = self.icon_picker.take() else {
            return;
        };
        let value = Some(format!("emoji:{emoji}"));
        match picker.space {
            IconPickerSpace::Code => self.set_folder_icon(picker.folder_id, value),
            IconPickerSpace::Notes => self.set_note_folder_icon(picker.folder_id, value),
            IconPickerSpace::Http => self.set_http_folder_icon(picker.folder_id, value),
        }
    }

    pub(crate) fn apply_icon_picker_icon(&mut self, source: &str, name: &str) {
        let Some(picker) = self.icon_picker.take() else {
            return;
        };
        let value = Some(format!("{source}:{name}"));
        match picker.space {
            IconPickerSpace::Code => self.set_folder_icon(picker.folder_id, value),
            IconPickerSpace::Notes => self.set_note_folder_icon(picker.folder_id, value),
            IconPickerSpace::Http => self.set_http_folder_icon(picker.folder_id, value),
        }
    }
}
