//! Trigram-preferred substring search index, ported from massCode's
//! `runtime/shared/searchEngine.ts`.
//!
//! The index is a pure acceleration layer: trigram posting lists narrow the
//! candidate set, and the exact substring verification that the vaults
//! already perform runs only on survivors. Because a whitespace-free or
//! word-character run of the query can only occur inside a single document
//! word, and that word carries every trigram of the run, narrowing never
//! rejects a true match. Results are identical to a full scan.
//!
//! Freshness is signature-based: every content mutation in the vaults bumps
//! the entry's `updated_at`, so a cheap per-entry comparison detects stale
//! items at query time and reindexes exactly those, without the mutation
//! paths needing to know the index exists.

use std::collections::{HashMap, HashSet};

type FxSet<T> = HashSet<T, rustc_hash::FxBuildHasher>;

fn fxset<T>() -> FxSet<T> {
    HashSet::with_hasher(rustc_hash::FxBuildHasher)
}

use crate::Id;

/// One indexed document: the revision signature and the normalized haystack.
#[derive(Debug)]
struct IndexEntry {
    signature: u64,
    text: String,
}

#[derive(Default, Debug)]
pub struct SearchIndex {
    entries: HashMap<Id, IndexEntry>,
    token_to_ids: HashMap<u64, FxSet<Id>, rustc_hash::FxBuildHasher>,
}

