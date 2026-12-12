//! massCode Notes editor command transformations.
//!
//! These functions are byte-offset based so the Rune editor can apply them without a
//! CodeMirror-style syntax tree. They intentionally mirror the upstream command behavior;
//! delimiter detection for inline formatting is a pragmatic Markdown approximation.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEditorCommandResult {
    pub text: String,
    pub selection: (usize, usize),
    pub changed: bool,
}

fn ordered_selection(text: &str, selection: (usize, usize)) -> (usize, usize) {
    let len = text.len();
    let mut a = selection.0.min(len);
    let mut b = selection.1.min(len);
    while a > 0 && !text.is_char_boundary(a) {
        a -= 1;
    }
    while b > 0 && !text.is_char_boundary(b) {
        b -= 1;
    }
    if a <= b { (a, b) } else { (b, a) }
}

fn word_range(text: &str, position: usize) -> Option<(usize, usize)> {
    if position > text.len() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = position;
    for (index, c) in text[..position].char_indices().rev() {
        if is_word(c) {
            start = index;
        } else {
            break;
        }
    }
    let mut end = position;
    for (index, c) in text[position..].char_indices() {
        if is_word(c) {
            end = position + index + c.len_utf8();
        } else {
            break;
        }
    }
    (start < end).then_some((start, end))
}

fn replace_range(
    text: &str,
    from: usize,
    to: usize,
    insert: &str,
    selection: (usize, usize),
) -> NoteEditorCommandResult {
    let mut next = String::with_capacity(text.len() + insert.len());
    next.push_str(&text[..from]);
    next.push_str(insert);
    next.push_str(&text[to..]);
    NoteEditorCommandResult {
        text: next,
        selection,
        changed: true,
    }
}

fn toggle_inline(text: &str, selection: (usize, usize), marker: &str) -> NoteEditorCommandResult {
    let (mut from, mut to) = ordered_selection(text, selection);
    let collapsed = from == to;
    if collapsed && let Some(word) = word_range(text, from) {
        from = word.0;
        to = word.1;
    }
    let m = marker.len();

    if from < to {
        // Selection/caret names the contents inside an existing marker pair.
        if from >= m
            && to + m <= text.len()
            && text[from - m..from] == *marker
            && text[to..to + m] == *marker
        {
            let inner_from = from - m;
            let inner_to = to + m;
            let content = &text[from..to];
            return replace_range(
                text,
                inner_from,
                inner_to,
                content,
                (inner_from, inner_from + content.len()),
            );
        }
        // The full marked span itself is selected.
        if to - from >= m * 2 && text[from..from + m] == *marker && text[to - m..to] == *marker {
            let content = &text[from + m..to - m];
            return replace_range(text, from, to, content, (from, from + content.len()));
        }
    }

    if collapsed && from == to {
        return replace_range(
            text,
            from,
            to,
            &format!("{marker}{marker}"),
            (from + m, from + m),
        );
    }

    let selected = &text[from..to];
    let insert = format!("{marker}{selected}{marker}");
    let selection = if collapsed {
        (selection.0 + m, selection.0 + m)
    } else {
        (from + m, to + m)
    };
    replace_range(text, from, to, &insert, selection)
}

fn insert_link(text: &str, selection: (usize, usize)) -> NoteEditorCommandResult {
    let (mut from, mut to) = ordered_selection(text, selection);
    if from == to
        && let Some(word) = word_range(text, from)
    {
        from = word.0;
        to = word.1;
    }
    let label = &text[from..to];
    let insert = format!("[{label}]()");
    let cursor = from
        + if label.is_empty() {
            1
        } else {
            insert.len() - 1
        };
    replace_range(text, from, to, &insert, (cursor, cursor))
}

fn clear_inline_formatting(text: &str, selection: (usize, usize)) -> NoteEditorCommandResult {
    let (from, to) = ordered_selection(text, selection);
    if from == to {
        return NoteEditorCommandResult {
            text: text.to_string(),
            selection,
            changed: false,
        };
    }
    let mut selected = text[from..to].to_string();
    for marker in ["**", "~~", "==", "`", "*"] {
        selected = strip_paired_markers(&selected, marker);
    }
    replace_range(text, from, to, &selected, (from, from + selected.len()))
}

