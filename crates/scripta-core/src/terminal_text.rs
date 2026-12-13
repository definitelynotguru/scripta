//! Terminal-paste text normalization ported verbatim from massCode's
//! `src/renderer/utils/normalizeTerminalText.ts` (used by the Line Break
//! Normalizer devtool). Reconstructs soft-wrapped shell commands, markdown
//! structure, and code fences from pasted terminal output.

use regex::Regex;
use std::sync::OnceLock;

const COMMAND_NAMES: &[&str] = &[
    "git", "gh", "npm", "pnpm", "yarn", "bun", "deno", "node", "npx", "bunx", "python", "pip",
    "cargo", "go", "docker", "kubectl", "xcodebuild", "xcodegen", "make", "cmake", "curl", "wget",
    "ssh", "rsync",
];

fn command_name_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        let names = COMMAND_NAMES.join("|");
        Regex::new(&format!("^(?:{names})(?:\\s|$)")).expect("valid regex")
    })
}
fn list_marker_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^(\s*)(?:[-+*]|\d+[.)])\s+").expect("valid regex"))
}
fn heading_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^#{1,6}(?:\s+|$)").expect("valid regex"))
}
fn quote_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^>\s?").expect("valid regex"))
}
fn horizontal_rule_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^(?:(?:\*\s*){3,}|(?:-\s*){3,}|(?:_\s*){3,})$").expect("valid regex")
    })
}
fn command_body_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^(?:\.{1,2}/|~/|/)\S*").expect("valid regex"))
}

fn is_command_body(line: &str) -> bool {
    command_body_pattern().is_match(line) || command_name_pattern().is_match(line)
}
fn is_shell_command(line: &str) -> bool {
    (line.starts_with('$') && line.chars().nth(1).is_some_and(|ch| ch.is_whitespace()))
        || is_command_body(line)
}
fn table_cell_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^:?-{3,}:?$").expect("valid regex"))
}
fn is_table_delimiter(line: &str) -> bool {
    if !line.contains('|') {
        return false;
    }
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed
        .split('|')
        .all(|cell| table_cell_pattern().is_match(cell.trim()))
}
fn fence_marker(line: &str) -> Option<String> {
    let trimmed = line.trim_start();
    let mut marker = String::new();
    for ch in trimmed.chars() {
        if ch == '`' || ch == '~' {
            if marker.is_empty() || marker.starts_with(ch) {
                marker.push(ch);
            } else {
                break;
            }
        } else {
            break;
        }
    }
    if marker.len() >= 3 {
        Some(marker)
    } else {
        None
    }
}
fn is_fence_closing_line(line: &str, marker: &str) -> bool {
    let candidate: Vec<char> = line.trim().chars().collect();
    let marker_char = marker.chars().next().unwrap_or('`');
    candidate.len() >= marker.len() && candidate.iter().all(|&ch| ch == marker_char)
}

#[derive(PartialEq, Clone, Copy)]
enum SubBlockKind {
    Code,
    Command,
    List,
    Plain,
    Quote,
    Structure,
}
struct SubBlock {
    kind: SubBlockKind,
    lines: Vec<String>,
}
fn push_sub_block(blocks: &mut Vec<SubBlock>, kind: SubBlockKind, line: &str) {
    if let Some(previous) = blocks.last_mut() {
        if previous.kind == kind && matches!(kind, SubBlockKind::Code | SubBlockKind::Quote) {
            previous.lines.push(line.to_string());
            return;
        }
    }
    blocks.push(SubBlock {
        kind,
        lines: vec![line.to_string()],
    });
}

