//! Code editor rendering: fragment tabs, description/tags editors, code-image SVG generation, HTML preview compose/export, editor detail views. Extracted from main.rs.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::Ordering;

use base64::Engine as _;
use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::markdown_render::*;
use crate::sidebar::*;
use crate::snippet_list_ui::*;
use crate::syntax_highlight::*;

pub(crate) fn fragment_tab(
    s: &State,
    fragment: &scripta_core::Fragment,
    selected: bool,
    can_delete: bool,
) -> El {
    let id = fragment.id;
    let label = fragment.label.clone();
    let menu_label = label.clone();
    let editing = s.editing_fragment == Some(id);
    let fragments = s
        .selected()
        .map_or_default(|snippet| snippet.fragments.clone());
    let index = fragments
        .iter()
        .position(|candidate| candidate.id == id)
        .unwrap_or_default();
    let widths = fragments
        .iter()
        .map(|fragment| (fragment.label.chars().count() as f32 * 7.0 + 32.0).max(44.0))
        .collect::<Vec<_>>();
    let mut next_x = 0.0;
    let centers = widths
        .iter()
        .map(|width| {
            let center = next_x + width / 2.0;
            next_x += width + 4.0;
            center
        })
        .collect::<Vec<_>>();
    let key = format!("fragment-tab-{id}");
    let base = row()
        .key(key)
        .role("tab")
        .label(label.clone())
        .focusable(true)
        .h(24.0)
        .px(8.0)
        .center_y()
        .gap(6.0)
        .radius(5.0)
        .fill(if selected {
            MC.hover
        } else {
            Color::TRANSPARENT
        })
        .hover(MC.hover)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_fragment(id))
        .on_drag(
            move |s: &mut State, d: &mut rune::Drag, _: &mut Tx| match d.phase {
                Phase::Down => d.data = index as f32,
                Phase::Move => {
                    if d.dy.abs() > 24.0 || centers.is_empty() {
                        d.data = -1.0;
                    } else {
                        let x = centers.get(index).copied().unwrap_or_default() + d.dx;
                        d.data = centers
                            .iter()
                            .enumerate()
                            .min_by(|(_, left), (_, right)| {
                                (*left - x).abs().total_cmp(&(*right - x).abs())
                            })
                            .map_or(index, |(target, _)| target)
                            as f32;
                    }
                }
                Phase::Up if !d.cancelled() && d.data >= 0.0 => {
                    s.reorder_fragment(id, d.data as usize);
                }
                Phase::Up => {}
            },
        )
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            let label = s.selected().and_then(|snippet| {
                snippet
                    .fragments
                    .iter()
                    .find(|fragment| fragment.id == id)
                    .map(|fragment| fragment.label.clone())
            });
            if let Some(label) = label {
                s.fragments.label_edit.replace_text(label);
                s.editing_fragment = Some(id);
                tx.focus(format!("fragment-rename-{id}"), true);
            }
        })
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_fragment(id);
            let menu = PopupMenu::new()
                .item(PopupItem::new("rename", format!("Rename \"{menu_label}\"")))
                .separator()
                .item(
                    PopupItem::new("delete", format!("Delete \"{menu_label}\""))
                        .enabled(can_delete),
                );
            tx.popup_menu(
                menu,
                press,
                move |s: &mut State, picked, tx: &mut Tx| match picked {
                    Some("rename") => {
                        let meta = s.selected().and_then(|snippet| {
                            snippet
                                .fragments
                                .iter()
                                .find(|fragment| fragment.id == id)
                                .map(|fragment| (fragment.label.clone(), fragment.language.clone()))
                        });
                        if let Some((label, language)) = meta {
                            s.fragments.label_edit.replace_text(label);
                            s.fragments.language_edit.replace_text(language);
                            s.editing_fragment = Some(id);
                            tx.focus(format!("fragment-rename-{id}"), true);
                        }
                    }
                    Some("delete") => {
                        if let Some(id) = s.selected_fragment {
                            s.confirm_action = Some(ConfirmAction::DeleteFragment(id));
                        }
                    }
                    _ => {}
                },
            );
        });

    if editing {
        base.child(
            text_input(&s.fragments.label_edit, type_::BODY)
                .key(format!("fragment-rename-{id}"))
                .label("Fragment name")
                .single_line()
                .color(MC.text_strong)
                .w((label.chars().count().max(4) as f32 * 8.0).clamp(48.0, 180.0))
                .h(18.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut State| &mut s.fragments.label_edit)
                .on_submit(|s: &mut State, _: &mut Tx| s.apply_fragment_meta()),
        )
    } else {
        base.child(text(label).font(type_::BODY).color(if selected {
            MC.text_strong
        } else {
            MC.muted
        }))
    }
}