fn strip_paired_markers(text: &str, marker: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find(marker) {
        let content_start = open + marker.len();
        let Some(close) = rest[content_start..]
            .find(marker)
            .map(|index| content_start + index)
        else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push_str(&rest[content_start..close]);
        rest = &rest[close + marker.len()..];
    }
    out.push_str(rest);
    out
}

fn split_indent(line: &str) -> (&str, &str) {
    let len = line.len() - line.trim_start_matches([' ', '\t']).len();
    line.split_at(len)
}

fn strip_list_prefix(line: &str) -> &str {
    let (indent, rest) = split_indent(line);
    let _ = indent;
    let bytes = rest.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'-' | b'*' | b'+') && bytes[1] == b' ' {
        let after = &rest[2..];
        if after.len() >= 4
            && after.as_bytes()[0] == b'['
            && matches!(after.as_bytes()[1], b' ' | b'x' | b'X')
            && after.as_bytes()[2] == b']'
            && after.as_bytes()[3] == b' '
        {
            return &after[4..];
        }
        return after;
    }
    let digits = rest
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if digits > 0
        && rest.len() > digits + 1
        && rest.as_bytes()[digits] == b'.'
        && rest.as_bytes()[digits + 1] == b' '
    {
        return &rest[digits + 2..];
    }
    rest
}

fn is_bullet(line: &str) -> bool {
    let (_, rest) = split_indent(line);
    rest.len() >= 2
        && matches!(rest.as_bytes()[0], b'-' | b'*' | b'+')
        && rest.as_bytes()[1] == b' '
        && !rest[2..].starts_with("[ ] ")
        && !rest[2..].starts_with("[x] ")
        && !rest[2..].starts_with("[X] ")
}

fn is_task(line: &str) -> bool {
    let (_, rest) = split_indent(line);
    if rest.len() < 6
        || !matches!(rest.as_bytes()[0], b'-' | b'*' | b'+')
        || rest.as_bytes()[1] != b' '
    {
        return false;
    }
    let tail = &rest[2..];
    tail.starts_with("[ ] ") || tail.starts_with("[x] ") || tail.starts_with("[X] ")
}

fn is_ordered(line: &str) -> bool {
    let (_, rest) = split_indent(line);
    let digits = rest
        .bytes()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    digits > 0
        && rest.len() > digits + 1
        && rest.as_bytes()[digits] == b'.'
        && rest.as_bytes()[digits + 1] == b' '
}

fn line_start(text: &str, position: usize) -> usize {
    text[..position].rfind('\n').map_or(0, |index| index + 1)
}

fn line_end(text: &str, position: usize) -> usize {
    text[position..]
        .find('\n')
        .map_or(text.len(), |index| position + index)
}

fn selected_lines(text: &str, selection: (usize, usize)) -> (usize, usize, Vec<String>) {
    let (from, to) = ordered_selection(text, selection);
    let start = line_start(text, from);
    let end = line_end(text, to);
    let lines = text[start..end].split('\n').map(str::to_string).collect();
    (start, end, lines)
}

fn replace_lines(
    text: &str,
    start: usize,
    end: usize,
    lines: Vec<String>,
    selection: (usize, usize),
) -> NoteEditorCommandResult {
    replace_range(text, start, end, &lines.join("\n"), selection)
}

fn toggle_list(text: &str, selection: (usize, usize), kind: &str) -> NoteEditorCommandResult {
    let (start, end, lines) = selected_lines(text, selection);
    let nonblank = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>();
    let targets: Vec<&String> = if nonblank.is_empty() {
        lines.iter().collect()
    } else {
        nonblank.clone()
    };
    let all_match = targets.iter().all(|line| match kind {
        "task-list" => is_task(line),
        "numbered-list" => is_ordered(line),
        _ => is_bullet(line),
    });
    let single_blank_caret = lines.len() == 1 && selection.0 == selection.1;
    let mut number = 1usize;
    let mut cursor = None;
    let next = lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() && !all_match && !single_blank_caret {
                return line.clone();
            }
            if all_match {
                let (indent, _) = split_indent(line);
                return format!("{indent}{}", strip_list_prefix(line));
            }
            let body = strip_list_prefix(line);
            let (indent, _) = split_indent(line);
            let prefix = match kind {
                "task-list" => "- [ ] ".to_string(),
                "numbered-list" => {
                    let prefix = format!("{number}. ");
                    number += 1;
                    prefix
                }
                _ => "- ".to_string(),
            };
            let result = format!("{indent}{prefix}{body}");
            if single_blank_caret && line.trim().is_empty() {
                cursor = Some(start + result.len());
            }
            result
        })
        .collect::<Vec<_>>();
    replace_lines(
        text,
        start,
        end,
        next,
        cursor.map_or(selection, |position| (position, position)),
    )
}

