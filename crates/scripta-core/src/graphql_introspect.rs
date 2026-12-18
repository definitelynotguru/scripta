//! GraphQL schema introspection, ported from massCode v6.5.0 (upstream commit
//! 3777ee90): the extended/legacy introspection query pair, response parsing
//! with upstream-exact error semantics, and a type index powering the schema
//! explorer and completion. Validation depth diverges honestly: upstream
//! round-trips through graphql-js `buildClientSchema`; scripta indexes the
//! introspection JSON structure directly.

/// full introspection query with the modern extensions: descriptions on the
/// schema root, specifiedByURL, directive isRepeatable, input-value
/// deprecation — mirrors `getIntrospectionQuery` with everything enabled
pub const INTROSPECTION_QUERY_EXTENDED: &str = r#"query IntrospectionQuery {
  __schema {
    description
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types { ...FullType }
    directives {
      name
      description
      isRepeatable
      locations
      args { ...InputValue }
    }
  }
}
fragment FullType on __Type {
  kind
  name
  description
  specifiedByURL
  fields(includeDeprecated: true) {
    name
    description
    args { ...InputValue }
    type { ...TypeRef }
    isDeprecated
    deprecationReason
  }
  inputFields(includeDeprecated: true) { ...InputValue }
  interfaces { ...TypeRef }
  enumValues(includeDeprecated: true) {
    name
    description
    isDeprecated
    deprecationReason
  }
  possibleTypes { ...TypeRef }
}
fragment InputValue on __InputValue {
  name
  description
  type { ...TypeRef }
  defaultValue
  isDeprecated
  deprecationReason
}
fragment TypeRef on __Type {
  kind
  name
  ofType {
    kind
    name
    ofType {
      kind
      name
      ofType {
        kind
        name
        ofType {
          kind
          name
          ofType {
            kind
            name
            ofType {
              kind
              name
              ofType {
                kind
                name
              }
            }
          }
        }
      }
    }
  }
}"#;

/// legacy variant without the extended fields — upstream retries with this
/// when the server rejects the extended query (older GraphQL servers)
pub const INTROSPECTION_QUERY_LEGACY: &str = r#"query IntrospectionQuery {
  __schema {
    queryType { name }
    mutationType { name }
    subscriptionType { name }
    types { ...FullType }
    directives {
      name
      description
      locations
      args { ...InputValue }
    }
  }
}
fragment FullType on __Type {
  kind
  name
  description
  fields(includeDeprecated: true) {
    name
    description
    args { ...InputValue }
    type { ...TypeRef }
    isDeprecated
    deprecationReason
  }
  inputFields { ...InputValue }
  interfaces { ...TypeRef }
  enumValues(includeDeprecated: true) {
    name
    description
    isDeprecated
    deprecationReason
  }
  possibleTypes { ...TypeRef }
}
fragment InputValue on __InputValue {
  name
  description
  type { ...TypeRef }
  defaultValue
}
fragment TypeRef on __Type {
  kind
  name
  ofType {
    kind
    name
    ofType {
      kind
      name
      ofType {
        kind
        name
        ofType {
          kind
          name
          ofType {
            kind
            name
            ofType {
              kind
              name
              ofType {
                kind
                name
              }
            }
          }
        }
      }
    }
  }
}"#;

/// upstream `EXTENDED_INTROSPECTION_ERROR_RE` — server errors that mean
/// "retry with the legacy query"
pub fn should_fallback_to_legacy(status: u16, body: &str) -> bool {
    if status != 200 && status != 400 {
        return false;
    }
    extract_graphql_errors(body).iter().any(|message| {
        let lower = message.to_lowercase();
        lower.contains("cannot query field")
            || lower.contains("unknown argument")
            || message.contains("specifiedByURL")
            || message.contains("isRepeatable")
            || message.contains("inputValueDeprecation")
            || message.contains("includeDeprecated")
            || message.contains("__Schema.description")
    })
}

