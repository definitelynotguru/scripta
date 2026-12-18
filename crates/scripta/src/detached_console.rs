//! The detachable HTTP console window, upstream's `spaces:http:console:detach`:
//! a separate 1000x650 decorated window. Entries live in a process-wide store
//! since execution-completion threads have no window-state access; the window
//! itself is pre-created hidden and shown on demand, because shared-window
//! reopen-after-close is framework-broken on X11 (see anomalyco/rune#6990 and
//! the Linux raise/conceal gaps).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{AppHandle, Color, El, ScrollSpec, TextEdit, Tx, col, row, text, text_input};
use rune::tok::type_;

use crate::{MC, State, rgb};

#[derive(Clone)]
pub struct HttpConsoleEntry {
    pub id: u64,
    pub level: String,
    pub kind: String,
    pub message: String,
    pub details: String,
    pub status: Option<u16>,
    pub duration_ms: Option<u64>,
    pub pending: bool,
}

pub struct HttpConsoleShared {
    pub entries: Vec<HttpConsoleEntry>,
    pub next_id: u64,
}

pub static HTTP_CONSOLE_SHARED: Mutex<HttpConsoleShared> = Mutex::new(HttpConsoleShared {
    entries: Vec::new(),
    next_id: 1,
});

pub static CONSOLE_OPEN_REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn append_console_entry(
    level: &str,
    kind: &str,
    message: String,
    details: String,
    status: Option<u16>,
    duration_ms: Option<u64>,
) -> u64 {
    append_console_entry_pending(level, kind, message, details, status, duration_ms, false)
}

#[allow(clippy::too_many_arguments)]
pub fn append_console_entry_pending(
    level: &str,
    kind: &str,
    message: String,
    details: String,
    status: Option<u16>,
    duration_ms: Option<u64>,
    pending: bool,
) -> u64 {
    let mut assigned = 0;
    if let Ok(mut shared) = HTTP_CONSOLE_SHARED.lock() {
        let id = shared.next_id;
        shared.next_id += 1;
        assigned = id;
        shared.entries.push(HttpConsoleEntry {
            id,
            level: level.to_owned(),
            kind: kind.to_owned(),
            message,
            details,
            status,
            duration_ms,
            pending,
        });
        // upstream's ring retention cap
        if shared.entries.len() > 200 {
            let excess = shared.entries.len() - 200;
            shared.entries.drain(0..excess);
        }
    }
    assigned
}

// upstream updates network entries in place: pending at request start, then
// status/duration/details filled when the response arrives
pub fn update_console_entry(id: u64, mutate: impl FnOnce(&mut HttpConsoleEntry)) {
    if let Ok(mut shared) = HTTP_CONSOLE_SHARED.lock()
        && let Some(entry) = shared.entries.iter_mut().find(|entry| entry.id == id)
    {
        mutate(entry);
    }
}

pub fn console_entries() -> Vec<HttpConsoleEntry> {
    HTTP_CONSOLE_SHARED
        .lock()
        .map(|shared| shared.entries.clone())
        .unwrap_or_default()
}

pub fn clear_console_entries() {
    if let Ok(mut shared) = HTTP_CONSOLE_SHARED.lock() {
        shared.entries.clear();
    }
}

fn visible_entries(filter: &str) -> Vec<HttpConsoleEntry> {
    let filter = filter.to_lowercase();
    console_entries()
        .into_iter()
        .filter(|entry| {
            filter.is_empty()
                || entry.message.to_lowercase().contains(&filter)
                || entry.details.to_lowercase().contains(&filter)
        })
        .collect()
}

fn copied_text(entries: &[HttpConsoleEntry]) -> String {
    entries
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
        .join("\n")
}


pub fn shared_console_view(s: &State, _cx: &mut rune::Cx<State>) -> El {
    let entries = visible_entries(&s.detached_console.filter.text);
    let copied = copied_text(&entries);
    let mut rows = col().key("detached-console-rows").w_full().gap(1.0);
    if entries.is_empty() {
        rows = rows.child(
            row()
                .key("detached-console-empty")
                .h(30.0)
                .px(10.0)
                .center_y()
                .child(text("No console entries").font(type_::BODY).color(MC.faint)),
        );
    }
    for entry in &entries {
        let id = entry.id;
        let expanded = s.detached_console.selected == Some(id);
        let level_color = match entry.level.as_str() {
            "error" => MC.danger,
            "warn" => rgb(218, 165, 72),
            _ => MC.text,
        };
        let mut row_content = row()
            .key(format!("detached-console-entry-{id}"))
            .role("button")
            .label("Toggle console entry details")
            .focusable(true)
            .w_full()
            .min_h(27.0)
            .px(9.0)
            .center_y()
            .gap(8.0)
            .fill(if expanded { MC.selected } else { Color::TRANSPARENT })
            .hover(MC.hover)
            .on_press(move |s: &mut State, _: &mut Tx| {
                s.detached_console.selected =
                    if s.detached_console.selected == Some(id) { None } else { Some(id) };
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
            .key(format!("detached-console-item-{id}"))
            .w_full()
            .child(row_content);
        if expanded {
            item = item.child(
                text(entry.details.clone())
                    .key(format!("detached-console-details-{id}"))
                    .font(type_::LABEL.mono())
                    .color(MC.muted)
                    .px(58.0)
                    .py(4.0),
            );
        }
        rows = rows.child(item);
    }
    col()
        .key("detached-console-root")
        .w_full()
        .h_full()
        .fill(MC.editor)
        .child(
            row()
                .key("detached-console-toolbar")
                .h(34.0)
                .px(7.0)
                .center_y()
                .gap(6.0)
                .child(
                    text_input(&s.detached_console.filter, type_::LABEL)
                        .key("detached-console-filter")
                        .label("Filter HTTP console")
                        .placeholder("Filter", MC.faint)
                        .single_line()
                        .w(190.0)
                        .h(22.0)
                        .px(6.0)
                        .fill(MC.editor)
                        .color(MC.text)
                        .on_edit(|s: &mut State| &mut s.detached_console.filter),
                )
                .child(rune::spacer())
                .child(
                    row()
                        .key("detached-console-copy")
                        .role("button")
                        .label("Copy HTTP console entries")
                        .focusable(true)
                        .h(22.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(move |_: &mut State, tx: &mut Tx| {
                            tx.copy(copied.clone());
                        })
                        .child(text("Copy").font(type_::LABEL).color(MC.text)),
                )
                .child(
                    row()
                        .key("detached-console-clear")
                        .role("button")
                        .label("Clear HTTP console entries")
                        .focusable(true)
                        .h(22.0)
                        .px(7.0)
                        .center()
                        .radius(4.0)
                        .fill(MC.hover)
                        .hover(MC.selected)
                        .on_press(|_: &mut State, _: &mut Tx| {
                            clear_console_entries();
                        })
                        .child(text("Clear").font(type_::LABEL).color(MC.text)),
                ),
        )
        .child(
            rows
                .px(4.0)
                .py(4.0)
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default()),
        )
        .into()
}
