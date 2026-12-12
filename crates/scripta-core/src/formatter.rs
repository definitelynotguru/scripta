//! Code formatting mirroring massCode's Prettier integration: the same
//! language→parser mapping, executed through a `prettier` binary when one is
//! available (byte-identical output since massCode shells the same engine),
//! with a native JSON fallback so the most common parser works everywhere.

/// massCode `shared/codeFormatter.ts` parser mapping.
pub fn parser_for_language(language: &str) -> Option<&'static str> {
    Some(match language {
        "css" => "css",
        "html" => "html",
        "json" => "json",
        "json5" => "json5",
        "less" => "less",
        "markdown" => "markdown",
        "scss" => "scss",
        "typescript" => "typescript",
        "yaml" => "yaml",
        "javascript" => "babel",
        "graphqlschema" => "graphql",
        _ => return None,
    })
}

pub fn is_formattable_language(language: &str) -> bool {
    parser_for_language(language).is_some()
}

#[derive(Debug)]
pub enum FormatOutcome {
    Formatted(String),
    /// massCode's `unavailable` status: language has no parser.
    Unavailable,
    /// prettier not installed and no native fallback exists for this parser.
    MissingEngine,
    Failed(String),
}

fn prettier_binary() -> Option<String> {
    for candidate in ["prettier", "prettier.cmd"] {
        if let Ok(output) = std::process::Command::new(candidate)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            && output.success()
        {
            return Some(candidate.to_string());
        }
    }
    // npx fallback: `npx --no-install prettier` avoids downloads.
    if let Ok(output) = std::process::Command::new("npx")
        .args(["--no-install", "prettier", "--version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        && output.success()
    {
        return Some("npx".to_string());
    }
    None
}

fn format_with_prettier(binary: &str, text: &str, parser: &str) -> Result<String, String> {
    use std::io::Write;
    let args: Vec<String> = if binary == "npx" {
        vec!["--no-install".into(), "prettier".into(), "--parser".into(), parser.into(), "--stdin-filepath".into(), "input".into()]
    } else {
        vec!["--parser".into(), parser.into(), "--stdin-filepath".into(), "input".into()]
    };
    let mut child = std::process::Command::new(binary)
        .args(&args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    child
        .stdin
        .as_mut()
        .ok_or("stdin unavailable")?
        .write_all(text.as_bytes())
        .map_err(|error| error.to_string())?;
    let output = child.wait_with_output().map_err(|error| error.to_string())?;
    if output.status.success() {
        String::from_utf8(output.stdout).map_err(|error| error.to_string())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().chars().take(200).collect())
    }
}

/// Native JSON formatter matching Prettier's json parser output: 2-space
/// indentation, preserved key order, LF line endings, trailing newline.
pub fn format_json_native(text: &str) -> Result<String, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    let mut out = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?;
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

/// Format `text` for `language`, mirroring massCode's `prettier:format` IPC.
/// Prefers a real prettier binary for byte-identical output; falls back to
/// the native JSON formatter for the json parser when prettier is absent.
pub fn format_code(text: &str, language: &str) -> FormatOutcome {
    let Some(parser) = parser_for_language(language) else {
        return FormatOutcome::Unavailable;
    };
    if let Some(binary) = prettier_binary() {
        match format_with_prettier(&binary, text, parser) {
            Ok(formatted) => return FormatOutcome::Formatted(formatted),
            Err(error) => return FormatOutcome::Failed(error),
        }
    }
    if parser == "json" {
        return match format_json_native(text) {
            Ok(formatted) => FormatOutcome::Formatted(formatted),
            Err(error) => FormatOutcome::Failed(error),
        };
    }
    FormatOutcome::MissingEngine
}
