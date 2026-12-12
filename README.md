# Scripta

Scripta is a native Rust + [Rune](https://github.com/anomalyco/rune) rewrite of [massCode](https://github.com/massCodeIO/massCode): local-first Markdown Vault storage, a GPU-rendered desktop shell, and fixture-backed compatibility verification.

| Desktop vertical slice |
| --- |
| ![Scripta desktop](docs/assets/masscode-demo.png) |
| Rust folder selected, fragment editor open, and the backing file still plain `Rust/HTTP client.md`. |

## What works

- massCode Markdown Vault layout: `<vault>/code`, real folders, `.meta.yaml`, `.masscode/state.json`, inbox, and trash.
- Frontmatter + fragment parsing and serialization, including code fences containing backticks.
- Stable ids across reloads, atomic file writes, exact-name Markdown files, external edit reloads.
- Folder/tag/inbox/trash filtering, favorite flags, Unicode-insensitive content search.
- Rune desktop UI with virtualized snippet rows, direct mutable state, keyboard shortcuts, scenes, PNG snapshots, and accessibility-tree export.
- Fixture vault in `fixtures/demo-vault` for repeatable local runs.
- Loopback integration API for snippets, notes, folders, tags, tasks, HTTP requests/collections/environments/history, and import preview/apply plus token-authenticated code, notes, and HTTP captures.

## Run

```bash
cargo run -p scripta
```

Use the bundled fixture vault:

```bash
MASSCODE_VAULT=$PWD/fixtures/demo-vault cargo run -p scripta
```

Headless proof without a display server:

```bash
rm -rf /tmp/scripta-demo
MASSCODE_VAULT=/tmp/scripta-demo cargo run -p scripta -- \
  --scene demo \
  --snap docs/assets/masscode-demo.png \
  --tree docs/assets/masscode-tree.json
```

Shortcuts: `Ctrl/Cmd+S` saves the active fragment; `Ctrl/Cmd+N` creates a snippet.

## Test

```bash
cargo test -p scripta-core
cargo check -p scripta
cargo build -p scripta
SCRIPTA_API_VERIFY_XVFB=1 python3 fixtures/verify_api.py target/debug/scripta
```

Current verification: seventy-four core behavior tests pass; headless rendering exports accessibility trees; scripted input automation verifies snippet editing, Notes, HTTP runtime execution, Math, Drawings, DevTools, scripts, collections, environments, transport overrides, history restore, and persistence through to Markdown/YAML on disk. See [docs/verification.md](docs/verification.md).

## Design documents

- [Rust rewrite playbook](docs/rust-rewrite-playbook.md): lessons extracted from Zed, Discord, Firefox/Stylo, and a production C++→Rust rewrite.
- [Architecture](docs/architecture.md): module boundaries, storage invariants, UI mapping, and migration roadmap.
- [Parity matrix](docs/parity-matrix.md): exhaustive massCode v6 feature inventory and port status.
- [Rune issue log](docs/rune-issues.md): framework limitations and upstream-issue candidates discovered during the port.

## Scope

This is a serious rewrite in progress, not yet feature parity with massCode v6. Code, Notes, and HTTP are partially implemented with massCode-compatible persistence; full Preferences/system integrations, advanced Notes, full math engine/canvas/DevTools parity, advanced HTTP runner/WebSocket/import preview/export, and packaged installers remain incomplete. The exhaustive status is in [docs/parity-matrix.md](docs/parity-matrix.md).

## License

AGPL-3.0-only, matching massCode's license posture.
