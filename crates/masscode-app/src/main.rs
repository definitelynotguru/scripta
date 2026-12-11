//! Native massCode rewrite vertical slice: Markdown Vault storage in Rust and a Rune desktop UI.
//! Run with `cargo run -p masscode-app`; headless proof: `cargo run -p masscode-app -- --scene demo --snap masscode.png`.

#![forbid(unsafe_code)]

mod icons;

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::LazyLock;

use chrono::{Local, NaiveDate, TimeZone};
use masscode_core::{FragmentPatch, Id, NewFragment, Snippet, SnippetPatch, SnippetQuery, Vault};
use rune::tok::type_;
use rune::{
    AppSpec, Block, CodeBlockStyle, Color, Cursor, Cx, El, GrowthSpec, Icon, Key, KeyEvent, Phase,
    PopupItem, PopupMenu, RichStyle, ScrollSpec, Span, TextEdit, Tx, col, icon, row, spacer, text,
    text_input,
};
use rune_highlights::{Highlighter, Lang};

const APP_ID: &str = "dev.masscode.rune";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Space {
    Code,
    Notes,
    Http,
    Math,
    Drawings,
    Tools,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LibraryMode {
    Inbox,
    Favorites,
    All,
    Trash,
}

struct State {
    vault: Vault,
    visible: Vec<Snippet>,
    query: TextEdit,
    editor: TextEdit,
    name_edit: TextEdit,
    fragment_label_edit: TextEdit,
    fragment_language_edit: TextEdit,
    active_space: Space,
    library_mode: LibraryMode,
    sidebar_hidden: bool,
    sidebar_width: f32,
    list_width: f32,
    selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_fragment: Option<Id>,
    dirty: bool,
    status: String,
}

impl State {
    fn open() -> Self {
        let root = std::env::var_os("MASSCODE_VAULT")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| {
                    PathBuf::from(home)
                        .join(".local")
                        .join("share")
                        .join("masscode-rune")
                        .join("markdown-vault")
                })
            })
            .unwrap_or_else(|| PathBuf::from("masscode-vault"));
        let vault = Vault::open(&root).unwrap_or_else(|error| {
            panic!(
                "could not open Markdown Vault at {}: {error}",
                root.display()
            )
        });
        let mut state = Self {
            vault,
            visible: Vec::new(),
            query: TextEdit::new(""),
            editor: TextEdit::new(""),
            name_edit: TextEdit::new(""),
            fragment_label_edit: TextEdit::new(""),
            fragment_language_edit: TextEdit::new(""),
            active_space: Space::Code,
            library_mode: LibraryMode::Inbox,
            sidebar_hidden: false,
            sidebar_width: 200.0,
            list_width: 300.0,
            selected_folder: None,
            selected_tag: None,
            selected_snippet: None,
            selected_fragment: None,
            dirty: false,
            status: "Ready".into(),
        };
        state.refresh_visible();
        state
    }

    fn refresh_visible(&mut self) {
        let search = self.query.text.trim().to_string();
        let mut query = SnippetQuery {
            search: (!search.is_empty()).then_some(search),
            tag_id: self.selected_tag,
            is_deleted: Some(0),
            ..SnippetQuery::default()
        };
        if self.selected_folder.is_some() {
            query.folder_id = self.selected_folder;
        } else {
            match self.library_mode {
                LibraryMode::Inbox => query.is_inbox = Some(true),
                LibraryMode::Favorites => query.is_favorites = Some(1),
                LibraryMode::All => {}
                LibraryMode::Trash => {
                    query.is_deleted = Some(1);
                    query.is_inbox = None;
                }
            }
        }
        if self.library_mode == LibraryMode::Trash && self.selected_folder.is_none() {
            query.folder_id = None;
            query.tag_id = None;
        }
        self.visible = self.vault.search(&query);
        if self
            .selected_snippet
            .is_none_or(|id| !self.visible.iter().any(|snippet| snippet.id == id))
        {
            let first = self.visible.first().map(|snippet| snippet.id);
            self.selected_snippet = first;
            self.load_editor_from_selection();
        }
    }

    fn select_library(&mut self, mode: LibraryMode) {
        self.library_mode = mode;
        self.selected_folder = None;
        self.selected_tag = None;
        self.refresh_visible();
    }

    fn select_folder(&mut self, id: Id) {
        self.selected_folder = Some(id);
        self.selected_tag = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    fn select_tag(&mut self, id: Id) {
        self.selected_tag = Some(id);
        self.selected_folder = None;
        self.library_mode = LibraryMode::All;
        self.refresh_visible();
    }

    fn select_space(&mut self, space: Space) {
        self.active_space = space;
    }

    fn selected(&self) -> Option<&Snippet> {
        self.selected_snippet.and_then(|id| self.vault.snippet(id))
    }

    fn select_snippet(&mut self, id: Id) {
        if self.selected_snippet == Some(id) {
            return;
        }
        if self.dirty {
            self.save_current();
        }
        self.selected_snippet = Some(id);
        self.load_editor_from_selection();
    }

    fn replace_editor_text(&mut self, value: impl Into<String>) {
        self.editor.replace_text(value.into());
        let lines = 1 + self
            .editor
            .text
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count();
        self.editor.set_blocks(vec![Block::Code; lines]);
    }

    fn load_editor_from_selection(&mut self) {
        let selected = self.selected().cloned();
        if let Some(snippet) = selected {
            let fragment = snippet.fragments.first();
            self.selected_fragment = fragment.map(|fragment| fragment.id);
            self.replace_editor_text(fragment.map_or_default(|fragment| fragment.value.as_str()));
            self.name_edit.replace_text(snippet.name.clone());
            self.fragment_label_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.label.as_str()));
            self.fragment_language_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.language.as_str()));
            self.dirty = false;
        } else {
            self.selected_fragment = None;
            self.replace_editor_text("");
            self.dirty = false;
        }
    }

    fn save_dirty_before_metadata(&mut self) -> bool {
        if self.dirty {
            self.save_current();
        }
        !self.dirty
    }

    fn rename_current(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let name = self.name_edit.text.trim().to_string();
        if name.is_empty() || name == snippet.name {
            self.name_edit.replace_text(snippet.name);
            return;
        }
        match self.vault.update_snippet(
            snippet.id,
            SnippetPatch {
                name: Some(name.clone()),
                ..SnippetPatch::default()
            },
        ) {
            Ok(()) => {
                self.status = format!("Renamed to {name}");
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
            }
            Err(error) => {
                self.status = format!("Rename failed: {error}");
                self.name_edit.replace_text(snippet.name);
            }
        }
    }

    fn save_current(&mut self) {
        if !self.dirty {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let value = self.editor.text.clone();
        let result = if let Some(fragment_id) = self.selected_fragment {
            self.vault.update_fragment(
                snippet_id,
                fragment_id,
                FragmentPatch {
                    value: Some(value),
                    ..FragmentPatch::default()
                },
            )
        } else {
            self.vault
                .create_fragment(
                    snippet_id,
                    NewFragment {
                        label: "Fragment 1".into(),
                        language: "plain_text".into(),
                        value,
                    },
                )
                .map(|_| ())
        };
        match result {
            Ok(()) => {
                self.dirty = false;
                self.status = "Saved".into();
                if self.selected_fragment.is_none()
                    && let Some(snippet) = self.vault.snippet(snippet_id)
                {
                    self.selected_fragment = snippet.fragments.first().map(|fragment| fragment.id);
                }
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Save failed: {error}"),
        }
    }

    fn new_snippet(&mut self) {
        let count = self.vault.snippets().len() + 1;
        let name = format!("Untitled snippet {count}");
        match self
            .vault
            .create_snippet(&name, self.selected_folder, self.selected_tag)
        {
            Ok(id) => {
                let _ = self.vault.create_fragment(
                    id,
                    NewFragment {
                        label: "Fragment 1".into(),
                        language: self
                            .selected_folder
                            .and_then(|folder_id| {
                                self.vault
                                    .folders()
                                    .iter()
                                    .find(|folder| folder.id == folder_id)
                            })
                            .map_or_else(
                                || "plain_text".into(),
                                |folder| folder.default_language.clone(),
                            ),
                        value: String::new(),
                    },
                );
                self.library_mode = LibraryMode::All;
                self.refresh_visible();
                self.selected_snippet = Some(id);
                self.load_editor_from_selection();
                self.status = format!("Created {name}");
            }
            Err(error) => self.status = format!("Create failed: {error}"),
        }
    }

    fn add_fragment(&mut self) {
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        if self.dirty {
            self.save_current();
        }
        let number = self
            .selected()
            .map_or(1, |snippet| snippet.fragments.len() + 1);
        match self.vault.create_fragment(
            snippet_id,
            NewFragment {
                label: format!("Fragment {number}"),
                language: "plain_text".into(),
                value: String::new(),
            },
        ) {
            Ok(fragment_id) => {
                self.selected_fragment = Some(fragment_id);
                self.replace_editor_text("");
                self.dirty = false;
                self.status = "Fragment added".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Add fragment failed: {error}"),
        }
    }

    fn select_fragment(&mut self, fragment_id: Id) {
        if self.selected_fragment == Some(fragment_id) {
            return;
        }
        if self.dirty {
            self.save_current();
        }
        self.selected_fragment = Some(fragment_id);
        let fragment_state = self.selected().and_then(|snippet| {
            snippet
                .fragments
                .iter()
                .find(|fragment| fragment.id == fragment_id)
                .map(|fragment| {
                    (
                        fragment.value.clone(),
                        fragment.label.clone(),
                        fragment.language.clone(),
                    )
                })
        });
        if let Some((value, label, language)) = fragment_state {
            self.replace_editor_text(value);
            self.fragment_label_edit.replace_text(label);
            self.fragment_language_edit.replace_text(language);
        }
        self.dirty = false;
    }

    fn apply_fragment_meta(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet_id) = self.selected_snippet else {
            return;
        };
        let Some(fragment_id) = self.selected_fragment else {
            return;
        };
        let label = self.fragment_label_edit.text.trim().to_string();
        let language = self.fragment_language_edit.text.trim().to_string();
        match self.vault.update_fragment(
            snippet_id,
            fragment_id,
            FragmentPatch {
                label: (!label.is_empty()).then_some(label),
                language: (!language.is_empty()).then_some(language),
                ..FragmentPatch::default()
            },
        ) {
            Ok(()) => {
                self.status = "Fragment metadata saved".into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet_id);
            }
            Err(error) => self.status = format!("Fragment metadata failed: {error}"),
        }
    }

    fn toggle_favorite(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let next = u8::from(snippet.is_favorites == 0);
        match self.vault.update_snippet(
            snippet.id,
            SnippetPatch {
                is_favorites: Some(next),
                ..SnippetPatch::default()
            },
        ) {
            Ok(()) => {
                self.status = if next == 1 {
                    "Added to favorites"
                } else {
                    "Removed from favorites"
                }
                .into();
                self.refresh_visible();
                self.selected_snippet = Some(snippet.id);
            }
            Err(error) => self.status = format!("Favorite failed: {error}"),
        }
    }

    fn toggle_trash(&mut self) {
        if !self.save_dirty_before_metadata() {
            return;
        }
        let Some(snippet) = self.selected().cloned() else {
            return;
        };
        let result = if snippet.is_deleted == 1 {
            self.vault.restore_snippet(snippet.id)
        } else {
            self.vault.trash_snippet(snippet.id)
        };
        match result {
            Ok(()) => {
                self.status = if snippet.is_deleted == 1 {
                    "Restored"
                } else {
                    "Moved to trash"
                }
                .into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Trash operation failed: {error}"),
        }
    }

    fn reload(&mut self) {
        if self.dirty {
            self.save_current();
        }
        match self.vault.reload() {
            Ok(()) => {
                self.status = "Vault reloaded".into();
                self.refresh_visible();
            }
            Err(error) => self.status = format!("Reload failed: {error}"),
        }
    }
}

#[derive(Clone, Copy)]
struct Mc {
    app_bg: Color,
    rail: Color,
    sidebar: Color,
    list: Color,
    editor: Color,
    border: Color,
    hover: Color,
    selected: Color,
    text: Color,
    text_strong: Color,
    muted: Color,
    faint: Color,
    accent: Color,
}

fn channel(v: u8) -> f32 {
    let v = v as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: channel(r),
        g: channel(g),
        b: channel(b),
        a: 1.0,
    }
}

