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
        self.tools.selected = index;
        self.run_tool();
    }

    pub(crate) fn run_tool(&mut self) {
        if self.tools.selected == 16 {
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
            self.tools.output.text = generate_json_rows(&fields, count);
            return;
        }
        if self.tools.selected == 18 {
            let left_text = self.tools.input.text.trim().to_string();
            let right_text = self.tools.secret_input.text.trim().to_string();
            self.diff.nodes.clear();
            self.diff.error.clear();
            if left_text.is_empty() || right_text.is_empty() {
                self.tools.output.text.clear();
                return;
            }
            let left = serde_json::from_str::<serde_json::Value>(&left_text);
            let right = serde_json::from_str::<serde_json::Value>(&right_text);
            match (left, right) {
                (Err(left_error), Err(_)) => {
                    self.diff.error = format!("left JSON error: {left_error}");
                }
                (Err(left_error), Ok(_)) => {
                    self.diff.error = format!("left JSON error: {left_error}");
                }
                (Ok(_), Err(right_error)) => {
                    self.diff.error = format!("right JSON error: {right_error}");
                }
                (Ok(left), Ok(right)) => {
                    // Upstream useJsonDiff auto-formats each input the moment it
                    // holds valid JSON — paste or type anything parseable and it
                    // reflows to indented form in place.
                    for (value, edit) in [
                        (&left, &mut self.tools.input),
                        (&right, &mut self.tools.secret_input),
                    ] {
                        if let Ok(pretty) = serde_json::to_string_pretty(value)
                            && pretty.trim() != edit.text.trim()
                        {
                            edit.text = pretty.clone();
                        }
                    }
                    self.diff.nodes = scripta_core::json_diff::diff_json_trees(&left, &right);
                }
            }
            self.tools.output.text.clear();
            return;
        }
        let output = if self.tools.selected == 17 {
            let count = self
                .tools.lorem_count
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(10)
                .min(1000);
            let lorem_type = match self.tools.lorem_type {
                0 => LoremType::Words,
                2 => LoremType::Paragraphs,
                _ => LoremType::Sentences,
            };
            lorem_tool_output(count, lorem_type)
        } else if self.tools.selected == 11 {
            let length = self
                .tools.password_length
                .text
                .trim()
                .parse::<usize>()
                .unwrap_or(12)
                .min(2048);
            password_tool_output(
                length,
                self.tools.password_numbers,
                self.tools.password_symbols,
                self.tools.password_uppercase,
                self.tools.password_lowercase,
            )
        } else {
            let color_input;
            let tool_text = if self.tools.selected == 8 {
                color_input = self.tools.color_hex.text.clone();
                &color_input
            } else {
                &self.tools.input.text
            };
            transform_tool(
                self.tools.selected,
                tool_text,
                &self.tools.secret_input.text,
                match self.tools.selected {
                    1 => self.tools.unicode_decode,
                    2 => self.tools.ascii_decode,
                    4 => self.tools.base64_decode,
                    14 => self.tools.url_decode,
                    25 => self.tools.html_decode,
                    _ => false,
                },
            )
        };
        self.tools.output.replace_text(output);
    }
}
