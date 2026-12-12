# Verification evidence

Date: 2026-12-11. Platform: Linux x86_64, Rust/Cargo 1.100.0.

## Core behavior tests

Command:

```bash
cargo test -p scripta-core --test behavior
```

Result: 46 passed, 0 failed.

Covered behavior:

- parses massCode frontmatter and multiple fragments;
- round-trips Markdown semantics, including fences inside fragment content;
- writes and reloads the massCode folder/file/state layout;
- searches content case-insensitively and without diacritics, with folder/tag filters;
- inbox filtering excludes folder snippets;
- trash/restore moves files and external edits survive reload;
- reserved-name validation and Unicode case-insensitive name conflicts match massCode;
- fragment duplicate/reorder/delete invariants;
- folder rename/move/delete path rewriting, cycle rejection, and tag deletion/frontmatter cleanup.

## Compile checks

Commands:

```bash
cargo check -p scripta
cargo fmt --all -- --check
cargo clippy --workspace --all-targets
```

Result: `cargo check` and formatting pass. Strict clippy (`-D warnings`) is not yet clean because the large declarative UI builders trigger pedantic size/style lints; functional warnings are being removed with the workflow port.

## Headless Rune scene proof

Command:

```bash
rm -rf /tmp/masscode-visual
MASSCODE_VAULT=/tmp/masscode-visual cargo run -p scripta -- \
  --scene demo \
  --snap docs/assets/masscode-demo.png
```

Latest observed output:

```text
rune: frame cpu p99 1015.247 ms, over budget 0 of 0 frames after the first (16.67 ms a frame at 60 fps)
rune: animating frames 0 (cpu p50 0.000 p95 0.000 ms), at-rest frames 0 (the window draws none; forced cpu p50 0.000 p95 0.000 ms), layout nodes 263, glyphs 1333
```

Artifact: [rendered code-space PNG](assets/masscode-demo.png).

The scene reproduces the massCode code-space shell: 72px space rail, resizable sidebar and snippet list, massCode-like folder/tag navigation, bordered 61px virtual snippet rows, fragment tabs, line-numbered syntax-highlighted editor, language/cursor footer, and reference demo chronology. First-frame cost includes startup, GPU initialization, font shaping, syntax highlighting and demo-vault seeding.

`fixtures/scripts/layout-editor-only-flow.json` opens the command palette, accepts `>layout editor only`, and verifies that the code workspace renders only the editor while `.masscode/ui-state.json` persists `codeLayoutMode: editor-only` (`docs/assets/layout-editor-only.png`). Layout modes are space-scoped for code/notes/HTTP; all-panels shows sidebar/list/editor, list+editor hides the primary sidebar, editor-only additionally hides the list, and Cmd/Ctrl+B follows massCode’s all-panels ↔ list+editor primary-sidebar toggle.

`fixtures/scripts/snippet-sort-flow.json` cycles the snippet sort field to UpdatedAt and toggles ascending order; the semantic rows reorder as Gamma, Beta, Alpha and `.masscode/ui-state.json` persists `sort: UpdatedAt` plus `order: Asc` (`docs/assets/snippet-sort.png`). Library rows and tags now render live counts for inbox/favorites/all/trash/tag-filtered nondeleted snippets.

Folder drag/drop is covered by `fixtures/scripts/drag-folder-flow.json`: dragging the TypeScript folder onto JavaScript moves the real directory to `code/JavaScript/TypeScript`, including its snippet files. Latest observed output:

```text
rune: 20 frames at 10 fps, gpu init 214.0 ms, first frame 272.95 ms, frame cpu mean 320.416 ms p50 54.438 p95 1358.658 max 2746.731, 1491 instances
rune: frame cpu p99 2746.731 ms, over budget 4 of 19 frames after the first (100.00 ms a frame at 10 fps)
rune: animating frames 8 (cpu p50 59.354 p95 2746.731 ms), at-rest frames 11 (the window draws none; forced cpu p50 28.926 p95 694.579 ms), layout nodes 269, glyphs 1334
```

`fixtures/scripts/reorder-folder-flow.json` drops Python on the upper edge of JavaScript and verifies root order becomes `Python, JavaScript, TypeScript, ...` in `state.json`, covering before-position sibling reordering.

`fixtures/scripts/command-palette-flow.json` opens the command palette with the primary `Cmd/Ctrl+K` chord, pastes `debounce search`, and verifies the matching cross-space result in the accessibility tree. `docs/assets/command-palette.png` is the capture. `fixtures/scripts/command-palette-jump-flow.json` presses Enter and verifies the editor jumps to `Debounce Search Input`; `docs/assets/command-palette-jump-tree.json` is the semantic evidence. The palette searches/actions across snippets, notes, HTTP requests, drawings, tools, spaces, creation/import commands, and preferences with keyboard navigation. `fixtures/scripts/command-palette-recent-flow.json` verifies vault-scoped recent/usage persistence in a second process: `Debounce Search Input` is the first empty-query row after being opened once (`docs/assets/command-palette-recent.png`). `fixtures/scripts/command-palette-command-flow.json` pastes `>new snippet` and verifies command mode narrows results to the New snippet action (`docs/assets/command-palette-command.png`). `fixtures/scripts/command-palette-create-flow.json` searches `ZZZ Fallback Alpha`, accepts the contextual create fallback, and verifies a real massCode Markdown snippet file named `ZZZ Fallback Alpha` is created and selected (`docs/assets/command-palette-create.png`). `fixtures/scripts/command-palette-url-flow.json` accepts `https://palette-url.example.test/widgets?q=rust` and verifies the created request frontmatter uses that exact URL rather than treating it as a request name. `fixtures/scripts/command-palette-scope-flow.json` verifies `@code /typescript plugin` scopes results to the TypeScript folder and strips scope/filter tokens from the remaining contextual snippet creation query (`docs/assets/command-palette-scope.png`). `fixtures/scripts/command-palette-http-commands-flow.json` accepts `>open http console` and verifies the HTTP devtools console dock opens (`docs/assets/command-palette-http-console.png`). Exact frecency semantics, grouped sections, action-panel secondary operations, semantic search, cloud-download handling, token suggestions, scoped-home suggestion rows, runner/request-settings contextual commands, and exact upstream positioning/detail remain missing.

