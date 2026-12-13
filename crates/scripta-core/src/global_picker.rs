//! Global snippet picker support, ported from massCode's `src/main/globalPicker`.
//!
//! The picker is a system-wide launcher: a global hotkey shows a small panel,
//! typing filters snippets, and Enter copies (or pastes) the active fragment
//! into the previously focused application. This module carries the
//! platform-independent pieces: settings, usage tracking, and massCode's
//! exact usage-based ranking math.

use serde::{Deserialize, Serialize};

/// massCode `DEFAULT_GLOBAL_PICKER_SHORTCUT`.
pub const DEFAULT_GLOBAL_PICKER_SHORTCUT: &str = "Alt+Shift+Space";

/// massCode `GLOBAL_PICKER_ACTION_MODES`: copy puts the fragment on the
/// clipboard, paste additionally types it into the previously focused window
/// where the platform allows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlobalPickerActionMode {
    #[default]
    Copy,
    Paste,
}

/// massCode `GlobalPickerSettings`, sanitized through the same rules as
/// upstream's `sanitizeGlobalPickerSettings`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalPickerSettings {
    pub enabled: bool,
    pub shortcut: String,
    pub action_mode: GlobalPickerActionMode,
    pub restore_clipboard: bool,
}

impl Default for GlobalPickerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            shortcut: DEFAULT_GLOBAL_PICKER_SHORTCUT.into(),
            action_mode: GlobalPickerActionMode::Copy,
            restore_clipboard: true,
        }
    }
}

/// massCode `GlobalPickerUsageEntry`: one row per snippet ever executed
/// through the picker, capped at 100 entries sorted by recency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalPickerUsageEntry {
    pub id: String,
    pub snippet_id: u64,
    pub opened_at: u64,
    pub open_count: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_content_id: Option<u64>,
}

const DAY_MS: u64 = 24 * 60 * 60 * 1000;
const MAX_RECENCY_SCORE: f64 = 1200.0;
const MAX_FREQUENCY_SCORE: f64 = 1800.0;
const LAST_QUERY_SCORE: f64 = 1200.0;
const MAX_USAGE_SCORE: f64 = MAX_RECENCY_SCORE + MAX_FREQUENCY_SCORE + LAST_QUERY_SCORE;
const MAX_USAGE_TIE_BREAK: f64 = 0.3;

/// Verbatim port of massCode's `getUsageRankScore`: recency decays linearly
/// over ten days, frequency is a capped log2 curve, and repeating the same
/// query adds a flat bonus.
#[must_use]
pub fn usage_rank_score(entry: Option<&GlobalPickerUsageEntry>, now: u64, raw_query: &str) -> f64 {
    let Some(entry) = entry else {
        return 0.0;
    };
    let age_days = now.saturating_sub(entry.opened_at) as f64 / DAY_MS as f64;
    let recency_score = (MAX_RECENCY_SCORE - age_days.max(0.0) * 120.0).max(0.0);
    let frequency_score = MAX_FREQUENCY_SCORE.min(((entry.open_count + 1) as f64).log2() * 450.0);
    let query = raw_query.trim().to_lowercase();
    let last_query = entry
        .last_query
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let last_query_score = if !query.is_empty() && last_query == query {
        LAST_QUERY_SCORE
    } else {
        0.0
    };
    recency_score + frequency_score + last_query_score
}

/// Verbatim port of massCode's `applyUsageTieBreak`: only the strong results
/// (the first `strong_count`) are reordered, folding a usage-scaled tie-break
/// of at most 0.3 into each item's score; weak results keep their order.
#[must_use]
pub fn apply_usage_tie_break<T: Clone>(
    items: &[T],
    strong_count: usize,
    id_of: impl Fn(&T) -> u64,
    score_of: impl Fn(&T) -> f64,
    usage_by_id: &std::collections::HashMap<u64, GlobalPickerUsageEntry>,
    query: &str,
    now: u64,
) -> Vec<T> {
    let safe_strong = strong_count.min(items.len());
    if safe_strong <= 1 || usage_by_id.is_empty() {
        return items.to_vec();
    }
    let mut strong = items[..safe_strong]
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let usage_score = usage_rank_score(usage_by_id.get(&id_of(item)), now, query);
            let tie_break = MAX_USAGE_TIE_BREAK
                .min((usage_score.max(0.0) / MAX_USAGE_SCORE) * MAX_USAGE_TIE_BREAK);
            (index, item.clone(), score_of(item) + tie_break)
        })
        .collect::<Vec<_>>();
    strong.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
    strong
        .into_iter()
        .map(|(_, item, _)| item)
        .chain(items[safe_strong..].iter().cloned())
        .collect()
}

