//! Overlay dialogs: language picker, JSON node dialog, tag suggestions, cookie editor/history, import dialogs, drawing export, icon picker, command palette, confirmation. Extracted from main.rs.

use std::sync::atomic::Ordering;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::tool_logic::*;
use crate::devtools_ui::*;
use crate::notes_detail_ui::*;
use crate::note_links::*;

fn fuzzy_language_match(name: &str, query: &str) -> bool {
    let mut position = 0;
    query.chars().all(|needle| {
        name.to_lowercase()[position..]
            .find(needle.to_ascii_lowercase())
            .is_some_and(|index| {
                position += index + needle.len_utf8();
                true
            })
    })
}

fn filtered_languages(query: &str) -> Vec<(&'static str, &'static str)> {
    languages::LANGUAGES
        .iter()
        .filter(|(name, _)| query.trim().is_empty() || fuzzy_language_match(name, query.trim()))
        .copied()
        .collect()
}

pub(crate) fn language_picker_overlay(s: &State, window_height: f32) -> Option<El> {
    if !s.language_picker_open {
        return None;
    }
    let current_language = s.selected().and_then(|snippet| {
        snippet
            .fragments
            .iter()
            .find(|fragment| s.selected_fragment == Some(fragment.id))
            .or_else(|| snippet.fragments.first())
            .map(|fragment| fragment.language.clone())
    })?;
    let matches = filtered_languages(&s.language_query.text);
    let selected_index = s.language_picker_index.min(matches.len().saturating_sub(1));
    let mut rows = col().key("language-picker-rows").w_full().gap(1.0);
    for (index, (name, value)) in matches.iter().enumerate() {
        let value = *value;
        rows = rows.child(
            row()
                .key(format!("language-option-{name}-{value}"))
                .role("option")
                .label(format!("Select language {name}"))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(3.0)
                .fill(if index == selected_index {
                    MC.hover
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.language_picker_open = false;
                    s.set_fragment_language(value);
                })
                .child(text(*name).font(type_::BODY).color(MC.text).grow(1.0))
                .child(if current_language == value {
                    text("✓").font(type_::BODY).color(MC.text)
                } else {
                    text("").font(type_::BODY)
                }),
        );
    }
    if matches.is_empty() {
        rows = rows.child(
            row()
                .key("language-picker-empty")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(text("No language found").font(type_::BODY).color(MC.muted)),
        );
    }

    let sidebar_width = if s.sidebar_hidden {
        0.0
    } else {
        s.sidebar_width
    };
    let x = 72.0 + 1.0 + sidebar_width + 7.0 + s.list_width + 7.0 + 8.0;
    let height = 194.0_f32.min(window_height - 40.0).max(80.0);
    Some(
        col()
            .key("language-picker-popover")
            .role("dialog")
            .label("Select Language Mode")
            .absolute(x, (window_height - 24.0 - height - 4.0).max(4.0))
            .w(220.0)
            .h(height)
            .py(4.0)
            .px(4.0)
            .gap(4.0)
            .radius(6.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .child(
                text_input(&s.language_query, type_::BODY)
                    .key("language-search")
                    .label("Select Language Mode")
                    .placeholder("Select Language Mode", MC.faint)
                    .single_line()
                    .color(MC.text)
                    .w_full()
                    .h(32.0)
                    .px(6.0)
                    .fill(MC.hover)
                    .on_edit(|s: &mut State| &mut s.language_query)
                    .on_input_change(|s: &mut State, _: &mut Tx| s.language_picker_index = 0)
                    .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                        let matches = filtered_languages(&s.language_query.text);
                        match ev.key {
                            Key::Down if !matches.is_empty() => {
                                s.language_picker_index =
                                    (s.language_picker_index + 1).min(matches.len() - 1);
                                true
                            }
                            Key::Up => {
                                s.language_picker_index = s.language_picker_index.saturating_sub(1);
                                true
                            }
                            Key::Enter if !matches.is_empty() => {
                                let index =
                                    s.language_picker_index.min(matches.len().saturating_sub(1));
                                let (_, value) = matches[index];
                                s.language_picker_open = false;
                                s.set_fragment_language(value);
                                true
                            }
                            Key::Escape => {
                                s.language_picker_open = false;
                                true
                            }
                            _ => false,
                        }
                    }),
            )
            .child(
                col()
                    .key("language-picker-list")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(rows),
            ),
    )
}

pub(crate) fn json_node_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let label = s.json_node_dialog.as_ref()?;
    let spans = syntax_spans(&s.json_node_dialog_edit.text, "json");
    let editor = text_input(&s.json_node_dialog_edit, type_::BODY.mono())
        .key("json-node-dialog-content")
        .label("JSON node content")
        .color(MC.text)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(9.0)
        .py(7.0)
        .fill(MC.editor)
        .read_only(true)
        .return_inserts_newline(true)
        .spans(spans)
        .on_edit(|s: &mut State| &mut s.json_node_dialog_edit);
    let dialog = col()
        .key("json-node-dialog")
        .role("dialog")
        .label(format!("JSON node {label}"))
        .w(560.0)
        .h(330.0)
        .px(12.0)
        .py(10.0)
        .gap(8.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text(format!("Node content: {label}"))
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .truncate()
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("json-node-copy")
                        .role("button")
                        .label("Copy JSON node content")
                        .focusable(true)
                        .h(25.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.toast(ToastKind::Success, "Copied to clipboard");
                            tx.copy(s.json_node_dialog_edit.text.clone());
                            s.status = "JSON node content copied".into();
                        })
                        .child(text("Copy").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("json-node-close")
                        .role("button")
                        .label("Close JSON node dialog")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.json_node_dialog = None)
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(editor);
    Some(
        row()
            .key("json-node-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.35))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.json_node_dialog = None)
            .child(dialog),
    )
}

pub(crate) fn tag_suggestions_overlay(s: &State) -> Option<El> {
    if !s.tag_suggestions_open {
        return None;
    }
    let query = s.tag_edit.text.trim().to_lowercase();
    if query.is_empty() {
        return None;
    }
    let snippet = s.selected()?;
    let suggestions = s
        .vault_snap
        .tags()
        .iter()
        .filter(|tag| !snippet.tags.contains(&tag.id))
        .filter(|tag| tag.name.to_lowercase().contains(&query))
        .map(|tag| (tag.id, tag.name.clone()))
        .collect::<Vec<_>>();
    if suggestions.is_empty() {
        return None;
    }

    let mut rows = col().key("tag-suggestion-rows").w_full().gap(1.0);
    for (id, name) in suggestions.iter().take(10) {
        let id = *id;
        rows = rows.child(
            row()
                .key(format!("tag-suggestion-{id}"))
                .role("option")
                .label(format!("Add tag {name}"))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(3.0)
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.add_tag_to_current(id);
                    tx.focus("snippet-tags-input", false);
                })
                .child(text(name.clone()).font(type_::BODY).color(MC.text)),
        );
    }

    let sidebar_width = if s.sidebar_hidden {
        0.0
    } else {
        s.sidebar_width
    };
    let x = 72.0 + 1.0 + sidebar_width + 7.0 + s.list_width + 7.0 + 10.0;
    Some(
        col()
            .key("tag-suggestions")
            .role("listbox")
            .label("Tag suggestions")
            .absolute(x, 101.0)
            .w(320.0)
            .max_h(244.0)
            .py(4.0)
            .px(4.0)
            .radius(6.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(rows),
    )
}

pub(crate) fn note_tag_suggestions_overlay(s: &State) -> Option<El> {
    if !s.notes.tag_suggestions_open {
        return None;
    }
    let note_id = s.selected_note?;
    let suggestions = s.note_tag_suggestions(note_id);
    if suggestions.is_empty() {
        return None;
    }
    let mut rows = col().key("note-tag-suggestion-rows").w_full().gap(1.0);
    for (index, (id, name)) in suggestions.iter().take(10).enumerate() {
        let id = *id;
        let selected = s.notes.tag_suggestion_index == index as isize;
        rows = rows.child(
            row()
                .key(format!("note-tag-suggestion-{id}"))
                .role("button")
                .label(format!("Add note tag {name}"))
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(8.0)
                .center_y()
                .radius(3.0)
                .fill(if selected { MC.selected } else { MC.list })
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.add_tag_to_note(note_id, id);
                    tx.focus("note-tag-input", false);
                })
                .child(text(name.clone()).font(type_::BODY).color(MC.text)),
        );
    }
    Some(
        col()
            .key("note-tag-suggestions")
            .role("listbox")
            .label("Note tag suggestions")
            .absolute(14.0, 80.0)
            .w(320.0)
            .max_h(244.0)
            .py(4.0)
            .px(4.0)
            .radius(6.0)
            .fill(MC.list)
            .border(1.0, MC.border)
            .scroll(ScrollSpec::default())
            .child(rows),
    )
}

pub(crate) fn cookie_display_fields(
    record: &scripta_core::HttpCookieRecord,
) -> (String, String, String, String, String, bool, bool) {
    let mut parts = record.cookie.split(';').map(str::trim);
    let pair = parts.next().unwrap_or_default();
    let (name, value) = pair
        .split_once('=')
        .map_or((pair, ""), |(name, value)| (name.trim(), value.trim()));
    let host = record
        .url
        .parse::<url::Url>()
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| record.url.clone());
    let mut domain = host;
    let mut path = "/".to_string();
    let mut expires = "Session".to_string();
    let mut secure = false;
    let mut http_only = false;
    for attribute in parts {
        let (key, attribute_value) = attribute
            .split_once('=')
            .map_or((attribute, ""), |(key, value)| (key.trim(), value.trim()));
        match key.to_ascii_lowercase().as_str() {
            "domain" if !attribute_value.is_empty() => {
                domain = attribute_value.trim_start_matches('.').to_string();
            }
            "path" if !attribute_value.is_empty() => path = attribute_value.to_string(),
            "expires" if !attribute_value.is_empty() => expires = attribute_value.to_string(),
            "max-age" if !attribute_value.is_empty() => {
                expires = format!("Max-Age {attribute_value}");
            }
            "secure" => secure = true,
            "httponly" => http_only = true,
            _ => {}
        }
    }
    (
        name.to_string(),
        value.to_string(),
        domain,
        path,
        expires,
        secure,
        http_only,
    )
}