## Scripted end-to-end UI proof

Command:

```bash
rm -rf /tmp/scripta-e2e
MASSCODE_VAULT=/tmp/scripta-e2e cargo run -p scripta -- \
  --scene demo \
  --script fixtures/scripts/edit-flow.json \
  --snap docs/assets/masscode-e2e.png \
  --tree docs/assets/masscode-e2e-tree.json \
  --realtime --fps 10
```

The script searches `Plugin`, selects the virtualized `Plugin System` row, moves the editor caret to the end, types an edit, saves with the primary `Cmd/Ctrl+S` chord, renames the snippet, opens its context menu, chooses favorite, adds a fragment, drag-reorders it ahead of the original fragment, uses the fuzzy language picker to choose Rust, adds one existing tag through suggestions, creates and assigns a new `e2e` tag, then removes it with the upstream two-step Backspace interaction.

Latest observed output:

```text
rune: 78 frames at 10 fps, gpu init 227.1 ms, first frame 274.90 ms, frame cpu mean 303.534 ms p50 26.751 p95 1662.000 max 1817.416, 315 instances
rune: frame cpu p99 1816.192 ms, over budget 17 of 77 frames after the first (100.00 ms a frame at 10 fps)
rune: animating frames 43 (cpu p50 27.140 p95 1761.785 ms), at-rest frames 34 (the window draws none; forced cpu p50 24.847 p95 1371.514 ms), layout nodes 169, glyphs 255
```

Filesystem assertions after the run:

- `code/TypeScript/Plugin System scripted.md` exists;
- line 72 contains the typed `// scripted edit`;
- frontmatter records `isFavorites: 1` and `name: Plugin System scripted`;
- fragment frontmatter order is `id: 15` before `id: 6`, proving drag reorder;
- fragment `id: 15` has `language: rust`, proving fuzzy picker selection;
- tags are `- 5` and `- 2`; temporary tag `6` was created, assigned, then removed by two consecutive Backspace presses.

Artifacts:

- [end-to-end PNG](assets/masscode-e2e.png)
- [end-to-end accessibility/tree JSON](assets/masscode-e2e-tree.json)

A second scripted proof, `fixtures/scripts/delete-confirm-flow.json`, moves a snippet to trash, opens permanent deletion, cancels the confirmation once, reopens it, confirms deletion, and verifies the Markdown file is absent. Latest observed output:

```text
rune: 44 frames at 10 fps, gpu init 222.2 ms, first frame 269.21 ms, frame cpu mean 370.734 ms p50 26.178 p95 1814.645 max 2975.094, 262 instances
rune: frame cpu p99 2975.094 ms, over budget 11 of 43 frames after the first (100.00 ms a frame at 10 fps)
rune: animating frames 18 (cpu p50 669.999 p95 2645.911 ms), at-rest frames 25 (the window draws none; forced cpu p50 24.196 p95 1360.678 ms), layout nodes 114, glyphs 210
```

A content-search proof, `fixtures/scripts/content-search-flow.json`, opens the in-editor search with Cmd/Ctrl+F, searches case-insensitively for `plugin`, moves to the next match with Enter, then back with Shift+Enter. The resulting accessibility tree contains `content-search-panel`, a `plugin` query, and `1 / 3` match position, confirming wrapped previous/next navigation. Latest observed output:

```text
rune: 33 frames at 10 fps, gpu init 232.9 ms, first frame 284.69 ms, frame cpu mean 311.027 ms p50 31.107 p95 1874.511 max 1987.047, 1455 instances
rune: frame cpu p99 1987.047 ms, over budget 6 of 32 frames after the first (100.00 ms a frame at 10 fps)
rune: animating frames 15 (cpu p50 41.083 p95 1874.511 ms), at-rest frames 17 (the window draws none; forced cpu p50 28.715 p95 52.609 ms), layout nodes 279, glyphs 1290
```

A drag/drop proof, `fixtures/scripts/drag-snippet-flow.json`, drags `Plugin System` from the snippet list onto the JavaScript folder and verifies `code/JavaScript/Plugin System.md` exists. Latest observed output:

```text
rune: 20 frames at 10 fps, gpu init 221.0 ms, first frame 267.34 ms, frame cpu mean 418.784 ms p50 47.695 p95 1765.252 max 2041.608, 873 instances
rune: frame cpu p99 2041.608 ms, over budget 8 of 19 frames after the first (100.00 ms a frame at 10 fps)
rune: animating frames 8 (cpu p50 599.056 p95 2041.608 ms), at-rest frames 11 (the window draws none; forced cpu p50 25.259 p95 1765.252 ms), layout nodes 258, glyphs 782
```


## Scripted notes workflow

`fixtures/scripts/notes-flow.json` switches to the Notes space, selects the seeded Release Rollout Matrix note, focuses editable Live Preview, presses Enter, types `Verification line`, waits past the 500 ms autosave deadline, and verifies the exact line in `notes/Development/Release Rollout Matrix.md` on disk. Passing output:

