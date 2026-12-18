//! GraphQL completion context analysis and candidate resolution, ported from
//! the behavior of codemirror-graphql as massCode v6.5.0 uses it: typing
//! inside a selection set offers the fields of the type at that document
//! path, filtered by the partial word under the caret.
//!
//! The document scan is deliberately tolerant: completion runs mid-keystroke
//! when the document is almost always invalid, so the scanner is a forgiving
//! brace tracker rather than a real parser. Simplifications: input object
//! literals inside arguments are not type-resolved, inline fragment type
//! conditions are transparent, and fragment spreads do not redirect context.

use crate::graphql_introspect::GraphqlSchemaIndex;

#[derive(Clone, Debug)]
pub struct CompletionCandidate {
    pub name: String,
    pub type_display: String,
    pub description: Option<String>,
    pub deprecated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Query,
    Mutation,
    Subscription,
}

#[derive(Clone, Debug)]
pub struct CompletionContext {
    /// field names from the operation root selection set down to the set
    /// enclosing the caret, empty at the root
    pub path: Vec<String>,
    /// the partial identifier under the caret (may be empty)
    pub partial: String,
    /// byte offset where the partial word starts — the replacement point
    pub word_start: usize,
    pub operation: Operation,
}

fn is_name_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

const KEYWORDS: &[&str] = &["query", "mutation", "subscription", "fragment", "on", "schema"];

