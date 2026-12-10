//! Native massCode rewrite vertical slice: Markdown Vault storage in Rust and a Rune desktop UI.
//! Run with `cargo run -p masscode-app`; headless proof: `cargo run -p masscode-app -- --scene demo --snap masscode.png`.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use masscode_core::{FragmentPatch, Id, NewFragment, Snippet, SnippetPatch, SnippetQuery, Vault};
use rune::tok::{self, radius, space, type_};
use rune::{
    AppSpec, Color, Cx, El, GrowthSpec, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, spacer,
    text, text_input,
};

const APP_ID: &str = "dev.masscode.rune";

struct State {
    vault: Vault,
    visible: Vec<Snippet>,
    query: TextEdit,
    editor: TextEdit,
    name_edit: TextEdit,
    fragment_label_edit: TextEdit,
    fragment_language_edit: TextEdit,
    selected_folder: Option<Id>,
    selected_tag: Option<Id>,
    selected_snippet: Option<Id>,
    selected_fragment: Option<Id>,
    show_trash: bool,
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
            selected_folder: None,
            selected_tag: None,
            selected_snippet: None,
            selected_fragment: None,
            show_trash: false,
            dirty: false,
            status: "Ready".into(),
        };
        state.refresh_visible();
        state
    }

    fn refresh_visible(&mut self) {
        let search = self.query.text.trim().to_string();
        let result = self.vault.search(&SnippetQuery {
            search: (!search.is_empty()).then_some(search),
            folder_id: if self.show_trash {
                None
            } else {
                self.selected_folder
            },
            tag_id: self.selected_tag,
            is_deleted: Some(u8::from(self.show_trash)),
            is_inbox: (self.selected_folder.is_none() && !self.show_trash).then_some(true),
            ..SnippetQuery::default()
        });
        self.visible = result;
        if self
            .selected_snippet
            .is_none_or(|id| !self.visible.iter().any(|snippet| snippet.id == id))
        {
            let first = self.visible.first().map(|snippet| snippet.id);
            self.selected_snippet = first;
            self.load_editor_from_selection();
        }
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

    fn load_editor_from_selection(&mut self) {
        let selected = self.selected().cloned();
        if let Some(snippet) = selected {
            let fragment = snippet.fragments.first();
            self.selected_fragment = fragment.map(|fragment| fragment.id);
            self.editor
                .replace_text(fragment.map_or_default(|fragment| fragment.value.as_str()));
            self.name_edit.replace_text(snippet.name.clone());
            self.fragment_label_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.label.as_str()));
            self.fragment_language_edit
                .replace_text(fragment.map_or_default(|fragment| fragment.language.as_str()));
            self.dirty = false;
        } else {
            self.selected_fragment = None;
            self.editor.replace_text("");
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
                self.show_trash = false;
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
                self.editor.replace_text("");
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
            self.editor.replace_text(value);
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

fn action_button(
    key: &'static str,
    label: &'static str,
    emphasized: bool,
    t: tok::Theme,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let accent = tok::accent(0, true);
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .px(space::S3)
        .center()
        .radius(radius::SM)
        .fill(if emphasized { accent } else { t.control_off })
        .hover(t.hover)
        .press(t.press)
        .on_press(on_press)
        .child(
            text(label)
                .font(type_::LABEL)
                .color(if emphasized { Color::WHITE } else { t.text })
                .a11y_hidden(),
        )
}

fn nav_row(
    key: String,
    title: String,
    count: usize,
    selected: bool,
    t: tok::Theme,
    accent: Color,
    on_press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .w_full()
        .h(30.0)
        .px(space::S2)
        .center_y()
        .gap(space::S2)
        .radius(radius::SM)
        .fill(if selected {
            accent.alpha(0.20)
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected {
            Color::TRANSPARENT
        } else {
            t.hover
        })
        .on_press(on_press)
        .child(
            text(title)
                .font(type_::BODY)
                .color(if selected { accent } else { t.text })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(count.to_string())
                .font(type_::LABEL)
                .color(t.text_secondary),
        )
}

fn snippet_row(s: &State, index: usize, t: tok::Theme, accent: Color) -> El {
    let snippet = &s.visible[index];
    let id = snippet.id;
    let selected = s.selected_snippet == Some(id);
    let language = snippet
        .fragments
        .first()
        .map_or("empty", |fragment| fragment.language.as_str());
    let fragment_count = snippet.fragments.len();
    let tag_names = snippet
        .tags
        .iter()
        .filter_map(|tag_id| s.vault.tags().iter().find(|tag| tag.id == *tag_id))
        .map(|tag| tag.name.as_str())
        .collect::<Vec<_>>()
        .join("  ");
    let title_color = if selected { accent } else { t.text };
    col()
        .key(format!("snippet-card-{id}"))
        .role("listitem")
        .label(snippet.name.clone())
        .focusable(true)
        .w_full()
        .min_h(58.0)
        .px(space::S3)
        .py(space::S2)
        .gap(3.0)
        .fill(if selected {
            accent.alpha(0.14)
        } else {
            Color::TRANSPARENT
        })
        .hover(if selected {
            Color::TRANSPARENT
        } else {
            t.hover
        })
        .on_press(move |s: &mut State, _: &mut Tx| s.select_snippet(id))
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::S2)
                .child(
                    text(snippet.name.clone())
                        .font(type_::BODY)
                        .color(title_color)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(if snippet.is_favorites == 1 {
                    text("Favorite").font(type_::LABEL).color(accent)
                } else {
                    text("").font(type_::LABEL)
                }),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::S2)
                .child(
                    text(language)
                        .font(type_::MONO_CAPTION.mono())
                        .color(t.text_secondary),
                )
                .child(
                    text(if fragment_count == 1 {
                        "1 fragment".into()
                    } else {
                        format!("{fragment_count} fragments")
                    })
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                )
                .child(spacer())
                .child(
                    text(tag_names)
                        .font(type_::LABEL)
                        .color(t.text_secondary)
                        .shrink()
                        .truncate(),
                ),
        )
}

