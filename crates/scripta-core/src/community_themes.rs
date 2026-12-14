//! massCode-compatible community theme registry support.
//!
//! Themes come from the `massCodeIO/masscode-themes` registry: a catalog JSON
//! with per-theme metadata plus sha256-pinned theme files. Validation mirrors
//! upstream's `community.ts` — id shape and reserved names, CSS color syntax,
//! path-traversal protection, and the required color token keys.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};

pub const REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/massCodeIO/masscode-themes/main/registry.json";
pub const RAW_BASE_URL: &str = "https://raw.githubusercontent.com/massCodeIO/masscode-themes/main";
pub const CACHE_TTL_MS: u64 = 30 * 60 * 1000;

const REQUIRED_COLOR_KEYS: [&str; 5] = ["background", "foreground", "primary", "card", "border"];

fn valid_theme_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        && !id.starts_with('-')
        && !id.ends_with('-')
        && !id.contains("--")
        && !matches!(id, "light" | "dark" | "auto")
}

/// Upstream's CSS color acceptance: hex in 3/4/6/8 digits or an
/// rgb/rgba/hsl/hsla/oklch function, with injection characters rejected.
pub fn valid_css_color(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.len() > 80 {
        return false;
    }
    let lowered = trimmed.to_lowercase();
    if lowered.contains([';', '{', '}', '\r', '\n'])
        || lowered.contains("url(")
        || lowered.contains("expression(")
        || lowered.contains("@import")
    {
        return false;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        let digits = hex.len();
        return matches!(digits, 3 | 4 | 6 | 8) && hex.chars().all(|ch| ch.is_ascii_hexdigit());
    }
    for prefix in ["rgb(", "rgba(", "hsl(", "hsla(", "oklch("] {
        if lowered.starts_with(prefix) && lowered.ends_with(')') {
            return lowered[prefix.len()..lowered.len() - 1]
                .chars()
                .all(|ch| {
                    ch.is_ascii_digit()
                        || matches!(ch, '.' | '%' | ',' | ' ' | '/' | '+' | '-')
                        || lowered[prefix.len()..].contains("deg") && ch.is_ascii_alphabetic()
                });
        }
    }
    false
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityThemeEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default)]
    pub author_url: String,
    #[serde(rename = "type")]
    pub theme_type: String,
    pub file: String,
    pub sha256: String,
    #[serde(default)]
    pub preview: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityThemeRegistry {
    pub schema_version: u64,
    pub commit: String,
    pub generated_at: String,
    pub themes: Vec<CommunityThemeEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledThemeMeta {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub theme_type: String,
    pub sha256: String,
    pub installed_at: u64,
}

/// Install-time bookkeeping, kept in `installed.json` beside the theme files
/// exactly like upstream's store adapter: the theme file itself is the raw
/// registry bytes verbatim, so a drifted sha256 means the user edited it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledMeta {
    pub sha256: String,
    pub installed_at: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictReason {
    LocallyModified,
    UntrackedFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    Installed(PathBuf),
    Conflict {
        reason: ConflictReason,
        local_sha256: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UninstallOutcome {
    Uninstalled,
    NotManaged,
    Conflict { local_sha256: String },
}

pub struct CommunityThemes {
    dir: PathBuf,
}

impl CommunityThemes {
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir).map_err(|error| CoreError::io(&dir, error))?;
        Ok(Self { dir })
    }

    /// resolve a theme file path with upstream's traversal protection
    fn theme_path(&self, id: &str) -> Option<PathBuf> {
        if !valid_theme_id(id) {
            return None;
        }
        let path = self.dir.join(format!("{id}.json"));
        let canonical_dir = self.dir.canonicalize().ok()?;
        let parent = path.parent()?.canonicalize().ok()?;
        if parent != canonical_dir {
            return None;
        }
        Some(path)
    }

    /// List installed themes. Theme files are raw registry documents, so the
    /// id comes from the file stem and name/type from the document — exactly
    /// upstream's `readLocalThemeMeta` fallback chain.
    pub fn installed(&self) -> Vec<InstalledThemeMeta> {
        let mut metas = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return metas;
        };
        let installed_map = self.installed_map();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if stem == "installed" || !valid_theme_id(stem) {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            let Ok(document) = serde_json::from_str::<serde_json::Value>(&content) else {
                continue;
            };
            let name = document
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or(stem)
                .to_string();
            let theme_type = document
                .get("type")
                .and_then(|value| value.as_str())
                .unwrap_or("dark")
                .to_string();
            let meta = installed_map.get(stem);
            metas.push(InstalledThemeMeta {
                id: stem.to_string(),
                name,
                theme_type,
                sha256: meta.map(|meta| meta.sha256.clone()).unwrap_or_default(),
                installed_at: meta.map(|meta| meta.installed_at).unwrap_or(0),
            });
        }
        metas.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        metas
    }

    /// Validate a fetched theme document against upstream's required keys and
    /// color syntax; returns the color token map when valid.
    pub fn validate_theme_document(document: &serde_json::Value) -> std::result::Result<BTreeMap<String, String>, String> {
        let colors = document
            .get("colors")
            .and_then(|colors| colors.as_object())
            .ok_or_else(|| "theme document has no colors object".to_string())?;
        let mut validated = BTreeMap::new();
        for key in REQUIRED_COLOR_KEYS {
            let value = colors
                .get(key)
                .and_then(|value| value.as_str())
                .ok_or_else(|| format!("missing required color token: {key}"))?;
            if !valid_css_color(value) {
                return Err(format!("invalid CSS color for {key}: {value}"));
            }
        }
        for (key, value) in colors {
            if let Some(value) = value.as_str()
                && valid_css_color(value)
            {
                validated.insert(key.clone(), value.trim().to_string());
            }
        }
        Ok(validated)
    }

    fn installed_map(&self) -> BTreeMap<String, InstalledMeta> {
        let path = self.dir.join("installed.json");
        let Ok(content) = fs::read_to_string(path) else {
            return BTreeMap::new();
        };
        serde_json::from_str(&content).unwrap_or_default()
    }

    fn write_installed_map(&self, map: &BTreeMap<String, InstalledMeta>) -> std::result::Result<(), String> {
        let path = self.dir.join("installed.json");
        let serialized = serde_json::to_string_pretty(map).map_err(|error| error.to_string())?;
        fs::write(path, serialized).map_err(|error| format!("could not write installed.json: {error}"))
    }

    fn local_sha256(&self, path: &Path) -> Option<String> {
        if !path.exists() {
            return None;
        }
        fs::read_to_string(path).ok().map(|content| sha256_hex(&content))
    }

    /// Verbatim port of upstream `checkInstallConflict`: when the caller
    /// confirms a specific local snapshot (`expected_local_sha256`), ANY drift —
    /// even reverting to the install-time copy or deleting the file — is a
    /// fresh conflict. Otherwise an untracked file or a file whose hash differs
    /// from the install-time record conflicts.
    pub fn check_install_conflict(
        &self,
        id: &str,
        expected_local_sha256: Option<&str>,
    ) -> Option<(ConflictReason, Option<String>)> {
        let path = self.theme_path(id)?;
        let current = self.local_sha256(&path);
        let installed = self.installed_map();
        let meta = installed.get(id);
        let reason = if meta.is_some() {
            ConflictReason::LocallyModified
        } else {
            ConflictReason::UntrackedFile
        };
        if let Some(expected) = expected_local_sha256 {
            if current.as_deref() != Some(expected) {
                return Some((reason, current));
            }
            return None;
        }
        let Some(current) = current else {
            return None;
        };
        match meta {
            None => Some((ConflictReason::UntrackedFile, Some(current))),
            Some(meta) if meta.sha256 != current => {
                Some((ConflictReason::LocallyModified, Some(current)))
            }
            _ => None,
        }
    }

    /// Persist an installed theme as the raw registry bytes verbatim (never
    /// re-serialized, so an untouched file keeps matching the registry pin),
    /// with install-time bookkeeping in `installed.json`. Conflict checks run
    /// before writing, mirroring upstream's initial + pre-write TOCTOU guards
    /// (collapsed here because the fetch already happened in the caller).
    pub fn install(
        &self,
        entry: &CommunityThemeEntry,
        raw_content: &str,
        now_ms: u64,
        expected_local_sha256: Option<&str>,
    ) -> std::result::Result<InstallOutcome, String> {
        if !valid_theme_id(&entry.id) {
            return Err(format!("invalid theme id: {}", entry.id));
        }
        if let Some((reason, local_sha256)) = self.check_install_conflict(&entry.id, expected_local_sha256) {
            return Ok(InstallOutcome::Conflict { reason, local_sha256 });
        }
        let hash = sha256_hex(raw_content);
        if hash != entry.sha256 {
            return Err("sha256 mismatch: the downloaded theme does not match the registry pin".into());
        }
        let document: serde_json::Value =
            serde_json::from_str(raw_content).map_err(|error| format!("theme document is not valid JSON: {error}"))?;
        Self::validate_theme_document(&document)?;
        let path = self
            .theme_path(&entry.id)
            .ok_or_else(|| "theme path escapes the themes directory".to_string())?;
        // pre-write TOCTOU re-check, upstream-verbatim
        if let Some((reason, local_sha256)) = self.check_install_conflict(&entry.id, expected_local_sha256) {
            return Ok(InstallOutcome::Conflict { reason, local_sha256 });
        }
        fs::write(&path, raw_content).map_err(|error| format!("could not write theme: {error}"))?;
        let mut map = self.installed_map();
        map.insert(
            entry.id.clone(),
            InstalledMeta {
                sha256: hash,
                installed_at: now_ms,
            },
        );
        self.write_installed_map(&map)?;
        Ok(InstallOutcome::Installed(path))
    }

    pub fn uninstall(
        &self,
        id: &str,
        expected_local_sha256: Option<&str>,
    ) -> std::result::Result<UninstallOutcome, String> {
        let path = self
            .theme_path(id)
            .ok_or_else(|| format!("invalid theme id: {id}"))?;
        let installed = self.installed_map();
        let Some(meta) = installed.get(id) else {
            return Ok(UninstallOutcome::NotManaged);
        };
        if let Some(current) = self.local_sha256(&path) {
            let confirmed = expected_local_sha256 == Some(current.as_str());
            if !confirmed && current != meta.sha256 {
                return Ok(UninstallOutcome::Conflict { local_sha256: current });
            }
        } else if expected_local_sha256.is_some() {
            // confirmed snapshot vanished before the delete — upstream treats
            // any drift as a fresh conflict
            return Ok(UninstallOutcome::Conflict { local_sha256: String::new() });
        }
        if path.exists() {
            fs::remove_file(&path).map_err(|error| format!("could not remove theme: {error}"))?;
        }
        let mut map = installed;
        map.remove(id);
        self.write_installed_map(&map)?;
        Ok(UninstallOutcome::Uninstalled)
    }

    /// Load the validated color tokens of an installed theme.
    pub fn colors(&self, id: &str) -> Option<BTreeMap<String, String>> {
        let path = self.theme_path(id)?;
        let content = fs::read_to_string(path).ok()?;
        let document: serde_json::Value = serde_json::from_str(&content).ok()?;
        let colors = document.get("colors")?.as_object()?;
        Some(
            colors
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_string())))
                .collect(),
        )
    }
}