fn normalize_chunk(lines: &[String]) -> String {
    if lines.iter().any(|line| is_table_delimiter(line)) {
        return lines.join("\n");
    }
    let mut blocks: Vec<SubBlock> = Vec::new();
    for raw_line in lines {
        let line = raw_line.trim();
        let list_match = list_marker_pattern().captures(raw_line);
        if raw_line.starts_with('\t') || raw_line.starts_with("    ") {
            if let Some(previous) = blocks.last_mut() {
                if previous.kind == SubBlockKind::List {
                    previous.lines.push(raw_line.clone());
                    continue;
                }
            }
            push_sub_block(&mut blocks, SubBlockKind::Code, raw_line);
            continue;
        }
        if let Some(captures) = list_match {
            let indent = captures.get(1).map_or("", |m| m.as_str());
            let rest = raw_line[indent.len()..].trim();
            let normalized_line = format!("{indent}{rest}");
            if let Some(previous) = blocks.last_mut() {
                if previous.kind == SubBlockKind::List {
                    previous.lines.push(normalized_line);
                    continue;
                }
            }
            blocks.push(SubBlock {
                kind: SubBlockKind::List,
                lines: vec![normalized_line],
            });
            continue;
        }
        if is_shell_command(line) {
            blocks.push(SubBlock {
                kind: SubBlockKind::Command,
                lines: vec![line.to_string()],
            });
            continue;
        }
        if quote_pattern().is_match(line) {
            push_sub_block(&mut blocks, SubBlockKind::Quote, line);
            continue;
        }
        if heading_pattern().is_match(line) || horizontal_rule_pattern().is_match(line) {
            blocks.push(SubBlock {
                kind: SubBlockKind::Structure,
                lines: vec![line.to_string()],
            });
            continue;
        }
        let mut handled = false;
        if let Some(previous) = blocks.last_mut() {
            if previous.kind == SubBlockKind::List {
                if let Some(last) = previous.lines.last_mut() {
                    *last = format!("{last} {line}");
                }
                handled = true;
            } else if previous.kind == SubBlockKind::Plain {
                previous.lines.push(line.to_string());
                handled = true;
            }
        }
        if !handled {
            blocks.push(SubBlock {
                kind: SubBlockKind::Plain,
                lines: vec![line.to_string()],
            });
        }
    }
    blocks
        .iter()
        .map(|block| {
            if block.kind == SubBlockKind::Plain {
                block.lines.join(" ")
            } else {
                block.lines.join("\n")
            }
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Normalize pasted terminal text exactly like massCode: CRLF collapses to
/// LF, fenced code blocks pass through untouched, blank lines split chunks,
/// and each chunk reassembles soft-wrapped commands, list items, quotes,
/// and plain paragraphs.
pub fn normalize_terminal_text(value: &str) -> String {
    let value = value.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = value.split('\n').collect();
    let mut blocks: Vec<String> = Vec::new();
    let mut chunk: Vec<String> = Vec::new();
    macro_rules! flush_chunk {
        () => {
            if !chunk.is_empty() {
                blocks.push(normalize_chunk(&chunk));
                chunk.clear();
            }
        };
    }
    let mut index = 0;
    while index < lines.len() {
        let raw_line = lines[index];
        if let Some(marker) = fence_marker(raw_line) {
            flush_chunk!();
            let mut fence_lines = vec![raw_line.to_string()];
            while index + 1 < lines.len() {
                index += 1;
                let fence_line = lines[index];
                fence_lines.push(fence_line.to_string());
                if is_fence_closing_line(fence_line, &marker) {
                    break;
                }
            }
            blocks.push(fence_lines.join("\n"));
            index += 1;
            continue;
        }
        if raw_line.trim().is_empty() {
            flush_chunk!();
            index += 1;
            continue;
        }
        chunk.push(raw_line.to_string());
        index += 1;
    }
    flush_chunk!();
    blocks.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_lines_join_with_spaces() {
        assert_eq!(
            normalize_terminal_text("hello\nworld"),
            "hello world"
        );
    }
    #[test]
    fn shell_commands_stay_on_own_lines() {
        assert_eq!(
            normalize_terminal_text("git status\ngit log"),
            "git status\n\ngit log"
        );
    }
    #[test]
    fn crlf_normalizes_to_lf() {
        assert_eq!(normalize_terminal_text("a\r\nb"), "a b");
    }
    #[test]
    fn fenced_blocks_pass_through() {
        let input = "before\n```\nkeep   spacing\n```\nafter";
        assert_eq!(
            normalize_terminal_text(input),
            "before\n\n```\nkeep   spacing\n```\n\nafter"
        );
    }
    #[test]
    fn list_items_reconstruct() {
        assert_eq!(
            normalize_terminal_text("- one\n- two\ncontinuation"),
            "- one\n- two continuation"
        );
    }
    #[test]
    fn tables_pass_through_untouched() {
        let input = "| a | b |\n| --- | --- |\n| 1 | 2 |";
        assert_eq!(normalize_terminal_text(input), input);
    }
    #[test]
    fn dollar_commands_are_commands() {
        assert_eq!(
            normalize_terminal_text("$ ls -la\noutput line"),
            "$ ls -la\n\noutput line"
        );
    }
}

/// massCode's `mapNormalizedCursorIndex` verbatim: best-effort cursor remapping
/// across the normalization, keeping the cursor at the same logical position.
pub fn map_normalized_cursor_index(value: &str, cursor_index: usize, normalized: &str) -> usize {
    let index = cursor_index.min(value.len());
    let byte_at = value.as_bytes().get(index).copied();
    if byte_at == Some(b'\n') || byte_at == Some(b'\r') {
        return normalize_terminal_text(&value[..index])
            .len()
            .min(normalized.len());
    }
    let normalized_suffix = normalize_terminal_text(&value[index..]);
    if normalized_suffix.is_empty() {
        return normalized.len();
    }
    if normalized.ends_with(&normalized_suffix) {
        return normalized.len() - normalized_suffix.len();
    }
    normalize_terminal_text(&value[..index])
        .len()
        .min(normalized.len())
}

#[cfg(test)]
mod cursor_tests {
    use super::*;
    #[test]
    fn cursor_at_newline_maps_to_prefix_length() {
        let value = "hello\nworld";
        let normalized = normalize_terminal_text(value);
        assert_eq!(map_normalized_cursor_index(value, 5, &normalized), 5);
    }
    #[test]
    fn cursor_inside_suffix_survives() {
        let value = "hello\nworld";
        let normalized = normalize_terminal_text(value);
        // normalized is "hello world"; cursor before "world" should track it
        assert_eq!(map_normalized_cursor_index(value, 6, &normalized), 6);
    }
}
