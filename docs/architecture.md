# Architecture

## Shape

```text
masscode-rune/
  crates/
    masscode-core/   domain records + Markdown Vault engine
    masscode-app/    Rune desktop application shell
  fixtures/
    demo-vault/      generated massCode-compatible vault fixture
  docs/
    assets/          deterministic scene snapshot + accessibility tree
```

`masscode-core` is the deep module. Its public interface exposes domain operations (`create_snippet`, `update_fragment`, `trash_snippet`, `search`, `reload`) while hiding frontmatter, file placement, id allocation, state reconciliation, validation, and atomic writes.

`masscode-app` is intentionally thin. Rune handlers mutate `State` directly; `State` owns one `Vault` plus the visible query result, selection, search `TextEdit`, editor `TextEdit`, dirty flag, and status. There is no Electron-style renderer/main IPC split because Rune applications are single-process native Rust applications.

## Storage contract

The vault root contains massCode spaces. The implemented `code` space is:

```text
<vault>/
  code/
    Rust/
      .meta.yaml
      HTTP client.md
    .masscode/
      state.json
      inbox/
        SQL index audit.md
      trash/
```

Compatibility invariants implemented now:

- snippets are plain `.md` files;
- folder hierarchy is real filesystem hierarchy;
- snippet frontmatter carries `contents`, `createdAt`, `description`, `folderId`, `id`, `isDeleted`, `isFavorites`, `name`, `tags`, and `updatedAt`;
- fragment bodies use `## Fragment: <label>` plus fenced code;
- fences grow when content contains backtick runs;
- folder metadata lives in `.meta.yaml`;
- hidden metadata lives in `code/.masscode`;
- untrashed folderless snippets live in `.masscode/inbox` and trashed snippets in `.masscode/trash`;
- `state.json` is version 3 shaped and tracks counters, tags, folder path ids, folder UI state, and snippet index entries;
- massCode filename validation rejects empty names, dot names, leading dots, trailing dots/spaces, forbidden characters, and reserved Windows device names;
- file writes go through a temporary file plus rename;
- scanning backfills missing snippet ids and preserves existing frontmatter ids.

## Data flow

### Open or reload

1. Read `.masscode/state.json` when present.
2. Scan real folders and folder metadata, preserving stable ids.
3. Scan Markdown files, parse frontmatter/body, derive inbox/folder/trash state from path, and allocate ids only when missing.
4. Reconcile counters to at least the maximum discovered ids.
5. Persist the normalized state index.

This makes external edits part of the supported model instead of a cache invalidation accident.

### Edit in the UI

1. Typing updates the editor `TextEdit` immediately and marks the fragment dirty.
2. `Ctrl/Cmd+S` or selecting another snippet/fragment saves through `Vault::update_fragment`.
3. The vault serializes frontmatter and body, atomically replaces the backing Markdown file, updates in-memory records, and persists `state.json`.
4. The visible list refreshes from the public `Vault::search` interface.

The current slice uses explicit saves. Debounced/background autosave is a deliberate next step; it needs a dirty-generation protocol so stale worker writes cannot overwrite newer edits.

### Render

- `virtual_rows` renders only visible snippet rows.
- Rune design tokens provide color, spacing, radius, and typography.
- `--scene demo` seeds a deterministic small vault only when the chosen vault is empty.
- `--snap` writes a PNG and `--tree` writes the accessibility/element tree without requiring a display server.

## Why this boundary

The migration research points to replacing the part where the old platform violates the product promise. For massCode, user data is already local-first Markdown; that contract is good and must survive. Electron/Vue is the replaceable implementation substrate. Therefore the first deep rewrite component is not “all UI screens”; it is the vault seam plus one complete editing workflow that proves the seam can support the app.

## Verification seams

- Parser fixtures preserve massCode frontmatter and fragments.
- Public `Vault` behavior tests cover write/reload, search normalization/filtering, inbox filtering, trash/restore, and external edits.
- Headless Rune snapshots prove the app scene composes and exports accessibility structure on CI-like machines.
- Fixture vault files can be inspected directly because the storage format is the product.

## Known gaps

These are real gaps, not hidden work:

- no syntax-highlighted editor;
- no automatic debounced save;
- no UI for editing descriptions, folder names, or tag names;
- no folder/tag creation and deletion UI;
- no nested-folder tree expansion controls;
- no drag-and-drop ordering;
- no screenshot/image attachments;
- no import/export or migration from massCode `db.json`/SQLite eras;
- no cloud/iCloud placeholder handling;
- no search index acceleration for large vaults;
- no notes, math, or tools spaces;
- no preferences, localization, themes beyond system light/dark, or custom keymap;
- no packaged macOS/Windows/Linux installers;
- no multiwindow/tray/deep-link integration.

## Next migration sequence

1. Add debounced autosave with stale-generation protection and background persistence.
2. Add syntax highlighting and measure/fix scripted input frame spikes.
3. Add folder/tag management and nested-folder navigation.
4. Build a massCode fixture corpus from real exported vaults and run it as a compatibility suite.
5. Add large-vault benchmarks: cold scan, incremental reload, query latency, typing frame time, and memory footprint.
6. Implement import/migration tooling only after fixture parity is strong.
7. Package signed/native application bundles after the workflow is feature-complete enough to use daily.
