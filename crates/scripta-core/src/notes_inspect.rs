use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteOutlineHeading {
    pub from: usize,
    pub to: usize,
    pub end: usize,
    pub level: usize,
    pub depth: usize,
    pub parent: Option<usize>,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteAnnotation {
    pub from: usize,
    pub to: usize,
    pub raw: String,
    pub kind: String,
    pub text: String,
}

fn line_offsets(content: &str) -> Vec<(usize, &str)> {
    let mut rows = Vec::new();
    let mut offset = 0;
    for line in content.split_inclusive('\n') {
        rows.push((offset, line.strip_suffix('\n').unwrap_or(line)));
        offset += line.len();
    }
    if content.is_empty() || content.ends_with('\n') {
        rows.push((offset, ""));
    }
    rows
}

fn is_fence(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("```") || trimmed.starts_with("~~~")
}

fn is_list_or_quote_prefix(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with('>') {
        return true;
    }
    for marker in ["- ", "* ", "+ "] {
        if trimmed.starts_with(marker) {
            return true;
        }
    }
    let mut parts = trimmed.split_whitespace();
    if let Some(first) = parts.next()
        && first.ends_with('.')
        && first[..first.len() - 1].chars().all(|ch| ch.is_ascii_digit())
    {
        return true;
    }
    false
}

fn atx_heading(line: &str) -> Option<(usize, String)> {
    let indent = line.chars().take_while(|ch| *ch == ' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let level = rest.chars().take_while(|ch| *ch == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let after = &rest[level..];
    if !after.is_empty() && !after.starts_with(char::is_whitespace) {
        return None;
    }
    let mut title = after.trim().to_string();
    while title.ends_with('#') {
        title.pop();
    }
    Some((level, title.trim_end().to_string()))
}

pub fn note_outline(content: &str) -> Vec<NoteOutlineHeading> {
    let lines = line_offsets(content);
    let mut headings = Vec::<NoteOutlineHeading>::new();
    let mut stack = Vec::<usize>::new();
    let mut in_fence = false;
    let mut index = 0;
    while index < lines.len() {
        let (line_from, line) = lines[index];
        if is_fence(line) {
            in_fence = !in_fence;
            index += 1;
            continue;
        }
        if in_fence || line.trim().is_empty() || is_list_or_quote_prefix(line) {
            index += 1;
            continue;
        }
        let parsed = atx_heading(line).map(|(level, title)| {
            (level, title, line_from, line_from + line.len(), 1_usize)
        });
        let parsed = parsed.or_else(|| {
            let next = lines.get(index + 1).copied()?;
            let marker = next.1.trim();
            let level = if !marker.is_empty() && marker.chars().all(|ch| ch == '=') {
                1
            } else if marker.len() > 1 && marker.chars().all(|ch| ch == '-') {
                2
            } else {
                return None;
            };
            if line.trim_start().starts_with('#') || is_list_or_quote_prefix(next.1) {
                return None;
            }
            Some((level, line.trim().to_string(), line_from, next.0 + next.1.len(), 2_usize))
        });
        if let Some((level, title, from, to, consumed)) = parsed {
            while stack
                .last()
                .is_some_and(|existing| headings[*existing].level >= level)
            {
                let existing = stack.pop().expect("outline stack entry");
                headings[existing].end = from;
            }
            let depth = stack.len();
            let parent = stack.last().map(|existing| headings[*existing].from);
            headings.push(NoteOutlineHeading {
                from,
                to,
                end: content.len(),
                level,
                depth,
                parent,
                title,
            });
            stack.push(headings.len() - 1);
            index += consumed;
            continue;
        }
        index += 1;
    }
    headings
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteExternalLink {
    pub from: usize,
    pub to: usize,
    pub cursor: usize,
    pub raw: String,
    pub url: String,
    pub alias: Option<String>,
}

pub fn note_external_links(content: &str) -> Vec<NoteExternalLink> {
    use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};

    let mut options = Options::empty();
    options.insert(Options::ENABLE_GFM);
    let mut links = Vec::new();
    let mut excluded = Vec::new();
    let mut open: Option<(usize, usize, String, LinkType, String)> = None;
    for (event, range) in Parser::new_ext(content, options).into_offset_iter() {
        let is_code = matches!(&event, Event::Code(_));
        match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) => {
                excluded.push(range.clone());
                open = Some((
                    range.start,
                    range.end,
                    dest_url.to_string(),
                    link_type,
                    String::new(),
                ));
            }
            Event::Start(Tag::Image { .. })
            | Event::Start(Tag::CodeBlock(_))
            | Event::Start(Tag::HtmlBlock) => {
                excluded.push(range.clone());
            }
            Event::Text(text) | Event::Code(text) => {
                if is_code {
                    excluded.push(range.clone());
                }
                if let Some((_, _, _, _, alias)) = &mut open {
                    alias.push_str(&text);
                }
            }
            Event::Html(_) => {
                excluded.push(range.clone());
            }
            Event::End(TagEnd::Link) => {
                let Some((from, to, url, link_type, alias_text)) = open.take() else {
                    continue;
                };
                let parsed = url::Url::parse(&url).ok();
                if !parsed.is_some_and(|parsed| matches!(parsed.scheme(), "http" | "https")) {
                    continue;
                }
                let alias = if matches!(link_type, LinkType::Autolink | LinkType::Email) {
                    None
                } else {
                    let alias = alias_text.trim();
                    (!alias.is_empty()).then(|| alias.to_string())
                };
                links.push(NoteExternalLink {
                    from,
                    to,
                    cursor: to.saturating_sub(1).max(from),
                    raw: content.get(from..to).unwrap_or_default().to_string(),
                    url,
                    alias,
                });
            }
            _ => {}
        }
    }

    static REFERENCE_DEFINITION: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?m)^\s{0,3}\[[^\]]+\]:\s*\S+").expect("reference definition regex")
    });
    for found in REFERENCE_DEFINITION.find_iter(content) {
        excluded.push(found.range());
    }
    static BARE_URL: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"https?://[^\s<>()\[\]"']+"#).expect("bare URL regex")
    });
    let overlaps = |range: std::ops::Range<usize>| {
        excluded
            .iter()
            .any(|excluded| range.start < excluded.end && excluded.start < range.end)
    };
    for found in BARE_URL.find_iter(content) {
        let mut end = found.end();
        while end > found.start()
            && matches!(
                content.as_bytes().get(end - 1),
                Some(b'.' | b',' | b';' | b':' | b'!' | b'?')
            )
        {
            end -= 1;
        }
        let range = found.start()..end;
        if range.is_empty() || overlaps(range.clone()) {
            continue;
        }
        let url = content[range.clone()].to_string();
        links.push(NoteExternalLink {
            from: range.start,
            to: range.end,
            cursor: range.end.saturating_sub(1).max(range.start),
            raw: url.clone(),
            url,
            alias: None,
        });
    }
    links.sort_by_key(|link| link.from);
    links.dedup_by_key(|link| (link.from, link.to, link.url.clone()));
    links
}

