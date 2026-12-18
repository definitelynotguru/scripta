//! GraphQL document parsing and schema validation, mirroring upstream's
//! `validateGraphqlQueryWithSchema` (graphql-js parse + validate) for the
//! rules that cover the overwhelming majority of authoring mistakes:
//! syntax errors, unknown fields on types, unknown type names, unknown and
//! missing-required arguments, undefined/unused variables, and unknown
//! fragment spreads. Message strings follow graphql-js formats so users
//! moving from massCode see familiar diagnostics. Documented deviations
//! from full spec validation: fragment cycle detection, overlapping field
//! merging, variable-type compatibility at call sites, directive validation,
//! and input-object value coercion are not implemented.

use crate::graphql_introspect::GraphqlSchemaIndex;

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Variable(String),
    Int,
    Float,
    Str,
    Bool,
    Null,
    Enum,
    List,
    Object,
}

#[derive(Clone, Debug)]
struct FieldNode {
    name: String,
    arguments: Vec<(String, Value)>,
    selection_set: Vec<Selection>,
}

#[derive(Clone, Debug)]
enum Selection {
    Field(FieldNode),
    FragmentSpread(String),
    InlineFragment {
        type_condition: Option<String>,
        selection_set: Vec<Selection>,
    },
}

#[derive(Clone, Debug)]
struct OperationNode {
    kind: &'static str,
    name: Option<String>,
    variable_defs: Vec<(String, String)>,
    selection_set: Vec<Selection>,
}

#[derive(Clone, Debug)]
struct FragmentNode {
    name: String,
    type_condition: String,
    selection_set: Vec<Selection>,
}

struct Document {
    operations: Vec<OperationNode>,
    fragments: Vec<FragmentNode>,
}

struct Parser<'a> {
    text: &'a [u8],
    pos: usize,
}

fn is_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}
fn is_name_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

impl<'a> Parser<'a> {
    fn new(text: &'a str) -> Self {
        Parser { text: text.as_bytes(), pos: 0 }
    }

    fn error(&self, message: &str) -> String {
        // graphql-js positions are 1-based line/column; the message text
        // matters more than the position for upstream parity since upstream
        // displays the raw error string
        format!("Syntax Error: {message}")
    }

    fn skip_insignificant(&mut self) {
        loop {
            while self.pos < self.text.len()
                && matches!(self.text[self.pos], b' ' | b'\t' | b'\n' | b'\r' | b',')
            {
                // commas are insignificant tokens in the GraphQL grammar
                self.pos += 1;
            }
            if self.pos < self.text.len() && self.text[self.pos] == b'#' {
                while self.pos < self.text.len() && self.text[self.pos] != b'\n' {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_insignificant();
        self.text.get(self.pos).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), String> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.error(&format!("Expected {:?}, found {}.",
                byte as char,
                self.text.get(self.pos).map(|b| format!("{:?}", *b as char)).unwrap_or_else(|| "<EOF>".into()))))
        }
    }

    fn at_end(&mut self) -> bool {
        self.peek().is_none()
    }

    fn name(&mut self) -> Result<String, String> {
        self.skip_insignificant();
        if self.pos >= self.text.len() || !is_name_start(self.text[self.pos]) {
            return Err(self.error("Expected Name, found <EOF>."));
        }
        let start = self.pos;
        self.pos += 1;
        while self.pos < self.text.len() && is_name_char(self.text[self.pos]) {
            self.pos += 1;
        }
        Ok(std::str::from_utf8(&self.text[start..self.pos]).unwrap_or_default().to_string())
    }

    fn keyword(&mut self, word: &str) -> bool {
        self.skip_insignificant();
        let end = self.pos + word.len();
        if end <= self.text.len()
            && &self.text[self.pos..end] == word.as_bytes()
            && self.text.get(end).map_or(true, |b| !is_name_char(*b))
        {
            self.pos = end;
            true
        } else {
            false
        }
    }

