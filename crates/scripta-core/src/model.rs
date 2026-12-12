use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentSortField {
    CreatedAt,
    UpdatedAt,
    Name,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentSortOrder {
    Asc,
    Desc,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fragment {
    pub id: Id,
    pub label: String,
    pub language: String,
    #[serde(skip)]
    pub value: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    pub id: Id,
    pub name: String,
    pub description: Option<String>,
    pub folder_id: Option<Id>,
    pub tags: Vec<Id>,
    pub fragments: Vec<Fragment>,
    pub is_favorites: u8,
    pub is_deleted: u8,
    pub created_at: u64,
    pub updated_at: u64,
    /// Path relative to the vault's `code` space.
    pub path: PathBuf,
    /// massCode `pendingCloudDownload`: the backing file is a cloud
    /// placeholder queued for hydration; runtime-only, never persisted.
    pub pending_cloud_download: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub id: Id,
    pub name: String,
    pub created_at: u64,
    pub updated_at: u64,
    pub icon: Option<String>,
    pub parent_id: Option<Id>,
    pub is_open: u8,
    pub default_language: String,
    pub order_index: u64,
    #[serde(skip)]
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub id: Id,
    pub name: String,
    pub created_at: u64,
    pub updated_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderPatch {
    pub name: Option<String>,
    pub icon: Option<Option<String>>,
    pub parent_id: Option<Option<Id>>,
    pub is_open: Option<u8>,
    pub default_language: Option<String>,
    pub order_index: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetPatch {
    pub name: Option<String>,
    pub folder_id: Option<Option<Id>>,
    pub description: Option<Option<String>>,
    pub is_deleted: Option<u8>,
    pub is_favorites: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFragment {
    pub label: String,
    pub language: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FragmentPatch {
    pub label: Option<String>,
    pub language: Option<String>,
    pub value: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SnippetQuery {
    pub search: Option<String>,
    pub search_name_only: bool,
    pub folder_id: Option<Id>,
    pub tag_id: Option<Id>,
    pub is_favorites: Option<u8>,
    pub is_deleted: Option<u8>,
    pub is_inbox: Option<bool>,
    pub sort: Option<ContentSortField>,
    pub order: Option<ContentSortOrder>,
}
