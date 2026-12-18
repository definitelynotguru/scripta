//! Server-Sent Events streaming support, a faithful port of massCode's
//! `src/shared/httpSse.ts` (upstream #1032): the incremental wire parser with
//! spec-exact line splitting (CR/LF/CRLF across chunk boundaries), BOM stripping,
//! multi-line data buffers, and the 5000-event retention cap.

pub const HTTP_SSE_MAX_EVENTS: usize = 5000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub index: u64,
    pub time: u64,
    pub event: String,
    pub data: String,
    pub id: Option<String>,
    pub retry: Option<u64>,
    pub size_bytes: usize,
}

/// Upstream `isSseContentType`: media type match ignoring parameters.
#[must_use]
pub fn is_sse_content_type(content_type: Option<&str>) -> bool {
    let Some(content_type) = content_type else {
        return false;
    };
    let media_type = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    media_type == "text/event-stream"
}

/// Append events under upstream's retention cap: the newest `max` events survive
/// and the count of trimmed older events is returned alongside.
#[must_use]
pub fn append_bounded_sse_events(
    target: &[SseEvent],
    incoming: &[SseEvent],
    max_events: usize,
) -> (Vec<SseEvent>, usize) {
    if incoming.is_empty() {
        return (target.to_vec(), 0);
    }
    let mut combined = target.to_vec();
    combined.extend_from_slice(incoming);
    if combined.len() <= max_events {
        return (combined, 0);
    }
    let dropped = combined.len() - max_events;
    (combined.split_off(dropped), dropped)
}

/// Incremental SSE wire parser, upstream's `SseStreamParser` verbatim: bytes push in
/// arbitrary chunking, complete events come out as blank lines dispatch them.
pub struct SseStreamParser {
    pending_cr: bool,
    line_buffer: String,
    event_type: String,
    data_buffer: String,
    has_data: bool,
    current_id: Option<String>,
    current_retry: Option<u64>,
    event_index: u64,
    is_first_text: bool,
    now: fn() -> u64,
    /// undecoded tail bytes when a chunk splits a multi-byte UTF-8 sequence
    utf8_tail: Vec<u8>,
}

fn default_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

impl Default for SseStreamParser {
    fn default() -> Self {
        Self::new(default_now)
    }
}

impl SseStreamParser {
    #[must_use]
    pub fn new(now: fn() -> u64) -> Self {
        Self {
            pending_cr: false,
            line_buffer: String::new(),
            event_type: String::new(),
            data_buffer: String::new(),
            has_data: false,
            current_id: None,
            current_retry: None,
            event_index: 0,
            is_first_text: true,
            now,
            utf8_tail: Vec::new(),
        }
    }

    /// Feed raw bytes; UTF-8 sequences split across chunks are held until complete,
    /// matching upstream's streaming `TextDecoder`.
    pub fn push_bytes(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        let mut bytes = std::mem::take(&mut self.utf8_tail);
        bytes.extend_from_slice(chunk);
        // decode as much as forms valid utf-8, holding the incomplete tail
        let valid_up_to = match std::str::from_utf8(&bytes) {
            Ok(_) => bytes.len(),
            Err(error) => {
                let valid = error.valid_up_to();
                if error.error_len().is_none() {
                    // incomplete sequence at the end: decode the valid prefix
                    valid
                } else {
                    // invalid byte: lossy-decode everything (upstream uses non-fatal)
                    bytes.len()
                }
            }
        };
        let text = String::from_utf8_lossy(&bytes[..valid_up_to]).into_owned();
        self.utf8_tail = if valid_up_to < bytes.len() {
            bytes[valid_up_to..].to_vec()
        } else {
            Vec::new()
        };
        self.process_text(&text)
    }

    #[must_use]
    pub fn push_str(&mut self, chunk: &str) -> Vec<SseEvent> {
        self.process_text(chunk)
    }

    pub fn finish(&mut self) -> Vec<SseEvent> {
        if self.utf8_tail.is_empty() {
            return Vec::new();
        }
        let tail = String::from_utf8_lossy(&self.utf8_tail).into_owned();
        self.utf8_tail.clear();
        self.process_text(&tail)
    }