pub(crate) fn editor_description(s: &State, snippet: &Snippet) -> El {
    let visible = s.show_description || snippet.description.is_some();
    if !visible {
        return col().key("editor-description-empty").h(0.0);
    }
    col()
        .key("editor-description")
        .w_full()
        .px(8.0)
        .py(3.0)
        .child(
            text_input(&s.description_edit, type_::BODY)
                .key("snippet-description")
                .label("Snippet description")
                .placeholder("Description", MC.faint)
                .color(MC.muted)
                .w_full()
                .min_h(24.0)
                .max_h(90.0)
                .fill(Color::TRANSPARENT)
                .on_edit(|s: &mut State| &mut s.description_edit)
                .on_input_change(|s: &mut State, tx: &mut Tx| {
                    s.dirty = true;
                    s.save_retry_attempts = 0;
                    let deadline = tx.clock() + 0.5;
                    s.dirty_deadline = Some(deadline);
                    tx.wake_at(deadline);
                    s.status = "Unsaved changes".into();
                }),
        )
        .child(row().h(1.0).w_full().fill(MC.border))
}

pub(crate) fn editor_tags(s: &State, snippet: &Snippet) -> El {
    let mut chips = row().key("snippet-tag-chips").center_y().gap(4.0);
    for tag_id in &snippet.tags {
        let Some(tag) = s.vault_snap.tags().iter().find(|tag| tag.id == *tag_id) else {
            continue;
        };
        let tag_id = tag.id;
        chips = chips.child(
            row()
                .key(format!("snippet-tag-{tag_id}"))
                .h(18.0)
                .px(6.0)
                .center_y()
                .gap(4.0)
                .radius(3.0)
                .fill(MC.selected)
                .child(text(tag.name.clone()).font(type_::LABEL).color(MC.text))
                .child(
                    row()
                        .key(format!("remove-tag-{tag_id}"))
                        .role("button")
                        .label(format!("Remove tag {}", tag.name))
                        .focusable(true)
                        .size(12.0, 12.0)
                        .center()
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.remove_tag_from_current(tag_id);
                        })
                        .child(icon(&icons::X, 9.0).color(MC.muted)),
                ),
        );
    }

    let input = text_input(&s.tags.edit, type_::LABEL)
        .key("snippet-tags-input")
        .label("Add tag")
        .placeholder(
            if snippet.tags.is_empty() {
                "Add tag..."
            } else {
                ""
            },
            MC.faint,
        )
        .single_line()
        .color(MC.text)
        .w(0.0)
        .grow(1.0)
        .min_w(90.0)
        .h(20.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.tags.edit)
        .on_input_change(|s: &mut State, _: &mut Tx| s.tags.backspace_armed = false)
        .on_input_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
            if ev.key != Key::Backspace || !s.tags.edit.text.is_empty() {
                if ev.key != Key::Backspace {
                    s.tags.backspace_armed = false;
                }
                return false;
            }
            let Some(snippet) = s.selected().cloned() else {
                return false;
            };
            let Some(tag_id) = snippet.tags.last().copied() else {
                return false;
            };
            if s.tags.backspace_armed {
                s.tags.backspace_armed = false;
                s.remove_tag_from_current(tag_id);
            } else {
                s.tags.backspace_armed = true;
            }
            true
        })
        .on_focus_change(|s: &mut State, focused, tx: &mut Tx| {
            s.tags.input_focused = focused;
            if focused {
                s.tags.suggestions_open = true;
                s.tags.close_deadline = None;
            } else if s.tags.suggestions_open && !s.tags.edit.text.trim().is_empty() {
                let deadline = tx.clock() + 0.2;
                s.tags.close_deadline = Some(deadline);
                tx.wake_at(deadline);
            } else {
                s.tags.suggestions_open = false;
            }
        })
        .on_submit(|s: &mut State, _: &mut Tx| s.submit_tag());

    row()
        .key("editor-tags")
        .w_full()
        .h(30.0)
        .px(10.0)
        .center_y()
        .gap(4.0)
        .child(chips)
        .child(input)
}

