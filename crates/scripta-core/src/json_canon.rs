//! Canonical JSON serialization shared by the REST and MCP interfaces.
//!
//! `preserve_order` is enabled workspace-wide, so `serde_json::to_string`
//! emits keys in insertion order — meaning a naive hash of the serialized
//! form depends on the order keys happened to be inserted, not on content.
//! Both protocols expose content revisions to clients as validators, so they
//! must hash a canonical serialization: object keys sorted recursively,
//! compact separators, no whitespace.

use sha2::{Digest, Sha256};

pub fn canonical_json(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Object(map) => {
            let mut entries = map.iter().collect::<Vec<_>>();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let inner = entries
                .iter()
                .map(|(key, item)| {
                    format!(
                        "{}:{}",
                        serde_json::to_string(key).unwrap_or_default(),
                        canonical_json(item)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            format!("{{{inner}}}")
        }
        serde_json::Value::Array(items) => {
            let inner = items.iter().map(canonical_json).collect::<Vec<_>>().join(",");
            format!("[{inner}]")
        }
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

pub fn canonical_sha256(value: &serde_json::Value) -> String {
    format!("{:x}", Sha256::digest(canonical_json(value).as_bytes()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn canonical_json_sorts_keys_recursively() {
        let value = json!({ "z": 1, "a": { "y": 2, "b": 3 } });
        assert_eq!(super::canonical_json(&value), r#"{"a":{"b":3,"y":2},"z":1}"#);
    }

    #[test]
    fn canonical_sha256_is_insertion_order_independent() {
        let left = json!({ "a": 1, "b": 2 });
        let right = json!({ "b": 2, "a": 1 });
        assert_eq!(super::canonical_sha256(&left), super::canonical_sha256(&right));
    }
}
