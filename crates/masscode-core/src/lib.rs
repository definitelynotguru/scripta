//! massCode-compatible local-first vault domain and storage engine.
//!
//! The crate keeps UI-independent behavior behind one deep interface: open a
//! Markdown Vault, mutate domain records, query them, and let the storage
//! engine own frontmatter, folders, inbox, trash, atomic writes, and state.

#![forbid(unsafe_code)]

mod error;
mod markdown;
mod model;
mod notes;
mod vault;

pub use error::{CoreError, Result};
pub use markdown::{parse_snippet_markdown, serialize_snippet_markdown};
pub use model::{
    ContentSortField, ContentSortOrder, Folder, FolderPatch, Fragment, FragmentPatch, Id,
    NewFragment, Snippet, SnippetPatch, SnippetQuery, Tag,
};
pub use notes::{
    Note, NotePatch, NoteQuery, NotesVault, parse_note_markdown, serialize_note_markdown,
};
pub use vault::Vault;