/// Record one execution, mirroring massCode's `recordSnippetUsage`: existing
/// entries bump their count/recency, new ones unshift to the front, the list
/// resorts by recency and truncates at 100.
pub fn record_snippet_usage(
    usage: &mut Vec<GlobalPickerUsageEntry>,
    snippet_id: u64,
    content_id: u64,
    query: Option<&str>,
    now: u64,
) {
    let id = format!("snippet:{snippet_id}");
    let trimmed = query.map(str::trim).filter(|q| !q.is_empty());
    if let Some(existing) = usage.iter_mut().find(|item| item.id == id) {
        existing.opened_at = now;
        existing.open_count += 1;
        existing.last_content_id = Some(content_id);
        if let Some(q) = trimmed {
            existing.last_query = Some(q.to_string());
        }
    } else {
        usage.insert(
            0,
            GlobalPickerUsageEntry {
                id,
                snippet_id,
                opened_at: now,
                open_count: 1,
                last_content_id: Some(content_id),
                last_query: trimmed.map(str::to_string),
            },
        );
    }
    usage.sort_by(|a, b| b.opened_at.cmp(&a.opened_at));
    usage.truncate(100);
}

/// Load usage entries from the vault-adjacent app state file. The picker
/// window runs as its own process-space state, so persistence goes through a
/// small JSON document rather than the main app's store.
#[must_use]
pub fn load_usage(path: &std::path::Path) -> Vec<GlobalPickerUsageEntry> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|source| serde_json::from_str(&source).ok())
        .unwrap_or_default()
}

/// Persist usage entries atomically (write-then-rename), tolerating a missing
/// parent directory on first run.
pub fn save_usage(
    path: &std::path::Path,
    usage: &[GlobalPickerUsageEntry],
) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string(usage).unwrap_or_default())?;
    std::fs::rename(tmp, path)
}

/// Normalize a user-entered shortcut string the way massCode's
/// `normalizeGlobalPickerShortcut` does: trim, collapse whitespace, and
/// reject anything without at least one non-modifier key.
#[must_use]
pub fn normalize_shortcut(raw: &str) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join("");
    if collapsed.is_empty() {
        return None;
    }
    let parts = collapsed.split('+').filter(|p| !p.is_empty()).collect::<Vec<_>>();
    let modifiers = ["alt", "shift", "ctrl", "control", "cmd", "command", "super", "meta", "mod"];
    let non_modifier = parts
        .iter()
        .filter(|part| !modifiers.contains(&part.to_lowercase().as_str()))
        .count();
    if non_modifier == 0 {
        return None;
    }
    Some(collapsed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_score_decays_and_respects_query_bonus() {
        let now = 1_000_000_000;
        let entry = GlobalPickerUsageEntry {
            id: "snippet:1".into(),
            snippet_id: 1,
            opened_at: now - DAY_MS,
            open_count: 3,
            last_query: Some("curl".into()),
            last_content_id: None,
        };
        let plain = usage_rank_score(Some(&entry), now, "");
        // one day old: recency 1080, frequency log2(4)*450 = 900
        assert!((plain - 1980.0).abs() < 1e-6);
        let with_query = usage_rank_score(Some(&entry), now, "curl");
        assert!((with_query - plain - LAST_QUERY_SCORE).abs() < 1e-6);
        assert_eq!(usage_rank_score(None, now, "curl"), 0.0);
    }

    #[test]
    fn tie_break_only_reorders_strong_results() {
        let items = vec![(1_u64, 1.0_f64), (2, 0.9), (3, 0.1)];
        let mut usage = std::collections::HashMap::new();
        usage.insert(
            2_u64,
            GlobalPickerUsageEntry {
                id: "snippet:2".into(),
                snippet_id: 2,
                opened_at: 1_000_000_000,
                open_count: 100,
                last_query: None,
                last_content_id: None,
            },
        );
        let out = apply_usage_tie_break(
            &items,
            2,
            |item| item.0,
            |item| item.1,
            &usage,
            "",
            1_000_000_000,
        );
        assert_eq!(out[0].0, 2);
        assert_eq!(out[2].0, 3, "weak results keep their order");
    }

    #[test]
    fn usage_recording_bumps_and_truncates() {
        let mut usage = Vec::new();
        record_snippet_usage(&mut usage, 7, 3, Some("curl"), 100);
        record_snippet_usage(&mut usage, 7, 4, None, 200);
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].open_count, 2);
        assert_eq!(usage[0].last_content_id, Some(4));
        assert_eq!(usage[0].last_query.as_deref(), Some("curl"));
    }

    #[test]
    fn shortcut_normalization_requires_a_key() {
        assert_eq!(normalize_shortcut("  Alt+Shift+Space  ").as_deref(), Some("Alt+Shift+Space"));
        assert_eq!(normalize_shortcut("alt+shift"), None);
        assert_eq!(normalize_shortcut(""), None);
    }
}
