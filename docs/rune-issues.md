# Rune limitation and issue log

Purpose: every framework problem encountered during the massCode 1:1 port gets a concrete entry here before we consider opening upstream issues at `anomalyco/rune`.

Entries are separated into:

- **Confirmed app workaround** — behavior exists, but massCode has to work around it or the semantics are surprising enough to document upstream.
- **Investigating** — the capability may exist in Rune; do not file an upstream issue until the existing APIs are ruled out.
- **Upstream candidate** — concrete missing capability with reproduction/evidence and proposed issue text.

## Confirmed app workarounds

### RU-001: Script modifiers distinguish physical Ctrl from primary-command chords

Status: fixed upstream in [#6494](https://github.com/anomalyco/rune/pull/6494); issue [#6480](https://github.com/anomalyco/rune/issues/6480) is closed. Scripta pins the fixed Rune revision.

Observed while scripting the app in `fixtures/scripts/edit-flow.json`:

```json
{"type": "key", "name": "s", "ctrl": true}
```

On Linux this produces a Control-modified key, not the app-level primary command chord that reaches `Key::Command('s')`. The working scripted form is:

```json
{"type": "key", "name": "s", "cmd": true}
```

Rune's `mods_from_script` maps `cmd` to Control on non-macOS, so this is internally consistent, but it is easy for app authors to write a Linux test that appears to exercise Ctrl+S while never reaching application command handling.

massCode-Rune workaround: use `cmd` in input scripts for cross-platform primary shortcuts.

Possible upstream documentation note: examples that mention Ctrl/Cmd shortcuts should show `"cmd": true` for primary-command scripts and reserve `"ctrl": true` for control-specific bindings.

### RU-013: No embedded webview for HTML/CSS/JS preview rendering

Status: upstream-declared limitation, not a bug. [anomalyco/rune#412](https://github.com/anomalyco/rune/issues/412) (webview support) is closed as not planned, so a true massCode-style sandboxed live preview iframe cannot exist inside a Rune app.

Observed while porting massCode's editor code preview (`src/renderer/components/editor/preview/Preview.vue`), which renders composited HTML/CSS/JS in a sandboxed iframe with `allow-scripts`. massCode parity requires executing untrusted user JavaScript inside the preview, so no pure-Rust HTML renderer subset (e.g. `rune-preview`'s static sanitizer/renderer, which deliberately strips scripts) can substitute.

Scripta workaround: the split preview panel composes the exact upstream document structure (first html/css/javascript fragments, theme-aware default body background, try/catch script wrapper) and delegates live rendering to the system browser through a generated temp file, plus HTML export through the save dialog.

Possible upstream note: none — the upstream decision is explicit. Recorded here so the gap is documented rather than rediscovered.

## Investigating before calling anything missing

### RU-002: CodeMirror-equivalent editing surface

Needed for 1:1 massCode parity:

- syntax highlighting inside an editable multiline editor;
- line numbers;
- bracket matching/closing;
- multiple selections;
- editor-aware undo history;
- search highlighting;
- lint/autocomplete surface;
- large-document virtualization.

Current investigation:

- `rune-edit` already exposes line-number layout support.
- `rune-highlights` provides incremental syntax highlighting with Zed capture names.
- `El::spans` explicitly supports painting syntax/highlight byte ranges over `text_input` without mutating `TextEdit`.
- `rune-kit-core` has diff editing code demonstrating a syntax-colored `text_input`.

Conclusion: mostly app-side composition, not an upstream issue. Scripta now composes `Block::Code`, `El::spans`, concealment, replacements, and line-number styling into its snippet/notes editors. The remaining specific input font-family/gutter conflict is tracked as RU-010.

### RU-003: Application-level resizable split-panel primitive

massCode uses drag-resizable sidebar/list/editor panels with persisted dimensions and minimum constraints.

Current investigation: Rune has low-level pointer/drag input and layout growth, and `rune-kit-core` has shell/dock-related machinery. No parity gap has been confirmed yet.

### RU-004: Context menus, command palette, dialogs, and toast notifications

massCode needs context menus, modals, command palette, and transient notifications.

Current investigation: Rune has popup/menu/action infrastructure and overlay windows. Whether there is a ready app-level notification center or command palette component is still unverified.

### RU-005: Markdown live-preview editor extensions

massCode notes need hidden markup, tables, callouts, image blocks, internal links, task checkboxes, Mermaid blocks, drawing embeds, and live-preview/preview modes.

Current investigation update: `rune-kit` Markdown is now integrated in the notes preview. It already supplies tables, task checkbox offsets, selectable text, fenced-code rendering, and `InputTransform` raw-source remapping. massCode uses that transform for `[[note]]` links without breaking checkbox byte offsets. The remaining gap is a live Markdown editing surface (WYSIWYG-like concealed markup while editing), not the existence of a Markdown renderer. No upstream issue is justified until a focused prototype proves the editing surface cannot be composed from `rune-edit` rich text and the Markdown parser.


### RU-006: Multiline `text_input` requires an explicit newline mode

Status: fixed upstream in [#6494](https://github.com/anomalyco/rune/pull/6494); issue [#6481](https://github.com/anomalyco/rune/issues/6481) is closed. Scripta pins the fixed Rune revision.

Observed in math/notes/tool editors: Enter activation does not insert a newline in multiline text inputs unless the element sets:

```rust
.return_inserts_newline(true)
```

This is easy to miss because the visual control is already multiline and the failure mode looks like focus or key handling is broken. Scripta uses the flag consistently for Markdown, math, YAML, JSON, and freeform tool editors.

Possible upstream documentation note: multiline editor examples should explicitly call out that multiline sizing/height does not itself imply newline insertion.

### RU-007: Mixed typed drag payloads require an untyped fallback path

Status: fixed upstream in [#6498](https://github.com/anomalyco/rune/pull/6498); issue [#6483](https://github.com/anomalyco/rune/issues/6483) is closed. Scripta now chains typed `.on_payload_drop_as` handlers for mixed snippet/folder and note/folder drop targets.

Rune supports typed drag payloads through `DragPayload`, `.on_drag_payload`, `.drag_preview_label`, `.accepts_payload`, and `.on_payload_drop`. In the Scripta sidebar, rows can accept multiple payload types (for example snippets and HTTP requests/folders). The reliable composition is untyped `.on_payload_drop` plus `downcast_ref` for each concrete payload type.

This is workable, but the typed API gives the impression that multiple typed handlers can be attached directly. Scripta keeps this as a documentation candidate until a minimal example proves whether direct multi-type registration is intended.

### RU-008: Scripted `type` targets focus, not element position

Status: fixed upstream in [#6494](https://github.com/anomalyco/rune/pull/6494); issue [#6482](https://github.com/anomalyco/rune/issues/6482) is closed. Scripta pins the fixed Rune revision.

Headless scripts must first tap/focus a text input before:

```json
{"type": "type", "text": "..."}
```

The event goes to the currently focused element rather than to a key-derived position. In the first math script, typing immediately after clicking a creation button sent Enter/key input to the button and created extra sheets. Scripta fixtures now explicitly tap the target input before typing.

This is coherent automation semantics, but worth documenting because `"key"` appears in many script events and can be misread as positional targeting.

### RU-009: Platform popup/file-picker APIs exist but have platform-specific behavior

Status: investigating; currently not an upstream issue.

Confirmed positive findings while porting massCode:

- `Tx::pick_file`, `Tx::pick_files`, `FileDialogOptions`, and `FileHandle::read_bytes` work in the import flow.
- Headless scripts can answer dialogs with `{"type":"file-dialog","path":"..."}`.
- Popup menus can render in-window on Linux through the fallback path even when native menu support is platform-specific.
- `tx.copy(text)` is available for clipboard writes.
- `SecretInput` supports hidden/revealed password-style values.
- `canvas(Shape::stroke(...)).on_drag` supplies element-local drawing coordinates.
- `ImageCache::file_scaled`, `svg`, `load_scaled`, and `load_mime` cover local/generated image embeds. Native `ImageCache::url` intentionally has no HTTP client; Scripta fetches remote bytes itself, then uses `load_scaled`/`load_mime`. This is documented upstream behavior rather than a bug.

These were initially suspected missing capabilities but turned out to be composition/documentation work rather than upstream blockers.

## Upstream candidates

Do not file an issue from speculation; each candidate must have a minimal reproduction or explicit API evidence, an explanation of why existing Rune APIs cannot express it, and the massCode feature blocked by it.

### RU-010: Per-range font families inside editable `text_input`

Status: implemented upstream in [#6569](https://github.com/anomalyco/rune/pull/6569); issue [#6556](https://github.com/anomalyco/rune/issues/6556) is closed. Scripta now applies configured body/code families with input-safe `.span_styles`.

massCode Notes has separate `fontFamily` and `codeFontFamily` settings. A faithful raw Markdown editor needs normal text in the configured body family while inline and fenced code ranges use the configured code family.

Current Rune evidence:

- `TextStyle::family` configures the whole input.
- `Span` decorations can mark ranges as `mono`, but cannot select an arbitrary family.
- `El::span_family` accepts arbitrary families, but its API documentation says it is ignored on `text_input`.
- `Block::Code` provides the line-number gutter used by Scripta, but code blocks force monospace shaping for every line, so it cannot be combined with a proportional configured body font.

Consequence before the fix: Scripta chose the built-in gutter and accepted monospaced raw-editor text as a compromise. After Rune #6569, raw-mode noncode ranges explicitly use the configured body family while inline and fenced code ranges use the configured code family, preserving the `Block::Code` line-number gutter.

### RU-011: `Markdown::image_frame` keys are overwritten by top-level block keys

Status: fixed upstream in [#6576](https://github.com/anomalyco/rune/pull/6576); issue [#6575](https://github.com/anomalyco/rune/issues/6575) is closed. Scripta removed the `block_keys` workaround and keys clickable drawing frames directly.

Scripta needed a stable automation/accessibility key for clickable drawing embeds in static Markdown Preview. The `image_frame` documentation says an app can key the returned image element, but the Markdown block renderer applies its generated `b{index}` key (or a `block_keys` key) to that same element after the callback returns. Because `El::key` replaces rather than wraps, the frame callback key is lost.

Former workaround: compute drawing-image top-level block byte offsets and pass stable keys through `Markdown::block_keys`. Rune #6576 now preserves explicit keys inside block containers, so Scripta keys the image frame directly and no longer passes those block keys.

## Performance observations that may become upstream reports

The first scripted input run showed input-heavy frames above the 16.67 ms budget:

```text
frame cpu p99 862.215 ms, over budget 44 of 174 frames after the first
```

This is not yet attributed to Rune: the current app performs synchronous vault persistence and rebuilds substantial view state during typing. Treat as an app performance bug first. Only after measuring with persistence removed should any Rune layout/text-input cost be isolated.

Later captures still show high input/animation percentiles in forced headless debug rendering (often p95 around 1.8-2.8 s at 10 fps), while many idle frames are near 8-40 ms and layout node counts are small. This strengthens the need for attribution before any upstream report: forced headless rendering, syntax layout, markdown rebuilds, app state cloning, and Rune text/layout all remain unseparated variables.

## Investigation: input-transformed Markdown link hover does not fire in scripted runs

**Status:** resolved as not an upstream issue. A focused integration reproduction in `crates/scripta/tests/rune_hover_repro.rs` compares a direct custom-scheme pill link with a `[[target]]` link generated through `Markdown::input_transform` in the same selectable Markdown view. Both links fire `on_link_hover` correctly at the pinned Rune revision. Scripta's earlier failure is therefore app/script composition rather than a proven Rune hover bug; remaining investigation belongs in Scripta's scrolling, hit-position, and scripted-dispatch wiring before any upstream report.

### RU-012: `line_widget` heights are fixed before child layout

Status: filed upstream as [#6622](https://github.com/anomalyco/rune/issues/6622).

Scripta Live Preview hides Markdown table source and mounts the rendered table as a full-width `text_input` line widget. The correct height depends on the field width, automatic table column sizing, font-shaped greedy wrapping, padding, and rules. `El::line_widget(at, height, child)` requires that height before layout and forces the child into the same definite height, so the child cannot measure itself and reconcile the gap afterward.

Measured evidence from the demo note at a 265-point editor width: the mounted table was 725.1 points high, Rune's row-estimate approach produced a 643-point reservation, and a conservative hand-written approximation over-reserved by about 95 points at a narrower width. Scripta now approximates the table with direct font measurement and copied automatic-layout rules, which matches this fixture closely but duplicates Rune layout logic and does not generalize to arbitrary children. The upstream request is a measured/auto-height line-widget variant while keeping the fixed-height API.

## RU-014: Vertical text / writing modes

- **Status**: investigating, not yet filed
- **Upstream behavior**: massCode renders the rotating sponsor prompt vertically in the space rail via CSS `writing-mode: vertical-rl` + `rotate-180`.
- **Rune gap**: no element-level 2D rotation or vertical writing-mode support found in the public API (only `rotateY` perspective material bindings). Workaround in Scripta: horizontal tooltip + heart icon.
- **Needed for filing**: confirm whether any transform/rotation API exists for elements; otherwise file as a feature request.

## RU-015 — scripted harness deadlocks on mesa 23.2 llvmpipe under sustained load (filed, upstream-fixed, environment-limited)

**Status:** filed as [anomalyco/rune#6735](https://github.com/anomalyco/rune/issues/6735). Update 2026-12-13: upstream shipped a targeted fix in `554c2be5` (software-adapter `glFinish`-on-submit draining, `softpipe`/`swrast` classified as CPU devices, `WGPU_GL_FENCE_BEHAVIOR` honored), citing this issue. On this machine (Ubuntu 22.04, mesa **23.2.1**) the deadlock persists but moves *inside* the `glFinish` drain itself — the llvmpipe workers idle in futex while the main thread waits, pointing at a mesa-23.2 swrast thread-pool defect rather than a wgpu/Rune bug (the maintainer cannot reproduce on mesa 25.0.7).

**Decisive harness data:** the same scripted AI streaming flow deadlocks 3/3 at the default `--scale 2` (2360x1520, frame cpu mean ~800ms, p95 ~4s) but passes 3/3 cleanly at `--scale 1` (frame cpu mean ~294ms). The deadlock is render-load-dependent: sustained multi-second frames are required to trigger it. **Practical resolution for Scripta: scripted harness runs use `--scale 1` on software-GL machines.** Reported upstream in the issue thread.

**Update 2026-12-13 (AutoFinish verdict):** `WGPU_GL_FENCE_BEHAVIOR=AutoFinish` hangs 3/3 at scale 2 as well. gdb of the hung process shows the main thread blocked *inside `glFinish` itself* (`glow::GlFns::Finish` ← `wgpu_hal::gles::queue::submit` at `queue.rs:1957` — the finish-on-submit path executing exactly as designed) with every llvmpipe worker idle in `pthread_cond_wait` inside `swrast_dri.so`. The failure is therefore fence-behavior-independent: whether wgpu waits on a sync object or drains inline, mesa 23.2's swrast thread pool stalls and the flush never completes. The bug lives in the mesa 23.2 threaded rasterizer, not in wgpu/rune; the only workarounds on Ubuntu 22.04's stock mesa are render-load reduction (`--scale 1`) or a mesa upgrade. Reported upstream in [comment-7674345188](https://github.com/anomalyco/rune/issues/6735#issuecomment-7674345188) with a suggestion to close as external.

**Root-cause evidence (2026-12-12):** a gdb backtrace of a hung scripted session shows the main thread blocked inside `wgpu_hal::gles::fence::Fence::wait` → `glClientWaitSync` (swrast/llvmpipe software rendering) while every llvmpipe worker thread sits idle in futex wait — the GPU fence never signals because no worker is left to complete the frame, so the whole frame loop stalls permanently. This is a wgpu-GLES-on-llvmpipe pipeline starvation deadlock, not application logic: the vault mutations and AI round-trips of the same run had already completed successfully (verified through the filesystem). The flakiness pattern — short scripts usually survive, long-running streamed sessions often stall mid-run — matches a frame-pacing race rather than deterministic behavior, and the release-versus-debug difference originally suspected was noise. Filing upstream is warranted once a minimal repro exists: any Rune example driven continuously for tens of seconds under xvfb+llvmpipe should hit it.

**Update 2026-12-13 (second split):** the original release-versus-debug observation below turned out to be a *separate* upstream bug from the mesa deadlock: at `--scale 1` the debug harness passes the trivial command-palette flow cleanly while the release binary of identical source and Rune revision never progresses a single scripted step — main thread idle in epoll, zero output, no deadlock anywhere. Filed as [anomalyco/rune#6807](https://github.com/anomalyco/rune/issues/6807) with the clean build-mode differential. Practical consequence: installer smoke verification (AppImage/.deb ship release binaries) remains blocked upstream; debug-build harness verification is unaffected at scale 1.

**Original observation:** the same `--scene demo --script flow.json --snap out.png --snap-at done` invocation exits cleanly within seconds against a debug binary but times out against a release binary of the same source under xvfb. strace shows the release process alive and idle in its epoll main loop (X11 traffic flowing, no spin) — the app itself runs fine; the scripted harness simply never completes or exits. The snap sometimes fires and sometimes does not across runs, which suggests a frame-pacing/timing interaction rather than deterministic script progression. Suspected areas: frame-driven script step scheduling interacting with release-mode frame rates (vsync behavior, timerfd quantum), or the headless exit path waiting on a condition the release runtime never satisfies. Needs a minimal reproduction outside Scripta (one of Rune's own examples built in release with a trivial script) before filing upstream.

## RU-016: both harness workarounds resolved upstream-guided

Two updates closed out the remaining harness instability. For the release-mode non-progression (#6807), the upstream bot diagnosed it as intended behavior rather than a bug: release builds without rune's `tooling` cargo feature skip parsing the harness CLI flags by design, so the binary opened a normal interactive window and sat idle. Scripta now enables `features = ["tooling"]` on its rune dependency, which is the documented opt-in for release builds. For the llvmpipe deadlock (#6735), the bot's suggested environment tests pinned the race precisely: `LP_NUM_THREADS=0` does not help (the contention survives inside inline rasterization, now tripping wgpu's deadlock detection instead of hanging), while `GALLIUM_DRIVER=softpipe` completes the same scale-2 streaming flow without deadlock — the race is specific to mesa 23.2's multithreaded llvmpipe rasterizer. However softpipe is NOT a verification substitute: its `--snap` captures come out solid black despite real scene content in layout, so capture-dependent verification stays on llvmpipe at reduced render load (`--scale 1`), which produces correct pixels. The correction was posted to the upstream thread.

## RU-016 — no pointer entry point for additive carets (filed)

**Status:** filed as [anomalyco/rune#6877](https://github.com/anomalyco/rune/issues/6877).

`rune-edit` supports keyboard-driven multiple carets end to end, but there is no way to add a caret at a click position (CodeMirror's Ctrl/Cmd+click), because hit-testing click coordinates against laid-out text is internal to the widget's pointer dispatch. Scripta's editor therefore implements all of massCode's keyboard multi-caret surface but cannot match the mouse-driven additive-caret interaction until the upstream feature lands.