```text
rune-mark done 2.5
rune: 36 frames at 10 fps, gpu init 221.6 ms, first frame 276.87 ms, frame cpu mean 265.099 ms p50 29.780 p95 1183.014 max 2329.424, 1242 instances
rune: frame cpu p99 2329.424 ms, over budget 6 of 35 frames after the first (100.00 ms a frame at 10 fps)
```

`fixtures/scripts/notes-link-flow.json` switches to Preview and clicks the rendered `[[QA Smoke Test Matrix]]` pill and verifies persisted `selectedNote` becomes `5`, proving internal-link navigation.

`fixtures/scripts/notes-dashboard-flow.json` opens the dashboard through the sidebar layout-grid action and verifies the upstream-shaped Overview, Notes Graph preview, Activity Heatmap, Recent Notes, and Top Linked Notes cards in `docs/assets/notes-dashboard.png`/`docs/assets/notes-dashboard-tree.json`. `fixtures/scripts/notes-graph-flow.json` opens the full graph through the dashboard preview and verifies note labels, edges, drag/wheel viewport controls, reset, and back-to-dashboard navigation in `docs/assets/notes-graph.png`/`docs/assets/notes-graph-tree.json`. `fixtures/scripts/notes-graph-open-flow.json` clicks the Release Readiness Review graph label and verifies that the workspace opens with that note in the title editor. `fixtures/scripts/notes-graph-viewport-flow.json` applies wheel zoom plus an 80×50 px canvas drag; scripted accessibility bounds move, proving pan/zoom interaction reaches the graph canvas. `fixtures/scripts/notes-graph-hover-flow.json` moves over the Release Readiness Review node and verifies the upstream-shaped `1 incoming links · 1 connected notes` neighborhood overlay. `fixtures/scripts/notes-dashboard-settings-flow.json` opens Visible Widgets, hides the graph card, and verifies both the missing `open-notes-graph` control and persisted `notesDashboardGraphPreview: false` preference JSON.

`fixtures/scripts/notes-task-flow.json` chooses New Task from the create-kind menu, creates `Untitled task`, chooses In Progress and High Priority from typed popup pickers, enters a due date, and completes the task from its list-row checkbox. `docs/assets/notes-tasks.png` shows the massCode-shaped Tasks/Today/Upcoming/Completed library rows, task checkbox/metadata row, due label, status/priority/due editor, and inspector frontmatter; `docs/assets/notes-tasks-tree.json` verifies `Tasks 1`, `Completed 1`, `Task status Done`, `High priority`, and `Dec 15, 2026`, while the Markdown file records `type: task`, `status: done`, `priority: high`, and `due: 2026-12-15`. `fixtures/scripts/notes-task-cleanup-flow.json` uses the Tasks library context menu and confirmation dialog to clean up the completed task; the note physically moves to `notes/.masscode/trash/Untitled task.md` with `folderId: null` and `isDeleted: 1`, matching massCode cleanup semantics. `fixtures/scripts/notes-empty-trash-flow.json` empties the Notes trash through the Trash library context menu; `docs/assets/notes-empty-trash-tree.json` verifies `Trash 0`, and only the original plain note remains in physical storage. `fixtures/scripts/notes-sort-flow.json` chooses Name/Ascending from the persistent Notes sort menu; `docs/assets/notes-sort-tree.json` verifies the resulting Alpha/Middle/Zulu order and `ui-state.json` records `noteSort: Name` plus `noteOrder: Asc`. `fixtures/scripts/notes-multiselect-flow.json` uses a held Shift modifier for contiguous multi-selection and moves all three selected notes into `.masscode/trash` through one context action; `docs/assets/notes-multiselect-tree.json` is the final evidence tree. `fixtures/scripts/notes-task-undo-flow.json` confirms cleanup, then uses Undo Last Cleanup and physically restores the task to `.masscode/inbox` with `isDeleted: 0`; `docs/assets/notes-task-undo-tree.json` verifies it returns to Tasks/Completed while Trash is empty. `fixtures/scripts/notes-auto-cleanup-flow.json` starts with `tasksAutoCleanupCompleted: 1d` and a stale cleanup timestamp; startup auto-cleanup physically moves the completed task to trash and persists a fresh `notesLastTasksCleanupAt`. `fixtures/scripts/notes-task-settings-flow.json` verifies the Notes preferences pane: choosing Every 7 days persists `tasksAutoCleanupCompleted: 7d`, and Move completed to trash uses the same confirmation flow; evidence is in `docs/assets/notes-auto-cleanup-tree.json` and `docs/assets/notes-task-settings-tree.json`. Core coverage verifies exact string-valued type/status filtering, today/upcoming due windows, non-deleted defaults, hide-completed folder filtering, numeric/string due dates, cleanup moves, permanent trash removal, massCode's createdAt/updatedAt/name sorting matrix, and task-preference persistence. `fixtures/scripts/compact-list-flow.json` enables Compact List in General preferences and verifies persisted `compactListMode` plus a 37px note row; `fixtures/scripts/compact-list-code-flow.json` verifies 36px snippet cards inside 37px rows. `docs/assets/compact-list-notes.png` and `docs/assets/compact-list-code.png` are the captures. `fixtures/scripts/notes-inspector-tabs-flow.json` switches the inspector to massCode's Outline/Links/Annotations tabs, parses ATX/Setext headings outside code/quotes/lists, groups/filters TODO/NOTE/IMPORTANT/WARNING callouts, and clicking the WARNING row focuses the editor at the exact callout byte position; `docs/assets/notes-inspector-tabs.png` is the capture and `ui-state.json` persists `noteInspectorTab: annotations`. Core coverage verifies upstream outline hierarchy/end-position semantics and annotation ordering/ranges/duplicate/ignored-code behavior. Compact List is also available as a command-palette action because Rune does not yet expose massCode's native View menu. Upstream's visual date picker, exact undo conflict/rename semantics, dock badge integration, and hourly long-running scheduler validation remain missing.