static MC: LazyLock<Mc> = LazyLock::new(|| Mc {
    app_bg: rgb(33, 33, 33),
    rail: rgb(33, 33, 33),
    sidebar: rgb(33, 33, 33),
    list: rgb(46, 46, 46),
    editor: rgb(33, 33, 33),
    border: rgb(51, 51, 51),
    hover: rgb(51, 51, 51),
    selected: rgb(60, 60, 60),
    text: rgb(190, 190, 190),
    text_strong: rgb(225, 225, 225),
    muted: rgb(139, 139, 139),
    faint: rgb(105, 105, 105),
    accent: rgb(87, 157, 211),
});

fn resize_handle(key: &'static str, sidebar: bool) -> El {
    row()
        .key(key)
        .role("separator")
        .label(if sidebar {
            "Resize sidebar"
        } else {
            "Resize snippet list"
        })
        .w(7.0)
        .h_full()
        .center()
        .cursor(Cursor::ResizeColumn)
        .help("Drag to resize; double-click for the default width")
        .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
            tx.instant();
            let min = if sidebar { 120.0 } else { 150.0 };
            match d.phase {
                Phase::Down => {
                    d.data = if sidebar {
                        s.sidebar_width
                    } else {
                        s.list_width
                    }
                }
                Phase::Move => {
                    let width = (d.data + d.dx).clamp(min, 520.0).round();
                    if sidebar {
                        s.sidebar_width = width;
                    } else {
                        s.list_width = width;
                    }
                }
                Phase::Up if d.cancelled() => {
                    if sidebar {
                        s.sidebar_width = d.data;
                    } else {
                        s.list_width = d.data;
                    }
                }
                Phase::Up => {}
            }
        })
        .on_double_press(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            if sidebar {
                s.sidebar_width = 200.0;
            } else {
                s.list_width = 300.0;
            }
        })
        .child(row().w(1.0).h_full().fill(MC.border))
}