impl CommunityThemes {
    /// Load the optional editor color tokens of an installed theme.
    pub fn editor_colors(&self, id: &str) -> Option<BTreeMap<String, String>> {
        let path = self.theme_path(id)?;
        let content = fs::read_to_string(path).ok()?;
        let document: serde_json::Value = serde_json::from_str(&content).ok()?;
        let colors = document.get("editorColors")?.as_object()?;
        Some(
            colors
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|value| (key.clone(), value.to_string())))
                .collect(),
        )
    }
}
pub fn sha256_hex(content: &str) -> String {
    use std::fmt::Write;
    let digest = <sha2::Sha256 as sha2::Digest>::digest(content.as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Fetch and parse the registry catalog. Kept synchronous like the rest of
/// core's network helpers; callers run it off the UI thread.
pub fn fetch_registry(registry_url: &str) -> std::result::Result<CommunityThemeRegistry, String> {
    let mut response = ureq::get(registry_url)
        .header("User-Agent", "scripta-community-themes")
        .call()
        .map_err(|error| format!("registry fetch failed: {error}"))?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("registry read failed: {error}"))?;
    serde_json::from_str(&body).map_err(|error| format!("registry parse failed: {error}"))
}

pub fn fetch_theme_document(raw_base_url: &str, entry: &CommunityThemeEntry) -> std::result::Result<(String, serde_json::Value), String> {
    if entry.file.contains("..") || entry.file.starts_with('/') {
        return Err("theme file path is unsafe".into());
    }
    let url = format!("{raw_base_url}/{}", entry.file);
    let mut response = ureq::get(&url)
        .header("User-Agent", "scripta-community-themes")
        .call()
        .map_err(|error| format!("theme fetch failed: {error}"))?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(|error| format!("theme read failed: {error}"))?;
    let document: serde_json::Value =
        serde_json::from_str(&body).map_err(|error| format!("theme parse failed: {error}"))?;
    Ok((body, document))
}

/// Convert a CSS color token to RGBA bytes. Supports hex and hsl()/hsla() —
/// the two forms the registry themes actually use.
pub fn css_color_to_rgba(value: &str) -> Option<(u8, u8, u8, u8)> {
    let trimmed = value.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        let expand = |hex: &str| -> Option<String> {
            if hex.len() <= 4 {
                Some(hex.chars().map(|ch| format!("{ch}{ch}")).collect())
            } else {
                Some(hex.to_string())
            }
        };
        let hex = expand(hex)?;
        let r = u8::from_str_radix(hex.get(0..2)?, 16).ok()?;
        let g = u8::from_str_radix(hex.get(2..4)?, 16).ok()?;
        let b = u8::from_str_radix(hex.get(4..6)?, 16).ok()?;
        let a = if hex.len() >= 8 {
            u8::from_str_radix(hex.get(6..8)?, 16).ok()?
        } else {
            255
        };
        return Some((r, g, b, a));
    }
    let lowered = trimmed.to_lowercase();
    if (lowered.starts_with("hsl(") || lowered.starts_with("hsla(")) && lowered.ends_with(')') {
        let inner = &lowered[lowered.find('(')? + 1..lowered.len() - 1];
        let parts: Vec<&str> = inner.split([',', ' ']).filter(|part| !part.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let hue: f32 = parts[0].trim_end_matches("deg").parse().ok()?;
        let saturation: f32 = parts[1].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        let lightness: f32 = parts[2].trim_end_matches('%').parse::<f32>().ok()? / 100.0;
        let alpha = parts
            .get(3)
            .and_then(|part| part.trim_end_matches('%').parse::<f32>().ok())
            .map(|alpha| if parts[3].ends_with('%') { alpha / 100.0 } else { alpha })
            .unwrap_or(1.0);
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let hue_prime = hue.rem_euclid(360.0) / 60.0;
        let x = chroma * (1.0 - (hue_prime % 2.0 - 1.0).abs());
        let (r1, g1, b1) = match hue_prime as u32 {
            0 => (chroma, x, 0.0),
            1 => (x, chroma, 0.0),
            2 => (0.0, chroma, x),
            3 => (0.0, x, chroma),
            4 => (x, 0.0, chroma),
            _ => (chroma, 0.0, x),
        };
        let m = lightness - chroma / 2.0;
        return Some((
            ((r1 + m) * 255.0).round() as u8,
            ((g1 + m) * 255.0).round() as u8,
            ((b1 + m) * 255.0).round() as u8,
            (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
        ));
    }
    None
}

fn _assert_path_used(_: &Path) {}
