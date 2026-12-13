//! Line-level text diffing for the AI edit-review UI, mirroring the
//! unified per-hunk presentation massCode renders through CodeMirror's
//! MergeView: added/removed/unchanged rows with collapse-aware context.

/// One row of a unified line diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffLine {
    Added(String),
    Removed(String),
    Context(String),
}

/// Compute a unified line diff between two texts.
pub fn diff_lines(before: &str, after: &str) -> Vec<DiffLine> {
    let diff = similar::TextDiff::from_lines(before, after);
    let mut rows = Vec::new();
    for change in diff.iter_all_changes() {
        let text = change.value().trim_end_matches('\n').to_string();
        match change.tag() {
            similar::ChangeTag::Delete => rows.push(DiffLine::Removed(text)),
            similar::ChangeTag::Insert => rows.push(DiffLine::Added(text)),
            similar::ChangeTag::Equal => rows.push(DiffLine::Context(text)),
        }
    }
    rows
}

/// Collapse unchanged runs longer than `2 * context` rows into
/// `(leading rows, hidden count, trailing rows)` markers, mirroring
/// MergeView's collapsed unchanged regions with a small context margin.
/// Returns `(visible rows, Vec of (row index in visible output, hidden count))`.
pub fn collapse_context(rows: &[DiffLine], context: usize) -> (Vec<DiffLine>, Vec<(usize, usize)>) {
    let mut visible = Vec::new();
    let mut collapses: Vec<(usize, usize)> = Vec::new();
    let mut index = 0;
    while index < rows.len() {
        if matches!(rows[index], DiffLine::Context(_)) {
            let start = index;
            while index < rows.len() && matches!(rows[index], DiffLine::Context(_)) {
                index += 1;
            }
            let run = index - start;
            if run > context * 2 + 1 {
                for row in &rows[start..start + context] {
                    visible.push(row.clone());
                }
                let hidden = run - context * 2;
                collapses.push((visible.len(), hidden));
                for row in &rows[index - context..index] {
                    visible.push(row.clone());
                }
            } else {
                for row in &rows[start..index] {
                    visible.push(row.clone());
                }
            }
        } else {
            visible.push(rows[index].clone());
            index += 1;
        }
    }
    (visible, collapses)
}