    fn parse_document(&mut self) -> Result<Document, String> {
        let mut operations = Vec::new();
        let mut fragments = Vec::new();
        if self.at_end() {
            return Err(self.error("Expected Name, found <EOF>."));
        }
        while !self.at_end() {
            if self.peek() == Some(b'{') {
                operations.push(OperationNode {
                    kind: "query",
                    name: None,
                    variable_defs: Vec::new(),
                    selection_set: self.selection_set()?,
                });
            } else if self.keyword("fragment") {
                let name = self.name()?;
                if name == "on" {
                    return Err(self.error("Expected Name, found Name \"on\"."));
                }
                if !self.keyword("on") {
                    return Err(self.error("Expected \"on\"."));
                }
                let type_condition = self.name()?;
                self.directives()?;
                let selection_set = self.selection_set()?;
                fragments.push(FragmentNode { name, type_condition, selection_set });
            } else if self.peek_is_name() {
                let keyword = self.name()?;
                let kind = match keyword.as_str() {
                    "query" => "query",
                    "mutation" => "mutation",
                    "subscription" => "subscription",
                    _ => return Err(self.error(&format!("Unexpected Name \"{keyword}\"."))),
                };
                let name = if self.peek_is_name() { Some(self.name()?) } else { None };
                let variable_defs = self.variable_defs()?;
                self.directives()?;
                let selection_set = self.selection_set()?;
                operations.push(OperationNode { kind, name, variable_defs, selection_set });
            } else {
                return Err(self.error("Unexpected character."));
            }
        }
        Ok(Document { operations, fragments })
    }

    fn peek_is_name(&mut self) -> bool {
        matches!(self.peek(), Some(b) if is_name_start(b))
    }

    fn variable_defs(&mut self) -> Result<Vec<(String, String)>, String> {
        let mut defs = Vec::new();
        if self.peek() != Some(b'(') {
            return Ok(defs);
        }
        self.pos += 1;
        while self.peek() != Some(b')') {
            if self.at_end() {
                return Err(self.error("Expected Name, found <EOF>."));
            }
            self.expect(b'$')?;
            let name = self.name()?;
            self.expect(b':')?;
            let ty = self.type_ref_string()?;
            // default value: parsed and discarded
            if self.peek() == Some(b'=') {
                self.pos += 1;
                self.value()?;
            }
            self.directives()?;
            defs.push((name, ty));
        }
        self.expect(b')')?;
        Ok(defs)
    }

    fn type_ref_string(&mut self) -> Result<String, String> {
        let mut out = String::new();
        if self.peek() == Some(b'[') {
            self.pos += 1;
            out.push('[');
            out.push_str(&self.type_ref_string()?);
            self.expect(b']')?;
            out.push(']');
        } else {
            out.push_str(&self.name()?);
        }
        if self.peek() == Some(b'!') {
            self.pos += 1;
            out.push('!');
        }
        Ok(out)
    }

    fn directives(&mut self) -> Result<(), String> {
        while self.peek() == Some(b'@') {
            self.pos += 1;
            self.name()?;
            self.arguments()?;
        }
        Ok(())
    }

    fn selection_set(&mut self) -> Result<Vec<Selection>, String> {
        self.expect(b'{')?;
        let mut selections = Vec::new();
        while self.peek() != Some(b'}') {
            if self.at_end() {
                return Err(self.error("Expected Name, found <EOF>."));
            }
            selections.push(self.selection()?);
        }
        self.expect(b'}')?;
        if selections.is_empty() {
            return Err(self.error("Expected Name, found \"}\"."));
        }
        Ok(selections)
    }

