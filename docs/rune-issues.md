# Rune limitation and issue log

Purpose: every framework problem encountered during the massCode 1:1 port gets a concrete entry here before we consider opening upstream issues at `anomalyco/rune`.

Entries are separated into:

- **Confirmed app workaround** — behavior exists, but massCode has to work around it or the semantics are surprising enough to document upstream.
- **Investigating** — the capability may exist in Rune; do not file an upstream issue until the existing APIs are ruled out.
- **Upstream candidate** — concrete missing capability with reproduction/evidence and proposed issue text.

## Confirmed app workarounds

### RU-001: Script modifiers distinguish physical Ctrl from primary-command chords

Status: confirmed app workaround; documentation upstream candidate.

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

Conclusion: not an upstream issue yet. The likely app-side work is composing these APIs into a massCode code-editor component. Missing pieces only become upstream candidates after a focused prototype proves they cannot be expressed.

### RU-003: Application-level resizable split-panel primitive

massCode uses drag-resizable sidebar/list/editor panels with persisted dimensions and minimum constraints.

Current investigation: Rune has low-level pointer/drag input and layout growth, and `rune-kit-core` has shell/dock-related machinery. No parity gap has been confirmed yet.

### RU-004: Context menus, command palette, dialogs, and toast notifications

massCode needs context menus, modals, command palette, and transient notifications.

Current investigation: Rune has popup/menu/action infrastructure and overlay windows. Whether there is a ready app-level notification center or command palette component is still unverified.

### RU-005: Markdown live-preview editor extensions

massCode notes need hidden markup, tables, callouts, image blocks, internal links, task checkboxes, Mermaid blocks, drawing embeds, and live-preview/preview modes.

Current investigation update: `rune-kit` Markdown is now integrated in the notes preview. It already supplies tables, task checkbox offsets, selectable text, fenced-code rendering, and `InputTransform` raw-source remapping. massCode uses that transform for `[[note]]` links without breaking checkbox byte offsets. The remaining gap is a live Markdown editing surface (WYSIWYG-like concealed markup while editing), not the existence of a Markdown renderer. No upstream issue is justified until a focused prototype proves the editing surface cannot be composed from `rune-edit` rich text and the Markdown parser.

## Upstream candidates

None yet. Do not file an issue from speculation; each candidate must have a minimal reproduction, an explanation of why existing Rune APIs cannot express it, and the massCode feature blocked by it.

## Performance observations that may become upstream reports

The first scripted input run showed input-heavy frames above the 16.67 ms budget:

```text
frame cpu p99 862.215 ms, over budget 44 of 174 frames after the first
```

This is not yet attributed to Rune: the current app performs synchronous vault persistence and rebuilds substantial view state during typing. Treat as an app performance bug first. Only after measuring with persistence removed should any Rune layout/text-input cost be isolated.
