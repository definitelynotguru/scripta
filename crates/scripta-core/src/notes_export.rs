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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotesFolderSiteExport {
    pub destination: std::path::PathBuf,
    pub notes: usize,
    pub folders: usize,
}

fn sanitize_site_component(value: &str) -> String {
    let mut output = value
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch <= '\u{1f}' {
                '-'
            } else {
                ch
            }
        })
        .collect::<String>()
        .trim()
        .trim_matches(|ch| ch == '.' || ch == ' ')
        .replace(' ', "-");
    while output.contains("--") {
        output = output.replace("--", "-");
    }
    if output.is_empty() {
        "notes-site".into()
    } else {
        output
    }
}

fn available_site_destination(parent: &std::path::Path, folder_name: &str) -> std::path::PathBuf {
    let base = sanitize_site_component(&format!("{folder_name} site"));
    let mut destination = parent.join(&base);
    let mut index = 2_u32;
    while destination.exists() {
        destination = parent.join(format!("{base} {index}"));
        index += 1;
    }
    destination
}

fn site_plain_text(markdown: &str) -> String {
    let mut plain = Regex::new(r"[`*_#>\[\]()]|<!--|--|\{\{|\}\}")
        .expect("site plain regex")
        .replace_all(markdown, " ")
        .replace(char::is_whitespace, " ");
    while plain.contains("  ") {
        plain = plain.replace("  ", " ");
    }
    plain.trim().chars().take(220).collect()
}

fn folder_descendants(notes: &NotesVault, root: crate::model::Id) -> Vec<crate::model::Id> {
    let mut result = vec![root];
    let mut index = 0;
    while index < result.len() {
        let parent = result[index];
        result.extend(
            notes
                .folders()
                .iter()
                .filter(|folder| folder.parent_id == Some(parent))
                .map(|folder| folder.id),
        );
        index += 1;
    }
    result
}

fn site_file_name(note: &crate::notes::Note) -> String {
    format!("{}-{}.html", note.id, sanitize_site_component(&note.name))
}

fn site_internal_links(source: &str, pages: &std::collections::BTreeMap<String, String>) -> String {
    let wikilink = Regex::new(r"\[\[([^\[\]|]+)(?:\|([^\[\]]+))?\]\]").expect("wikilink regex");
    wikilink
        .replace_all(source, |capture: &regex::Captures<'_>| {
            let target = capture.get(1).map_or("", |part| part.as_str()).trim();
            let label = capture.get(2).map_or(target, |part| part.as_str()).trim();
            pages.get(&target.to_ascii_lowercase()).map_or_else(
                || label.to_string(),
                |href| format!("[{label}]({href})"),
            )
        })
        .into_owned()
}

fn folder_path_label(notes: &NotesVault, folder_id: Option<crate::model::Id>, root_id: crate::model::Id) -> String {
    let mut parts = Vec::new();
    let mut current = folder_id;
    for _ in 0..64 {
        let Some(id) = current.filter(|id| *id != root_id) else { break };
        let Some(folder) = notes.folders().iter().find(|folder| folder.id == id) else { break };
        parts.push(folder.name.clone());
        current = folder.parent_id;
    }
    parts.reverse();
    parts.join(" / ")
}

fn site_nav(notes: &NotesVault, folder_id: crate::model::Id, root_id: crate::model::Id, pages: &std::collections::BTreeMap<crate::model::Id, String>, active: crate::model::Id, depth: usize) -> String {
    let Some(folder) = notes.folders().iter().find(|folder| folder.id == folder_id) else {
        return String::new();
    };
    let mut output = String::new();
    if folder_id != root_id {
        output.push_str(&format!("<div class=\"site-folder\">{}</div>", escape_html(&folder.name)));
    }
    output.push_str("<ul>");
    let mut children = notes
        .notes()
        .iter()
        .filter(|note| note.folder_id == Some(folder_id) && note.is_deleted == 0)
        .collect::<Vec<_>>();
    children.sort_by(|left, right| left.name.to_ascii_lowercase().cmp(&right.name.to_ascii_lowercase()));
    for note in children {
        let href = pages.get(&note.id).map_or("#", String::as_str);
        let active_class = if note.id == active { " is-active" } else { "" };
        output.push_str(&format!(
            "<li><a class=\"site-note{active_class}\" href=\"{href}\">{}</a></li>",
            escape_html(&note.name)
        ));
    }
    let mut subfolders = notes
        .folders()
        .iter()
        .filter(|folder| folder.parent_id == Some(folder_id))
        .collect::<Vec<_>>();
    subfolders.sort_by_key(|folder| folder.order_index);
    for child in subfolders {
        if depth < 32 {
            output.push_str(&format!("<li>{}</li>", site_nav(notes, child.id, root_id, pages, active, depth + 1)));
        }
    }
    output.push_str("</ul>");
    output
}