fn parse_callout_marker(line: &str) -> Option<(String, usize)> {
    static CALLOUT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^\s*>\s*\[!(NOTE|IMPORTANT|WARNING|TODO)\]")
            .expect("callout regex")
    });
    let found = CALLOUT.find(line)?;
    let kind = line[found.start()..found.end()]
        .trim_start()
        .trim_start_matches('>')
        .trim_start()
        .trim_start_matches("[!")
        .trim_end_matches(']')
        .to_ascii_uppercase();
    Some((kind, found.end()))
}

pub fn note_annotations(content: &str) -> Vec<NoteAnnotation> {
    let lines = line_offsets(content);
    let mut result = Vec::new();
    let mut in_fence = false;
    let mut index = 0;
    while index < lines.len() {
        let (start, line) = lines[index];
        if is_fence(line) {
            in_fence = !in_fence;
            index += 1;
            continue;
        }
        if in_fence {
            index += 1;
            continue;
        }
        let Some((kind, marker_end)) = parse_callout_marker(line) else {
            index += 1;
            continue;
        };
        let mut end_index = index + 1;
        while end_index < lines.len() && lines[end_index].1.trim_start().starts_with('>') {
            end_index += 1;
        }
        let end = if end_index < lines.len() {
            lines[end_index].0
        } else {
            content.len()
        };
        let raw = content[start..end].trim_end_matches('\n').to_string();
        let mut text_lines = Vec::new();
        let first = line[marker_end..].trim();
        if !first.is_empty() {
            text_lines.push(first.to_string());
        }
        for (_, quote_line) in &lines[index + 1..end_index] {
            let trimmed = quote_line.trim_start();
            let stripped = trimmed
                .strip_prefix('>')
                .unwrap_or(trimmed)
                .strip_prefix(' ')
                .unwrap_or_else(|| trimmed.strip_prefix('>').unwrap_or(trimmed));
            text_lines.push(stripped.to_string());
        }
        result.push(NoteAnnotation {
            from: start,
            to: start + raw.len(),
            raw,
            kind,
            text: text_lines.join("\n").trim().to_string(),
        });
        index = end_index;
    }
    result
}