fn divider_vertical(key: &'static str) -> El {
    row().key(key).w(1.0).h_full().fill(MC.border)
}

fn divider_horizontal(key: &'static str) -> El {
    row().key(key).h(1.0).w_full().fill(MC.border)
}

fn rail_button(
    key: &'static str,
    glyph: &'static Icon,
    label: &'static str,
    space: Space,
    active: Space,
) -> El {
    let selected = active == space;
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(42.0, 42.0)
        .center()
        .radius(10.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_press(move |s: &mut State, _: &mut Tx| s.select_space(space))
        .child(icon(glyph, 21.0).color(if selected { MC.text_strong } else { MC.muted }))
}

fn space_rail(s: &State) -> El {
    col()
        .key("space-rail")
        .w(72.0)
        .h_full()
        .fill(MC.rail)
        .py(8.0)
        .gap(2.0)
        .child(rail_button(
            "space-code",
            &icons::CODE,
            "Code snippets",
            Space::Code,
            s.active_space,
        ))
        .child(rail_button(
            "space-notes",
            &icons::NOTEBOOK,
            "Notes",
            Space::Notes,
            s.active_space,
        ))
        .child(rail_button(
            "space-http",
            &icons::SEND,
            "HTTP client",
            Space::Http,
            s.active_space,
        ))
        .child(rail_button(
            "space-math",
            &icons::CALCULATOR,
            "Math",
            Space::Math,
            s.active_space,
        ))
        .child(rail_button(
            "space-drawings",
            &icons::PEN_TOOL,
            "Drawings",
            Space::Drawings,
            s.active_space,
        ))
        .child(rail_button(
            "space-tools",
            &icons::BLOCKS,
            "Tools",
            Space::Tools,
            s.active_space,
        ))
        .child(spacer())
        .child(
            row()
                .key("open-preferences")
                .role("button")
                .label("Preferences")
                .help("Preferences")
                .focusable(true)
                .size(42.0, 42.0)
                .center()
                .radius(10.0)
                .hover(MC.hover)
                .press(MC.selected)
                .on_press(|s: &mut State, _: &mut Tx| {
                    s.status = "Preferences are not ported yet".into()
                })
                .child(icon(&icons::SETTINGS, 21.0).color(MC.muted)),
        )
}

fn small_icon_button(
    key: String,
    glyph: &'static Icon,
    label: &'static str,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .size(24.0, 24.0)
        .center()
        .radius(5.0)
        .hover(MC.hover)
        .press(MC.selected)
        .on_press(on_press)
        .child(icon(glyph, 14.0).color(MC.muted))
}

fn sidebar_row(
    key: String,
    glyph: &'static Icon,
    title: String,
    selected: bool,
    indent: f32,
    icon_color: Color,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .w_full()
        .h(28.0)
        .px(8.0 + indent)
        .center_y()
        .gap(8.0)
        .radius(6.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .press(MC.selected)
        .on_press(on_press)
        .child(icon(glyph, 15.0).color(icon_color))
        .child(
            text(title)
                .font(type_::BODY)
                .color(if selected { MC.text_strong } else { MC.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn sidebar_heading(label: &'static str, action_key: &'static str) -> El {
    row()
        .key(format!("heading-{label}"))
        .w_full()
        .h(24.0)
        .px(8.0)
        .center_y()
        .child(text(label).font(type_::SECTION).color(MC.faint).grow(1.0))
        .child(small_icon_button(
            action_key.into(),
            &icons::PLUS,
            "Add",
            |s: &mut State, _: &mut Tx| {
                s.status = "Creation dialogs are not ported yet".into();
            },
        ))
}

fn folder_color(name: &str) -> Color {
    let lower = name.to_ascii_lowercase();
    if lower.contains("javascript") || lower == "js" {
        rgb(240, 219, 79)
    } else if lower.contains("typescript") || lower == "ts" {
        rgb(87, 157, 211)
    } else if lower.contains("python") {
        rgb(82, 162, 197)
    } else if lower.contains("css") || lower.contains("html") {
        rgb(147, 105, 184)
    } else if lower.contains("go") {
        rgb(85, 190, 204)
    } else if lower.contains("shell") {
        rgb(126, 190, 108)
    } else if lower.contains("api") {
        rgb(222, 151, 83)
    } else {
        MC.muted
    }
}

fn folder_rows(s: &State, parent: Option<Id>, depth: f32) -> Vec<El> {
    let mut folders = s
        .vault
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == parent)
        .cloned()
        .collect::<Vec<_>>();
    folders.sort_by_key(|folder| folder.order_index);
    let mut rows = Vec::new();
    for folder in folders {
        let id = folder.id;
        let name = folder.name.clone();
        let color = folder_color(&name);
        rows.push(sidebar_row(
            format!("folder-{id}"),
            &icons::FOLDER,
            name,
            s.selected_folder == Some(id),
            depth * 13.0,
            color,
            move |s: &mut State, _: &mut Tx| s.select_folder(id),
        ));
        if folder.is_open == 1 {
            rows.extend(folder_rows(s, Some(id), depth + 1.0));
        }
    }
    rows
}

fn sidebar(s: &State) -> El {
    if s.sidebar_hidden {
        return col()
            .key("sidebar")
            .w(0.0)
            .h_full()
            .fill(Color::TRANSPARENT);
    }

    let library_rows = col()
        .key("library-rows")
        .w_full()
        .gap(1.0)
        .child(sidebar_row(
            "library-inbox".into(),
            &icons::INBOX,
            "Inbox".into(),
            s.selected_folder.is_none()
                && s.selected_tag.is_none()
                && s.library_mode == LibraryMode::Inbox,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Inbox),
        ))
        .child(sidebar_row(
            "library-favorites".into(),
            &icons::STAR,
            "Favorites".into(),
            s.selected_folder.is_none()
                && s.selected_tag.is_none()
                && s.library_mode == LibraryMode::Favorites,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Favorites),
        ))
        .child(sidebar_row(
            "library-all".into(),
            &icons::LIBRARY,
            "All Snippets".into(),
            s.selected_folder.is_none()
                && s.selected_tag.is_none()
                && s.library_mode == LibraryMode::All,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::All),
        ))
        .child(sidebar_row(
            "library-trash".into(),
            &icons::TRASH,
            "Trash".into(),
            s.library_mode == LibraryMode::Trash,
            0.0,
            MC.muted,
            |s: &mut State, _: &mut Tx| s.select_library(LibraryMode::Trash),
        ));

    let mut folder_col = col().key("folder-rows").w_full().gap(1.0);
    for row_el in folder_rows(s, None, 0.0) {
        folder_col = folder_col.child(row_el);
    }

    let mut tag_col = col().key("tag-rows").w_full().gap(1.0);
    for tag in s.vault.tags() {
        let id = tag.id;
        tag_col = tag_col.child(sidebar_row(
            format!("tag-{id}"),
            &icons::TAG,
            tag.name.clone(),
            s.selected_tag == Some(id),
            0.0,
            MC.muted,
            move |s: &mut State, _: &mut Tx| s.select_tag(id),
        ));
    }

    col()
        .key("sidebar")
        .w(if s.sidebar_hidden {
            0.0
        } else {
            s.sidebar_width
        })
        .h_full()
        .fill(if s.sidebar_hidden {
            Color::TRANSPARENT
        } else {
            MC.sidebar
        })
        .px(5.0)
        .py(8.0)
        .gap(2.0)
        .child(
            row()
                .key("sidebar-title")
                .h(28.0)
                .px(8.0)
                .center_y()
                .child(
                    text("Code Snippets")
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0),
                )
                .child(small_icon_button(
                    "import-vault".into(),
                    &icons::UPLOAD,
                    "Import",
                    |s: &mut State, _: &mut Tx| s.status = "Import is not ported yet".into(),
                )),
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
                            text("LIBRARY")
                                .font(type_::SECTION)
                                .color(MC.faint)
                                .px(8.0)
                                .h(22.0),
                        )
                        .child(library_rows),
                )
                .child(
                    col()
                        .w_full()
                        .gap(1.0)
                        .child(sidebar_heading("FOLDERS", "add-folder"))
                        .child(folder_col),
                ),
        )
        .child(divider_horizontal("sidebar-tags-divider"))
        .child(
            col()
                .w_full()
                .h(180.0)
                .gap(1.0)
                .py(4.0)
                .child(sidebar_heading("TAGS", "add-tag"))
                .child(
                    col()
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(tag_col),
                ),
        )
        .child(
            row()
                .key("sidebar-version")
                .h(18.0)
                .px(8.0)
                .child(text("v6.4.0").font(type_::LABEL).color(MC.faint)),
        )
}

