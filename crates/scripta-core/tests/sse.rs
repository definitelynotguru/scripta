//! SSE parser contract tests mirroring upstream's sse.test.ts parsing expectations.

use scripta_core::sse::{append_bounded_sse_events, is_sse_content_type, SseStreamParser};

#[test]
fn content_type_detection() {
    assert!(is_sse_content_type(Some("text/event-stream")));
    assert!(is_sse_content_type(Some("text/event-stream; charset=utf-8")));
    assert!(is_sse_content_type(Some("TEXT/EVENT-STREAM")));
    assert!(!is_sse_content_type(Some("application/json")));
    assert!(!is_sse_content_type(None));
}

#[test]
fn parses_event_and_data_fields_with_defaults() {
    let mut parser = SseStreamParser::default();
    let events = parser.push_str("event: start\ndata: {\"step\":1}\n\nid: 2\ndata: {\"step\":2}\n\n");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].event, "start");
    assert_eq!(events[0].data, "{\"step\":1}");
    assert_eq!(events[0].id, None);
    assert_eq!(events[0].index, 1);
    assert_eq!(events[1].event, "message");
    assert_eq!(events[1].id.as_deref(), Some("2"));
}

#[test]
fn multiline_data_joins_with_newlines_and_strips_one_trailing() {
    let mut parser = SseStreamParser::default();
    let events = parser.push_str("data: line one\ndata: line two\n\n");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "line one\nline two");
}

#[test]
fn chunk_boundaries_split_anywhere() {
    let mut parser = SseStreamParser::default();
    let mut all = Vec::new();
    for chunk in ["data: hel", "lo", "\n", "da", "ta: world\n\n"] {
        all.extend(parser.push_str(chunk));
    }
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].data, "hello\nworld");
}

#[test]
fn crlf_and_lone_cr_line_endings() {
    let mut parser = SseStreamParser::default();
    let events = parser.push_str("data: a\r\n\r\ndata: b\r\r");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].data, "a");
    assert_eq!(events[1].data, "b");
}

#[test]
fn cr_split_across_chunks() {
    let mut parser = SseStreamParser::default();
    assert!(parser.push_str("data: a\r").is_empty());
    // the trailing CR pairs with the leading LF of the next chunk as one CRLF ending,
    // so both data lines join into a single event — upstream's exact pendingCr semantics
    let events = parser.push_str("\ndata: b\n\n");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "a\nb");
}

#[test]
fn comments_and_no_data_events_do_not_dispatch() {
    let mut parser = SseStreamParser::default();
    let events = parser.push_str(": comment\n\nevent: typed\n\ndata: real\n\n");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "real");
}

#[test]
fn bom_stripped_only_at_stream_start() {
    let mut parser = SseStreamParser::default();
    let events = parser.push_str("\u{FEFF}data: x\n\n");
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].data, "x");
}

#[test]
fn id_with_null_byte_ignored_and_retry_numeric_only() {
    let mut parser = SseStreamParser::default();
    let events = parser.push_str("id: a\0b\nretry: abc\ndata: x\n\nid: ok\nretry: 3000\ndata: y\n\n");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].id, None);
    assert_eq!(events[0].retry, None);
    assert_eq!(events[1].id.as_deref(), Some("ok"));
    assert_eq!(events[1].retry, Some(3000));
}

#[test]
fn utf8_multibyte_split_across_byte_chunks() {
    let mut parser = SseStreamParser::default();
    let payload = "data: café\n\n".as_bytes().to_vec();
    // split inside the é (0xC3 0xA9)
    let split = payload.iter().position(|&b| b == 0xC3).unwrap() + 1;
    let mut all = parser.push_bytes(&payload[..split]);
    all.extend(parser.push_bytes(&payload[split..]));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].data, "café");
}

#[test]
fn bounded_retention_drops_oldest() {
    let make = |index: u64| scripta_core::sse::SseEvent {
        index,
        time: 0,
        event: "message".into(),
        data: format!("d{index}"),
        id: None,
        retry: None,
        size_bytes: 2,
    };
    let target: Vec<_> = (1..=3).map(make).collect();
    let incoming: Vec<_> = (4..=6).map(make).collect();
    let (events, dropped) = append_bounded_sse_events(&target, &incoming, 4);
    assert_eq!(dropped, 2);
    assert_eq!(events.len(), 4);
    assert_eq!(events[0].index, 3);
}