    fn selection(&mut self) -> Result<Selection, String> {
        if self.peek() == Some(b'.') {
            self.expect(b'.')?;
            self.expect(b'.')?;
            self.expect(b'.')?;
            if self.keyword("on") {
                let type_condition = Some(self.name()?);
                self.directives()?;
                let selection_set = self.selection_set()?;
                return Ok(Selection::InlineFragment { type_condition, selection_set });
            }
            if self.peek() == Some(b'{') || self.peek() == Some(b'@') {
                self.directives()?;
                let selection_set = self.selection_set()?;
                return Ok(Selection::InlineFragment { type_condition: None, selection_set });
            }
            let name = self.name()?;
            self.directives()?;
            return Ok(Selection::FragmentSpread(name));
        }
        let mut name = self.name()?;
        // alias
        if self.peek() == Some(b':') {
            self.pos += 1;
            name = self.name()?;
        }
        let arguments = self.arguments()?;
        self.directives()?;
        let selection_set = if self.peek() == Some(b'{') {
            self.selection_set()?
        } else {
            Vec::new()
        };
        Ok(Selection::Field(FieldNode { name, arguments, selection_set }))
    }

    fn arguments(&mut self) -> Result<Vec<(String, Value)>, String> {
        let mut args = Vec::new();
        if self.peek() != Some(b'(') {
            return Ok(args);
        }
        self.pos += 1;
        while self.peek() != Some(b')') {
            if self.at_end() {
                return Err(self.error("Expected Name, found <EOF>."));
            }
            let name = self.name()?;
            self.expect(b':')?;
            let value = self.value()?;
            args.push((name, value));
        }
        self.expect(b')')?;
        Ok(args)
    }

    fn value(&mut self) -> Result<Value, String> {
        self.skip_insignificant();
        match self.peek() {
            Some(b'$') => {
                self.pos += 1;
                Ok(Value::Variable(self.name()?))
            }
            Some(b'[') => {
                self.pos += 1;
                while self.peek() != Some(b']') {
                    if self.at_end() {
                        return Err(self.error("Expected value, found <EOF>."));
                    }
                    self.value()?;
                }
                self.expect(b']')?;
                Ok(Value::List)
            }
            Some(b'{') => {
                self.pos += 1;
                while self.peek() != Some(b'}') {
                    if self.at_end() {
                        return Err(self.error("Expected Name, found <EOF>."));
                    }
                    self.name()?;
                    self.expect(b':')?;
                    self.value()?;
                }
                self.expect(b'}')?;
                Ok(Value::Object)
            }
            Some(b'"') => {
                self.string()?;
                Ok(Value::Str)
            }
            Some(b) if b == b'-' || b.is_ascii_digit() => {
                self.number()?;
                Ok(Value::Int)
            }
            Some(b) if is_name_start(b) => {
                let word = self.name()?;
                Ok(match word.as_str() {
                    "true" | "false" => Value::Bool,
                    "null" => Value::Null,
                    _ => Value::Enum,
                })
            }
            other => Err(self.error(&format!("Unexpected character in value: {:?}.", other.map(|b| b as char)))),
        }
    }

    fn number(&mut self) -> Result<(), String> {
        self.skip_insignificant();
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let start = self.pos;
        while self.pos < self.text.len() && matches!(self.text[self.pos], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
            self.pos += 1;
        }
        if self.pos == start {
            return Err(self.error("Expected number."));
        }
        Ok(())
    }

    fn string(&mut self) -> Result<(), String> {
        self.skip_insignificant();
        // block strings
        if self.text.len() >= self.pos + 3 && &self.text[self.pos..self.pos + 3] == b"\"\"\"" {
            self.pos += 3;
            while self.pos + 3 <= self.text.len() && &self.text[self.pos..self.pos + 3] != b"\"\"\"" {
                self.pos += 1;
            }
            if self.pos + 3 > self.text.len() {
                return Err(self.error("Unterminated string."));
            }
            self.pos += 3;
            return Ok(());
        }
        self.expect(b'"')?;
        while self.pos < self.text.len() && self.text[self.pos] != b'"' {
            if self.text[self.pos] == b'\\' {
                self.pos += 1;
            }
            if self.text[self.pos] == b'\n' {
                return Err(self.error("Unterminated string."));
            }
            self.pos += 1;
        }
        if self.pos >= self.text.len() {
            return Err(self.error("Unterminated string."));
        }
        self.pos += 1;
        Ok(())
    }
}