fn xml_escape_text(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn srgb_channel(linear: f32) -> u8 {
    let v = linear.clamp(0.0, 1.0);
    let encoded = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (encoded * 255.0).round().clamp(0.0, 255.0) as u8
}

pub(crate) fn color_hex(color: Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        srgb_channel(color.r),
        srgb_channel(color.g),
        srgb_channel(color.b)
    )
}

pub(crate) fn code_image_gradient(index: usize) -> (&'static str, u32, u32) {
    match index % 5 {
        0 => ("disco", 0xfc466b, 0x3f5efb),
        1 => ("aqua", 0x00d2ff, 0x3a47d5),
        2 => ("salad", 0x00c9ff, 0x92fe9d),
        3 => ("cucumber", 0xe3ffe7, 0xd9e7ff),
        _ => ("lovely", 0xefd5ff, 0x515ada),
    }
}

fn code_image_line_segments(
    line: &str,
    line_start: usize,
    spans: &[Span],
    default_color: Color,
) -> Vec<(String, Color)> {
    if line.is_empty() {
        return vec![("\u{200b}".into(), default_color)];
    }
    let mut boundaries = std::collections::BTreeSet::new();
    boundaries.insert(0usize);
    boundaries.insert(line.len());
    let line_end = line_start + line.len();
    for span in spans {
        let start = (span.start as usize).saturating_sub(line_start);
        let end = (span.end as usize).saturating_sub(line_start);
        if (span.start as usize) < line_end && (span.end as usize) > line_start {
            if line.is_char_boundary(start) {
                boundaries.insert(start.min(line.len()));
            }
            if line.is_char_boundary(end) {
                boundaries.insert(end.min(line.len()));
            }
        }
    }
    let points = boundaries.into_iter().collect::<Vec<_>>();
    let mut segments: Vec<(String, Color)> = Vec::new();
    for pair in points.windows(2) {
        let [start, end] = [pair[0], pair[1]];
        if start == end {
            continue;
        }
        let absolute = line_start + start;
        let color = spans
            .iter()
            .find(|span| (span.start as usize) <= absolute && absolute < span.end as usize)
            .and_then(|span| span.color)
            .unwrap_or(default_color);
        let text = &line[start..end];
        if let Some((last_text, last_color)) = segments.last_mut() {
            if *last_color == color {
                last_text.push_str(text);
                continue;
            }
        }
        segments.push((text.to_string(), color));
    }
    segments
}