fn section_label(label: &'static str, t: tok::Theme) -> El {
    text(label)
        .font(type_::SECTION)
        .color(t.text_secondary)
        .px(space::S2)
        .h(24.0)
}

#[allow(clippy::too_many_lines)]
fn sidebar(s: &State, t: tok::Theme, accent: Color) -> El {
    let folders = s.vault.folders().to_vec();
    let tags = s.vault.tags().to_vec();
    let mut folder_rows = col().key("folder-rows").w_full().gap(2.0);
    folder_rows = folder_rows.child(nav_row(
        "inbox".into(),
        "Inbox".into(),
        s.vault
            .snippets()
            .iter()
            .filter(|snippet| snippet.folder_id.is_none() && snippet.is_deleted == 0)
            .count(),
        s.selected_folder.is_none() && !s.show_trash,
        t,
        accent,
        |s: &mut State, _: &mut Tx| {
            s.selected_folder = None;
            s.selected_tag = None;
            s.show_trash = false;
            s.refresh_visible();
        },
    ));
    for folder in folders.iter().filter(|folder| folder.parent_id.is_none()) {
        let id = folder.id;
        folder_rows = folder_rows.child(nav_row(
            format!("folder-{id}"),
            folder.name.clone(),
            s.vault
                .snippets()
                .iter()
                .filter(|snippet| snippet.folder_id == Some(id) && snippet.is_deleted == 0)
                .count(),
            s.selected_folder == Some(id) && !s.show_trash,
            t,
            accent,
            move |s: &mut State, _: &mut Tx| {
                s.selected_folder = Some(id);
                s.selected_tag = None;
                s.show_trash = false;
                s.refresh_visible();
            },
        ));
    }

    let mut tag_rows = col().key("tag-rows").w_full().gap(2.0);
    for tag in tags {
        let id = tag.id;
        tag_rows = tag_rows.child(nav_row(
            format!("tag-{id}"),
            tag.name.clone(),
            s.vault
                .snippets()
                .iter()
                .filter(|snippet| snippet.tags.contains(&id) && snippet.is_deleted == 0)
                .count(),
            s.selected_tag == Some(id) && !s.show_trash,
            t,
            accent,
            move |s: &mut State, _: &mut Tx| {
                s.selected_tag = Some(id);
                s.show_trash = false;
                s.refresh_visible();
            },
        ));
    }

    col()
        .key("sidebar")
        .w(214.0)
        .h_full()
        .padding(space::S2)
        .gap(space::S2)
        .fill(t.card)
        .child(section_label("LIBRARY", t))
        .child(folder_rows)
        .child(section_label("TAGS", t))
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(tag_rows),
        )
        .child(
            row()
                .key("trash-row")
                .role("button")
                .label("Trash")
                .focusable(true)
                .h(32.0)
                .px(space::S2)
                .center_y()
                .radius(radius::SM)
                .fill(if s.show_trash {
                    accent.alpha(0.20)
                } else {
                    Color::TRANSPARENT
                })
                .hover(t.hover)
                .on_press(|s: &mut State, _: &mut Tx| {
                    s.show_trash = true;
                    s.selected_folder = None;
                    s.refresh_visible();
                })
                .child(
                    text("Trash")
                        .font(type_::BODY)
                        .color(if s.show_trash { accent } else { t.text })
                        .grow(1.0),
                )
                .child(
                    text(
                        s.vault
                            .snippets()
                            .iter()
                            .filter(|snippet| snippet.is_deleted == 1)
                            .count()
                            .to_string(),
                    )
                    .font(type_::LABEL)
                    .color(t.text_secondary),
                ),
        )
}

