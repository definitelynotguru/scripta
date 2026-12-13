//! Verbatim port of massCode's JSON diff engine: jsondiffpatch delta
//! computation (with upstream's `detectMove: false` configuration) plus the
//! `useJsonDiff` tree builder. Strings compare atomically rather than with
//! jsondiffpatch's long-text diff-match-patch encoding because the tree
//! viewer renders raw leaf values either way, so the rendered output is
//! identical.

use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeType {
    Added,
    Removed,
    Modified,
    Unchanged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeType {
    Object,
    Array,
    Value,
}

#[derive(Clone, Debug)]
pub struct DiffNode {
    pub key: String,
    pub path: String,
    pub node_type: NodeType,
    pub change_type: ChangeType,
    pub left_value: Option<Value>,
    pub right_value: Option<Value>,
    pub children: Vec<DiffNode>,
    pub has_visible_descendant: bool,
}

/// jsondiffpatch delta tree. Leaf arrays in the JS encoding map to these
/// variants: `[v]` → `Added`, `[l, r]` → `Modified`, `[l, 0, 0]` → `Removed`.
#[derive(Clone, Debug)]
enum Delta {
    Added(Value),
    Modified(Value, Value),
    Removed(Value),
    Object(Vec<(String, Delta)>),
    Array {
        /// Numeric-keyed entries (additions, modifications, nested diffs),
        /// keyed by right-side index.
        entries: Vec<(usize, Delta)>,
        /// `_`-prefixed removals keyed by left-side index.
        removals: Vec<(usize, Value)>,
    },
}

fn strict_equal(left: &Value, right: &Value) -> bool {
    // JS strict equality for JSON values: primitives compare by value,
    // objects/arrays only by reference, which never holds between two
    // separately parsed trees.
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        _ => false,
    }
}

fn is_object_like(value: &Value) -> bool {
    matches!(value, Value::Object(_) | Value::Array(_))
}

struct MatchContext {
    match_by_position: bool,
}

/// Port of jsondiffpatch's `matchItems`: primitives match by strict equality
/// anywhere; objects never share references in parsed JSON, so they can only
/// match positionally when `matchByPosition` is set.
fn match_items(
    array1: &[Value],
    array2: &[Value],
    index1: usize,
    index2: usize,
    context: &MatchContext,
) -> bool {
    let value1 = &array1[index1];
    let value2 = &array2[index2];
    if strict_equal(value1, value2) {
        return true;
    }
    if !is_object_like(value1) || !is_object_like(value2) {
        return false;
    }
    context.match_by_position && index1 == index2
}

fn arrays_have_match_by_ref(array1: &[Value], array2: &[Value]) -> bool {
    for (index1, val1) in array1.iter().enumerate() {
        for (index2, val2) in array2.iter().enumerate() {
            if index1 != index2 && strict_equal(val1, val2) {
                return true;
            }
        }
    }
    false
}

struct Lcs {
    indices1: Vec<usize>,
    indices2: Vec<usize>,
}

/// Standard dynamic-programming LCS with jsondiffpatch's backtrack tie-break:
/// when lengths are equal it prefers advancing index1 (dropping from array1).
fn lcs_get(array1: &[Value], array2: &[Value], context: &MatchContext) -> Lcs {
    let len1 = array1.len();
    let len2 = array2.len();
    let mut matrix = vec![vec![0usize; len2 + 1]; len1 + 1];
    for x in 1..=len1 {
        for y in 1..=len2 {
            if match_items(array1, array2, x - 1, y - 1, context) {
                matrix[x][y] = matrix[x - 1][y - 1] + 1;
            } else {
                matrix[x][y] = matrix[x - 1][y].max(matrix[x][y - 1]);
            }
        }
    }
    let mut indices1 = Vec::new();
    let mut indices2 = Vec::new();
    let mut index1 = len1;
    let mut index2 = len2;
    while index1 != 0 && index2 != 0 {
        if match_items(array1, array2, index1 - 1, index2 - 1, context) {
            indices1.insert(0, index1 - 1);
            indices2.insert(0, index2 - 1);
            index1 -= 1;
            index2 -= 1;
        } else if matrix[index1][index2 - 1] > matrix[index1 - 1][index2] {
            index2 -= 1;
        } else {
            index1 -= 1;
        }
    }
    Lcs {
        indices1,
        indices2,
    }
}

