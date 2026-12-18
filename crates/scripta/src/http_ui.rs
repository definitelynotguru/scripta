//! HTTP space UI: method labels/colors, editor/response tabs, response views, sidebar/tree, detail view, collection panel, devtools panel, inspector, the HTTP space layout. Extracted from main.rs.

use crate::drawings_ui::sort_pair_cmp;
use crate::poll_loop::terminal_key_bytes;
use std::sync::atomic::Ordering;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::http_execution::*;

fn http_method_label(request: &HttpRequest) -> String {
    if request.protocol.as_deref() == Some("websocket") {
        "WS".into()
    } else {
        request.method.clone()
    }
}

fn http_method_color(method: &str) -> Color {
    match method {
        "GET" => rgb(78, 178, 112),
        "POST" => rgb(225, 164, 54),
        "PUT" => rgb(79, 140, 201),
        "PATCH" => rgb(172, 116, 216),
        "DELETE" => rgb(215, 91, 91),
        "WS" => rgb(91, 171, 215),
        _ => rgb(130, 130, 130),
    }
}

fn http_editor_tab_button(
    key: &'static str,
    label: &'static str,
    tab: HttpEditorTab,
    active: bool,
    count: usize,
) -> El {
    let mut button = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .px(9.0)
        .center()
        .gap(4.0)
        .fill(if active {
            MC.editor
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.http.editor_tab = tab)
        .child(text(label).font(type_::LABEL).color(if active {
            MC.text_strong
        } else {
            MC.muted
        }));
    if count > 0 {
        button = button.child(text(count.to_string()).font(type_::LABEL).color(MC.accent));
    }
    button.into()
}

fn format_http_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f32 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f32 / (1024.0 * 1024.0))
    }
}

fn http_response_tab_button(
    key: &'static str,
    label: &str,
    tab: HttpResponseTab,
    active: bool,
    count: usize,
) -> El {
    let label_string = label.to_string();
    let mut button = row()
        .key(key)
        .role("button")
        .label(label_string.clone())
        .focusable(true)
        .h(28.0)
        .px(9.0)
        .center()
        .gap(4.0)
        .fill(if active {
            MC.editor
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.http.response_tab = tab)
        .child(text(label_string).font(type_::LABEL).color(if active {
            MC.text_strong
        } else {
            MC.muted
        }));
    if count > 0 {
        button = button.child(text(count.to_string()).font(type_::LABEL).color(MC.accent));
    }
    button.into()
}

fn response_meta_text(content: String, color: Color) -> El {
    row()
        .pl(12.0)
        .center_y()
        .child(text(content).font(type_::LABEL.mono()).color(color))
        .into()
}

fn http_response_section_button(
    key: String,
    label: String,
    section: HttpResponseSection,
    active: bool,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .h(26.0)
        .px(8.0)
        .center()
        .fill(if active {
            MC.editor
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.http.response_section = section)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if active { MC.text_strong } else { MC.muted }),
        )
}

fn http_response_result_counts(s: &State) -> (usize, usize, usize, usize) {
    let script_results = s
        .http.script_results
        .iter()
        .map(|(_, execution)| {
            usize::from(execution.error.is_none() && execution.tests.iter().all(|test| test.ok))
        })
        .sum::<usize>();
    let runtime_total = s.http.script_results.len()
        + s.http.runtime_evaluation
            .as_ref()
            .map(|evaluation| evaluation.extractions.len() + evaluation.assertions.len())
            .unwrap_or_default();
    let runtime_passed = script_results
        + s.http.runtime_evaluation
            .as_ref()
            .map(|evaluation| {
                evaluation
                    .extractions
                    .iter()
                    .chain(evaluation.assertions.iter())
                    .filter(|result| result.ok)
                    .count()
            })
            .unwrap_or_default();
    let assertion_total = s
        .http.script_results
        .iter()
        .map(|(_, execution)| {
            if execution.error.is_some() {
                1
            } else {
                execution.tests.len()
            }
        })
        .sum::<usize>()
        + s.http.runtime_evaluation
            .as_ref()
            .map(|evaluation| evaluation.assertions.len())
            .unwrap_or_default();
    let assertion_passed = s
        .http.script_results
        .iter()
        .flat_map(|(_, execution)| execution.tests.iter())
        .filter(|test| test.ok)
        .count()
        + s.http.runtime_evaluation
            .as_ref()
            .map(|evaluation| {
                evaluation
                    .assertions
                    .iter()
                    .filter(|result| result.ok)
                    .count()
            })
            .unwrap_or_default();
    (
        runtime_total,
        runtime_passed,
        assertion_total,
        assertion_passed,
    )
}

