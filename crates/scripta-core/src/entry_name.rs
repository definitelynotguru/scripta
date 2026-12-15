//! Verbatim port of massCode's `src/shared/entryNameValidation.ts` and the
//! renderer-side message mapping in `src/renderer/utils/entryNameValidationMessage.ts`.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryNameIssue {
    Empty,
    LeadingDot,
    InvalidChars(Vec<char>),
    TrailingDot,
    WindowsReserved,
}

const INVALID_ENTRY_NAME_CHARS: [char; 13] = [
    '#', '<', '>', ':', '"', '/', '\\', '[', ']', '^', '|', '?', '*',
];

pub fn is_windows_reserved(name: &str) -> bool {
    // /^(?:con|prn|aux|nul|com[1-9]|lpt[1-9])(?:\..*)?$/i
    let base = name.split('.').next().unwrap_or(name);
    let lower = base.to_ascii_lowercase();
    matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || (lower.len() == 4
            && (lower.starts_with("com") || lower.starts_with("lpt"))
            && lower.as_bytes()[3].is_ascii_digit()
            && lower.as_bytes()[3] != b'0')
}

pub fn find_invalid_entry_name_chars(name: &str) -> Vec<char> {
    let mut chars = Vec::new();
    for char in name.chars() {
        let is_invalid = INVALID_ENTRY_NAME_CHARS.contains(&char) || (char as u32) <= 0x1F;
        if !is_invalid || chars.contains(&char) {
            continue;
        }
        chars.push(char);
    }
    chars
}

pub fn format_entry_name_validation_chars(chars: &[char]) -> String {
    chars
        .iter()
        .map(|char| {
            if (*char as u32) <= 0x1F {
                format!("U+{:04X}", *char as u32)
            } else {
                char.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn entry_name_validation_issue(name: &str) -> Option<EntryNameIssue> {
    let normalized = name.trim();
    if normalized.is_empty() || normalized == "." || normalized == ".." {
        return Some(EntryNameIssue::Empty);
    }
    if normalized.starts_with('.') {
        return Some(EntryNameIssue::LeadingDot);
    }
    let invalid_chars = find_invalid_entry_name_chars(normalized);
    if !invalid_chars.is_empty() {
        return Some(EntryNameIssue::InvalidChars(invalid_chars));
    }
    if normalized.ends_with('.') {
        return Some(EntryNameIssue::TrailingDot);
    }
    if is_windows_reserved(normalized) {
        return Some(EntryNameIssue::WindowsReserved);
    }
    None
}

/// Upstream's exact en_US messages for each validation issue.
pub fn entry_name_validation_message(issue: &EntryNameIssue) -> String {
    match issue {
        EntryNameIssue::Empty => "Name cannot be empty.".to_string(),
        EntryNameIssue::LeadingDot => "Name cannot start with a dot.".to_string(),
        EntryNameIssue::InvalidChars(chars) => format!(
            "Name cannot contain these characters: {}",
            format_entry_name_validation_chars(chars)
        ),
        EntryNameIssue::TrailingDot => "Name cannot end with a dot.".to_string(),
        EntryNameIssue::WindowsReserved => "This name is reserved on Windows.".to_string(),
    }
}

/// Upstream's exact en_US sibling-conflict messages, keyed by entry kind.
pub fn entry_name_conflict_message(kind: &str) -> String {
    match kind {
        "note" => "A note with this name already exists in this folder.".to_string(),
        "snippet" => "A snippet with this name already exists in this folder.".to_string(),
        "request" => "A request with this name already exists in this folder.".to_string(),
        _ => "A folder with this name already exists at this level.".to_string(),
    }
}

/// Validate a candidate name, returning upstream's exact message when invalid.
pub fn validate_entry_name_message(name: &str) -> Option<String> {
    entry_name_validation_issue(name).map(|issue| entry_name_validation_message(&issue))
}