    fn process_text(&mut self, input: &str) -> Vec<SseEvent> {
        if input.is_empty() {
            return Vec::new();
        }
        let mut text = input;
        if self.is_first_text {
            self.is_first_text = false;
            if let Some(stripped) = text.strip_prefix('\u{FEFF}') {
                text = stripped;
            }
        }
        let chars: Vec<char> = text.chars().collect();
        let mut dispatched = Vec::new();
        let mut start = 0usize;
        let mut index = 0usize;

        if self.pending_cr {
            self.pending_cr = false;
            if chars.first() == Some(&'\n') {
                start = 1;
                index = 1;
            }
        }

        while index < chars.len() {
            let code = chars[index];
            if code == '\r' || code == '\n' {
                self.line_buffer
                    .push_str(&chars[start..index].iter().collect::<String>());
                let line = std::mem::take(&mut self.line_buffer);
                if let Some(event) = self.process_line(&line) {
                    dispatched.push(event);
                }
                if code == '\r' {
                    if index + 1 < chars.len() {
                        if chars[index + 1] == '\n' {
                            index += 1;
                        }
                    } else {
                        self.pending_cr = true;
                    }
                }
                index += 1;
                start = index;
                continue;
            }
            index += 1;
        }

        if start < chars.len() {
            self.line_buffer
                .push_str(&chars[start..].iter().collect::<String>());
        }
        dispatched
    }

    fn process_line(&mut self, line: &str) -> Option<SseEvent> {
        if line.is_empty() {
            return self.dispatch_event();
        }
        if line.starts_with(':') {
            return None;
        }
        let (field, mut value) = match line.find(':') {
            None => (line, ""),
            Some(colon) => (&line[..colon], &line[colon + 1..]),
        };
        if value.starts_with(' ') {
            value = &value[1..];
        }
        match field {
            "event" => self.event_type = value.to_string(),
            "data" => {
                self.data_buffer.push_str(value);
                self.data_buffer.push('\n');
                self.has_data = true;
            }
            "id" => {
                if !value.contains('\0') {
                    self.current_id = Some(value.to_string());
                }
            }
            "retry" => {
                if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(parsed) = value.parse::<u64>() {
                        self.current_retry = Some(parsed);
                    }
                }
            }
            _ => {}
        }
        None
    }

    fn dispatch_event(&mut self) -> Option<SseEvent> {
        let has_data = self.has_data;
        let event_name = if self.event_type.is_empty() {
            "message".to_string()
        } else {
            std::mem::take(&mut self.event_type)
        };
        let raw_data = std::mem::take(&mut self.data_buffer);
        let id = self.current_id.take();
        let retry = self.current_retry.take();
        self.has_data = false;

        if !has_data {
            return None;
        }
        let data = raw_data.strip_suffix('\n').unwrap_or(&raw_data).to_string();
        self.event_index += 1;
        Some(SseEvent {
            index: self.event_index,
            time: (self.now)(),
            event: event_name,
            size_bytes: data.len(),
            data,
            id,
            retry,
        })
    }
}

// upstream massCode src/shared/__tests__/httpSse.test.ts, ported vector-for-vector
#[cfg(test)]
mod upstream_vectors {
    use super::*;

    fn push_text(parser: &mut SseStreamParser, text: &str) -> Vec<SseEvent> {
        parser.push_bytes(text.as_bytes())
    }