`fixtures/scripts/notes-editor-settings-flow.json` edits the Notes preferences pane, selects Relaxed line height, toggles width/line-number settings, then uses Tab in the editable note input; persisted preferences contain `notesEditorFontSize: 18`, `notesEditorLineHeight: 1.7`, `notesEditorLineNumbers: true`, and massCode's other editor keys, while the Markdown file records inserted spaces. `fixtures/scripts/notes-editor-visual-flow.json` captures the resulting raw editor in `docs/assets/notes-editor-settings.png`/`docs/assets/notes-editor-settings-tree.json`: optional line-number gutter, font-size/line-height changes, heading/list/quote/link/bold/inline-code/fenced-code decorations, and wrapped lines numbered only at logical-line starts. Core preference coverage round-trips all eight upstream keys and defaults. The annotation filter now resets when the selected note changes, matching upstream local-filter semantics. Honest gaps: Rune's `text_input` cannot yet combine a proportional configured body font, per-range configured code font, and its built-in code-block gutter, so the current gutter implementation uses code blocks and keeps the raw editor visually monospaced; `span_family` is explicitly ignored on inputs; `limitWidth` now applies to Live Preview, while `wrapTables` remains inert because live table widgets are not yet implemented.

`fixtures/scripts/notes-editor-live-preview-flow.json` verifies massCode's default Live Preview mode: the footer selector shows Live Preview, heading/hash, bold, inline-code, link, quote, list, task-marker, and fence markup is display-projected without mutating the Markdown source, body text uses the configured proportional family, and width limiting applies. `fixtures/scripts/notes-editor-visual-flow.json` opens the same footer selector, chooses Raw, verifies the optional line-number gutter plus syntax decorations in `docs/assets/notes-raw-editor.png`, and persists `noteEditorMode: "raw"` in the vault UI state. `fixtures/scripts/notes-flow.json` now types through Live Preview rather than a separate edit toggle and verifies that `Verification line` is appended to the real Markdown file. Captures are `docs/assets/notes-live-preview.png` and `docs/assets/notes-raw-editor.png` with matching tree JSON. Live Preview additionally replaces internal `[[...]]` links with their labels without changing the source (`docs/assets/notes-live-internal-links.png`), supports plain clicks on checkbox replacements (`fixtures/scripts/notes-editor-live-task-flow.json`, `docs/assets/notes-live-task-toggle.png`), and supports primary-modifier clicks on internal targets (`fixtures/scripts/notes-editor-live-internal-link-flow.json`, `docs/assets/notes-live-internal-navigation.png`). Live Preview remains narrower than upstream: concealed ranges are line/caret-smart rather than full CodeMirror decoration semantics, links do not yet show hover previews in editable mode, external-link opening is implemented but not separately evidenced in headless captures, tables/images/callouts/Mermaid/drawing widgets are not yet rendered inline, and replacement/concealment behavior around complex nested Markdown remains approximate.

`fixtures/scripts/notes-export-html-flow.json` opens the note context menu, chooses Export to HTML, answers the save dialog, and produces a styled standalone HTML document with the Release Rollout Matrix title, table markup, and internal-note anchors. `fixtures/scripts/notes-export-pdf-flow.json` follows the same path for PDF and produces a valid `%PDF` document. `fixtures/scripts/notes-link-picker-open-flow.json` types `[[Re` in editable Live Preview and verifies the grouped internal-link picker over snippets, HTTP requests, notes, and planned-note creation in `docs/assets/notes-link-picker.png`/`docs/assets/notes-link-picker-tree.json`. `fixtures/scripts/notes-link-picker-flow.json` selects `API Response Example`, persists `[[API Response Example]]`, switches to preview, clicks the rendered internal link, and verifies navigation into the code snippet workspace. `fixtures/scripts/notes-planned-link-flow.json` creates a planned note token, activates it from preview, rewrites the source Markdown to `[[note:10]]`, creates the inbox target, and navigates to `PlannedTargetX` in `docs/assets/notes-planned-link.png`/`docs/assets/notes-planned-link-tree.json`. `fixtures/scripts/notes-outgoing-internal-flow.json` verifies that inserting a snippet internal link makes the inspector report `Outgoing links 1` with a linked cross-space `API Response Example` row in `docs/assets/notes-outgoing-internal-tree.json`. `fixtures/scripts/notes-folder-site-export-flow.json` exercises the Notes folder context menu and scripted folder picker, exporting the demo `Development` subtree as a static HTML site with per-note pages, index navigation, breadcrumbs, rewritten internal links, and embedded client-side search; the resulting popup/status evidence is in `docs/assets/notes-folder-site-export-tree.json`. `fixtures/scripts/notes-folder-actions-flow.json` verifies note-folder context-menu rename and emoji icon assignment: `Renamed Workspace` and `🚀` appear in `docs/assets/notes-folder-actions-tree.json`, while the vault `.meta.yaml` records `name: Renamed Workspace` and `icon: emoji:🚀`; core behavior tests cover folder move/cycle rejection/delete-to-trash semantics. `fixtures/scripts/notes-folder-drag-flow.json` drags a note onto another folder and drags the `Development` folder onto `Architecture`; the resulting vault physically contains `notes/Architecture/Release Rollout Matrix.md` plus the nested `notes/Architecture/Development` subtree, with tree evidence in `docs/assets/notes-folder-drag-tree.json`. A hover-preview implementation is present, but scripted pointer movement currently does not invoke Rune `on_link_hover` for the transformed pill link; this is tracked as an investigation in `docs/rune-issues.md` rather than claimed as verified parity.