fn http_response_tests_view(s: &State) -> El {
    // upstream ResponseTests.vue: a pass/fail summary card counting assertions
    // plus script tests (errored phases counting as one failure), then script
    // phase results, then grouped Assertions / Variable extraction sections.
    let mut script_passed = 0usize;
    let mut script_total = 0usize;
    for (_, execution) in &s.http.script_results {
        if execution.error.is_some() {
            script_total += 1;
        } else {
            for test in &execution.tests {
                script_total += 1;
                if test.ok {
                    script_passed += 1;
                }
            }
        }
    }
    let evaluation = s.http.runtime_evaluation.as_ref();
    let assertions: &[scripta_core::HttpRuntimeResult] = evaluation
        .map(|evaluation| evaluation.assertions.as_slice())
        .unwrap_or(&[]);
    let extractions: &[scripta_core::HttpRuntimeResult] = evaluation
        .map(|evaluation| evaluation.extractions.as_slice())
        .unwrap_or(&[]);
    let assertion_passed = assertions.iter().filter(|result| result.ok).count();
    let passed = script_passed + assertion_passed;
    let total = script_total + assertions.len();
    let failed = total - passed;

    let mut rows = col()
        .key("http-response-test-rows")
        .w_full()
        .gap(16.0)
        .px(12.0)
        .py(12.0);
    if total > 0 {
        rows =
            rows.child(
                row()
                    .key("http-response-test-summary")
                    .w_full()
                    .h(44.0)
                    .px(12.0)
                    .center_y()
                    .gap(8.0)
                    .fill(MC.list)
                    .border(1.0, MC.border)
                    .radius(6.0)
                    .child(
                        text(if failed > 0 { "\u{2715}" } else { "\u{2713}" })
                            .font(type_::BODY)
                            .color(if failed > 0 {
                                rgb(215, 91, 91)
                            } else {
                                rgb(78, 178, 112)
                            }),
                    )
                    .child(text("Test Results").font(type_::BODY).color(MC.text_strong))
                    .child(
                        text(format!("{passed}/{total}"))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    )
                    .child(text("").grow(1.0))
                    .child(
                        text(format!("{passed} Passed"))
                            .font(type_::LABEL)
                            .color(rgb(78, 178, 112)),
                    )
                    .child(text(format!("{failed} Failed")).font(type_::LABEL).color(
                        if failed > 0 {
                            rgb(215, 91, 91)
                        } else {
                            MC.faint
                        },
                    )),
            );
    }
    for (phase_index, (phase, execution)) in s.http.script_results.iter().enumerate() {
        let mut card = col()
            .key(format!("http-response-script-{phase_index}"))
            .w_full()
            .px(10.0)
            .py(5.0)
            .gap(3.0)
            .fill(
                if execution.error.is_some() || execution.tests.iter().any(|test| !test.ok) {
                    rgb(82, 42, 42)
                } else {
                    MC.list
                },
            )
            .child(
                row()
                    .h(20.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        text(if execution.error.is_some() {
                            "\u{2715}"
                        } else {
                            "\u{2713}"
                        })
                        .font(type_::LABEL)
                        .color(if execution.error.is_some() {
                            rgb(215, 91, 91)
                        } else {
                            rgb(78, 178, 112)
                        }),
                    )
                    .child(text(phase.clone()).font(type_::LABEL).color(MC.text)),
            );
        if let Some(error) = &execution.error {
            card = card.child(
                text(error.clone())
                    .font(type_::LABEL.mono())
                    .color(rgb(215, 91, 91))
                    .wrap(),
            );
        }
        for test in &execution.tests {
            card = card.child(
                row()
                    .h(19.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        text(if test.ok { "\u{2713}" } else { "\u{2715}" })
                            .font(type_::LABEL)
                            .color(if test.ok {
                                rgb(78, 178, 112)
                            } else {
                                rgb(215, 91, 91)
                            }),
                    )
                    .child(text(test.name.clone()).font(type_::LABEL).color(MC.text)),
            );
        }
        for log in execution.logs.iter().take(20) {
            card = card.child(
                text(log.clone())
                    .font(type_::LABEL.mono())
                    .color(MC.faint)
                    .wrap(),
            );
        }
        rows = rows.child(card);
    }
    // upstream RuntimeResultGroup: labeled section header with count, then a
    // bordered row list tinting failed rows
    for (kind, label, results) in [
        ("assertion", "Assertions", assertions),
        ("extraction", "Variable extraction", extractions),
    ] {
        if results.is_empty() {
            continue;
        }
        let mut group = col()
            .key(format!("http-response-runtime-group-{kind}"))
            .w_full()
            .gap(8.0)
            .child(
                row()
                    .h(18.0)
                    .center_y()
                    .gap(8.0)
                    .px(4.0)
                    .child(text(label).font(type_::LABEL).color(MC.muted))
                    .child(
                        text(format!("{}", results.len()))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        for (index, result) in results.iter().enumerate() {
            group = group.child(
                row()
                    .key(format!("http-response-runtime-{kind}-{index}"))
                    .w_full()
                    .min_h(28.0)
                    .px(10.0)
                    .center_y()
                    .gap(8.0)
                    .fill(if result.ok { MC.list } else { rgb(82, 42, 42) })
                    .border(1.0, MC.border)
                    .radius(6.0)
                    .child(
                        text(if result.ok { "\u{2713}" } else { "\u{2715}" })
                            .font(type_::LABEL)
                            .color(if result.ok {
                                rgb(78, 178, 112)
                            } else {
                                rgb(215, 91, 91)
                            }),
                    )
                    .child(
                        text(result.name.clone())
                            .font(type_::BODY)
                            .color(MC.text)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(result.error_code.clone().unwrap_or_else(|| kind.into()))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            );
        }
        rows = rows.child(group);
    }
    col()
        .key("http-response-tests-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(rows)
        .into()
}

pub(crate) fn formatted_http_response_body(response: &HttpResponseSnapshot) -> String {
    if response.body_kind == "json" {
        serde_json::from_str::<serde_json::Value>(&response.body)
            .ok()
            .and_then(|value| serde_json::to_string_pretty(&value).ok())
            .unwrap_or_else(|| response.body.clone())
    } else {
        response.body.clone()
    }
}

fn http_response_body_view(s: &State, response: &HttpResponseSnapshot) -> El {
    if response.body_kind == "binary" {
        return col()
            .key("http-response-binary")
            .w_full()
            .grow(1.0)
            .center()
            .child(
                text("Binary response body is not displayed")
                    .font(type_::BODY)
                    .color(MC.muted),
            )
            .into();
    }
    let language = if response.body_kind == "json" {
        "json"
    } else {
        "text"
    };
    let spans = syntax_spans(&s.http.response_body_edit.text, language);
    let input = text_input(&s.http.response_body_edit, type_::BODY.mono().lh(20.0))
        .key("http-response-body-viewer")
        .label("HTTP response body")
        .placeholder("", MC.faint)
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(8.0)
        .py(6.0)
        .fill(MC.editor)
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
        .on_edit(|s: &mut State| &mut s.http.response_body_edit);
    http_wrapped_editor(input, s.preferences.preferences().http_wrap_lines).into()
}

fn http_response_headers_view(response: &HttpResponseSnapshot) -> El {
    let mut rows = col().key("http-response-header-rows").w_full().gap(1.0);
    for (index, header) in response.headers.iter().enumerate() {
        rows = rows.child(
            row()
                .key(format!("response-header-{index}"))
                .min_h(26.0)
                .px(10.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(header.key.clone())
                        .font(type_::BODY.mono())
                        .color(MC.faint)
                        .w(190.0)
                        .truncate(),
                )
                .child(
                    text(header.value.clone())
                        .font(type_::BODY.mono())
                        .color(MC.text)
                        .grow(1.0)
                        .wrap(),
                ),
        );
    }
    col()
        .key("http-response-headers-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(rows)
        .into()
}

fn http_rename_input(s: &State) -> El {
    text_input(&s.http.rename_edit, type_::BODY)
        .key("http-rename-input")
        .label("Rename")
        .single_line()
        .color(MC.text)
        .grow(1.0)
        .h(22.0)
        .px(4.0)
        .fill(MC.list)
        .radius(3.0)
        .on_edit(|s: &mut State| &mut s.http.rename_edit)
        .on_submit(|s: &mut State, _: &mut Tx| s.submit_http_rename())
        .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            if ev.key == Key::Escape {
                s.http.rename_target = None;
                true
            } else {
                false
            }
        })
        .into()
}

/// upstream http tree paints the active row in --primary oklch(0.5 0.19 260),
/// unlike the neutral selection grays of the code/notes spaces
fn http_tree_active() -> Color {
    rgb(17, 91, 205)
}

fn http_request_sidebar_row(s: &State, request: &HttpRequest, depth: f32) -> El {
    let id = request.id;
    let selected = s.http.selected == Some(id);
    let in_trash = request.is_deleted == 1;
    let is_favorite = request.is_favorites == 1;
    let editing = s.http.rename_target == Some((false, id));
    let row_el: El = row()
        .key(format!("http-request-{id}"))
        .role("listitem")
        .label(format!("HTTP request {}", request.name))
        .focusable(true)
        .w_full()
        .h(30.0)
        .pl(8.0 + depth * 14.0)
        .pr(5.0)
        .center_y()
        .gap(5.0)
        .fill(if selected {
            http_tree_active()
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { http_tree_active() } else { MC.hover })
        .on_drag_payload(move |_: &State| {
            Some(DragPayload::tagged(
                "masscode/http-requests",
                HttpRequestDrag(id),
            ))
        })
        .drag_preview_label(request.name.clone())
        .on_press(move |s: &mut State, tx: &mut Tx| s.press_http_row(false, id, tx))
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_http_request(id);
            let mut menu = PopupMenu::new()
                .item(PopupItem::new(
                    "favorite",
                    if is_favorite {
                        "Remove from Favorites"
                    } else {
                        "Add to Favorites"
                    },
                ))
                .item(PopupItem::new("reveal", "Reveal in File Manager"))
                .item(PopupItem::new("copy-request", "Copy as cURL"))
                .item(PopupItem::new("copy-link", "Copy Request Link"))
                .item(PopupItem::new("duplicate", "Duplicate"));
            menu = if in_trash {
                menu.item(PopupItem::new("restore", "Restore"))
                    .item(PopupItem::new("delete", "Delete Permanently"))
            } else {
                menu.item(PopupItem::new("rename", "Rename"))
                    .item(PopupItem::new("trash", "Move to Trash"))
            };
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked.as_deref() {
                    Some("favorite") => s.toggle_http_favorite(id),
                    Some("reveal") => s.reveal_http_request_in_file_manager(id),
                    Some("copy-request") => {
                        if let Some(request) = s.http.snap.request(id) {
                            let variables = s.active_http_preview_variables();
                            let url =
                                scripta_core::interpolate_http_variables(&request.url, &variables);
                            let scope = s.root.to_string_lossy().into_owned();
                            let automatic = scripta_core::http_cookie_header_for_url(&scope, &url);
                            let automatic = if automatic.is_empty() {
                                None
                            } else {
                                Some(automatic.as_str())
                            };
                            match scripta_core::build_http_curl_preview(
                                request, &variables, automatic,
                            ) {
                                Ok(command) => {
                                    s.toast(ToastKind::Success, "Copied to clipboard");
                                    tx.copy(command);
                                    s.status = "cURL command copied".into();
                                }
                                Err(error) => s.status = format!("cURL preview failed: {error}"),
                            }
                        }
                    }
                    Some("copy-link") => {
                        let link = format!("masscode://goto?httpRequestId={id}");
                        s.toast(ToastKind::Success, "Copied to clipboard");
                        tx.copy(link);
                        s.status = "Request link copied".into();
                    }
                    Some("rename") => s.start_http_rename(false, id, tx),
                    Some("duplicate") => s.duplicate_http_request(id),
                    Some("restore") => s.trash_or_restore_http_request(id, false),
                    Some("delete") => {
                        if let Err(error) = s.svc_http(|v| v.delete_request_permanently(id)) {
                            s.status = format!("Delete failed: {error}");
                            let toast_message = s.status.clone();
                            s.toast(ToastKind::Error, toast_message);
                        } else {
                            s.ensure_http_selection();
                        }
                    }
                    Some("trash") => s.trash_or_restore_http_request(id, true),
                    _ => {}
                },
            );
        })
        .child(
            text(http_method_label(request))
                .font(type_::LABEL)
                .color(http_method_color(&http_method_label(request)))
                .w(48.0),
        )
        .child(if editing {
            http_rename_input(s).into()
        } else {
            text(request.name.clone())
                .font(type_::BODY)
                .color(if selected {
                    rgb(255, 255, 255)
                } else if in_trash {
                    MC.muted
                } else {
                    MC.text
                })
                .grow(1.0)
                .truncate()
                .into()
        })
        .child(if request.is_favorites == 1 {
            icon(&icons::STAR, 11.0).color(rgb(225, 164, 54)).into()
        } else {
            text("").font(type_::LABEL).into()
        });
    if editing {
        if let Some(message) = s.http_rename_validation() {
            return col()
                .key(format!("http-request-{id}-rename-wrap"))
                .w_full()
                .child(row_el)
                .child(
                    row()
                        .key(format!("http-request-{id}-rename-error"))
                        .w_full()
                        .pl(30.0 + depth * 14.0)
                        .pr(6.0)
                        .child(
                            text(message)
                                .font(type_::LABEL)
                                .color(rgb(214, 81, 81))
                                .truncate(),
                        ),
                )
                .into();
        }
    }
    row_el
}

fn http_folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .http.snap
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .cloned()
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        let selected = s.http.selected_folder == Some(id);
        let folder_icon_value = folder.icon.clone();
        rows.push(
            row()
                .key(format!("http-folder-{id}"))
                .role("treeitem")
                .label(format!("HTTP collection {}", folder.name))
                .focusable(true)
                .w_full()
                .h(30.0)
                .pl(8.0 + depth * 14.0)
                .pr(6.0)
                .center_y()
                .gap(6.0)
                .fill(if selected {
                    http_tree_active()
                } else {
                    Color::TRANSPARENT
                })
                .hover(if selected { http_tree_active() } else { MC.hover })
                .accepts_payload(|_: &State, payload: &DragPayload| payload.is::<HttpRequestDrag>())
                .on_payload_drop_as(
                    move |s: &mut State, drag: &HttpRequestDrag, _, _: &mut Tx| {
                        s.move_http_request_to_folder(drag.0, Some(id));
                    },
                )
                .on_press(move |s: &mut State, tx: &mut Tx| s.press_http_row(true, id, tx))
                .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
                    s.select_http_folder(Some(id));
                    let emojis = ["📁", "📂", "📝", "📌", "⭐", "🧠", "💡", "🚀", "🔥", "✅"];
                    let icon_picker = PopupMenu::picker(
                        emojis.iter().map(|emoji| (format!("icon-{emoji}"), *emoji)),
                        "",
                    );
                    let has_custom_icon = folder.icon.is_some();
                    let menu = PopupMenu::new()
                        .item(PopupItem::new(
                            "toggle",
                            if folder.is_open == 1 {
                                "Collapse"
                            } else {
                                "Expand"
                            },
                        ))
                        .item(PopupItem::new("new-request", "New Request"))
                        .item(PopupItem::new("rename", "Rename"))
                        .item(PopupItem::new("delete", "Delete Collection"))
                        .separator()
                        .item(PopupItem::new("browse-icon-catalog", "Set Custom Icon…"))
                        .item(PopupItem::new("choose-icon-image", "Set Image Icon…"))
                        .submenu("Quick Emoji Icon", icon_picker)
                        .item(
                            PopupItem::new("remove-custom-icon", "Remove Custom Icon")
                                .enabled(has_custom_icon),
                        );
                    tx.popup_menu(menu, press, move |s: &mut State, picked, tx: &mut Tx| {
                        match picked.as_deref() {
                            Some("toggle") => s.toggle_http_folder_open(id),
                            Some("new-request") => s.new_http_request(),
                            Some("rename") => s.start_http_rename(true, id, tx),
                            Some("delete") => s.delete_http_folder(id),
                            Some("remove-custom-icon") => s.set_http_folder_icon(id, None),
                            Some("choose-icon-image") => s.choose_http_folder_icon_image(id, tx),
                            Some("browse-icon-catalog") => {
                                s.open_icon_picker(IconPickerSpace::Http, id, tx)
                            }
                            Some(value) if value.starts_with("icon-") => {
                                let emoji = value.trim_start_matches("icon-");
                                s.set_http_folder_icon(id, Some(format!("emoji:{emoji}")));
                            }
                            _ => {}
                        }
                    });
                })
                .child(
                    row()
                        .key(format!("http-folder-disclosure-{id}"))
                        .role("button")
                        .label(if folder.is_open == 1 {
                            "Collapse collection"
                        } else {
                            "Expand collection"
                        })
                        .focusable(true)
                        .w(16.0)
                        .h(18.0)
                        .center()
                        .on_press(move |s: &mut State, _: &mut Tx| s.toggle_http_folder_open(id))
                        .child(
                            icon(
                                if folder.is_open == 1 {
                                    &icons::CHEVRON_DOWN
                                } else {
                                    &icons::CHEVRON_UP
                                },
                                10.0,
                            )
                            .color(MC.faint),
                        ),
                )
                .child(folder_icon_el(
                    s.image_cache.as_ref(),
                    &s.service().with_http(|v| Ok(v.folder_dir(id))).unwrap_or_default(),
                    folder_icon_value.as_deref(),
                    13.0,
                    MC.faint,
                ))
                .child(if s.http.rename_target == Some((true, id)) {
                    http_rename_input(s).into()
                } else {
                    text(folder.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate()
                        .into()
                }),
        );
        if s.http.rename_target == Some((true, id)) {
            if let Some(message) = s.http_rename_validation() {
                rows.push(
                    row()
                        .key(format!("http-folder-{id}-rename-error"))
                        .w_full()
                        .pl(30.0 + depth * 14.0)
                        .pr(6.0)
                        .child(
                            text(message)
                                .font(type_::LABEL)
                                .color(rgb(214, 81, 81))
                                .truncate(),
                        )
                        .into(),
                );
            }
        }
        if folder.is_open == 1 {
            let mut requests = s
                .http.snap
                .requests()
                .iter()
                .filter(|request| {
                    request.folder_id == Some(id) && s.http_request_tree_matches(request)
                })
                .cloned()
                .collect::<Vec<_>>();
            requests.sort_by(|left, right| {
                sort_pair_cmp(
                    s.http.sort,
                    s.http.order,
                    left,
                    right,
                    |request| request.name.as_str(),
                    |request| request.created_at,
                    |request| request.updated_at,
                )
            });
            for request in requests {
                rows.push(http_request_sidebar_row(s, &request, depth + 1.0));
            }
            rows.extend(http_folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

fn http_sidebar(s: &State) -> El {
    let mut collection_rows = col().key("http-collection-rows").w_full().gap(1.0);
    for row_el in http_folder_rows(s, None, 0.0) {
        collection_rows = collection_rows.child(row_el);
    }
    let mut unfiled = s
        .http.snap
        .requests()
        .iter()
        .filter(|request| {
            request.folder_id.is_none()
                && s.http.selected_folder.is_none()
                && s.http_request_matches(request)
        })
        .cloned()
        .collect::<Vec<_>>();
    unfiled.sort_by(|left, right| {
        sort_pair_cmp(
            s.http.sort,
            s.http.order,
            left,
            right,
            |request| request.name.as_str(),
            |request| request.created_at,
            |request| request.updated_at,
        )
    });
    for request in unfiled {
        collection_rows = collection_rows.child(http_request_sidebar_row(s, &request, 0.0));
    }

    let mut environment_rows = col().key("http-environment-rows").w_full().gap(1.0);
    {
        // upstream always lists a "No environment" row above the environments
        let active = s.http.snap.active_environment_id().is_none();
        environment_rows = environment_rows.child(
            row()
                .key("http-environment-none")
                .role("button")
                .label("Use no HTTP environment")
                .focusable(true)
                .w_full()
                .h(26.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| {
                    if let Err(error) = s.svc_http(|v| v.select_environment(None)) {
                        s.status = format!("Environment failed: {error}");
                    } else {
                        s.load_http_environment_editor();
                    }
                })
                .child(
                    text("No environment")
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }
    if s.http.snap.environments().is_empty() {
        environment_rows = environment_rows.child(
            text("No environments yet")
                .font(type_::LABEL)
                .color(MC.faint)
                .px(8.0)
                .h(20.0),
        );
    }
    for environment in s.http.snap.environments() {
        let id = environment.id;
        let active = s.http.snap.active_environment_id() == Some(id);
        environment_rows = environment_rows.child(
            row()
                .key(format!("http-environment-{id}"))
                .role("button")
                .label(format!("Use HTTP environment {}", environment.name))
                .focusable(true)
                .w_full()
                .h(26.0)
                .px(8.0)
                .center_y()
                .gap(6.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    if let Err(error) = s.svc_http(|v| v.select_environment(Some(id))) {
                        s.status = format!("Environment failed: {error}");
                        let toast_message = s.status.clone();
                        s.toast(ToastKind::Error, toast_message);
                    } else {
                        s.load_http_environment_editor();
                    }
                })
                .child(text("●").font(type_::LABEL).color(if active {
                    rgb(78, 178, 112)
                } else {
                    MC.faint
                }))
                .child(
                    text(environment.name.clone())
                        .font(type_::BODY)
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                ),
        );
    }

    col()
        .key("http-sidebar")
        .w(if s.sidebar_hidden {
            0.0
        } else {
            s.sidebar_width
        })
        .h_full()
        .fill(MC.sidebar)
        .px(5.0)
        .py(8.0)
        .gap(2.0)
        .child(
            row()
                .key("http-search-row")
                .h(36.0)
                .px(7.0)
                .center_y()
                .gap(5.0)
                .child(icon(&icons::SEARCH, 13.0).color(MC.faint))
                .child(
                    text_input(&s.http.query, type_::BODY)
                        .key("http-search")
                        .label("Search HTTP requests")
                        .placeholder("Search", MC.faint)
                        .single_line()
                        .color(MC.text_strong)
                        .grow(1.0)
                        .h(27.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(|s: &mut State| &mut s.http.query)
                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                            let deadline = tx.clock() + 0.2;
                            s.http.search_deadline = Some(deadline);
                            tx.wake_at(deadline);
                        }),
                )
                .child({
                    // upstream: the star in the search header toggles the
                    // favorites-only filter; it is a filter, not a library row
                    let favorites_on = s.http.library_mode == LibraryMode::Favorites;
                    row()
                        .key("http-favorites-toggle")
                        .role("button")
                        .label("Filter favorite requests")
                        .focusable(true)
                        .w(22.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .fill(if favorites_on {
                            MC.selected
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.select_http_library(
                                if s.http.library_mode == LibraryMode::Favorites {
                                    LibraryMode::All
                                } else {
                                    LibraryMode::Favorites
                                },
                            );
                        })
                        .child(icon(&icons::STAR, 13.0).color(if favorites_on {
                            MC.text_strong
                        } else {
                            MC.muted
                        }))
                })
                .child(
                    row()
                        .key("http-create-menu")
                        .role("button")
                        .label("Create request or collection")
                        .focusable(true)
                        .w(22.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            // upstream's plus opens a menu: new collection,
                            // new request, import
                            let menu = PopupMenu::new()
                                .item(PopupItem::new("new-collection", "New collection"))
                                .item(PopupItem::new("new-request", "New request"))
                                .item(PopupItem::new("import", "Import"));
                            let x = s.sidebar_width - 24.0;
                            tx.popup_menu(menu, rune::PointerPress { x, y: 30.0 }, |s: &mut State, picked, _: &mut Tx| {
                                match picked.as_deref() {
                                    Some("new-collection") => {
                                        let parent = s.http.selected_folder;
                                        match s.svc_http(|v| v.create_folder(
                                            "New collection",
                                            parent,
                                        )) {
                                            Ok(id) => s.select_http_folder(Some(id)),
                                            Err(error) => {
                                                s.status =
                                                    format!("Create collection failed: {error}")
                                            }
                                        }
                                    }
                                    Some("new-request") => s.new_http_request(),
                                    Some("import") => s.open_http_import_dialog(),
                                    _ => {}
                                }
                            });
                        })
                        .child(icon(&icons::PLUS, 13.0).color(MC.muted)),
                ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .gap(8.0)
                .scroll(ScrollSpec::default())
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            row()
                                .key("http-collections-heading")
                                .h(22.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text("COLLECTIONS")
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .grow(1.0),
                                )
                        )
                        .child(collection_rows),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(
                            row()
                                .key("http-environments-heading")
                                .h(22.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text("ENVIRONMENTS")
                                        .font(type_::SECTION)
                                        .color(MC.faint)
                                        .grow(1.0),
                                )
                                .child(
                                    row()
                                        .key("http-environment-add")
                                        .role("button")
                                        .label("Create HTTP environment")
                                        .focusable(true)
                                        .w(20.0)
                                        .h(20.0)
                                        .center()
                                        .radius(4.0)
                                        .hover(MC.hover)
                                        .on_press(|s: &mut State, _: &mut Tx| {
                                            s.create_http_environment()
                                        })
                                        .child(text("+").font(type_::LABEL).color(MC.muted)),
                                ),
                        )
                        .child(environment_rows),
                ),
        )
        .child({
            // upstream: trash is a collapsible section pinned to the sidebar bottom
            let mut trash_rows = col().key("http-trash-rows").w_full().gap(1.0);
            if s.http.trash_open {
                let mut deleted = s
                    .http.snap
                    .requests()
                    .iter()
                    .filter(|request| request.is_deleted == 1)
                    .cloned()
                    .collect::<Vec<_>>();
                deleted.sort_by_key(|request| request.updated_at);
                deleted.reverse();
                for request in deleted {
                    trash_rows = trash_rows.child(http_request_sidebar_row(s, &request, 0.0));
                }
            }
            col()
                .key("http-trash-section")
                .w_full()
                .gap(1.0)
                .child(
                    row()
                        .key("http-trash-heading")
                        .role("button")
                        .label("Toggle HTTP trash")
                        .focusable(true)
                        .h(22.0)
                        .px(8.0)
                        .center_y()
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.http.trash_open = !s.http.trash_open;
                        })
                        .child(
                            text(if s.http.trash_open { "\u{25be}" } else { "\u{25b8}" })
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .w(12.0),
                        )
                        .child(
                            text("TRASH")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .grow(1.0),
                        ),
                )
                .child(trash_rows)
        })
        .child(
            row()
                .key("http-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}

fn http_auth_editor_panel(s: &State) -> El {
    let mut panel = col()
        .key("http-auth-panel")
        .w_full()
        .h(176.0)
        .px(10.0)
        .py(8.0)
        .gap(6.0)
        // oauth2 has ten fields — far past the fixed height; the panel must
        // scroll rather than bleed into the response section
        .scroll(ScrollSpec::default())
        .child(
            row()
                .key("http-auth-kind-row")
                .h(26.0)
                .center_y()
                .gap(7.0)
                .child(
                    row()
                        .key("http-auth-kind")
                        .role("button")
                        .label("Change auth type")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| s.cycle_http_auth_kind(tx))
                        .child(
                            text(s.http.auth_kind.clone())
                                .font(type_::LABEL)
                                .color(MC.text),
                        ),
                )
                .child(
                    text("Click to cycle inherit, none, bearer, basic, apikey, awssigv4, oauth2")
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );
    match s.http.auth_kind.as_str() {
        "bearer" => {
            panel = panel.child(
                row()
                    .key("http-auth-token-row")
                    .h(32.0)
                    .center_y()
                    .gap(7.0)
                    .child(text("Token").font(type_::LABEL).color(MC.faint).w(70.0))
                    .child(
                        text_input(&s.http.auth_token_edit, type_::BODY.mono())
                            .key("http-auth-token")
                            .label("Bearer token")
                            .placeholder("token", MC.faint)
                            .single_line()
                            .color(MC.text)
                            .grow(1.0)
                            .h(28.0)
                            .px(5.0)
                            .fill(MC.hover.alpha(0.35))
                            .on_edit(|s: &mut State| &mut s.http.auth_token_edit)
                            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                    ),
            );
        }
        "basic" => {
            panel = panel
                .child(
                    row()
                        .key("http-auth-username-row")
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text("Username").font(type_::LABEL).color(MC.faint).w(70.0))
                        .child(
                            text_input(&s.http.auth_username_edit, type_::BODY.mono())
                                .key("http-auth-username")
                                .label("Basic auth username")
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(28.0)
                                .px(5.0)
                                .fill(MC.hover.alpha(0.35))
                                .on_edit(|s: &mut State| &mut s.http.auth_username_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                        ),
                )
                .child(
                    row()
                        .key("http-auth-password-row")
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text("Password").font(type_::LABEL).color(MC.faint).w(70.0))
                        .child(
                            text_input(&s.http.auth_password_edit, type_::BODY.mono())
                                .key("http-auth-password")
                                .label("Basic auth password")
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(28.0)
                                .px(5.0)
                                .fill(MC.hover.alpha(0.35))
                                .on_edit(|s: &mut State| &mut s.http.auth_password_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                        ),
                );
        }
        "awssigv4" => {
            let fields: [(&str, &str, &rune::TextEdit, &str); 5] = [
                ("Access Key ID", "http-auth-aws-access-key", &s.http.auth_aws_access_key_edit, "AKIA... or {{AWS_ACCESS_KEY_ID}}"),
                ("Secret Access Key", "http-auth-aws-secret-key", &s.http.auth_aws_secret_key_edit, "Enter secret key or {{AWS_SECRET_ACCESS_KEY}}"),
                ("AWS Region", "http-auth-aws-region", &s.http.auth_aws_region_edit, "us-east-1"),
                ("Service Name", "http-auth-aws-service", &s.http.auth_aws_service_edit, "s3, execute-api, sts"),
                ("Session Token", "http-auth-aws-session-token", &s.http.auth_aws_session_token_edit, "Optional STS token or {{AWS_SESSION_TOKEN}}"),
            ];
            for (label, key, edit, placeholder) in fields {
                panel = panel.child(
                    row()
                        .key(format!("{key}-row"))
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text(label).font(type_::LABEL).color(MC.faint).w(110.0))
                        .child(
                            text_input(edit, type_::BODY.mono())
                                .key(key)
                                .label(label)
                                .placeholder(placeholder, MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(28.0)
                                .px(5.0)
                                .fill(MC.hover.alpha(0.35))
                                .on_edit(move |s: &mut State| match key {
                                    "http-auth-aws-access-key" => &mut s.http.auth_aws_access_key_edit,
                                    "http-auth-aws-secret-key" => &mut s.http.auth_aws_secret_key_edit,
                                    "http-auth-aws-region" => &mut s.http.auth_aws_region_edit,
                                    "http-auth-aws-service" => &mut s.http.auth_aws_service_edit,
                                    _ => &mut s.http.auth_aws_session_token_edit,
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                        ),
                );
            }
        }
        "oauth2" => {
            // upstream massCode v6.5.0 RequestAuthOAuth2 — client_credentials
            // fields with upstream's exact labels and placeholders
            let fields: [(&str, &str, &rune::TextEdit, &str); 10] = [
                ("Grant Type", "http-auth-oauth-grant-type", &s.http.auth_oauth_grant_type_edit, "client_credentials or authorization_code_pkce"),
                ("Access Token URL", "http-auth-oauth-token-url", &s.http.auth_oauth_token_url_edit, "https://auth.example.com/oauth/token"),
                ("Redirect URI", "http-auth-oauth-redirect-uri", &s.http.auth_oauth_redirect_uri_edit, "Leave empty for automatic loopback (127.0.0.1)"),
                ("Client ID", "http-auth-oauth-client-id", &s.http.auth_oauth_client_id_edit, "Enter client ID or {{CLIENT_ID}}"),
                ("Client Secret", "http-auth-oauth-client-secret", &s.http.auth_oauth_client_secret_edit, "Enter client secret or {{CLIENT_SECRET}}"),
                ("Scope", "http-auth-oauth-scope", &s.http.auth_oauth_scope_edit, "read write"),
                ("Audience", "http-auth-oauth-audience", &s.http.auth_oauth_audience_edit, "Optional API audience"),
                ("Client Authentication", "http-auth-oauth-client-auth", &s.http.auth_oauth_client_auth_edit, "body or header"),
                ("Header Prefix", "http-auth-oauth-header-prefix", &s.http.auth_oauth_header_prefix_edit, "Bearer"),
                ("Session Variable", "http-auth-oauth-token-variable", &s.http.auth_oauth_token_variable_edit, "oauth2_access_token"),
            ];
            for (label, key, edit, placeholder) in fields {
                panel = panel.child(
                    row()
                        .key(format!("{key}-row"))
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text(label).font(type_::LABEL).color(MC.faint).w(110.0))
                        .child(
                            text_input(edit, type_::BODY.mono())
                                .key(key)
                                .label(label)
                                .placeholder(placeholder, MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(28.0)
                                .px(5.0)
                                .fill(MC.hover.alpha(0.35))
                                .on_edit(move |s: &mut State| match key {
                                    "http-auth-oauth-grant-type" => &mut s.http.auth_oauth_grant_type_edit,
                                    "http-auth-oauth-redirect-uri" => &mut s.http.auth_oauth_redirect_uri_edit,
                                    "http-auth-oauth-token-url" => &mut s.http.auth_oauth_token_url_edit,
                                    "http-auth-oauth-client-id" => &mut s.http.auth_oauth_client_id_edit,
                                    "http-auth-oauth-client-secret" => &mut s.http.auth_oauth_client_secret_edit,
                                    "http-auth-oauth-scope" => &mut s.http.auth_oauth_scope_edit,
                                    "http-auth-oauth-audience" => &mut s.http.auth_oauth_audience_edit,
                                    "http-auth-oauth-client-auth" => &mut s.http.auth_oauth_client_auth_edit,
                                    "http-auth-oauth-header-prefix" => &mut s.http.auth_oauth_header_prefix_edit,
                                    _ => &mut s.http.auth_oauth_token_variable_edit,
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                        ),
                );
            }
            if s.http.auth_oauth_grant_type_edit.text.trim() == "authorization_code_pkce" {
                panel = panel.child(
                    row()
                        .key("http-auth-oauth-get-token")
                        .role("button")
                        .label("Get New Access Token")
                        .focusable(true)
                        .h(26.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.perform_oauth2_pkce(tx)
                        })
                        .child(text("Get New Access Token").font(type_::LABEL).color(MC.text)),
                );
            }
        }
        "apikey" => {
            panel = panel
                .child(
                    row()
                        .key("http-auth-key-row")
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text("Key").font(type_::LABEL).color(MC.faint).w(70.0))
                        .child(
                            text_input(&s.http.auth_key_edit, type_::BODY.mono())
                                .key("http-auth-key")
                                .label("API key name")
                                .single_line()
                                .color(MC.text)
                                .w(180.0)
                                .h(28.0)
                                .px(5.0)
                                .fill(MC.hover.alpha(0.35))
                                .on_edit(|s: &mut State| &mut s.http.auth_key_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                        )
                        .child(
                            text_input(&s.http.auth_value_edit, type_::BODY.mono())
                                .key("http-auth-value")
                                .label("API key value")
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(28.0)
                                .px(5.0)
                                .fill(MC.hover.alpha(0.35))
                                .on_edit(|s: &mut State| &mut s.http.auth_value_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                        ),
                )
                .child(
                    row()
                        .key("http-auth-location")
                        .role("button")
                        .label("Toggle API key location")
                        .focusable(true)
                        .h(24.0)
                        .px(8.0)
                        .center_y()
                        .gap(5.0)
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| s.toggle_http_auth_location(tx))
                        .child(text("in").font(type_::LABEL).color(MC.faint))
                        .child(
                            text(if s.http.auth_location_query {
                                "query"
                            } else {
                                "header"
                            })
                            .font(type_::LABEL)
                            .color(MC.text),
                        ),
                );
        }
        "inherit" => {
            panel = panel.child(
                text("Inherited collection authentication is applied when sending")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
        }
        _ => {
            panel = panel.child(text("No authentication").font(type_::BODY).color(MC.muted));
        }
    }
    panel.into()
}

fn http_editable_key_value_rows(s: &State, kind: HttpTableKind) -> El {
    http_editable_key_value_rows_height(s, kind, 176.0)
}

fn http_editable_key_value_rows_height(s: &State, kind: HttpTableKind, height: f32) -> El {
    let (key_edits, value_edits, enabled, description_edits, prefix, empty_label) = match kind {
        HttpTableKind::Params => (
            &s.http.param_key_edits,
            &s.http.param_value_edits,
            &s.http.param_enabled,
            &s.http.param_description_edits,
            "http-param-edit",
            "Add row",
        ),
        HttpTableKind::Headers => (
            &s.http.header_key_edits,
            &s.http.header_value_edits,
            &s.http.header_enabled,
            &s.http.header_description_edits,
            "http-header-edit",
            "Add row",
        ),
        HttpTableKind::FormData => (
            &s.http.form_key_edits,
            &s.http.form_value_edits,
            &s.http.form_enabled,
            &s.http.form_description_edits,
            "http-form-edit",
            "Add row",
        ),
    };
    let mut panel = col().key(format!("{prefix}-panel")).w_full();
    panel = panel.child(
        row()
            .key(format!("{prefix}-bulk-row"))
            .h(20.0)
            .px(8.0)
            .center_y()
            .child(spacer())
            .child(
                row()
                    .key(format!("{prefix}-bulk-toggle"))
                    .role("button")
                    .label("Toggle bulk edit")
                    .focusable(true)
                    .h(18.0)
                    .px(5.0)
                    .center()
                    .radius(3.0)
                    .hover(MC.hover)
                    .on_press(move |s: &mut State, tx: &mut Tx| s.toggle_http_bulk_edit(kind, tx))
                    .child(
                        text(if s.http.bulk_edit_kind == Some(kind) {
                            "Done editing"
                        } else {
                            "Bulk Edit"
                        })
                        .font(type_::LABEL)
                        .color(MC.faint),
                    ),
            ),
    );
    if s.http.bulk_edit_kind == Some(kind) {
        return panel
            .child(
                text_input(&s.http.bulk_edit, type_::BODY.mono().lh(18.0))
                    .key(format!("{prefix}-bulk-editor"))
                    .label("Bulk edit entries")
                    .placeholder("key:value per line, // disables a row", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(height - 24.0)
                    .px(8.0)
                    .py(6.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.http.bulk_edit),
            )
            .into();
    }
    let mut rows = col().key(prefix).w_full().gap(1.0);
    rows = rows.child(
        row()
            .key(format!("{prefix}-columns"))
            .h(20.0)
            .px(7.0)
            .center_y()
            .gap(5.0)
            .child(row().key(format!("{prefix}-columns-check")).w(22.0).h(1.0))
            .child(
                row()
                    .key(format!("{prefix}-columns-key"))
                    .w(190.0)
                    .px(5.0)
                    .child(text("KEY").font(type_::LABEL).color(MC.faint)),
            )
            .child(
                row()
                    .key(format!("{prefix}-columns-value"))
                    .grow(1.0)
                    .px(5.0)
                    .child(text("VALUE").font(type_::LABEL).color(MC.faint)),
            )
            .child(
                row()
                    .key(format!("{prefix}-columns-description"))
                    .w(150.0)
                    .px(5.0)
                    .child(text("DESCRIPTION").font(type_::LABEL).color(MC.faint)),
            )
            .child(row().key(format!("{prefix}-columns-tail")).w(22.0).h(1.0)),
    );
    for index in 0..key_edits.len() {
        let row_enabled = enabled.get(index).copied().unwrap_or(true);
        rows = rows.child(
            row()
                .key(format!("{prefix}-{index}"))
                .h(34.0)
                .px(7.0)
                .center_y()
                .gap(5.0)
                .fill(if index % 2 == 0 {
                    MC.hover.alpha(0.35)
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    row()
                        .key(format!("{prefix}-enabled-{index}"))
                        .role("checkbox")
                        .label("Toggle entry")
                        .focusable(true)
                        .w(22.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .fill(if row_enabled {
                            MC.accent.alpha(0.25)
                        } else {
                            MC.hover
                        })
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.toggle_http_table_row(kind, index, tx)
                        })
                        .child(
                            text(if row_enabled { "✓" } else { "" })
                                .font(type_::LABEL)
                                .color(MC.text_strong),
                        ),
                )
                .child(
                    text_input(&key_edits[index], type_::BODY.mono())
                        .key(format!("{prefix}-key-{index}"))
                        .label("Entry key")
                        .placeholder("key", MC.faint)
                        .single_line()
                        .color(if row_enabled { MC.text } else { MC.faint })
                        .w(190.0)
                        .h(28.0)
                        .px(5.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            let edits = match kind {
                                HttpTableKind::Params => &mut s.http.param_key_edits,
                                HttpTableKind::Headers => &mut s.http.header_key_edits,
                                HttpTableKind::FormData => &mut s.http.form_key_edits,
                            };
                            edits.get_mut(index).unwrap_or(&mut s.http.editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    text_input(&value_edits[index], type_::BODY.mono())
                        .key(format!("{prefix}-value-{index}"))
                        .label("Entry value")
                        .placeholder("value", MC.faint)
                        .single_line()
                        .color(if row_enabled { MC.text } else { MC.faint })
                        .grow(1.0)
                        .h(28.0)
                        .px(5.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            let edits = match kind {
                                HttpTableKind::Params => &mut s.http.param_value_edits,
                                HttpTableKind::Headers => &mut s.http.header_value_edits,
                                HttpTableKind::FormData => &mut s.http.form_value_edits,
                            };
                            edits.get_mut(index).unwrap_or(&mut s.http.editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    text_input(&description_edits[index], type_::BODY.mono())
                        .key(format!("{prefix}-description-{index}"))
                        .label("Entry description")
                        .placeholder("description", MC.faint)
                        .single_line()
                        .color(if row_enabled { MC.text } else { MC.faint })
                        .w(150.0)
                        .h(28.0)
                        .px(5.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            let edits = match kind {
                                HttpTableKind::Params => &mut s.http.param_description_edits,
                                HttpTableKind::Headers => &mut s.http.header_description_edits,
                                HttpTableKind::FormData => &mut s.http.form_description_edits,
                            };
                            edits.get_mut(index).unwrap_or(&mut s.http.editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(if kind == HttpTableKind::FormData {
                    row()
                        .key(format!("{prefix}-kind-{index}"))
                        .role("button")
                        .label("Toggle form entry file mode")
                        .focusable(true)
                        .w(34.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.toggle_http_form_file(index, tx)
                        })
                        .child(
                            text(if s.http.form_file.get(index).copied().unwrap_or(false) {
                                "file"
                            } else {
                                "text"
                            })
                            .font(type_::LABEL)
                            .color(MC.faint),
                        )
                } else {
                    row()
                        .key(format!("{prefix}-kind-empty-{index}"))
                        .w(0.0)
                        .h(0.0)
                })
                .child(
                    row()
                        .key(format!("{prefix}-delete-{index}"))
                        .role("button")
                        .label("Delete entry")
                        .focusable(true)
                        .w(22.0)
                        .h(22.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.remove_http_table_row(kind, index, tx)
                        })
                        .child(icon(&icons::X, 11.0).color(MC.faint)),
                ),
        );
    }
    rows = rows.child(
        row()
            .key(format!("{prefix}-add"))
            .role("button")
            .label(empty_label)
            .focusable(true)
            .h(31.0)
            .px(10.0)
            .center_y()
            .gap(5.0)
            .hover(MC.hover)
            .on_press(move |s: &mut State, tx: &mut Tx| s.add_http_table_row(kind, tx))
            .child(icon(&icons::PLUS, 11.0).color(MC.faint))
            .child(text(empty_label).font(type_::BODY).color(MC.muted)),
    );
    panel
        .child(
            col()
                .key(format!("{prefix}-scroll"))
                .w_full()
                .h(height - 20.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .into()
}

fn http_operator_needs_expected(operator: &str) -> bool {
    !matches!(
        operator,
        "exists" | "isString" | "isNumber" | "isBoolean" | "isArray" | "isObject" | "isNull"
    )
}

fn http_extraction_editor_rows(s: &State) -> El {
    let mut rows = col().key("http-extraction-editor-rows").w_full().gap(3.0);
    for index in 0..s.http.extraction_name_edits.len() {
        let source = s
            .http.extraction_source
            .get(index)
            .cloned()
            .unwrap_or_else(|| "json".into());
        rows = rows.child(
            row()
                .key(format!("http-extraction-row-{index}"))
                .h(30.0)
                .px(3.0)
                .center_y()
                .gap(4.0)
                .fill(if index % 2 == 0 {
                    MC.hover.alpha(0.28)
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text_input(&s.http.extraction_name_edits[index], type_::BODY.mono())
                        .key(format!("http-extraction-name-{index}"))
                        .label("Extraction variable name")
                        .placeholder("variableName", MC.faint)
                        .single_line()
                        .color(MC.text)
                        .w(130.0)
                        .h(26.0)
                        .px(4.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            s.http.extraction_name_edits
                                .get_mut(index)
                                .unwrap_or(&mut s.http.editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    row()
                        .key(format!("http-extraction-source-{index}"))
                        .role("button")
                        .label("Change extraction source")
                        .focusable(true)
                        .h(24.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.cycle_http_runtime_source(true, index, tx)
                        })
                        .child(text(source).font(type_::LABEL).color(MC.text)),
                )
                .child(
                    text_input(&s.http.extraction_path_edits[index], type_::BODY.mono())
                        .key(format!("http-extraction-path-{index}"))
                        .label("Extraction path")
                        .placeholder("/json/pointer or x-header", MC.faint)
                        .single_line()
                        .color(MC.text)
                        .grow(1.0)
                        .h(26.0)
                        .px(4.0)
                        .fill(Color::TRANSPARENT)
                        .on_edit(move |s: &mut State| {
                            s.http.extraction_path_edits
                                .get_mut(index)
                                .unwrap_or(&mut s.http.editor_scratch)
                        })
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    row()
                        .key(format!("http-extraction-delete-{index}"))
                        .role("button")
                        .label("Remove extraction")
                        .focusable(true)
                        .w(23.0)
                        .h(23.0)
                        .center()
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.remove_http_extraction(index, tx)
                        })
                        .child(icon(&icons::TRASH, 11.0).color(MC.faint)),
                ),
        );
    }
    rows.child(
        row()
            .key("http-extraction-add")
            .role("button")
            .label("Add extraction")
            .focusable(true)
            .h(28.0)
            .px(8.0)
            .center_y()
            .gap(5.0)
            .hover(MC.hover)
            .on_press(|s: &mut State, tx: &mut Tx| s.add_http_extraction(tx))
            .child(icon(&icons::PLUS, 11.0).color(MC.faint))
            .child(text("Add extraction").font(type_::BODY).color(MC.muted)),
    )
}

fn http_assertion_editor_rows(s: &State) -> El {
    let mut rows = col().key("http-assertion-editor-rows").w_full().gap(4.0);
    for index in 0..s.http.assertion_name_edits.len() {
        let source = s
            .http.assertion_source
            .get(index)
            .cloned()
            .unwrap_or_else(|| "status".into());
        let operator = s
            .http.assertion_operator
            .get(index)
            .cloned()
            .unwrap_or_else(|| "eq".into());
        let needs_path = source == "json" || source == "header";
        let needs_expected = http_operator_needs_expected(&operator);
        rows = rows.child(
            col()
                .key(format!("http-assertion-card-{index}"))
                .w_full()
                .h(57.0)
                .px(4.0)
                .py(3.0)
                .gap(3.0)
                .fill(MC.hover.alpha(0.28))
                .child(
                    row()
                        .key(format!("http-assertion-head-{index}"))
                        .h(24.0)
                        .center_y()
                        .gap(4.0)
                        .child(
                            text_input(&s.http.assertion_name_edits[index], type_::BODY.mono())
                                .key(format!("http-assertion-name-{index}"))
                                .label("Assertion name")
                                .placeholder("assertion name", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(23.0)
                                .px(4.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(move |s: &mut State| {
                                    s.http.assertion_name_edits
                                        .get_mut(index)
                                        .unwrap_or(&mut s.http.editor_scratch)
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                        )
                        .child(
                            row()
                                .key(format!("http-assertion-delete-{index}"))
                                .role("button")
                                .label("Remove assertion")
                                .focusable(true)
                                .w(22.0)
                                .h(22.0)
                                .center()
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.remove_http_assertion(index, tx)
                                })
                                .child(icon(&icons::TRASH, 11.0).color(MC.faint)),
                        ),
                )
                .child(
                    row()
                        .key(format!("http-assertion-controls-{index}"))
                        .h(24.0)
                        .center_y()
                        .gap(4.0)
                        .child(
                            row()
                                .key(format!("http-assertion-source-{index}"))
                                .role("button")
                                .label("Change assertion source")
                                .focusable(true)
                                .h(23.0)
                                .px(6.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.cycle_http_runtime_source(false, index, tx)
                                })
                                .child(text(source.clone()).font(type_::LABEL).color(MC.text)),
                        )
                        .child(if needs_path {
                            text_input(&s.http.assertion_path_edits[index], type_::BODY.mono())
                                .key(format!("http-assertion-path-{index}"))
                                .label("Assertion path")
                                .placeholder("/pointer or x-header", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .w(145.0)
                                .h(23.0)
                                .px(4.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(move |s: &mut State| {
                                    s.http.assertion_path_edits
                                        .get_mut(index)
                                        .unwrap_or(&mut s.http.editor_scratch)
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx))
                        } else {
                            row()
                                .key(format!("http-assertion-path-empty-{index}"))
                                .w(0.0)
                                .h(0.0)
                        })
                        .child(
                            row()
                                .key(format!("http-assertion-operator-{index}"))
                                .role("button")
                                .label("Change assertion operator")
                                .focusable(true)
                                .h(23.0)
                                .px(6.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    s.cycle_http_assertion_operator(index, tx)
                                })
                                .child(text(operator.clone()).font(type_::LABEL).color(MC.text)),
                        )
                        .child(if needs_expected {
                            text_input(&s.http.assertion_expected_edits[index], type_::BODY.mono())
                                .key(format!("http-assertion-expected-{index}"))
                                .label("Assertion expected JSON value")
                                .placeholder(r#"200, "ok", true, [200, 201]"#, MC.faint)
                                .single_line()
                                .color(MC.text)
                                .grow(1.0)
                                .h(23.0)
                                .px(4.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(move |s: &mut State| {
                                    s.http.assertion_expected_edits
                                        .get_mut(index)
                                        .unwrap_or(&mut s.http.editor_scratch)
                                })
                                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx))
                        } else {
                            row()
                                .key(format!("http-assertion-expected-empty-{index}"))
                                .w(0.0)
                                .h(0.0)
                        }),
                ),
        );
    }
    rows.child(
        row()
            .key("http-assertion-add")
            .role("button")
            .label("Add assertion")
            .focusable(true)
            .h(28.0)
            .px(8.0)
            .center_y()
            .gap(5.0)
            .hover(MC.hover)
            .on_press(|s: &mut State, tx: &mut Tx| s.add_http_assertion(tx))
            .child(icon(&icons::PLUS, 11.0).color(MC.faint))
            .child(text("Add assertion").font(type_::BODY).color(MC.muted)),
    )
}

fn http_websocket_panel(s: &State) -> El {
    let state_color = match s.http.ws_state.as_str() {
        "open" => rgb(78, 178, 112),
        "connecting" | "closing" => rgb(225, 164, 54),
        "error" => rgb(215, 91, 91),
        _ => MC.faint,
    };
    let mut rows = col().key("http-ws-message-rows").w_full().gap(2.0);
    if s.http.ws_messages.is_empty() {
        rows = rows.child(
            row()
                .key("http-ws-empty")
                .h(42.0)
                .px(10.0)
                .center_y()
                .child(
                    text("No WebSocket messages yet")
                        .font(type_::BODY)
                        .color(MC.faint),
                ),
        );
    }
    for (index, message) in s.http.ws_messages.iter().enumerate() {
        let time = chrono::Local
            .timestamp_millis_opt(message.time_ms as i64)
            .single()
            .map(|time| time.format("%H:%M:%S").to_string())
            .unwrap_or_default();
        let mut item = col()
            .key(format!("http-ws-message-{index}"))
            .w_full()
            .px(10.0)
            .py(5.0)
            .gap(3.0)
            .fill(if message.outgoing {
                MC.accent.alpha(0.07)
            } else {
                Color::TRANSPARENT
            })
            .child(
                row()
                    .key(format!("http-ws-message-meta-{index}"))
                    .w_full()
                    .h(18.0)
                    .center_y()
                    .gap(6.0)
                    .child(
                        text(if message.outgoing { "↗" } else { "↙" })
                            .font(type_::LABEL)
                            .color(if message.outgoing {
                                MC.accent
                            } else {
                                rgb(78, 178, 112)
                            })
                            .w(14.0),
                    )
                    .child(
                        text(if message.outgoing {
                            "outgoing"
                        } else {
                            "incoming"
                        })
                        .font(type_::LABEL)
                        .color(MC.text),
                    )
                    .child(
                        text(time)
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .grow(1.0)
                            .truncate(),
                    )
                    .child(
                        text(format!("{} B", message.bytes))
                            .font(type_::LABEL)
                            .color(MC.faint),
                    )
                    .child(
                        text(if message.binary { "binary" } else { "text" })
                            .font(type_::LABEL)
                            .color(MC.faint)
                            .w(42.0),
                    ),
            )
            .child(
                text(message.body.clone())
                    .font(type_::BODY.mono())
                    .color(MC.text)
                    .w_full()
                    .wrap(),
            );
        if message.truncated {
            item = item.child(text("truncated").font(type_::LABEL).color(MC.faint));
        }
        rows = rows.child(item);
    }

    col()
        .key("http-ws-panel")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(
            row()
                .key("http-ws-status-row")
                .h(32.0)
                .px(8.0)
                .center_y()
                .gap(7.0)
                .fill(MC.list)
                .child(text("●").font(type_::LABEL).color(state_color))
                .child(
                    text(match s.http.ws_close_code {
                        Some(code) => format!("{} · {code}", s.http.ws_state),
                        None => s.http.ws_state.clone(),
                    })
                    .font(type_::LABEL)
                    .color(MC.text)
                    .grow(1.0),
                )
                .child(
                    text(s.http.ws_error.clone().unwrap_or_default())
                        .font(type_::LABEL)
                        .color(rgb(215, 91, 91))
                        .truncate(),
                )
                .child(if s.http.ws_dropped > 0 {
                    text(format!("{} dropped", s.http.ws_dropped))
                        .font(type_::LABEL)
                        .color(MC.faint)
                } else {
                    text("").font(type_::LABEL).color(MC.faint)
                })
                .child(
                    row()
                        .key("http-ws-clear")
                        .role("button")
                        .label("Clear WebSocket log")
                        .focusable(true)
                        .h(23.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.clear_http_websocket_log())
                        .child(text("Clear").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(
            col()
                .key("http-ws-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
        .into()
}

fn http_detail(s: &State) -> El {
    let Some(request) = s.selected_http_request().cloned() else {
        return col()
            .key("http-empty")
            .w(0.0)
            .grow(1.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("No request selected")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };
    let id = request.id;
    let in_trash = request.is_deleted == 1;
    let is_websocket = request.protocol.as_deref() == Some("websocket");
    let header = row()
        .key("http-detail-header")
        .h(52.0)
        .px(12.0)
        .center_y()
        .gap(8.0)
        .child(
            row()
                .key("http-method-cycle")
                .role("button")
                .label("Change HTTP method")
                .help("Click to cycle methods")
                .focusable(true)
                .h(28.0)
                .px(9.0)
                .center()
                .radius(5.0)
                .fill(http_method_color(&http_method_label(&request)).alpha(0.16))
                .hover(MC.hover)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    // upstream's method badge opens a dropdown of the seven
                    // methods rather than cycling
                    let mut menu = PopupMenu::new();
                    if let Some(request) = s.selected_http_request() {
                        let active = request.method.clone();
                        for method in ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"] {
                            menu = menu.item(
                                PopupItem::new(format!("method-{method}"), method)
                                    .checked(active == method),
                            );
                        }
                    }
                    tx.popup_menu(
                        menu,
                        rune::PointerPress { x: s.sidebar_width + 40.0, y: 120.0 },
                        |s: &mut State, picked, _: &mut Tx| {
                            let Some(method) = picked
                                .as_deref()
                                .and_then(|picked| picked.strip_prefix("method-"))
                                .map(str::to_string)
                            else {
                                return;
                            };
                            if let Some(request) = s.selected_http_request().cloned() {
                                if let Err(error) = s.svc_http(|v| v.update_request(
                                    request.id,
                                    HttpRequestPatch {
                                        method: Some(method),
                                        protocol: Some(None),
                                        ..HttpRequestPatch::default()
                                    },
                                )) {
                                    let toast_message = format!("Method update failed: {error}");
                                    s.status = toast_message.clone();
                                    s.toast(ToastKind::Error, toast_message);
                                }
                            }
                        },
                    );
                })
                .child(
                    text(http_method_label(&request))
                        .font(type_::LABEL)
                        .color(http_method_color(&http_method_label(&request))),
                )
                .child(icon(&icons::CHEVRON_DOWN, 10.0).color(http_method_color(&http_method_label(&request)))),
        )
        .child(
            text_input(&s.http.url_edit, type_::BODY.mono())
                .key("http-url-editor")
                .label("Request URL")
                .placeholder("https://api.example.com", MC.faint)
                .single_line()
                .color(MC.text_strong)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .grow(1.0)
                .h(32.0)
                .px(7.0)
                .fill(MC.hover.alpha(0.35))
                .on_edit(|s: &mut State| &mut s.http.url_edit)
                .on_input_paste(|s: &mut State, content, tx| s.paste_curl_into_request(content, tx))
                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
        )
        .child(
            row()
                .key("http-send")
                .role("button")
                .label(if is_websocket {
                    if matches!(s.http.ws_state.as_str(), "connecting" | "open") {
                        "Disconnect WebSocket"
                    } else {
                        "Connect WebSocket"
                    }
                } else {
                    "Send request"
                })
                .focusable(true)
                .h(26.0)
                .w(26.0)
                .center()
                .radius(5.0)
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    // upstream: send is a ghost icon action in the editor header —
                    // no accent button, no label
                    if is_websocket {
                        s.toggle_http_websocket();
                    } else if s.http.response_receiver.is_some() {
                        s.cancel_http_request();
                    } else {
                        s.send_http_request();
                    }
                })
                .child(icon(&icons::SEND, 14.0).color(MC.text)),
        )
        .child(small_icon_button(
            "http-favorite".into(),
            &icons::STAR,
            if request.is_favorites == 1 {
                "Remove from favorites"
            } else {
                "Add to favorites"
            },
            move |s: &mut State, _: &mut Tx| s.toggle_http_favorite(id),
        ))
        .child(small_icon_button(
            "http-trash".into(),
            &icons::TRASH,
            if in_trash {
                "Restore request"
            } else {
                "Move request to trash"
            },
            move |s: &mut State, _: &mut Tx| s.trash_or_restore_http_request(id, !in_trash),
        ))
        .child(small_icon_button(
            "http-inspector-toggle".into(),
            &icons::BRACES,
            if s.http.inspector_open {
                "Close variables inspector"
            } else {
                "Open variables inspector"
            },
            |s: &mut State, _: &mut Tx| {
                s.http.inspector_open = !s.http.inspector_open;
            },
        ));

    let param_count = s
        .http.param_key_edits
        .iter()
        .filter(|edit| !edit.text.trim().is_empty())
        .count();
    let header_count = s
        .http.header_key_edits
        .iter()
        .filter(|edit| !edit.text.trim().is_empty())
        .count();
    let assertion_count = s
        .http.assertion_name_edits
        .iter()
        .filter(|edit| !edit.text.trim().is_empty())
        .count();
    let mut tabs = row()
        .key("http-editor-tabs")
        .h(30.0)
        .px(8.0)
        .center_y()
        .fill(MC.list);
    if is_websocket {
        tabs = tabs.child(http_editor_tab_button(
            "http-tab-message",
            "Message",
            HttpEditorTab::Message,
            s.http.editor_tab == HttpEditorTab::Message,
            0,
        ));
    }
    tabs = tabs
        .child(http_editor_tab_button(
            "http-tab-params",
            "Params",
            HttpEditorTab::Params,
            s.http.editor_tab == HttpEditorTab::Params,
            param_count,
        ))
        .child(http_editor_tab_button(
            "http-tab-headers",
            "Headers",
            HttpEditorTab::Headers,
            s.http.editor_tab == HttpEditorTab::Headers,
            header_count,
        ));
    if !is_websocket {
        tabs = tabs.child(http_editor_tab_button(
            "http-tab-body",
            "Body",
            HttpEditorTab::Body,
            s.http.editor_tab == HttpEditorTab::Body,
            0,
        ));
    }
    tabs = tabs.child(http_editor_tab_button(
        "http-tab-auth",
        "Auth",
        HttpEditorTab::Auth,
        s.http.editor_tab == HttpEditorTab::Auth,
        0,
    ));
    if !is_websocket {
        tabs = tabs
            .child(http_editor_tab_button(
                "http-tab-variables",
                "Variables",
                HttpEditorTab::Variables,
                s.http.editor_tab == HttpEditorTab::Variables,
                0,
            ))
            .child(http_editor_tab_button(
                "http-tab-scripts",
                "Scripts",
                HttpEditorTab::Scripts,
                s.http.editor_tab == HttpEditorTab::Scripts,
                0,
            ))
            .child(http_editor_tab_button(
                "http-tab-assertions",
                "Assertions",
                HttpEditorTab::Assertions,
                s.http.editor_tab == HttpEditorTab::Assertions,
                assertion_count,
            ));
    }
    tabs = tabs.child(http_editor_tab_button(
        "http-tab-description",
        "Description",
        HttpEditorTab::Description,
        s.http.editor_tab == HttpEditorTab::Description,
        0,
    ));
    if !is_websocket {
        tabs = tabs.child(http_editor_tab_button(
            "http-tab-settings",
            "Settings",
            HttpEditorTab::Settings,
            s.http.editor_tab == HttpEditorTab::Settings,
            0,
        ));
    }

    let editor_content: El = match s.http.editor_tab {
        HttpEditorTab::Message => col()
            .key("http-ws-message-panel")
            .w_full()
            .h(176.0)
            .child(
                row()
                    .key("http-ws-message-hint-row")
                    .h(28.0)
                    .px(8.0)
                    .center_y()
                    .child(
                        text("Variables interpolate when the message is sent")
                            .font(type_::LABEL)
                            .color(MC.faint),
                    ),
            )
            .child(
                text_input(&s.http.body_edit, type_::BODY.mono().lh(18.0))
                    .key("http-ws-message-editor")
                    .label("WebSocket message")
                    .placeholder("Message", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(112.0)
                    .px(10.0)
                    .py(8.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.http.body_edit)
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
            )
            .child(
                row()
                    .key("http-ws-message-actions")
                    .h(34.0)
                    .px(8.0)
                    .center_y()
                    .child(spacer())
                    .child(
                        row()
                            .key("http-ws-send-message")
                            .role("button")
                            .label("Send WebSocket message")
                            .focusable(true)
                            .h(26.0)
                            .px(10.0)
                            .center()
                            .radius(5.0)
                            .fill(MC.accent)
                            .hover(MC.accent)
                            .on_press(|s: &mut State, _: &mut Tx| s.send_http_websocket_message())
                            .child(text("Send").font(type_::LABEL).color(MC.text_strong)),
                    ),
            )
            .into(),
        HttpEditorTab::Params => http_editable_key_value_rows(s, HttpTableKind::Params),
        HttpEditorTab::Headers => http_editable_key_value_rows(s, HttpTableKind::Headers),
        HttpEditorTab::Body => col()
            .key("http-body-panel")
            .w_full()
            .h(176.0)
            .child(
                row()
                    .key("http-body-type-row")
                    .h(29.0)
                    .px(8.0)
                    .center_y()
                    .gap(7.0)
                    .child(
                        row()
                            .key("http-body-type")
                            .role("button")
                            .label("Change body type")
                            .focusable(true)
                            .h(23.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, tx: &mut Tx| s.cycle_http_body_type(tx))
                            .child(
                                text(s.http.body_type.clone())
                                    .font(type_::LABEL)
                                    .color(MC.text),
                            ),
                    )
                    .child(
                        text(match s.http.body_type.as_str() {
                            "binary" => "Path to a binary file",
                            "graphql" => "GraphQL query, operation, and variables editors",
                            "form-urlencoded" | "multipart" => {
                                "Structured form entries or legacy raw body"
                            }
                            _ => "Raw request body",
                        })
                        .font(type_::LABEL)
                        .color(MC.faint),
                    ),
            )
            .child(
                if matches!(s.http.body_type.as_str(), "form-urlencoded" | "multipart") {
                    http_editable_key_value_rows_height(s, HttpTableKind::FormData, 145.0)
                } else if s.http.body_type == "graphql" && !s.http.graphql_raw_invalid {
                    let query_spans = syntax_spans(&s.http.graphql_query_edit.text, "graphql");
                    let variables_spans = syntax_spans(&s.http.graphql_variables_edit.text, "json");
                    col()
                        .key("http-graphql-editor")
                        .w_full()
                        .h(145.0)
                        .px(8.0)
                        .py(5.0)
                        .gap(4.0)
                        .child(http_wrapped_editor(
                            text_input(&s.http.graphql_query_edit, type_::BODY.mono().lh(17.0))
                                .key("http-graphql-query-editor")
                                .label("GraphQL query")
                                .placeholder("query NamedOperation { field }", MC.faint)
                                .color(MC.text)
                                .caret(MC.text_strong, MC.accent.alpha(0.25))
                                .w_full()
                                .h(72.0)
                                .px(7.0)
                                .py(5.0)
                                .fill(MC.editor)
                                .return_inserts_newline(true)
                                .spans(query_spans)
                                .on_edit(|s: &mut State| &mut s.http.graphql_query_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx);
                                    crate::http_actions::refresh_graphql_completion(s);
                                })
                                .on_input_selection(|s: &mut State, _tx: &mut Tx| {
                                    // upstream completion updates the filter as the caret
                                    // moves inside the word and closes when it leaves
                                    if s.http.graphql_completion.is_some() {
                                        crate::http_actions::refresh_graphql_completion(s);
                                    }
                                })
                                .chain_on_input_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                                    crate::http_actions::graphql_completion_key(s, ev, tx)
                                }),
                            s.preferences.preferences().http_wrap_lines,
                        ))
                        .child(
                            row()
                                .key("http-graphql-operation-row")
                                .h(25.0)
                                .center_y()
                                .gap(6.0)
                                .child(text("Operation").font(type_::LABEL).color(MC.faint).w(58.0))
                                .child(
                                    text_input(&s.http.graphql_operation_edit, type_::LABEL.mono())
                                        .key("http-graphql-operation-editor")
                                        .label("GraphQL operation name")
                                        .placeholder("auto", MC.faint)
                                        .single_line()
                                        .color(MC.text)
                                        .caret(MC.text_strong, MC.accent.alpha(0.25))
                                        .w(150.0)
                                        .h(22.0)
                                        .px(6.0)
                                        .fill(MC.editor)
                                        .on_edit(|s: &mut State| &mut s.http.graphql_operation_edit)
                                        .on_input_change(|s: &mut State, tx: &mut Tx| {
                                            s.mark_http_dirty(tx)
                                        }),
                                )
                                .child(
                                    row()
                                        .key("http-graphql-cycle-operation")
                                        .role("button")
                                        .label("Cycle GraphQL operation")
                                        .focusable(true)
                                        .h(22.0)
                                        .px(7.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(MC.hover)
                                        .hover(MC.selected)
                                        .on_press(|s: &mut State, tx: &mut Tx| {
                                            s.cycle_http_graphql_operation(tx)
                                        })
                                        .child(text("choose").font(type_::LABEL).color(MC.text)),
                                )
                                .child(
                                    row()
                                        .key("http-graphql-introspect")
                                        .role("button")
                                        .label("Introspect GraphQL schema")
                                        .focusable(true)
                                        .h(22.0)
                                        .px(7.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(MC.hover)
                                        .hover(MC.selected)
                                        .on_press(|s: &mut State, _tx: &mut Tx| {
                                            s.introspect_http_schema()
                                        })
                                        .child(text("introspect").font(type_::LABEL).color(MC.text)),
                                ),
                        )
                        .child(http_graphql_validation_bar(s))
                        .child(http_wrapped_editor(
                            text_input(&s.http.graphql_variables_edit, type_::BODY.mono().lh(16.0))
                                .key("http-graphql-variables-editor")
                                .label("GraphQL variables JSON")
                                .placeholder("{}", MC.faint)
                                .color(MC.text)
                                .caret(MC.text_strong, MC.accent.alpha(0.25))
                                .w_full()
                                .h(38.0)
                                .px(7.0)
                                .py(4.0)
                                .fill(MC.editor)
                                .return_inserts_newline(true)
                                .spans(variables_spans)
                                .on_edit(|s: &mut State| &mut s.http.graphql_variables_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_dirty(tx)
                                }),
                            s.preferences.preferences().http_wrap_lines,
                        ))
                        .child(if s.http.graphql_schema_open && s.http.graphql_schema.is_some() {
                            http_graphql_schema_panel(s)
                        } else if let Some(error) = &s.http.graphql_schema_error {
                            row()
                                .key("http-graphql-schema-error")
                                .h(24.0)
                                .px(8.0)
                                .center_y()
                                .child(
                                    text(format!("Schema introspection failed: {error}"))
                                        .font(type_::LABEL)
                                        .color(MC.faint),
                                )
                                .into()
                        } else {
                            row().key("http-graphql-schema-empty").h(0.0).into()
                        })
                        .into()
                } else {
                    http_wrapped_editor(
                        text_input(&s.http.body_edit, type_::BODY.mono().lh(18.0))
                            .key("http-body-editor")
                            .label("Request body")
                            .placeholder("Request body", MC.faint)
                            .color(MC.text)
                            .caret(MC.text_strong, MC.accent.alpha(0.25))
                            .w_full()
                            .h(145.0)
                            .px(10.0)
                            .py(8.0)
                            .fill(MC.editor)
                            .return_inserts_newline(true)
                            .on_edit(|s: &mut State| &mut s.http.body_edit)
                            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                        s.preferences.preferences().http_wrap_lines,
                    )
                },
            )
            .into(),
        HttpEditorTab::Description => {
            text_input(&s.http.description_edit, type_::BODY.mono().lh(18.0))
                .key("http-description-editor")
                .label("Request description")
                .placeholder("Markdown description", MC.faint)
                .color(MC.text)
                .caret(MC.text_strong, MC.accent.alpha(0.25))
                .w_full()
                .h(176.0)
                .px(10.0)
                .py(8.0)
                .fill(MC.editor)
                .return_inserts_newline(true)
                .on_edit(|s: &mut State| &mut s.http.description_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx))
        }
        HttpEditorTab::Auth => http_auth_editor_panel(s),
        HttpEditorTab::Variables => {
            let active = s.http.snap.active_environment_id().and_then(|id| {
                s.http.snap
                    .environments()
                    .iter()
                    .find(|environment| environment.id == id)
            });
            let mut rows = http_extraction_editor_rows(s).child(
                text("Active environment")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(20.0)
                    .px(8.0),
            );
            if let Some(environment) = active {
                let environment_id = environment.id;
                rows = rows.child(
                    row()
                        .key("http-environment-name-row")
                        .h(30.0)
                        .px(8.0)
                        .center_y()
                        .gap(6.0)
                        .child(
                            text_input(&s.http.env_name_edit, type_::BODY)
                                .key("http-environment-name")
                                .label("Environment name")
                                .placeholder("Environment name", MC.faint)
                                .single_line()
                                .color(MC.text)
                                .w(190.0)
                                .h(27.0)
                                .px(5.0)
                                .fill(Color::TRANSPARENT)
                                .on_edit(|s: &mut State| &mut s.http.env_name_edit)
                                .on_input_change(|s: &mut State, _: &mut Tx| {
                                    s.write_http_environment_editor()
                                }),
                        )
                        .child(
                            text("variables")
                                .font(type_::LABEL)
                                .color(MC.muted)
                                .grow(1.0),
                        )
                        .child(
                            row()
                                .key("http-environment-delete")
                                .role("button")
                                .label("Delete environment")
                                .focusable(true)
                                .w(24.0)
                                .h(24.0)
                                .center()
                                .radius(4.0)
                                .hover(MC.hover)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    s.confirm_action =
                                        Some(ConfirmAction::DeleteHttpEnvironment(environment_id))
                                })
                                .child(icon(&icons::TRASH, 11.0).color(MC.danger)),
                        ),
                );
                for index in 0..s.http.env_key_edits.len() {
                    let is_secret = s.http.env_secret.get(index).copied().unwrap_or(false);
                    rows = rows.child(
                        row()
                            .key(format!("http-variable-row-{index}"))
                            .h(32.0)
                            .px(8.0)
                            .center_y()
                            .gap(6.0)
                            .fill(if index % 2 == 0 {
                                MC.hover.alpha(0.35)
                            } else {
                                Color::TRANSPARENT
                            })
                            .child(if is_secret {
                                text(s.http.env_key_edits[index].text.clone())
                                    .font(type_::BODY.mono())
                                    .color(MC.muted)
                                    .w(130.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .truncate()
                            } else {
                                text_input(&s.http.env_key_edits[index], type_::BODY.mono())
                                    .key(format!("http-env-key-{index}"))
                                    .label("Environment variable key")
                                    .placeholder("key", MC.faint)
                                    .single_line()
                                    .color(MC.text)
                                    .w(130.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .fill(Color::TRANSPARENT)
                                    .on_edit(move |s: &mut State| &mut s.http.env_key_edits[index])
                                    .on_input_change(|s: &mut State, _: &mut Tx| {
                                        s.write_http_environment_editor()
                                    })
                            })
                            .child(if is_secret {
                                secret_input(&s.http.env_secret_edits[index], type_::BODY.mono())
                                    .key(format!("http-env-secret-{index}"))
                                    .label("Secret environment variable value")
                                    .placeholder("stored secret", MC.faint)
                                    .color(MC.text)
                                    .w(172.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .fill(Color::TRANSPARENT)
                                    .on_secret_edit(move |s: &mut State| {
                                        &mut s.http.env_secret_edits[index]
                                    })
                                    .on_input_change(|s: &mut State, _: &mut Tx| {
                                        s.write_http_environment_editor()
                                    })
                            } else {
                                text_input(&s.http.env_value_edits[index], type_::BODY.mono())
                                    .key(format!("http-env-value-{index}"))
                                    .label("Environment variable value")
                                    .placeholder("value", MC.faint)
                                    .single_line()
                                    .color(MC.text)
                                    .w(172.0)
                                    .h(27.0)
                                    .px(5.0)
                                    .fill(Color::TRANSPARENT)
                                    .on_edit(move |s: &mut State| {
                                        &mut s.http.env_value_edits[index]
                                    })
                                    .on_input_change(|s: &mut State, _: &mut Tx| {
                                        s.write_http_environment_editor()
                                    })
                            })
                            .child(
                                row()
                                    .key(format!("http-env-protect-{index}"))
                                    .role("button")
                                    .label("Toggle secret protection")
                                    .focusable(true)
                                    .w(48.0)
                                    .h(24.0)
                                    .center()
                                    .radius(4.0)
                                    .fill(if is_secret {
                                        MC.accent.alpha(0.18)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover(MC.hover)
                                    .on_press(move |s: &mut State, _: &mut Tx| {
                                        s.toggle_http_environment_secret(index)
                                    })
                                    .child(
                                        text(if is_secret { "secret" } else { "plain" })
                                            .font(type_::LABEL)
                                            .color(if is_secret { MC.accent } else { MC.faint }),
                                    ),
                            )
                            .child(
                                row()
                                    .key(format!("http-env-reveal-{index}"))
                                    .role("button")
                                    .label("Reveal secret")
                                    .focusable(true)
                                    .w(38.0)
                                    .h(24.0)
                                    .center()
                                    .radius(4.0)
                                    .hover(MC.hover)
                                    .on_press(move |s: &mut State, _: &mut Tx| {
                                        if is_secret {
                                            s.toggle_http_environment_secret_reveal(index)
                                        }
                                    })
                                    .child(
                                        text(if is_secret { "eye" } else { "" })
                                            .font(type_::LABEL)
                                            .color(MC.faint),
                                    ),
                            )
                            .child(
                                row()
                                    .key(format!("http-env-remove-{index}"))
                                    .role("button")
                                    .label("Remove environment variable")
                                    .focusable(true)
                                    .w(24.0)
                                    .h(24.0)
                                    .center()
                                    .radius(4.0)
                                    .hover(MC.hover)
                                    .on_press(move |s: &mut State, _: &mut Tx| {
                                        s.remove_http_environment_variable(index)
                                    })
                                    .child(text("×").font(type_::LABEL).color(MC.faint)),
                            ),
                    );
                }
                rows = rows.child(
                    row()
                        .key("http-env-variable-add")
                        .role("button")
                        .label("Add environment variable")
                        .focusable(true)
                        .h(28.0)
                        .px(10.0)
                        .center_y()
                        .gap(6.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.add_http_environment_variable())
                        .child(text("+").font(type_::LABEL).color(MC.accent))
                        .child(
                            text("Add environment variable")
                                .font(type_::BODY)
                                .color(MC.muted),
                        ),
                );
                for (key, value) in s.http.snap.session_variables() {
                    rows = rows.child(
                        row()
                            .key(format!("http-session-variable-{key}"))
                            .h(28.0)
                            .px(10.0)
                            .center_y()
                            .gap(8.0)
                            .child(
                                text(key.clone())
                                    .font(type_::BODY.mono())
                                    .color(MC.accent)
                                    .w(180.0),
                            )
                            .child(
                                text(value.clone())
                                    .font(type_::BODY.mono())
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(text("session").font(type_::LABEL).color(MC.faint)),
                    );
                }
            } else {
                rows = rows.child(
                    row()
                        .key("http-variable-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            text("No active environment")
                                .font(type_::BODY)
                                .color(MC.faint),
                        ),
                );
            }
            col()
                .key("http-variables-scroll")
                .w_full()
                .h(176.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
        HttpEditorTab::Assertions => {
            let mut rows = http_assertion_editor_rows(s).child(
                text("Latest runtime results")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(20.0)
                    .px(8.0),
            );
            if let Some(evaluation) = &s.http.runtime_evaluation {
                for result in evaluation.assertions.iter().chain(&evaluation.extractions) {
                    rows = rows.child(
                        row()
                            .key(format!(
                                "http-runtime-result-{}-{}",
                                result.source.clone().unwrap_or_default(),
                                result.index
                            ))
                            .h(28.0)
                            .px(10.0)
                            .center_y()
                            .gap(8.0)
                            .child(
                                text(if result.ok { "✓" } else { "×" })
                                    .font(type_::LABEL)
                                    .color(if result.ok {
                                        rgb(78, 178, 112)
                                    } else {
                                        rgb(215, 91, 91)
                                    })
                                    .w(18.0),
                            )
                            .child(
                                text(result.name.clone())
                                    .font(type_::BODY)
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(
                                text(result.error_code.clone().unwrap_or_else(|| "pass".into()))
                                    .font(type_::LABEL)
                                    .color(MC.faint),
                            ),
                    );
                }
            } else {
                rows = rows.child(
                    row()
                        .key("http-assertion-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            text("Send a request to evaluate runtime assertions")
                                .font(type_::BODY)
                                .color(MC.faint),
                        ),
                );
            }
            col()
                .key("http-assertions-scroll")
                .w_full()
                .h(176.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
        HttpEditorTab::Scripts => {
            let mut results = col().key("http-script-results").w_full().gap(3.0);
            if s.http.script_results.is_empty() {
                results = results.child(
                    text(if s.http.script_trusted {
                        "Trusted scripts run with Send"
                    } else {
                        "Scripts are untrusted and will not run"
                    })
                    .font(type_::LABEL)
                    .color(if s.http.script_trusted {
                        MC.success
                    } else {
                        MC.danger
                    }),
                );
            } else {
                for (phase, execution) in &s.http.script_results {
                    let mut line = format!("{phase}: ");
                    if let Some(error) = &execution.error {
                        line.push_str(error);
                    } else {
                        line.push_str(&format!(
                            "{} tests, {} variable writes",
                            execution.tests.len(),
                            execution.variables.len()
                        ));
                    }
                    for test in &execution.tests {
                        line.push_str(&format!(
                            " · {} {}",
                            if test.ok { "✓" } else { "×" },
                            test.name
                        ));
                    }
                    results = results.child(text(line).font(type_::LABEL).color(
                        if execution.error.is_some() {
                            MC.danger
                        } else {
                            MC.text
                        },
                    ));
                }
            }
            col()
                .key("http-scripts-panel")
                .w_full()
                .h(176.0)
                .px(8.0)
                .py(6.0)
                .gap(5.0)
                .child(
                    row()
                        .key("http-script-toolbar")
                        .h(25.0)
                        .center_y()
                        .gap(6.0)
                        .child(
                            row()
                                .key("http-script-pre-tab")
                                .role("button")
                                .label("Edit pre-request script")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(if s.http.script_post_phase {
                                    MC.hover
                                } else {
                                    MC.selected
                                })
                                .on_press(|s: &mut State, _: &mut Tx| {
                                    s.http.script_post_phase = false
                                })
                                .child(text("Pre-request").font(type_::LABEL).color(MC.text)),
                        )
                        .child(
                            row()
                                .key("http-script-post-tab")
                                .role("button")
                                .label("Edit post-response script")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(if s.http.script_post_phase {
                                    MC.selected
                                } else {
                                    MC.hover
                                })
                                .on_press(|s: &mut State, _: &mut Tx| {
                                    s.http.script_post_phase = true
                                })
                                .child(text("Post-response").font(type_::LABEL).color(MC.text)),
                        )
                        .child(spacer())
                        .child(
                            row()
                                .key("http-script-trust")
                                .role("button")
                                .label("Toggle script trust")
                                .focusable(true)
                                .h(23.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(if s.http.script_trusted {
                                    MC.success.alpha(0.18)
                                } else {
                                    MC.danger.alpha(0.18)
                                })
                                .on_press(|s: &mut State, _: &mut Tx| s.toggle_http_script_trust())
                                .child(
                                    text(if s.http.script_trusted {
                                        "Trusted"
                                    } else {
                                        "Trust scripts"
                                    })
                                    .font(type_::LABEL)
                                    .color(
                                        if s.http.script_trusted {
                                            MC.success
                                        } else {
                                            MC.danger
                                        },
                                    ),
                                ),
                        ),
                )
                .child(
                    text_input(
                        if s.http.script_post_phase {
                            &s.http.post_script_edit
                        } else {
                            &s.http.pre_script_edit
                        },
                        type_::BODY.mono().lh(16.0),
                    )
                    .key(if s.http.script_post_phase {
                        "http-post-script-editor"
                    } else {
                        "http-pre-script-editor"
                    })
                    .label("Request script")
                    .placeholder("mc.variables.set('token', 'value');", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(86.0)
                    .px(8.0)
                    .py(6.0)
                    .fill(MC.editor)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| {
                        if s.http.script_post_phase {
                            &mut s.http.post_script_edit
                        } else {
                            &mut s.http.pre_script_edit
                        }
                    })
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                )
                .child(
                    col()
                        .key("http-script-results-scroll")
                        .w_full()
                        .h(48.0)
                        .scroll(ScrollSpec::default())
                        .child(results),
                )
                .into()
        }
        HttpEditorTab::Settings => {
            let input_row = |key: &'static str,
                             label: &'static str,
                             edit: &TextEdit,
                             unit: &'static str,
                             width: f32| {
                row()
                    .key(key)
                    .h(34.0)
                    .center_y()
                    .gap(6.0)
                    .child(text(label).font(type_::BODY).color(MC.text).w(112.0))
                    .child(
                        text_input(edit, type_::BODY.mono())
                            .key(format!("{key}-input"))
                            .label(label)
                            .placeholder("inherit", MC.faint)
                            .single_line()
                            .color(MC.text)
                            .w(width)
                            .h(27.0)
                            .px(5.0)
                            .fill(MC.editor)
                            .on_edit(move |s: &mut State| match key {
                                "http-transport-timeout" => &mut s.http.transport_timeout_edit,
                                "http-transport-size" => &mut s.http.transport_max_response_edit,
                                _ => &mut s.http.transport_max_redirects_edit,
                            })
                            .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
                    )
                    .child(text(unit).font(type_::LABEL).color(MC.faint))
            };
            let transport_bool_row = |key: &'static str,
                                      label: &'static str,
                                      value: u8,
                                      hint: &'static str| {
                row()
                    .key(format!("{key}-row"))
                    .h(28.0)
                    .center_y()
                    .gap(7.0)
                    .child(text(label).font(type_::BODY).color(MC.text).w(112.0))
                    .child(
                        row()
                            .key(key)
                            .role("button")
                            .label(format!("Change {label}"))
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                match key {
                                    "http-transport-follow" => State::cycle_http_transport_option(
                                        &mut s.http.transport_follow_redirects,
                                    ),
                                    "http-transport-original-method" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http.transport_follow_original_method,
                                        );
                                    }
                                    "http-transport-authorization" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http.transport_follow_authorization_header,
                                        );
                                    }
                                    "http-transport-skip-certificate" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http.transport_skip_certificate_verification,
                                        );
                                    }
                                    "http-transport-encode-url" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http.transport_encode_url,
                                        );
                                    }
                                    "http-transport-protocol" => {
                                        State::cycle_http_transport_option(
                                            &mut s.http.transport_protocol_version,
                                        );
                                    }
                                    _ => State::cycle_http_transport_option(
                                        &mut s.http.transport_remove_referer_header,
                                    ),
                                }
                                s.mark_http_dirty(tx);
                            })
                            .child(
                                text(match value {
                                    1 => "true",
                                    2 => "false",
                                    _ => "inherit",
                                })
                                .font(type_::LABEL)
                                .color(MC.text),
                            ),
                    )
                    .child(text(hint).font(type_::LABEL).color(MC.faint))
            };
            let cookie_scope = s.root.to_string_lossy().into_owned();
            let cookies_enabled =
                scripta_core::http_cookies_enabled(&cookie_scope, &id.to_string());
            col()
                .key("http-settings-panel")
                .w_full()
                .h(314.0)
                .px(10.0)
                .py(8.0)
                .gap(5.0)
                .child(
                    text("Transport overrides; blank values inherit massCode defaults")
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .child(input_row(
                    "http-transport-timeout",
                    "Timeout",
                    &s.http.transport_timeout_edit,
                    "ms",
                    82.0,
                ))
                .child(input_row(
                    "http-transport-size",
                    "Max response",
                    &s.http.transport_max_response_edit,
                    "MiB",
                    82.0,
                ))
                .child(input_row(
                    "http-transport-redirects",
                    "Max redirects",
                    &s.http.transport_max_redirects_edit,
                    "hops",
                    62.0,
                ))
                .child(transport_bool_row(
                    "http-transport-follow",
                    "Follow redirects",
                    s.http.transport_follow_redirects,
                    "Redirect behavior is persisted in frontmatter",
                ))
                .child(transport_bool_row(
                    "http-transport-original-method",
                    "Original method",
                    s.http.transport_follow_original_method,
                    "Preserve POST on 301/302 when enabled",
                ))
                .child(transport_bool_row(
                    "http-transport-authorization",
                    "Forward auth",
                    s.http.transport_follow_authorization_header,
                    "Authorization across cross-origin redirects",
                ))
                .child(transport_bool_row(
                    "http-transport-skip-certificate",
                    "Skip TLS verify",
                    s.http.transport_skip_certificate_verification,
                    "Disable certificate verification for this request",
                ))
                .child(transport_bool_row(
                    "http-transport-encode-url",
                    "Encode URL",
                    s.http.transport_encode_url,
                    "Percent-encode query keys and values",
                ))
                .child(transport_bool_row(
                    "http-transport-referer",
                    "Remove referer",
                    s.http.transport_remove_referer_header,
                    "Strip Referer after every redirect",
                ))
                .child(
                    row()
                        .key("http-transport-protocol-row")
                        .h(28.0)
                        .center_y()
                        .gap(7.0)
                        .child(text("Protocol").font(type_::BODY).color(MC.text).w(112.0))
                        .child(
                            row()
                                .key("http-transport-protocol")
                                .role("button")
                                .label("Change protocol version")
                                .focusable(true)
                                .h(24.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, tx: &mut Tx| {
                                    State::cycle_http_transport_option(
                                        &mut s.http.transport_protocol_version,
                                    );
                                    s.mark_http_dirty(tx);
                                })
                                .child(
                                    text(match s.http.transport_protocol_version {
                                        1 => "http1",
                                        2 => "http2",
                                        _ => "inherit",
                                    })
                                    .font(type_::LABEL)
                                    .color(MC.text),
                                ),
                        )
                        .child(
                            text("Force HTTP/2 with ALPN verification when set")
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                )
                .child(
                    row()
                        .key("http-cookies-enabled-row")
                        .h(32.0)
                        .center_y()
                        .gap(7.0)
                        .child(text("Cookie jar").font(type_::BODY).color(MC.text).w(112.0))
                        .child(
                            row()
                                .key("http-cookies-enabled")
                                .role("button")
                                .label("Toggle request cookie jar")
                                .focusable(true)
                                .h(25.0)
                                .px(8.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.hover)
                                .hover(MC.selected)
                                .on_press(move |s: &mut State, _: &mut Tx| {
                                    let enabled = !cookies_enabled;
                                    if scripta_core::set_http_cookies_enabled(
                                        &cookie_scope,
                                        &id.to_string(),
                                        enabled,
                                    ) {
                                        s.status = if enabled {
                                            "Cookie jar enabled for request".into()
                                        } else {
                                            "Cookie jar disabled for request".into()
                                        };
                                    } else {
                                        s.status = "Cookie jar preference failed".into();
                                    }
                                })
                                .child(
                                    text(if cookies_enabled {
                                        "enabled"
                                    } else {
                                        "disabled"
                                    })
                                    .font(type_::LABEL)
                                    .color(
                                        if cookies_enabled {
                                            MC.success
                                        } else {
                                            MC.muted
                                        },
                                    ),
                                ),
                        )
                        .child(
                            text("Stored outside the vault")
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                )
                .into()
        }
    };

    let history_count = s
        .http.selected
        .map_or(0, |selected| s.service().with_http(|v| Ok(v.history_entries(selected))).unwrap_or_default().len());
    let mut response_tabs = row()
        .key("http-response-tabs")
        .h(30.0)
        .px(8.0)
        .center_y()
        .fill(MC.list)
        .child(http_response_tab_button(
            "http-response-preview",
            "Preview",
            HttpResponseTab::Preview,
            s.http.response_tab == HttpResponseTab::Preview,
            0,
        ))
        .child(http_response_tab_button(
            "http-response-response",
            if is_websocket { "Messages" } else { "Response" },
            HttpResponseTab::Response,
            s.http.response_tab == HttpResponseTab::Response,
            0,
        ));
    if !is_websocket {
        response_tabs = response_tabs
            .child(http_response_tab_button(
                "http-response-cookies",
                "Cookies",
                HttpResponseTab::Cookies,
                s.http.response_tab == HttpResponseTab::Cookies,
                0,
            ))
            .child(http_response_tab_button(
                "http-response-history",
                "History",
                HttpResponseTab::History,
                s.http.response_tab == HttpResponseTab::History,
                history_count,
            ));
        // upstream #1032: the Events tab appears once the response headers
        // identify the stream, even before the first event lands
        let sse_status = s
            .http.sse
            .as_ref()
            .map(|state| state.status.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(0);
        let sse_live = sse_status > 0
            || s.http.response
                .as_ref()
                .is_some_and(|response| response.body_kind == "sse");
        if sse_live {
            response_tabs = response_tabs.child(http_response_tab_button(
                "http-response-events",
                "Events",
                HttpResponseTab::Events,
                s.http.response_tab == HttpResponseTab::Events,
                0,
            ));
        }
    }
    if !is_websocket {
        response_tabs = response_tabs.child(spacer());
        if s.http.response_tab == HttpResponseTab::Response
            && let Some(response) = &s.http.response
        {
            let status = response
                .status
                .map_or_else(|| "—".into(), |status| status.to_string());
            let status_color = if response.status.is_some_and(|status| status < 400) {
                rgb(78, 178, 112)
            } else {
                rgb(215, 91, 91)
            };
            response_tabs = response_tabs.child(response_meta_text(
                format!("Status: {status}"),
                status_color,
            ));
            if request.body_type == "graphql" {
                let graphql =
                    scripta_core::graphql_response_state(&response.body, response.truncated);
                response_tabs = response_tabs.child(response_meta_text(
                    format!("GraphQL: {graphql}"),
                    if graphql == "success" {
                        MC.success
                    } else {
                        MC.danger
                    },
                ));
            }
            response_tabs = response_tabs
                .child(response_meta_text(
                    format!(
                        "Time: {}",
                        s.http.response_duration_ms
                            .map(|duration| format!("{duration} ms"))
                            .unwrap_or_else(|| "—".into())
                    ),
                    MC.faint,
                ))
                .child(response_meta_text(
                    format!(
                        "Size: {}",
                        s.http.response_size_bytes
                            .map(format_http_size)
                            .unwrap_or_else(|| "—".into())
                    ),
                    MC.faint,
                ));
            if response.truncated {
                response_tabs =
                    response_tabs.child(text("truncated").font(type_::LABEL).color(MC.faint));
            }
        }
    }

    static KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));
    let response_body: El = match s.http.response_tab {
        HttpResponseTab::Preview => {
            let format = match s.preferences.preferences().http_preview_format.as_str() {
                "curl" | "fetch" | "axios" => {
                    s.preferences.preferences().http_preview_format.clone()
                }
                _ => "http".to_string(),
            };
            let generated = s.http_preview_source().map(|(request, variables)| {
                let resolution_url =
                    scripta_core::interpolate_http_variables(&request.url, &variables);
                let cookie_scope = s.root.to_string_lossy().into_owned();
                let automatic_cookie =
                    scripta_core::http_cookie_header_for_url(&cookie_scope, &resolution_url);
                let automatic_cookie = if automatic_cookie.is_empty() {
                    None
                } else {
                    Some(automatic_cookie.as_str())
                };
                let variables = if s.http.preview_interpolate {
                    variables
                } else {
                    BTreeMap::new()
                };
                match format.as_str() {
                    "curl" => scripta_core::build_http_curl_preview(
                        &request,
                        &variables,
                        automatic_cookie,
                    ),
                    "fetch" => scripta_core::build_http_fetch_preview(
                        &request,
                        &variables,
                        automatic_cookie,
                    ),
                    "axios" => scripta_core::build_http_axios_preview(
                        &request,
                        &variables,
                        automatic_cookie,
                    ),
                    _ => {
                        scripta_core::build_http_raw_preview(&request, &variables, automatic_cookie)
                    }
                }
            });
            let (content, error) = match generated {
                Some(Ok(content)) => (content, String::new()),
                Some(Err(error)) => (String::new(), error),
                None => (String::new(), "Select a request".into()),
            };
            let mut format_row = row()
                .key("http-preview-formats")
                .h(32.0)
                .px(8.0)
                .center_y()
                .gap(4.0)
                .fill(MC.list);
            // upstream's PreviewFormatSelect: a dropdown showing the active
            // format with a chevron, opening the language menu
            let current_format = format.to_string();
            let menu_format = current_format.clone();
            format_row = format_row.child(
                row()
                    .key("http-preview-format-select")
                    .role("button")
                    .label("Preview format")
                    .focusable(true)
                    .h(24.0)
                    .px(8.0)
                    .center()
                    .gap(4.0)
                    .radius(4.0)
                    .fill(MC.editor)
                    .hover(MC.hover)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        let active = menu_format.clone();
                        let mut menu = PopupMenu::new();
                        for candidate in ["http", "curl", "fetch", "axios"] {
                            menu = menu.item(
                                PopupItem::new(format!("preview-format-{candidate}"), candidate)
                                    .checked(active == candidate),
                            );
                        }
                        tx.popup_menu(
                            menu,
                            rune::PointerPress { x: s.sidebar_width + 140.0, y: 460.0 },
                            |s: &mut State, picked, _: &mut Tx| {
                                if let Some(format) = picked
                                    .as_deref()
                                    .and_then(|picked| picked.strip_prefix("preview-format-"))
                                    .map(str::to_string)
                                {
                                    s.update_preferences(move |preferences| {
                                        preferences.http_preview_format = format.clone().into();
                                    });
                                }
                            },
                        );
                    })
                    .child(text(current_format).font(type_::LABEL).color(MC.text_strong))
                    .child(icon(&icons::CHEVRON_DOWN, 10.0).color(MC.muted)),
            );
            format_row = format_row.child(
                row()
                    .key("http-preview-interpolate")
                    .role("button")
                    .label("Toggle variable interpolation")
                    .focusable(true)
                    .h(24.0)
                    .px(7.0)
                    .center()
                    .radius(4.0)
                    .fill(if s.http.preview_interpolate {
                        MC.editor
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(MC.hover)
                    .on_press(|s: &mut State, _: &mut Tx| {
                        s.http.preview_interpolate = !s.http.preview_interpolate;
                    })
                    .child(
                        text(if s.http.preview_interpolate {
                            "☑"
                        } else {
                            "☐"
                        })
                        .font(type_::LABEL)
                        .color(MC.text),
                    )
                    .child(text("variables").font(type_::LABEL).color(MC.muted)),
            );
            let copy_content = content.clone();
            format_row = format_row.child(
                row()
                    .key("http-preview-copy")
                    .role("button")
                    .label("Copy request preview")
                    .focusable(true)
                    .h(24.0)
                    .px(8.0)
                    .center()
                    .radius(4.0)
                    .fill(MC.hover)
                    .hover(MC.selected)
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        if copy_content.is_empty() {
                            s.status = "No request preview to copy".into();
                        } else {
                            s.toast(ToastKind::Success, "Copied to clipboard");
                            tx.copy(copy_content.clone());
                            s.status = "Request preview copied".into();
                        }
                    })
                    .child(text("Copy").font(type_::LABEL).color(MC.text)),
            );
            let body: El = if error.is_empty() {
                col()
                    .key("http-request-preview-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(
                        col()
                            .key("http-request-preview-markdown")
                            .w_full()
                            .px(12.0)
                            .py(10.0)
                            .child(
                                Markdown::new(format!(
                                    "```{}
{}
```",
                                    match format.as_str() {
                                        "curl" => "bash",
                                        "fetch" | "axios" => "javascript",
                                        _ => "http",
                                    },
                                    content
                                ))
                                .selectable(true)
                                .wrap_code(s.preferences.preferences().http_wrap_lines)
                                .build(&KIT),
                            ),
                    )
                    .into()
            } else {
                col()
                    .key("http-request-preview-error")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(text(error).font(type_::BODY).color(MC.muted))
                    .into()
            };
            col()
                .key("http-request-preview")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(format_row)
                .child(body)
                .into()
        }
        HttpResponseTab::Response => {
            if is_websocket {
                http_websocket_panel(s)
            } else if let Some(response) = &s.http.response {
                let (runtime_total, _, assertion_total, assertion_passed) =
                    http_response_result_counts(s);
                let has_runtime_results = runtime_total > 0;
                let section = if s.http.response_section == HttpResponseSection::Tests
                    && !has_runtime_results
                {
                    HttpResponseSection::Body
                } else {
                    s.http.response_section
                };
                let mut section_tabs = row()
                    .key("http-response-section-tabs")
                    .h(31.0)
                    .px(8.0)
                    .center_y()
                    .gap(4.0)
                    .fill(MC.list);
                if has_runtime_results {
                    let label = if assertion_total > 0 {
                        format!("Test Results ({assertion_passed}/{assertion_total})")
                    } else {
                        "Extraction Results".into()
                    };
                    section_tabs = section_tabs.child(http_response_section_button(
                        "http-response-section-tests".into(),
                        label,
                        HttpResponseSection::Tests,
                        section == HttpResponseSection::Tests,
                    ));
                }
                section_tabs = section_tabs
                    .child(http_response_section_button(
                        "http-response-section-body".into(),
                        "Body".into(),
                        HttpResponseSection::Body,
                        section == HttpResponseSection::Body,
                    ))
                    .child(http_response_section_button(
                        "http-response-section-headers".into(),
                        format!("Headers {}", response.headers.len()),
                        HttpResponseSection::Headers,
                        section == HttpResponseSection::Headers,
                    ))
                    .child(spacer());
                let copy_text = match section {
                    HttpResponseSection::Body if response.body_kind != "binary" => {
                        response.body.clone()
                    }
                    HttpResponseSection::Headers => response
                        .headers
                        .iter()
                        .map(|header| format!("{}: {}", header.key, header.value))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => String::new(),
                };
                if !copy_text.is_empty() {
                    let copied = copy_text.clone();
                    section_tabs = section_tabs.child(
                        row()
                            .key("http-response-copy")
                            .role("button")
                            .label("Copy response section")
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                s.toast(ToastKind::Success, "Copied to clipboard");
                                tx.copy(copied.clone());
                                s.status = "Response copied".into();
                            })
                            .child(text("Copy").font(type_::LABEL).color(MC.text)),
                    );
                }
                let content: El = match section {
                    HttpResponseSection::Tests => http_response_tests_view(s),
                    HttpResponseSection::Body => http_response_body_view(s, response),
                    HttpResponseSection::Headers => http_response_headers_view(response),
                };
                let mut panel = col()
                    .key("http-response-panel")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .child(section_tabs)
                    .child(content);
                if let Some(error) = &response.error {
                    panel = panel.child(
                        row()
                            .key("http-response-error")
                            .min_h(27.0)
                            .px(10.0)
                            .center_y()
                            .fill(rgb(82, 42, 42))
                            .child(
                                text(format!("Response error: {error}"))
                                    .font(type_::LABEL)
                                    .color(rgb(235, 145, 145))
                                    .wrap(),
                            ),
                    );
                }
                panel.into()
            } else {
                col()
                    .key("http-response-empty")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .center()
                    .child(
                        text("Send a request to see the response")
                            .font(type_::BODY)
                            .color(MC.muted),
                    )
                    .into()
            }
        }
        HttpResponseTab::Cookies => {
            let mut rows = col().key("http-cookie-rows").w_full().gap(1.0);
            let cookies = s
                .http.response
                .as_ref()
                .map(|response| {
                    response
                        .headers
                        .iter()
                        .filter(|header| header.key.eq_ignore_ascii_case("set-cookie"))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if cookies.is_empty() {
                rows = rows.child(
                    row()
                        .key("http-cookies-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(
                            text("No response cookies")
                                .font(type_::BODY)
                                .color(MC.faint),
                        ),
                );
            }
            for (index, header) in cookies.iter().enumerate() {
                let mut parts = header.value.split(';').map(str::trim);
                let pair = parts.next().unwrap_or_default();
                let (name, value) = pair
                    .split_once('=')
                    .map_or((pair, ""), |(name, value)| (name, value));
                let attributes = parts.collect::<Vec<_>>().join(" · ");
                rows = rows.child(
                    col()
                        .key(format!("response-cookie-{index}"))
                        .w_full()
                        .px(10.0)
                        .py(6.0)
                        .gap(2.0)
                        .child(
                            row()
                                .h(22.0)
                                .center_y()
                                .gap(8.0)
                                .child(
                                    text(name.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.text)
                                        .w(170.0)
                                        .truncate(),
                                )
                                .child(
                                    text(value.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.muted)
                                        .grow(1.0)
                                        .truncate(),
                                ),
                        )
                        .child(
                            text(attributes)
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                );
            }
            let cookie_scope = s.root.to_string_lossy().into_owned();
            let jar_records = scripta_core::list_http_cookie_records(&cookie_scope);
            let clear_scope = cookie_scope.clone();
            rows = rows.child(
                row()
                    .key("http-cookie-jar-header")
                    .h(34.0)
                    .px(10.0)
                    .center_y()
                    .gap(8.0)
                    .child(
                        text(format!("Cookie jar · {} stored", jar_records.len()))
                            .font(type_::LABEL)
                            .color(MC.text)
                            .grow(1.0),
                    )
                    .child(
                        row()
                            .key("http-cookie-jar-clear")
                            .role("button")
                            .label("Clear cookie jar")
                            .focusable(true)
                            .h(23.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, _: &mut Tx| {
                                if scripta_core::clear_http_cookies(&clear_scope) {
                                    s.status = "Cookie jar cleared".into();
                                } else {
                                    s.status = "Cookie jar is not initialized".into();
                                }
                            })
                            .child(text("Clear").font(type_::LABEL).color(MC.text)),
                    ),
            );
            if jar_records.is_empty() {
                rows = rows.child(
                    row()
                        .key("http-cookie-jar-empty")
                        .h(28.0)
                        .px(10.0)
                        .center_y()
                        .child(text("No stored cookies").font(type_::BODY).color(MC.faint)),
                );
            }
            for (index, record) in jar_records.iter().enumerate() {
                let mut parts = record.cookie.split(';').map(str::trim);
                let pair = parts.next().unwrap_or_default();
                let (name, value) = pair
                    .split_once('=')
                    .map_or((pair, ""), |(name, value)| (name, value));
                let host = record
                    .url
                    .strip_prefix("https://")
                    .or_else(|| record.url.strip_prefix("http://"))
                    .unwrap_or(&record.url)
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .to_string();
                let attributes = parts.collect::<Vec<_>>().join(" · ");
                let delete_scope = cookie_scope.clone();
                rows = rows.child(
                    col()
                        .key(format!("cookie-jar-record-{index}"))
                        .w_full()
                        .px(10.0)
                        .py(5.0)
                        .gap(2.0)
                        .child(
                            row()
                                .h(22.0)
                                .center_y()
                                .gap(8.0)
                                .child(
                                    text(name.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.text)
                                        .w(150.0)
                                        .truncate(),
                                )
                                .child(
                                    text(value.to_string())
                                        .font(type_::BODY.mono())
                                        .color(MC.muted)
                                        .grow(1.0)
                                        .truncate(),
                                )
                                .child(
                                    row()
                                        .key(format!("cookie-jar-delete-{index}"))
                                        .role("button")
                                        .label("Delete stored cookie")
                                        .focusable(true)
                                        .w(24.0)
                                        .h(22.0)
                                        .center()
                                        .radius(4.0)
                                        .fill(MC.hover)
                                        .hover(MC.selected)
                                        .on_press(move |s: &mut State, _: &mut Tx| {
                                            if scripta_core::delete_http_cookie_record(
                                                &delete_scope,
                                                index,
                                            ) {
                                                s.status = "Stored cookie deleted".into();
                                            } else {
                                                s.status = "Stored cookie was not found".into();
                                            }
                                        })
                                        .child(text("×").font(type_::LABEL).color(MC.text)),
                                ),
                        )
                        .child(
                            text(format!("{host} · {attributes}"))
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                );
            }
            col()
                .key("http-cookies-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
        HttpResponseTab::Events => {
            let state = s.http.sse.clone();
            let mut panel = col().key("http-sse-events").w_full().h_full();
            if let Some(state) = state {
                let done = state.done.load(std::sync::atomic::Ordering::Relaxed);
                let stopped = state.stopped.load(std::sync::atomic::Ordering::Relaxed);
                let total = state
                    .total_events
                    .load(std::sync::atomic::Ordering::Relaxed);
                let dropped = state
                    .dropped_events
                    .load(std::sync::atomic::Ordering::Relaxed);
                let status_label = if stopped {
                    "Stopped"
                } else if done {
                    "Complete"
                } else {
                    "Streaming"
                };
                let mut toolbar = row()
                    .key("http-sse-toolbar")
                    .h(30.0)
                    .px(8.0)
                    .center_y()
                    .gap(8.0)
                    .fill(MC.list)
                    .child(
                        text(format!("{status_label} · {total} events"))
                            .font(type_::LABEL)
                            .color(if done { MC.faint } else { MC.accent }),
                    );
                if dropped > 0 {
                    toolbar = toolbar.child(
                        text(format!("{dropped} dropped"))
                            .font(type_::LABEL)
                            .color(rgb(215, 91, 91)),
                    );
                }
                toolbar = toolbar.child(spacer());
                if !done {
                    toolbar = toolbar.child(
                        row()
                            .key("http-sse-stop")
                            .role("button")
                            .label("Stop stream")
                            .focusable(true)
                            .h(22.0)
                            .px(8.0)
                            .center_y()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, _: &mut Tx| {
                                if let Some(state) = &s.http.sse {
                                    state
                                        .cancel
                                        .store(true, std::sync::atomic::Ordering::Relaxed);
                                }
                            })
                            .child(text("Stop stream").font(type_::LABEL).color(MC.text)),
                    );
                }
                toolbar = toolbar.child(
                    row()
                        .key("http-sse-format-toggle")
                        .role("button")
                        .label("Toggle JSON formatting")
                        .focusable(true)
                        .h(22.0)
                        .px(8.0)
                        .center_y()
                        .radius(4.0)
                        .fill(if s.http.sse_format_json {
                            MC.selected
                        } else {
                            MC.hover
                        })
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.http.sse_format_json = !s.http.sse_format_json;
                        })
                        .child(text("JSON").font(type_::LABEL).color(MC.text)),
                );
                panel = panel.child(toolbar);
                let events = state
                    .events
                    .lock()
                    .map(|events| events.clone())
                    .unwrap_or_default();
                let format_json = s.http.sse_format_json;
                let mut list = col().key("http-sse-event-list").w_full().gap(1.0);
                if events.is_empty() {
                    list = list.child(
                        row()
                            .key("http-sse-empty")
                            .h(32.0)
                            .px(10.0)
                            .center_y()
                            .child(
                                text("Waiting for events…")
                                    .font(type_::BODY)
                                    .color(MC.faint),
                            ),
                    );
                }
                for event in events {
                    let seconds = event.time / 1000 % 86400;
                    let stamp = format!(
                        "{:02}:{:02}:{:02}.{:03}",
                        seconds / 3600,
                        seconds / 60 % 60,
                        seconds % 60,
                        event.time % 1000
                    );
                    let mut meta = format!("#{} {}", event.index, event.event);
                    if let Some(id) = &event.id {
                        meta.push_str(&format!(" id:{id}"));
                    }
                    if let Some(retry) = event.retry {
                        meta.push_str(&format!(" retry:{retry}"));
                    }
                    meta.push_str(&format!(" · {stamp} · {} B", event.size_bytes));
                    let data = if format_json {
                        serde_json::from_str::<serde_json::Value>(&event.data)
                            .ok()
                            .and_then(|value| serde_json::to_string_pretty(&value).ok())
                            .unwrap_or_else(|| event.data.clone())
                    } else {
                        event.data.clone()
                    };
                    list = list.child(
                        col()
                            .key(format!("sse-event-{}", event.index))
                            .w_full()
                            .px(10.0)
                            .py(4.0)
                            .gap(2.0)
                            .child(text(meta).font(type_::LABEL).color(MC.faint))
                            .child(
                                text(data)
                                    .font(type_::BODY.mono())
                                    .color(MC.text)
                                    .selectable(true),
                            ),
                    );
                }
                let scroll_spec = if s.http.sse_auto_scroll {
                    ScrollSpec::stick_bottom()
                } else {
                    ScrollSpec::default()
                };
                panel = panel.child(
                    col()
                        .key("http-sse-scroll")
                        .w_full()
                        .h_full()
                        .scroll(scroll_spec)
                        .child(list),
                );
            } else {
                panel = panel.child(
                    row()
                        .key("http-sse-none")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(text("No stream").font(type_::BODY).color(MC.faint)),
                );
            }
            panel
        }
        HttpResponseTab::History => {
            let mut rows = col().key("http-history-rows").w_full().gap(1.0);
            let entries = s.service().with_http(|v| Ok(v.history_entries(id))).unwrap_or_default();
            if entries.is_empty() {
                rows = rows.child(
                    row()
                        .key("http-history-empty")
                        .h(32.0)
                        .px(10.0)
                        .center_y()
                        .child(text("No history yet").font(type_::BODY).color(MC.faint)),
                );
            }
            for entry in entries.iter().take(50).cloned() {
                let restore_entry = entry.clone();
                rows = rows.child(
                    row()
                        .key(format!("http-history-{}", entry.id))
                        .role("button")
                        .label("Open history snapshot")
                        .focusable(true)
                        .h(29.0)
                        .px(10.0)
                        .center_y()
                        .gap(8.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.open_http_history_entry(id, restore_entry.clone())
                        })
                        .child(
                            text(entry.method.clone())
                                .font(type_::LABEL)
                                .color(http_method_color(&entry.method))
                                .w(48.0),
                        )
                        .child(
                            text(entry.url.clone())
                                .font(type_::BODY.mono())
                                .color(MC.text)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(
                            text(
                                entry
                                    .status
                                    .map_or_else(|| "error".into(), |status| status.to_string()),
                            )
                            .font(type_::LABEL)
                            .color(
                                if entry.status.is_some_and(|status| status < 400) {
                                    rgb(78, 178, 112)
                                } else {
                                    rgb(215, 91, 91)
                                },
                            ),
                        )
                        .child(
                            text(format!("{} ms", entry.duration_ms))
                                .font(type_::LABEL)
                                .color(MC.faint),
                        ),
                );
            }
            col()
                .key("http-history-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows)
                .into()
        }
    };

    col()
        .key("http-detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child({
            let mut name_row = row()
                .key("http-name-row")
                .h(38.0)
                .px(12.0)
                .center_y()
                .gap(2.0);
            // upstream shows the navigation-history chevrons in the editor
            // header only once history exists to traverse
            if s.nav_can_back() || s.nav_can_forward() {
                for (key, chevron, enabled, delta, tip) in [
                    ("http-nav-back", &icons::CHEVRON_LEFT, s.nav_can_back(), -1isize, "Back"),
                    ("http-nav-forward", &icons::CHEVRON_RIGHT, s.nav_can_forward(), 1isize, "Forward"),
                ] {
                    name_row = name_row.child(
                        row()
                            .key(key)
                            .role("button")
                            .label(tip)
                            .focusable(true)
                            .h(22.0)
                            .w(22.0)
                            .center()
                            .radius(4.0)
                            .fill(Color::TRANSPARENT)
                            .hover(if enabled { MC.hover } else { Color::TRANSPARENT })
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                if enabled {
                                    s.nav_go(delta, tx);
                                }
                            })
                            .child(
                                icon(chevron, 12.0)
                                    .color(if enabled { MC.muted } else { MC.faint.alpha(0.5) }),
                            ),
                    );
                }
            }
            name_row.child(
                    text_input(&s.http.name_edit, type_::BODY)
                        .key("http-name-editor")
                        .label("Request name")
                        .placeholder("Request name", MC.faint)
                        .single_line()
                        .color(MC.text_strong)
                        .caret(MC.text_strong, MC.accent.alpha(0.25))
                        .grow(1.0)
                        .min_w(0.0)
                        .h(30.0)
                        .px(2.0)
                        .on_edit(|s: &mut State| &mut s.http.name_edit)
                        .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
            )
        })
        .child(divider_horizontal("http-name-divider"))
        .child(header)
        .child(divider_horizontal("http-header-divider"))
        .child(tabs)
        .child(divider_horizontal("http-tabs-divider"))
        .child(editor_content)
        .child(divider_horizontal("http-response-divider"))
        .child(response_tabs)
        .child(response_body)
}

fn http_collection_tab_strip(s: &State) -> El {
    // upstream CollectionEditor tabs with row counts: headers, variables plus
    // extractions, and assertions carry their entry counts
    let config = s
        .http.selected_folder
        .and_then(|id| s.http.snap.folders().iter().find(|folder| folder.id == id))
        .and_then(|folder| folder.collection_config.clone())
        .and_then(|value| serde_yaml::from_value::<scripta_core::HttpCollectionConfig>(value).ok());
    let _ = config;
    let header_count = s.http.header_key_edits.len();
    let vars_count = s.http.param_key_edits.len() + s.http.extraction_name_edits.len();
    let tests_count = s.http.assertion_name_edits.len();
    let tabs: [(&str, usize, usize); 6] = [
        ("Overview", 0, 0),
        ("Headers", 1, header_count),
        ("Auth", 2, 0),
        ("Vars", 3, vars_count),
        ("Script", 4, 0),
        ("Tests", 5, tests_count),
    ];
    let mut strip = row()
        .key("http-collection-tabs")
        .h(33.0)
        .px(8.0)
        .center_y()
        .gap(4.0)
        .fill(MC.list);
    for (label, index, count) in tabs {
        let active = s.http.collection_tab == index;
        strip = strip.child(
            row()
                .key(format!("http-collection-tab-{index}"))
                .role("button")
                .label(format!("{label} tab"))
                .focusable(true)
                .h(24.0)
                .px(9.0)
                .center()
                .gap(5.0)
                .radius(4.0)
                .fill(if active {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.http.collection_tab = index)
                .child(text(label).font(type_::LABEL).color(if active {
                    MC.text_strong
                } else {
                    MC.faint
                }))
                .child(if count > 0 {
                    text(count.to_string())
                        .font(type_::LABEL)
                        .color(if active { MC.accent } else { MC.muted })
                        .into()
                } else {
                    row()
                        .key(format!("http-collection-tab-{index}-empty"))
                        .w(0.0)
                        .h(0.0)
                        .into()
                }),
        );
    }
    strip.into()
}

fn http_collection_tab_content(s: &State) -> El {
    match s.http.collection_tab {
        1 => http_editable_key_value_rows(s, HttpTableKind::Headers),
        2 => http_auth_editor_panel(s),
        3 => col()
            .key("http-collection-vars")
            .w_full()
            .gap(8.0)
            .child(
                text("Variables")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(18.0)
                    .px(8.0),
            )
            .child(http_editable_key_value_rows(s, HttpTableKind::Params))
            .child(
                text("Runtime variable extraction")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(18.0)
                    .px(8.0),
            )
            .child(http_extraction_editor_rows(s))
            .into(),
        4 => col()
            .key("http-collection-scripts")
            .w_full()
            .px(10.0)
            .py(6.0)
            .gap(8.0)
            .child(
                text("Pre-request")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(18.0),
            )
            .child(
                text_input(&s.http.pre_script_edit, type_::BODY.mono().lh(16.0))
                    .key("http-collection-pre-script-editor")
                    .label("Collection pre-request script")
                    .placeholder("mc.variables.set('token', 'value');", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(110.0)
                    .px(8.0)
                    .py(6.0)
                    .fill(MC.editor)
                    .border(1.0, MC.border)
                    .radius(5.0)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.http.pre_script_edit)
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
            )
            .child(
                text("Post-response")
                    .font(type_::LABEL)
                    .color(MC.faint)
                    .h(18.0),
            )
            .child(
                text_input(&s.http.post_script_edit, type_::BODY.mono().lh(16.0))
                    .key("http-collection-post-script-editor")
                    .label("Collection post-response script")
                    .placeholder("mc.test('status ok', () => ...);", MC.faint)
                    .color(MC.text)
                    .caret(MC.text_strong, MC.accent.alpha(0.25))
                    .w_full()
                    .h(110.0)
                    .px(8.0)
                    .py(6.0)
                    .fill(MC.editor)
                    .border(1.0, MC.border)
                    .radius(5.0)
                    .return_inserts_newline(true)
                    .on_edit(|s: &mut State| &mut s.http.post_script_edit)
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.mark_http_dirty(tx)),
            )
            .into(),
        5 => col()
            .key("http-collection-tests")
            .w_full()
            .py(4.0)
            .child(http_assertion_editor_rows(s))
            .into(),
        _ => col().key("http-collection-tab-none").into(),
    }
}

fn http_collection_panel(s: &State) -> El {
    let Some(folder_id) = s.http.selected_folder else {
        return col().key("http-collection-empty").into();
    };
    let folder = s
        .http.snap
        .folders()
        .iter()
        .find(|folder| folder.id == folder_id);
    let Some(folder) = folder else {
        return col().key("http-collection-missing").into();
    };
    let mut folder_ids = vec![folder_id];
    let mut cursor = 0;
    while cursor < folder_ids.len() {
        let parent = folder_ids[cursor];
        cursor += 1;
        folder_ids.extend(
            s.http.snap
                .folders()
                .iter()
                .filter(|folder| folder.parent_id == Some(parent))
                .map(|folder| folder.id),
        );
    }
    let request_count = s
        .http.snap
        .requests()
        .iter()
        .filter(|request| {
            request.is_deleted == 0 && request.folder_id.is_some_and(|id| folder_ids.contains(&id))
        })
        .count();
    let folder_count = folder_ids.len().saturating_sub(1);
    let method_counts = s
        .http.snap
        .requests()
        .iter()
        .filter(|request| {
            request.is_deleted == 0 && request.folder_id.is_some_and(|id| folder_ids.contains(&id))
        })
        .fold(BTreeMap::<String, usize>::new(), |mut counts, request| {
            *counts.entry(request.method.clone()).or_insert(0) += 1;
            counts
        });
    let methods = method_counts
        .iter()
        .map(|(method, count)| format!("{method} {count}"))
        .collect::<Vec<_>>()
        .join("  ");
    let scripts_present = s
        .http_collection_scripts(folder_id)
        .is_some_and(|(_, (pre, post))| !pre.trim().is_empty() || !post.trim().is_empty());
    let scripts_trusted = scripts_present && s.http_collection_scripts_are_trusted(folder_id);
    let runner_section: El = if s.http.runner_prepared.is_empty()
        && s.http.runner_results.is_empty()
    {
        col().key("http-runner-empty").into()
    } else {
        let running = s.http.runner_receiver.is_some();
        let ready =
            !s.http.runner_prepared.is_empty() && !running && s.http.runner_results.is_empty();
        let passed = s
            .http.runner_results
            .iter()
            .filter(|result| !http_runner_result_failed(result))
            .count();
        let failed = s.http.runner_results.len().saturating_sub(passed);
        let mut rows = col().key("http-runner-rows").w_full().gap(2.0);
        for (index, request) in s.http.runner_prepared.iter().enumerate() {
            let id = request.id;
            let result = s.http.runner_results.iter().find(|result| result.id == id);
            let result_failed = result.map(http_runner_result_failed).unwrap_or(false);
            let running_step = running && result.is_none() && s.http.runner_results.len() == index;
            let state_label = if result.is_some() {
                if result_failed { "failed" } else { "passed" }
            } else if running_step {
                "running"
            } else {
                "pending"
            };
            let method = request.method.clone();
            let folder_path = s.http_folder_path(request.folder_id);
            let step_count = s.http.runner_prepared.len();
            let mut head = row()
                .key(format!("http-runner-step-{id}"))
                .w_full()
                .min_h(31.0)
                .px(8.0)
                .center_y()
                .gap(7.0)
                .radius(4.0)
                .fill(if result_failed {
                    rgb(82, 42, 42)
                } else {
                    MC.list
                });
            if ready {
                head = head.on_drag(move |s: &mut State, d: &mut rune::Drag, _: &mut Tx| {
                    match d.phase {
                        Phase::Down => d.data = index as f32,
                        Phase::Move => {
                            d.data = (index as f32 + d.dy / 32.0)
                                .round()
                                .clamp(0.0, step_count.saturating_sub(1) as f32);
                        }
                        Phase::Up if !d.cancelled() => {
                            s.reorder_http_runner_step(id, d.data as usize);
                        }
                        Phase::Up => {}
                    }
                });
            }
            head = head
                .child(
                    text(if running_step {
                        "…"
                    } else if result.is_some() {
                        if result_failed { "✕" } else { "✓" }
                    } else {
                        "○"
                    })
                    .font(type_::LABEL)
                    .color(if result_failed {
                        MC.danger
                    } else if result.is_some() {
                        MC.success
                    } else {
                        MC.faint
                    })
                    .w(16.0),
                )
                .child(
                    text((index + 1).to_string())
                        .font(type_::LABEL)
                        .color(MC.faint)
                        .w(20.0),
                )
                .child(
                    text(method)
                        .font(type_::LABEL.mono())
                        .color(http_method_color(&request.method))
                        .w(48.0),
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            text(request.name.clone())
                                .font(type_::LABEL)
                                .color(MC.text)
                                .truncate(),
                        )
                        .child(
                            text(folder_path)
                                .font(type_::LABEL)
                                .color(MC.faint)
                                .truncate(),
                        ),
                )
                .child(
                    text(if let Some(result) = result {
                        let base = format!(
                            "{} · {}ms",
                            result.response.status.unwrap_or(0),
                            result.duration_ms
                        );
                        if result.request.body_type == "graphql" {
                            format!(
                                "{base} · graphql {}",
                                scripta_core::graphql_response_state(
                                    &result.response.body,
                                    result.response.truncated,
                                )
                            )
                        } else {
                            base
                        }
                    } else {
                        state_label.into()
                    })
                    .font(type_::LABEL)
                    .color(if result_failed { MC.danger } else { MC.faint }),
                );
            let mut item = col()
                .key(format!("http-runner-result-{id}"))
                .w_full()
                .child(head);
            if let Some(result) = result {
                if let Some(error) = &result.response.error {
                    item = item.child(
                        text(format!("transport: {error}"))
                            .key(format!("http-runner-error-{id}"))
                            .font(type_::LABEL)
                            .color(MC.danger)
                            .px(72.0),
                    );
                }
                for (script_index, (phase, execution)) in result.script_runs.iter().enumerate() {
                    let mut line = format!("{phase}: ");
                    if let Some(error) = &execution.error {
                        line.push_str(error);
                    } else {
                        line.push_str(&format!(
                            "{} tests, {} variable writes",
                            execution.tests.len(),
                            execution.variables.len()
                        ));
                    }
                    for test in &execution.tests {
                        line.push_str(&format!(
                            " · {} {}",
                            if test.ok { "✓" } else { "×" },
                            test.name
                        ));
                    }
                    item = item.child(
                        text(line)
                            .key(format!("http-runner-script-{}-{script_index}", result.id))
                            .font(type_::LABEL)
                            .color(
                                if execution.error.is_some()
                                    || execution.tests.iter().any(|test| !test.ok)
                                {
                                    MC.danger
                                } else {
                                    MC.faint
                                },
                            )
                            .px(72.0),
                    );
                }
                for (check_index, check) in result
                    .evaluation
                    .assertions
                    .iter()
                    .chain(result.evaluation.extractions.iter())
                    .enumerate()
                {
                    item = item.child(
                        row()
                            .key(format!("http-runner-check-{}-{check_index}", result.id))
                            .w_full()
                            .h(20.0)
                            .px(72.0)
                            .center_y()
                            .gap(6.0)
                            .child(
                                text(if check.ok { "✓" } else { "×" })
                                    .font(type_::LABEL)
                                    .color(if check.ok { MC.success } else { MC.danger }),
                            )
                            .child(
                                text(check.name.clone())
                                    .font(type_::LABEL)
                                    .color(MC.text)
                                    .grow(1.0)
                                    .truncate(),
                            )
                            .child(
                                text(check.error_code.clone().unwrap_or_else(|| "pass".into()))
                                    .font(type_::LABEL)
                                    .color(if check.ok { MC.faint } else { MC.danger }),
                            ),
                    );
                }
            }
            rows = rows.child(item);
        }
        let controls: El = if ready {
            row()
                .key("start-http-collection")
                .role("button")
                .label("Start collection run")
                .focusable(true)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(MC.accent)
                .hover(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| s.run_http_collection())
                .child(
                    text(format!("Start {} requests", s.http.runner_prepared.len()))
                        .font(type_::LABEL)
                        .color(rgb(20, 24, 28)),
                )
                .into()
        } else if !running {
            row()
                .key("prepare-http-collection-again")
                .role("button")
                .label("Prepare a new collection run")
                .focusable(true)
                .h(28.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(MC.hover)
                .hover(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| s.prepare_http_collection())
                .child(text("New run").font(type_::LABEL).color(MC.text))
                .into()
        } else {
            row()
                .key("http-runner-running-note")
                .h(24.0)
                .center_y()
                .child(
                    text("Close is disabled in massCode while a run is active; cancellation stops after the in-flight request")
                        .font(type_::LABEL)
                        .color(MC.faint),
                )
                .into()
        };
        col()
            .key("http-runner-section")
            .w_full()
            .gap(6.0)
            .child(
                row()
                    .h(26.0)
                    .center_y()
                    .gap(8.0)
                    .child(
                        text("Collection runner")
                            .font(type_::BODY)
                            .color(MC.text_strong),
                    )
                    .child(
                        text(format!(
                            "{}/{} · {passed} passed · {failed} failed",
                            s.http.runner_results.len(),
                            s.http.runner_prepared.len().max(s.http.runner_total)
                        ))
                        .font(type_::LABEL)
                        .color(MC.faint),
                    ),
            )
            .child(
                text(if ready {
                    "Drag rows to reorder the prepared snapshot before starting"
                } else {
                    "Prepared request snapshot"
                })
                .font(type_::LABEL)
                .color(MC.faint),
            )
            .child(rows)
            .child(controls)
            .into()
    };
    col()
        .key("http-collection-panel")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(
            row()
                .key("http-collection-header")
                .h(39.0)
                .px(10.0)
                .center_y()
                .gap(7.0)
                .child(icon(&icons::FOLDER, 14.0).color(MC.muted))
                .child(
                    text(folder.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .truncate(),
                )
                .child(small_icon_button(
                    "run-http-collection".into(),
                    &icons::SEND,
                    "Prepare collection requests",
                    |s: &mut State, _: &mut Tx| s.prepare_http_collection(),
                ))
                .child(small_icon_button(
                    "cancel-http-collection".into(),
                    &icons::X,
                    "Cancel collection run",
                    |s: &mut State, _: &mut Tx| s.cancel_http_collection(),
                ))
                .child(
                    row()
                        .key("http-collection-script-trust")
                        .role("button")
                        .label("Toggle collection script trust")
                        .focusable(true)
                        .h(23.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(if scripts_trusted {
                            MC.success.alpha(0.18)
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.toggle_http_collection_script_trust()
                        })
                        .child(
                            text(if !scripts_present {
                                "No scripts"
                            } else if scripts_trusted {
                                "Scripts trusted"
                            } else {
                                "Trust scripts"
                            })
                            .font(type_::LABEL)
                            .color(if scripts_trusted {
                                MC.success
                            } else {
                                MC.muted
                            }),
                        ),
                )
                .child(
                    text(if s.http.collection_dirty {
                        "Saving…"
                    } else {
                        "Saved"
                    })
                    .font(type_::LABEL)
                    .color(if s.http.collection_dirty {
                        MC.accent
                    } else {
                        MC.success
                    }),
                ),
        )
        .child(divider_horizontal("http-collection-header-divider"))
        .child(http_collection_tab_strip(s))
        .child(
            col()
                .key("http-collection-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(if s.http.collection_tab == 0 {
                    col()
                        .key("http-collection-content")
                        .w_full()
                        .px(14.0)
                        .py(12.0)
                        .gap(10.0)
                        .child(
                            row()
                                .key("http-collection-stats")
                                .h(82.0)
                                .gap(10.0)
                                .child(
                                    col()
                                        .key("http-collection-requests-card")
                                        .w(190.0)
                                        .h_full()
                                        .px(12.0)
                                        .py(9.0)
                                        .gap(5.0)
                                        .radius(6.0)
                                        .fill(MC.list)
                                        .border(1.0, MC.border)
                                        .child(text("Requests").font(type_::LABEL).color(MC.faint))
                                        .child(
                                            text(request_count.to_string())
                                                .font(type_::TITLE)
                                                .color(MC.text_strong),
                                        )
                                        .child(text(methods).font(type_::LABEL).color(MC.muted)),
                                )
                                .child(
                                    col()
                                        .key("http-collection-folders-card")
                                        .w(150.0)
                                        .h_full()
                                        .px(12.0)
                                        .py(9.0)
                                        .gap(5.0)
                                        .radius(6.0)
                                        .fill(MC.list)
                                        .border(1.0, MC.border)
                                        .child(text("Folders").font(type_::LABEL).color(MC.faint))
                                        .child(
                                            text(folder_count.to_string())
                                                .font(type_::TITLE)
                                                .color(MC.text_strong),
                                        )
                                        .child(text("nested").font(type_::LABEL).color(MC.muted)),
                                ),
                        )
                        .child(
                            row()
                                .key("toggle-http-runner-continue")
                                .role("button")
                                .label("Toggle continue on failure")
                                .focusable(true)
                                .h(24.0)
                                .px(7.0)
                                .center_y()
                                .gap(6.0)
                                .radius(4.0)
                                .fill(if s.http.runner_continue_on_failure {
                                    MC.selected
                                } else {
                                    Color::TRANSPARENT
                                })
                                .hover(MC.hover)
                                .on_press(|s: &mut State, _: &mut Tx| {
                                    s.http.runner_continue_on_failure =
                                        !s.http.runner_continue_on_failure;
                                })
                                .child(
                                    text(if s.http.runner_continue_on_failure {
                                        "☑"
                                    } else {
                                        "☐"
                                    })
                                    .font(type_::LABEL)
                                    .color(
                                        if s.http.runner_continue_on_failure {
                                            MC.accent
                                        } else {
                                            MC.faint
                                        },
                                    ),
                                )
                                .child(
                                    text("Continue collection run after a failed request")
                                        .font(type_::LABEL)
                                        .color(MC.text),
                                ),
                        )
                        .child(runner_section)
                        .child(
                            text("Documentation")
                                .font(type_::BODY)
                                .color(MC.text_strong),
                        )
                        .child(
                            text_input(&s.http.collection_doc_edit, type_::BODY.mono().lh(17.0))
                                .key("http-collection-doc-editor")
                                .label("Collection documentation")
                                .placeholder("Describe this collection with markdown", MC.faint)
                                .color(MC.text)
                                .caret(MC.text_strong, MC.accent.alpha(0.25))
                                .w_full()
                                .h(200.0)
                                .px(10.0)
                                .py(8.0)
                                .fill(MC.editor)
                                .border(1.0, MC.border)
                                .radius(5.0)
                                .return_inserts_newline(true)
                                .on_edit(|s: &mut State| &mut s.http.collection_doc_edit)
                                .on_input_change(|s: &mut State, tx: &mut Tx| {
                                    s.mark_http_collection_dirty(tx)
                                }),
                        )
                        .into()
                } else {
                    col()
                        .key("http-collection-tab-content")
                        .w_full()
                        .py(6.0)
                        .child(http_collection_tab_content(s))
                        .into()
                }),
        )
        .into()
}

fn http_devtools_panel(s: &State) -> El {
    let filter = s.http.console_filter.text.to_lowercase();
    let visible = console_entries()
        .into_iter()
        .filter(|entry| {
            filter.is_empty()
                || entry.message.to_lowercase().contains(&filter)
                || entry.details.to_lowercase().contains(&filter)
        })
        .collect::<Vec<_>>();
    let content: El = if s.http.devtools_tab == 1 {
        let terminal_lines = s
            .http.terminal
            .as_ref()
            .map(|session| {
                let mut lines = session
                    .parser
                    .screen()
                    .contents()
                    .lines()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                while lines.last().is_some_and(|line| line.trim().is_empty()) {
                    lines.pop();
                }
                if lines.is_empty() {
                    vec!["Terminal ready".to_owned()]
                } else {
                    // The visible tail scales with the dock height: the output
                    // area is the dock minus the resize handle, tabs, controls,
                    // and panel padding, at the mono line height.
                    let visible = (((s.http.devtools_height - 85.0) / 15.0) as usize).clamp(2, 30);
                    lines
                        .into_iter()
                        .rev()
                        .take(visible)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect::<Vec<_>>()
                }
            })
            .unwrap_or_else(|| vec!["Terminal starting…".to_owned()]);
        col()
            .key("http-terminal-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(8.0)
            .py(5.0)
            .gap(5.0)
            .child(
                col()
                    .key("http-terminal-output")
                    .role("textbox")
                    .label("Terminal output — type to send input")
                    .focusable(true)
                    .focus_on_press()
                    .selection_group(true)
                    .w_full()
                    .grow(1.0)
                    .px(7.0)
                    .py(5.0)
                    .radius(4.0)
                    .fill(rgb(15, 18, 22))
                    .on_wheel(|s: &mut State, ev: rune::WheelEvent, tx: &mut Tx| {
                        // xterm-style scrollback: the wheel moves the viewport
                        // through vt100's own scrollback, three lines per notch.
                        if let Some(session) = &mut s.http.terminal {
                            let screen = session.parser.screen_mut();
                            let pos = screen.scrollback();
                            let max = screen.scrollback_len();
                            let next = if ev.dy > 0.0 {
                                pos.saturating_add(3).min(max)
                            } else {
                                pos.saturating_sub(3)
                            };
                            screen.set_scrollback(next);
                            tx.live_only();
                        }
                        true
                    })
                    .on_key(|s: &mut State, ev: &KeyEvent, tx: &mut Tx| {
                        // Direct terminal input, upstream's xterm model: keystrokes
                        // land in the PTY as bytes while the terminal has focus.
                        // Exception: with an active text selection, ctrl+c is the
                        // framework's copy, not SIGINT (Windows Terminal semantics).
                        let copy_key = match &ev.key {
                            Key::Command(ch) => ch.eq_ignore_ascii_case(&'c'),
                            Key::Text(text) => text.eq_ignore_ascii_case("c"),
                            _ => false,
                        };
                        let is_plain_copy_key = copy_key && ev.mods.cmd && !ev.mods.shift;
                        if is_plain_copy_key && tx.text_selection().is_some() {
                            return false;
                        }
                        let Some(bytes) = terminal_key_bytes(ev) else {
                            return false;
                        };
                        s.start_http_terminal();
                        if let Some(session) = &mut s.http.terminal {
                            // xterm snaps the viewport to the live tail on input
                            session.parser.screen_mut().set_scrollback(0);
                            let write_result = session
                                .writer
                                .write_all(&bytes)
                                .and_then(|()| session.writer.flush());
                            if write_result.is_err() {
                                s.status = "Terminal write failed".into();
                            }
                        }
                        true
                    })
                    .children(
                        terminal_lines
                            .iter()
                            .enumerate()
                            .map(|(index, line)| {
                                text(if line.is_empty() {
                                    " ".into()
                                } else {
                                    line.clone()
                                })
                                .font(type_::LABEL.mono())
                                .color(rgb(205, 214, 224))
                                .selectable(true)
                                .key(format!("http-terminal-line-{index}"))
                                .into()
                            })
                            .collect::<Vec<El>>(),
                    ),
            )
            .child(
                row()
                    .key("http-terminal-controls")
                    .w_full()
                    .h(27.0)
                    .gap(6.0)
                    .center_y()
                    .child(
                        text_input(&s.http.terminal_input, type_::LABEL)
                            .key("http-terminal-input")
                            .label("Terminal command")
                            .single_line()
                            .color(MC.text)
                            .grow(1.0)
                            .h(22.0)
                            .px(6.0)
                            .fill(MC.list)
                            .radius(4.0)
                            .on_edit(|s: &mut State| &mut s.http.terminal_input)
                            .on_submit(|s: &mut State, _: &mut Tx| {
                                s.submit_http_terminal_command()
                            }),
                    )
                    .child(
                        row()
                            .key("http-terminal-interrupt")
                            .role("button")
                            .label("Interrupt terminal process")
                            .focusable(true)
                            .h(22.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(|s: &mut State, _: &mut Tx| s.interrupt_http_terminal())
                            .child(text("Ctrl-C").font(type_::LABEL).color(MC.faint)),
                    )
                    .child(
                        row()
                            .key("http-terminal-restart")
                            .role("button")
                            .label("Restart terminal")
                            .focusable(true)
                            .h(22.0)
                            .px(8.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.list)
                            .hover(MC.hover)
                            .on_press(|s: &mut State, _: &mut Tx| s.restart_http_terminal())
                            .child(text("Restart").font(type_::LABEL).color(MC.faint)),
                    ),
            )
            .into()
    } else {
        let mut rows = col().key("http-console-rows").w_full().gap(1.0);
        if visible.is_empty() {
            rows = rows.child(
                row()
                    .key("http-console-empty")
                    .h(30.0)
                    .px(10.0)
                    .center_y()
                    .child(text("No console entries").font(type_::BODY).color(MC.faint)),
            );
        }
        for entry in &visible {
            let id = entry.id;
            let expanded = s.http.console_selected == Some(id);
            let level_color = match entry.level.as_str() {
                "error" => MC.danger,
                "warn" => rgb(218, 165, 72),
                _ => MC.text,
            };
            let mut row_content = row()
                .key(format!("http-console-entry-{id}"))
                .role("button")
                .label("Toggle console entry details")
                .focusable(true)
                .w_full()
                .min_h(27.0)
                .px(9.0)
                .center_y()
                .gap(8.0)
                .fill(if expanded {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _: &mut Tx| {
                    s.http.console_selected = if s.http.console_selected == Some(id) {
                        None
                    } else {
                        Some(id)
                    };
                })
                .child(
                    text(entry.level.clone())
                        .font(type_::LABEL.mono())
                        .color(level_color)
                        .w(42.0),
                )
                .child(
                    text(entry.message.clone())
                        .font(type_::LABEL.mono())
                        .color(MC.text)
                        .grow(1.0)
                        .truncate(),
                );
            if entry.pending {
                row_content = row_content.child(
                    text("pending")
                        .font(type_::LABEL.mono())
                        .color(rgb(218, 165, 72)),
                );
            }
            if let Some(status) = entry.status {
                row_content = row_content.child(
                    text(status.to_string())
                        .font(type_::LABEL.mono())
                        .color(MC.faint),
                );
            }
            if let Some(duration) = entry.duration_ms {
                row_content = row_content.child(
                    text(format!("{duration} ms"))
                        .font(type_::LABEL.mono())
                        .color(MC.faint),
                );
            }
            let mut item = col()
                .key(format!("http-console-item-{id}"))
                .w_full()
                .child(row_content);
            if expanded {
                item = item.child(
                    text(entry.details.clone())
                        .key(format!("http-console-details-{id}"))
                        .font(type_::LABEL.mono())
                        .color(MC.muted)
                        .px(58.0)
                        .py(4.0),
                );
            }
            rows = rows.child(item);
        }
        let copied = visible
            .iter()
            .map(|entry| {
                format!(
                    "{{\"level\":\"{}\",\"kind\":\"{}\",\"message\":{}}}",
                    entry.level,
                    entry.kind,
                    serde_json::to_string(&entry.message).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        col()
            .key("http-console-panel")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(
                row()
                    .key("http-console-toolbar")
                    .h(30.0)
                    .px(7.0)
                    .center_y()
                    .gap(6.0)
                    .child(
                        text_input(&s.http.console_filter, type_::LABEL)
                            .key("http-console-filter")
                            .label("Filter HTTP console")
                            .placeholder("Filter", MC.faint)
                            .single_line()
                            .w(190.0)
                            .h(22.0)
                            .px(6.0)
                            .fill(MC.editor)
                            .color(MC.text)
                            .on_edit(|s: &mut State| &mut s.http.console_filter),
                    )
                    .child(spacer())
                    .child(
                        row()
                            .key("http-console-copy")
                            .role("button")
                            .label("Copy HTTP console entries")
                            .focusable(true)
                            .h(22.0)
                            .px(7.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                s.toast(ToastKind::Success, "Copied to clipboard");
                                tx.copy(copied.clone());
                                s.status = "HTTP console copied".into();
                            })
                            .child(text("Copy").font(type_::LABEL).color(MC.text)),
                    )
                    .child(
                        row()
                            .key("http-console-clear")
                            .role("button")
                            .label("Clear HTTP console")
                            .focusable(true)
                            .h(22.0)
                            .px(7.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, _: &mut Tx| s.clear_http_console())
                            .child(text("Clear").font(type_::LABEL).color(MC.text)),
                    )
                    .child(
                        row()
                            .key("http-console-detach")
                            .role("button")
                            .label("Detach HTTP console into a window")
                            .focusable(true)
                            .h(22.0)
                            .px(7.0)
                            .center()
                            .radius(4.0)
                            .fill(MC.hover)
                            .hover(MC.selected)
                            .on_press(|s: &mut State, _: &mut Tx| open_detached_console(s))
                            .child(text("Detach").font(type_::LABEL).color(MC.text)),
                    ),
            )
            .child(
                col()
                    .key("http-console-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(rows),
            )
            .into()
    };
    let mut dock_shell = col().key("http-devtools-dock").w_full().fill(MC.list);
    dock_shell = if s.http.dock_maximized {
        // upstream: the maximized dock is flex-1 and the main content hides
        dock_shell.grow(1.0).min_h(0.0)
    } else {
        dock_shell.h(s.http.devtools_height)
    };
    dock_shell
        .child(
            row()
                .key("http-devtools-resize")
                .role("separator")
                .label("Resize console dock")
                .w_full()
                .h(5.0)
                .cursor(Cursor::ResizeRow)
                .help("Drag to resize; double-click for the default height")
                .on_drag(|s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
                    tx.instant();
                    match d.phase {
                        Phase::Down => d.data = s.http.devtools_height,
                        Phase::Move => {
                            // The dock is bottom-anchored: dragging the top edge
                            // up (negative dy) grows it.
                            s.http.devtools_height = (d.data - d.dy).clamp(120.0, 480.0).round();
                        }
                        Phase::Up if d.cancelled() => s.http.devtools_height = d.data,
                        _ => {}
                    }
                })
                .on_double_press(|s: &mut State, _: &mut Tx| {
                    s.http.devtools_height = 190.0;
                }),
        )
        .child(
            row()
                .key("http-devtools-tabs")
                .h(31.0)
                .px(7.0)
                .center_y()
                .gap(5.0)
                .child(
                    row()
                        .key("http-devtools-tab-console")
                        .role("button")
                        .label("Show HTTP console")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(if s.http.devtools_tab == 0 {
                            MC.selected
                        } else {
                            MC.hover
                        })
                        .on_press(|s: &mut State, _: &mut Tx| s.http.devtools_tab = 0)
                        .child(text("Console").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("http-devtools-tab-terminal")
                        .role("button")
                        .label("Show HTTP terminal")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(if s.http.devtools_tab == 1 {
                            MC.selected
                        } else {
                            MC.hover
                        })
                        .on_press(|s: &mut State, _: &mut Tx| s.http.devtools_tab = 1)
                        .child(text("Terminal").font(type_::LABEL).color(MC.text)),
                )
                .child(spacer())
                .child(
                    row()
                        .key("http-devtools-maximize")
                        .role("button")
                        .label("Maximize HTTP devtools")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(if s.http.dock_maximized {
                            MC.selected
                        } else {
                            MC.hover
                        })
                        .hover(MC.border)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.http.dock_maximized = !s.http.dock_maximized;
                        })
                        .child(
                            text(if s.http.dock_maximized {
                                "\u{1f5d9}"
                            } else {
                                "\u{1f5d6}"
                            })
                            .font(type_::LABEL)
                            .color(MC.text),
                        ),
                )
                .child(
                    row()
                        .key("http-devtools-close")
                        .role("button")
                        .label("Close HTTP devtools")
                        .focusable(true)
                        .h(23.0)
                        .px(8.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| s.http.devtools_open = false)
                        .child(text("×").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(content)
        .into()
}

fn http_devtools_footer(s: &State) -> El {
    row()
        .key("http-devtools-footer")
        .w_full()
        .h(28.0)
        .px(7.0)
        .center_y()
        .gap(5.0)
        .fill(MC.list)
        .child(
            row()
                .key("http-devtools-console-toggle")
                .role("button")
                .label("Toggle HTTP console")
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(4.0)
                .fill(if s.http.devtools_open && s.http.devtools_tab == 0 {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.toggle_http_devtools(0))
                .child(text("Console").font(type_::LABEL).color(MC.text)),
        )
        .child(
            row()
                .key("http-devtools-terminal-toggle")
                .role("button")
                .label("Toggle HTTP terminal")
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(4.0)
                .fill(if s.http.devtools_open && s.http.devtools_tab == 1 {
                    MC.selected
                } else {
                    Color::TRANSPARENT
                })
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.toggle_http_devtools(1))
                .child(text("Terminal").font(type_::LABEL).color(MC.text)),
        )
        .child(spacer())
        .child(
            row()
                .key("http-devtools-cookies")
                .role("button")
                .label("Open HTTP cookies")
                .focusable(true)
                .h(22.0)
                .px(7.0)
                .center()
                .radius(4.0)
                .hover(MC.hover)
                .on_press(|s: &mut State, _: &mut Tx| s.open_http_cookie_dialog())
                .child(text("Cookies").font(type_::LABEL).color(MC.text)),
        )
        .into()
}

/// upstream VariablesInspector.vue: the request's referenced variables with
/// their resolution layers — current value in the winning scope, overridden
/// values beneath, valueless-but-used rows, search filtering
fn http_inspector_panel(s: &State) -> El {
    let layers = s.http_variable_layers();
    let used = s.http_used_variables();
    let variables = scripta_core::http_variable_inspection::inspect_variables(&layers, &used);
    let query = s.http.inspector_query.text.trim().to_lowercase();

    let mut list = col().key("http-inspector-rows").w_full().gap(2.0);
    let mut shown = 0usize;
    for variable in &variables {
        if !query.is_empty() && !variable.name.to_lowercase().contains(&query) {
            continue;
        }
        shown += 1;
        if shown > 200 {
            break;
        }
        let mut block = col()
            .key(format!("http-var-{}", variable.name))
            .w_full()
            .gap(1.0)
            .padding(4.0);
        let mut head = row().w_full().gap(6.0);
        head = head.child(
            text(variable.name.clone())
                .font(type_::LABEL.mono())
                .color(if variable.used { MC.text } else { MC.faint }),
        );
        if variable.used {
            head = head.child(text("used").font(type_::SECTION).color(MC.accent));
        }
        block = block.child(head);
        match &variable.current {
            Some(current) => {
                block = block.child(
                    text(format!("{} · {}", current.value, current.label))
                        .font(type_::SECTION.mono())
                        .color(MC.text),
                );
                for overridden in variable.overridden.iter().take(4) {
                    block = block.child(
                        text(format!("{} · {} (overridden)", overridden.value, overridden.label))
                            .font(type_::SECTION.mono())
                            .color(MC.faint),
                    );
                }
            }
            None => {
                block = block.child(
                    text("not set").font(type_::SECTION).color(MC.faint),
                );
            }
        }
        list = list.child(block);
    }
    if shown == 0 {
        list = list.child(
            text(if variables.is_empty() {
                "No variables in scope".to_string()
            } else {
                "No variables match the filter".to_string()
            })
            .font(type_::LABEL)
            .color(MC.faint)
            .padding(6.0),
        );
    }

    let search = text_input(&s.http.inspector_query, type_::BODY)
        .key("http-inspector-search")
        .placeholder("Search variables", MC.faint)
        .single_line()
        .color(MC.text_strong)
        .h(26.0)
        .w_full()
        .on_edit(|s: &mut State| &mut s.http.inspector_query);

    col()
        .key("http-inspector")
        .w(280.0)
        .h_full()
        .padding(8.0)
        .gap(6.0)
        .child(
            row()
                .w_full()
                .child(
                    text("Variables")
                        .font(type_::TITLE)
                        .color(MC.text_strong),
                )
                .child(
                    row()
                        .key("http-inspector-close")
                        .role("button")
                        .label("Close variables inspector")
                        .focusable(true)
                        .size(24.0, 24.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .press(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            s.http.inspector_open = false;
                        })
                        .child(text("×").font(type_::LABEL).color(MC.faint)),
                ),
        )
        .child(search)
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        )
        .into()
}

pub(crate) fn http_space(s: &State) -> El {
    let dock: El = if s.http.devtools_open {
        http_devtools_panel(s)
    } else {
        col().key("http-devtools-hidden").h(0.0).into()
    };
    col()
        .key("http-space-shell")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child({
            let mut space = row().key("http-space").w_full().min_h(0.0);
            space = if s.http.dock_maximized && s.http.devtools_open {
                space.h(0.0)
            } else {
                space.grow(1.0)
            };
            if s.http.layout_mode == LayoutMode::AllPanels {
                space = space
                    .child(http_sidebar(s))
                    .child(resize_handle("sidebar-resize", true));
            }
            space = space.child(if s.http.folder_panel_open {
                http_collection_panel(s)
            } else {
                http_detail(s)
            });
            if s.http.inspector_open {
                space = space.child(http_inspector_panel(s));
            }
            space
        })
        .child(dock)
        .child(http_devtools_footer(s))
        .into()
}

/// upstream v6.5.0 GraphqlSchemaExplorer, reduced to rune layout idioms:
/// type list on the left, selected type's fields/input-values on the right.
fn http_graphql_schema_panel(s: &State) -> El {
    let Some(schema) = &s.http.graphql_schema else {
        return row().key("http-graphql-schema-none").h(0.0).into();
    };
    let mut type_list = col()
        .key("http-graphql-schema-types")
        .w(170.0)
        .h_full()
        .py(3.0)
        .scroll(ScrollSpec::default());
    let mut visible: Vec<_> = schema.visible_types().collect();
    visible.sort_by_key(|t| (t.kind != "OBJECT", t.name.clone()));
    let mut rows = col().key("http-graphql-schema-type-rows").w_full();
    for (position, gql_type) in visible.iter().enumerate() {
        let name = gql_type.name.clone();
        let kind = gql_type.kind.clone();
        let selected = s.http.graphql_schema_selected_type.as_deref() == Some(name.as_str());
        rows = rows.child(
            row()
                .key(format!("http-graphql-type-{position}"))
                .role("button")
                .label(format!("{name} ({kind})"))
                .focusable(true)
                .h(20.0)
                .px(7.0)
                .center_y()
                .fill(if selected { MC.selected } else { MC.hover.alpha(0.0) })
                .hover(MC.hover)
                .on_press(move |s: &mut State, _tx: &mut Tx| {
                    s.http.graphql_schema_selected_type = Some(name.clone());
                })
                .child(
                    text(gql_type.name.clone())
                        .font(type_::LABEL)
                        .color(if selected { MC.text_strong } else { MC.text }),
                )
                .child(
                    text(kind.clone())
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );
    }
    type_list = type_list.child(rows);

    let detail = if let Some(selected_name) = &s.http.graphql_schema_selected_type {
        if let Some(gql_type) = schema.type_named(selected_name) {
            let mut detail_rows = col().key("http-graphql-schema-fields").grow(1.0).h_full().py(3.0).scroll(ScrollSpec::default());
            let mut inner = col().key("http-graphql-schema-field-rows").w_full();
            for field in &gql_type.fields {
                let type_display = field.type_ref.as_ref().map(|t| t.display()).unwrap_or_default();
                let args_display = if field.args.is_empty() {
                    String::new()
                } else {
                    let joined = field
                        .args
                        .iter()
                        .map(|arg| {
                            format!(
                                "{}: {}",
                                arg.name,
                                arg.type_ref.as_ref().map(|t| t.display()).unwrap_or_default()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("({joined})")
                };
                inner = inner.child(
                    row()
                        .key(format!("http-graphql-field-{}", field.name))
                        .h(18.0)
                        .px(7.0)
                        .center_y()
                        .child(
                            text(format!("{}{args_display}: {type_display}", field.name))
                                .font(type_::LABEL.mono())
                                .color(if field.is_deprecated { MC.faint } else { MC.text }),
                        ),
                );
            }
            for input in &gql_type.input_fields {
                let type_display = input.type_ref.as_ref().map(|t| t.display()).unwrap_or_default();
                inner = inner.child(
                    row()
                        .key(format!("http-graphql-input-{}", input.name))
                        .h(18.0)
                        .px(7.0)
                        .center_y()
                        .child(
                            text(format!("{}: {type_display}", input.name))
                                .font(type_::LABEL.mono())
                                .color(if input.is_deprecated { MC.faint } else { MC.text }),
                        ),
                );
            }
            for value in &gql_type.enum_values {
                inner = inner.child(
                    row()
                        .key(format!("http-graphql-enum-{}", value.name))
                        .h(18.0)
                        .px(7.0)
                        .center_y()
                        .child(
                            text(value.name.clone())
                                .font(type_::LABEL.mono())
                                .color(if value.is_deprecated { MC.faint } else { MC.text }),
                        ),
                );
            }
            detail_rows = detail_rows.child(inner);
            detail_rows.into()
        } else {
            row().key("http-graphql-schema-detail-empty").h(0.0).into()
        }
    } else {
        row()
            .key("http-graphql-schema-detail-hint")
            .grow(1.0)
            .px(8.0)
            .center_y()
            .child(text("Select a type").font(type_::LABEL).color(MC.faint))
            .into()
    };

    row()
        .key("http-graphql-schema-panel")
        .h(130.0)
        .w_full()
        .fill(MC.editor)
        .child(type_list)
        .child(
            col()
                .key("http-graphql-schema-detail-wrap")
                .grow(1.0)
                .child(detail),
        )
        .into()
}

/// upstream GraphqlEditor validation bar: empty query shows nothing, `{{`
/// templating defers validation to send time (info), invalid variables JSON
/// is an error, and schema validation errors join with newlines (warning)
fn http_graphql_validation_bar(s: &State) -> El {
    let query = s.http.graphql_query_edit.text.clone();
    if query.trim().is_empty() {
        return row().key("http-graphql-validation-empty").h(0.0).into();
    }
    let variables = s.http.graphql_variables_edit.text.trim().to_string();
    let (message, variant) = if query.contains("{{") || variables.contains("{{") {
        (
            "Variables will be validated after substitution when sending.".to_string(),
            "info",
        )
    } else if !variables.is_empty()
        && !matches!(serde_json::from_str::<serde_json::Value>(&variables), Ok(v) if v.is_object())
    {
        ("Variables must be a valid JSON object.".to_string(), "error")
    } else if let Some(schema) = &s.http.graphql_schema {
        let errors = scripta_core::graphql_validate::validate_graphql_query_with_schema(&query, schema);
        if errors.is_empty() {
            return row().key("http-graphql-validation-empty").h(0.0).into();
        } else {
            (errors.join("\n"), "warning")
        }
    } else {
        return row().key("http-graphql-validation-empty").h(0.0).into();
    };
    let amber = rgb(217, 160, 63);
    let color = match variant {
        "error" => MC.danger,
        "warning" => amber,
        _ => MC.faint,
    };
    row()
        .key("http-graphql-validation")
        .w_full()
        .px(7.0)
        .py(3.0)
        .fill(match variant {
            "error" => MC.danger.alpha(0.08),
            "warning" => amber.alpha(0.08),
            _ => MC.hover.alpha(0.30),
        })
        .child(
            text(message)
                .font(type_::LABEL.lh(15.0))
                .color(color),
        )
        .into()
}
