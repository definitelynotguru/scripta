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


    pub(crate) fn select_tool(&mut self, index: usize) {
        self.tool_selected = index;
        self.run_tool();
    }

    pub(crate) fn run_tool(&mut self) {
        if self.tool_selected == 16 {
            use scripta_core::json_generator::{FIELD_TYPES, generate_json_rows};
            let count = self
                .gen_count
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(10)
                .clamp(1, 1000);
            let fields: Vec<(String, String)> = self
                .gen_fields
                .iter()
                .map(|field| {
                    (
                        field.name.text.trim().to_string(),
                        FIELD_TYPES
                            .get(field.type_index)
                            .map(|(value, _)| (*value).to_string())
                            .unwrap_or_else(|| "person.firstName".to_string()),
                    )
                })
                .collect();
            self.tool_output.text = generate_json_rows(&fields, count);
            return;
        }
        if self.tool_selected == 18 {
            let left_text = self.tool_input.text.trim().to_string();
            let right_text = self.tool_secret_input.text.trim().to_string();
            self.diff_nodes.clear();
            self.diff_error.clear();
            if left_text.is_empty() || right_text.is_empty() {
                self.tool_output.text.clear();
                return;
            }
            let left = serde_json::from_str::<serde_json::Value>(&left_text);
            let right = serde_json::from_str::<serde_json::Value>(&right_text);
            match (left, right) {
                (Err(left_error), Err(_)) => {
                    self.diff_error = format!("left JSON error: {left_error}");
                }
                (Err(left_error), Ok(_)) => {
                    self.diff_error = format!("left JSON error: {left_error}");
                }
                (Ok(_), Err(right_error)) => {
                    self.diff_error = format!("right JSON error: {right_error}");
                }
                (Ok(left), Ok(right)) => {
                    // Upstream useJsonDiff auto-formats each input the moment it
                    // holds valid JSON — paste or type anything parseable and it
                    // reflows to indented form in place.
                    for (value, edit) in [
                        (&left, &mut self.tool_input),
                        (&right, &mut self.tool_secret_input),
                    ] {
                        if let Ok(pretty) = serde_json::to_string_pretty(value)
                            && pretty.trim() != edit.text.trim()
                        {
                            edit.text = pretty.clone();
                        }
                    }
                    self.diff_nodes = scripta_core::json_diff::diff_json_trees(&left, &right);
                }
            }
            self.tool_output.text.clear();
            return;
        }
        let output = if self.tool_selected == 17 {
            let count = self
                .tool_lorem_count
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(10)
                .min(1000);
            let lorem_type = match self.tool_lorem_type {
                0 => LoremType::Words,
                2 => LoremType::Paragraphs,
                _ => LoremType::Sentences,
            };
            lorem_tool_output(count, lorem_type)
        } else if self.tool_selected == 11 {
            let length = self
                .tool_password_length
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(12)
                .min(2048);
            password_tool_output(
                length,
                self.tool_password_numbers,
                self.tool_password_symbols,
                self.tool_password_uppercase,
                self.tool_password_lowercase,
            )
        } else {
            let color_input;
            let tool_text = if self.tool_selected == 8 {
                color_input = self.tool_color_hex.text.clone();
                &color_input
            } else {
                &self.tool_input.text
            };
            transform_tool(
                self.tool_selected,
                tool_text,
                &self.tool_secret_input.text,
                match self.tool_selected {
                    1 => self.tool_unicode_decode,
                    2 => self.tool_ascii_decode,
                    4 => self.tool_base64_decode,
                    14 => self.tool_url_decode,
                    _ => false,
                },
            )
        };
        self.tool_output.replace_text(output);
    }
}