fn heading_level(line: &str) -> usize {
    let hashes = line.bytes().take_while(|byte| *byte == b'#').count();
    if (1..=6).contains(&hashes) && line.len() > hashes && line.as_bytes()[hashes] == b' ' {
        hashes
    } else {
        0
    }
}

fn strip_heading(line: &str) -> &str {
    let level = heading_level(line);
    if level == 0 {
        line
    } else {
        line[level + 1..].trim_start()
    }
}

fn set_heading(text: &str, selection: (usize, usize), level: usize) -> NoteEditorCommandResult {
    let (start, end, lines) = selected_lines(text, selection);
    let nonblank = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>();
    let all_same = !nonblank.is_empty() && nonblank.iter().all(|line| heading_level(line) == level);
    let next = lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() && !all_same {
                return line.clone();
            }
            let stripped = strip_heading(line);
            if level == 0 || all_same {
                stripped.to_string()
            } else {
                format!("{} {}", "#".repeat(level), stripped)
            }
        })
        .collect::<Vec<_>>();
    replace_lines(text, start, end, next, selection)
}

fn toggle_quote(text: &str, selection: (usize, usize)) -> NoteEditorCommandResult {
    let (start, end, lines) = selected_lines(text, selection);
    let nonblank = lines
        .iter()
        .filter(|line| !line.trim().is_empty())
        .collect::<Vec<_>>();
    let all_match = !nonblank.is_empty()
        && nonblank.iter().all(|line| {
            let (_, rest) = split_indent(line);
            rest.starts_with('>')
        });
    let next = lines
        .iter()
        .map(|line| {
            if line.trim().is_empty() && !all_match {
                return line.clone();
            }
            let (indent, rest) = split_indent(line);
            if all_match {
                let without_marker = rest.strip_prefix('>').unwrap_or(rest);
                let stripped = without_marker.strip_prefix(' ').unwrap_or(without_marker);
                format!("{indent}{stripped}")
            } else {
                format!("{indent}> {rest}")
            }
        })
        .collect::<Vec<_>>();
    replace_lines(text, start, end, next, selection)
}

fn insert_block(
    text: &str,
    selection: (usize, usize),
    snippet: &str,
    cursor_offset: Option<usize>,
) -> NoteEditorCommandResult {
    let (from, to) = ordered_selection(text, selection);
    let before = if from == 0 {
        '\n'
    } else {
        text[..from].chars().next_back().unwrap_or('\n')
    };
    let after = if to >= text.len() {
        '\n'
    } else {
        text[to..].chars().next().unwrap_or('\n')
    };
    let lead = if before == '\n' { "" } else { "\n" };
    let trail = if after == '\n' { "" } else { "\n" };
    let insert = format!("{lead}{snippet}{trail}");
    let cursor = from + lead.len() + cursor_offset.unwrap_or(snippet.len());
    replace_range(text, from, to, &insert, (cursor, cursor))
}