pub fn extract_graphql_errors(body: &str) -> Vec<String> {
    let Ok(parsed) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    parsed
        .get("errors")
        .and_then(serde_json::Value::as_array)
        .map(|errors| {
            errors
                .iter()
                .filter_map(|entry| entry.get("message").and_then(|m| m.as_str()))
                .filter(|message| !message.trim().is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// upstream `graphqlResponseState` — tri-state response classification
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphqlResponseState {
    Success,
    Errors,
    Invalid,
}

pub fn graphql_response_state(body: &str, truncated: bool) -> GraphqlResponseState {
    if truncated {
        return GraphqlResponseState::Invalid;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else {
        return GraphqlResponseState::Invalid;
    };
    if !value.is_object() {
        return GraphqlResponseState::Invalid;
    }
    if let Some(errors) = value.get("errors") {
        let valid = errors.as_array().is_some_and(|list| {
            !list.is_empty()
                && list.iter().all(|error| {
                    error.get("message").and_then(|m| m.as_str()).is_some()
                })
        });
        return if valid { GraphqlResponseState::Errors } else { GraphqlResponseState::Invalid };
    }
    match value.get("data") {
        Some(data) if data.is_null() || data.is_object() => GraphqlResponseState::Success,
        _ => GraphqlResponseState::Invalid,
    }
}

/// upstream `parseGraphqlIntrospectionResponse` error surface
pub fn parse_introspection_response(body: &str) -> Result<serde_json::Value, String> {
    let parsed: serde_json::Value = serde_json::from_str(body)
        .map_err(|_| "GRAPHQL_INTROSPECTION_INVALID".to_string())?;
    if !parsed.is_object() {
        return Err("GRAPHQL_INTROSPECTION_INVALID".to_string());
    }
    let schema_data = parsed.get("data");
    if let Some(data) = schema_data {
        if data.is_object()
            && data.get("__schema").is_some_and(|schema| schema.is_object())
        {
            return Ok(data.clone());
        }
    }
    if let Some(errors) = parsed.get("errors").and_then(|e| e.as_array()) {
        if let Some(message) = errors
            .iter()
            .filter_map(|entry| entry.get("message").and_then(|m| m.as_str()))
            .find(|message| !message.trim().is_empty())
        {
            return Err(message.to_string());
        }
    }
    Err("GRAPHQL_INTROSPECTION_INVALID".to_string())
}

// ---------- schema type index ----------

#[derive(Clone, Debug, Default)]
pub struct GraphqlTypeRef {
    pub kind: String,
    pub name: Option<String>,
    pub of_type: Option<Box<GraphqlTypeRef>>,
}

impl GraphqlTypeRef {
    /// renders the way graphql-js `printType`/explorer rows do:
    /// `[String!]!` style nesting
    pub fn display(&self) -> String {
        match self.kind.as_str() {
            "NON_NULL" => format!(
                "{}!",
                self.of_type.as_ref().map(|inner| inner.display()).unwrap_or_default()
            ),
            "LIST" => format!(
                "[{}]",
                self.of_type.as_ref().map(|inner| inner.display()).unwrap_or_default()
            ),
            _ => self.name.clone().unwrap_or_default(),
        }
    }

    /// the named type at the bottom of the wrapper chain — what completion
    /// and the explorer navigate by
    pub fn named_type(&self) -> Option<&str> {
        match self.kind.as_str() {
            "NON_NULL" | "LIST" => self.of_type.as_ref().and_then(|inner| inner.named_type()),
            _ => self.name.as_deref(),
        }
    }

    fn parse(value: &serde_json::Value) -> Option<Self> {
        let kind = value.get("kind").and_then(|k| k.as_str())?.to_string();
        Some(Self {
            kind,
            name: value.get("name").and_then(|n| n.as_str()).map(str::to_string),
            of_type: value
                .get("ofType")
                .filter(|o| o.is_object())
                .and_then(|o| Self::parse(o))
                .map(Box::new),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct GraphqlInputValue {
    pub name: String,
    pub description: Option<String>,
    pub type_ref: Option<GraphqlTypeRef>,
    pub default_value: Option<String>,
    pub is_deprecated: bool,
    pub deprecation_reason: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct GraphqlField {
    pub name: String,
    pub description: Option<String>,
    pub args: Vec<GraphqlInputValue>,
    pub type_ref: Option<GraphqlTypeRef>,
    pub is_deprecated: bool,
    pub deprecation_reason: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct GraphqlEnumValue {
    pub name: String,
    pub description: Option<String>,
    pub is_deprecated: bool,
    pub deprecation_reason: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct GraphqlType {
    pub kind: String,
    pub name: String,
    pub description: Option<String>,
    pub specified_by_url: Option<String>,
    pub fields: Vec<GraphqlField>,
    pub input_fields: Vec<GraphqlInputValue>,
    pub interfaces: Vec<GraphqlTypeRef>,
    pub enum_values: Vec<GraphqlEnumValue>,
    pub possible_types: Vec<GraphqlTypeRef>,
}

#[derive(Clone, Debug, Default)]
pub struct GraphqlDirective {
    pub name: String,
    pub description: Option<String>,
    pub is_repeatable: bool,
    pub locations: Vec<String>,
    pub args: Vec<GraphqlInputValue>,
}

/// indexed client schema — the explorer/completion data source
#[derive(Clone, Debug, Default)]
pub struct GraphqlSchemaIndex {
    pub description: Option<String>,
    pub query_type: Option<String>,
    pub mutation_type: Option<String>,
    pub subscription_type: Option<String>,
    pub types: Vec<GraphqlType>,
    pub directives: Vec<GraphqlDirective>,
}

impl GraphqlSchemaIndex {
    pub fn type_named(&self, name: &str) -> Option<&GraphqlType> {
        self.types.iter().filter(|t| !t.name.starts_with("__")).find(|t| t.name == name)
    }

    /// user-facing types: introspection builtins and meta-types hidden,
    /// matching the explorer's filtering
    pub fn visible_types(&self) -> impl Iterator<Item = &GraphqlType> {
        self.types.iter().filter(|t| !t.name.starts_with("__"))
    }

    /// build the index from a parsed introspection `data` payload
    pub fn from_introspection(data: &serde_json::Value) -> Result<Self, String> {
        let schema = data
            .get("__schema")
            .filter(|s| s.is_object())
            .ok_or_else(|| "GRAPHQL_INTROSPECTION_INVALID".to_string())?;
        let str_field = |value: &serde_json::Value, key: &str| {
            value.get(key).and_then(|v| v.as_str()).map(str::to_string)
        };
        let type_ref_list = |value: Option<&serde_json::Value>| -> Vec<GraphqlTypeRef> {
            value
                .and_then(|v| v.as_array())
                .map(|list| list.iter().filter_map(GraphqlTypeRef::parse).collect())
                .unwrap_or_default()
        };
        let input_value = |value: &serde_json::Value| -> Option<GraphqlInputValue> {
            Some(GraphqlInputValue {
                name: str_field(value, "name")?,
                description: str_field(value, "description"),
                type_ref: value.get("type").and_then(GraphqlTypeRef::parse),
                default_value: str_field(value, "defaultValue"),
                is_deprecated: value.get("isDeprecated").and_then(|v| v.as_bool()).unwrap_or(false),
                deprecation_reason: str_field(value, "deprecationReason"),
            })
        };
        let types: Vec<GraphqlType> = schema
            .get("types")
            .and_then(|t| t.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|value| {
                        Some(GraphqlType {
                            kind: str_field(value, "kind")?,
                            name: str_field(value, "name")?,
                            description: str_field(value, "description"),
                            specified_by_url: str_field(value, "specifiedByURL"),
                            fields: value
                                .get("fields")
                                .and_then(|f| f.as_array())
                                .map(|fields| {
                                    fields
                                        .iter()
                                        .filter_map(|field| {
                                            Some(GraphqlField {
                                                name: str_field(field, "name")?,
                                                description: str_field(field, "description"),
                                                args: field
                                                    .get("args")
                                                    .and_then(|a| a.as_array())
                                                    .map(|args| args.iter().filter_map(input_value).collect::<Vec<_>>())
                                                    .unwrap_or_default(),
                                                type_ref: field.get("type").and_then(GraphqlTypeRef::parse),
                                                is_deprecated: field
                                                    .get("isDeprecated")
                                                    .and_then(|v| v.as_bool())
                                                    .unwrap_or(false),
                                                deprecation_reason: str_field(field, "deprecationReason"),
                                            })
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            input_fields: value
                                .get("inputFields")
                                .and_then(|f| f.as_array())
                                .map(|fields| fields.iter().filter_map(input_value).collect())
                                .unwrap_or_default(),
                            interfaces: type_ref_list(value.get("interfaces")),
                            enum_values: value
                                .get("enumValues")
                                .and_then(|f| f.as_array())
                                .map(|values| {
                                    values
                                        .iter()
                                        .filter_map(|entry| {
                                            Some(GraphqlEnumValue {
                                                name: str_field(entry, "name")?,
                                                description: str_field(entry, "description"),
                                                is_deprecated: entry
                                                    .get("isDeprecated")
                                                    .and_then(|v| v.as_bool())
                                                    .unwrap_or(false),
                                                deprecation_reason: str_field(entry, "deprecationReason"),
                                            })
                                        })
                                        .collect()
                                })
                                .unwrap_or_default(),
                            possible_types: type_ref_list(value.get("possibleTypes")),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        if types.is_empty() {
            return Err("GRAPHQL_INTROSPECTION_INVALID".to_string());
        }
        let directives: Vec<GraphqlDirective> = schema
            .get("directives")
            .and_then(|d| d.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|value| {
                        Some(GraphqlDirective {
                            name: str_field(value, "name")?,
                            description: str_field(value, "description"),
                            is_repeatable: value.get("isRepeatable").and_then(|v| v.as_bool()).unwrap_or(false),
                            locations: value
                                .get("locations")
                                .and_then(|l| l.as_array())
                                .map(|locs| locs.iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
                                .unwrap_or_default(),
                            args: value
                                .get("args")
                                .and_then(|a| a.as_array())
                                .map(|args| args.iter().filter_map(input_value).collect::<Vec<_>>())
                                .unwrap_or_default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            description: str_field(schema, "description"),
            query_type: schema.get("queryType").and_then(|t| t.get("name")).and_then(|n| n.as_str()).map(str::to_string),
            mutation_type: schema.get("mutationType").and_then(|t| t.get("name")).and_then(|n| n.as_str()).map(str::to_string),
            subscription_type: schema.get("subscriptionType").and_then(|t| t.get("name")).and_then(|n| n.as_str()).map(str::to_string),
            types,
            directives,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_schema_data() -> serde_json::Value {
        serde_json::json!({
            "__schema": {
                "description": "sample",
                "queryType": {"name": "Query"},
                "mutationType": {"name": "Mutation"},
                "subscriptionType": null,
                "types": [
                    {
                        "kind": "OBJECT",
                        "name": "Query",
                        "description": "root",
                        "fields": [
                            {
                                "name": "user",
                                "description": "fetch one",
                                "args": [
                                    {"name": "id", "description": null, "type": {"kind": "NON_NULL", "name": null, "ofType": {"kind": "SCALAR", "name": "ID", "ofType": null}}, "defaultValue": null}
                                ],
                                "type": {"kind": "OBJECT", "name": "User", "ofType": null},
                                "isDeprecated": false,
                                "deprecationReason": null
                            }
                        ],
                        "inputFields": null,
                        "interfaces": [],
                        "enumValues": null,
                        "possibleTypes": null
                    },
                    {
                        "kind": "OBJECT",
                        "name": "User",
                        "description": "a user",
                        "fields": [
                            {
                                "name": "tags",
                                "description": null,
                                "args": [],
                                "type": {"kind": "LIST", "name": null, "ofType": {"kind": "NON_NULL", "name": null, "ofType": {"kind": "SCALAR", "name": "String", "ofType": null}}},
                                "isDeprecated": false,
                                "deprecationReason": null
                            }
                        ],
                        "inputFields": null,
                        "interfaces": [],
                        "enumValues": null,
                        "possibleTypes": null
                    },
                    {"kind": "SCALAR", "name": "String", "description": null},
                    {"kind": "OBJECT", "name": "__Schema", "description": "meta"}
                ],
                "directives": [
                    {"name": "deprecated", "description": "marks old", "isRepeatable": false, "locations": ["FIELD_DEFINITION"], "args": [{"name": "reason", "type": {"kind": "SCALAR", "name": "String"}, "defaultValue": "\"old\""}]}
                ]
            }
        })
    }

    #[test]
    fn type_ref_display_nests_like_graphqljs() {
        let list_non_null = GraphqlTypeRef::parse(&serde_json::json!(
            {"kind": "LIST", "name": null, "ofType": {"kind": "NON_NULL", "name": null, "ofType": {"kind": "SCALAR", "name": "String", "ofType": null}}}
        ))
        .unwrap();
        assert_eq!(list_non_null.display(), "[String!]");
        assert_eq!(list_non_null.named_type(), Some("String"));
        let non_null_list = GraphqlTypeRef::parse(&serde_json::json!(
            {"kind": "NON_NULL", "name": null, "ofType": {"kind": "LIST", "name": null, "ofType": {"kind": "SCALAR", "name": "ID", "ofType": null}}}
        ))
        .unwrap();
        assert_eq!(non_null_list.display(), "[ID]!");
    }

    #[test]
    fn schema_index_indexes_types_fields_and_directives() {
        let data = sample_schema_data();
        let index = GraphqlSchemaIndex::from_introspection(&data).unwrap();
        assert_eq!(index.query_type.as_deref(), Some("Query"));
        assert_eq!(index.mutation_type.as_deref(), Some("Mutation"));
        let query = index.type_named("Query").unwrap();
        assert_eq!(query.fields.len(), 1);
        assert_eq!(query.fields[0].name, "user");
        assert_eq!(query.fields[0].type_ref.as_ref().unwrap().named_type(), Some("User"));
        assert_eq!(query.fields[0].args[0].type_ref.as_ref().unwrap().display(), "ID!");
        // meta-types hidden from the visible surface
        assert!(index.type_named("__Schema").is_none());
        assert_eq!(index.directives.len(), 1);
        assert_eq!(index.directives[0].args[0].default_value.as_deref(), Some("\"old\""));
    }

    #[test]
    fn parse_response_error_surface_matches_upstream() {
        assert!(parse_introspection_response("not json").is_err());
        assert_eq!(parse_introspection_response("not json").unwrap_err(), "GRAPHQL_INTROSPECTION_INVALID");
        assert!(parse_introspection_response("[]").is_err());
        let errors = serde_json::json!({"errors": [{"message": "boom"}]});
        assert_eq!(parse_introspection_response(&errors.to_string()).unwrap_err(), "boom");
        let data = sample_schema_data();
        let payload = serde_json::json!({"data": data});
        assert!(parse_introspection_response(&payload.to_string()).is_ok());
    }

    #[test]
    fn response_state_classification() {
        assert_eq!(graphql_response_state("{\"data\":{}}", false), GraphqlResponseState::Success);
        assert_eq!(graphql_response_state("{\"data\":null}", false), GraphqlResponseState::Success);
        assert_eq!(graphql_response_state("{\"errors\":[{\"message\":\"x\"}]}", false), GraphqlResponseState::Errors);
        assert_eq!(graphql_response_state("{\"errors\":[]}", false), GraphqlResponseState::Invalid);
        assert_eq!(graphql_response_state("{\"errors\":[{\"message\":1}]}", false), GraphqlResponseState::Invalid);
        assert_eq!(graphql_response_state("junk", false), GraphqlResponseState::Invalid);
        assert_eq!(graphql_response_state("{\"data\":{}}", true), GraphqlResponseState::Invalid);
    }

    #[test]
    fn legacy_fallback_detection() {
        let body = serde_json::json!({"errors": [{"message": "Cannot query field \"specifiedByURL\" on type \"__Type\"."}]});
        assert!(should_fallback_to_legacy(400, &body.to_string()));
        assert!(should_fallback_to_legacy(200, &body.to_string()));
        assert!(!should_fallback_to_legacy(500, &body.to_string()));
        assert!(!should_fallback_to_legacy(200, "{\"data\":{}}"));
    }
}