fn cookie_table_header() -> El {
    row()
        .key("http-cookie-table-header")
        .w_full()
        .h(25.0)
        .px(8.0)
        .center_y()
        .gap(6.0)
        .child(text("Name").font(type_::LABEL).color(MC.faint).w(108.0))
        .child(text("Value").font(type_::LABEL).color(MC.faint).w(136.0))
        .child(text("Domain").font(type_::LABEL).color(MC.faint).w(126.0))
        .child(text("Path").font(type_::LABEL).color(MC.faint).w(52.0))
        .child(text("Expires").font(type_::LABEL).color(MC.faint).w(122.0))
        .child(text("Flags").font(type_::LABEL).color(MC.faint).w(64.0))
        .child(spacer())
        .into()
}

pub(crate) fn http_history_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let (entry, snapshot) = s.http.history_dialog.as_ref()?;
    let request_tab = s.http.history_dialog_request_tab;
    let truncated = if request_tab {
        snapshot.request.truncated
    } else {
        snapshot.response.truncated
    };
    let active_content = &s.http.history_dialog_edit.text;
    let spans = syntax_spans(active_content, "text");

    let tab_button = |key: &'static str, label: &'static str, active: bool, value: bool| {
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .h(28.0)
            .px(11.0)
            .center()
            .radius(4.0)
            .fill(if active {
                MC.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(MC.hover)
            .on_press(move |s: &mut State, _: &mut Tx| {
                s.select_http_history_dialog_tab(value);
            })
            .child(text(label).font(type_::LABEL).color(if active {
                MC.text_strong
            } else {
                MC.muted
            }))
    };

    let mut notices = col().key("http-history-dialog-notices").w_full().gap(2.0);
    notices = notices.child(
        text("Secret values are masked.")
            .font(type_::LABEL)
            .color(MC.faint),
    );
    if truncated {
        notices = notices.child(
            text("Snapshot body is truncated.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
    }
    if !request_tab && snapshot.response.body_kind == "binary" {
        notices = notices.child(
            text("Binary response body is not displayed.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
    }

    let description = format!(
        "{} {} · {}",
        entry.method,
        entry.url,
        format_date(entry.requested_at)
    );
    let metadata = format!(
        "{} · {} ms",
        entry
            .status
            .map_or_else(|| "error".into(), |status| status.to_string()),
        entry.duration_ms
    );

    let dialog = col()
        .key("http-history-dialog")
        .role("dialog")
        .label("HTTP history")
        .w(780.0)
        .h(500.0)
        .px(13.0)
        .py(11.0)
        .gap(8.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("http-history-dialog-title-row")
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text("History")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("http-history-dialog-close")
                        .role("button")
                        .label("Close history snapshot")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.http.history_dialog = None)
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            text(description)
                .font(type_::BODY)
                .color(MC.muted)
                .truncate(),
        )
        .child(text(metadata).font(type_::LABEL).color(MC.faint))
        .child(
            row()
                .key("http-history-dialog-tabs")
                .w_full()
                .h(30.0)
                .gap(3.0)
                .child(tab_button(
                    "http-history-dialog-tab-request",
                    "Request",
                    request_tab,
                    true,
                ))
                .child(tab_button(
                    "http-history-dialog-tab-response",
                    "Response",
                    !request_tab,
                    false,
                )),
        )
        .child(notices)
        .child(
            text_input(&s.http.history_dialog_edit, type_::BODY.mono().lh(20.0))
                .key("http-history-dialog-viewer")
                .label("HTTP history snapshot")
                .placeholder("", MC.faint)
                .color(MC.text)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(8.0)
                .py(6.0)
                .fill(MC.editor)
                .radius(5.0)
                .read_only(true)
                .return_inserts_newline(true)
                .spans(spans)
                .rich_style(RichStyle {
                    code_bg: Color::TRANSPARENT,
                    code_block_bg: Color::TRANSPARENT,
                    ..RichStyle::default()
                })
                .code_block_style(
                    CodeBlockStyle::new()
                        .line_numbers(true)
                        .padding(0.0, 0.0)
                        .spacing(0.0)
                        .line_number_color(MC.faint)
                        .gutter_divider(Color::TRANSPARENT),
                )
                .on_edit(|s: &mut State| &mut s.http.history_dialog_edit),
        );

    Some(
        row()
            .key("http-history-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.http.history_dialog = None)
            .child(dialog),
    )
}

pub(crate) fn note_due_calendar_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.notes.due_calendar_open {
        return None;
    }
    let note = s.selected_note_obj().cloned()?;
    let id = note.id;
    let month = s
        .notes.due_calendar_month
        .unwrap_or_else(|| Local::now().date_naive());
    let first = NaiveDate::from_ymd_opt(month.year(), month.month(), 1)?;
    let today = Local::now().date_naive();
    let selected = note
        .properties
        .get("due")
        .and_then(|value| value.as_str())
        .and_then(|value| NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok());

    let mut weekday_header = row().w_full().h(22.0).center_y();
    for weekday in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
        weekday_header = weekday_header.child(
            row()
                .w(34.0)
                .center()
                .child(text(weekday).font(type_::LABEL).color(MC.faint)),
        );
    }

    let start_offset = first.weekday().num_days_from_sunday() as i64;
    let mut grid = col().w_full().gap(2.0);
    for week in 0..6 {
        let mut line = row().w_full().h(28.0).center_y();
        for weekday in 0..7 {
            let offset = week * 7 + weekday;
            let date = first + chrono::Duration::days(offset as i64 - start_offset);
            let in_month = date.month() == first.month() && date.year() == first.year();
            let is_selected = selected == Some(date);
            let is_today = date == today;
            let key_date = if in_month {
                format!("note-due-day-{}", date.day())
            } else {
                format!("note-due-adjacent-{}", date.format("%Y-%m-%d"))
            };
            line =
                line.child(
                    row()
                        .key(key_date)
                        .role("button")
                        .label(format!("Choose due date {}", date.format("%B %-d, %Y")))
                        .focusable(true)
                        .w(34.0)
                        .h(26.0)
                        .center()
                        .radius(4.0)
                        .fill(if is_selected {
                            MC.accent.alpha(0.42)
                        } else {
                            Color::TRANSPARENT
                        })
                        .border(
                            1.0,
                            if is_today {
                                MC.accent
                            } else {
                                Color::TRANSPARENT
                            },
                        )
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.choose_note_due_date(id, date);
                        })
                        .child(text(date.day().to_string()).font(type_::LABEL).color(
                            if is_selected {
                                MC.text_strong
                            } else if in_month {
                                MC.text
                            } else {
                                MC.faint
                            },
                        )),
                );
        }
        grid = grid.child(line);
    }

    let mut footer = row().w_full().h(28.0).center_y();
    if selected.is_some() {
        footer = footer.child(
            row()
                .key("note-due-clear")
                .role("button")
                .label("Clear due date")
                .focusable(true)
                .w_full()
                .h(24.0)
                .px(8.0)
                .center_y()
                .gap(5.0)
                .radius(4.0)
                .fill(Color::TRANSPARENT)
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.clear_note_due_date(id))
                .child(icon(&icons::X, 11.0).color(MC.muted))
                .child(text("Clear due date").font(type_::LABEL).color(MC.text)),
        );
    }

    let dialog = col()
        .key("note-due-calendar")
        .role("dialog")
        .label("Choose task due date")
        .w(260.0)
        .px(10.0)
        .py(9.0)
        .gap(6.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    row()
                        .key("note-due-prev-month")
                        .role("button")
                        .label("Previous month")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.shift_note_due_calendar_month(-1);
                        })
                        .child(text("‹").font(type_::BODY).color(MC.text)),
                )
                .child(
                    row()
                        .grow(1.0)
                        .center()
                        .gap(2.0)
                        .child({
                            let month0 = first.month0();
                            let year = first.year();
                            row()
                                .key("note-due-month-select")
                                .role("button")
                                .label("Choose calendar month")
                                .focusable(true)
                                .h(24.0)
                                .px(5.0)
                                .center()
                                .gap(2.0)
                                .radius(4.0)
                                .hover(MC.hover)
                                .on_layout_tx(|s: &mut State, rect, tx: &mut Tx| {
                                    if s.notes.due_month_rect != Some(rect) {
                                        s.notes.due_month_rect = Some(rect);
                                    }
                                    tx.live_only();
                                })
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    let mut menu = PopupMenu::new();
                                    for item_month in 0..12 {
                                        let date = NaiveDate::from_ymd_opt(2000, item_month + 1, 1)
                                            .expect("valid calendar month");
                                        menu = menu.item(
                                            PopupItem::new(
                                                item_month.to_string(),
                                                date.format("%b").to_string(),
                                            )
                                            .checked(item_month == month0),
                                        );
                                    }
                                    let rect =
                                        s.notes.due_month_rect.unwrap_or([0.0, 0.0, 0.0, 0.0]);
                                    tx.popup_menu(
                                        menu,
                                        rune::PointerPress {
                                            x: rect[0],
                                            y: rect[1] + rect[3] + 2.0,
                                        },
                                        move |s: &mut State, picked, _: &mut Tx| {
                                            if let Some(item_month) =
                                                picked.and_then(|value| value.parse::<u32>().ok())
                                            {
                                                s.set_note_due_calendar_month(year, item_month);
                                            }
                                        },
                                    );
                                })
                                .child(
                                    text(first.format("%b").to_string())
                                        .font(type_::TITLE)
                                        .color(MC.text_strong),
                                )
                                .child(icon(&icons::CHEVRON_DOWN, 9.0).color(MC.muted))
                        })
                        .child({
                            let year = first.year();
                            let base_year = today.year();
                            row()
                                .key("note-due-year-select")
                                .role("button")
                                .label("Choose calendar year")
                                .focusable(true)
                                .h(24.0)
                                .px(5.0)
                                .center()
                                .gap(2.0)
                                .radius(4.0)
                                .hover(MC.hover)
                                .on_layout_tx(|s: &mut State, rect, tx: &mut Tx| {
                                    if s.notes.due_year_rect != Some(rect) {
                                        s.notes.due_year_rect = Some(rect);
                                    }
                                    tx.live_only();
                                })
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    let mut menu = PopupMenu::new();
                                    for item_year in (base_year - 100)..=(base_year + 10) {
                                        menu = menu.item(
                                            PopupItem::new(
                                                item_year.to_string(),
                                                item_year.to_string(),
                                            )
                                            .checked(item_year == year),
                                        );
                                    }
                                    let rect = s.notes.due_year_rect.unwrap_or([0.0, 0.0, 0.0, 0.0]);
                                    tx.popup_menu(
                                        menu,
                                        rune::PointerPress {
                                            x: rect[0],
                                            y: rect[1] + rect[3] + 2.0,
                                        },
                                        move |s: &mut State, picked, _: &mut Tx| {
                                            if let Some(item_year) =
                                                picked.and_then(|value| value.parse::<i32>().ok())
                                            {
                                                s.set_note_due_calendar_month(
                                                    item_year,
                                                    s.notes.due_calendar_month
                                                        .unwrap_or_else(|| {
                                                            Local::now().date_naive()
                                                        })
                                                        .month0(),
                                                );
                                            }
                                        },
                                    );
                                })
                                .child(
                                    text(first.year().to_string())
                                        .font(type_::TITLE)
                                        .color(MC.text_strong),
                                )
                                .child(icon(&icons::CHEVRON_DOWN, 9.0).color(MC.muted))
                        }),
                )
                .child(
                    row()
                        .key("note-due-next-month")
                        .role("button")
                        .label("Next month")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.shift_note_due_calendar_month(1);
                        })
                        .child(text("›").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(weekday_header)
        .child(grid)
        .child(footer);

    let anchor = s
        .notes.due_button_rect
        .unwrap_or([window_width - 320.0, 84.0, 110.0, 24.0]);
    let popup_width = 260.0;
    let popup_height = 292.0;
    let x = anchor[0].clamp(8.0, (window_width - popup_width - 8.0).max(8.0));
    let y = (anchor[1] + anchor[3] + 6.0)
        .min((window_height - popup_height - 8.0).max(8.0))
        .max(8.0);

    Some(
        row()
            .key("note-due-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .on_press(|s: &mut State, _: &mut Tx| s.notes.due_calendar_open = false)
            .child(dialog.absolute(x, y)),
    )
}

pub(crate) fn note_import_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let dialog = s.notes.import_dialog.as_ref()?;
    let file_names = dialog
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .take(4)
        .collect::<Vec<_>>()
        .join(", ");
    let more_files = dialog.files.len().saturating_sub(4);
    let mut body = col().key("note-import-dialog-body").w_full().gap(8.0);

    body = body.child(
        row()
            .key("note-import-dropzone")
            .on_drop_files(|s: &mut State, files, _| s.import_note_dropped_files(files))
            .w_full()
            .h(58.0)
            .px(10.0)
            .center_y()
            .gap(8.0)
            .radius(5.0)
            .fill(MC.editor)
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(
                        text("Obsidian Markdown folder")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text("Choose or drop .md files and folders")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                row()
                    .key("note-import-choose-folder")
                    .role("button")
                    .label("Choose Obsidian import folder")
                    .focusable(true)
                    .h(28.0)
                    .px(11.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.border)
                    .on_press(|s: &mut State, tx: &mut Tx| s.import_obsidian_folder(tx))
                    .child(text("Choose folder").font(type_::LABEL).color(MC.text)),
            ),
    );

    if dialog.parsed.is_some() {
        body = body.child(
            col()
                .key("note-import-source-files")
                .w_full()
                .gap(2.0)
                .child(
                    text(if dialog.files.is_empty() {
                        "Source files: none".into()
                    } else if more_files == 0 {
                        format!("Source files: {file_names}")
                    } else {
                        format!("Source files: {file_names} +{more_files} more")
                    })
                    .font(type_::BODY)
                    .color(MC.muted)
                    .truncate(),
                )
                .child(
                    text("Review the notes before writing them into the vault.")
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );

        let stat = |key: &'static str, label: &'static str, value: usize| {
            col()
                .key(key)
                .grow(1.0)
                .px(9.0)
                .py(7.0)
                .gap(1.0)
                .radius(5.0)
                .fill(MC.editor)
                .child(text(label).font(type_::LABEL).color(MC.faint))
                .child(
                    text(value.to_string())
                        .font(type_::TITLE)
                        .color(MC.text_strong),
                )
        };
        body = body.child(
            row()
                .key("note-import-summary")
                .w_full()
                .gap(7.0)
                .child(stat(
                    "note-import-summary-notes",
                    "Notes",
                    dialog.preview.notes,
                ))
                .child(stat(
                    "note-import-summary-folders",
                    "Folders",
                    dialog.preview.folders.len(),
                ))
                .child(stat(
                    "note-import-summary-tags",
                    "Tags",
                    dialog.preview.tags.len(),
                )),
        );

        body = body.child(text("Folders").font(type_::LABEL).color(MC.text_strong));
        if dialog.preview.folders.is_empty() {
            body = body.child(
                text("Notes will be imported into the Obsidian collection root.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, (folder, count)) in dialog.preview.folders.iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("note-import-folder-{index}"))
                    .w_full()
                    .h(27.0)
                    .px(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(MC.editor)
                    .child(
                        text(folder.clone())
                            .font(type_::BODY)
                            .color(MC.text)
                            .truncate()
                            .grow(1.0),
                    )
                    .child(
                        text(format!("{count} notes"))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }

        body = body.child(text("Tags").font(type_::LABEL).color(MC.text_strong));
        body = body.child(
            text(if dialog.preview.tags.is_empty() {
                "No tags will be imported.".into()
            } else {
                dialog.preview.tags.join(", ")
            })
            .key("note-import-tags")
            .font(type_::BODY)
            .color(MC.muted)
            .w_full(),
        );

        if !dialog.preview.warnings.is_empty() {
            body = body.child(text("Warnings").font(type_::LABEL).color(MC.text_strong));
            for (index, warning) in dialog.preview.warnings.iter().enumerate() {
                body = body.child(
                    text(format!("• {warning}"))
                        .key(format!("note-import-warning-{index}"))
                        .font(type_::LABEL)
                        .color(rgb(185, 120, 30))
                        .w_full(),
                );
            }
        }
    }

    let dialog_ui = col()
        .key("note-import-dialog")
        .role("dialog")
        .label("Import notes")
        .w(640.0)
        .h(500.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("note-import-dialog-title-row")
                .w_full()
                .h(29.0)
                .center_y()
                .child(
                    text("Import")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("note-import-close")
                        .role("button")
                        .label("Close import preview")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_note_import_dialog())
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("note-import-preview-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .key("note-import-dialog-actions")
                .w_full()
                .h(32.0)
                .center_y()
                .gap(8.0)
                .child(spacer())
                .child(
                    row()
                        .key("note-import-cancel")
                        .role("button")
                        .label("Cancel import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_note_import_dialog())
                        .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                )
                .child({
                    let importable = dialog.preview.notes > 0;
                    row()
                        .key("note-import-apply")
                        .role("button")
                        .label("Apply notes import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(if importable { MC.accent } else { MC.hover })
                        .hover(if importable { MC.accent } else { MC.hover })
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            if importable {
                                s.apply_note_import_dialog();
                            }
                        })
                        .child(text("Import").font(type_::LABEL).color(if importable {
                            rgb(255, 255, 255)
                        } else {
                            MC.faint
                        }))
                }),
        );

    Some(
        row()
            .key("note-import-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_note_import_dialog())
            .child(dialog_ui),
    )
}

pub(crate) fn snippet_import_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let dialog = s.snippet_import_dialog.as_ref()?;
    let file_names = dialog
        .files
        .iter()
        .map(|file| file.relative_path.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut body = col().key("snippet-import-dialog-body").w_full().gap(8.0);

    let source_button = |source: SnippetImportSource, key: &'static str| {
        let selected = dialog.source == source;
        row()
            .key(key)
            .role("button")
            .label(format!("Use {} import format", source.label()))
            .focusable(true)
            .h(27.0)
            .px(10.0)
            .center()
            .radius(5.0)
            .fill(if selected { MC.accent } else { MC.hover })
            .hover(if selected { MC.accent } else { MC.border })
            .on_press(move |s: &mut State, _: &mut Tx| s.set_snippet_import_source(source))
            .child(text(source.label()).font(type_::LABEL).color(if selected {
                rgb(255, 255, 255)
            } else {
                MC.text
            }))
    };
    body = body.child(
        row()
            .key("snippet-import-sources")
            .w_full()
            .h(29.0)
            .gap(6.0)
            .child(source_button(
                SnippetImportSource::VSCode,
                "snippet-import-source-vscode",
            ))
            .child(source_button(
                SnippetImportSource::Raycast,
                "snippet-import-source-raycast",
            ))
            .child(source_button(
                SnippetImportSource::SnippetsLab,
                "snippet-import-source-snippetslab",
            ))
            .child(source_button(
                SnippetImportSource::GitHubGist,
                "snippet-import-source-gist",
            )),
    );

    body = body.child(
        row()
            .key("snippet-import-dropzone")
            .on_drop_files(|s: &mut State, files, _| s.import_snippet_dropped_files(files))
            .w_full()
            .h(58.0)
            .px(10.0)
            .center_y()
            .gap(8.0)
            .radius(5.0)
            .fill(MC.editor)
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(
                        text("VS Code, Raycast, or SnippetsLab")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text("Choose or drop .json or .code-snippets files")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                row()
                    .key("snippet-import-choose-files")
                    .role("button")
                    .label("Choose snippet import files")
                    .focusable(true)
                    .h(28.0)
                    .px(11.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.border)
                    .on_press(|s: &mut State, tx: &mut Tx| s.import_snippet_documents(tx))
                    .child(text("Choose files").font(type_::LABEL).color(MC.text)),
            ),
    );

    body = body.child(
        col()
            .key("snippet-import-gist-section")
            .w_full()
            .gap(4.0)
            .child(text("GitHub Gist URL").font(type_::LABEL).color(MC.faint))
            .child(
                row()
                    .w_full()
                    .h(30.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        text_input(&s.snippet_import_gist_edit, type_::LABEL)
                            .key("snippet-import-gist-url")
                            .label("GitHub Gist URL")
                            .placeholder("https://gist.github.com/user/gist-id", MC.faint)
                            .single_line()
                            .grow(1.0)
                            .h(27.0)
                            .px(7.0)
                            .fill(MC.editor)
                            .radius(5.0)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.snippet_import_gist_edit),
                    )
                    .child({
                        let enabled = !s.snippet_import_gist_edit.text.trim().is_empty();
                        row()
                            .key("snippet-import-gist-preview")
                            .role("button")
                            .label("Preview GitHub Gist import")
                            .focusable(true)
                            .h(27.0)
                            .px(10.0)
                            .center()
                            .radius(5.0)
                            .fill(if enabled { MC.hover } else { MC.editor })
                            .hover(if enabled { MC.border } else { MC.editor })
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                if enabled {
                                    s.preview_github_gist_import();
                                }
                            })
                            .child(text("Preview").font(type_::LABEL).color(if enabled {
                                MC.text
                            } else {
                                MC.faint
                            }))
                    }),
            ),
    );

    if !dialog.files.is_empty() || dialog.parsed.is_some() {
        body = body.child(
            col()
                .key("snippet-import-source-files")
                .w_full()
                .gap(2.0)
                .child(
                    text(if dialog.source == SnippetImportSource::GitHubGist {
                        format!(
                            "Source: GitHub Gist {}",
                            s.snippet_import_gist_edit.text.trim()
                        )
                    } else {
                        format!(
                            "Source files: {}",
                            if file_names.is_empty() {
                                "none".into()
                            } else {
                                file_names
                            }
                        )
                    })
                    .font(type_::BODY)
                    .color(MC.muted)
                    .truncate(),
                )
                .child(
                    text("Review the snippets before writing them into the vault.")
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );

        let stat = |key: &'static str, label: &'static str, value: usize| {
            col()
                .key(key)
                .grow(1.0)
                .px(9.0)
                .py(7.0)
                .gap(1.0)
                .radius(5.0)
                .fill(MC.editor)
                .child(text(label).font(type_::LABEL).color(MC.faint))
                .child(
                    text(value.to_string())
                        .font(type_::TITLE)
                        .color(MC.text_strong),
                )
        };
        body = body.child(
            row()
                .key("snippet-import-summary")
                .w_full()
                .gap(7.0)
                .child(stat(
                    "snippet-import-summary-snippets",
                    "Snippets",
                    dialog.preview.snippets,
                ))
                .child(stat(
                    "snippet-import-summary-folders",
                    "Folders",
                    dialog.preview.folders.len(),
                ))
                .child(stat(
                    "snippet-import-summary-tags",
                    "Tags",
                    dialog.preview.tags.len(),
                )),
        );

        body = body.child(text("Folders").font(type_::LABEL).color(MC.text_strong));
        if dialog.preview.folders.is_empty() {
            body = body.child(
                text("Snippets will be imported into the source collection root.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, (folder, count)) in dialog.preview.folders.iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("snippet-import-folder-{index}"))
                    .w_full()
                    .h(27.0)
                    .px(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(MC.editor)
                    .child(
                        text(folder.clone())
                            .font(type_::BODY)
                            .color(MC.text)
                            .truncate()
                            .grow(1.0),
                    )
                    .child(
                        text(format!("{count} snippets"))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }

        body = body.child(text("Tags").font(type_::LABEL).color(MC.text_strong));
        body = body.child(
            text(if dialog.preview.tags.is_empty() {
                "No tags will be imported.".into()
            } else {
                dialog.preview.tags.join(", ")
            })
            .key("snippet-import-tags")
            .font(type_::BODY)
            .color(MC.muted)
            .w_full(),
        );

        if !dialog.preview.warnings.is_empty() {
            body = body.child(text("Warnings").font(type_::LABEL).color(MC.text_strong));
            for (index, warning) in dialog.preview.warnings.iter().enumerate() {
                body = body.child(
                    text(format!("• {warning}"))
                        .key(format!("snippet-import-warning-{index}"))
                        .font(type_::LABEL)
                        .color(rgb(185, 120, 30))
                        .w_full(),
                );
            }
        }
    }

    let dialog_ui = col()
        .key("snippet-import-dialog")
        .role("dialog")
        .label("Import snippets")
        .w(640.0)
        .h(500.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("snippet-import-dialog-title-row")
                .w_full()
                .h(29.0)
                .center_y()
                .child(
                    text("Import")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("snippet-import-close")
                        .role("button")
                        .label("Close import preview")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_snippet_import_dialog())
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("snippet-import-preview-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .key("snippet-import-dialog-actions")
                .w_full()
                .h(32.0)
                .center_y()
                .gap(8.0)
                .child(spacer())
                .child(
                    row()
                        .key("snippet-import-cancel")
                        .role("button")
                        .label("Cancel import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_snippet_import_dialog())
                        .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                )
                .child({
                    let importable = dialog.preview.snippets > 0;
                    row()
                        .key("snippet-import-apply")
                        .role("button")
                        .label("Apply snippet import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(if importable { MC.accent } else { MC.hover })
                        .hover(if importable { MC.accent } else { MC.hover })
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            if importable {
                                s.apply_snippet_import_dialog();
                            }
                        })
                        .child(text("Import").font(type_::LABEL).color(if importable {
                            rgb(255, 255, 255)
                        } else {
                            MC.faint
                        }))
                }),
        );

    Some(
        row()
            .key("snippet-import-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_snippet_import_dialog())
            .child(dialog_ui),
    )
}

pub(crate) fn http_import_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let dialog = s.http.import_dialog.as_ref()?;
    let file_names = dialog
        .files
        .iter()
        .map(|file| file.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let mut body = col().key("http-import-dialog-body").w_full().gap(8.0);

    body = body.child(
        row()
            .key("http-import-dropzone")
            .on_drop_files(|s: &mut State, files, _| s.import_http_dropped_files(files))
            .w_full()
            .h(58.0)
            .px(10.0)
            .center_y()
            .gap(8.0)
            .radius(5.0)
            .fill(MC.editor)
            .child(
                col()
                    .grow(1.0)
                    .gap(2.0)
                    .child(
                        text("Postman, OpenAPI, or Bruno/OpenCollection")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text("Choose .json, .yaml, .yml, or .zip files")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                row()
                    .key("http-import-choose-files")
                    .role("button")
                    .label("Choose HTTP import files")
                    .focusable(true)
                    .h(28.0)
                    .px(11.0)
                    .center()
                    .radius(5.0)
                    .fill(MC.hover)
                    .hover(MC.border)
                    .on_press(|s: &mut State, tx: &mut Tx| s.import_http_documents(tx))
                    .child(text("Choose files").font(type_::LABEL).color(MC.text)),
            ),
    );

    if !dialog.files.is_empty() {
        body = body.child(
        col()
            .key("http-import-source")
            .w_full()
            .gap(2.0)
            .child(
                text(format!(
                    "Source files: {}",
                    if file_names.is_empty() {
                        "none".into()
                    } else {
                        file_names.clone()
                    }
                ))
                .font(type_::BODY)
                .color(MC.muted)
                .truncate(),
            )
            .child(
                text("Review the collections and environments before writing them into the vault.")
                    .font(type_::LABEL)
                    .color(MC.faint),
            ),
    );

        let total_requests = dialog
            .preview
            .collections
            .iter()
            .map(|collection| collection.requests)
            .sum::<usize>();
        let stat = |key: &'static str, label: &'static str, value: usize| {
            col()
                .key(key)
                .grow(1.0)
                .px(9.0)
                .py(7.0)
                .gap(1.0)
                .radius(5.0)
                .fill(MC.editor)
                .child(text(label).font(type_::LABEL).color(MC.faint))
                .child(
                    text(value.to_string())
                        .font(type_::TITLE)
                        .color(MC.text_strong),
                )
        };
        body = body.child(
            row()
                .key("http-import-summary")
                .w_full()
                .gap(7.0)
                .child(stat(
                    "http-import-summary-collections",
                    "Collections",
                    dialog.preview.collections.len(),
                ))
                .child(stat(
                    "http-import-summary-requests",
                    "Requests",
                    total_requests,
                ))
                .child(stat(
                    "http-import-summary-environments",
                    "Environments",
                    dialog.preview.environments.len(),
                )),
        );

        body = body.child(text("Collections").font(type_::LABEL).color(MC.text_strong));
        if dialog.preview.collections.is_empty() {
            body = body.child(
                text("No collections will be imported.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, collection) in dialog.preview.collections.iter().enumerate() {
            body = body.child(
                col()
                    .key(format!("http-import-collection-{index}"))
                    .w_full()
                    .px(9.0)
                    .py(7.0)
                    .gap(4.0)
                    .radius(5.0)
                    .fill(MC.editor)
                    .child(
                        row()
                            .w_full()
                            .center_y()
                            .child(
                                text(collection.name.clone())
                                    .font(type_::BODY)
                                    .color(MC.text_strong)
                                    .truncate()
                                    .grow(1.0),
                            )
                            .child(
                                text(format!(
                                    "{} folders · {} requests",
                                    collection.folders, collection.requests
                                ))
                                .font(type_::LABEL)
                                .color(MC.faint),
                            ),
                    ),
            );
        }

        body = body.child(
            text("Environments")
                .font(type_::LABEL)
                .color(MC.text_strong),
        );
        if dialog.preview.environments.is_empty() {
            body = body.child(
                text("No environments will be imported.")
                    .font(type_::BODY)
                    .color(MC.faint),
            );
        }
        for (index, environment) in dialog.preview.environments.iter().enumerate() {
            body = body.child(
                row()
                    .key(format!("http-import-environment-{index}"))
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .center_y()
                    .radius(4.0)
                    .fill(MC.editor)
                    .child(
                        text(environment.name.clone())
                            .font(type_::BODY)
                            .color(MC.text)
                            .truncate()
                            .grow(1.0),
                    )
                    .child(
                        text(format!("{} variables", environment.variables))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }

        if !dialog.preview.environments.is_empty() {
            body = body.child(
            text("Environment values are imported as plain text. Review secrets before sharing the vault.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
        }

        let runtime_rows = dialog
            .preview
            .collections
            .iter()
            .flat_map(|collection| {
                collection
                    .runtime
                    .iter()
                    .map(move |request| (collection.name.clone(), request))
            })
            .collect::<Vec<_>>();
        if !runtime_rows.is_empty() {
            body = body.child(
                text("Runtime review")
                    .font(type_::LABEL)
                    .color(MC.text_strong),
            );
            for (index, (collection, request)) in runtime_rows.iter().enumerate() {
                body = body.child(
                    col()
                        .key(format!("http-import-runtime-{index}"))
                        .w_full()
                        .px(8.0)
                        .py(6.0)
                        .gap(1.0)
                        .radius(4.0)
                        .fill(MC.editor)
                        .child(
                            text(format!("{collection} / {}", request.name))
                                .font(type_::LABEL)
                                .color(MC.text)
                                .truncate(),
                        )
                        .child(
                            text(format!(
                                "Assertions: {} · scripts: {}",
                                request.assertions, request.scripts
                            ))
                            .font(type_::LABEL)
                            .color(if request.scripts == "blocked" {
                                rgb(185, 120, 30)
                            } else {
                                MC.faint
                            }),
                        ),
                );
            }
            body = body.child(
                text("Imported scripts stay untrusted until you explicitly trust each request.")
                    .font(type_::LABEL)
                    .color(MC.faint),
            );
        }

        if !dialog.preview.warnings.is_empty() {
            body = body.child(text("Warnings").font(type_::LABEL).color(MC.text_strong));
            for (index, warning) in dialog.preview.warnings.iter().enumerate() {
                body = body.child(
                    text(format!("• {warning}"))
                        .key(format!("http-import-warning-{index}"))
                        .font(type_::LABEL)
                        .color(rgb(185, 120, 30))
                        .w_full(),
                );
            }
        }
    }

    let dialog_ui = col()
        .key("http-import-dialog")
        .role("dialog")
        .label("Import HTTP files")
        .w(700.0)
        .h(520.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("http-import-dialog-title-row")
                .w_full()
                .h(29.0)
                .center_y()
                .child(
                    text("Import")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("http-import-close")
                        .role("button")
                        .label("Close import preview")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_http_import_dialog())
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("http-import-preview-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .key("http-import-dialog-actions")
                .w_full()
                .h(32.0)
                .center_y()
                .gap(8.0)
                .child(spacer())
                .child(
                    row()
                        .key("http-import-cancel")
                        .role("button")
                        .label("Cancel import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.close_http_import_dialog())
                        .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                )
                .child({
                    let importable = !dialog.preview.collections.is_empty()
                        || !dialog.preview.environments.is_empty();
                    row()
                        .key("http-import-apply")
                        .role("button")
                        .label("Apply import")
                        .focusable(true)
                        .h(29.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(if importable { MC.accent } else { MC.hover })
                        .hover(if importable { MC.accent } else { MC.hover })
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            if importable {
                                s.apply_http_import_dialog();
                            }
                        })
                        .child(text("Import").font(type_::LABEL).color(if importable {
                            rgb(255, 255, 255)
                        } else {
                            MC.faint
                        }))
                }),
        );

    Some(
        row()
            .key("http-import-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_http_import_dialog())
            .child(dialog_ui),
    )
}

fn cookie_editor_input<F>(
    edit: &TextEdit,
    key: &'static str,
    label: &'static str,
    width: f32,
    on_edit: F,
) -> El
where
    F: for<'a> Fn(&'a mut State) -> &'a mut TextEdit + 'static,
{
    text_input(edit, type_::LABEL)
        .key(key)
        .label(label)
        .single_line()
        .color(MC.text)
        .w(width)
        .h(25.0)
        .px(6.0)
        .fill(MC.app_bg)
        .radius(4.0)
        .on_edit(on_edit)
        .into()
}

/// One inline-editable cookie table cell — upstream's editable-table
/// interaction: the cell shows text until clicked, then becomes an input that
/// commits on Enter (upstream also commits on blur; Escape reverts).
fn http_cookie_flag_cell(index: usize, secure_flag: bool, on: bool) -> El {
    // upstream renders secure/httpOnly as immediate-toggle checkboxes
    let key = if secure_flag { "s" } else { "h" };
    row()
        .key(format!("http-cookie-flag-{index}-{key}"))
        .role("button")
        .label(if secure_flag {
            "Toggle Secure"
        } else {
            "Toggle HttpOnly"
        })
        .focusable(true)
        .w(30.0)
        .h(31.0)
        .center()
        .on_press(move |s: &mut State, _: &mut Tx| s.toggle_http_cookie_flag(index, secure_flag))
        .child(
            row()
                .w(13.0)
                .h(13.0)
                .center()
                .radius(3.0)
                .fill(if on { MC.accent } else { Color::TRANSPARENT })
                .border(1.0, if on { MC.accent } else { MC.border })
                .child(if on {
                    text("\u{2713}").font(type_::LABEL).color(Color::WHITE)
                } else {
                    text("").font(type_::LABEL)
                }),
        )
        .into()
}

fn http_cookie_cell(
    s: &State,
    index: usize,
    column: usize,
    value: &str,
    width: f32,
    color: Color,
) -> El {
    if s.http.cookie_editing_cell == Some((index, column)) {
        return text_input(&s.http.cookie_cell_edit, type_::LABEL)
            .key("http-cookie-cell-input")
            .label("Edit cookie field")
            .single_line()
            .color(MC.text)
            .w(width)
            .h(24.0)
            .px(2.0)
            .fill(MC.app_bg)
            .radius(3.0)
            .on_edit(|s: &mut State| &mut s.http.cookie_cell_edit)
            .on_submit(|s: &mut State, _: &mut Tx| s.commit_http_cookie_cell())
            .on_focus_change(|s: &mut State, focused, _: &mut Tx| {
                // upstream's editable table commits on blur; Escape-level
                // cancellation stays available through the input itself
                if !focused && s.http.cookie_editing_cell.is_some() {
                    s.commit_http_cookie_cell();
                }
            })
            .into();
    }
    let value = value.to_string();
    let edit_value = value.clone();
    row()
        .key(format!("http-cookie-cell-{index}-{column}"))
        .role("button")
        .label(format!("Edit cookie field {value}"))
        .focusable(true)
        .h(24.0)
        .w(width)
        .center_y()
        .on_press(move |s: &mut State, tx: &mut Tx| {
            s.http.cookie_cell_edit.replace_text(edit_value.clone());
            s.http.cookie_editing_cell = Some((index, column));
            tx.focus("http-cookie-cell-input", true);
        })
        .child(
            text(value.clone())
                .font(type_::LABEL)
                .color(color)
                .truncate(),
        )
        .into()
}

pub(crate) fn http_cookie_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.http.cookie_dialog_open {
        return None;
    }
    let scope = s.root.to_string_lossy().into_owned();
    let records = scripta_core::list_http_cookie_records(&scope);
    let query = s.http.cookie_query.text.to_lowercase();
    let visible = records
        .iter()
        .enumerate()
        .filter(|(_, record)| {
            let (name, value, domain, path, _, _, _) = cookie_display_fields(record);
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || value.to_lowercase().contains(&query)
                || domain.to_lowercase().contains(&query)
                || path.to_lowercase().contains(&query)
        })
        .collect::<Vec<_>>();

    let mut rows = col().key("http-cookie-dialog-rows").w_full().gap(1.0);
    if visible.is_empty() {
        rows = rows.child(
            row()
                .key("http-cookie-dialog-empty")
                .h(52.0)
                .center()
                .child(text("No cookies").font(type_::BODY).color(MC.faint)),
        );
    }
    for (index, record) in visible {
        let (name, value, domain, path, expires, secure, http_only) = cookie_display_fields(record);
        if s.http.cookie_edit_index == Some(index) {
            rows = rows.child(
                col()
                    .key(format!("http-cookie-editor-{index}"))
                    .w_full()
                    .px(8.0)
                    .py(7.0)
                    .gap(7.0)
                    .fill(MC.selected)
                    .child(
                        row()
                            .key("http-cookie-editor-modes")
                            .w_full()
                            .h(24.0)
                            .gap(5.0)
                            .child(
                                row()
                                    .key("http-cookie-structured-mode")
                                    .role("button")
                                    .label("Structured cookie editor")
                                    .focusable(true)
                                    .h(23.0)
                                    .px(8.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(if s.http.cookie_raw_mode {
                                        Color::TRANSPARENT
                                    } else {
                                        MC.hover
                                    })
                                    .hover(MC.border)
                                    .on_press(|s: &mut State, _: &mut Tx| {
                                        s.set_http_cookie_raw_mode(false)
                                    })
                                    .child(text("Structured").font(type_::LABEL).color(MC.text)),
                            )
                            .child(
                                row()
                                    .key("http-cookie-raw-mode")
                                    .role("button")
                                    .label("Raw cookie editor")
                                    .focusable(true)
                                    .h(23.0)
                                    .px(8.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(if s.http.cookie_raw_mode {
                                        MC.hover
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover(MC.border)
                                    .on_press(|s: &mut State, _: &mut Tx| {
                                        s.set_http_cookie_raw_mode(true)
                                    })
                                    .child(text("Raw").font(type_::LABEL).color(MC.text)),
                            ),
                    )
                    .child(if s.http.cookie_raw_mode {
                        text_input(&s.http.cookie_raw_edit, type_::LABEL)
                            .key("http-cookie-raw-editor")
                            .label("Raw cookie")
                            .single_line()
                            .color(MC.text)
                            .w_full()
                            .h(25.0)
                            .px(6.0)
                            .fill(MC.app_bg)
                            .radius(4.0)
                            .on_edit(|s: &mut State| &mut s.http.cookie_raw_edit)
                            .into()
                    } else {
                        col()
                            .key("http-cookie-structured-editor")
                            .w_full()
                            .gap(5.0)
                            .child(
                                row()
                                    .key("http-cookie-structured-row-main")
                                    .w_full()
                                    .gap(5.0)
                                    .child(cookie_editor_input(
                                        &s.http.cookie_name_edit,
                                        "http-cookie-name-editor",
                                        "Cookie name",
                                        112.0,
                                        |s: &mut State| &mut s.http.cookie_name_edit,
                                    ))
                                    .child(cookie_editor_input(
                                        &s.http.cookie_value_edit,
                                        "http-cookie-value-editor",
                                        "Cookie value",
                                        150.0,
                                        |s: &mut State| &mut s.http.cookie_value_edit,
                                    ))
                                    .child(cookie_editor_input(
                                        &s.http.cookie_domain_edit,
                                        "http-cookie-domain-editor",
                                        "Cookie domain",
                                        145.0,
                                        |s: &mut State| &mut s.http.cookie_domain_edit,
                                    )),
                            )
                            .child(
                                row()
                                    .key("http-cookie-structured-row-metadata")
                                    .w_full()
                                    .center_y()
                                    .gap(5.0)
                                    .child(cookie_editor_input(
                                        &s.http.cookie_path_edit,
                                        "http-cookie-path-editor",
                                        "Cookie path",
                                        78.0,
                                        |s: &mut State| &mut s.http.cookie_path_edit,
                                    ))
                                    .child(cookie_editor_input(
                                        &s.http.cookie_expires_edit,
                                        "http-cookie-expires-editor",
                                        "Cookie expiry",
                                        176.0,
                                        |s: &mut State| &mut s.http.cookie_expires_edit,
                                    ))
                                    .child(
                                        row()
                                            .key("http-cookie-toggle-secure")
                                            .role("button")
                                            .label("Toggle Secure cookie flag")
                                            .focusable(true)
                                            .h(25.0)
                                            .px(8.0)
                                            .center()
                                            .radius(4.0)
                                            .fill(if s.http.cookie_secure {
                                                MC.selected
                                            } else {
                                                MC.app_bg
                                            })
                                            .hover(MC.border)
                                            .on_press(|s: &mut State, _: &mut Tx| {
                                                s.http.cookie_secure = !s.http.cookie_secure;
                                            })
                                            .child(
                                                text("Secure").font(type_::LABEL).color(MC.text),
                                            ),
                                    )
                                    .child(
                                        row()
                                            .key("http-cookie-toggle-httponly")
                                            .role("button")
                                            .label("Toggle HttpOnly cookie flag")
                                            .focusable(true)
                                            .h(25.0)
                                            .px(8.0)
                                            .center()
                                            .radius(4.0)
                                            .fill(if s.http.cookie_http_only {
                                                MC.selected
                                            } else {
                                                MC.app_bg
                                            })
                                            .hover(MC.border)
                                            .on_press(|s: &mut State, _: &mut Tx| {
                                                s.http.cookie_http_only = !s.http.cookie_http_only;
                                            })
                                            .child(
                                                text("HttpOnly").font(type_::LABEL).color(MC.text),
                                            ),
                                    ),
                            )
                            .into()
                    })
                    .child(
                        row()
                            .key(format!("http-cookie-editor-actions-{index}"))
                            .w_full()
                            .gap(7.0)
                            .child(spacer())
                            .child(
                                row()
                                    .key("http-cookie-cancel-edit")
                                    .role("button")
                                    .label("Cancel cookie edit")
                                    .focusable(true)
                                    .h(25.0)
                                    .px(9.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(MC.hover)
                                    .hover(MC.border)
                                    .on_press(|s: &mut State, _: &mut Tx| {
                                        s.http.cookie_edit_index = None;
                                        s.http.cookie_error = None;
                                    })
                                    .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                            )
                            .child(
                                row()
                                    .key("http-cookie-save-raw")
                                    .role("button")
                                    .label("Save raw cookie")
                                    .focusable(true)
                                    .h(25.0)
                                    .px(9.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(MC.accent)
                                    .hover(MC.accent)
                                    .on_press(|s: &mut State, _: &mut Tx| s.save_http_cookie_edit())
                                    .child(
                                        text("Save").font(type_::LABEL).color(rgb(255, 255, 255)),
                                    ),
                            ),
                    ),
            );
        } else {
            rows = rows.child(
                row()
                    .key(format!("http-cookie-row-{index}"))
                    .w_full()
                    .h(31.0)
                    .px(8.0)
                    .center_y()
                    .gap(6.0)
                    .fill(if index % 2 == 0 {
                        Color::TRANSPARENT
                    } else {
                        MC.hover.alpha(0.35)
                    })
                    .child(http_cookie_cell(s, index, 0, &name, 108.0, MC.text))
                    .child(http_cookie_cell(s, index, 1, &value, 136.0, MC.muted))
                    .child(http_cookie_cell(s, index, 2, &domain, 126.0, MC.text))
                    .child(http_cookie_cell(s, index, 3, &path, 52.0, MC.muted))
                    .child(http_cookie_cell(s, index, 4, &expires, 122.0, MC.muted))
                    .child(http_cookie_flag_cell(index, true, secure))
                    .child(http_cookie_flag_cell(index, false, http_only))
                    .child(spacer())
                    .child(
                        row()
                            .key(format!("http-cookie-edit-{index}"))
                            .role("button")
                            .label("Edit raw cookie")
                            .focusable(true)
                            .w(27.0)
                            .h(23.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.border)
                            .on_press(move |s: &mut State, _: &mut Tx| s.edit_http_cookie(index))
                            .child(text("</>").font(type_::LABEL).color(MC.text)),
                    )
                    .child(
                        row()
                            .key(format!("http-cookie-delete-{index}"))
                            .role("button")
                            .label("Delete cookie")
                            .focusable(true)
                            .w(27.0)
                            .h(23.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.border)
                            .on_press(move |s: &mut State, _: &mut Tx| s.delete_http_cookie(index))
                            .child(text("×").font(type_::LABEL).color(MC.danger)),
                    ),
            );
        }
    }

    let mut dialog = col()
        .key("http-cookie-dialog")
        .role("dialog")
        .label("Cookies")
        .w(790.0)
        .h(480.0)
        .px(13.0)
        .py(11.0)
        .gap(9.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("http-cookie-dialog-title-row")
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text("Cookies")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("http-cookie-close")
                        .role("button")
                        .label("Close cookies")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.http.cookie_dialog_open = false)
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            text_input(&s.http.cookie_query, type_::BODY)
                .key("http-cookie-search")
                .label("Search cookies")
                .single_line()
                .color(MC.text)
                .w_full()
                .h(29.0)
                .px(8.0)
                .fill(MC.app_bg)
                .radius(4.0)
                .on_edit(|s: &mut State| &mut s.http.cookie_query),
        );

    if let Some(error) = &s.http.cookie_error {
        dialog = dialog.child(
            row()
                .key("http-cookie-error")
                .w_full()
                .px(8.0)
                .py(5.0)
                .radius(4.0)
                .fill(rgb(82, 42, 42))
                .child(
                    text(error.clone())
                        .font(type_::LABEL)
                        .color(rgb(235, 145, 145)),
                ),
        );
    }

    dialog = dialog
        .child(
            col()
                .key("http-cookie-table")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .border(1.0, MC.border)
                .radius(5.0)
                .child(cookie_table_header())
                .child(
                    col()
                        .key("http-cookie-table-scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(rows),
                ),
        )
        .child(
            row()
                .key("http-cookie-dialog-actions")
                .w_full()
                .h(29.0)
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .key("http-cookie-add")
                        .role("button")
                        .label("Add cookie")
                        .focusable(true)
                        .h(27.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.add_http_cookie())
                        .child(text("+ Add cookie").font(type_::LABEL).color(MC.text)),
                )
                .child(spacer())
                .child(
                    row()
                        .key("http-cookie-clear")
                        .role("button")
                        .label("Clear all cookies")
                        .focusable(true)
                        .h(27.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(rgb(82, 42, 42))
                        .hover(rgb(103, 51, 51))
                        .on_press(|s: &mut State, _: &mut Tx| s.clear_http_cookie_dialog())
                        .child(
                            text("Clear all")
                                .font(type_::LABEL)
                                .color(rgb(235, 145, 145)),
                        ),
                ),
        );

    Some(
        row()
            .key("http-cookie-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.http.cookie_dialog_open = false)
            .child(dialog),
    )
}

pub(crate) fn drawing_export_dialog_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.drawing_export_open {
        return None;
    }
    let format_tab = |label: &'static str, png: bool, key: &'static str| {
        let active = s.drawing_export_png == png;
        row()
            .key(key)
            .role("button")
            .label(label)
            .focusable(true)
            .h(26.0)
            .px(12.0)
            .center()
            .radius(4.0)
            .fill(if active { MC.accent } else { MC.hover })
            .hover(if active { MC.accent } else { MC.border })
            .on_press(move |s: &mut State, _: &mut Tx| s.drawing_export_png = png)
            .child(text(label).font(type_::LABEL).color(if active {
                rgb(255, 255, 255)
            } else {
                MC.text
            }))
    };
    let scale_option = |scale: u32| {
        let active = s.drawing_export_scale == scale;
        row()
            .key(format!("drawing-export-scale-{scale}"))
            .role("button")
            .label(&format!("{scale}x"))
            .focusable(true)
            .h(24.0)
            .px(10.0)
            .center()
            .radius(4.0)
            .fill(if active { MC.hover } else { MC.app_bg })
            .hover(MC.border)
            .on_press(move |s: &mut State, _: &mut Tx| s.drawing_export_scale = scale)
            .child(
                text(format!("{scale}x"))
                    .font(type_::LABEL)
                    .color(if active { MC.text_strong } else { MC.muted }),
            )
    };
    let background_active = s.drawing_export_background;
    let dialog = col()
        .key("drawing-export-dialog")
        .role("dialog")
        .label("Export drawing image")
        .w(380.0)
        .px(14.0)
        .py(12.0)
        .gap(12.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("drawing-export-title-row")
                .w_full()
                .h(28.0)
                .center_y()
                .child(
                    text("Export image")
                        .font(type_::TITLE)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(
                    row()
                        .key("drawing-export-close")
                        .role("button")
                        .label("Close export dialog")
                        .focusable(true)
                        .w(26.0)
                        .h(24.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.drawing_export_open = false)
                        .child(text("×").font(type_::BODY).color(MC.text)),
                ),
        )
        .child(
            row()
                .key("drawing-export-format-row")
                .w_full()
                .h(30.0)
                .center_y()
                .gap(8.0)
                .child(text("Format").font(type_::LABEL).color(MC.muted).w(86.0))
                .child(format_tab("PNG", true, "drawing-export-format-png"))
                .child(format_tab("SVG", false, "drawing-export-format-svg")),
        )
        .child(
            row()
                .key("drawing-export-scale-row")
                .w_full()
                .h(28.0)
                .center_y()
                .gap(8.0)
                .child(text("Scale").font(type_::LABEL).color(MC.muted).w(86.0))
                .child(scale_option(1))
                .child(scale_option(2))
                .child(scale_option(3)),
        )
        .child(
            row()
                .key("drawing-export-background")
                .role("button")
                .label("Toggle export background")
                .focusable(true)
                .w_full()
                .h(28.0)
                .center_y()
                .gap(8.0)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.drawing_export_background = !s.drawing_export_background;
                })
                .child(
                    text(if background_active { "◉" } else { "○" })
                        .font(type_::BODY)
                        .color(if background_active {
                            MC.accent
                        } else {
                            MC.muted
                        })
                        .w(20.0),
                )
                .child(text("Background").font(type_::LABEL).color(MC.text)),
        )
        .child(
            row()
                .key("drawing-export-actions")
                .w_full()
                .h(32.0)
                .center_y()
                .gap(8.0)
                .child(
                    row()
                        .key("drawing-export-confirm")
                        .role("button")
                        .label("Export drawing image")
                        .focusable(true)
                        .h(28.0)
                        .px(14.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.accent)
                        .on_press(|s: &mut State, tx: &mut Tx| s.confirm_drawing_export(tx))
                        .child(text("Export").font(type_::LABEL).color(rgb(255, 255, 255))),
                )
                .child(
                    row()
                        .key("drawing-export-cancel")
                        .role("button")
                        .label("Cancel export")
                        .focusable(true)
                        .h(28.0)
                        .px(12.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| s.drawing_export_open = false)
                        .child(text("Cancel").font(type_::LABEL).color(MC.text)),
                ),
        );
    Some(
        row()
            .key("drawing-export-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.drawing_export_open = false)
            .child(dialog),
    )
}

pub(crate) fn icon_picker_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let picker = s.icon_picker.as_ref()?;
    let columns = 8usize;
    let cell = 40.0f32;
    let emoji_mode = picker.tab == IconPickerTab::Emoji;

    // shared match math per tab
    let icon_all = s.icon_picker_matches();
    let icon_total = icon_all.len();
    let icon_matches: Vec<(&'static str, &'static str)> = icon_all.into_iter().take(96).collect();
    let emoji_all_count = if emoji_mode {
        s.emoji_picker_matches().len()
    } else {
        0
    };
    let emoji_matches: Vec<&emoji_catalog::EmojiEntry> = if emoji_mode {
        s.emoji_picker_matches().into_iter().take(96).collect()
    } else {
        Vec::new()
    };
    let match_count = if emoji_mode {
        emoji_matches.len()
    } else {
        icon_matches.len()
    };
    let selected = if match_count == 0 {
        None
    } else {
        Some(picker.index.min(match_count - 1))
    };

    let mut grid = col().key("icon-picker-grid").w_full().gap(2.0);
    if match_count == 0 {
        grid = grid.child(
            row()
                .key("icon-picker-empty")
                .h(54.0)
                .center()
                .child(text("No icons match").font(type_::BODY).color(MC.faint)),
        );
    }

    if emoji_mode {
        // upstream emoji rows: category headers + chunks of 8 per category
        for category in emoji_catalog::EMOJI_CATEGORIES {
            let mut indexed: Vec<(usize, &emoji_catalog::EmojiEntry)> = Vec::new();
            for (index, entry) in emoji_matches.iter().enumerate() {
                if entry.category == *category {
                    indexed.push((index, entry));
                }
            }
            if indexed.is_empty() {
                continue;
            }
            grid = grid.child(
                row()
                    .key(format!("emoji-cat-{category}"))
                    .w_full()
                    .h(20.0)
                    .px(2.0)
                    .center_y()
                    .child(
                        text(category.to_string())
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
            for (row_index, chunk) in indexed.chunks(columns).enumerate() {
                let mut line = row()
                    .key(format!("emoji-row-{category}-{row_index}"))
                    .w_full()
                    .gap(2.0);
                for (index, entry) in chunk {
                    let index = *index;
                    let picked = selected == Some(index);
                    let emoji_char = entry.emoji.clone();
                    line = line.child(
                        el().key(format!("icon-picker-cell-{index}"))
                            .role("button")
                            .label(format!("{} emoji folder icon", entry.keywords))
                            .focusable(true)
                            .size(cell, cell)
                            .center()
                            .radius(6.0)
                            .fill(if picked {
                                MC.selected
                            } else {
                                Color::TRANSPARENT
                            })
                            .hover(MC.hover)
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                s.apply_icon_picker_emoji(&emoji_char);
                            })
                            .child(text(entry.emoji.clone()).font(type_::TITLE)),
                    );
                }
                grid = grid.child(line);
            }
        }
    } else {
        for (row_index, chunk) in icon_matches.chunks(columns).enumerate() {
            let mut line = row()
                .key(format!("icon-picker-row-{row_index}"))
                .w_full()
                .gap(2.0);
            for (column, (source, name)) in chunk.iter().enumerate() {
                let index = row_index * columns + column;
                let picked = selected == Some(index);
                let icon_source = *source;
                let icon_name = *name;
                let cell_el = {
                    let svg = match icon_source {
                        "lucide" => folder_icon_catalog::lucide_icon_svg(icon_name).map(|svg| {
                            String::from_utf8_lossy(svg)
                                .replace("currentColor", &color_hex(MC.text))
                                .into_bytes()
                        }),
                        _ => folder_icon_catalog::material_icon_svg(icon_name)
                            .map(|svg| svg.to_vec()),
                    };
                    let inner: El = if let (Some(cache), Some(svg)) = (s.image_cache.as_ref(), svg)
                    {
                        let image = cache.svg(svg, 44.0, 1.0);
                        if image.error().is_none() && !image.is_not_found() {
                            el().size(22.0, 22.0)
                                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit)
                                .into()
                        } else {
                            icon(&icons::FOLDER, 20.0).color(MC.muted).into()
                        }
                    } else {
                        icon(&icons::FOLDER, 20.0).color(MC.muted).into()
                    };
                    el().key(format!("icon-picker-cell-{index}"))
                        .role("button")
                        .label(format!("{icon_name} folder icon"))
                        .focusable(true)
                        .size(cell, cell)
                        .center()
                        .radius(6.0)
                        .fill(if picked {
                            MC.selected
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.apply_icon_picker_icon(icon_source, icon_name);
                        })
                        .child(inner)
                };
                line = line.child(cell_el);
            }
            grid = grid.child(line);
        }
    }

    let tab_button = |label: &'static str, tab: IconPickerTab, active: bool| {
        el().key(format!("icon-picker-tab-{label}"))
            .role("button")
            .label(format!("{label} tab"))
            .focusable(true)
            .h(24.0)
            .px(10.0)
            .center()
            .radius(5.0)
            .fill(if active {
                MC.selected
            } else {
                Color::TRANSPARENT
            })
            .hover(MC.hover)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                if let Some(picker) = s.icon_picker.as_mut() {
                    picker.tab = tab;
                    picker.index = 0;
                }
                tx.focus("icon-picker-search", true);
            })
            .child(text(label).font(type_::BODY).color(if active {
                MC.text_strong
            } else {
                MC.muted
            }))
    };

    let height = 420.0f32.min(window_height - 80.0);
    let width = (columns as f32 * (cell + 2.0)) + 28.0;
    let dialog = col()
        .key("icon-picker-dialog")
        .role("dialog")
        .label("Choose folder icon")
        .w(width)
        .h(height)
        .radius(8.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("icon-picker-input-row")
                .w_full()
                .h(42.0)
                .px(12.0)
                .center_y()
                .gap(9.0)
                .border(1.0, MC.border)
                .child(text("⌕").font(type_::TITLE).color(MC.muted))
                .child(
                    text_input(&s.icon_picker_query, type_::BODY)
                        .key("icon-picker-search")
                        .label("Search folder icons")
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(26.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| {
                            if let Some(picker) = s.icon_picker.as_mut() {
                                picker.index = 0;
                            }
                            &mut s.icon_picker_query
                        })
                        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                            let emoji_mode = s
                                .icon_picker
                                .as_ref()
                                .map(|picker| picker.tab == IconPickerTab::Emoji)
                                .unwrap_or(false);
                            let len = if emoji_mode {
                                s.emoji_picker_matches().len().min(96)
                            } else {
                                s.icon_picker_matches().len().min(96)
                            };
                            let columns = 8usize;
                            match ev.key {
                                Key::Escape => {
                                    s.close_icon_picker();
                                    true
                                }
                                Key::Down if len > 0 => {
                                    if let Some(picker) = s.icon_picker.as_mut() {
                                        picker.index = (picker.index + columns).min(len - 1);
                                    }
                                    true
                                }
                                Key::Up if len > 0 => {
                                    if let Some(picker) = s.icon_picker.as_mut() {
                                        picker.index = picker.index.saturating_sub(columns);
                                    }
                                    true
                                }
                                Key::Right if len > 0 => {
                                    if let Some(picker) = s.icon_picker.as_mut() {
                                        picker.index = (picker.index + 1).min(len - 1);
                                    }
                                    true
                                }
                                Key::Left if len > 0 => {
                                    if let Some(picker) = s.icon_picker.as_mut() {
                                        picker.index = picker.index.saturating_sub(1);
                                    }
                                    true
                                }
                                Key::Enter if len > 0 => {
                                    let index = s
                                        .icon_picker
                                        .as_ref()
                                        .map(|picker| picker.index.min(len - 1))
                                        .unwrap_or(0);
                                    if emoji_mode {
                                        let matches = s.emoji_picker_matches();
                                        if let Some(entry) = matches.get(index) {
                                            let emoji = entry.emoji.clone();
                                            s.apply_icon_picker_emoji(&emoji);
                                        }
                                    } else {
                                        let matches = s.icon_picker_matches();
                                        if let Some((source, name)) = matches.get(index).copied() {
                                            s.apply_icon_picker_icon(source, name);
                                        }
                                    }
                                    let _ = tx;
                                    true
                                }
                                _ => false,
                            }
                        }),
                ),
        )
        .child(
            row()
                .key("icon-picker-tabs")
                .w_full()
                .h(32.0)
                .px(10.0)
                .center_y()
                .gap(4.0)
                .child(tab_button("Icons", IconPickerTab::Icons, !emoji_mode))
                .child(tab_button("Emoji", IconPickerTab::Emoji, emoji_mode)),
        )
        .child(
            col()
                .key("icon-picker-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(10.0)
                .py(8.0)
                .scroll(ScrollSpec::default())
                .child(grid),
        )
        .child(
            row()
                .key("icon-picker-footer")
                .w_full()
                .h(26.0)
                .px(12.0)
                .center_y()
                .child(
                    text(if emoji_mode {
                        if emoji_all_count > 96 {
                            format!("first 96 of {emoji_all_count} emojis — refine the search")
                        } else {
                            format!("{emoji_all_count} emojis")
                        }
                    } else if icon_total > 96 {
                        format!("first 96 of {icon_total} icons — refine the search")
                    } else {
                        format!("{icon_total} icons")
                    })
                    .font(type_::LABEL)
                    .color(MC.faint),
                ),
        );
    Some(
        row()
            .key("icon-picker-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.5))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.close_icon_picker())
            .child(dialog),
    )
}

pub(crate) fn command_palette_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.command_palette_open {
        return None;
    }
    let results = s.command_palette_results();
    let selected = if results.is_empty() {
        None
    } else {
        Some(s.command_palette_index.min(results.len() - 1))
    };
    let mut rows = col().key("command-palette-rows").w_full().gap(2.0);
    if results.is_empty() {
        rows = rows.child(
            row()
                .key("command-palette-empty")
                .h(54.0)
                .center()
                .child(text("No results").font(type_::BODY).color(MC.faint)),
        );
    }
    for (index, result) in results.iter().enumerate() {
        let glyph = match result.target {
            CommandPaletteTarget::Snippet(_)
            | CommandPaletteTarget::NewSnippet
            | CommandPaletteTarget::NewSnippetWithTitle(_) => "</>",
            CommandPaletteTarget::Note(_)
            | CommandPaletteTarget::NewNote
            | CommandPaletteTarget::NewNoteWithTitle(_) => "≡",
            CommandPaletteTarget::HttpRequest(_)
            | CommandPaletteTarget::NewHttpRequest
            | CommandPaletteTarget::NewHttpRequestWithTitle(_)
            | CommandPaletteTarget::NewHttpRequestWithUrl(_) => "↗",
            CommandPaletteTarget::NewHttpWebSocket => "⌁",
            CommandPaletteTarget::OpenHttpConsole => "≡",
            CommandPaletteTarget::OpenHttpTerminal => ">_",
            CommandPaletteTarget::OpenHttpCookies => "◉",
            CommandPaletteTarget::Drawing(_) | CommandPaletteTarget::NewDrawing => "✎",
            CommandPaletteTarget::Tool(_) => "▦",
            CommandPaletteTarget::Space(_) => "→",
            CommandPaletteTarget::NewHttpCollection | CommandPaletteTarget::NewHttpFolder => "▤",
            CommandPaletteTarget::OpenHttpRunner => "▶",
            CommandPaletteTarget::OpenHttpRequestSettings => "⚙",
            CommandPaletteTarget::ImportPostman
            | CommandPaletteTarget::ImportOpenApi
            | CommandPaletteTarget::ImportBruno
            | CommandPaletteTarget::ImportVSCodeSnippets
            | CommandPaletteTarget::ImportRaycastSnippets
            | CommandPaletteTarget::ImportSnippetsLab
            | CommandPaletteTarget::ImportGitHubGist
            | CommandPaletteTarget::ImportObsidian => "⇪",
            CommandPaletteTarget::NewMathSheet => "∑",
            CommandPaletteTarget::MathSortCreated
            | CommandPaletteTarget::MathSortUpdated
            | CommandPaletteTarget::MathSortName
            | CommandPaletteTarget::MathSortAscending
            | CommandPaletteTarget::MathSortDescending => "⇅",
            CommandPaletteTarget::OpenHttpSettings | CommandPaletteTarget::Preferences => "⚙",
            CommandPaletteTarget::OpenHttpEnvironments => "◎",
            CommandPaletteTarget::LayoutAllPanels
            | CommandPaletteTarget::LayoutListEditor
            | CommandPaletteTarget::LayoutEditorOnly
            | CommandPaletteTarget::ToggleCompactList => "▦",
        };
        let selected_row = selected == Some(index);
        let target = result.target.clone();
        rows = rows.child(
            row()
                .key(format!("command-palette-result-{index}"))
                .role("button")
                .label(format!("Open {}", result.title))
                .focusable(true)
                .w_full()
                .h(50.0)
                .px(10.0)
                .center_y()
                .gap(10.0)
                .radius(5.0)
                .fill(if selected_row {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.execute_command_palette_target(target.clone(), tx)
                })
                .child(
                    text(glyph)
                        .font(type_::BODY)
                        .color(if selected_row {
                            MC.text_strong
                        } else {
                            MC.muted
                        })
                        .w(24.0)
                        .center(),
                )
                .child(
                    col()
                        .key(format!("command-palette-result-copy-{index}"))
                        .grow(1.0)
                        .gap(2.0)
                        .child(
                            text(result.title.clone())
                                .font(type_::BODY)
                                .color(if selected_row {
                                    MC.text_strong
                                } else {
                                    MC.text
                                })
                                .truncate(),
                        )
                        .child(
                            text(result.subtitle.clone())
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                ),
        );
    }

    let result_rows = results.len().max(1) as f32;
    let height = (82.0 + result_rows * 52.0 + 34.0).min(540.0);
    let dialog = col()
        .key("command-palette-dialog")
        .role("dialog")
        .label("Command palette")
        .w(580.0)
        .h(height)
        .radius(8.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(
            row()
                .key("command-palette-input-row")
                .w_full()
                .h(44.0)
                .px(12.0)
                .center_y()
                .gap(9.0)
                .border(1.0, MC.border)
                .child(text("⌕").font(type_::TITLE).color(MC.muted))
                .child(
                    text_input(&s.command_palette_query, type_::BODY)
                        .key("command-palette-search")
                        .label("Search or run command")
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(28.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.command_palette_query)
                        .on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                            let len = s.command_palette_results().len();
                            match ev.key {
                                Key::Escape => {
                                    s.close_command_palette(tx);
                                    true
                                }
                                Key::Down if len > 0 => {
                                    s.move_command_palette_selection(1);
                                    true
                                }
                                Key::Up if len > 0 => {
                                    s.move_command_palette_selection(-1);
                                    true
                                }
                                Key::Enter if len > 0 => {
                                    let index = s.command_palette_index.min(len - 1);
                                    s.execute_command_palette_index(index, tx);
                                    true
                                }
                                _ => false,
                            }
                        }),
                ),
        )
        .child(
            col()
                .key("command-palette-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(5.0)
                .py(5.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .child(
            row()
                .key("command-palette-footer")
                .w_full()
                .h(30.0)
                .px(12.0)
                .center_y()
                .border(1.0, MC.border)
                .child(spacer())
                .child(text("Jump").font(type_::LABEL).color(MC.faint))
                .child(
                    text("↵")
                        .font(type_::LABEL)
                        .color(MC.muted)
                        .w(22.0)
                        .center(),
                ),
        );

    Some(
        row()
            .key("command-palette-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.5))
            .center()
            .on_press(|s: &mut State, tx: &mut Tx| s.close_command_palette(tx))
            .child(dialog),
    )
}

pub(crate) fn confirmation_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    let action = s.confirm_action.as_ref()?;
    let (title, body) = s.confirm_copy(action);
    let cancel = row()
        .key("confirm-cancel")
        .role("button")
        .label("Cancel")
        .focusable(true)
        .h(30.0)
        .px(12.0)
        .center()
        .radius(4.0)
        .fill(MC.hover)
        .hover(MC.border)
        .on_press(|s: &mut State, _: &mut Tx| s.confirm_action = None)
        .child(text("Cancel").font(type_::BODY).color(MC.text));
    let delete = row()
        .key("confirm-delete")
        .role("button")
        .label(title.clone())
        .focusable(true)
        .h(30.0)
        .px(12.0)
        .center()
        .radius(4.0)
        .fill(rgb(141, 48, 48))
        .hover(rgb(170, 58, 58))
        .on_press(|s: &mut State, _: &mut Tx| s.run_confirmed_action())
        .child(text("Confirm").font(type_::BODY).color(MC.text_strong));
    let dialog = col()
        .key("confirm-dialog")
        .role("dialog")
        .label(title.clone())
        .w(360.0)
        .px(16.0)
        .py(14.0)
        .gap(12.0)
        .radius(7.0)
        .fill(MC.list)
        .border(1.0, MC.border)
        .on_press(|_: &mut State, _: &mut Tx| {})
        .child(text(title).font(type_::TITLE).color(MC.text_strong))
        .child(text(body).font(type_::BODY).color(MC.muted))
        .child(
            row()
                .key("confirm-actions")
                .w_full()
                .gap(8.0)
                .child(spacer())
                .child(cancel)
                .child(delete),
        );
    Some(
        row()
            .key("confirm-backdrop")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .fill(rgb(0, 0, 0).alpha(0.45))
            .center()
            .on_press(|s: &mut State, _: &mut Tx| s.confirm_action = None)
            .child(dialog),
    )
}