/// scan `text` up to `caret` tracking selection-set frames; returns the field
/// path enclosing the caret plus the operation kind
fn scan_path(text: &str, caret: usize) -> (Vec<String>, Operation) {
    let bytes = text.as_bytes();
    let end = caret.min(bytes.len());
    let mut stack: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut paren_depth = 0usize;
    let mut operation = Operation::Query;
    let mut first_word = true;
    let mut i = 0usize;
    while i < end {
        let c = bytes[i] as char;
        // whitespace, commas and ignored tokens
        if c.is_whitespace() || c == ',' || c == '!' || c == '$' || c == '@' || c == '=' || c == ':' || c == '|' || c == '&' || c == '[' || c == ']' {
            i += 1;
            continue;
        }
        // comments run to end of line
        if c == '#' {
            while i < end && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // string literals, including block strings
        if c == '"' {
            if text[i..].starts_with("\"\"\"") {
                i += 3;
                while i + 2 < end && !text[i..].starts_with("\"\"\"") {
                    i += 1;
                }
                i = (i + 3).min(end);
            } else {
                i += 1;
                while i < end && bytes[i] != b'"' {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            continue;
        }
        // spread
        if c == '.' {
            while i < end && bytes[i] == b'.' {
                i += 1;
            }
            continue;
        }
        if c == '(' {
            paren_depth += 1;
            i += 1;
            continue;
        }
        if c == ')' {
            paren_depth = paren_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if paren_depth > 0 {
            // inside arguments: input object braces are not field frames, but
            // we must stay balanced so the closing paren is found
            i += 1;
            continue;
        }
        if c == '{' {
            stack.push(pending.take().unwrap_or_default());
            i += 1;
            continue;
        }
        if c == '}' {
            stack.pop();
            pending = None;
            i += 1;
            continue;
        }
        if is_name_start(c) {
            let start = i;
            while i < end && is_name_char(bytes[i] as char) {
                i += 1;
            }
            let name = &text[start..i];
            if first_word {
                first_word = false;
                operation = match name {
                    "mutation" => Operation::Mutation,
                    "subscription" => Operation::Subscription,
                    _ => Operation::Query,
                };
            }
            if !KEYWORDS.contains(&name) {
                pending = Some(name.to_string());
            }
            continue;
        }
        // digits, hyphens and anything else
        i += 1;
    }
    (stack.into_iter().filter(|frame| !frame.is_empty()).collect(), operation)
}

/// the partial identifier ending at the caret, and where it starts
fn partial_word(text: &str, caret: usize) -> (String, usize) {
    let bytes = text.as_bytes();
    let mut start = caret.min(bytes.len());
    while start > 0 && is_name_char(bytes[start - 1] as char) {
        start -= 1;
    }
    (text[start..caret.min(bytes.len())].to_string(), start)
}

/// analyze the completion context at `caret`; None when the caret is not
/// inside any selection set (completion has nothing to offer there)
pub fn analyze_context(text: &str, caret: usize) -> Option<CompletionContext> {
    let (path, operation) = scan_path(text, caret);
    let (partial, word_start) = partial_word(text, caret);
    // completion only makes sense inside braces; if the caret sits in the
    // operation header or outside the document entirely, scan_path still
    // reports frames only for braces enclosing it, so a non-empty partial or
    // any brace frame is evidence enough — but with neither, stay quiet
    if path.is_empty() && partial.is_empty() && !text[..caret.min(text.len())].contains('{') {
        return None;
    }
    Some(CompletionContext { path, partial, word_start, operation })
}

/// resolve the type at the context path and return its fields as candidates,
/// filtered case-insensitively by the partial word, upstream's ordering
/// (schema order, deprecated entries kept but marked)
pub fn complete(
    schema: &GraphqlSchemaIndex,
    text: &str,
    caret: usize,
) -> Option<(Vec<CompletionCandidate>, usize)> {
    let context = analyze_context(text, caret)?;
    let root_name = match context.operation {
        Operation::Query => schema.query_type.as_deref().unwrap_or("Query"),
        Operation::Mutation => schema.mutation_type.as_deref().unwrap_or("Mutation"),
        Operation::Subscription => schema.subscription_type.as_deref().unwrap_or("Subscription"),
    };
    let mut current = schema.type_named(root_name)?;
    for frame in &context.path {
        let field = current.fields.iter().find(|field| &field.name == frame)?;
        let type_ref = field.type_ref.as_ref()?;
        let named = type_ref.named_type()?;
        current = schema.type_named(named)?;
    }
    let partial_lower = context.partial.to_lowercase();
    let mut candidates: Vec<CompletionCandidate> = current
        .fields
        .iter()
        .filter(|field| !field.name.starts_with("__"))
        .filter(|field| {
            partial_lower.is_empty() || field.name.to_lowercase().starts_with(&partial_lower)
        })
        .map(|field| CompletionCandidate {
            name: field.name.clone(),
            type_display: field.type_ref.as_ref().map(|t| t.display()).unwrap_or_default(),
            description: field.description.clone(),
            deprecated: field.is_deprecated,
        })
        .collect();
    candidates.sort_by(|a, b| a.deprecated.cmp(&b.deprecated));
    Some((candidates, context.word_start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphql_introspect::{GraphqlField, GraphqlType, GraphqlTypeRef};

    fn schema() -> GraphqlSchemaIndex {
        let user_type = GraphqlType {
            kind: "OBJECT".into(),
            name: "User".into(),
            fields: vec![
                GraphqlField {
                    name: "id".into(),
                    type_ref: Some(GraphqlTypeRef { kind: "SCALAR".into(), name: Some("ID".into()), of_type: None }),
                    ..Default::default()
                },
                GraphqlField {
                    name: "email".into(),
                    type_ref: Some(GraphqlTypeRef { kind: "SCALAR".into(), name: Some("String".into()), of_type: None }),
                    ..Default::default()
                },
                GraphqlField {
                    name: "legacy".into(),
                    is_deprecated: true,
                    type_ref: Some(GraphqlTypeRef { kind: "SCALAR".into(), name: Some("String".into()), of_type: None }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let query_type = GraphqlType {
            kind: "OBJECT".into(),
            name: "Query".into(),
            fields: vec![
                GraphqlField {
                    name: "user".into(),
                    type_ref: Some(GraphqlTypeRef { kind: "OBJECT".into(), name: Some("User".into()), of_type: None }),
                    ..Default::default()
                },
                GraphqlField {
                    name: "users".into(),
                    type_ref: Some(GraphqlTypeRef {
                        kind: "LIST".into(),
                        name: None,
                        of_type: Some(Box::new(GraphqlTypeRef { kind: "OBJECT".into(), name: Some("User".into()), of_type: None })),
                    }),
                    ..Default::default()
                },
                GraphqlField {
                    name: "version".into(),
                    type_ref: Some(GraphqlTypeRef { kind: "SCALAR".into(), name: Some("String".into()), of_type: None }),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        GraphqlSchemaIndex {
            query_type: Some("Query".into()),
            types: vec![query_type, user_type],
            ..Default::default()
        }
    }

    #[test]
    fn root_fields_at_top_level_selection() {
        let text = "{ ";
        let (candidates, _) = complete(&schema(), text, text.len()).unwrap();
        let names: Vec<_> = candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["user", "users", "version"]);
    }

    #[test]
    fn nested_fields_resolve_through_named_types() {
        let text = "{ user { ";
        let (candidates, _) = complete(&schema(), text, text.len()).unwrap();
        let names: Vec<_> = candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["id", "email", "legacy"]);
    }

    #[test]
    fn list_wrapped_types_unwrap_to_the_inner_object() {
        let text = "{ users { ";
        let (candidates, _) = complete(&schema(), text, text.len()).unwrap();
        assert!(candidates.iter().any(|c| c.name == "email"));
    }

    #[test]
    fn partial_word_filters_by_prefix() {
        let text = "{ us";
        let (candidates, start) = complete(&schema(), text, text.len()).unwrap();
        let names: Vec<_> = candidates.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["user", "users"]);
        assert_eq!(start, 2);
    }

    #[test]
    fn sibling_fields_after_closing_brace_return_to_parent_context() {
        let text = "{ user { id } ";
        let (candidates, _) = complete(&schema(), text, text.len()).unwrap();
        assert!(candidates.iter().any(|c| c.name == "version"));
    }

    #[test]
    fn arguments_do_not_confuse_the_path() {
        let text = "{ user(id: \"x\", opt: {a: 1}) { ";
        let (candidates, _) = complete(&schema(), text, text.len()).unwrap();
        assert!(candidates.iter().any(|c| c.name == "email"));
    }

    #[test]
    fn mutation_root_uses_the_mutation_type() {
        let mut schema = schema();
        schema.mutation_type = Some("Mutation".into());
        schema.types.push(GraphqlType {
            kind: "OBJECT".into(),
            name: "Mutation".into(),
            fields: vec![GraphqlField {
                name: "createUser".into(),
                type_ref: Some(GraphqlTypeRef { kind: "OBJECT".into(), name: Some("User".into()), of_type: None }),
                ..Default::default()
            }],
            ..Default::default()
        });
        let text = "mutation { ";
        let (candidates, _) = complete(&schema, text, text.len()).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].name, "createUser");
    }

    #[test]
    fn deprecated_fields_sort_last() {
        let text = "{ user { ";
        let (candidates, _) = complete(&schema(), text, text.len()).unwrap();
        assert_eq!(candidates.last().unwrap().name, "legacy");
        assert!(candidates.last().unwrap().deprecated);
    }
}