fn code_image_svg(
    source: &str,
    language: &str,
    dark: bool,
    background: bool,
    gradient: usize,
    width: f32,
    font_size: f32,
    line_height: f32,
) -> String {
    let width = width.clamp(520.0, 920.0);
    let lines = source.split('\n').collect::<Vec<_>>();
    let outer = 20.0;
    let frame_x = outer;
    let frame_y = outer;
    let frame_width = width - outer * 2.0;
    let chrome_height = 31.0;
    let content_x = frame_x + 14.0;
    let number_width = 44.0;
    let content_top = frame_y + chrome_height + 9.0;
    let content_height = lines.len() as f32 * line_height + 14.0;
    let frame_height = chrome_height + content_height + 10.0;
    let height = frame_height + outer * 2.0;
    let frame_fill = if dark { "#191a1c" } else { "#ffffff" };
    let frame_border = if dark { "#303234" } else { "#dddddd" };
    let text_color = if dark {
        Color::srgb(0xd8d8d8)
    } else {
        Color::srgb(0x303030)
    };
    let number_color = if dark { "#777b80" } else { "#9a9a9a" };
    let (_, start_hex, end_hex) = code_image_gradient(gradient);
    let mut svg = String::new();
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.0} {height:.0}\"><defs><linearGradient id=\"bg\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\"><stop offset=\"0\" stop-color=\"#{start_hex:06x}\"/><stop offset=\"1\" stop-color=\"#{end_hex:06x}\"/></linearGradient></defs>"
    ));
    if background {
        svg.push_str(&format!(
            "<rect width=\"{width:.0}\" height=\"{height:.0}\" rx=\"10\" fill=\"url(#bg)\"/>"
        ));
    }
    svg.push_str(&format!(
        "<rect x=\"{frame_x:.0}\" y=\"{frame_y:.0}\" width=\"{frame_width:.0}\" height=\"{frame_height:.0}\" rx=\"12\" fill=\"{frame_fill}\" stroke=\"{frame_border}\"/>"
    ));
    for (cx, fill) in [(34.0, "#ff5f56"), (54.0, "#ffbd2e"), (74.0, "#27c93f")] {
        svg.push_str(&format!(
            "<circle cx=\"{cx:.0}\" cy=\"{:.0}\" r=\"6\" fill=\"{fill}\"/>",
            frame_y + 14.0
        ));
    }
    let spans = syntax_spans(source, language);
    let default_hex = color_hex(text_color);
    let mut offset = 0usize;
    for (index, line) in lines.iter().enumerate() {
        let y = content_top + index as f32 * line_height + font_size * 0.78;
        svg.push_str(&format!(
            "<text x=\"{content_x:.0}\" y=\"{y:.1}\" font-family=\"SF Mono, Consolas, Menlo, monospace\" font-size=\"{font_size:.1}\" fill=\"{number_color}\">{}</text>",
            index + 1
        ));
        svg.push_str(&format!(
            "<text x=\"{:.0}\" y=\"{y:.1}\" font-family=\"SF Mono, Consolas, Menlo, monospace\" font-size=\"{font_size:.1}\" fill=\"{default_hex}\" xml:space=\"preserve\">",
            content_x + number_width
        ));
        for (segment, color) in code_image_line_segments(line, offset, &spans, text_color) {
            svg.push_str(&format!(
                "<tspan fill=\"{}\">{}</tspan>",
                color_hex(color),
                xml_escape_text(&segment)
            ));
        }
        svg.push_str("</text>");
        offset += line.len() + 1;
    }
    svg.push_str("</svg>");
    svg
}

fn code_image_toolbar_button(
    key: String,
    label: &'static str,
    active: bool,
    action: impl Fn(&mut State, &mut Tx) + Clone + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(24.0)
        .px(8.0)
        .center()
        .radius(5.0)
        .fill(if active { MC.selected } else { MC.hover })
        .hover(MC.border)
        .on_press(action)
        .child(text(label).font(type_::LABEL).color(MC.text))
}