`fixtures/scripts/notes-mindmap-flow.json` proves a selected note opens a native Mermaid mindmap (`note-mindmap`, zoom controls, export actions) replacing the editor. `fixtures/scripts/notes-mindmap-export-flow.json` answered the save dialog with `/tmp/note-mindmap-export.png` and produced a valid 1428×458 PNG. `fixtures/scripts/notes-presentation-flow.json` proves presentation mode hides the notes sidebars/editor, shows Markdown preview plus presentation controls, and previous-note navigation reaches `API integration checklist` with counter `8 / 9`; captures live in `docs/assets/notes-mindmap.png` and `docs/assets/notes-presentation.png`.


The same run verifies real note-folder creation, massCode-compatible notes state, Markdown frontmatter/body persistence, and notes-space UI navigation. `docs/assets/notes-space.png` is the current offscreen render of the notes workspace.

## HTTP-space foundation

`fixtures/scripts/http-flow.json` switches to HTTP, opens Body, then History. `docs/assets/http-space.png` is the current offscreen render: rail, sidebar collections/environments, method-colored request rows, URL/method header, request tabs, response/history shell. Core behavior coverage includes a loopback TCP server verifying method, interpolated URL/query, headers, JSON response capture, preservation of text bodies when `Content-Type` is absent, and massCode `.history/<request>/index.yaml` persistence.

`fixtures/scripts/http-edit-flow.json` edits the first query row to `category=bags`; the resulting `Products list.md` frontmatter contains those exact key/value/enabled values. `docs/assets/http-params.png` shows the editable row UI. `fixtures/scripts/http-send-flow.json` runs against a loopback Python HTTP server with `MASSCODE_DEMO_HTTP_BASE=http://127.0.0.1:18765`, clicks Send, renders massCode-style right-aligned `Status`/`Time`/`Size` metadata and the inner Body tab, and writes `.history/1/index.yaml` plus a JSON snapshot. `docs/assets/http-response.png` is the verified response view; the body viewer uses syntax highlighting, line numbers, read-only editing state, and pretty-printed JSON. `fixtures/scripts/http-response-sections-flow.json` opens the inner Headers tab and verifies the four loopback response headers in `docs/assets/http-response-headers.png`; a seeded runtime-rule run verifies the conditional Test Results tab, pass counts, extraction/assertion rows, and `docs/assets/http-response-tests.png`. Script test logs/tests share the same result surface, but exact upstream grouping/collapsible presentation remains partial. The network request runs on a worker thread and is reintegrated on the UI thread, rather than blocking frame rendering.

`fixtures/scripts/http-auth-flow.json` opens Auth, cycles to bearer, types `demo-token`, and verifies the token in request frontmatter; optional empty auth fields are omitted. `docs/assets/http-auth.png` is the capture. `fixtures/scripts/http-form-flow.json` cycles Body to `form-urlencoded`, adds a structured row, types `title=Rust mug`, and verifies those exact `formData` entries in frontmatter. `docs/assets/http-form.png` is the capture.

`fixtures/scripts/http-runtime-flow.json` uses a seeded request whose frontmatter contains massCode runtime v2 extraction/assertion rules. Against a loopback JSON server it clicks Send, verifies `Status 200`, then opens Assertions and renders passing rows for `status ok`, `token exists`, and extraction `token`. `docs/assets/http-runtime.png` is the capture. The behavior suite also covers runtime transport redirects, 303 method rewriting with Referer stripping, cross-origin sensitive-header stripping, exact automatic/manual Cookie merging across redirect hops, response truncation at `maxResponseBytes`, GraphQL/binary/form construction, bearer auth injection, collection rename/move cycle rejection, and massCode collection-delete semantics where contained requests move to root with `isDeleted: 1` and `folderId: null`.

`fixtures/scripts/http-runtime-edit-flow.json` edits the first assertion expected value through the Assertions UI; the resulting frontmatter contains `expected: 201` while preserving the second rule, proving runtime-rule editing round-trips rather than replacing the whole runtime object. `docs/assets/http-runtime-editor.png` shows the editable rows and latest results.

`fixtures/scripts/http-scripts-flow.json` uses massCode-shaped pre/post JavaScript in frontmatter. The script explicitly taps **Trust scripts**, clicks Send against the loopback server, and renders passing script results for both phases (`method is GET`, `status is 200`) plus variable-write counts; the response panel shows real `Status 200` headers. `docs/assets/http-scripts.png` is the capture. Script execution uses Rune PsychoScript with UI bindings disabled, a 500 ms CPU-time budget, a 16 MiB heap budget, no filesystem/network host functions, a massCode-shaped `mc` API, and local per-request trust grants outside the vault. `fixtures/scripts/http-script-edit-flow.json` replaces the pre-request editor content and verifies `preRequest: mc.variables.set('edited', 'yes');` in request frontmatter.