/// Runs a massCode Notes editor menu command against UTF-8 text and byte selection.
pub fn run_note_editor_command(
    command: &str,
    text: &str,
    selection: (usize, usize),
) -> Option<NoteEditorCommandResult> {
    let result = match command {
        "bold" => toggle_inline(text, selection, "**"),
        "italic" => toggle_inline(text, selection, "*"),
        "strikethrough" => toggle_inline(text, selection, "~~"),
        "highlight" => toggle_inline(text, selection, "=="),
        "code" => toggle_inline(text, selection, "`"),
        "link" => insert_link(text, selection),
        "clear-formatting" => clear_inline_formatting(text, selection),
        "bullet-list" => toggle_list(text, selection, "bullet-list"),
        "numbered-list" => toggle_list(text, selection, "numbered-list"),
        "task-list" => toggle_list(text, selection, "task-list"),
        "heading-1" => set_heading(text, selection, 1),
        "heading-2" => set_heading(text, selection, 2),
        "heading-3" => set_heading(text, selection, 3),
        "heading-4" => set_heading(text, selection, 4),
        "heading-5" => set_heading(text, selection, 5),
        "heading-6" => set_heading(text, selection, 6),
        "body" => set_heading(text, selection, 0),
        "quote" => toggle_quote(text, selection),
        "table" => insert_block(
            text,
            selection,
            "\n| Column | Column |\n| --- | --- |\n| Cell | Cell |\n| Cell | Cell |",
            None,
        ),
        "callout" => insert_block(text, selection, "> [!NOTE] Title\n> ", None),
        "horizontal-rule" => insert_block(text, selection, "---", None),
        "code-block" => insert_block(text, selection, "```\n\n```", Some(4)),
        _ => return None,
    };
    Some(result)
}

/// Current ATX heading level at a byte position, for context-menu checked state.
pub fn note_editor_heading_level(text: &str, position: usize) -> usize {
    let position = position.min(text.len());
    let start = line_start(text, position);
    let end = line_end(text, position);
    heading_level(&text[start..end])
}

// ---- Markdown table model and cell commands --------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteTableCellContext {
    pub row: usize,
    pub column: usize,
    pub is_header: bool,
    pub alignment: NoteTableColumnAlignment,
    pub can_delete_column: bool,
    pub table_range: (usize, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteTableColumnAlignment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NoteTableModel {
    header: Vec<String>,
    delimiters: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn escaped_pipe(line: &str, index: usize) -> bool {
    let mut slashes = 0usize;
    for byte in line[..index].bytes().rev() {
        if byte == b'\\' {
            slashes += 1;
        } else {
            break;
        }
    }
    slashes % 2 == 1
}

fn parse_table_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    if !trimmed.contains('|') {
        return Vec::new();
    }
    let mut cells = Vec::new();
    let mut current = String::new();
    let mut closed_by_pipe = false;
    let mut chars = trimmed.char_indices().peekable();
    if trimmed.starts_with('|') {
        chars.next();
    }
    while let Some((_, ch)) = chars.next() {
        if ch == '\\' && chars.peek().is_some_and(|(_, next)| *next == '|') {
            current.push('\\');
            current.push('|');
            chars.next();
            closed_by_pipe = false;
            continue;
        }
        if ch == '|' {
            cells.push(current.trim().to_string());
            current.clear();
            closed_by_pipe = true;
            continue;
        }
        current.push(ch);
        closed_by_pipe = false;
    }
    if !closed_by_pipe {
        cells.push(current.trim().to_string());
    }
    cells
}

fn table_delimiter_cell(cell: &str) -> bool {
    let cell = cell.trim();
    if cell.len() < 3 {
        return false;
    }
    let inner = cell.trim_start_matches(':').trim_end_matches(':');
    inner.len() >= 3 && inner.bytes().all(|byte| byte == b'-')
}

fn delimiter_alignment(delimiter: &str) -> NoteTableColumnAlignment {
    let trimmed = delimiter.trim();
    match (trimmed.starts_with(':'), trimmed.ends_with(':')) {
        (true, true) => NoteTableColumnAlignment::Center,
        (_, true) => NoteTableColumnAlignment::Right,
        _ => NoteTableColumnAlignment::Left,
    }
}

fn escape_table_cell(value: &str) -> String {
    value
        .replace(['\r', '\n'], " ")
        .replace('|', "\\|")
        .trim()
        .to_string()
}

fn unescape_table_cell(value: &str) -> String {
    value.replace("\\|", "|")
}

fn serialize_table(model: &NoteTableModel) -> String {
    fn row(cells: &[String]) -> String {
        format!(
            "| {} |",
            cells
                .iter()
                .map(|cell| escape_table_cell(cell))
                .collect::<Vec<_>>()
                .join(" | ")
        )
    }
    let mut lines = vec![
        row(&model.header),
        format!("| {} |", model.delimiters.join(" | ")),
    ];
    lines.extend(model.rows.iter().map(|cells| row(cells)));
    lines.join("\n")
}

fn insert_table_row(model: &mut NoteTableModel, index: usize) {
    let index = index.min(model.rows.len());
    model
        .rows
        .insert(index, vec![String::new(); model.header.len()]);
}

fn remove_table_row(model: &mut NoteTableModel, index: usize) {
    if index < model.rows.len() {
        model.rows.remove(index);
    }
}

fn insert_table_column(model: &mut NoteTableModel, index: usize) {
    let index = index.min(model.header.len());
    model.header.insert(index, String::new());
    model.delimiters.insert(index, "---".to_string());
    for row in &mut model.rows {
        row.insert(index, String::new());
    }
}

fn remove_table_column(model: &mut NoteTableModel, index: usize) {
    if model.header.len() <= 1 || index >= model.header.len() {
        return;
    }
    model.header.remove(index);
    model.delimiters.remove(index);
    for row in &mut model.rows {
        row.remove(index);
    }
}

fn set_table_column_alignment(
    model: &mut NoteTableModel,
    index: usize,
    alignment: NoteTableColumnAlignment,
) {
    if let Some(delimiter) = model.delimiters.get_mut(index) {
        *delimiter = match alignment {
            NoteTableColumnAlignment::Left => "---",
            NoteTableColumnAlignment::Center => ":---:",
            NoteTableColumnAlignment::Right => "---:",
        }
        .to_string();
    }
}

fn text_lines(text: &str) -> Vec<(usize, usize, &str)> {
    let mut lines = Vec::new();
    let mut offset = 0usize;
    for raw in text.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        lines.push((offset, offset + line.len(), line));
        offset += raw.len();
    }
    if text.is_empty() {
        lines.push((0, 0, ""));
    }
    lines
}

