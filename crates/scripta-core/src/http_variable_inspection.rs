//! massCode `variableInspection.ts` verbatim port: layer-ordered variable
//! resolution inspection for the HTTP variables inspector panel.

use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VariableScope {
    Collection,
    Folder,
    Environment,
    Session,
}

impl VariableScope {
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Collection => "collection",
            Self::Folder => "folder",
            Self::Environment => "environment",
            Self::Session => "session",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableSource {
    pub scope: VariableScope,
    pub label: String,
    pub folder_id: Option<u64>,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VariableLayer {
    pub scope: VariableScope,
    pub label: String,
    pub folder_id: Option<u64>,
    pub values: BTreeMap<String, String>,
}

impl Default for VariableScope {
    fn default() -> Self {
        Self::Folder
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InspectedVariable {
    pub name: String,
    pub current: Option<VariableSource>,
    pub overridden: Vec<VariableSource>,
    pub used: bool,
}

/// upstream inspectVariables: sources are keyed per variable with later layers
/// unshifted in front, so after the root→leaf + environment + session layer order
/// the current value is the most specific scope (session > environment > leaf >
/// root). Variables referenced by the request but defined nowhere still appear,
/// valueless. Sorted: valued first, then name.
#[must_use]
pub fn inspect_variables(layers: &[VariableLayer], used: &[String]) -> Vec<InspectedVariable> {
    let mut sources: BTreeMap<String, Vec<VariableSource>> = BTreeMap::new();
    for layer in layers {
        for (name, value) in &layer.values {
            let list = sources.entry(name.clone()).or_default();
            list.insert(
                0,
                VariableSource {
                    scope: layer.scope.clone(),
                    label: layer.label.clone(),
                    folder_id: layer.folder_id,
                    value: value.clone(),
                },
            );
        }
    }
    for name in used {
        sources.entry(name.clone()).or_default();
    }
    let mut result: Vec<InspectedVariable> = sources
        .into_iter()
        .map(|(name, values)| {
            let mut values = values.into_iter();
            let current = values.next();
            InspectedVariable {
                used: used.iter().any(|item| item == &name),
                name,
                current,
                overridden: values.collect(),
            }
        })
        .collect();
    result.sort_by(|a, b| {
        (b.current.is_some() as u8)
            .cmp(&(a.current.is_some() as u8))
            .then_with(|| a.name.cmp(&b.name))
    });
    result
}

/// upstream referencedVariables: unique `{{name}}` references across the
/// interpolated inputs, allowing whitespace inside the braces and `.`/`-` in names.
#[must_use]
pub fn referenced_variables(values: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        let bytes = value.as_bytes();
        let mut index = 0;
        while index + 1 < bytes.len() {
            if bytes[index] == b'{' && bytes[index + 1] == b'{' {
                let mut end = index + 2;
                while end + 1 < bytes.len() && !(bytes[end] == b'}' && bytes[end + 1] == b'}') {
                    end += 1;
                }
                if end + 1 < bytes.len() {
                    let inner = value[index + 2..end].trim();
                    if !inner.is_empty()
                        && inner
                            .chars()
                            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' || ch == '-')
                        && !out.iter().any(|item| item == inner)
                    {
                        out.push(inner.to_string());
                    }
                    index = end + 2;
                    continue;
                }
                break;
            }
            index += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(scope: VariableScope, label: &str, entries: &[(&str, &str)]) -> VariableLayer {
        VariableLayer {
            scope,
            label: label.into(),
            folder_id: None,
            values: entries
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        }
    }

    #[test]
    fn most_specific_scope_wins() {
        // layers arrive root → leaf, then environment, then session
        let layers = vec![
            layer(VariableScope::Collection, "Root", &[("host", "root.example.com")]),
            layer(VariableScope::Folder, "Nested", &[("host", "nested.example.com")]),
            layer(VariableScope::Environment, "Prod", &[("host", "prod.example.com")]),
            layer(VariableScope::Session, "Session", &[("host", "session.example.com")]),
        ];
        let inspected = inspect_variables(&layers, &[]);
        let host = inspected.iter().find(|row| row.name == "host").unwrap();
        assert_eq!(host.current.as_ref().unwrap().value, "session.example.com");
        assert_eq!(host.overridden.len(), 3);
        assert_eq!(host.overridden[0].value, "prod.example.com");
        assert_eq!(host.overridden[1].value, "nested.example.com");
        assert_eq!(host.overridden[2].value, "root.example.com");
    }

    #[test]
    fn used_but_undefined_variables_appear_valueless() {
        let inspected = inspect_variables(&[], &["missing".to_string()]);
        assert_eq!(inspected.len(), 1);
        assert!(inspected[0].current.is_none());
        assert!(inspected[0].used);
    }

    #[test]
    fn sorting_puts_valued_first_then_names() {
        let layers = vec![layer(
            VariableScope::Environment,
            "Env",
            &[("beta", "1"), ("alpha", "2")],
        )];
        let inspected = inspect_variables(&layers, &["missing".to_string()]);
        let names: Vec<&str> = inspected.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["alpha", "beta", "missing"]);
    }

    #[test]
    fn referenced_variables_matches_upstream_regex() {
        let used = referenced_variables(&[
            "https://{{host}}/api/{{ version }}/x",
            "token {{token}} and {{token}} again",
            "{{weird",
            "not a var {}",
            "{{api-key}} {{api.key}}",
        ]);
        assert_eq!(used, vec!["host", "version", "token", "api-key", "api.key"]);
    }
}