fn diff_values(left: &Value, right: &Value) -> Option<Delta> {
    match (left, right) {
        (Value::Object(left), Value::Object(right)) => {
            let mut entries = Vec::new();
            for (key, left_value) in left {
                match right.get(key) {
                    None => entries.push((key.clone(), Delta::Removed(left_value.clone()))),
                    Some(right_value) => {
                        if let Some(child) = diff_values(left_value, right_value) {
                            entries.push((key.clone(), child));
                        }
                    }
                }
            }
            for (key, right_value) in right {
                if !left.contains_key(key) {
                    entries.push((key.clone(), Delta::Added(right_value.clone())));
                }
            }
            if entries.is_empty() {
                None
            } else {
                Some(Delta::Object(entries))
            }
        }
        (Value::Array(left), Value::Array(right)) => diff_arrays(left, right),
        _ => {
            if left == right {
                None
            } else {
                Some(Delta::Modified(left.clone(), right.clone()))
            }
        }
    }
}

fn diff_arrays(array1: &[Value], array2: &[Value]) -> Option<Delta> {
    let len1 = array1.len();
    let len2 = array2.len();
    // jsondiffpatch auto-defaults matchByPosition when no primitive matches
    // at a shifted position anywhere across the two arrays.
    let match_context = MatchContext {
        match_by_position: !arrays_have_match_by_ref(array1, array2),
    };
    let mut entries: Vec<(usize, Delta)> = Vec::new();
    let mut removals: Vec<(usize, Value)> = Vec::new();
    let mut common_head = 0usize;
    let mut common_tail = 0usize;
    // Separate common head; pair diffs keyed at the shared index.
    while common_head < len1
        && common_head < len2
        && match_items(array1, array2, common_head, common_head, &match_context)
    {
        if let Some(child) = diff_values(&array1[common_head], &array2[common_head]) {
            entries.push((common_head, child));
        }
        common_head += 1;
    }
    // Separate common tail; pair diffs keyed at the right index.
    let mut tail_entries: Vec<(usize, Delta)> = Vec::new();
    while common_tail + common_head < len1
        && common_tail + common_head < len2
        && match_items(
            array1,
            array2,
            len1 - 1 - common_tail,
            len2 - 1 - common_tail,
            &match_context,
        )
    {
        let index1 = len1 - 1 - common_tail;
        let index2 = len2 - 1 - common_tail;
        if let Some(child) = diff_values(&array1[index1], &array2[index2]) {
            tail_entries.push((index2, child));
        }
        common_tail += 1;
    }
    // jsondiffpatch special-cases trivially added/removed blocks before the
    // LCS; the general path below produces identical entries for those cases
    // (the untrimmed middle is empty on one side), so a single unified path
    // preserves the semantics exactly, including pair diffs accumulated in
    // the head and tail.
    let trimmed1 = &array1[common_head..len1 - common_tail];
    let trimmed2 = &array2[common_head..len2 - common_tail];
    let seq = lcs_get(trimmed1, trimmed2, &match_context);
    for index in common_head..(len1 - common_tail) {
        if !seq.indices1.contains(&(index - common_head)) {
            removals.push((index, array1[index].clone()));
        }
    }
    // detectMove is false in upstream's configuration: non-LCS right items
    // are plain additions.
    for index in common_head..(len2 - common_tail) {
        let position = seq.indices2.iter().position(|i| *i == index - common_head);
        match position {
            None => entries.push((index, Delta::Added(array2[index].clone()))),
            Some(position) => {
                let index1 = seq.indices1[position] + common_head;
                let index2 = seq.indices2[position] + common_head;
                if let Some(child) = diff_values(&array1[index1], &array2[index2]) {
                    entries.push((index2, child));
                }
            }
        }
    }
    entries.extend(tail_entries);
    if entries.is_empty() && removals.is_empty() {
        None
    } else {
        Some(Delta::Array { entries, removals })
    }
}

fn node_type_of(value: Option<&Value>) -> NodeType {
    match value {
        Some(Value::Array(_)) => NodeType::Array,
        Some(Value::Object(_)) => NodeType::Object,
        _ => NodeType::Value,
    }
}

fn child_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

fn index_path(parent: &str, index: usize) -> String {
    format!("{parent}[{index}]")
}