/// Compose the massCode HTML/CSS/JS preview document for a snippet.
///
/// Mirrors massCode's `generateHtmlPreview`: the first html fragment supplies the
/// body (or the upstream warning placeholder), the first css fragment is inlined
/// into a `<style>` tag, and the first javascript fragment is inlined into a
/// `<script>` tag. Non-save previews prepend a theme-aware default body background
/// and wrap the script in a try/catch, exactly like upstream's iframe `srcdoc`.
fn compose_code_preview_html(
    snippet: &Snippet,
    editor_text: &str,
    selected_fragment: Option<u64>,
    dark: bool,
    for_save: bool,
) -> String {
    let fragment_value = |language: &str| -> Option<String> {
        snippet
            .fragments
            .iter()
            .find(|fragment| fragment.language == language)
            .map(|fragment| {
                if selected_fragment == Some(fragment.id) {
                    editor_text.to_string()
                } else {
                    fragment.value.clone()
                }
            })
    };
    let text_color = if dark {
        "oklch(75% 0 0)"
    } else {
        "oklch(20% 0 0)"
    };
    let default_html = format!(
        r#"<div style="display: flex; align-items: center; justify-content: center; height: 100%; font-family: system-ui, -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, Oxygen, Ubuntu, Cantarell, 'Open Sans', 'Helvetica Neue', sans-serif; font-size: 14px;"><p style="color: {text_color}; text-align: center;">Add HTML fragment to see the result. Add CSS for styling and JavaScript for interactivity.</p></div>"#
    );
    let html = fragment_value("html").unwrap_or(default_html);
    let css = fragment_value("css").unwrap_or_default();
    let js = fragment_value("javascript").unwrap_or_default();
    let css_code = if for_save {
        css
    } else {
        let background = if dark {
            "oklch(24.78% 0 0)"
        } else {
            "oklch(100% 0 0)"
        };
        format!(
            "
    body {{
      background-color: {background};
    }}
  {css}"
        )
    };
    let js_code = if for_save {
        js
    } else {
        format!(
            "
    try {{
      {js}
    }} catch (error) {{
      console.error('Error in preview:', error)
    }}
  "
        )
    };
    format!(
        "<!DOCTYPE html>
    <html>
      <head>
        <style>{css_code}</style>
      </head>
      <body>
        {html}
        <script>{js_code}</script>
      </body>
    </html>
  "
    )
}

fn selected_snippet_fragment<'a>(
    s: &'a State,
    snippet: &'a Snippet,
) -> Option<&'a scripta_core::Fragment> {
    snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first())
}

pub(crate) fn code_preview_available(s: &State, snippet: &Snippet) -> bool {
    selected_snippet_fragment(s, snippet)
        .is_some_and(|fragment| matches!(fragment.language.as_str(), "html" | "css" | "javascript"))
}

fn open_code_preview_in_browser(s: &mut State) {
    let Some(snippet) = s.selected().cloned() else {
        return;
    };
    let html = compose_code_preview_html(
        &snippet,
        &s.editor.text,
        s.selected_fragment,
        s.code_preview_dark,
        false,
    );
    let path = std::env::temp_dir().join(format!("scripta-preview-{}.html", snippet.id));
    match std::fs::write(&path, html) {
        Ok(()) => {
            let opened = std::process::Command::new("xdg-open")
                .arg(&path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
            s.status = if opened {
                format!("Preview opened from {}", path.display())
            } else {
                format!("Preview written to {}", path.display())
            };
        }
        Err(error) => s.status = format!("Preview export failed: {error}"),
    }
}

fn export_code_preview_html(s: &mut State, tx: &mut Tx) {
    let Some(snippet) = s.selected().cloned() else {
        return;
    };
    let raw_html = compose_code_preview_html(
        &snippet,
        &s.editor.text,
        s.selected_fragment,
        s.code_preview_dark,
        true,
    );
    // upstream parity: the export formats the composed document through
    // prettier's `html` parser, falling back to the unformatted output on error.
    let html = match scripta_core::format_code(&raw_html, "html") {
        scripta_core::FormatOutcome::Formatted(formatted) => formatted,
        _ => raw_html,
    };
    let safe_name = snippet
        .name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.') {
                ch
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    let mut options = FileDialogOptions::default().filter("HTML", &["html"]);
    options.title = "Save preview as HTML".into();
    options.file_name = Some(format!(
        "{}.html",
        if safe_name.is_empty() {
            "snippet"
        } else {
            &safe_name
        }
    ));
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => match std::fs::write(&path, &html) {
            Ok(()) => s.status = format!("Preview HTML exported to {}", path.display()),
            Err(error) => s.status = format!("Preview HTML export failed: {error}"),
        },
        Ok(None) => {}
        Err(error) => s.status = format!("Preview HTML export failed: {error}"),
    });
}