/// Export a Notes folder subtree as a static HTML site.
///
/// The generated site has one HTML page per non-deleted note, an `index.html`,
/// folder navigation, breadcrumbs, internal-note links rewritten to relative
/// pages, and client-side search using an embedded JSON index.
///
/// # Errors
/// Returns filesystem errors or `notes folder not found` for an unknown folder.
pub fn export_notes_folder_site(
    notes: &NotesVault,
    folder_id: crate::model::Id,
    parent: &std::path::Path,
) -> Result<NotesFolderSiteExport> {
    use std::fmt::Write as _;

    let Some(root_folder) = notes.folders().iter().find(|folder| folder.id == folder_id).cloned() else {
        return Err(CoreError::InvalidInput("notes folder not found"));
    };
    let folder_ids = folder_descendants(notes, folder_id);
    let mut scope_notes = notes
        .notes()
        .iter()
        .filter(|note| {
            note.is_deleted == 0 && note.folder_id.is_some_and(|id| folder_ids.contains(&id))
        })
        .cloned()
        .collect::<Vec<_>>();
    scope_notes.sort_by(|left, right| left.name.to_ascii_lowercase().cmp(&right.name.to_ascii_lowercase()));

    let destination = available_site_destination(parent, &root_folder.name);
    std::fs::create_dir_all(&destination).map_err(|error| CoreError::io(&destination, error))?;

    let page_files = scope_notes
        .iter()
        .map(|note| (note.id, site_file_name(note)))
        .collect::<std::collections::BTreeMap<_, _>>();
    let page_by_name = scope_notes
        .iter()
        .filter_map(|note| page_files.get(&note.id).map(|file| (note.name.to_ascii_lowercase(), file.clone())))
        .collect::<std::collections::BTreeMap<_, _>>();
    let search_entries = scope_notes
        .iter()
        .map(|note| {
            serde_json::json!({
                "title": note.name,
                "url": page_files.get(&note.id).cloned().unwrap_or_default(),
                "folder": folder_path_label(notes, note.folder_id, folder_id),
                "excerpt": site_plain_text(&note.content),
            })
        })
        .collect::<Vec<_>>();
    let search_json = serde_json::to_string(&search_entries)
        .map_err(|error| CoreError::Serialize(format!("site search index: {error}")))?;

    let mut note_count = 0_usize;
    for note in &scope_notes {
        let Some(file) = page_files.get(&note.id) else { continue };
        let nav = site_nav(notes, folder_id, folder_id, &page_files, note.id, 0);
        let body = render_markdown(&site_internal_links(&note.content, &page_by_name), notes);
        let folder_label = folder_path_label(notes, note.folder_id, folder_id);
        let breadcrumbs = if folder_label.is_empty() {
            format!("<a href=\"index.html\">{}</a>", escape_html(&root_folder.name))
        } else {
            format!(
                "<a href=\"index.html\">{}</a><span class=\"breadcrumb-separator\">/</span><span>{}</span>",
                escape_html(&root_folder.name),
                escape_html(&folder_label)
            )
        };
        let html = format!(
            "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\"/>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\n<title>{} · {}</title>\n<style>{}</style>\n</head>\n<body>\n<div class=\"site-layout\">\n<aside class=\"site-sidebar\"><a class=\"site-title\" href=\"index.html\">{}</a><div class=\"site-search\"><input class=\"site-search-input\" type=\"search\" placeholder=\"Search notes\" aria-label=\"Search notes\"/></div><div class=\"site-search-results\" hidden></div><nav class=\"site-nav\">{}</nav><div class=\"site-search-empty\" hidden>No notes found</div></aside>\n<main class=\"site-main-shell\"><div class=\"site-main\"><nav class=\"breadcrumbs\">{}</nav><article class=\"site-article\"><h1 class=\"site-article-title\">{}</h1>{}</article></div></main>\n</div>\n<script>const notes={};\n{}</script>\n</body>\n</html>\n",
            escape_html(&note.name),
            escape_html(&root_folder.name),
            SITE_STYLES,
            escape_html(&root_folder.name),
            nav,
            breadcrumbs,
            escape_html(&note.name),
            body,
            search_json,
            SITE_SEARCH_SCRIPT
        );
        let path = destination.join(file);
        std::fs::write(&path, html).map_err(|error| CoreError::io(&path, error))?;
        note_count += 1;
    }

    let mut index_list = String::from("<div class=\"site-index-list\">");
    for folder in folder_ids.iter().filter_map(|id| notes.folders().iter().find(|folder| folder.id == *id)) {
        let mut entries = scope_notes
            .iter()
            .filter(|note| note.folder_id == Some(folder.id))
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| left.name.to_ascii_lowercase().cmp(&right.name.to_ascii_lowercase()));
        if entries.is_empty() {
            continue;
        }
        let is_root = folder.id == folder_id;
        if !is_root {
            let _ = write!(
                index_list,
                "<section class=\"site-index-group\"><h2 class=\"site-index-folder\">{}</h2>",
                escape_html(&folder.name)
            );
        }
        for note in entries {
            let href = page_files.get(&note.id).map_or("#", String::as_str);
            let _ = write!(
                index_list,
                "<a class=\"site-index-note\" href=\"{href}\"><span>{}</span><time>{}</time></a>",
                escape_html(&note.name),
                note.updated_at
            );
        }
        if !is_root {
            index_list.push_str("</section>");
        }
    }
    index_list.push_str("</div>");
    let index_nav = site_nav(notes, folder_id, folder_id, &page_files, 0, 0);
    let index_html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\"/>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"/>\n<title>{}</title>\n<style>{}</style>\n</head>\n<body>\n<div class=\"site-layout\">\n<aside class=\"site-sidebar\"><a class=\"site-title\" href=\"index.html\">{}</a><div class=\"site-search\"><input class=\"site-search-input\" type=\"search\" placeholder=\"Search notes\" aria-label=\"Search notes\"/></div><div class=\"site-search-results\" hidden></div><nav class=\"site-nav\">{}</nav><div class=\"site-search-empty\" hidden>No notes found</div></aside>\n<main class=\"site-main-shell\"><div class=\"site-main site-index\"><h1>{}</h1>{}</div></main>\n</div>\n<script>const notes={};\n{}</script>\n</body>\n</html>\n",
        escape_html(&root_folder.name),
        SITE_STYLES,
        escape_html(&root_folder.name),
        index_nav,
        escape_html(&root_folder.name),
        index_list,
        search_json,
        SITE_SEARCH_SCRIPT
    );
    let index_path = destination.join("index.html");
    std::fs::write(&index_path, index_html).map_err(|error| CoreError::io(&index_path, error))?;

    Ok(NotesFolderSiteExport {
        destination,
        notes: note_count,
        folders: folder_ids.len(),
    })
}

