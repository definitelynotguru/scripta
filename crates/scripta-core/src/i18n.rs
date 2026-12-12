//! Localization subsystem mirroring massCode's i18next setup: flattened
//! dot-path keys across the devtools/menu/messages/preferences/ui namespaces,
//! per-key fallback to en_US, and a locale resolver that accepts either a
//! stored preference or a system-language guess.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::locale_data::{LOCALES, LOCALE_NAMES};

static CATALOGS: OnceLock<HashMap<(String, String), HashMap<String, String>>> = OnceLock::new();

fn flatten(prefix: &str, value: &serde_json::Value, out: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                flatten(&key, v, out);
            }
        }
        serde_json::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        _ => {}
    }
}

fn catalogs() -> &'static HashMap<(String, String), HashMap<String, String>> {
    CATALOGS.get_or_init(|| {
        let mut all = HashMap::new();
        for (locale, ns, raw) in LOCALES {
            let parsed: serde_json::Value = serde_json::from_str(raw).unwrap_or(serde_json::Value::Null);
            let mut flat = HashMap::new();
            flatten("", &parsed, &mut flat);
            all.insert((locale.to_string(), ns.to_string()), flat);
        }
        all
    })
}

/// Resolve a stored preference or system language into a supported locale id,
/// mirroring massCode's `resolveLanguage` plus its system-locale matching:
/// exact id, then same-language prefix (e.g. `de`/`de_AT` -> `de_DE`),
/// else en_US.
pub fn resolve_locale(value: Option<&str>) -> &'static str {
    if let Some(raw) = value {
        let cleaned = raw.trim().replace('-', "_");
        if let Some((id, _)) = LOCALE_NAMES.iter().find(|(id, _)| *id == cleaned) {
            return id;
        }
        let lang = cleaned.split('_').next().unwrap_or("");
        if let Some((id, _)) = LOCALE_NAMES.iter().find(|(id, _)| id.split('_').next() == Some(lang) && !lang.is_empty()) {
            return id;
        }
    }
    "en_US"
}

pub fn locale_names() -> &'static [(&'static str, &'static str)] {
    LOCALE_NAMES
}

/// Translate `key` (already namespace-qualified like `menu.app.quit`) in
/// `locale`, falling back per-key to en_US and finally to the key itself.
/// Translate with `{{variable}}` interpolation, matching i18next's
/// double-brace syntax massCode strings use.
pub fn translate_with(locale: &str, key: &str, vars: &[(&str, &str)]) -> String {
    let mut text = translate(locale, key);
    for (name, value) in vars {
        text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
}

pub fn translate(locale: &str, key: &str) -> String {
    let (ns, path) = key.split_once('.').unwrap_or(("ui", key));
    let cats = catalogs();
    let look = |loc: &str| cats.get(&(loc.to_string(), ns.to_string())).and_then(|m| m.get(path));
    let hit = look(locale).or_else(|| look("en_US"));
    match hit {
        // The catalogs are massCode's own translations with its brand baked in;
        // Scripta substitutes its own brand like a downstream fork would.
        Some(v) => v.replace("massCode", "Scripta"),
        None => key.to_string(),
    }
}

/// massCode-style system-locale detection for first-run defaulting.
pub fn system_locale() -> Option<String> {
    std::env::var("LC_ALL").ok().filter(|v| !v.is_empty())
        .or_else(|| std::env::var("LC_MESSAGES").ok()).filter(|v| !v.is_empty())
        .or_else(|| std::env::var("LANG").ok())
        .map(|v| v.split('.').next().unwrap_or("").to_string())
        .filter(|v| !v.is_empty())
}