fn export_code_image(s: &mut State, format: &'static str, tx: &mut Tx) {
    let Some(snippet) = s.selected().cloned() else {
        return;
    };
    let Some(fragment) = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first())
        .cloned()
    else {
        return;
    };
    let font = code_editor_text_style(&s.preferences.preferences());
    let svg = code_image_svg(
        &s.editor.text,
        &fragment.language,
        s.code_image_dark,
        s.code_image_background,
        s.code_image_gradient,
        s.code_image_width,
        font.size,
        (font.size * 1.43).max(font.size + 1.0),
    );
    let bytes = if format == "svg" {
        svg.into_bytes()
    } else {
        match mindmap_svg_to_png(&svg) {
            Ok(png) => png,
            Err(error) => {
                s.status = format!("Code image export failed: {error}");
                let toast_message = s.status.clone();
                s.toast(ToastKind::Error, toast_message);
                return;
            }
        }
    };
    let safe_name = snippet
        .name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-' | '_' | '.') {
                ch
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim()
        .to_string();
    let mut options =
        FileDialogOptions::default().filter(format.to_uppercase().as_str(), &[format]);
    options.title = format!("Save code image as {}", format.to_uppercase());
    options.file_name = Some(format!(
        "{}.{format}",
        if safe_name.is_empty() {
            "snippet"
        } else {
            &safe_name
        }
    ));
    tx.save_file(options, move |s: &mut State, result, _| match result {
        Ok(Some(path)) => match std::fs::write(&path, &bytes) {
            Ok(()) => s.status = format!("Code image exported to {}", path.display()),
            Err(error) => s.status = format!("Code image export failed: {error}"),
        },
        Ok(None) => {}
        Err(error) => s.status = format!("Code image export failed: {error}"),
    });
}