fn format_date(ms: u64) -> String {
    Local
        .timestamp_millis_opt(ms as i64)
        .single()
        .map_or_else(|| "-".into(), |date| date.format("%d.%m.%Y").to_string())
}

fn snippet_context_menu(favorited: bool, in_trash: bool) -> PopupMenu {
    let mut menu = PopupMenu::new();
    if !in_trash {
        menu = menu
            .item(PopupItem::new(
                "favorite",
                if favorited {
                    "Remove from Favorites"
                } else {
                    "Add to Favorites"
                },
            ))
            .separator()
            .item(PopupItem::new("reveal", "Reveal in File Manager").enabled(false))
            .item(PopupItem::new("copy", "Copy Snippet").enabled(false))
            .item(PopupItem::new("copy-link", "Copy Snippet Link").enabled(false))
            .separator()
            .item(PopupItem::new("duplicate", "Duplicate").enabled(false));
    }
    menu = menu.item(
        PopupItem::new("trash", if in_trash { "Delete" } else { "Move to Trash" })
            .enabled(!in_trash),
    );
    if in_trash {
        menu = menu.item(PopupItem::new("restore", "Restore"));
    }
    menu
}

fn snippet_row(s: &State, index: usize) -> El {
    let snippet = &s.visible[index];
    let id = snippet.id;
    let selected = s.selected_snippet == Some(id);
    let location = snippet
        .folder_id
        .and_then(|folder_id| {
            s.vault
                .folders()
                .iter()
                .find(|folder| folder.id == folder_id)
        })
        .map_or_else(
            || {
                if snippet.is_deleted == 1 {
                    "Trash".into()
                } else {
                    "Inbox".into()
                }
            },
            |folder| folder.name.clone(),
        );
    let favorited = snippet.is_favorites == 1;
    let in_trash = s.library_mode == LibraryMode::Trash;
    let card = col()
        .key(format!("snippet-card-{id}"))
        .role("listitem")
        .label(snippet.name.clone())
        .focusable(true)
        .w_full()
        .h_full()
        .px(10.0)
        .py(7.0)
        .gap(6.0)
        .radius(6.0)
        .fill(if selected {
            MC.selected
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected { MC.selected } else { MC.hover })
        .on_press(move |s: &mut State, _: &mut Tx| s.select_snippet(id))
        .on_secondary_press(move |s: &mut State, press, tx: &mut Tx| {
            s.select_snippet(id);
            tx.popup_menu(
                snippet_context_menu(favorited, in_trash),
                press,
                move |s: &mut State, picked, _: &mut Tx| match picked {
                    Some("favorite") => s.toggle_favorite(),
                    Some("trash") | Some("restore") => s.toggle_trash(),
                    _ => {}
                },
            );
        })
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    text(snippet.name.clone())
                        .font(type_::BODY)
                        .color(MC.text_strong)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(if snippet.is_favorites == 1 {
                    icon(&icons::STAR, 12.0).color(rgb(230, 190, 80))
                } else {
                    text("").font(type_::LABEL)
                }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(text(location).font(type_::LABEL).color(MC.faint).grow(1.0))
                .child(
                    text(format_date(snippet.created_at))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        );
    col()
        .key(format!("snippet-row-{id}"))
        .w_full()
        .h(61.0)
        .px(8.0)
        .child(card.h(60.0))
        .child(row().h(1.0).w_full().fill(if selected {
            Color::TRANSPARENT
        } else {
            MC.border
        }))
}

fn search_placeholder(s: &State) -> String {
    if let Some(id) = s.selected_folder {
        if let Some(folder) = s.vault.folders().iter().find(|folder| folder.id == id) {
            return format!("Search in {}", folder.name);
        }
    }
    match s.library_mode {
        LibraryMode::Inbox => "Search in Inbox".into(),
        LibraryMode::Favorites => "Search in Favorites".into(),
        LibraryMode::All => "Search in All Snippets".into(),
        LibraryMode::Trash => "Search in Trash".into(),
    }
}

fn snippet_list(s: &State) -> El {
    let placeholder = search_placeholder(s);
    let search = text_input(&s.query, type_::BODY)
        .key("search")
        .label("Search snippets")
        .placeholder(placeholder, MC.faint)
        .single_line()
        .color(MC.text_strong)
        .w(0.0)
        .grow(1.0)
        .h(26.0)
        .px(2.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, _: &mut Tx| s.refresh_visible());

    let rows = col()
        .key("snippet-rows")
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.visible.len(),
            61.0,
            |s: &State, index| format!("snippet-{}", s.visible[index].id).into(),
            move |s: &State, index| snippet_row(s, index),
        );

    col()
        .key("snippet-list")
        .w(s.list_width)
        .h_full()
        .fill(MC.list)
        .child(
            row()
                .key("snippet-list-search")
                .w_full()
                .h(37.0)
                .px(10.0)
                .center_y()
                .gap(7.0)
                .child(icon(&icons::SEARCH, 14.0).color(MC.faint))
                .child(search)
                .child(if s.query.text.is_empty() {
                    text("").font(type_::LABEL)
                } else {
                    small_icon_button(
                        "clear-search".into(),
                        &icons::X,
                        "Clear search",
                        |s: &mut State, _: &mut Tx| {
                            s.query.replace_text("");
                            s.refresh_visible();
                        },
                    )
                })
                .child(small_icon_button(
                    "new-snippet".into(),
                    &icons::PLUS,
                    "New snippet",
                    |s: &mut State, _: &mut Tx| s.new_snippet(),
                )),
        )
        .child(divider_horizontal("list-header-divider"))
        .child(if s.visible.is_empty() {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .child(text("No snippets").font(type_::BODY).color(MC.muted))
        } else {
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows)
        })
}