fn type_ref_named(ref_str: &str) -> &str {
    ref_str.trim_end_matches('!').trim_start_matches('[').trim_end_matches(']').trim_end_matches('!')
}

/// upstream `validateGraphqlQueryWithSchema`: parse, validate against the
/// schema, deduplicate. A parse failure returns the syntax error alone.
pub fn validate_graphql_query_with_schema(query: &str, schema: &GraphqlSchemaIndex) -> Vec<String> {
    if !query.trim().is_empty() {
        let mut parser = Parser::new(query);
        let document = match parser.parse_document() {
            Ok(document) => document,
            Err(error) => return vec![error],
        };
        let mut errors = Vec::new();
        validate_document(&document, schema, &mut errors);
        dedup(errors)
    } else {
        Vec::new()
    }
}

fn dedup(errors: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    errors.into_iter().filter(|e| seen.insert(e.clone())).collect()
}

fn validate_document(document: &Document, schema: &GraphqlSchemaIndex, errors: &mut Vec<String>) {
    let fragment_names: std::collections::HashSet<&str> =
        document.fragments.iter().map(|f| f.name.as_str()).collect();

    for operation in &document.operations {
        let root_name = match operation.kind {
            "mutation" => schema.mutation_type.as_deref().or(Some("Mutation")),
            "subscription" => schema.subscription_type.as_deref().or(Some("Subscription")),
            _ => schema.query_type.as_deref().or(Some("Query")),
        };
        if let Some(root_name) = root_name {
            validate_selection_set(
                &operation.selection_set,
                root_name,
                schema,
                document,
                &fragment_names,
                errors,
                0,
            );
        }
        // variable usage: declared but unused, used but undefined
        let mut used = Vec::new();
        collect_variable_uses(&operation.selection_set, &mut used);
        let op_name = operation.name.as_deref().unwrap_or("");
        let display = if op_name.is_empty() { "anonymous".to_string() } else { format!("\"{op_name}\"") };
        for (name, ty) in &operation.variable_defs {
            if !used.contains(name) {
                errors.push(format!(
                    "Variable \"${name}\" is never used in operation {display}."
                ));
            }
            let _ = ty;
        }
        for var in &used {
            if !operation.variable_defs.iter().any(|(name, _)| name == var) {
                errors.push(format!(
                    "Variable \"${var}\" is not defined by operation {display}."
                ));
            }
        }
    }

    for fragment in &document.fragments {
        if schema.type_named(&fragment.type_condition).is_none() {
            errors.push(format!(
                "Unknown type \"{}\".", fragment.type_condition
            ));
        } else {
            validate_selection_set(
                &fragment.selection_set,
                &fragment.type_condition,
                schema,
                document,
                &fragment_names,
                errors,
                0,
            );
        }
    }

    // spreads pointing at undeclared fragments, checked at every spread
    fn check_spreads(
        selections: &[Selection],
        fragment_names: &std::collections::HashSet<&str>,
        errors: &mut Vec<String>,
    ) {
        for selection in selections {
            match selection {
                Selection::FragmentSpread(name) => {
                    if !fragment_names.contains(name.as_str()) {
                        errors.push(format!("Unknown fragment \"{name}\"."));
                    }
                }
                Selection::Field(field) => check_spreads(&field.selection_set, fragment_names, errors),
                Selection::InlineFragment { selection_set, .. } => {
                    check_spreads(selection_set, fragment_names, errors)
                }
            }
        }
    }
    for operation in &document.operations {
        check_spreads(&operation.selection_set, &fragment_names, errors);
    }
}

fn collect_variable_uses(selections: &[Selection], used: &mut Vec<String>) {
    for selection in selections {
        match selection {
            Selection::Field(field) => {
                for (_, value) in &field.arguments {
                    if let Value::Variable(name) = value {
                        if !used.contains(name) {
                            used.push(name.clone());
                        }
                    }
                }
                collect_variable_uses(&field.selection_set, used);
            }
            Selection::InlineFragment { selection_set, .. } => collect_variable_uses(selection_set, used),
            Selection::FragmentSpread(_) => {}
        }
    }
}

