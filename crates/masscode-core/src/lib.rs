//! massCode-compatible local-first vault domain and storage engine.
//!
//! The crate keeps UI-independent behavior behind one deep interface: open a
//! Markdown Vault, mutate domain records, query them, and let the storage
//! engine own frontmatter, folders, inbox, trash, atomic writes, and state.

#![forbid(unsafe_code)]

mod error;
mod markdown;
mod model;
mod vault;

pub use error::{CoreError, Result};
pub use markdown::{parse_snippet_markdown, serialize_snippet_markdown};
pub use model::{
    ContentSortField, ContentSortOrder, Folder, FolderPatch, Fragment, FragmentPatch, Id,
    NewFragment, Snippet, SnippetPatch, SnippetQuery, Tag,
};
pub use vault::Vault;