fn syntax_color(token: &str) -> Color {
    if token.starts_with("comment") {
        rgb(106, 153, 85)
    } else if token.starts_with("string") {
        rgb(206, 145, 120)
    } else if token.starts_with("number") || token.starts_with("constant") {
        rgb(181, 206, 168)
    } else if token.starts_with("keyword") || token.starts_with("control") {
        rgb(87, 157, 211)
    } else if token.starts_with("type")
        || token.starts_with("entity")
        || token.starts_with("constructor")
    {
        rgb(78, 201, 176)
    } else if token.starts_with("function") || token.starts_with("support.function") {
        rgb(220, 220, 170)
    } else if token.starts_with("property")
        || token.starts_with("attribute")
        || token.starts_with("variable")
    {
        rgb(156, 220, 254)
    } else if token.starts_with("operator") || token.starts_with("punctuation") {
        rgb(212, 212, 212)
    } else {
        MC.text
    }
}

thread_local! {
    static HIGHLIGHTER: RefCell<Highlighter> = RefCell::new(Highlighter::new());
    static HIGHLIGHT_CACHE: RefCell<Option<(u64, String, Vec<Span>)>> = const { RefCell::new(None) };
}

fn syntax_spans(source: &str, language: &str) -> Vec<Span> {
    let normalized = match language {
        "plain_text" | "plaintext" | "text" => "text",
        "shell" => "bash",
        other => other,
    };
    let mut hash = DefaultHasher::new();
    source.hash(&mut hash);
    let key = hash.finish();
    if let Some(cached) = HIGHLIGHT_CACHE.with(|cache| {
        cache
            .borrow()
            .as_ref()
            .filter(|(cached_key, cached_language, _)| {
                *cached_key == key && cached_language == normalized
            })
            .map(|(_, _, spans)| spans.clone())
    }) {
        return cached;
    }
    let Some(lang) = Lang::from_name(normalized) else {
        return Vec::new();
    };
    let spans = HIGHLIGHTER.with(|highlighter| {
        highlighter
            .borrow_mut()
            .highlight(lang, source)
            .into_iter()
            .map(|(range, token)| {
                Span::new(range.start, range.end).color(syntax_color(token.name()))
            })
            .collect::<Vec<_>>()
    });
    HIGHLIGHT_CACHE.with(|cache| {
        *cache.borrow_mut() = Some((key, normalized.to_owned(), spans.clone()));
    });
    spans
}