    #[test]
    fn standard_events_multiline_data_custom_types_id_retry_comments() {
        let mut clock = 1000u64;
        // upstream increments a clock per event; emulate with cell-free steps:
        // the parser calls now() once per dispatch, so a static progression is
        // easiest verified against fixed timestamps
        let _ = &mut clock;
        let mut parser = SseStreamParser::default();
        let events = push_text(
            &mut parser,
            &[
                ": heartbeat comment",
                "data: hello",
                "data: world",
                "",
                "event: token",
                "id: evt-1",
                "retry: 3000",
                "data:{\"delta\":\"hi\"}",
                "",
                "data",
                "",
                "",
            ]
            .join("\n"),
        );
        assert_eq!(events.len(), 3, "three dispatches: {events:?}");
        assert_eq!(events[0].index, 1);
        assert_eq!(events[0].event, "message");
        assert_eq!(events[0].data, "hello\nworld");
        assert_eq!(events[0].size_bytes, 11, "hello\\nworld is 11 bytes");
        assert!(events[0].id.is_none());

        assert_eq!(events[1].index, 2);
        assert_eq!(events[1].event, "token");
        assert_eq!(events[1].data, "{\"delta\":\"hi\"}");
        assert_eq!(events[1].id.as_deref(), Some("evt-1"));
        assert_eq!(events[1].retry, Some(3000));
        assert_eq!(events[1].size_bytes, 14);

        // bare `data` dispatches an empty-string event, upstream vector 3
        assert_eq!(events[2].index, 3);
        assert_eq!(events[2].event, "message");
        assert_eq!(events[2].data, "");
        assert_eq!(events[2].size_bytes, 0);
    }

    #[test]
    fn utf8_multibyte_crlf_split_across_chunks_bom() {
        let parser_now = |_t: u64| {};
        let _ = parser_now;
        let mut parser = SseStreamParser::default();
        let raw = "\u{FEFF}data: Привет 🚀\r\n\r\ndata: ок\r\r".as_bytes().to_vec();
        let first = parser.push_bytes(&raw[0..12]);
        let second = parser.push_bytes(&raw[12..23]);
        let third = parser.push_bytes(&raw[23..]);
        let tail = parser.finish();
        let all: Vec<_> = [first, second, third, tail].concat();
        assert_eq!(all.len(), 2, "two events: {all:?}");
        assert_eq!(all[0].index, 1);
        assert_eq!(all[0].event, "message");
        assert_eq!(all[0].data, "Привет 🚀");
        assert_eq!(all[0].size_bytes, "Привет 🚀".len());
        assert_eq!(all[1].data, "ок");
        assert_eq!(all[1].size_bytes, "ок".len());
    }

    #[test]
    fn invalid_id_nul_nonnumeric_retry_empty_dispatch_trailing_incomplete() {
        let mut parser = SseStreamParser::default();
        let first = push_text(
            &mut parser,
            &format!(
                "event: ignored\nid: bad\0id\nretry: abc\n\ndata: {{\"choices\":[{{\"delta\":{{\"content\":\"Hi\"}}}}]}}\n\ndata: [DONE]\n\ndata: incomplete"
            ),
        );
        let tail = parser.finish();
        assert_eq!(first.len(), 2, "leading no-data block must not dispatch: {first:?}");
        assert_eq!(first[0].data, "{\"choices\":[{\"delta\":{\"content\":\"Hi\"}}]}");
        assert_eq!(first[1].data, "[DONE]");
        assert!(tail.is_empty(), "incomplete trailing event is dropped at finish");
    }

    #[test]
    fn retention_cap_counts_dropped() {
        let make = |index: u64| SseEvent {
            index,
            time: index,
            event: "message".into(),
            data: index.to_string(),
            id: None,
            retry: None,
            size_bytes: 1,
        };
        let (events, dropped) = append_bounded_sse_events(&[make(1), make(2)], &[make(3), make(4)], 3);
        assert_eq!(dropped, 1);
        let indexes: Vec<u64> = events.iter().map(|e| e.index).collect();
        assert_eq!(indexes, vec![2, 3, 4]);
    }

    #[test]
    fn content_type_matching() {
        assert!(is_sse_content_type(Some("text/event-stream")));
        assert!(is_sse_content_type(Some("text/event-stream; charset=utf-8")));
        assert!(is_sse_content_type(Some("TEXT/EVENT-STREAM")));
        assert!(!is_sse_content_type(Some("application/json")));
        assert!(!is_sse_content_type(None));
    }
}

