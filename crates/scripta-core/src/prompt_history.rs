//! massCode's AI composer prompt history (`usePromptHistory`): newest-first
//! browsing with ArrowUp/ArrowDown, draft save/restore, editing a recalled
//! prompt suspends browsing until the field clears, multiline cursor
//! positions and modifier/IME composition pass the keys through, consecutive
//! duplicates are skipped, and the persisted list is capped.

pub const AI_PROMPT_HISTORY_DEFAULT_LIMIT: usize = 20;

#[derive(Clone, Debug, Default)]
pub struct PromptHistory {
    entries: Vec<String>,
    index: isize,
    saved_draft: String,
    edited: bool,
}

impl PromptHistory {
    pub fn new(entries: Vec<String>) -> Self {
        Self { entries, index: -1, saved_draft: String::new(), edited: false }
    }

    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    pub fn browsing(&self) -> bool {
        self.index != -1
    }

    pub fn reset(&mut self) {
        self.index = -1;
        self.saved_draft.clear();
        self.edited = false;
    }

    /// massCode `onInput`: clearing the field re-arms browsing; any edit
    /// while a recalled prompt is showing suspends it.
    pub fn on_input(&mut self, draft: &str) {
        if draft.is_empty() {
            self.reset();
        } else if self.index != -1 {
            self.edited = true;
        }
    }

    /// massCode `remember`: store the trimmed prompt unless empty or a
    /// consecutive duplicate, cap at the limit, and reset browsing.
    pub fn remember(&mut self, text: &str, limit: usize) {
        let prompt = text.trim();
        if limit > 0 && !prompt.is_empty() && self.entries.last().map(String::as_str) != Some(prompt) {
            self.entries.push(prompt.to_string());
            if self.entries.len() > limit {
                let overflow = self.entries.len() - limit;
                self.entries.drain(0..overflow);
            }
        }
        self.reset();
    }

    /// massCode `onKeydown`. Returns the replacement draft when the keypress
    /// browses history, or None when the key must pass through to the input.
    /// `has_selection` covers upstream's collapsed-selection requirement;
    /// `modifier` covers shift/alt/ctrl/meta and IME composition.
    pub fn navigate(&mut self, up: bool, draft: &str, cursor: usize, has_selection: bool, modifier: bool) -> Option<String> {
        if self.edited || modifier || has_selection {
            return None;
        }
        let before = &draft[..cursor.min(draft.len())];
        let after = &draft[cursor.min(draft.len())..];
        // multiline positions keep arrows for caret movement
        if if up { before.contains('\n') } else { after.contains('\n') } {
            return None;
        }
        if self.entries.is_empty() || (!up && self.index == -1) {
            return None;
        }
        if self.index == -1 {
            self.saved_draft = draft.to_string();
            self.index = self.entries.len() as isize;
        }
        let len = self.entries.len() as isize;
        self.index = (self.index + if up { -1 } else { 1 }).clamp(0, len);
        let value = if self.index == len {
            let draft_restore = self.saved_draft.clone();
            self.reset();
            draft_restore
        } else {
            self.entries[self.index as usize].clone()
        };
        Some(value)
    }
}
