//! Toast notifications and the AI assistant panel overlay. Extracted from main.rs.

static AI_KIT: LazyLock<Kit> = LazyLock::new(|| Kit::neutral(true));

use std::sync::LazyLock;

use rune::tok::type_;
use rune::*;
use scripta_core::*;

use crate::*;
use crate::theme::*;
use crate::sidebar::*;

pub(crate) fn toast_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if s.toasts.is_empty() {
        return None;
    }
    let success = MC.success;
    let danger = MC.danger;
    let warning = rgb(226, 192, 90);
    let mut stack = col().key("toast-stack").w(356.0).gap(8.0);
    for toast in &s.toasts {
        let accent_color = match toast.kind {
            ToastKind::Success => success,
            ToastKind::Error => danger,
            ToastKind::Warning => warning,
            ToastKind::Info => MC.muted,
        };
        let glyph = match toast.kind {
            ToastKind::Success => "\u{2713}",
            ToastKind::Error => "\u{2715}",
            ToastKind::Warning => "\u{26a0}",
            ToastKind::Info => "\u{2139}",
        };
        let id = toast.id;
        stack = stack.child(
            row()
                .key(format!("toast-{id}"))
                .role("alert")
                .label(toast.message.clone())
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .center_y()
                .radius(6.0)
                .fill(MC.list)
                .border(1.0, accent_color.alpha(0.25))
                .child(text(glyph).font(type_::BODY).color(accent_color))
                .child({
                    let mut content = col().w(0.0).grow(1.0).min_w(0.0).gap(3.0).child(
                        text(toast.message.clone())
                            .font(type_::LABEL)
                            .color(MC.text),
                    );
                    if let Some(body) = &toast.body {
                        content = content
                            .child(text(body.clone()).font(type_::LABEL).color(MC.muted).wrap());
                    }
                    if let (Some(label), Some(url)) = (&toast.action_label, &toast.action_url) {
                        let label = label.clone();
                        let url = url.clone();
                        content = content.child(
                            row()
                                .key(format!("toast-action-{id}"))
                                .role("button")
                                .label(label.clone())
                                .focusable(true)
                                .h(22.0)
                                .px(8.0)
                                .w(74.0)
                                .center()
                                .radius(4.0)
                                .fill(MC.accent)
                                .on_press(move |s: &mut State, tx: &mut Tx| {
                                    let _ = tx.open_url(&url);
                                    s.toasts.retain(|toast| toast.id != id);
                                })
                                .child(text(label).font(type_::LABEL).color(Color::WHITE)),
                        );
                    }
                    content
                })
                .child(
                    row()
                        .key(format!("toast-close-{id}"))
                        .role("button")
                        .label("Dismiss notification")
                        .focusable(true)
                        .w(18.0)
                        .h(18.0)
                        .center()
                        .radius(4.0)
                        .hover(MC.hover)
                        .on_press(move |s: &mut State, _: &mut Tx| {
                            s.toasts.retain(|toast| toast.id != id);
                        })
                        .child(text("\u{00d7}").font(type_::LABEL).color(MC.faint)),
                ),
        );
    }
    Some(
        row()
            .key("toast-layer")
            .absolute(0.0, 0.0)
            .w(window_width)
            .h(window_height)
            .child(spacer())
            .child(
                col()
                    .w(356.0)
                    .pr(16.0)
                    .pb(16.0)
                    .child(spacer())
                    .child(stack),
            )
            .into(),
    )
}
pub(crate) fn ai_panel_overlay(s: &State, window_width: f32, window_height: f32) -> Option<El> {
    if !s.ai_panel_open {
        return None;
    }
    let panel_width = 380.0_f32.min(window_width * 0.45);
    let provider = s.ai_provider_edit.clone();
    let model = s.ai_model_edit.text.clone();
    let header_label = if model.is_empty() {
        format!("AI — {}", scripta_core::ai_provider_label(&provider))
    } else {
        format!(
            "AI — {} · {}",
            scripta_core::ai_provider_label(&provider),
            model
        )
    };

    let mut messages_col = col()
        .key("ai-messages")
        .w_full()
        .gap(10.0)
        .px(12.0)
        .py(10.0);
    if s.ai_conversation.messages.is_empty() {
        messages_col = messages_col.child(
            text("Ask about the current snippet or note — it's attached as context automatically. Configure the provider in Settings → AI.")
                .font(type_::LABEL)
                .color(MC.faint),
        );
    }
    for (index, message) in s.ai_conversation.messages.iter().enumerate() {
        if message.role == "user" {
            messages_col = messages_col.child(
                col()
                    .key(format!("ai-msg-user-{index}"))
                    .w_full()
                    .radius(8.0)
                    .fill(MC.hover)
                    .px(10.0)
                    .py(7.0)
                    .child(
                        text(message.content.clone())
                            .font(type_::BODY)
                            .color(MC.text),
                    ),
            );
        } else {
            let body: El = if message.content.is_empty() {
                text("…").font(type_::BODY).color(MC.faint).into()
            } else {
                Markdown::new(message.content.clone())
                    .selectable(true)
                    .build(&AI_KIT)
                    .into()
            };
            messages_col = messages_col.child(
                col()
                    .key(format!("ai-msg-assistant-{index}"))
                    .w_full()
                    .child(body),
            );
        }
    }

    let scroller = col()
        .key("ai-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(messages_col);

    let mut composer = col().key("ai-composer").w_full().gap(6.0).px(10.0).py(8.0);

    if let Some(pending) = &s.ai_pending_edit {
        composer = composer.child(
            col()
                .key("ai-edit-review")
                .w_full()
                .radius(6.0)
                .fill(MC.hover)
                .border(1.0, MC.accent)
                .px(8.0)
                .py(6.0)
                .gap(4.0)
                .child(
                    text(format!(
                        "Proposed edit to {}: {}",
                        pending.target, pending.summary
                    ))
                    .font(type_::LABEL)
                    .color(MC.text),
                )
                .child(ai_edit_diff_view(pending))
                .child(
                    row()
                        .key("ai-edit-review-actions")
                        .gap(8.0)
                        .child(
                            row()
                                .key("ai-edit-apply")
                                .role("button")
                                .label("Apply the proposed edit to the live editor")
                                .focusable(true)
                                .h(24.0)
                                .px(10.0)
                                .center()
                                .radius(5.0)
                                .fill(MC.accent)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, _: &mut Tx| s.ai_apply_pending_edit())
                                .child(text("Apply").font(type_::LABEL).color(MC.text_strong)),
                        )
                        .child(
                            row()
                                .key("ai-edit-discard")
                                .role("button")
                                .label("Discard the proposed edit")
                                .focusable(true)
                                .h(24.0)
                                .px(10.0)
                                .center()
                                .radius(5.0)
                                .hover(MC.selected)
                                .on_press(|s: &mut State, _: &mut Tx| s.ai_discard_pending_edit())
                                .child(text("Discard").font(type_::LABEL).color(MC.muted)),
                        ),
                ),
        );
    }

    let composer = composer
        .child(
            text_input(&s.ai_input, type_::BODY)
                .key("ai-input")
                .label("Ask the AI assistant")
                .placeholder(
                    if s.ai_streaming {
                        "streaming…"
                    } else {
                        "Ask about this vault…"
                    },
                    MC.faint,
                )
                .w_full()
                .min_h(56.0)
                .px(8.0)
                .py(6.0)
                .fill(MC.editor)
                .border(1.0, MC.border)
                .radius(6.0)
                .color(MC.text)
                .on_edit(|s: &mut State| {
                    let text = s.ai_input.text.clone();
                    s.ai_prompt_history.on_input(&text);
                    &mut s.ai_input
                })
                // massCode prompt-history browsing: ArrowUp/ArrowDown recall
                // sent prompts newest-first with the unfinished draft saved,
                // suspended after editing until the field clears
                .on_key(|s: &mut State, ev: &KeyEvent, _: &mut Tx| {
                    let up = match &ev.key {
                        Key::Up => true,
                        Key::Down => false,
                        _ => return false,
                    };
                    let modifier = ev.mods.shift || ev.mods.cmd || ev.mods.alt;
                    let draft = s.ai_input.text.clone();
                    let cursor = s.ai_input.focus;
                    let has_selection = s.ai_input.anchor != s.ai_input.focus;
                    if let Some(value) =
                        s.ai_prompt_history
                            .navigate(up, &draft, cursor, has_selection, modifier)
                    {
                        s.ai_input.replace_text_recorded(&value);
                        // caret to the end, mirroring upstream's setSelectionRange
                        let end = value.len();
                        s.ai_input.anchor = end;
                        s.ai_input.focus = end;
                        return true;
                    }
                    false
                })
                .on_submit(|s: &mut State, _: &mut Tx| s.ai_send()),
        )
        .child(
            row()
                .w_full()
                .gap(6.0)
                .child(
                    row()
                        .key("ai-send")
                        .role("button")
                        .label("Send message")
                        .focusable(true)
                        .h(28.0)
                        .px(12.0)
                        .center()
                        .radius(5.0)
                        .fill(if s.ai_streaming { MC.hover } else { MC.accent })
                        .hover(MC.selected)
                        .on_press(|s: &mut State, _: &mut Tx| {
                            if s.ai_streaming {
                                if let Some(flag) = &s.ai_cancel {
                                    flag.store(true, std::sync::atomic::Ordering::Relaxed);
                                }
                            } else {
                                s.ai_send();
                            }
                        })
                        .child(
                            text(if s.ai_streaming { "Stop" } else { "Send" })
                                .font(type_::LABEL)
                                .color(MC.text_strong),
                        ),
                )
                .child(
                    row()
                        .key("ai-clear")
                        .role("button")
                        .label("Clear conversation")
                        .focusable(true)
                        .h(28.0)
                        .px(10.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.ai_clear_conversation())
                        .child(text("Clear").font(type_::LABEL).color(MC.muted)),
                )
                .child(spacer())
                .child(
                    text(if s.ai_status.is_empty() {
                        " "
                    } else {
                        s.ai_status.as_str()
                    })
                    .font(type_::LABEL)
                    .color(MC.faint),
                ),
        );

    let panel = col()
        .key("ai-panel")
        .w(panel_width - 1.0)
        .h_full()
        .fill(MC.sidebar)
        .child(
            row()
                .key("ai-panel-header")
                .w_full()
                .h(38.0)
                .px(12.0)
                .center_y()
                .child(text(header_label).font(type_::BODY).color(MC.text_strong))
                .child(spacer())
                .child(if s.ai_undo_stack.is_empty() {
                    col().key("ai-undo-empty").size(1.0, 1.0)
                } else {
                    col().key("ai-undo-wrap").child(
                        row()
                            .key("ai-undo")
                            .role("button")
                            .label("Undo the last AI workspace changes")
                            .focusable(true)
                            .h(24.0)
                            .px(8.0)
                            .center()
                            .radius(5.0)
                            .mr(6.0)
                            .hover(MC.hover)
                            .on_press(|s: &mut State, _: &mut Tx| s.ai_undo_last_write())
                            .child(text("Undo").font(type_::LABEL).color(MC.accent)),
                    )
                })
                .child(
                    row()
                        .key("ai-panel-close")
                        .role("button")
                        .label("Close AI assistant panel")
                        .focusable(true)
                        .size(26.0, 26.0)
                        .center()
                        .radius(5.0)
                        .hover(MC.hover)
                        .on_press(|s: &mut State, _: &mut Tx| s.toggle_ai_panel())
                        .child(icon(&icons::X, 14.0).color(MC.muted)),
                ),
        )
        .child(divider_horizontal("ai-header-divider"))
        .child(scroller)
        .child(divider_horizontal("ai-composer-divider"))
        .child(composer);

    Some(
        row()
            .key("ai-panel-overlay")
            .absolute(window_width - panel_width, 0.0)
            .w(panel_width)
            .h(window_height)
            .child(divider_vertical("ai-panel-edge"))
            .child(panel)
            .into(),
    )
}