`fixtures/scripts/http-environment-flow.json` opens Variables, adds `tenant=rust-shop` through editable environment rows, and verifies the exact nonsecret entry in `http/.state.yaml`; protected `secretKeys` remain excluded by storage normalization. `docs/assets/http-environment.png` is the capture. Core coverage also verifies massCode-style cURL preview interpolation/quoting and clipboard menu actions now copy either that command or the `masscode://goto` request link.

`fixtures/scripts/http-collection-flow.json` seeds a collection config with inherited headers/variables plus pre/post scripts and a status assertion. The flow separately trusts the collection script in the collection panel and the request script in the Scripts tab, matching massCode's scoped trust model; the run shows `collection preRequest`, `request preRequest`, `request postResponse`, and `collection postResponse` passing in massCode's child-first post-response order against a real HTTP 200. `docs/assets/http-collection.png` is the capture; the accessibility tree contains the fourth scrolled result even when the compact viewport clips it visually. Core behavior coverage verifies nested collection variable override, nearer-scope header replacement, inherited bearer auth, transport scalar merging, extraction override-by-name, and parent-before-child assertion order.

`fixtures/scripts/http-import-bruno-flow.json` imports `fixtures/http/bruno-opencollection.yml` through the real file dialog, creating the nested Users collection, path/query parameters, bearer auth, JSON bodies, example environment variables, massCode runtime assertions, and a safe `IMPORT_REQUIRES_ADAPTATION` script block. `docs/assets/http-import-bruno.png` is the capture.

`fixtures/scripts/settings-flow.json` opens Settings, edits persisted HTTP timeout/redirect defaults, toggles follow-redirects off, and verifies the exact JSON written under `.config/scripta/preferences.json`, including `httpSkipCertificateVerification: true` and `httpEncodeUrl: false`. `docs/assets/settings.png` is the capture. These preferences are merged into HTTP execution only when request/collection runtime does not override them. `fixtures/scripts/vault-doctor-flow.json` opens Storage settings in a vault containing invalid frontmatter and merge markers, scans with Vault Doctor, and verifies blocked conflict rows in `docs/assets/vault-doctor.png`; the malformed files no longer prevent the code/notes/HTTP vaults from opening, which is required for repair workflows. Vault Doctor currently previews duplicate ids, merge markers, invalid frontmatter, missing folder metadata, unregistered files, conflicted-copy names, and math/environment state issues, and applies non-destructive safe repairs (frontmatter/registration/folder metadata synchronization, dangling math state, and malformed HTTP environment state) without guessing merge-conflict or duplicate-id ownership. `fixtures/scripts/vault-doctor-apply-flow.json` verifies that a dangling math `activeSheetId` is repaired through the Settings action; `docs/assets/vault-doctor-apply.png` is the capture. `fixtures/scripts/vault-doctor-decision-flow.json` scans duplicate ids, chooses one visible file as owner, verifies the other file receives a new frontmatter id without losing its body, and ends with a clean report in `docs/assets/vault-doctor-decision.png`. Merge-conflict resolution UI, cloud placeholders, notes asset migration, secret remapping, and exact upstream result-row statuses remain missing.

`fixtures/scripts/http-runner-flow.json` runs the E-commerce collection against a loopback server, renders two `200` runner rows, and writes one redacted history snapshot per request. `docs/assets/http-runner.png` is the capture. `fixtures/scripts/http-runner-scripts-flow.json` first edits and trusts a request script, then completes a collection run without `HTTP_SCRIPT_FAILED`; `fixtures/scripts/http-runner-script-failure-flow.json` uses `mc.assert(false)` and verifies that the same execution pipeline marks the affected runner step failed and stops the following request by default. Runner execution now shares the single-request implementation: scoped pre/post scripts, trust enforcement, destination protection, pre-post-response runtime extraction evaluation, sequential session-variable propagation between runner steps, conditional session-variable writes, massCode failure semantics for transport errors, HTTP status, script/test failures, and failed runtime checks. Runner rows stream into the UI as each step finishes, expose compact script/assertion/extraction result groups, stop after failure by default with a continue-on-failure control, and support cancellation between steps. Prepared runs now follow upstream ordering semantics: direct requests sort by `createdAt`/id, nested folders recurse in `orderIndex`/`createdAt`/id order, websocket requests and cycles are excluded or rejected, the snapshot caps at 500 requests, and the run starts only after a separate Start action. Ready rows can be drag-reordered before execution; `fixtures/scripts/http-runner-reorder-flow.json` drags `Create product` ahead of `Products list` and verifies the reordered execution snapshot in `docs/assets/http-runner-reorder.png`. `fixtures/scripts/http-runner-cancel-flow.json` uses a delayed loopback server and verifies that cancellation after the first in-flight request prevents the second request from running; true in-flight transport abortion, run adoption/polling across app ownership, retries, and GraphQL status remain missing.

`fixtures/scripts/http-cookies-flow.json` uses the same collection runner against a loopback server that emits `Set-Cookie`. The second runner step sends `Cookie: session=abc`; a fresh second app process using the same Scripta config home also sends the cookie on its first step, proving massCode-style vault-scoped cookie persistence outside the vault for both session and persistent cookies. `docs/assets/http-cookies.png` is the capture. Cookies are recorded from response `Set-Cookie` headers on every manually followed redirect hop, replayed through a dedicated cookie store, and merged ahead of manual Cookie values in one header. Structured cookie editing/domain grouping, overall timeout/cancellation semantics across redirect chains, and proxy support remain partial parity gaps.