fn word_runs(value: &str) -> Vec<&str> {
    // word characters are letters, numbers, and underscore, matching
    // massCode's SEARCH_WORD_RE `[\p{L}\p{N}_]+`. Indexing and querying use
    // this same definition, so prefilter narrowing is exact regardless of
    // where the boundaries fall.
    let mut runs = Vec::new();
    let mut start = None;
    for (index, ch) in value.char_indices() {
        let word_char = ch.is_alphanumeric() || ch == '_';
        match (start, word_char) {
            (None, true) => start = Some(index),
            (Some(s), false) => {
                runs.push(&value[s..index]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push(&value[s..]);
    }
    runs
}

/// Trigrams pack into one u64 (21 bits per Unicode scalar value, three
/// exactly), so indexing performs no string allocation per token.
fn pack_trigram(first: char, second: char, third: char) -> u64 {
    ((first as u64) << 42) | ((second as u64) << 21) | third as u64
}

fn word_trigrams(word: &str) -> Vec<u64> {
    let chars: Vec<char> = word.chars().collect();
    if chars.len() < 3 {
        return Vec::new();
    }
    chars
        .windows(3)
        .map(|window| pack_trigram(window[0], window[1], window[2]))
        .collect()
}

fn build_tokens(normalized_text: &str) -> FxSet<u64> {
    let mut tokens = fxset();
    for line in normalized_text.lines() {
        for word in word_runs(line) {
            for trigram in word_trigrams(word) {
                tokens.insert(trigram);
            }
        }
    }
    tokens
}

impl SearchIndex {
    /// Reconcile the index with the live entries. `entries` yields
    /// `(id, signature)` for every live document and `text(id)` produces the
    /// normalized haystack for one document. Items whose signature changed
    /// (or that are new) are retokenized; vanished ids are dropped. Cost
    /// when nothing changed is one integer comparison per document.
    pub fn sync(
        &mut self,
        entries: impl Iterator<Item = (Id, u64)>,
        text: impl Fn(Id) -> String,
    ) {
        let mut live = fxset();
        for (id, signature) in entries {
            live.insert(id);
            let stale = self
                .entries
                .get(&id)
                .is_none_or(|entry| entry.signature != signature);
            if stale {
                self.remove(id);
                let text = text(id);
                for token in build_tokens(&text) {
                    self.token_to_ids.entry(token).or_insert_with(fxset).insert(id);
                }
                self.entries.insert(id, IndexEntry { signature, text });
            }
        }
        let vanished: Vec<Id> = self
            .entries
            .keys()
            .filter(|id| !live.contains(id))
            .copied()
            .collect();
        for id in vanished {
            self.remove(id);
        }
    }

    fn remove(&mut self, id: Id) {
        if let Some(entry) = self.entries.remove(&id) {
            for token in build_tokens(&entry.text) {
                if let Some(ids) = self.token_to_ids.get_mut(&token) {
                    ids.remove(&id);
                    if ids.is_empty() {
                        self.token_to_ids.remove(&token);
                    }
                }
            }
        }
    }

    /// Candidate ids for one whitespace-free search term, or `None` when the
    /// term carries no trigram coverage and every document is a candidate.
    fn candidates_for_term(&self, term: &str) -> Option<FxSet<Id>> {
        let mut candidates: Option<FxSet<Id>> = None;
        let mut any_coverage = false;
        for word in word_runs(term) {
            let trigrams = word_trigrams(word);
            if trigrams.is_empty() {
                continue;
            }
            any_coverage = true;
            let mut word_candidates: Option<FxSet<Id>> = None;
            for trigram in &trigrams {
                match self.token_to_ids.get(trigram) {
                    Some(ids) if !ids.is_empty() => {
                        word_candidates = Some(match word_candidates {
                            None => ids.clone(),
                            Some(existing) => {
                                existing.intersection(ids).copied().collect()
                            }
                        });
                    }
                    _ => {
                        // a required trigram is absent from every document:
                        // the term cannot match anything
                        return Some(fxset());
                    }
                }
                if word_candidates.as_ref().is_some_and(HashSet::is_empty) {
                    break;
                }
            }
            if let Some(word_candidates) = word_candidates {
                candidates = Some(match candidates {
                    None => word_candidates,
                    Some(existing) => existing.intersection(&word_candidates).copied().collect(),
                });
            }
        }
        if any_coverage { candidates.or_else(|| Some(fxset())) } else { None }
    }

    /// Narrow the search space for a whitespace-split term set. Returns
    /// `None` when no narrowing is possible and every entry must be verified.
    /// The result is always a superset of the true matches; callers must
    /// still run their exact verification on each candidate.
    pub fn candidates(&self, terms: &[String]) -> Option<FxSet<Id>> {
        let mut combined: Option<FxSet<Id>> = None;
        let mut narrowing_possible = false;
        for term in terms {
            match self.candidates_for_term(term) {
                Some(term_candidates) => {
                    narrowing_possible = true;
                    if term_candidates.is_empty() {
                        return Some(fxset());
                    }
                    combined = Some(match combined {
                        None => term_candidates,
                        Some(existing) => {
                            existing.intersection(&term_candidates).copied().collect()
                        }
                    });
                    if combined.as_ref().is_some_and(HashSet::is_empty) {
                        return Some(fxset());
                    }
                }
                None => {}
            }
        }
        if narrowing_possible { combined } else { None }
    }

    /// The normalized haystack for one indexed document, for exact
    /// verification without recomputing normalization.
    pub fn text(&self, id: Id) -> Option<&str> {
        self.entries.get(&id).map(|entry| entry.text.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn word_runs_split_on_non_word_characters() {
        assert_eq!(word_runs("foo-bar_baz qux"), vec!["foo", "bar_baz", "qux"]);
    }

    #[test]
    fn narrowing_never_loses_true_matches() {
        let mut index = SearchIndex::default();
        let docs: HashMap<Id, String> = [
            (1u64, "the quick brown fox jumps".to_string()),
            (2u64, "needle in a haystack".to_string()),
            (3u64, "another document entirely".to_string()),
        ]
        .into_iter()
        .collect();
        index.sync(
            docs.iter().map(|(id, text)| (*id, text.len() as u64)),
            |id| docs.get(&id).cloned().unwrap_or_default(),
        );
        let candidates = index.candidates(&["needle".to_string()]).unwrap();
        assert!(candidates.contains(&2));
        assert!(!candidates.contains(&1));
    }
}