const SITE_SEARCH_SCRIPT: &str = r#"
const input=document.querySelector('.site-search-input');
const results=document.querySelector('.site-search-results');
const nav=document.querySelector('.site-nav');
const empty=document.querySelector('.site-search-empty');
function renderSearch(){
 const q=(input.value||'').trim().toLowerCase();
 if(!q){results.hidden=true;results.innerHTML='';nav.hidden=false;empty.hidden=true;return}
 const hits=notes.filter(n=>(n.title+' '+n.folder+' '+n.excerpt).toLowerCase().includes(q));
 results.innerHTML=hits.map(n=>`<a class="site-search-result" href="${n.url}"><span class="site-search-result-title">${n.title}</span><span class="site-search-result-folder">${n.folder}</span><span class="site-search-result-excerpt">${n.excerpt}</span></a>`).join('');
 results.hidden=false;nav.hidden=true;empty.hidden=hits.length!==0;
}
input&&input.addEventListener('input',renderSearch);
"#;

const SITE_STYLES: &str = r"
:root { color-scheme: light; --site-accent:#52525b; --site-border:#e7e7ea; --site-muted:#73737a; --site-sidebar:#f8f8f9; --site-text:#29292e; }
* { box-sizing:border-box; }
body { margin:0; color:var(--site-text); background:#fff; font:14px/1.54 Inter,ui-sans-serif,-apple-system,BlinkMacSystemFont,'Segoe UI',sans-serif; overflow-wrap:break-word; }
a { color:var(--site-accent); text-underline-offset:.18em; }
.site-layout { display:grid; grid-template-columns:280px minmax(0,1fr); min-height:100vh; }
.site-sidebar { position:sticky; top:0; display:flex; flex-direction:column; height:100vh; overflow:hidden; background:var(--site-sidebar); border-right:1px solid var(--site-border); }
.site-title { display:block; padding:28px 28px 12px; overflow:hidden; color:var(--site-text); font-size:15px; font-weight:600; line-height:22px; text-decoration:none; text-overflow:ellipsis; white-space:nowrap; }
.site-search { padding:0 20px 14px; }
.site-search-input { width:100%; height:34px; padding:0 10px; color:var(--site-text); font:inherit; font-size:13px; background:#fff; border:1px solid #d4d4d8; border-radius:6px; outline:none; }
.site-search-results,.site-nav { flex:1; padding:0 20px 48px; overflow:auto; }
.site-search-results[hidden],.site-nav[hidden],.site-search-empty[hidden] { display:none; }
.site-search-result,.site-note { display:block; margin:1px 0; padding:7px 9px; overflow:hidden; color:#5f5f66; font-size:13px; line-height:20px; text-decoration:none; text-overflow:ellipsis; border-radius:6px; }
.site-search-result:hover,.site-note:hover,.site-note.is-active { color:var(--site-text); background:#eeeeef; text-decoration:none; }
.site-search-result-title,.site-search-result-folder,.site-search-result-excerpt { display:block; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
.site-search-result-title { color:var(--site-text); font-weight:600; }
.site-search-result-folder { color:#77777e; font-size:11px; line-height:18px; }
.site-search-result-excerpt { display:-webkit-box; margin-top:3px; color:#696970; font-size:12px; line-height:17px; white-space:normal; -webkit-box-orient:vertical; -webkit-line-clamp:2; }
.site-search-empty { padding:8px 28px; color:var(--site-muted); font-size:12px; }
.site-nav ul { margin:0; padding-left:14px; list-style:none; border-left:1px solid #dddddf; }
.site-nav>ul { padding-left:0; border-left:0; }
.site-folder { margin:18px 8px 5px; color:#595960; font-size:12px; font-weight:600; line-height:20px; }
.site-main-shell { min-width:0; }
.site-main { width:min(700px,calc(100% - 64px)); margin:0 auto; padding:54px 0 96px; }
.breadcrumbs { display:flex; flex-wrap:wrap; gap:7px; align-items:center; margin:0 0 24px; color:var(--site-muted); font-size:12px; line-height:20px; }
.breadcrumbs a { color:var(--site-muted); text-decoration:none; }
.breadcrumb-separator { color:#a8a8ae; }
.site-article-title { margin:0 0 30px; color:var(--site-text); font-size:30px; font-weight:700; line-height:1.25; letter-spacing:-.02em; }
.site-index h1 { margin:0 0 36px; font-size:36px; font-weight:600; line-height:44px; letter-spacing:-.025em; }
.site-index-list { border-top:1px solid var(--site-border); }
.site-index-group { margin:38px 0 0 18px; }
.site-index-folder { margin:0 4px 14px; font-size:22px; font-weight:700; line-height:30px; letter-spacing:-.015em; }
.site-index-note { display:flex; gap:20px; align-items:center; justify-content:space-between; min-height:58px; padding:10px 4px; color:var(--site-text); text-decoration:none; border-bottom:1px solid var(--site-border); }
.site-index-note span { font-weight:500; }
.site-index-note time { color:var(--site-muted); font-size:12px; }
.site-article h1,.site-article h2,.site-article h3 { color:var(--site-text); letter-spacing:-.01em; }
.site-article h1 { font-size:1.95em; } .site-article h2 { font-size:1.65em; } .site-article h3 { font-size:1.42em; }
.site-article p,.site-article ul,.site-article ol { margin:0 0 1.54em; }
.site-article ul,.site-article ol { padding-left:1.75em; }
.site-article blockquote { margin:1.54em 0; padding:8px 12px; background:#f8f8f9; border-left:3px solid var(--site-accent); border-radius:0 8px 8px 0; }
.site-article pre { padding:10px 16px; overflow-x:auto; background:#f8f8f9; border:1px solid var(--site-border); border-radius:8px; }
.site-article :not(pre)>code { padding:1px 6px; background:#f8f8f9; border:1px solid var(--site-border); border-radius:6px; }
.site-article table { width:100%; border-collapse:collapse; }
.site-article th,.site-article td { padding:7px 10px; text-align:left; border-bottom:1px solid var(--site-border); }
.site-article th { background:#f8f8f9; }
@media(max-width:760px){.site-layout{display:block}.site-sidebar{position:relative;width:100%;height:auto;border-right:0;border-bottom:1px solid var(--site-border)}.site-main{width:min(700px,calc(100% - 32px));padding-top:32px}}
";