fn line_col(source: &str, position: usize) -> (usize, usize) {
    let position = position.min(source.len());
    let before = &source[..position];
    let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(1, |tail| tail.chars().count() + 1);
    (line, column)
}

fn fragment_tab(label: String, id: Id, selected: bool) -> El {
    row()
        .key(format!("fragment-tab-{id}"))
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
        .child(text(label).font(type_::BODY).color(if selected {
            MC.text_strong
        } else {
            MC.muted
        }))
        .child(icon(&icons::X, 10.0).color(MC.faint))
}

fn editor_header(s: &State, snippet: &Snippet) -> El {
    let mut tabs = row().key("fragment-tabs").center_y().gap(2.0);
    for fragment in &snippet.fragments {
        tabs = tabs.child(fragment_tab(
            fragment.label.clone(),
            fragment.id,
            s.selected_fragment == Some(fragment.id),
        ));
    }
    tabs = tabs.child(small_icon_button(
        "add-fragment".into(),
        &icons::PLUS,
        "Add fragment",
        |s: &mut State, _: &mut Tx| s.add_fragment(),
    ));

    let name = text_input(&s.name_edit, type_::BODY)
        .key("snippet-name")
        .label("Snippet name")
        .placeholder("Untitled snippet", MC.faint)
        .single_line()
        .color(MC.text_strong)
        .w(340.0)
        .h(26.0)
        .px(2.0)
        .fill(Color::TRANSPARENT)
        .on_edit(|s: &mut State| &mut s.name_edit)
        .on_submit(|s: &mut State, _: &mut Tx| s.rename_current());

    col()
        .key("editor-header")
        .w_full()
        .child(
            row()
                .w_full()
                .h(36.0)
                .px(12.0)
                .center_y()
                .gap(4.0)
                .child(name)
                .child(spacer())
                .child(small_icon_button(
                    "editor-image".into(),
                    &icons::IMAGE,
                    "Screenshot preview",
                    |s: &mut State, _: &mut Tx| {
                        s.status = "Screenshot preview is not ported yet".into()
                    },
                ))
                .child(small_icon_button(
                    "editor-description".into(),
                    &icons::TEXT,
                    "Add description",
                    |s: &mut State, _: &mut Tx| s.status = "Descriptions are not ported yet".into(),
                ))
                .child(small_icon_button(
                    "toggle-sidebar".into(),
                    &icons::PANEL_LEFT,
                    "Hide sidebar",
                    |s: &mut State, _: &mut Tx| s.sidebar_hidden = !s.sidebar_hidden,
                ))
                .child(small_icon_button(
                    "toggle-secondary".into(),
                    &icons::PANEL_RIGHT,
                    "Secondary sidebar",
                    |s: &mut State, _: &mut Tx| {
                        s.status = "AI secondary sidebar is not ported yet".into()
                    },
                )),
        )
        .child(divider_horizontal("editor-title-divider"))
        .child(
            row()
                .w_full()
                .h(32.0)
                .px(8.0)
                .center_y()
                .child(tabs)
                .child(spacer())
                .child(
                    text(if s.dirty { "Unsaved" } else { "" })
                        .font(type_::LABEL)
                        .color(if s.dirty { MC.accent } else { MC.faint }),
                ),
        )
        .child(divider_horizontal("editor-tabs-divider"))
}

fn editor_footer(s: &State, snippet: &Snippet) -> El {
    let fragment = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first());
    let language = fragment.map_or("Plain Text".into(), |fragment| {
        let lower = fragment.language.replace('_', " ");
        let mut chars = lower.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().collect::<String>() + chars.as_str()
        })
    });
    let (line, column) = line_col(&s.editor.text, s.editor.focus);
    col()
        .key("editor-footer")
        .w_full()
        .child(divider_horizontal("editor-footer-divider"))
        .child(
            row()
                .w_full()
                .h(22.0)
                .px(12.0)
                .center_y()
                .child(text(language).font(type_::LABEL).color(MC.faint).grow(1.0))
                .child(
                    text(format!("Ln {line}, Col {column}"))
                        .font(type_::LABEL)
                        .color(MC.faint),
                ),
        )
}

fn detail(s: &State) -> El {
    let Some(snippet) = s.selected().cloned() else {
        return col()
            .key("empty-detail")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center()
            .fill(MC.editor)
            .child(
                text("No snippet selected")
                    .font(type_::TITLE)
                    .color(MC.text),
            )
            .child(
                text("Create a snippet or choose one from the list.")
                    .font(type_::BODY)
                    .color(MC.muted),
            );
    };

    let language = snippet
        .fragments
        .iter()
        .find(|fragment| s.selected_fragment == Some(fragment.id))
        .or_else(|| snippet.fragments.first())
        .map_or("text", |fragment| fragment.language.as_str());
    let spans = syntax_spans(&s.editor.text, language);
    let editor = text_input(&s.editor, type_::BODY.mono().lh(20.0))
        .key("snippet-editor")
        .label("Snippet editor")
        .placeholder("", MC.faint)
        .color(MC.text)
        .caret(MC.text_strong, MC.accent.alpha(0.25))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .py(8.0)
        .fill(MC.editor)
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
        .on_edit(|s: &mut State| &mut s.editor)
        .on_input_change(|s: &mut State, _: &mut Tx| {
            s.dirty = true;
            s.status = "Unsaved changes".into();
        });

    col()
        .key("detail")
        .w(0.0)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(MC.editor)
        .child(editor_header(s, &snippet))
        .child(editor)
        .child(editor_footer(s, &snippet))
}

