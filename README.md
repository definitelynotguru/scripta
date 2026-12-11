# massCode Rune

A native Rust + [Rune](https://github.com/anomalyco/rune) rewrite foundation for [massCode](https://github.com/massCodeIO/massCode): local-first Markdown Vault storage, a GPU-rendered desktop shell, and fixture-backed compatibility tests.

| Desktop vertical slice |
| --- |
| ![massCode Rune desktop](docs/assets/masscode-demo.png) |
| Rust folder selected, fragment editor open, and the backing file still plain `Rust/HTTP client.md`. |

## What works

- massCode Markdown Vault layout: `<vault>/code`, real folders, `.meta.yaml`, `.masscode/state.json`, inbox, and trash.
- Frontmatter + fragment parsing and serialization, including code fences containing backticks.
- Stable ids across reloads, atomic file writes, exact-name Markdown files, external edit reloads.
- Folder/tag/inbox/trash filtering, favorite flags, Unicode-insensitive content search.
- Rune desktop UI with virtualized snippet rows, direct mutable state, keyboard shortcuts, scenes, PNG snapshots, and accessibility-tree export.
- Fixture vault in `fixtures/demo-vault` for repeatable local runs.

## Run

```bash
cargo run -p masscode-app
```

Use the bundled fixture vault:

```bash
MASSCODE_VAULT=$PWD/fixtures/demo-vault cargo run -p masscode-app
```

Headless proof without a display server:

```bash
rm -rf /tmp/masscode-rune-demo
MASSCODE_VAULT=/tmp/masscode-rune-demo cargo run -p masscode-app -- \
  --scene demo \
  --snap docs/assets/masscode-demo.png \
  --tree docs/assets/masscode-tree.json
```

Shortcuts: `Ctrl/Cmd+S` saves the active fragment; `Ctrl/Cmd+N` creates a snippet.

## Test

```bash
cargo test -p masscode-core
cargo check -p masscode-app
```

Current verification: nine behavior tests pass; headless rendering exports the accessibility tree; scripted input automation verifies search → selection → editing → save shortcut → rename → favorite through to Markdown on disk. See [docs/verification.md](docs/verification.md).

## Design documents

- [Rust rewrite playbook](docs/rust-rewrite-playbook.md): lessons extracted from Zed, Discord, Firefox/Stylo, and a production C++→Rust rewrite.
- [Architecture](docs/architecture.md): module boundaries, storage invariants, UI mapping, and migration roadmap.
- [Parity matrix](docs/parity-matrix.md): exhaustive massCode v6 feature inventory and port status.
- [Rune issue log](docs/rune-issues.md): framework limitations and upstream-issue candidates discovered during the port.

## Scope

This is a serious rewrite foundation, not yet feature parity with massCode v6. The code-space shell now includes syntax highlighting, autosave, folders/tags, descriptions, fragments, and snippet context workflows. Remaining gaps are explicit in [docs/parity-matrix.md](docs/parity-matrix.md): previews, import/export, preferences, notes/HTTP/math/drawings/tools spaces, system integrations, and packaged installers.

## License

AGPL-3.0-only, matching massCode's license posture.