/// Port of upstream `buildSubtree`: every node in an added/removed subtree
/// carries the parent's change type, with values only on the differing side.
fn build_subtree(value: &Value, parent_path: &str, change_type: ChangeType) -> Vec<DiffNode> {
    match value {
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let path = index_path(parent_path, index);
                let node_type = node_type_of(Some(item));
                DiffNode {
                    key: index.to_string(),
                    path: path.clone(),
                    node_type,
                    change_type,
                    left_value: if change_type == ChangeType::Removed {
                        Some(item.clone())
                    } else {
                        None
                    },
                    right_value: if change_type == ChangeType::Added {
                        Some(item.clone())
                    } else {
                        None
                    },
                    children: if node_type == NodeType::Value {
                        Vec::new()
                    } else {
                        build_subtree(item, &path, change_type)
                    },
                    has_visible_descendant: false,
                }
            })
            .collect(),
        Value::Object(map) => map
            .iter()
            .map(|(key, item)| {
                let path = child_path(parent_path, key);
                let node_type = node_type_of(Some(item));
                DiffNode {
                    key: key.clone(),
                    path: path.clone(),
                    node_type,
                    change_type,
                    left_value: if change_type == ChangeType::Removed {
                        Some(item.clone())
                    } else {
                        None
                    },
                    right_value: if change_type == ChangeType::Added {
                        Some(item.clone())
                    } else {
                        None
                    },
                    children: if node_type == NodeType::Value {
                        Vec::new()
                    } else {
                        build_subtree(item, &path, change_type)
                    },
                    has_visible_descendant: false,
                }
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn leaf_delta(delta: &Delta) -> Option<(ChangeType, Option<Value>, Option<Value>)> {
    match delta {
        Delta::Added(value) => Some((ChangeType::Added, None, Some(value.clone()))),
        Delta::Modified(left, right) => Some((
            ChangeType::Modified,
            Some(left.clone()),
            Some(right.clone()),
        )),
        Delta::Removed(value) => Some((ChangeType::Removed, Some(value.clone()), None)),
        _ => None,
    }
}

fn build_primitive_node(
    left: Option<&Value>,
    right: Option<&Value>,
    delta: Option<&Delta>,
    parent_path: &str,
) -> Vec<DiffNode> {
    let path = if parent_path.is_empty() {
        "$".to_string()
    } else {
        parent_path.to_string()
    };
    let mut change_type = ChangeType::Unchanged;
    let mut left_value = left.cloned();
    let mut right_value = right.cloned();
    if let Some(delta) = delta
        && let Some((kind, dl, dr)) = leaf_delta(delta)
    {
        change_type = kind;
        left_value = dl;
        right_value = dr;
    }
    vec![DiffNode {
        key: "value".into(),
        path,
        node_type: NodeType::Value,
        change_type,
        left_value,
        right_value,
        children: Vec::new(),
        has_visible_descendant: false,
    }]
}

fn build_tree(
    left: Option<&Value>,
    right: Option<&Value>,
    delta: Option<&Delta>,
    parent_path: &str,
) -> Vec<DiffNode> {
    if delta.is_none() {
        // No differences at this level: everything is unchanged.
        let source = left.or(right);
        return match source {
            Some(Value::Array(items)) => items
                .iter()
                .enumerate()
                .map(|(index, item)| {
                    let path = index_path(parent_path, index);
                    let node_type = node_type_of(Some(item));
                    DiffNode {
                        key: index.to_string(),
                        path: path.clone(),
                        node_type,
                        change_type: ChangeType::Unchanged,
                        left_value: Some(item.clone()),
                        right_value: Some(item.clone()),
                        children: if node_type == NodeType::Value {
                            Vec::new()
                        } else {
                            build_tree(Some(item), Some(item), None, &path)
                        },
                        has_visible_descendant: false,
                    }
                })
                .collect(),
            Some(Value::Object(map)) => map
                .iter()
                .map(|(key, item)| {
                    let path = child_path(parent_path, key);
                    let node_type = node_type_of(Some(item));
                    DiffNode {
                        key: key.clone(),
                        path: path.clone(),
                        node_type,
                        change_type: ChangeType::Unchanged,
                        left_value: Some(item.clone()),
                        right_value: Some(item.clone()),
                        children: if node_type == NodeType::Value {
                            Vec::new()
                        } else {
                            build_tree(Some(item), Some(item), None, &path)
                        },
                        has_visible_descendant: false,
                    }
                })
                .collect(),
            _ => {
                if left.is_some() || right.is_some() {
                    build_primitive_node(left, right, None, parent_path)
                } else {
                    Vec::new()
                }
            },
        };
    }
    let delta = delta.expect("checked above");
    if matches!(delta, Delta::Added(_) | Delta::Modified(_, _) | Delta::Removed(_)) {
        return build_primitive_node(left, right, Some(delta), parent_path);
    }
    match delta {
        Delta::Array { entries, removals } => {
            let left_array: &[Value] = match left {
                Some(Value::Array(items)) => items,
                _ => &[],
            };
            let right_array: &[Value] = match right {
                Some(Value::Array(items)) => items,
                _ => &[],
            };
            // indexes = union of left/right lengths and delta keys, sorted,
            // deduplicated — matching upstream's Set insertion then sort.
            let mut indexes: Vec<usize> = Vec::new();
            let mut push_index = |indexes: &mut Vec<usize>, index: usize| {
                if !indexes.contains(&index) {
                    indexes.push(index);
                }
            };
            for index in 0..left_array.len() {
                push_index(&mut indexes, index);
            }
            for index in 0..right_array.len() {
                push_index(&mut indexes, index);
            }
            for (index, _) in entries {
                push_index(&mut indexes, *index);
            }
            for (index, _) in removals {
                push_index(&mut indexes, *index);
            }
            indexes.sort_unstable();
            indexes
                .iter()
                .map(|&index| {
                    let key = index.to_string();
                    let path = index_path(parent_path, index);
                    let key_delta = entries.iter().find(|(i, _)| *i == index).map(|(_, d)| d);
                    let removed_delta = removals.iter().find(|(i, _)| *i == index);
                    let mut change_type = ChangeType::Unchanged;
                    let mut left_value = left_array.get(index).cloned();
                    let mut right_value = right_array.get(index).cloned();
                    let mut children: Vec<DiffNode> = Vec::new();
                    // Removal entries take precedence over same-index pair or
                    // addition entries, exactly as upstream's buildTree checks
                    // removedDelta first.
                    if let Some((_, value)) = removed_delta {
                        change_type = ChangeType::Removed;
                        left_value = Some(value.clone());
                        right_value = None;
                    } else if let Some(delta) = key_delta {
                        match leaf_delta(delta) {
                            Some((kind, dl, dr)) => {
                                change_type = kind;
                                left_value = dl;
                                right_value = dr;
                            }
                            None => change_type = ChangeType::Modified,
                        }
                    }
                    let node_type = node_type_of(left_value.as_ref().or(right_value.as_ref()));
                    if let Some(delta) = key_delta {
                        if leaf_delta(delta).is_none() {
                            children = build_tree(
                                left_array.get(index),
                                right_array.get(index),
                                Some(delta),
                                &path,
                            );
                        } else if matches!(change_type, ChangeType::Added | ChangeType::Removed)
                            && node_type != NodeType::Value
                        {
                            let source = if change_type == ChangeType::Added {
                                right_value.as_ref()
                            } else {
                                left_value.as_ref()
                            };
                            if let Some(source) = source {
                                children = build_subtree(source, &path, change_type);
                            }
                        }
                    } else if change_type == ChangeType::Unchanged && node_type != NodeType::Value {
                        children = build_tree(
                            left_array.get(index),
                            right_array.get(index),
                            None,
                            &path,
                        );
                    } else if matches!(change_type, ChangeType::Added | ChangeType::Removed)
                        && node_type != NodeType::Value
                    {
                        let source = if change_type == ChangeType::Added {
                            right_value.as_ref()
                        } else {
                            left_value.as_ref()
                        };
                        if let Some(source) = source {
                            children = build_subtree(source, &path, change_type);
                        }
                    }
                    DiffNode {
                        key,
                        path,
                        node_type,
                        change_type,
                        left_value,
                        right_value,
                        children,
                        has_visible_descendant: false,
                    }
                })
                .collect()
        }
        Delta::Object(delta_entries) => {
            let left_record = match left {
                Some(Value::Object(map)) => Some(map),
                _ => None,
            };
            let right_record = match right {
                Some(Value::Object(map)) => Some(map),
                _ => None,
            };
            // keys = left keys, then right keys, then delta keys, insertion
            // order deduplicated — matching upstream's Set semantics.
            let mut keys: Vec<String> = Vec::new();
            if let Some(map) = left_record {
                for key in map.keys() {
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                }
            }
            if let Some(map) = right_record {
                for key in map.keys() {
                    if !keys.contains(key) {
                        keys.push(key.clone());
                    }
                }
            }
            for (key, _) in delta_entries {
                if !keys.contains(key) {
                    keys.push(key.clone());
                }
            }
            keys.iter()
                .map(|key| {
                    let path = child_path(parent_path, key);
                    let key_delta = delta_entries.iter().find(|(k, _)| k == key).map(|(_, d)| d);
                    let mut change_type = ChangeType::Unchanged;
                    let mut left_value = left_record.and_then(|m| m.get(key)).cloned();
                    let mut right_value = right_record.and_then(|m| m.get(key)).cloned();
                    let mut children: Vec<DiffNode> = Vec::new();
                    if let Some(delta) = key_delta {
                        match leaf_delta(delta) {
                            Some((kind, dl, dr)) => {
                                change_type = kind;
                                left_value = dl;
                                right_value = dr;
                            }
                            None => change_type = ChangeType::Modified,
                        }
                    }
                    let node_type = node_type_of(left_value.as_ref().or(right_value.as_ref()));
                    if let Some(delta) = key_delta {
                        if leaf_delta(delta).is_none() {
                            children = build_tree(
                                left_record.and_then(|m| m.get(key)),
                                right_record.and_then(|m| m.get(key)),
                                Some(delta),
                                &path,
                            );
                        } else if matches!(change_type, ChangeType::Added | ChangeType::Removed)
                            && node_type != NodeType::Value
                        {
                            let source = if change_type == ChangeType::Added {
                                right_value.as_ref()
                            } else {
                                left_value.as_ref()
                            };
                            if let Some(source) = source {
                                children = build_subtree(source, &path, change_type);
                            }
                        }
                    } else if change_type == ChangeType::Unchanged && node_type != NodeType::Value {
                        children = build_tree(
                            left_record.and_then(|m| m.get(key)),
                            right_record.and_then(|m| m.get(key)),
                            None,
                            &path,
                        );
                    } else if matches!(change_type, ChangeType::Added | ChangeType::Removed)
                        && node_type != NodeType::Value
                    {
                        let source = if change_type == ChangeType::Added {
                            right_value.as_ref()
                        } else {
                            left_value.as_ref()
                        };
                        if let Some(source) = source {
                            children = build_subtree(source, &path, change_type);
                        }
                    }
                    DiffNode {
                        key: key.clone(),
                        path,
                        node_type,
                        change_type,
                        left_value,
                        right_value,
                        children,
                        has_visible_descendant: false,
                    }
                })
                .collect()
        }
        Delta::Added(_) | Delta::Modified(_, _) | Delta::Removed(_) => unreachable!(),
    }
}

/// Compute the visible diff tree for two JSON texts, mirroring upstream
/// `useJsonDiff`: empty or invalid input yields no tree.
pub fn diff_json_trees(left: &Value, right: &Value) -> Vec<DiffNode> {
    let delta = diff_values(left, right);
    build_tree(Some(left), Some(right), delta.as_ref(), "")
}

/// Port of upstream `filterNodes`: with no active filter every node stays
/// visible; with any filter active, non-matching nodes survive only when a
/// descendant matches, and force-expansion flows through
/// `has_visible_descendant`.
pub fn filter_nodes(
    nodes: &[DiffNode],
    added: bool,
    removed: bool,
    modified: bool,
) -> Vec<DiffNode> {
    let has_active = added || removed || modified;
    if !has_active {
        return nodes
            .iter()
            .cloned()
            .map(|mut node| {
                node.has_visible_descendant = false;
                node
            })
            .collect();
    }
    let matches = |node: &DiffNode| -> bool {
        (node.change_type == ChangeType::Added && added)
            || (node.change_type == ChangeType::Removed && removed)
            || (node.change_type == ChangeType::Modified && modified)
    };
    let mut output = Vec::new();
    for node in nodes {
        let filtered_children = filter_nodes(&node.children, added, removed, modified);
        let node_matches = matches(node);
        let has_visible_descendant = !filtered_children.is_empty();
        if !node_matches && !has_visible_descendant {
            continue;
        }
        let mut node = node.clone();
        node.children = filtered_children;
        node.has_visible_descendant = has_visible_descendant;
        output.push(node);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn find<'a>(nodes: &'a [DiffNode], key: &str) -> &'a DiffNode {
        nodes
            .iter()
            .find(|n| n.key == key)
            .unwrap_or_else(|| panic!("missing node {key}"))
    }

    #[test]
    fn object_added_removed_modified() {
        let left = json!({"a": 1, "b": 2, "c": {"x": 1}});
        let right = json!({"a": 1, "b": 3, "d": 4});
        let tree = diff_json_trees(&left, &right);
        assert_eq!(find(&tree, "a").change_type, ChangeType::Unchanged);
        let b = find(&tree, "b");
        assert_eq!(b.change_type, ChangeType::Modified);
        assert_eq!(b.left_value, Some(json!(2)));
        assert_eq!(b.right_value, Some(json!(3)));
        assert_eq!(find(&tree, "c").change_type, ChangeType::Removed);
        assert_eq!(find(&tree, "d").change_type, ChangeType::Added);
    }

    #[test]
    fn added_object_builds_subtree() {
        let left = json!({});
        let right = json!({"obj": {"nested": [1, 2]}});
        let tree = diff_json_trees(&left, &right);
        let obj = find(&tree, "obj");
        assert_eq!(obj.change_type, ChangeType::Added);
        assert_eq!(obj.children.len(), 1);
        let nested = &obj.children[0];
        assert_eq!(nested.key, "nested");
        assert_eq!(nested.change_type, ChangeType::Added);
        assert_eq!(nested.children.len(), 2);
        assert!(nested.children.iter().all(|c| c.change_type == ChangeType::Added));
    }

    #[test]
    fn array_primitive_insert_shifts_with_lcs() {
        // left [a, b], right [x, a, b]: x added at index 0, a/b pair at
        // right indexes 1 and 2 — jsondiffpatch LCS behavior.
        let left = json!(["a", "b"]);
        let right = json!(["x", "a", "b"]);
        let tree = diff_json_trees(&left, &right);
        let zero = find(&tree, "0");
        assert_eq!(zero.change_type, ChangeType::Added);
        assert_eq!(zero.right_value, Some(json!("x")));
        assert_eq!(find(&tree, "1").change_type, ChangeType::Unchanged);
        assert_eq!(find(&tree, "2").change_type, ChangeType::Unchanged);
    }

    #[test]
    fn array_removal_uses_left_index_key() {
        let left = json!(["a", "b", "c"]);
        let right = json!(["a", "c"]);
        let tree = diff_json_trees(&left, &right);
        // Removal of b is recorded at left index 1 and takes precedence over
        // the paired c at right index 1 — upstream's exact precedence.
        let one = find(&tree, "1");
        assert_eq!(one.change_type, ChangeType::Removed);
        assert_eq!(one.left_value, Some(json!("b")));
    }

    #[test]
    fn array_objects_match_positionally() {
        let left = json!([{"id": 1}, {"id": 2}]);
        let right = json!([{"id": 1}, {"id": 3}]);
        let tree = diff_json_trees(&left, &right);
        assert_eq!(find(&tree, "0").change_type, ChangeType::Unchanged);
        let one = find(&tree, "1");
        assert_eq!(one.change_type, ChangeType::Modified);
        let id = find(&one.children, "id");
        assert_eq!(id.change_type, ChangeType::Modified);
        assert_eq!(id.left_value, Some(json!(2)));
        assert_eq!(id.right_value, Some(json!(3)));
    }

    #[test]
    fn identical_trees_mark_all_unchanged() {
        let value = json!({"a": [1, {"b": 2}], "c": "x"});
        let tree = diff_json_trees(&value, &value);
        assert!(tree.iter().all(|n| n.change_type == ChangeType::Unchanged));
        let a = find(&tree, "a");
        assert_eq!(a.children.len(), 2);
    }

    #[test]
    fn filters_keep_ancestors_of_matches() {
        let left = json!({"wrap": {"deep": 1}, "same": 0});
        let right = json!({"wrap": {"deep": 2}, "same": 0});
        let tree = diff_json_trees(&left, &right);
        let filtered = filter_nodes(&tree, false, false, true);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].key, "wrap");
        assert!(filtered[0].has_visible_descendant);
        assert_eq!(filtered[0].children.len(), 1);
        assert_eq!(filtered[0].children[0].key, "deep");
        // No active filter: everything visible, nothing force-expanded.
        let unfiltered = filter_nodes(&tree, false, false, false);
        assert_eq!(unfiltered.len(), 2);
        assert!(!unfiltered[0].has_visible_descendant);
    }

    #[test]
    fn primitive_root_modified() {
        let tree = diff_json_trees(&json!(1), &json!(2));
        assert_eq!(tree.len(), 1);
        assert_eq!(tree[0].change_type, ChangeType::Modified);
        assert_eq!(tree[0].path, "$");
    }
}