`fixtures/scripts/http-response-cookies-flow.json` sends a request to a loopback server returning `Set-Cookie: session=abc; Path=/; Max-Age=3600`, then opens the response Cookies tab and verifies the parsed response cookie plus the persisted vault cookie-jar row in the accessibility tree. `docs/assets/http-response-cookies.png` is the capture. `fixtures/scripts/http-cookie-clear-flow.json` clears the jar through the UI and verifies the persisted JSON becomes an empty cookie list. Individual receipt deletion and per-request disablement are implemented, and the devtools dialog now supports raw validated editing; structured per-cell editing, domain grouping, and exact expiry presentation remain missing.

`fixtures/scripts/http-preview-flow.json` switches the bottom-panel Preview tab from cURL to Axios and verifies generated Axios source in the accessibility tree plus persisted `httpPreviewFormat` preference JSON. `docs/assets/http-preview.png` is the capture. `fixtures/scripts/http-preview-raw-flow.json` disables interpolation and verifies `{{baseUrl}}` remains unexpanded. `fixtures/scripts/http-preview-cookies-flow.json` seeds a loopback cookie, returns to Preview, and verifies `Cookie: session=abc` in the generated raw HTTP preview; `docs/assets/http-preview-cookies.png` is the capture. Preview generation now covers massCode's local `http`, `curl`, `fetch`, and `axios` formats using effective collection headers/auth/variables, an interpolation toggle, and automatic-cookie composition merged ahead of manual Cookie values; the broader `httpsnippet` target matrix, binary/multipart warning UI, and upstream client-tabs preferences remain missing.

`fixtures/scripts/http-cookie-disable-flow.json` sends once to seed the vault cookie jar, disables the jar from the request Settings tab, then sends again. The loopback server receives no `Cookie` header on either request and the persisted cookie state contains the stored cookie plus `disabled_requests: ["1"]`, matching massCode's per-request opt-out model. `docs/assets/http-cookie-disable.png` is the capture.

`fixtures/scripts/http-websocket-flow.json` runs against `fixtures/http/ws_echo.py` with `MASSCODE_DEMO_WS_BASE=ws://127.0.0.1:18767`, opens the seeded `Store events` WebSocket request, connects, sends `hello {{wsBase}}`, and verifies a live `open` state plus incoming `welcome`, outgoing interpolated `hello ws://127.0.0.1:18767`, and incoming echo rows in `docs/assets/http-websocket-tree.json`. `docs/assets/http-websocket.png` is the capture. Core coverage verifies asynchronous text round trips, outgoing send logging, time/byte metadata, query interpolation/replacement, bearer/custom handshake headers, rejection of forbidden `sec-websocket-*` handshake headers, and the 1 MiB outgoing-message limit. WebSocket execution runs on a worker Tokio task rather than blocking the Rune UI thread. The UI now uses the massCode-shaped Message tab backed by the request body, hides HTTP-only editor tabs for WebSocket requests, renders incoming/outgoing rows with time/byte/kind/truncation metadata, caps the visible log at 100 entries with a dropped count, displays close codes and handshake HTTP statuses, invalidates the connection when the active environment changes, and excludes WebSocket requests from collection runs. Exact handshake error taxonomy, write-buffer backpressure, proxy/certificate controls, adoption/session-generation invalidation, history/AI redaction, and exact upstream lifecycle semantics remain missing.

`fixtures/scripts/http-import-openapi-flow.json` imports `fixtures/http/openapi-petstore.yaml` through the real file dialog, creating tagged folders, executable operations, bearer auth placeholders, schema-derived JSON bodies, and a massCode-compatible examples environment. `docs/assets/http-import-openapi.png` is the capture.

`fixtures/scripts/notes-inspector-flow.json` opens the Notes inspector, enters YAML properties, and verifies the property is persisted into note frontmatter while backlinks/outgoing wiki links render in the inspector. `docs/assets/notes-inspector.png` is the capture.

`fixtures/scripts/tools-flow.json` opens DevTools, types `Hello World`, switches to Base64 Converter, and verifies live encoded/decoded output in the accessibility tree. `docs/assets/tools.png` is the capture.

`fixtures/scripts/math-flow.json` creates a math sheet, enters assignment arithmetic, percentage language, unit/temperature conversion, calendar arithmetic, and `sqrt(16)`, waits for autosave, and verifies per-line results plus persistence in `math/.state.yaml`. `docs/assets/math.png` is the capture; `docs/assets/math-tree.json` contains the typed source and outputs (`30`, `3.1068559612 mile`, `212 °F`, `30 days`, `4`). Core coverage also verifies natural operator aliases, `prev`, compact magnitude suffixes, fractions-of quantities, inline and contiguous-block sum/average/median/count, decimal rounding, nearest rounding, hex formatting, relative date arithmetic, weekday resolution, plural/case-sensitive unit conversion, and massCode-compatible sheet persistence. `fixtures/scripts/math-drawing-rename-flow.json` renames a seeded sheet through the context menu and verifies `name: Budget Model` in `math/.state.yaml`. Live exchange rates, full timezone conversion, exact mathjs unit algebra, and locale-specific parsing remain missing.