fn parse_table_model(
    lines: &[(usize, usize, &str)],
    start: usize,
    end: usize,
) -> Option<NoteTableModel> {
    let header = parse_table_row(lines.get(start)?.2)
        .into_iter()
        .map(|cell| unescape_table_cell(&cell))
        .collect::<Vec<_>>();
    let delimiters = parse_table_row(lines.get(start + 1)?.2);
    if header.is_empty()
        || header.len() != delimiters.len()
        || !delimiters.iter().all(|cell| table_delimiter_cell(cell))
    {
        return None;
    }
    let mut rows = Vec::new();
    for index in start + 2..end {
        let cells = parse_table_row(lines[index].2);
        if cells.is_empty() || cells.len() != header.len() {
            return None;
        }
        rows.push(
            cells
                .into_iter()
                .map(|cell| unescape_table_cell(&cell))
                .collect(),
        );
    }
    Some(NoteTableModel {
        header,
        delimiters,
        rows,
    })
}

fn table_block_at<'a>(
    text: &'a str,
    position: usize,
) -> Option<(usize, usize, usize, Vec<(usize, usize, &'a str)>)> {
    let lines = text_lines(text);
    let caret_line = lines
        .iter()
        .position(|(start, end, _)| position >= *start && position <= *end)?;
    for start in 0..lines.len().saturating_sub(1) {
        if parse_table_row(lines[start].2).is_empty()
            || !parse_table_row(lines[start + 1].2)
                .iter()
                .all(|cell| table_delimiter_cell(cell))
        {
            continue;
        }
        let mut end = start + 2;
        while end < lines.len() && !parse_table_row(lines[end].2).is_empty() {
            end += 1;
        }
        if caret_line >= start && caret_line < end {
            return Some((start, end, caret_line, lines));
        }
    }
    None
}

fn table_column_at(line: &str, position: usize) -> usize {
    let position = position.min(line.len());
    let first_content = line.find(|ch: char| !ch.is_whitespace()).unwrap_or(0);
    let leading_pipe = line.as_bytes().get(first_content) == Some(&b'|');
    let mut pipes_before = 0usize;
    for (index, byte) in line.bytes().enumerate().take(position) {
        if byte == b'|' && !escaped_pipe(line, index) {
            pipes_before += 1;
        }
    }
    if leading_pipe {
        pipes_before.saturating_sub(1)
    } else {
        pipes_before
    }
}

fn table_context_at(text: &str, position: usize) -> Option<(NoteTableCellContext, NoteTableModel)> {
    let (start, end, caret_line, lines) = table_block_at(text, position)?;
    let offset = caret_line.checked_sub(start)?;
    if offset == 1 {
        return None;
    }
    let model = parse_table_model(&lines, start, end)?;
    let row = if offset == 0 { 0 } else { offset - 1 };
    if row >= model.rows.len() + 1 {
        return None;
    }
    let (line_start, _, line) = lines[caret_line];
    let column = table_column_at(line, position.saturating_sub(line_start))
        .min(model.header.len().saturating_sub(1));
    let context = NoteTableCellContext {
        row,
        column,
        is_header: row == 0,
        alignment: delimiter_alignment(&model.delimiters[column]),
        can_delete_column: model.header.len() > 1,
        table_range: (lines[start].0, lines[end - 1].1),
    };
    Some((context, model))
}

fn table_cell_caret(serialized: &str, row: usize, column: usize) -> usize {
    let line_index = if row == 0 { 0 } else { row + 1 };
    let lines = text_lines(serialized);
    let Some((line_start, _, line)) = lines.get(line_index) else {
        return serialized.len();
    };
    let mut cell = 0usize;
    let mut cell_start = usize::MAX;
    let mut in_cell = false;
    for (index, byte) in line.bytes().enumerate() {
        if byte != b'|' || escaped_pipe(line, index) {
            continue;
        }
        if !in_cell {
            in_cell = true;
            cell_start = index + 1;
            cell = 0;
        } else if cell == column {
            let mut start = cell_start;
            let mut end = index;
            while start < end && line.as_bytes()[start].is_ascii_whitespace() {
                start += 1;
            }
            while end > start && line.as_bytes()[end - 1].is_ascii_whitespace() {
                end -= 1;
            }
            return line_start + end.max(start);
        } else {
            cell += 1;
            cell_start = index + 1;
        }
    }
    if in_cell && cell == column {
        let mut start = cell_start;
        let end = line.len();
        while start < end && line.as_bytes()[start].is_ascii_whitespace() {
            start += 1;
        }
        return line_start + start;
    }
    line_start + line.len()
}

/// Runs a massCode table-cell context menu command at a byte position in the Markdown source.
pub fn run_note_table_command(
    command: &str,
    text: &str,
    position: usize,
) -> Option<NoteEditorCommandResult> {
    let (context, mut model) = table_context_at(text, position)?;
    let row = context.row;
    let column = context.column;
    let body_index = row.saturating_sub(1);
    let mut focus_row = row;
    let mut focus_column = column;
    let original = model.clone();
    match command {
        "table-insert-row-above" => {
            if row == 0 {
                return None;
            }
            insert_table_row(&mut model, body_index);
        }
        "table-insert-row-below" => {
            insert_table_row(&mut model, if row == 0 { 0 } else { body_index + 1 });
            focus_row = row + 1;
        }
        "table-insert-column-left" => insert_table_column(&mut model, column),
        "table-insert-column-right" => {
            insert_table_column(&mut model, column + 1);
            focus_column = column + 1;
        }
        "table-delete-row" => {
            if row == 0 {
                return None;
            }
            remove_table_row(&mut model, body_index);
            focus_row = row.min(model.rows.len());
        }
        "table-delete-column" => {
            remove_table_column(&mut model, column);
            focus_column = column.min(model.header.len().saturating_sub(1));
        }
        "table-align-left" => {
            set_table_column_alignment(&mut model, column, NoteTableColumnAlignment::Left)
        }
        "table-align-center" => {
            set_table_column_alignment(&mut model, column, NoteTableColumnAlignment::Center)
        }
        "table-align-right" => {
            set_table_column_alignment(&mut model, column, NoteTableColumnAlignment::Right)
        }
        _ => return None,
    }
    if model == original {
        return None;
    }
    let serialized = serialize_table(&model);
    let caret = table_cell_caret(&serialized, focus_row, focus_column);
    let (from, to) = context.table_range;
    let mut next = String::with_capacity(text.len() + serialized.len());
    next.push_str(&text[..from]);
    next.push_str(&serialized);
    next.push_str(&text[to..]);
    Some(NoteEditorCommandResult {
        text: next,
        selection: (from + caret, from + caret),
        changed: true,
    })
}

/// Active Markdown table-cell context at a byte position, used for menu state.
pub fn note_table_cell_context(text: &str, position: usize) -> Option<NoteTableCellContext> {
    table_context_at(text, position).map(|(context, _)| context)
}