#[allow(clippy::too_many_lines)]
fn detail(s: &State, t: tok::Theme, accent: Color) -> El {
    let Some(snippet) = s.selected().cloned() else {
        return col()
            .key("empty-detail")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .h_full()
            .center()
            .gap(space::S3)
            .fill(t.bg)
            .child(text("No snippet selected").font(type_::TITLE).color(t.text))
            .child(
                text("Create a snippet or choose one from the list.")
                    .font(type_::BODY)
                    .color(t.text_secondary),
            );
    };

    let mut fragment_tabs = row().key("fragment-tabs").gap(space::S1);
    for fragment in &snippet.fragments {
        let id = fragment.id;
        let selected = s.selected_fragment == Some(id);
        fragment_tabs = fragment_tabs.child(
            row()
                .key(format!("fragment-{id}"))
                .role("tab")
                .label(fragment.label.clone())
                .focusable(true)
                .h(26.0)
                .px(space::S2)
                .center()
                .radius(radius::SM)
                .fill(if selected {
                    accent.alpha(0.20)
                } else {
                    t.control_track
                })
                .hover(t.hover)
                .on_press(move |s: &mut State, _: &mut Tx| s.select_fragment(id))
                .child(
                    text(fragment.label.clone())
                        .font(type_::LABEL)
                        .color(if selected { accent } else { t.text_secondary }),
                ),
        );
    }

    let favorite_label = if snippet.is_favorites == 1 {
        "Unfavorite"
    } else {
        "Favorite"
    };
    let trash_label = if snippet.is_deleted == 1 {
        "Restore"
    } else {
        "Trash"
    };
    let label_input = text_input(&s.fragment_label_edit, type_::LABEL)
        .key("fragment-label")
        .label("Fragment label")
        .placeholder("Label", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(104.0)
        .h(26.0)
        .px(space::S2)
        .radius(radius::SM)
        .fill(t.control_track)
        .on_edit(|s: &mut State| &mut s.fragment_label_edit)
        .on_submit(|s: &mut State, _: &mut Tx| s.apply_fragment_meta());
    let language_input = text_input(&s.fragment_language_edit, type_::LABEL.mono())
        .key("fragment-language")
        .label("Fragment language")
        .placeholder("language", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(92.0)
        .h(26.0)
        .px(space::S2)
        .radius(radius::SM)
        .fill(t.control_track)
        .on_edit(|s: &mut State| &mut s.fragment_language_edit)
        .on_submit(|s: &mut State, _: &mut Tx| s.apply_fragment_meta());
    let editor = text_input(&s.editor, type_::BODY.mono().lh(20.0))
        .key("snippet-editor")
        .label("Snippet editor")
        .placeholder("Write code or notes here. Ctrl+S saves.", t.text_secondary)
        .color(t.text)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .padding(space::S3)
        .radius(radius::MD)
        .fill(t.card)
        .border(1.0, t.card_border)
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
        .padding(space::S3)
        .gap(space::S3)
        .fill(t.bg)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::S2)
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .gap(2.0)
                        .child(
                            text_input(&s.name_edit, type_::TITLE)
                                .key("snippet-name")
                                .label("Snippet name")
                                .placeholder("Snippet name", t.text_secondary)
                                .single_line()
                                .color(t.text)
                                .w(280.0)
                                .h(30.0)
                                .px(space::S2)
                                .radius(radius::SM)
                                .fill(t.control_track)
                                .on_edit(|s: &mut State| &mut s.name_edit)
                                .on_submit(|s: &mut State, _: &mut Tx| s.rename_current()),
                        )
                        .child(
                            text(snippet.path.to_string_lossy())
                                .font(type_::MONO_CAPTION.mono())
                                .color(t.text_secondary)
                                .shrink()
                                .truncate(),
                        ),
                )
                .child(action_button(
                    "rename",
                    "Rename",
                    false,
                    t,
                    |s: &mut State, _: &mut Tx| s.rename_current(),
                ))
                .child(action_button(
                    "save",
                    "Save",
                    s.dirty,
                    t,
                    |s: &mut State, _: &mut Tx| s.save_current(),
                ))
                .child(action_button(
                    "favorite",
                    favorite_label,
                    false,
                    t,
                    |s: &mut State, _: &mut Tx| s.toggle_favorite(),
                ))
                .child(action_button(
                    "trash",
                    trash_label,
                    false,
                    t,
                    |s: &mut State, _: &mut Tx| s.toggle_trash(),
                )),
        )
        .child(
            col()
                .w_full()
                .gap(space::S2)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(space::S2)
                        .child(fragment_tabs.shrink())
                        .child(spacer())
                        .child(action_button(
                            "add-fragment",
                            "Add fragment",
                            false,
                            t,
                            |s: &mut State, _: &mut Tx| s.add_fragment(),
                        )),
                )
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(space::S2)
                        .child(label_input)
                        .child(language_input),
                ),
        )
        .child(editor)
}