`fixtures/scripts/drawings-flow.json` creates a drawing, drags a native freehand stroke on the Rune vector canvas, waits for autosave, and verifies a massCode-compatible `.excalidraw` JSON file containing a freedraw element. `docs/assets/drawings.png` is the capture. `fixtures/scripts/drawing-export-flow.json` then exports the locally editable freedraw scene as bounded standalone SVG through Rune's native save dialog; the verification run wrote `/tmp/drawing-export.svg` with a `viewBox` and freedraw polyline geometry. `docs/assets/drawing-export.png` and its tree are the visual evidence. PNG export uses the same SVG through the existing pure-Rust resvg rasterization path. `fixtures/scripts/math-drawing-rename-flow.json` also renames `Sketch` through the drawing context menu, verifying the real vault file becomes `Roadmap.excalidraw`; `fixtures/scripts/drawing-restore-flow.json` restarts the app and verifies the persisted active drawing remains selected, with visual evidence in `docs/assets/drawing-restore.png`. Clipboard export, exact Excalidraw scene rendering, shapes/text/images/arrows, selection, zoom/pan, and notes embedding remain missing.

`fixtures/scripts/http-import-postman-flow.json` uses Rune's scripted file-dialog event with `fixtures/http/postman-shop.json`, imports a nested Postman collection through the real picker path, and verifies `Imported Shop API` / `Products` / `Create product` in the accessibility tree plus massCode-compatible files under `http/Imported Shop API`. `docs/assets/http-import-postman.png` is the capture. Core coverage verifies hierarchy, variables, bearer-inheritance intent, query splitting, URL-encoded body entries, and request-file persistence.

`fixtures/scripts/http-transport-flow.json` opens Settings, enters `timeoutMs: 1234` and `maxRedirects: 2`, cycles follow redirects to false, sets `followOriginalHttpMethod: true`, `followAuthorizationHeader: false`, `skipCertificateVerification: true`, `encodeUrl: false`, and `removeRefererHeaderOnRedirect: true`, and verifies those exact runtime transport keys in request frontmatter. `docs/assets/http-transport.png` is the capture. Core coverage uses a real TLS loopback server with a self-signed certificate to prove that verification fails by default and succeeds only with explicit `skipCertificateVerification`. Core coverage uses a loopback server to prove `encodeUrl` changes both execution and generated request previews (`a/b%25` versus `a%2Fb%2525`). HTTP protocol-version controls remain unavailable.

`fixtures/scripts/http-graphql-flow.json` switches a request to GraphQL, edits the structured query/variables editors, cycles the operation selector, and verifies a massCode-compatible draft envelope in frontmatter. `docs/assets/http-graphql.png` is the capture. Core coverage verifies POST-only validation, duplicate/ambiguous operation rejection, subscription rejection, interpolated variables, generated `application/graphql-response+json` Accept headers, and success/errors/invalid response classification; schema-assisted completion and exact upstream editor layout remain missing.

`fixtures/scripts/http-devtools-console-flow.json` edits and trusts a script containing `console.log`, sends against loopback HTTP, opens the bottom devtools Console, and expands the network row. `docs/assets/http-devtools-console.png` is the capture and `docs/assets/http-devtools-console-tree.json` verifies the network status/duration plus script log entry. `fixtures/scripts/http-terminal-flow.json` opens the Terminal tab, starts a real PTY shell in the vault, types `echo scripta-terminal-ok`, and verifies both the shell echo and output through the vt100 screen. `docs/assets/http-terminal.png` is the capture and `docs/assets/http-terminal-tree.json` is the semantic evidence. `fixtures/scripts/http-cookie-dialog-flow.json` opens the massCode-style Cookies dialog, adds a cookie, edits its raw `Set-Cookie` value to `session=edited; Path=/; Secure; HttpOnly`, saves it, and filters the table. `docs/assets/http-cookie-dialog.png` is the capture and `docs/assets/http-cookie-dialog-tree.json` is the semantic evidence; core coverage also proves secure-cookie scheme behavior, replacement deduplication, and invalid-edit preservation. The dock now has massCode-shaped Console/Terminal footer controls, console filtering/copy/clear/expandable rows, terminal command execution/interrupt/restart, and a cookie manager with search/add/delete/clear/raw editing; direct keystroke/escape-sequence terminal input, terminal selection copying, resize-aware dimensions, detached console, network pending/update lifecycle, AI redaction semantics, structured per-cell cookie editing, and a date/time expiry picker remain missing.


`fixtures/scripts/http-rename-flow.json` edits the massCode-style request-name field; autosave renames `Products list.md` to `Renamed products.md` and writes `name: Renamed products` in frontmatter. `docs/assets/http-rename.png` is the capture. Sibling-name conflict validation remains missing.

`fixtures/scripts/http-collection-edit-flow.json` opens a collection folder, edits its massCode-compatible YAML configuration, autosaves it, and verifies documentation, headers, auth, and runtime mappings in `http/.state.yaml`. `docs/assets/http-collection-edit.png` is the capture.

`fixtures/scripts/http-destination-flow.json` trusts a pre-request script that rewrites `baseUrl` to another origin. The accessibility tree records massCode's `destination` script error and no network request is attempted. `docs/assets/http-destination.png` is the capture.

`fixtures/scripts/http-history-flow.json` opens History and restores a persisted massCode snapshot; the tree then contains decoded response headers/body rather than the empty response state. `docs/assets/http-history.png` is the capture.

`fixtures/scripts/http-environment-rename-flow.json` renames the active environment through the Variables tab and verifies `name: Renamed local` in `http/.state.yaml`. `docs/assets/http-environment-rename.png` is the capture.

`fixtures/scripts/http-secrets-flow.json` seeds `secretKeys` in `.state.yaml`; the resulting accessibility tree shows the locked `API_KEY` row, a Rune `password-input`, protection/reveal controls, and no secret value in the vault. The app uses the OS keychain when available and redacts secret/session values before writing history snapshots. Headless Linux secret-service availability is platform-dependent, so keychain persistence itself is not proven in this VM. `docs/assets/http-secrets.png` is the capture.