pub(crate) fn code_preview_view(s: &State) -> El {
    col()
        .key("code-preview")
        .w_full()
        .h(240.0)
        .fill(MC.sidebar)
        .child(
            row()
                .key("code-preview-toolbar")
                .w_full()
                .h(28.0)
                .px(8.0)
                .center_y()
                .gap(4.0)
                .border(1.0, MC.border)
                .child(small_icon_button(
                    "code-preview-dark".into(),
                    if s.code_preview_dark { &icons::MOON } else { &icons::SUN },
                    "Toggle dark mode",
                    |s: &mut State, _: &mut Tx| s.code_preview_dark = !s.code_preview_dark,
                ))
                .child(spacer())
                .child(
                    row()
                        .key("code-preview-save")
                        .role("button")
                        .label("Save as HTML")
                        .help("Save as HTML")
                        .focusable(true)
                        .center_y()
                        .gap(3.0)
                        .px(5.0)
                        .h(20.0)
                        .radius(4.0)
                        .hover(MC.hover)
                        .press(MC.selected)
                        .on_press(|s: &mut State, tx: &mut Tx| export_code_preview_html(s, tx))
                        .child(text("HTML").font(type_::LABEL).color(MC.text))
                        .child(icon(&icons::DOWNLOAD, 12.0).color(MC.muted)),
                )
                .child(small_icon_button(
                    "code-preview-refresh".into(),
                    &icons::REFRESH_CCW,
                    "Refresh preview",
                    |s: &mut State, _: &mut Tx| open_code_preview_in_browser(s),
                ))
                .child(small_icon_button(
                    "code-preview-browser".into(),
                    &icons::GLOBE,
                    "Open in browser",
                    |s: &mut State, _: &mut Tx| open_code_preview_in_browser(s),
                )),
        )
        .child(
            col()
                .key("code-preview-notice")
                .w_full()
                .grow(1.0)
                .center()
                .gap(6.0)
                .px(16.0)
                .child(
                    text("Live HTML preview requires a web view, which Rune does not provide (anomalyco/rune#412).")
                        .font(type_::LABEL)
                        .color(MC.muted),
                )
                .child(
                    text("Use the browser action for a live preview, or export the composed HTML document.")
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

pub(crate) fn code_image_view(s: &State, snippet: &Snippet) -> El {
    let Some(fragment) = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first())
    else {
        return col().key("code-image-empty");
    };
    let source = s.editor.text.clone();
    let lines = source.split('\n').count().max(1) as f32;
    let font_size = s.preferences.preferences().editor_font_size.max(1.0);
    let line_height = (font_size * 1.43).max(font_size + 1.0);
    let content_height = lines * line_height + 24.0;
    let frame_height = content_height + 44.0;
    let width = s.code_image_width.clamp(520.0, 920.0);
    let (gradient_name, start_hex, end_hex) = code_image_gradient(s.code_image_gradient);
    let frame_bg = if s.code_image_dark {
        rgb(25, 26, 28)
    } else {
        Color::WHITE
    };
    let frame_border = if s.code_image_dark {
        rgb(48, 50, 52)
    } else {
        rgb(221, 221, 221)
    };
    let text_color = if s.code_image_dark {
        rgb(216, 216, 216)
    } else {
        rgb(48, 48, 48)
    };
    let mut toolbar = row()
        .key("code-image-toolbar")
        .w_full()
        .h(36.0)
        .px(10.0)
        .center_y()
        .gap(6.0)
        .fill(MC.sidebar)
        .child(code_image_toolbar_button(
            "code-image-dark".into(),
            "Dark mode",
            s.code_image_dark,
            |s: &mut State, _: &mut Tx| s.code_image_dark = !s.code_image_dark,
        ))
        .child(code_image_toolbar_button(
            "code-image-background".into(),
            "Background",
            s.code_image_background,
            |s: &mut State, _: &mut Tx| s.code_image_background = !s.code_image_background,
        ))
        .child(text(gradient_name).font(type_::LABEL).color(MC.muted));
    for index in 0..5 {
        let (name, start, end) = code_image_gradient(index);
        let selected = s.code_image_gradient == index;
        toolbar = toolbar.child(
            row()
                .key(format!("code-image-gradient-{name}"))
                .role("button")
                .label(format!("Use {name} gradient"))
                .focusable(true)
                .w(30.0)
                .h(20.0)
                .radius(5.0)
                .linear_gradient(0.0, [(0.0, Color::srgb(start)), (1.0, Color::srgb(end))])
                .border(
                    if selected { 2.0 } else { 1.0 },
                    if selected { MC.accent } else { MC.border },
                )
                .on_press(move |s: &mut State, _: &mut Tx| s.code_image_gradient = index),
        );
    }
    toolbar = toolbar
        .child(spacer())
        .child(code_image_toolbar_button(
            "code-image-width-down".into(),
            "−",
            false,
            |s: &mut State, _: &mut Tx| {
                s.code_image_width = (s.code_image_width - 40.0).clamp(520.0, 920.0)
            },
        ))
        .child(
            text(format!("{}px", width.round() as u32))
                .font(type_::LABEL)
                .color(MC.muted),
        )
        .child(code_image_toolbar_button(
            "code-image-width-up".into(),
            "+",
            false,
            |s: &mut State, _: &mut Tx| {
                s.code_image_width = (s.code_image_width + 40.0).clamp(520.0, 920.0)
            },
        ))
        .child(code_image_toolbar_button(
            "code-image-export-png".into(),
            "PNG",
            false,
            |s: &mut State, tx: &mut Tx| export_code_image(s, "png", tx),
        ))
        .child(code_image_toolbar_button(
            "code-image-export-svg".into(),
            "SVG",
            false,
            |s: &mut State, tx: &mut Tx| export_code_image(s, "svg", tx),
        ));
    let editor = text_input(&s.editor, code_editor_text_style(s.preferences.preferences()))
        .key("code-image-preview-text")
        .label("Code image preview")
        .color(text_color)
        .w(width - 92.0)
        .h(content_height)
        .px(0.0)
        .py(0.0)
        .fill(Color::TRANSPARENT)
        .read_only(true)
        .return_inserts_newline(true)
        .spans(syntax_spans(&source, &fragment.language))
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
                .line_number_color(if s.code_image_dark {
                    rgb(119, 123, 128)
                } else {
                    rgb(154, 154, 154)
                })
                .gutter_divider(Color::TRANSPARENT),
        )
        .on_edit(|s: &mut State| &mut s.editor);
    let traffic = row()
        .key("code-image-traffic")
        .h(27.0)
        .center_y()
        .gap(8.0)
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .fill(Color::srgb(0xff5f56)),
        )
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .fill(Color::srgb(0xffbd2e)),
        )
        .child(
            el().size(12.0, 12.0)
                .radius(6.0)
                .fill(Color::srgb(0x27c93f)),
        );
    let frame = col()
        .key("code-image-frame")
        .w(width - 40.0)
        .h(frame_height)
        .px(12.0)
        .py(6.0)
        .radius(12.0)
        .fill(frame_bg)
        .border(1.0, frame_border)
        .shadow(12.0, 24.0, rgb(0, 0, 0).alpha(0.32))
        .child(traffic)
        .child(editor);
    let resize_strip = |side: &'static str| {
        let right = side == "right";
        row()
            .key(format!("code-image-resize-{side}"))
            .role("separator")
            .label(if right {
                "Resize code image right"
            } else {
                "Resize code image left"
            })
            .absolute(if right { width - 4.0 } else { -4.0 }, 0.0)
            .w(8.0)
            .h(frame_height + 18.0)
            .center_y()
            .cursor(Cursor::ResizeColumn)
            .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| {
                tx.instant();
                match drag.phase {
                    Phase::Down => drag.data = s.code_image_width,
                    Phase::Move => {
                        let delta = if right { drag.dx * 2.0 } else { -drag.dx * 2.0 };
                        s.code_image_width = (drag.data + delta).clamp(520.0, 920.0);
                    }
                    Phase::Up => {}
                }
            })
            .child(
                el().size(9.0, 9.0)
                    .radius(5.0)
                    .fill(Color::WHITE)
                    .border(1.0, rgb(150, 150, 150)),
            )
    };
    let mut background = col()
        .key("code-image-background-frame")
        .w(width)
        .h(frame_height + 18.0)
        .center()
        .radius(10.0);
    background = if s.code_image_background {
        background.linear_gradient(
            0.0,
            [(0.0, Color::srgb(start_hex)), (1.0, Color::srgb(end_hex))],
        )
    } else {
        background.fill(Color::TRANSPARENT)
    };
    background = background
        .child(frame)
        .child(resize_strip("left"))
        .child(resize_strip("right"));
    col()
        .key("code-image-view")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(MC.editor)
        .child(toolbar)
        .child(divider_horizontal("code-image-toolbar-divider"))
        .child(
            col()
                .key("code-image-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(row().w_full().py(28.0).center().child(background)),
        )
}

use crate::notes_detail_ui::mindmap_svg_to_png;