#[allow(clippy::too_many_lines)]
fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = cx.system_dark();
    let t = tok::theme(dark);
    let accent = tok::accent(0, dark);

    let search = text_input(&s.query, type_::BODY)
        .key("search")
        .label("Search snippets")
        .placeholder("Search snippets", t.text_secondary)
        .single_line()
        .color(t.text)
        .w(320.0)
        .h(30.0)
        .px(space::S2)
        .radius(radius::SM)
        .fill(t.control_track)
        .on_edit(|s: &mut State| &mut s.query)
        .on_input_change(|s: &mut State, _: &mut Tx| s.refresh_visible());

    let header = row()
        .key("header")
        .w_full()
        .h(48.0)
        .px(space::S3)
        .gap(space::S3)
        .center_y()
        .fill(t.card)
        .child(text("massCode").font(type_::TITLE).color(t.text))
        .child(search)
        .child(spacer())
        .child(
            text(if s.dirty { "Unsaved" } else { &s.status })
                .font(type_::LABEL)
                .color(if s.dirty { accent } else { t.text_secondary }),
        )
        .child(action_button(
            "reload",
            "Reload",
            false,
            t,
            |s: &mut State, _: &mut Tx| s.reload(),
        ))
        .child(action_button(
            "new-snippet",
            "New snippet",
            true,
            t,
            |s: &mut State, _: &mut Tx| s.new_snippet(),
        ));

    let rows = col()
        .key("snippet-rows")
        .growth(GrowthSpec::default())
        .virtual_rows(
            s.visible.len(),
            62.0,
            |s: &State, index| format!("snippet-{}", s.visible[index].id).into(),
            move |s: &State, index| snippet_row(s, index, t, accent),
        );

    let list = col()
        .key("snippet-list")
        .w(330.0)
        .h_full()
        .fill(t.bg)
        .child(
            row().h(34.0).px(space::S3).center_y().child(
                text(format!("{} snippets", s.visible.len()))
                    .font(type_::SECTION)
                    .color(t.text_secondary),
            ),
        )
        .child(
            col()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        );

    col()
        .key("app")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(header)
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(sidebar(s, t, accent))
                .child(list)
                .child(detail(s, t, accent)),
        )
}

fn seed_demo(s: &mut State) {
    if !s.vault.snippets().is_empty() {
        s.refresh_visible();
        return;
    }
    let rust = s.vault.create_folder("Rust", None).expect("demo folder");
    let backend = s.vault.create_tag("backend").expect("demo tag");
    let snippet = s
        .vault
        .create_snippet("HTTP client", Some(rust), Some(backend))
        .expect("demo snippet");
    s.vault.create_fragment(
        snippet,
        NewFragment {
            label: "Client".into(),
            language: "rust".into(),
            value: "use reqwest::Client;\n\npub fn client() -> Client {\n    Client::builder()\n        .user_agent(\"masscode-rune\")\n        .build()\n        .expect(\"client\")\n}".into(),
        },
    ).expect("demo fragment");
    let second = s
        .vault
        .create_snippet("SQL index audit", None, Some(backend))
        .expect("demo snippet");
    s.vault.create_fragment(
        second,
        NewFragment {
            label: "Missing indexes".into(),
            language: "sql".into(),
            value: "select schemaname, relname, seq_scan, idx_scan\nfrom pg_stat_user_tables\nwhere seq_scan > idx_scan\norder by seq_scan desc;".into(),
        },
    ).expect("demo fragment");
    s.selected_folder = Some(rust);
    s.selected_tag = None;
    s.refresh_visible();
    s.selected_snippet = Some(snippet);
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