fn validate_selection_set(
    selections: &[Selection],
    parent_type: &str,
    schema: &GraphqlSchemaIndex,
    document: &Document,
    fragment_names: &std::collections::HashSet<&str>,
    errors: &mut Vec<String>,
    depth: usize,
) {
    if depth > 30 {
        return; // cyclic fragment guard — diverges from spec which reports cycles
    }
    let Some(parent) = schema.type_named(parent_type) else {
        return;
    };
    for selection in selections {
        match selection {
            Selection::Field(field) => {
                if field.name.starts_with("__") {
                    continue; // meta-fields are always valid
                }
                let kind_composite = matches!(parent.kind.as_str(), "OBJECT" | "INTERFACE" | "UNION");
                let schema_field = parent.fields.iter().find(|f| f.name == field.name);
                match schema_field {
                    None if kind_composite => {
                        errors.push(format!(
                            "Cannot query field \"{}\" on type \"{}\".",
                            field.name, parent.name
                        ));
                    }
                    None => {}
                    Some(schema_field) => {
                        // argument validation
                        for (arg_name, _) in &field.arguments {
                            if !schema_field.args.iter().any(|a| &a.name == arg_name) {
                                errors.push(format!(
                                    "Unknown argument \"{arg_name}\" on field \"{}.{}\".",
                                    parent.name, field.name
                                ));
                            }
                        }
                        for schema_arg in &schema_field.args {
                            let arg_type = schema_arg.type_ref.as_ref().map(|t| t.display()).unwrap_or_default();
                            if arg_type.ends_with('!')
                                && schema_arg.default_value.is_none()
                                && !field.arguments.iter().any(|(name, _)| name == &schema_arg.name)
                            {
                                errors.push(format!(
                                    "Field \"{}\" argument \"{}\" of type \"{}\" is required, but it was not provided.",
                                    field.name, schema_arg.name, arg_type
                                ));
                            }
                        }
                        // recurse into the field's type
                        if !field.selection_set.is_empty() {
                            if let Some(named) = schema_field.type_ref.as_ref().and_then(|t| t.named_type()) {
                                validate_selection_set(
                                    &field.selection_set,
                                    named,
                                    schema,
                                    document,
                                    fragment_names,
                                    errors,
                                    depth + 1,
                                );
                            }
                        }
                    }
                }
            }
            Selection::FragmentSpread(name) => {
                if let Some(fragment) = document.fragments.iter().find(|f| &f.name == name) {
                    validate_selection_set(
                        &fragment.selection_set,
                        &fragment.type_condition,
                        schema,
                        document,
                        fragment_names,
                        errors,
                        depth + 1,
                    );
                }
            }
            Selection::InlineFragment { type_condition, selection_set } => {
                let target = type_condition.as_deref().unwrap_or(parent_type);
                if type_condition.is_some() && schema.type_named(target).is_none() {
                    errors.push(format!("Unknown type \"{target}\"."));
                } else {
                    validate_selection_set(
                        selection_set,
                        target,
                        schema,
                        document,
                        fragment_names,
                        errors,
                        depth + 1,
                    );
                }
            }
        }
    }
    let _ = fragment_names;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graphql_introspect::{GraphqlField, GraphqlInputValue, GraphqlSchemaIndex, GraphqlType, GraphqlTypeRef};

    fn named_ref(name: &str) -> Option<GraphqlTypeRef> {
        Some(GraphqlTypeRef { kind: "OBJECT".into(), name: Some(name.into()), of_type: None })
    }

    fn named_nonnull_ref(name: &str) -> Option<GraphqlTypeRef> {
        Some(GraphqlTypeRef {
            kind: "NON_NULL".into(),
            name: None,
            of_type: Some(Box::new(GraphqlTypeRef { kind: "SCALAR".into(), name: Some(name.into()), of_type: None })),
        })
    }

    fn test_schema() -> GraphqlSchemaIndex {
        let mut schema = GraphqlSchemaIndex {
            query_type: Some("Query".into()),
            ..Default::default()
        };
        let mut user_field = GraphqlField {
            name: "user".into(),
            type_ref: named_ref("User"),
            ..Default::default()
        };
        let mut id_arg = GraphqlInputValue {
            name: "id".into(),
            ..Default::default()
        };
        id_arg.type_ref = named_nonnull_ref("ID");
        user_field.args.push(id_arg);
        schema.types.push(GraphqlType {
            kind: "OBJECT".into(),
            name: "Query".into(),
            fields: vec![
                user_field,
                GraphqlField { name: "version".into(), type_ref: named_ref("String"), ..Default::default() },
            ],
            ..Default::default()
        });
        schema.types.push(GraphqlType {
            kind: "OBJECT".into(),
            name: "User".into(),
            fields: vec![
                GraphqlField { name: "id".into(), type_ref: named_ref("ID"), ..Default::default() },
                GraphqlField { name: "email".into(), type_ref: named_ref("String"), ..Default::default() },
            ],
            ..Default::default()
        });
        schema
    }

    #[test]
    fn valid_query_yields_no_errors() {
        let errors = validate_graphql_query_with_schema(
            "query GetUser($id: ID!) { user(id: $id) { id email } }",
            &test_schema(),
        );
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");
    }

    #[test]
    fn unknown_field_reports_graphql_js_message() {
        let errors = validate_graphql_query_with_schema("query Bad { user(id: \"1\") { nope } }", &test_schema());
        assert!(
            errors.iter().any(|e| e.contains("Cannot query field \"nope\" on type \"User\"")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn missing_required_argument_is_reported() {
        let errors = validate_graphql_query_with_schema("query Q { user { id } }", &test_schema());
        assert!(
            errors.iter().any(|e| e.contains("argument \"id\"") && e.contains("is required")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn syntax_error_is_returned_alone() {
        let errors = validate_graphql_query_with_schema("query { user {{{ ", &test_schema());
        assert_eq!(errors.len(), 1);
        assert!(errors[0].starts_with("Syntax Error"), "errors: {errors:?}");
    }

    #[test]
    fn undefined_variable_is_reported() {
        let errors = validate_graphql_query_with_schema("query Q { user(id: $missing) { id } }", &test_schema());
        assert!(
            errors.iter().any(|e| e.contains("Variable \"$missing\" is not defined")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn unused_variable_is_reported() {
        let errors = validate_graphql_query_with_schema(
            "query Q($extra: ID) { user(id: \"1\") { id } }",
            &test_schema(),
        );
        assert!(
            errors.iter().any(|e| e.contains("Variable \"$extra\" is never used")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn unknown_argument_is_reported() {
        let errors = validate_graphql_query_with_schema("query Q { user(bogus: 1) { id } }", &test_schema());
        assert!(
            errors.iter().any(|e| e.contains("Unknown argument \"bogus\" on field \"Query.user\"")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn duplicate_errors_are_deduplicated() {
        let errors = validate_graphql_query_with_schema("query Bad { user(id: \"1\") { nope nope } }", &test_schema());
        let unique: std::collections::HashSet<_> = errors.iter().collect();
        assert_eq!(unique.len(), errors.len());
    }

    #[test]
    fn fragment_spreads_validate_against_their_type_condition() {
        let errors = validate_graphql_query_with_schema(
            "query Q { user(id: \"1\") { ...userBits } } fragment userBits on User { email bogusField }",
            &test_schema(),
        );
        assert!(
            errors.iter().any(|e| e.contains("Cannot query field \"bogusField\" on type \"User\"")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn unknown_fragment_spread_is_reported() {
        let errors = validate_graphql_query_with_schema(
            "query Q { user(id: \"1\") { ...ghost } }",
            &test_schema(),
        );
        assert!(errors.iter().any(|e| e.contains("Unknown fragment \"ghost\"")), "errors: {errors:?}");
    }
}