fn space_placeholder(space: Space) -> El {
    let (title, description) = match space {
        Space::Code => ("Code", "Snippet workspace"),
        Space::Notes => ("Notes", "Markdown notes workspace"),
        Space::Http => ("HTTP", "HTTP client workspace"),
        Space::Math => ("Math", "Calculation notebook workspace"),
        Space::Drawings => ("Drawings", "Drawing workspace"),
        Space::Tools => ("Tools", "Developer tools workspace"),
    };
    col()
        .key("space-placeholder")
        .w(0.0)
        .grow(1.0)
        .h_full()
        .center()
        .gap(8.0)
        .fill(MC.editor)
        .child(text(title).font(type_::TITLE).color(MC.text_strong))
        .child(
            text(format!("{description} is being ported."))
                .font(type_::BODY)
                .color(MC.muted),
        )
}

fn view(s: &State, _cx: &mut Cx<State>) -> El {
    let content = if s.active_space == Space::Code {
        row()
            .key("code-space")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(sidebar(s))
            .child(resize_handle("sidebar-resize", true))
            .child(snippet_list(s))
            .child(resize_handle("list-resize", false))
            .child(detail(s))
    } else {
        row()
            .key("unported-space")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(space_placeholder(s.active_space))
    };

    row()
        .key("app")
        .w_full()
        .h_full()
        .fill(MC.app_bg)
        .child(space_rail(s))
        .child(divider_vertical("rail-divider"))
        .child(content)
}

fn seed_snippet(
    s: &mut State,
    name: &str,
    folder: Option<Id>,
    tag: Option<Id>,
    label: &str,
    language: &str,
    value: &str,
) -> Id {
    let snippet = s
        .vault
        .create_snippet(name, folder, tag)
        .expect("demo snippet");
    s.vault
        .create_fragment(
            snippet,
            NewFragment {
                label: label.into(),
                language: language.into(),
                value: value.into(),
            },
        )
        .expect("demo fragment");
    snippet
}

