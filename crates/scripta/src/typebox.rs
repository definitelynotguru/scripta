//! Upstream parity: massCode's API validates request bodies with Elysia +
//! typebox. Invalid input produces a 422 `text/plain` response containing a
//! pretty-printed JSON validation envelope. This module reproduces that
//! envelope byte-for-byte: schema representation, exact-mirror cleaning,
//! error enumeration order, typebox message texts, and Elysia's
//! `mapValueError` summaries.

use serde_json::{json, Map, Value};

/// A subset of JSON Schema matching the typebox combinators massCode uses.
#[derive(Clone, Debug)]
pub enum Tb {
    Any,
    Null,
    Bool,
    Str {
        format: Option<&'static str>,
        min_length: Option<usize>,
        max_length: Option<usize>,
        pattern: Option<&'static str>,
    },
    Num {
        integer: bool,
        minimum: Option<f64>,
        maximum: Option<f64>,
        multiple_of: Option<f64>,
    },
    /// t.Literal('x') — schema {const, type:"string"}
    Lit(&'static str),
    /// t.Literal(1) — schema {const, type:"number"}
    LitNum(f64),
    Arr {
        items: &'static Tb,
        min_items: Option<usize>,
        max_items: Option<usize>,
    },
    Union(&'static [Tb]),
    /// t.Object — ordered properties; `required` flag per prop
    Obj(&'static [TbProp]),
    /// t.Record(t.String(), v) — every key's value must match v
    Rec(&'static Tb),
    /// elysia query coercion: t.Number(props) inside a query schema becomes
    /// t.Union([t.String({format:'numeric',default:0}), t.Number(props)], props)
    NumericQuery {
        minimum: Option<f64>,
        maximum: Option<f64>,
        multiple_of: Option<f64>,
    },
}

#[derive(Clone, Debug)]
pub struct TbProp {
    pub name: &'static str,
    pub schema: Tb,
    pub required: bool,
}

pub const fn s() -> Tb {
    Tb::Str { format: None, min_length: None, max_length: None, pattern: None }
}
pub const fn n() -> Tb {
    Tb::Num { integer: false, minimum: None, maximum: None, multiple_of: None }
}
pub const fn num_range(min: f64, max: f64) -> Tb {
    Tb::Num { integer: false, minimum: Some(min), maximum: Some(max), multiple_of: None }
}
pub const fn num_q(minimum: Option<f64>, maximum: Option<f64>) -> Tb {
    Tb::NumericQuery { minimum, maximum, multiple_of: None }
}
pub const fn str_max(max: usize) -> Tb {
    Tb::Str { format: None, min_length: None, max_length: Some(max), pattern: None }
}
pub const fn b() -> Tb {
    Tb::Bool
}
pub const fn nil() -> Tb {
    Tb::Null
}
pub const fn any() -> Tb {
    Tb::Any
}
pub const fn arr(items: &'static Tb) -> Tb {
    Tb::Arr { items, min_items: None, max_items: None }
}
pub const fn arr_max(items: &'static Tb, max: usize) -> Tb {
    Tb::Arr { items, min_items: None, max_items: Some(max) }
}
pub const fn u(variants: &'static [Tb]) -> Tb {
    Tb::Union(variants)
}
/// union of string literals — t.Union([t.Literal('a'), ...])
/// Use `str_enum` at runtime; const can't allocate the variants.
pub const fn obj(props: &'static [TbProp]) -> Tb {
    Tb::Obj(props)
}
pub const fn req(name: &'static str, schema: Tb) -> TbProp {
    TbProp { name, schema, required: true }
}
pub const fn opt(name: &'static str, schema: Tb) -> TbProp {
    TbProp { name, schema, required: false }
}

/// Build a union of string literals at runtime (t.Union of t.Literal).
pub fn str_enum(variants: &[&'static str]) -> Tb {
    Tb::Union(Box::leak(
        variants.iter().map(|v| Tb::Lit(v)).collect::<Vec<_>>().into_boxed_slice(),
    ))
}

/// `V` = JSON value plus the JS `undefined` state (missing property).
#[derive(Clone, Debug)]
enum V<'a> {
    Missing,
    V(&'a Value),
}

impl<'a> V<'a> {
    fn as_json(&self) -> Value {
        match self {
            V::Missing => Value::Null,
            V::V(v) => (*v).clone(),
        }
    }
    fn is_present(&self) -> bool {
        matches!(self, V::V(_))
    }
}

/// JS `String(value)` coercion for `but found: X` in summaries.
fn js_display(v: &V) -> String {
    match v {
        V::Missing => "undefined".to_string(),
        V::V(Value::Null) => "null".to_string(),
        V::V(Value::Bool(b)) => b.to_string(),
        V::V(Value::Number(n)) => n.to_string(),
        V::V(Value::String(s)) => s.clone(),
        V::V(Value::Array(items)) => items
            .iter()
            .map(|i| js_display(&V::V(i)))
            .collect::<Vec<_>>()
            .join(","),
        V::V(Value::Object(_)) => "[object Object]".to_string(),
    }
}

struct VError {
    type_code: u32,
    schema: Value,
    path: String,
    value: V<'static>,
    message: String,
    /// nested errors payload: [] for leaf errors, [{iterator:{}}] per union variant
    nested: Vec<Value>,
}

fn is_union(tb: &Tb) -> bool {
    matches!(tb, Tb::Union(_))
}

/// Serialize a Tb to the JSON-schema shape typebox emits (key order matters:
/// constraints/const/anyOf first, `type` last — matching upstream output).
fn schema_json(tb: &Tb) -> Value {
    let mut m = Map::new();
    match tb {
        Tb::Any => {}
        Tb::Null => {
            m.insert("type".into(), "null".into());
        }
        Tb::Bool => {
            m.insert("type".into(), "boolean".into());
        }
        Tb::Str { format, min_length, max_length, pattern } => {
            if let Some(v) = format {
                m.insert("format".into(), (*v).into());
            }
            if let Some(v) = max_length {
                m.insert("maxLength".into(), (*v).into());
            }
            if let Some(v) = min_length {
                m.insert("minLength".into(), (*v).into());
            }
            if let Some(v) = pattern {
                m.insert("pattern".into(), (*v).into());
            }
            m.insert("type".into(), "string".into());
        }
        Tb::Num { integer, minimum, maximum, multiple_of } => {
            let num = |v: f64| {
                if v.fract() == 0.0 && v.abs() < 9.0e15 {
                    json!(v as i64)
                } else {
                    json!(v)
                }
            };
            if let Some(v) = minimum {
                m.insert("minimum".into(), num(*v));
            }
            if let Some(v) = maximum {
                m.insert("maximum".into(), num(*v));
            }
            if let Some(v) = multiple_of {
                m.insert("multipleOf".into(), num(*v));
            }
            m.insert("type".into(), if *integer { "integer" } else { "number" }.into());
        }
        Tb::Lit(c) => {
            m.insert("const".into(), (*c).into());
            m.insert("type".into(), "string".into());
        }
        Tb::LitNum(c) => {
            m.insert("const".into(), json!(c));
            m.insert("type".into(), "number".into());
        }
        Tb::Arr { items, min_items, max_items } => {
            if let Some(v) = max_items {
                m.insert("maxItems".into(), (*v).into());
            }
            if let Some(v) = min_items {
                m.insert("minItems".into(), (*v).into());
            }
            m.insert("items".into(), schema_json(items));
            m.insert("type".into(), "array".into());
        }
        Tb::Union(variants) => {
            m.insert(
                "anyOf".into(),
                Value::Array(variants.iter().map(schema_json).collect()),
            );
        }
        Tb::Obj(props) => {
            m.insert("type".into(), "object".into());
            let mut p = Map::new();
            let mut required = Vec::new();
            for prop in *props {
                p.insert(prop.name.to_string(), schema_json(&prop.schema));
                if prop.required {
                    required.push(Value::String(prop.name.to_string()));
                }
            }
            m.insert("properties".into(), Value::Object(p));
            m.insert("required".into(), Value::Array(required));
        }
        Tb::NumericQuery { minimum, maximum, multiple_of } => {
            if let Some(v) = minimum {
                m.insert("minimum".into(), json!(v));
            }
            if let Some(v) = maximum {
                m.insert("maximum".into(), json!(v));
            }
            if let Some(v) = multiple_of {
                m.insert("multipleOf".into(), json!(v));
            }
            m.insert("type".into(), "number".into());
            let mut inner = Map::new();
            if let Some(v) = minimum {
                inner.insert("minimum".into(), json!(v));
            }
            if let Some(v) = maximum {
                inner.insert("maximum".into(), json!(v));
            }
            if let Some(v) = multiple_of {
                inner.insert("multipleOf".into(), json!(v));
            }
            inner.insert("type".into(), "number".into());
            m.insert(
                "anyOf".into(),
                json!([
                    { "format": "numeric", "default": 0, "type": "string" },
                    Value::Object(inner),
                ]),
            );
        }
        Tb::Rec(value_schema) => {
            m.insert(
                "patternProperties".into(),
                json!({ "^(.*)$": schema_json(value_schema) }),
            );
            m.insert("type".into(), "object".into());
        }
    }
    Value::Object(m)
}

fn num_err(type_code: u32, integer: bool, constraint: &str, bound: f64) -> (u32, String) {
    let kind = if integer { "integer" } else { "number" };
    (type_code, format!("Expected {kind} to be {constraint} {bound}"))
}

/// Typebox `Value.Errors` traversal order:
/// objects run a first pass emitting ObjectRequiredProperty (45) for missing
/// required union-typed properties, then a per-property visit pass.
fn visit(tb: &Tb, path: &str, value: &Value, out: &mut Vec<VError>) {
    visit_opt(tb, path, V::V(value), out);
}

fn visit_opt(tb: &Tb, path: &str, value: V, out: &mut Vec<VError>) {
    let push = |type_code: u32, tb: &Tb, path: &str, value: &V, message: String, out: &mut Vec<VError>| {
        out.push(VError {
            type_code,
            schema: schema_json(tb),
            path: path.to_string(),
            value: clone_v(value),
            message,
            nested: vec![],
        });
    };
    match tb {
        Tb::Any => {}
        Tb::Null => {
            if !matches!(value, V::V(Value::Null)) {
                push(35, tb, path, &value, "Expected null".into(), out);
            }
        }
        Tb::Bool => {
            if !matches!(value, V::V(Value::Bool(_))) {
                push(14, tb, path, &value, "Expected boolean".into(), out);
            }
        }
        Tb::Str { format, min_length, max_length, pattern } => {
            let V::V(Value::String(text)) = value else {
                push(54, tb, path, &value, "Expected string".into(), out);
                return;
            };
            if let Some(max) = max_length {
                if text.chars().count() > *max {
                    push(51, tb, path, &value, format!("Expected string length less or equal to {max}"), out);
                }
            }
            if let Some(min) = min_length {
                if text.chars().count() < *min {
                    push(52, tb, path, &value, format!("Expected string length greater or equal to {min}"), out);
                }
            }
            if let Some(pat) = pattern {
                if let Ok(re) = regex::Regex::new(pat) {
                    if !re.is_match(text) {
                        push(53, tb, path, &value, format!("Expected string to match '{pat}'"), out);
                    }
                }
            }
            if let Some(fmt) = format {
                let ok = match *fmt {
                    "email" => text.contains('@'),
                    "numeric" => js_numeric(text),
                    "integer" => js_parse_number(text).is_some_and(|f| f.fract() == 0.0),
                    _ => true,
                };
                if !ok {
                    push(50, tb, path, &value, format!("Expected string to match '{fmt}' format"), out);
                }
            }
        }
        Tb::Num { integer, minimum, maximum, multiple_of } => {
            let ok_number = match &value {
                V::V(Value::Number(num)) => !*integer || num.as_f64().is_some_and(|f| f.fract() == 0.0),
                _ => false,
            };
            if !ok_number {
                let (code, msg) = if *integer { (27, "Expected integer") } else { (41, "Expected number") };
                push(code, tb, path, &value, msg.into(), out);
                return;
            }
            let f = match value {
                V::V(Value::Number(num)) => num.as_f64().unwrap_or(0.0),
                _ => 0.0,
            };
            if let Some(max) = maximum {
                if f > *max {
                    let (c, m) = num_err(38, *integer, "less or equal to", *max);
                    push(c, tb, path, &value, m, out);
                }
            }
            if let Some(min) = minimum {
                if f < *min {
                    let (c, m) = num_err(39, *integer, "greater or equal to", *min);
                    push(c, tb, path, &value, m, out);
                }
            }
            if let Some(mult) = multiple_of {
                if *mult != 0.0 && f % *mult != 0.0 {
                    let (c, m) = num_err(40, *integer, "a multiple of", *mult);
                    push(c, tb, path, &value, m, out);
                }
            }
        }
        Tb::Lit(c) => {
            let ok = matches!(&value, V::V(Value::String(s)) if s == c);
            if !ok {
                push(32, tb, path, &value, format!("Expected '{c}'"), out);
            }
        }
        Tb::LitNum(c) => {
            let ok = matches!(&value, V::V(Value::Number(n)) if n.as_f64() == Some(*c));
            if !ok {
                push(32, tb, path, &value, format!("Expected {c}"), out);
            }
        }
        Tb::Arr { items, min_items, max_items } => {
            let V::V(Value::Array(elements)) = value else {
                push(6, tb, path, &value, "Expected array".into(), out);
                return;
            };
            if let Some(max) = max_items {
                if elements.len() > *max {
                    push(2, tb, path, &value, format!("Expected array length to be less or equal to {max}"), out);
                }
            }
            if let Some(min) = min_items {
                if elements.len() < *min {
                    push(4, tb, path, &value, format!("Expected array length to be greater or equal to {min}"), out);
                }
            }
            for (index, element) in elements.iter().enumerate() {
                visit(items, &format!("{path}/{index}"), element, out);
            }
        }
        Tb::Union(variants) => {
            let ok = match &value {
                V::Missing => false,
                V::V(v) => variants.iter().any(|variant| check(variant, v)),
            };
            if !ok {
                let nested = variants.iter().map(|_| json!({ "iterator": {} })).collect();
                out.push(VError {
                    type_code: 62,
                    schema: schema_json(tb),
                    path: path.to_string(),
                    value: clone_v(&value),
                    message: "Expected union value".into(),
                    nested,
                });
            }
        }
        Tb::Obj(props) => {
            let V::V(Value::Object(map)) = value else {
                push(46, tb, path, &value, "Expected object".into(), out);
                return;
            };
            // pass A: missing required union-typed properties → 45 first
            for prop in *props {
                if prop.required && is_union(&prop.schema) && !map.contains_key(prop.name) {
                    push(45, &prop.schema, &format!("{path}/{}", escape_key(prop.name)), &V::Missing, "Expected required property".into(), out);
                }
            }
            // pass B: per-property visit in declared order
            for prop in *props {
                let prop_path = format!("{path}/{}", escape_key(prop.name));
                match map.get(prop.name) {
                    Some(v) => visit(&prop.schema, &prop_path, v, out),
                    None if prop.required => {
                        visit_opt(&prop.schema, &prop_path, V::Missing, out)
                    }
                    None => {}
                }
            }
        }
        Tb::NumericQuery { .. } => {
            let ok = match &value {
                V::V(Value::String(text)) => js_numeric(text),
                V::V(Value::Number(_)) => true,
                _ => false,
            };
            if !ok {
                let nested = vec![json!({ "iterator": {} }), json!({ "iterator": {} })];
                out.push(VError {
                    type_code: 62,
                    schema: schema_json(tb),
                    path: path.to_string(),
                    value: clone_v(&value),
                    message: "Expected union value".into(),
                    nested,
                });
            }
        }
        Tb::Rec(value_schema) => {
            let V::V(Value::Object(map)) = value else {
                push(46, tb, path, &value, "Expected object".into(), out);
                return;
            };
            for (key, v) in map {
                visit(value_schema, &format!("{path}/{}", escape_key(key)), v, out);
            }
        }
    }
}

/// JS `Number(s)` semantics for the 'numeric' format: nonempty string that
/// parses as a JS number (whitespace trims to 0, hex/exponent allowed).
fn js_parse_number(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    match t {
        "Infinity" | "+Infinity" => return Some(f64::INFINITY),
        "-Infinity" => return Some(f64::NEG_INFINITY),
        "NaN" | "+NaN" | "-NaN" => return None,
        _ => {}
    }
    t.parse::<f64>().ok()
}

fn js_numeric(s: &str) -> bool {
    !s.is_empty() && js_parse_number(s).is_some()
}

fn clone_v(v: &V) -> V<'static> {
    match v {
        V::Missing => V::Missing,
        V::V(value) => V::V(Box::leak(Box::new((*value).clone()))),
    }
}

fn escape_key(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn check(tb: &Tb, value: &Value) -> bool {
    let mut out = Vec::new();
    visit(tb, "", value, &mut out);
    out.is_empty()
}

/// exact-mirror clean: strip undeclared object keys, coerce non-object roots to {}.
fn clean(tb: &Tb, value: &Value) -> Value {
    match tb {
        Tb::Obj(props) => {
            let mut m = Map::new();
            if let Value::Object(map) = value {
                for prop in *props {
                    if let Some(v) = map.get(prop.name) {
                        m.insert(prop.name.to_string(), clean(&prop.schema, v));
                    }
                }
            }
            Value::Object(m)
        }
        Tb::Arr { items, .. } => match value {
            Value::Array(elements) => {
                Value::Array(elements.iter().map(|e| clean(items, e)).collect())
            }
            other => other.clone(),
        },
        Tb::Rec(value_schema) => match value {
            Value::Object(map) => Value::Object(
                map.iter().map(|(k, v)| (k.clone(), clean(value_schema, v))).collect(),
            ),
            other => other.clone(),
        },
        Tb::Union(variants) => {
            for variant in *variants {
                if check(variant, value) {
                    return clean(variant, value);
                }
            }
            value.clone()
        }
        Tb::NumericQuery { .. } => value.clone(),
        _ => value.clone(),
    }
}

/// Value.Create — sample valid value: only required object props are materialized.
fn create(tb: &Tb) -> Value {
    match tb {
        Tb::Any => json!({}),
        Tb::Null => Value::Null,
        Tb::Bool => Value::Bool(false),
        Tb::Str { pattern, format, .. } => {
            // typebox throws for pattern/format strings without default
            if pattern.is_some() || format.is_some() {
                json!({ "type": "Could not create expected value", "message": format!("String types with {} must specify a default value", if pattern.is_some() { "patterns" } else { "formats" }) })
            } else {
                Value::String(String::new())
            }
        }
        Tb::Num { minimum, .. } => minimum.map(|m| json!(m)).unwrap_or(json!(0)),
        Tb::Lit(c) => Value::String((*c).to_string()),
        Tb::LitNum(c) => json!(c),
        Tb::Arr { items, min_items, .. } => match min_items {
            Some(count) => Value::Array((0..*count).map(|_| create(items)).collect()),
            None => json!([]),
        },
        Tb::Union(variants) => variants.first().map(create).unwrap_or(Value::Null),
        Tb::Obj(props) => {
            let mut m = Map::new();
            for prop in *props {
                if prop.required {
                    m.insert(prop.name.to_string(), create(&prop.schema));
                }
            }
            Value::Object(m)
        }
        Tb::Rec(_) => json!({}),
        Tb::NumericQuery { minimum, .. } => minimum.map(|m| json!(m)).unwrap_or(json!(0)),
    }
}

/// mapValueError summary strings.
fn map_summary(error: &VError) -> String {
    let property: String = {
        let p = error.path.strip_prefix('/').unwrap_or(&error.path);
        p.replace('/', ".")
    };
    let is_root = error.path.is_empty();
    match error.type_code {
        42 => {
            if is_root { "Value should not be provided".into() }
            else { format!("Property '{property}' should not be provided") }
        }
        45 => {
            if is_root { "Value is missing".into() }
            else { format!("Property '{property}' is missing") }
        }
        50 => {
            let quote = error.message.find('\'').unwrap_or(0);
            let end = error.message[quote + 1..].find('\'').map(|i| quote + 1 + i).unwrap_or(error.message.len());
            let format = &error.message[quote + 1..end];
            if is_root { "Value should be an email".into() }
            else { format!("Property '{property}' should be {format}") }
        }
        54 => {
            // "Expected string" → "Expected property 'x' to be string but found: v"
            let head = error.message.get(..9).unwrap_or(&error.message).trim();
            let tail = error.message.get(8..).unwrap_or("").trim();
            format!("{head} property '{property}' to be {tail} but found: {}", js_display(&error.value))
        }
        62 => {
            let union = error
                .schema
                .get("anyOf")
                .and_then(Value::as_array)
                .map(|variants| {
                    variants
                        .iter()
                        .map(|v| {
                            let name = v
                                .get("format")
                                .or_else(|| v.get("type"))
                                .and_then(Value::as_str)
                                .unwrap_or("unknown");
                            format!("'{name}'")
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            if is_root { format!("Value should be one of {union}") }
            else { format!("Property '{property}' should be one of: {union}") }
        }
        _ => error.message.clone(),
    }
}

fn error_json(error: &VError) -> Value {
    let summary = map_summary(error);
    let mut m = Map::new();
    let default_case = !matches!(error.type_code, 42 | 45 | 50 | 62) && error.type_code != 54;
    // default case emits `{summary, ...error}` — summary key comes first
    if default_case {
        m.insert("summary".into(), Value::String(summary.clone()));
    }
    m.insert("type".into(), json!(error.type_code));
    m.insert("schema".into(), error.schema.clone());
    m.insert("path".into(), Value::String(error.path.clone()));
    if error.value.is_present() {
        m.insert("value".into(), error.value.as_json());
    }
    m.insert("message".into(), Value::String(error.message.clone()));
    m.insert("errors".into(), Value::Array(error.nested.clone()));
    if !default_case {
        m.insert("summary".into(), Value::String(summary));
    }
    Value::Object(m)
}

/// Validate a body (or query) against a schema. Returns the exact upstream
/// 422 response body (pretty-printed JSON string) on failure, or the cleaned
/// value on success.
pub fn validate_or_clean(on: &str, tb: &Tb, value: Value) -> Result<Value, String> {
    let cleaned = clean(tb, &value);
    let mut errors = Vec::new();
    visit(tb, "", &cleaned, &mut errors);
    if errors.is_empty() {
        return Ok(cleaned);
    }
    let first = &errors[0];
    let property = if first.path.is_empty() { "root" } else { first.path.as_str() };
    let envelope = json!({
        "type": "validation",
        "on": on,
        "property": property,
        "message": first.message,
        "summary": map_summary(first),
        "expected": create(tb),
        "found": cleaned,
        "errors": errors.iter().map(error_json).collect::<Vec<_>>(),
    });
    Err(serde_json::to_string_pretty(&envelope).unwrap_or_default())
}


/// Static string-literal unions (t.Union of t.Literal) and element-type
/// statics — declared as statics so schemas can be `const`-composed.
/// (`&CONST` is a temporary in Rust; `&STATIC` is a real 'static reference.)
pub mod dto {
    use super::*;

    static ORDER: [Tb; 2] = [Tb::Lit("ASC"), Tb::Lit("DESC")];
    static PROTOCOL: [Tb; 2] = [Tb::Lit("http"), Tb::Lit("websocket")];
    static HTTP_METHOD: [Tb; 7] = [
        Tb::Lit("GET"), Tb::Lit("POST"), Tb::Lit("PUT"), Tb::Lit("PATCH"),
        Tb::Lit("DELETE"), Tb::Lit("HEAD"), Tb::Lit("OPTIONS"),
    ];
    static HTTP_BODY_TYPE: [Tb; 7] = [
        Tb::Lit("none"), Tb::Lit("json"), Tb::Lit("graphql"), Tb::Lit("text"),
        Tb::Lit("form-urlencoded"), Tb::Lit("multipart"), Tb::Lit("binary"),
    ];
    static HTTP_AUTH_TYPE: [Tb; 5] = [
        Tb::Lit("inherit"), Tb::Lit("none"), Tb::Lit("bearer"),
        Tb::Lit("apikey"), Tb::Lit("basic"),
    ];
    static APIKEY_IN: [Tb; 2] = [Tb::Lit("header"), Tb::Lit("query")];
    static CAPTURE_TARGET: [Tb; 3] = [Tb::Lit("code"), Tb::Lit("notes"), Tb::Lit("http")];
    static CAPTURE_METHOD: [Tb; 5] = [
        Tb::Lit("GET"), Tb::Lit("POST"), Tb::Lit("PUT"), Tb::Lit("PATCH"), Tb::Lit("DELETE"),
    ];
    static IMPORT_SOURCE: [Tb; 5] = [
        Tb::Lit("github-gists"), Tb::Lit("obsidian"), Tb::Lit("raycast-snippets"),
        Tb::Lit("snippetslab"), Tb::Lit("vscode-snippets"),
    ];
    static IMPORT_SPACE: [Tb; 2] = [Tb::Lit("code"), Tb::Lit("notes")];
    static FILE_ENCODING: [Tb; 2] = [Tb::Lit("text"), Tb::Lit("base64")];
    static DOCTOR_SPACE: [Tb; 6] = [
        Tb::Lit("code"), Tb::Lit("notes"), Tb::Lit("http"),
        Tb::Lit("drawings"), Tb::Lit("math"), Tb::Lit("devtools"),
    ];
    static POST_RESPONSE_ORDER: [Tb; 2] = [
        Tb::Lit("parent-first"), Tb::Lit("child-first"),
    ];
    static FORM_TYPE: [Tb; 2] = [Tb::Lit("text"), Tb::Lit("file")];
    static PROTOCOL_VERSION: [Tb; 3] = [
        Tb::Lit("http1"), Tb::Lit("auto"), Tb::Lit("http2"),
    ];
    static PROPERTY_DUE: [Tb; 2] = [Tb::Lit("today"), Tb::Lit("upcoming")];

    static NUM_NULL: [Tb; 2] = [
        Tb::Num { integer: false, minimum: None, maximum: None, multiple_of: None },
        Tb::Null,
    ];
    static STR_NULL: [Tb; 2] = [
        Tb::Str { format: None, min_length: None, max_length: None, pattern: None },
        Tb::Null,
    ];
    static ID_NULL: [Tb; 2] = [
        Tb::Num { integer: false, minimum: None, maximum: None, multiple_of: None },
        Tb::Null,
    ];

    // element-type statics for t.Array(...) and t.Record(...) schemas
    static ELEM_STR: Tb = s();
    static ELEM_NUM: Tb = n();
    static ELEM_CONTENT_ID: Tb = Tb::Num {
        integer: false, minimum: Some(1.0), maximum: None, multiple_of: Some(1.0),
    };
    static ELEM_ANY: Tb = Tb::Any;
    static DOCTOR_SPACE_UNION: Tb = u(&DOCTOR_SPACE);

    static HEADER_ENTRY_PROPS: &[TbProp] = &[
        req("key", s()),
        req("value", s()),
        opt("description", s()),
        opt("enabled", b()),
        ];
    static HEADER_ENTRY: Tb = obj(HEADER_ENTRY_PROPS);
    static QUERY_ENTRY_PROPS: &[TbProp] = &[
        req("key", s()),
        req("value", s()),
        opt("description", s()),
        opt("enabled", b()),
        ];
    static QUERY_ENTRY: Tb = obj(QUERY_ENTRY_PROPS);
    static FORM_ENTRY_PROPS: &[TbProp] = &[
        opt("enabled", b()),
        opt("description", s()),
        req("key", s()),
        req("type", u(&FORM_TYPE)),
        req("value", s()),
        ];
    static FORM_ENTRY: Tb = obj(FORM_ENTRY_PROPS);
    static COLLECTION_ENTRY_PROPS: &[TbProp] = &[
        req("key", s()),
        req("value", s()),
        opt("enabled", b()),
        opt("description", s()),
        ];
    static COLLECTION_ENTRY: Tb = obj(COLLECTION_ENTRY_PROPS);
    static DOCTOR_DECISION_PROPS: &[TbProp] = &[
        req("groupId", s()),
        req("keepPath", s()),
        ];
    static DOCTOR_DECISION: Tb = obj(DOCTOR_DECISION_PROPS);
    static IMPORT_FILE_PROPS: &[TbProp] = &[
        req("content", s()),
        opt("encoding", u(&FILE_ENCODING)),
        req("name", s()),
        opt("relativePath", s()),
        ];
    static IMPORT_FILE: Tb = obj(IMPORT_FILE_PROPS);
    static HTTP_IMPORT_FILE_PROPS: &[TbProp] = &[
        req("content", s()),
        opt("encoding", u(&FILE_ENCODING)),
        req("name", s()),
        ];
    static HTTP_IMPORT_FILE: Tb = obj(HTTP_IMPORT_FILE_PROPS);

    const FLAG: Tb = num_range(0.0, 1.0);

    static HTTP_AUTH_PROPS: &[TbProp] = &[
        req("type", u(&HTTP_AUTH_TYPE)),
        opt("key", s()),
        opt("value", s()),
        opt("in", u(&APIKEY_IN)),
        opt("token", s()),
        opt("username", s()),
        opt("password", s()),
        ];
    const HTTP_AUTH: Tb = obj(HTTP_AUTH_PROPS);
    static COLLECTION_AUTH_PROPS: &[TbProp] = &[
        req("type", u(&HTTP_AUTH_TYPE)),
        opt("key", s()),
        opt("value", s()),
        opt("in", u(&APIKEY_IN)),
        opt("token", s()),
        opt("username", s()),
        opt("password", s()),
        ];
    const COLLECTION_AUTH: Tb = obj(COLLECTION_AUTH_PROPS);
    static CAPTURE_SOURCE_PROPS: &[TbProp] = &[
        opt("title", s()),
        opt("url", s()),
        opt("capturedAt", n()),
        ];
    const CAPTURE_SOURCE: Tb = obj(CAPTURE_SOURCE_PROPS);
    static RUNTIME_TRANSPORT_PROPS: &[TbProp] = &[
        opt("timeoutMs", Tb::Num { integer: false, minimum: Some(0.0), maximum: Some(2147483647.0), multiple_of: Some(1.0) }),
        opt("maxResponseBytes", Tb::Num { integer: false, minimum: Some(0.0), maximum: Some(9007199254740991.0), multiple_of: Some(1.0) }),
        opt("protocolVersion", u(&PROTOCOL_VERSION)),
        opt("encodeUrl", b()),
        opt("followOriginalHttpMethod", b()),
        opt("followAuthorizationHeader", b()),
        opt("removeRefererHeaderOnRedirect", b()),
        opt("followRedirects", b()),
        opt("maxRedirects", Tb::Num { integer: false, minimum: Some(0.0), maximum: Some(100.0), multiple_of: Some(1.0) }),
        opt("skipCertificateVerification", b()),
        ];
    const RUNTIME_TRANSPORT: Tb = obj(RUNTIME_TRANSPORT_PROPS);
    static COLLECTION_CONFIG_PROPS: &[TbProp] = &[
        opt("postResponseOrder", u(&POST_RESPONSE_ORDER)),
        req("documentation", str_max(1048576)),
        req("version", str_max(256)),
        req("headers", arr_max(&COLLECTION_ENTRY, 1000)),
        req("variables", arr_max(&COLLECTION_ENTRY, 1000)),
        req("auth", COLLECTION_AUTH),
        opt("runtime", RUNTIME_TRANSPORT),
        ];
    const COLLECTION_CONFIG: Tb = obj(COLLECTION_CONFIG_PROPS);

    static SNIPPETS_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("folderId", u(&NUM_NULL)),
        ];
    pub const SNIPPETS_ADD: Tb = obj(SNIPPETS_ADD_PROPS);
    static SNIPPETS_UPDATE_PROPS: &[TbProp] = &[
        opt("name", s()),
        opt("folderId", u(&NUM_NULL)),
        opt("description", u(&STR_NULL)),
        opt("isDeleted", FLAG),
        opt("isFavorites", FLAG),
        ];
    pub const SNIPPETS_UPDATE: Tb = obj(SNIPPETS_UPDATE_PROPS);
    static SNIPPET_CONTENTS_ADD_PROPS: &[TbProp] = &[
        req("label", s()),
        req("value", u(&STR_NULL)),
        req("language", s()),
        ];
    pub const SNIPPET_CONTENTS_ADD: Tb = obj(SNIPPET_CONTENTS_ADD_PROPS);
    static SNIPPET_CONTENTS_UPDATE_PROPS: &[TbProp] = &[
        opt("label", s()),
        opt("value", u(&STR_NULL)),
        opt("language", s()),
        ];
    pub const SNIPPET_CONTENTS_UPDATE: Tb = obj(SNIPPET_CONTENTS_UPDATE_PROPS);
    static SNIPPET_CONTENTS_ORDER_PROPS: &[TbProp] = &[
        req("contentIds", arr(&ELEM_CONTENT_ID)),
        ];
    pub const SNIPPET_CONTENTS_ORDER: Tb = obj(SNIPPET_CONTENTS_ORDER_PROPS);

    static FOLDERS_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("parentId", u(&NUM_NULL)),
        ];
    pub const FOLDERS_ADD: Tb = obj(FOLDERS_ADD_PROPS);
    static FOLDERS_UPDATE_PROPS: &[TbProp] = &[
        opt("name", s()),
        opt("icon", u(&STR_NULL)),
        opt("defaultLanguage", s()),
        opt("parentId", u(&NUM_NULL)),
        opt("isOpen", FLAG),
        opt("orderIndex", n()),
        ];
    pub const FOLDERS_UPDATE: Tb = obj(FOLDERS_UPDATE_PROPS);

    pub const TAGS_ADD: Tb = obj(&[req("name", s())]);

    static NOTES_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("folderId", u(&NUM_NULL)),
        opt("properties", Tb::Rec(&ELEM_ANY)),
        ];
    pub const NOTES_ADD: Tb = obj(NOTES_ADD_PROPS);
    static NOTES_UPDATE_PROPS: &[TbProp] = &[
        opt("name", s()),
        opt("folderId", u(&NUM_NULL)),
        opt("description", u(&STR_NULL)),
        opt("isDeleted", FLAG),
        opt("isFavorites", FLAG),
        ];
    pub const NOTES_UPDATE: Tb = obj(NOTES_UPDATE_PROPS);
    pub const NOTES_CONTENT_UPDATE: Tb = obj(&[req("content", s())]);
    static NOTE_PROPERTIES_UPDATE_PROPS: &[TbProp] = &[
        opt("properties", Tb::Rec(&ELEM_ANY)),
        opt("unset", arr(&ELEM_STR)),
        ];
    pub const NOTE_PROPERTIES_UPDATE: Tb = obj(NOTE_PROPERTIES_UPDATE_PROPS);

    static NOTE_FOLDERS_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("parentId", u(&NUM_NULL)),
        ];
    pub const NOTE_FOLDERS_ADD: Tb = obj(NOTE_FOLDERS_ADD_PROPS);
    static NOTE_FOLDERS_UPDATE_PROPS: &[TbProp] = &[
        opt("name", s()),
        opt("icon", u(&STR_NULL)),
        opt("parentId", u(&NUM_NULL)),
        opt("isOpen", FLAG),
        opt("orderIndex", n()),
        ];
    pub const NOTE_FOLDERS_UPDATE: Tb = obj(NOTE_FOLDERS_UPDATE_PROPS);

    pub const NOTE_TAGS_ADD: Tb = obj(&[req("name", s())]);
    pub const NOTE_TAGS_UPDATE: Tb = obj(&[req("name", s())]);

    static CAPTURE_REQUEST_PROPS: &[TbProp] = &[
        req("target", u(&CAPTURE_TARGET)),
        opt("name", s()),
        opt("folderId", u(&NUM_NULL)),
        opt("text", s()),
        opt("markdown", s()),
        opt("url", s()),
        opt("pageTitle", s()),
        opt("suggestedName", s()),
        opt("sourceTitle", s()),
        opt("sourceUrl", s()),
        opt("contextLabel", s()),
        opt("language", s()),
        opt("method", u(&CAPTURE_METHOD)),
        opt("source", CAPTURE_SOURCE),
        ];
    pub const CAPTURE_REQUEST: Tb = obj(CAPTURE_REQUEST_PROPS);

    static VAULT_DOCTOR_INPUT_PROPS: &[TbProp] = &[
        opt("decisions", arr(&DOCTOR_DECISION)),
        opt("spaces", arr(&DOCTOR_SPACE_UNION)),
        ];
    pub const VAULT_DOCTOR_INPUT: Tb = obj(VAULT_DOCTOR_INPUT_PROPS);

    static IMPORT_INPUT_PROPS: &[TbProp] = &[
        opt("files", arr(&IMPORT_FILE)),
        opt("source", u(&IMPORT_SOURCE)),
        opt("space", u(&IMPORT_SPACE)),
        opt("url", s()),
        ];
    pub const IMPORT_INPUT: Tb = obj(IMPORT_INPUT_PROPS);

    static HTTP_IMPORT_PREVIEW_PROPS: &[TbProp] = &[
        req("files", arr(&HTTP_IMPORT_FILE)),
        ];
    pub const HTTP_IMPORT_PREVIEW: Tb = obj(HTTP_IMPORT_PREVIEW_PROPS);
    static HTTP_IMPORT_APPLY_PROPS: &[TbProp] = &[
        req("files", arr(&HTTP_IMPORT_FILE)),
        opt("selectedCollectionIndexes", arr(&ELEM_NUM)),
        opt("selectedEnvironmentIndexes", arr(&ELEM_NUM)),
        ];
    pub const HTTP_IMPORT_APPLY: Tb = obj(HTTP_IMPORT_APPLY_PROPS);

    static HTTP_REQUESTS_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("folderId", u(&NUM_NULL)),
        opt("protocol", u(&PROTOCOL)),
        opt("method", u(&HTTP_METHOD)),
        opt("url", s()),
        ];
    static RUNTIME_VERSION: [Tb; 2] = [Tb::LitNum(1.0), Tb::LitNum(2.0)];
    static EXTRACTION_SOURCE: [Tb; 2] = [Tb::Lit("json"), Tb::Lit("header")];
    static ASSERTION_SOURCE: [Tb; 4] = [
        Tb::Lit("json"), Tb::Lit("header"), Tb::Lit("status"), Tb::Lit("durationMs"),
    ];
    static ASSERTION_OPERATOR: [Tb; 23] = [
        Tb::Lit("eq"), Tb::Lit("neq"), Tb::Lit("exists"), Tb::Lit("contains"),
        Tb::Lit("gt"), Tb::Lit("gte"), Tb::Lit("lt"), Tb::Lit("lte"),
        Tb::Lit("notContains"), Tb::Lit("startsWith"), Tb::Lit("endsWith"),
        Tb::Lit("matches"), Tb::Lit("notMatches"), Tb::Lit("length"),
        Tb::Lit("between"), Tb::Lit("in"), Tb::Lit("notIn"),
        Tb::Lit("isString"), Tb::Lit("isNumber"), Tb::Lit("isBoolean"),
        Tb::Lit("isArray"), Tb::Lit("isObject"), Tb::Lit("isNull"),
    ];
    static EXPECTED_ITEM: Tb = Tb::Union(&[s(), n(), b(), Tb::Null]);
    const EXPECTED_ARR: Tb = Tb::Arr { items: &EXPECTED_ITEM, min_items: None, max_items: Some(1000) };
    static EXPECTED_UNION: [Tb; 5] = [
        s(), n(), b(), Tb::Null, EXPECTED_ARR,
    ];
    static RUNTIME_EXTRACTION: Tb = obj(EXTRACTION_PROPS);
    static EXTRACTION_PROPS: &[TbProp] = &[
        req("name", s()),
        req("source", u(&EXTRACTION_SOURCE)),
        req("path", s()),
    ];
    static RUNTIME_ASSERTION: Tb = obj(ASSERTION_PROPS);
    static ASSERTION_PROPS: &[TbProp] = &[
        req("name", s()),
        req("source", u(&ASSERTION_SOURCE)),
        opt("path", s()),
        req("operator", u(&ASSERTION_OPERATOR)),
        opt("expected", u(&EXPECTED_UNION)),
    ];
    static RUNTIME_SCRIPTS_PROPS: &[TbProp] = &[
        req("preRequest", str_max(65536)),
        req("postResponse", str_max(65536)),
    ];
    const RUNTIME_SCRIPTS: Tb = obj(RUNTIME_SCRIPTS_PROPS);
    static HTTP_RUNTIME_PROPS: &[TbProp] = &[
        opt("transport", RUNTIME_TRANSPORT),
        opt("scripts", RUNTIME_SCRIPTS),
        req("version", u(&RUNTIME_VERSION)),
        req("extractions", arr_max(&RUNTIME_EXTRACTION, 100)),
        req("assertions", arr_max(&RUNTIME_ASSERTION, 100)),
    ];
    const HTTP_RUNTIME: Tb = obj(HTTP_RUNTIME_PROPS);
    static HTTP_RUNTIME_SAVE_PROPS: &[TbProp] = &[
        req("runtime", HTTP_RUNTIME),
    ];
    pub const HTTP_RUNTIME_SAVE: Tb = obj(HTTP_RUNTIME_SAVE_PROPS);

    pub const HTTP_REQUESTS_ADD: Tb = obj(HTTP_REQUESTS_ADD_PROPS);
    static HTTP_REQUESTS_UPDATE_PROPS: &[TbProp] = &[
        opt("expectedRevision", s()),
        opt("name", s()),
        opt("folderId", u(&NUM_NULL)),
        opt("isDeleted", FLAG),
        opt("isFavorites", FLAG),
        opt("protocol", u(&PROTOCOL)),
        opt("method", u(&HTTP_METHOD)),
        opt("url", s()),
        opt("headers", arr(&HEADER_ENTRY)),
        opt("query", arr(&QUERY_ENTRY)),
        opt("bodyType", u(&HTTP_BODY_TYPE)),
        opt("body", u(&STR_NULL)),
        opt("formData", arr(&FORM_ENTRY)),
        opt("auth", HTTP_AUTH),
        opt("description", s()),
        ];
    pub const HTTP_REQUESTS_UPDATE: Tb = obj(HTTP_REQUESTS_UPDATE_PROPS);

    static HTTP_FOLDERS_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("icon", u(&STR_NULL)),
        opt("parentId", u(&NUM_NULL)),
        ];
    pub const HTTP_FOLDERS_ADD: Tb = obj(HTTP_FOLDERS_ADD_PROPS);
    static HTTP_FOLDERS_UPDATE_PROPS: &[TbProp] = &[
        opt("collectionConfig", COLLECTION_CONFIG),
        opt("name", s()),
        opt("icon", u(&STR_NULL)),
        opt("parentId", u(&NUM_NULL)),
        opt("isOpen", FLAG),
        opt("orderIndex", n()),
        ];
    pub const HTTP_FOLDERS_UPDATE: Tb = obj(HTTP_FOLDERS_UPDATE_PROPS);

    const ENV_VARS: Tb = Tb::Rec(&ELEM_STR);
    static HTTP_ENVIRONMENTS_ADD_PROPS: &[TbProp] = &[
        req("name", s()),
        opt("variables", ENV_VARS),
        ];
    pub const HTTP_ENVIRONMENTS_ADD: Tb = obj(HTTP_ENVIRONMENTS_ADD_PROPS);
    static HTTP_ENVIRONMENTS_UPDATE_PROPS: &[TbProp] = &[
        opt("name", s()),
        opt("variables", ENV_VARS),
        ];
    pub const HTTP_ENVIRONMENTS_UPDATE: Tb = obj(HTTP_ENVIRONMENTS_UPDATE_PROPS);
    static HTTP_ENVIRONMENTS_SET_ACTIVE_PROPS: &[TbProp] = &[
        req("id", u(&ID_NULL)),
        ];
    pub const HTTP_ENVIRONMENTS_SET_ACTIVE: Tb = obj(HTTP_ENVIRONMENTS_SET_ACTIVE_PROPS);

    static INTERNAL_LINKS_RESOLVE_PROPS: &[TbProp] = &[
        req("titles", arr_max(&ELEM_STR, 500)),
        ];
    pub const INTERNAL_LINKS_RESOLVE: Tb = obj(INTERNAL_LINKS_RESOLVE_PROPS);

    // query schemas — validated after elysia's query decode (string→number
    // coercion); query params not in the schema are dropped by cleaning
    const CQ_SEARCH: TbProp = opt("search", s());
    const CQ_SORT: TbProp = opt("sort", s());
    const CQ_ORDER: TbProp = opt("order", u(&ORDER));
    static SNIPPETS_QUERY_PROPS: &[TbProp] = &[
        CQ_SEARCH, CQ_SORT, CQ_ORDER,
        opt("searchNameOnly", num_q(Some(0.0), Some(1.0))),
        opt("folderId", num_q(None, None)),
        opt("tagId", num_q(None, None)),
        opt("isFavorites", num_q(Some(0.0), Some(1.0))),
        opt("isDeleted", num_q(Some(0.0), Some(1.0))),
        opt("isInbox", num_q(Some(0.0), Some(1.0))),
        ];
    pub const SNIPPETS_QUERY: Tb = obj(SNIPPETS_QUERY_PROPS);
    static NOTES_QUERY_PROPS: &[TbProp] = &[
        CQ_SEARCH, CQ_SORT, CQ_ORDER,
        opt("searchNameOnly", num_q(Some(0.0), Some(1.0))),
        opt("folderId", num_q(None, None)),
        opt("tagId", num_q(None, None)),
        opt("isFavorites", num_q(Some(0.0), Some(1.0))),
        opt("isDeleted", num_q(Some(0.0), Some(1.0))),
        opt("isInbox", num_q(Some(0.0), Some(1.0))),
        opt("propertyDue", u(&PROPERTY_DUE)),
        opt("propertyStatus", s()),
        opt("propertyStatusNot", s()),
        opt("propertyType", s()),
        opt("hideCompletedTasks", num_q(Some(0.0), Some(1.0))),
        ];
    pub const NOTES_QUERY: Tb = obj(NOTES_QUERY_PROPS);
    static HTTP_REQUESTS_QUERY_PROPS: &[TbProp] = &[
        CQ_SEARCH, CQ_SORT, CQ_ORDER,
        opt("searchNameOnly", num_q(Some(0.0), Some(1.0))),
        opt("folderId", num_q(None, None)),
        opt("isFavorites", num_q(Some(0.0), Some(1.0))),
        opt("isDeleted", num_q(Some(0.0), Some(1.0))),
        opt("isInbox", num_q(Some(0.0), Some(1.0))),
        ];
    pub const HTTP_REQUESTS_QUERY: Tb = obj(HTTP_REQUESTS_QUERY_PROPS);
}


/// Full upstream query pipeline: clean -> schema-validate (422 'query'
/// envelope) -> transform-decode pass. Elysia wraps each t.Number query prop
/// in a union(numeric-string, number); after the union accepts a numeric
/// string the decode step coerces it and re-checks the number constraints,
/// failing with a distinct `on:"property"` envelope (no `expected` key).
pub fn validate_query_body(tb: &Tb, params: &Map<String, Value>) -> Result<(), String> {
    let cleaned = match validate_or_clean("query", tb, Value::Object(params.clone())) {
        Ok(cleaned) => cleaned,
        Err(envelope) => return Err(envelope),
    };
    if let (Tb::Obj(props), Value::Object(map)) = (tb, &cleaned) {
        for prop in *props {
            if let Tb::NumericQuery { minimum, maximum, multiple_of } = &prop.schema {
                let Some(Value::String(text)) = map.get(prop.name) else {
                    continue;
                };
                let number = js_parse_number(text).unwrap_or(0.0);
                let inner = Tb::Num {
                    integer: false,
                    minimum: *minimum,
                    maximum: *maximum,
                    multiple_of: *multiple_of,
                };
                let mut errors = Vec::new();
                visit(&inner, "", &Value::from(number), &mut errors);
                if let Some(first) = errors.into_iter().next() {
                    let envelope = json!({
                        "type": "validation",
                        "on": "property",
                        "property": "root",
                        "message": first.message,
                        "summary": map_summary(&first),
                        "found": number,
                        "errors": [error_json(&first)],
                    });
                    return Err(serde_json::to_string_pretty(&envelope).unwrap_or_default());
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SNIPPETS_ADD: Tb = obj(&[
        req("name", s()),
        opt("folderId", u(&[n(), nil()])),
    ]);

    #[test]
    fn missing_required_string() {
        let err = validate_or_clean("body", &SNIPPETS_ADD, json!({})).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["type"], "validation");
        assert_eq!(env["on"], "body");
        assert_eq!(env["property"], "/name");
        assert_eq!(env["message"], "Expected string");
        assert_eq!(
            env["summary"],
            "Expected property 'name' to be string but found: undefined"
        );
        assert_eq!(env["expected"], json!({"name": ""}));
        assert_eq!(env["found"], json!({}));
        let errors = env["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0]["type"], 54);
        assert_eq!(errors[0]["path"], "/name");
        assert!(errors[0].get("value").is_none());
    }

    #[test]
    fn union_violation() {
        let err = validate_or_clean("body", &SNIPPETS_ADD, json!({"name":"x","folderId":"abc"})).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["message"], "Expected union value");
        assert_eq!(env["summary"], "Property 'folderId' should be one of: 'number', 'null'");
        let e = &env["errors"][0];
        assert_eq!(e["type"], 62);
        assert_eq!(e["value"], "abc");
        assert_eq!(e["errors"].as_array().unwrap().len(), 2);
        assert_eq!(e["errors"][0]["iterator"], json!({}));
    }

    #[test]
    fn extra_keys_are_cleaned() {
        let cleaned =
            validate_or_clean("body", &SNIPPETS_ADD, json!({"name":"x","extra":1})).unwrap();
        assert_eq!(cleaned, json!({"name":"x"}));
    }

    #[test]
    fn non_object_becomes_empty() {
        let err = validate_or_clean("body", &SNIPPETS_ADD, json!("abc")).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["found"], json!({}));
    }

    #[test]
    fn multi_error_order() {
        const CONTENTS: Tb = obj(&[
            req("label", s()),
            req("value", u(&[s(), nil()])),
            req("language", s()),
        ]);
        let err = validate_or_clean("body", &CONTENTS, json!({})).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["property"], "/value");
        let types: Vec<u64> = env["errors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["type"].as_u64().unwrap())
            .collect();
        assert_eq!(types, vec![45, 54, 62, 54]);
    }

    #[test]
    fn number_maximum() {
        const UPDATE: Tb = obj(&[opt("isFavorites", num_range(0.0, 1.0))]);
        let err = validate_or_clean("body", &UPDATE, json!({"isFavorites":5})).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["message"], "Expected number to be less or equal to 1");
        let e = &env["errors"][0];
        assert_eq!(e["type"], 38);
        // default mapValueError case puts summary first
        let keys: Vec<&String> = e.as_object().unwrap().keys().collect();
        assert_eq!(keys[0], "summary");
        assert_eq!(e["schema"], json!({"minimum":0,"maximum":1,"type":"number"}));
    }

    #[test]
    fn literal_union_schema() {
        let tb = str_enum(&["GET", "POST"]);
        let props: &'static [TbProp] =
            Box::leak(Box::new([TbProp { name: "method", schema: tb, required: false }]));
        let schema = Box::leak(Box::new(obj(props)));
        let err = validate_or_clean("body", schema, json!({"method":"FLY"})).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["errors"][0]["schema"]["anyOf"][0], json!({"const":"GET","type":"string"}));
        assert_eq!(env["summary"], "Property 'method' should be one of: 'string', 'string'");
    }

    #[test]
    fn record_value_descent() {
        let props: &'static [TbProp] = Box::leak(Box::new([
            req("name", s()),
            opt("variables", Tb::Rec(Box::leak(Box::new(s())))),
        ]));
        let schema = Box::leak(Box::new(obj(props)));
        let err = validate_or_clean("body", schema, json!({"name":"x","variables":{"a":5}})).unwrap_err();
        let env: Value = serde_json::from_str(&err).unwrap();
        assert_eq!(env["property"], "/variables/a");
        assert_eq!(env["summary"], "Expected property 'variables.a' to be string but found: 5");
    }
}
