# Scripta

Scripta is a native Rust + [Rune](https://github.com/anomalyco/rune) rewrite of [massCode](https://github.com/massCodeIO/massCode): local-first Markdown Vault storage, a GPU-rendered desktop shell, and fixture-backed compatibility verification.

| Desktop vertical slice |
| --- |
| ![Scripta desktop](docs/assets/masscode-demo.png) |
| Rust folder selected, fragment editor open, and the backing file still plain `Rust/HTTP client.md`. |

## What works

- **massCode-compatible Markdown vault** — flat space directories (`code`, `notes`, `http`, `drawings`), frontmatter + fragment parsing, `.meta.yaml`, `.masscode/state.json`, inbox/trash/favorites, stable ids, atomic writes, external-edit reload.
- **Snippets** — folders, tags, fragments, syntax-highlighted editor with raw/live-preview/preview modes, prettier formatting, HTML/CSS/JS code preview, context menus, multi-select bulk actions, drag and drop.
- **Notes** — markdown editor with live concealment, task libraries, links inspector with hover previews, sorting, nested folders, HTML/PDF export, static-site export.
- **HTTP client** — full request runtime with collections, environments (with secrets), pre/post JavaScript through a sandboxed engine, extractions/assertions, cookie jars, redirects, cancellation, forced HTTP/2 with massCode's exact ALPN semantics, history with retention controls, collection runner, WebSockets, devtools console with a real PTY shell.
- **AI assistant** — the agentic loop across massCode's 9-provider matrix with native Anthropic/Gemini/OpenAI-compatible streaming protocols: the model can search and read the vault, create/update/delete snippets/notes/folders/HTTP requests/environments with reversible batch undo, and propose live-editor edits with per-hunk diff review.
- **Neural semantic search** — local EmbeddingGemma-2 q4 embeddings (768 dimensions, ONNX Runtime, no cloud; ~210 MB model+runtime download on first enable), hybrid meaning+keyword ranking with massCode's z-score noise-gate scoring ported verbatim.
- **Integration API + MCP** — the loopback REST surface (vault CRUD with revision conflicts, import preview/apply, system routes, Swagger docs) plus all 24 massCode MCP tools at `/mcp` with integration auth.
- **System** — light/dark/system themes plus the live masscode-themes community registry (sha256-verified installs, live application), 18-locale localization with per-key fallback, application menubar, deep links, single instance, update checks with release downloads, supporter licensing verified against massCode's real Ed25519 public key.
- **Cloud placeholders** — iCloud/Dropbox-style sparse-file detection with hydration tracking, matching upstream's simulation escape hatch.
- **Math notebook, drawings, devtools, command palette** — mathjs-compatible evaluation, excalidraw-format drawings with shape/arrow/eraser/undo tools, Cmd/Ctrl+K cross-space palette.


## CLI collection runner

`scripta http run` executes a saved HTTP collection without launching the
desktop app — massCode v6.5.0's `@masscode/cli` ported in-process:

```bash
scripta http run <collection> --vault <path> [--env staging] [--secret NAME=ENV_VAR] \
    [--continue-on-failure] [--timeout 30000] [--json]
```

Sequential execution in desktop runner order, collection inheritance,
extraction chaining across steps, upstream exit codes (0 pass / 1 failures /
2 usage or preflight). Read-only: the vault is never written. JavaScript
scripts, OAuth2 auth, and binary/file bodies are rejected at preflight with
exit 2, matching upstream CLI v1.

The MCP server can also run stdio-first with no HTTP hop: `scripta --mcp-stdio [vault-path]`.

## Install

Prebuilt Linux packages are on the [releases page](https://github.com/definitelynotguru/scripta/releases): an AppImage and a `.deb`, both smoke-verified end-to-end through the scripted harness.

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

Current verification: 150 core behavior tests pass; headless rendering exports accessibility trees; scripted input automation verifies snippet editing, Notes, HTTP runtime execution, Math, Drawings, DevTools, scripts, collections, environments, transport overrides, history restore, and persistence through to Markdown/YAML on disk. See [docs/verification.md](docs/verification.md).

## Design documents

- [Rust rewrite playbook](docs/rust-rewrite-playbook.md): lessons extracted from Zed, Discord, Firefox/Stylo, and a production C++→Rust rewrite.
- [Architecture](docs/architecture.md): module boundaries, storage invariants, UI mapping, and migration roadmap.
- [Parity matrix](docs/parity-matrix.md): exhaustive massCode v6 feature inventory and port status.
- [Rune issue log](docs/rune-issues.md): framework limitations and upstream-issue candidates discovered during the port.

## Scope

Scripta covers the massCode v6 feature surface end to end: snippets, notes, HTTP workspaces, math, drawings, devtools, the integration API and MCP tools, semantic search, and the AI assistant, all over massCode-compatible on-disk storage. The exhaustive feature-by-feature status is in [docs/parity-matrix.md](docs/parity-matrix.md); the measured performance comparison against massCode itself is in [docs/benchmarks-vs-masscode.md](docs/benchmarks-vs-masscode.md).

## License

AGPL-3.0-only, matching massCode's license posture.

## Font attribution

Scripta embeds the [Virgil](https://github.com/excalidraw/excalidraw) handwritten typeface
(MIT-licensed as part of Excalidraw) for drawing text, matching massCode's Excalidraw canvas.