fn seed_demo(s: &mut State) {
    if !s.vault.snippets().is_empty() {
        s.refresh_visible();
        return;
    }

    let javascript = s
        .vault
        .create_folder("JavaScript", None)
        .expect("demo folder");
    let typescript = s
        .vault
        .create_folder("TypeScript", None)
        .expect("demo folder");
    s.vault.create_folder("Python", None).expect("demo folder");
    s.vault
        .create_folder("CSS & HTML", None)
        .expect("demo folder");
    s.vault.create_folder("Go", None).expect("demo folder");
    s.vault.create_folder("Shell", None).expect("demo folder");
    s.vault
        .create_folder("Blog API", None)
        .expect("demo folder");
    let api = s.vault.create_tag("api").expect("demo tag");
    s.vault.create_tag("async").expect("demo tag");
    s.vault.create_tag("concurrency").expect("demo tag");
    s.vault.create_tag("devops").expect("demo tag");
    let pattern = s.vault.create_tag("pattern").expect("demo tag");

    seed_snippet(
        s,
        "API Response Example",
        Some(typescript),
        Some(api),
        "response",
        "typescript",
        "interface ApiResponse<T> {\n  data: T\n  status: number\n  message?: string\n}\n\nexport function ok<T>(data: T): ApiResponse<T> {\n  return { data, status: 200 }\n}",
    );
    seed_snippet(
        s,
        "Discriminated Union Helpers",
        Some(typescript),
        None,
        "helpers",
        "typescript",
        "type Result<T, E> =\n  | { ok: true; value: T }\n  | { ok: false; error: E }\n\nexport const isOk = <T, E>(result: Result<T, E>) => result.ok",
    );
    seed_snippet(
        s,
        "Retry with Exponential Backoff",
        Some(typescript),
        Some(api),
        "retry",
        "typescript",
        "export async function retry<T>(fn: () => Promise<T>, tries = 3): Promise<T> {\n  let delay = 100\n  for (let attempt = 1; attempt <= tries; attempt++) {\n    try {\n      return await fn()\n    } catch (error) {\n      if (attempt === tries) throw error\n      await new Promise(resolve => setTimeout(resolve, delay))\n      delay *= 2\n    }\n  }\n  throw new Error('unreachable')\n}",
    );
    seed_snippet(
        s,
        "Command Pattern with Undo",
        Some(typescript),
        Some(pattern),
        "command",
        "typescript",
        "interface Command {\n  execute(): void\n  undo(): void\n}\n\nclass CommandHistory {\n  private commands: Command[] = []\n\n  run(command: Command) {\n    command.execute()\n    this.commands.push(command)\n  }\n}",
    );
    seed_snippet(
        s,
        "Type-Safe Config Loader",
        Some(typescript),
        None,
        "config",
        "typescript",
        "type ConfigSchema<T> = {\n  [K in keyof T]: (value: string | undefined) => T[K]\n}\n\nexport function loadConfig<T>(schema: ConfigSchema<T>): T {\n  return Object.fromEntries(\n    Object.entries(schema).map(([key, parse]) => [key, parse(process.env[key])]),\n  ) as T\n}",
    );
    let plugin_system = seed_snippet(
        s,
        "Plugin System",
        Some(typescript),
        Some(pattern),
        "pattern",
        "typescript",
        "interface PluginContext {\n  config: Record<string, unknown>\n  hooks: HookRegistry\n  logger: Logger\n}\n\ninterface Plugin {\n  name: string\n  version: string\n  setup(ctx: PluginContext): void | Promise<void>\n  teardown?(): void | Promise<void>\n}\n\ntype HookCallback = (...args: any[]) => any | Promise<any>\n\nclass HookRegistry {\n  private hooks = new Map<string, HookCallback[]>()\n\n  register(name: string, callback: HookCallback) {\n    if (!this.hooks.has(name)) {\n      this.hooks.set(name, [])\n    }\n    this.hooks.get(name)!.push(callback)\n  }\n\n  async call<T = void>(name: string, ...args: any[]): Promise<T[]> {\n    const callbacks = this.hooks.get(name) ?? []\n    const results: T[] = []\n    for (const cb of callbacks) {\n      results.push(await cb(...args))\n    }\n    return results\n  }\n\n  async waterfall<T>(name: string, initial: T): Promise<T> {\n    let value = initial\n    for (const cb of this.hooks.get(name) ?? []) {\n      value = await cb(value)\n    }\n    return value\n  }\n}",
    );
    seed_snippet(
        s,
        "Mapped Types Utilities",
        Some(typescript),
        None,
        "types",
        "typescript",
        "type Mutable<T> = {\n  -readonly [K in keyof T]: T[K]\n}\n\ntype Nullable<T> = {\n  [K in keyof T]: T[K] | null\n}",
    );
    seed_snippet(
        s,
        "Type Guards Collection",
        Some(typescript),
        None,
        "guards",
        "typescript",
        "export const isString = (value: unknown): value is string => typeof value === 'string'\nexport const isNumber = (value: unknown): value is number => typeof value === 'number'\nexport const isRecord = (value: unknown): value is Record<string, unknown> =>\n  typeof value === 'object' && value !== null && !Array.isArray(value)",
    );
    seed_snippet(
        s,
        "Middleware Pipeline",
        Some(typescript),
        Some(pattern),
        "pipeline",
        "typescript",
        "type Middleware<T> = (ctx: T, next: () => Promise<void>) => Promise<void>\n\nexport function compose<T>(middleware: Middleware<T>[]): (ctx: T) => Promise<void> {\n  return async ctx => {\n    const dispatch = async (index: number): Promise<void> => {\n      if (index >= middleware.length) return\n      await middleware[index](ctx, () => dispatch(index + 1))\n    }\n    await dispatch(0)\n  }\n}",
    );
    seed_snippet(
        s,
        "Type-Safe Router",
        Some(typescript),
        None,
        "router",
        "typescript",
        "type Route<Path extends string, Params> = {\n  path: Path\n  parse: (input: string) => Params | null\n}\n\nexport function route<Path extends string, Params>(route: Route<Path, Params>) {\n  return route\n}",
    );
    seed_snippet(
        s,
        "Observable Store",
        Some(typescript),
        Some(pattern),
        "store",
        "typescript",
        "type Listener<T> = (value: T) => void\n\nexport class Store<T> {\n  private listeners = new Set<Listener<T>>()\n\n  constructor(private value: T) {}\n\n  subscribe(listener: Listener<T>) {\n    this.listeners.add(listener)\n    return () => this.listeners.delete(listener)\n  }\n}",
    );
    seed_snippet(
        s,
        "Async Queue",
        Some(typescript),
        Some(api),
        "queue",
        "typescript",
        "export class AsyncQueue<T> {\n  private queue: T[] = []\n  private waiting: Array<(value: T) => void> = []\n\n  push(value: T) {\n    const resolve = this.waiting.shift()\n    if (resolve) resolve(value)\n    else this.queue.push(value)\n  }\n}",
    );
    seed_snippet(
        s,
        "Branded Types",
        Some(typescript),
        None,
        "brand",
        "typescript",
        "declare const brand: unique symbol\n\ntype Brand<T, Name extends string> = T & { readonly [brand]: Name }\n\ntype UserId = Brand<string, 'UserId'>\ntype Email = Brand<string, 'Email'>",
    );
    seed_snippet(
        s,
        "Debounce Search Input",
        Some(javascript),
        None,
        "debounce",
        "javascript",
        "function debounce(fn, delay) {\n  let timer\n  return (...args) => {\n    clearTimeout(timer)\n    timer = setTimeout(() => fn(...args), delay)\n  }\n}",
    );

    let demo_time = |day: u32| {
        NaiveDate::from_ymd_opt(2026, 3, day)
            .and_then(|date| date.and_hms_opt(12, 0, 0))
            .expect("demo date")
            .and_utc()
            .timestamp_millis() as u64
    };
    for (name, day) in [
        ("API Response Example", 28),
        ("Discriminated Union Helpers", 27),
        ("Retry with Exponential Backoff", 25),
        ("Command Pattern with Undo", 23),
        ("Type-Safe Config Loader", 22),
        ("Plugin System", 20),
        ("Mapped Types Utilities", 19),
        ("Type Guards Collection", 17),
        ("Middleware Pipeline", 16),
        ("Type-Safe Router", 14),
        ("Observable Store", 13),
        ("Async Queue", 11),
        ("Branded Types", 10),
    ] {
        let id = s
            .vault
            .snippets()
            .iter()
            .find(|snippet| snippet.name == name)
            .expect("demo snippet")
            .id;
        let timestamp = demo_time(day);
        s.vault
            .set_snippet_times(id, timestamp, timestamp)
            .expect("demo timestamp");
    }

    s.selected_folder = Some(typescript);
    s.selected_tag = None;
    s.refresh_visible();
    s.selected_snippet = Some(plugin_system);
    s.load_editor_from_selection();
    s.status = "Demo vault seeded".into();
}

fn on_key(s: &mut State, ev: &KeyEvent, _: &mut Tx) -> bool {
    match ev.key {
        Key::Command('s') => {
            s.save_current();
            true
        }
        Key::Command('n') => {
            s.new_snippet();
            true
        }
        Key::Command('r') => {
            s.reload();
            true
        }
        Key::Command('b') => {
            s.sidebar_hidden = !s.sidebar_hidden;
            true
        }
        Key::Delete => {
            s.toggle_trash();
            true
        }
        _ => false,
    }
}

fn main() {
    rune::set_app_id(APP_ID);
    rune::run(AppSpec::<State> {
        scenes: &[("demo", seed_demo)],
        on_key: Some(on_key),
        ..AppSpec::new("massCode", (1180.0, 760.0), State::open, view)
    });
}
