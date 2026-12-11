//! massCode-compatible note HTML/PDF export rendering.

use std::collections::BTreeMap;

use pulldown_cmark::{Options, Parser, html};
use regex::Regex;

use crate::error::{CoreError, Result};
use crate::notes::NotesVault;

const DOCUMENT_STYLES: &str = r"
  :root { color-scheme: light; }
  * { box-sizing: border-box; }
  body { max-width: 700px; margin: 0 auto; padding: 48px 32px; color: #29292e; background: #fff; font: 14px/1.54 -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif; overflow-wrap: break-word; }
  h1, h2, h3, h4, h5, h6 { color: #29292e; letter-spacing: -0.01em; }
  h1 { margin: 1.2em 0 0.5em; font-size: 1.95em; font-weight: 700; line-height: 1.25; }
  h2 { margin: 1.2em 0 0.5em; font-size: 1.65em; font-weight: 700; line-height: 1.28; }
  h3 { margin: 1.1em 0 0.45em; font-size: 1.42em; font-weight: 650; line-height: 1.3; }
  h4 { margin: 1em 0 0.4em; font-size: 1.22em; font-weight: 650; line-height: 1.34; }
  h5 { margin: 0.9em 0 0.35em; font-size: 1.08em; font-weight: 600; line-height: 1.4; }
  h6 { margin: 0.8em 0 0.3em; font-size: 0.96em; font-weight: 600; line-height: 1.42; }
  p { margin: 0 0 1.54em; }
  ul, ol { margin: 0 0 1.54em; padding-left: 1.75em; }
  li > ul, li > ol { margin-bottom: 0; }
  a { color: #3159c9; text-underline-offset: 0.18em; }
  hr { margin: 14px 0; border: 0; border-top: 1px solid #e7e7ea; }
  img { display: block; max-width: 100%; height: auto; margin: 4px 0; border: 1px solid #e7e7ea; border-radius: 8px; }
  blockquote { margin: 1.54em 0; padding: 8px 12px; color: #29292e; background: #f8f8f9; border-left: 3px solid #3159c9; border-radius: 0 8px 8px 0; }
  blockquote > :last-child { margin-bottom: 0; }
  pre { margin: 1.54em 0; padding: 10px 16px; overflow: visible; color: #29292e; font-size: 13px; line-height: 1.2; white-space: pre-wrap; overflow-wrap: anywhere; word-break: break-word; background: #f8f8f9; border: 1px solid #e7e7ea; border-radius: 8px; }
  code { font-family: ui-monospace, SFMono-Regular, Consolas, monospace; }
  pre code { font-size: inherit; line-height: inherit; }
  :not(pre) > code { padding: 1px 6px; color: #29292e; font-size: 0.9em; line-height: 1.45; background: #f8f8f9; border: 1px solid #e7e7ea; border-radius: 6px; }
  table { display: block; width: 100%; margin: 1.54em 0; overflow-x: auto; border-collapse: collapse; }
  th, td { text-align: left; border: 0; border-bottom: 1px solid #e7e7ea; }
  th { padding: 8px 10px; font-weight: 600; background: #f8f8f9; }
  td { padding: 7px 10px; }
";

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn export_link_markdown(source: &str, notes: &NotesVault) -> String {
    let wikilink = Regex::new(r"\[\[([^\[\]|]+)(?:\|([^\[\]]+))?\]\]").expect("wikilink regex");
    wikilink
        .replace_all(source, |capture: &regex::Captures<'_>| {
            let target = capture.get(1).map_or("", |part| part.as_str()).trim();
            let label = capture.get(2).map_or(target, |part| part.as_str()).trim();
            notes
                .notes()
                .iter()
                .find(|note| note.is_deleted == 0 && note.name.eq_ignore_ascii_case(target))
                .map_or_else(
                    || label.to_string(),
                    |note| format!("[{label}](#note-{})", note.id),
                )
        })
        .into_owned()
}

fn render_markdown(content: &str, notes: &NotesVault) -> String {
    let linked = export_link_markdown(content, notes);
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_SMART_PUNCTUATION);
    let parser = Parser::new_ext(&linked, options);
    let mut rendered = String::new();
    html::push_html(&mut rendered, parser);
    rendered
}

/// Render a note into massCode's standalone HTML document shape.
#[must_use]
pub fn note_html_document(name: &str, content: &str, notes: &NotesVault) -> String {
    let frontmatter =
        Regex::new(r"(?s)^---\r?\n(.*?)\r?\n---\r?\n?(.*)$").expect("frontmatter regex");
    let body = if let Some(capture) = frontmatter.captures(content) {
        let yaml = capture.get(1).map_or("", |part| part.as_str());
        let rest = capture.get(2).map_or("", |part| part.as_str());
        format!(
            "<pre class=\"frontmatter\"><code class=\"language-yaml\">{}</code></pre>\n{}",
            escape_html(&format!("---\n{yaml}\n---")),
            render_markdown(rest, notes)
        )
    } else {
        render_markdown(content, notes)
    };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\"/>\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\n  <title>{}</title>\n  <style>{}</style>\n</head>\n<body>\n{}</body>\n</html>\n",
        escape_html(name),
        DOCUMENT_STYLES,
        body
    )
}

/// Render a standalone note HTML document to paginated PDF bytes.
///
/// # Errors
/// Returns an error when printpdf cannot lay out the HTML or serialize the PDF.
pub fn note_pdf_bytes(html_document: &str) -> Result<Vec<u8>> {
    let images = BTreeMap::new();
    let fonts = BTreeMap::new();
    let options = printpdf::GeneratePdfOptions {
        margin_top: Some(18.0),
        margin_right: Some(18.0),
        margin_bottom: Some(18.0),
        margin_left: Some(18.0),
        ..printpdf::GeneratePdfOptions::default()
    };
    let mut warnings = Vec::new();
    let document =
        printpdf::PdfDocument::from_html(html_document, &images, &fonts, &options, &mut warnings)
            .map_err(|_| CoreError::InvalidInput("PDF layout failed"))?;
    let bytes = document.save(&printpdf::PdfSaveOptions::default(), &mut warnings);
    if bytes.starts_with(b"%PDF") {
        Ok(bytes)
    } else {
        Err(CoreError::InvalidInput("PDF serialization failed".into()))
    }
}
