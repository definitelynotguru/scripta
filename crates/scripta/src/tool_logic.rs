//! Pure tool logic: color/hash/hmac/lorem/case/password/transform generators, JSON diff/faker, XML/TOML conversion. No UI — extracted from main.rs.

use sha2::Digest;

use crate::theme::*;

fn slugify_text(input: &str) -> String {
    scripta_core::slugify::slugify_strict_lower(input)
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn json_xml(value: &serde_json::Value, name: &str, depth: usize, output: &mut String) {
    let indent = "  ".repeat(depth);
    match value {
        serde_json::Value::Object(map) => {
            output.push_str(&format!("{indent}<{name}>\n"));
            for (key, value) in map {
                let key = if key
                    .chars()
                    .next()
                    .is_some_and(|ch| ch.is_ascii_alphabetic())
                {
                    key.as_str()
                } else {
                    "item"
                };
                json_xml(value, key, depth + 1, output);
            }
            output.push_str(&format!("{indent}</{name}>\n"));
        }
        serde_json::Value::Array(values) => {
            output.push_str(&format!("{indent}<{name}>\n"));
            for value in values {
                json_xml(value, "item", depth + 1, output);
            }
            output.push_str(&format!("{indent}</{name}>\n"));
        }
        serde_json::Value::String(text) => {
            output.push_str(&format!("{indent}<{name}>{}</{name}>\n", xml_escape(text)));
        }
        other => output.push_str(&format!("{indent}<{name}>{other}</{name}>\n")),
    }
}

fn json_to_toml_value(value: &serde_json::Value) -> toml::Value {
    match value {
        serde_json::Value::Null => toml::Value::String("null".into()),
        serde_json::Value::Bool(value) => toml::Value::Boolean(*value),
        serde_json::Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                toml::Value::Integer(value)
            } else {
                toml::Value::Float(value.as_f64().unwrap_or_default())
            }
        }
        serde_json::Value::String(value) => toml::Value::String(value.clone()),
        serde_json::Value::Array(values) => {
            toml::Value::Array(values.iter().map(json_to_toml_value).collect())
        }
        serde_json::Value::Object(values) => toml::Value::Table(
            values
                .iter()
                .map(|(key, value)| (key.clone(), json_to_toml_value(value)))
                .collect(),
        ),
    }
}

fn analyze_color(input: &str) -> Result<String, String> {
    let hex = input.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return Err("Enter a #rrggbb color".into());
    }
    let value = |index: usize| {
        u8::from_str_radix(&hex[index..index + 2], 16).map_err(|_| "Invalid hex color".to_string())
    };
    let (r, g, b) = (value(0)?, value(2)?, value(4)?);
    let (rf, gf, bf) = (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    let saturation = if delta == 0.0 {
        0.0
    } else {
        delta / (1.0 - (2.0 * lightness - 1.0).abs())
    };
    let hue = if delta == 0.0 {
        0.0
    } else if max == rf {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    let hue = hue.rem_euclid(360.0);
    let brightness = max;
    let hsv_saturation = if max == 0.0 { 0.0 } else { delta / max };
    Ok([
        ("HEX", format!("#{hex}")),
        ("RGB", format!("rgb({r}, {g}, {b})")),
        (
            "HSL",
            format!(
                "hsl({}, {}%, {}%)",
                hue.round() as i32,
                (saturation * 100.0).round() as i32,
                (lightness * 100.0).round() as i32
            ),
        ),
        (
            "HSV",
            format!(
                "hsv({}, {}%, {}%)",
                hue.round() as i32,
                (hsv_saturation * 100.0).round() as i32,
                (brightness * 100.0).round() as i32
            ),
        ),
    ]
    .into_iter()
    .map(|(label, text)| format!("{label}:\n{text}"))
    .collect::<Vec<_>>()
    .join("\n\n"))
}

fn parse_numeric_list(inner: &str) -> Option<Vec<f32>> {
    inner
        .split(',')
        .map(|part| part.trim().trim_end_matches('%').parse::<f32>().ok())
        .collect()
}
pub(crate) fn parse_color_any(text: &str) -> Option<(u8, u8, u8, f32)> {
    let text = text.trim();
    let lower = text.to_lowercase();
    if let Some(hex) = text.strip_prefix('#').or(
        if lower.chars().all(|c| c.is_ascii_hexdigit()) && matches!(lower.len(), 3 | 4 | 6 | 8) {
            Some(text)
        } else {
            None
        },
    ) {
        let expand = |s: &str| -> Option<u8> {
            if s.len() == 1 {
                u8::from_str_radix(&format!("{s}{s}"), 16).ok()
            } else {
                u8::from_str_radix(s, 16).ok()
            }
        };
        let short = hex.len() <= 4;
        let step = if short { 1 } else { 2 };
        if hex.len() / step < 3 {
            return None;
        }
        let r = expand(&hex[0..step])?;
        let g = expand(&hex[step..step * 2])?;
        let b = expand(&hex[step * 2..step * 3])?;
        let a = if hex.len() >= step * 4 {
            f32::from(expand(&hex[step * 3..step * 4])?) / 255.0
        } else {
            1.0
        };
        return Some((r, g, b, a));
    }
    let (prefix, inner) = lower.split_once('(')?;
    let inner = inner.trim_end_matches(')');
    let parts = parse_numeric_list(inner)?;
    match prefix.trim() {
        "rgb" | "rgba" if parts.len() >= 3 => {
            let a = parts.get(3).copied().unwrap_or(1.0);
            Some((parts[0] as u8, parts[1] as u8, parts[2] as u8, a))
        }
        "hsl" | "hsla" if parts.len() >= 3 => {
            let (r, g, b) = hsl_to_rgb(parts[0], parts[1] / 100.0, parts[2] / 100.0);
            let a = parts.get(3).copied().unwrap_or(1.0);
            Some((r, g, b, a))
        }
        "hsv" | "hsva" if parts.len() >= 3 => {
            let (r, g, b) = hsv_to_rgb(parts[0], parts[1] / 100.0, parts[2] / 100.0);
            let a = parts.get(3).copied().unwrap_or(1.0);
            Some((r, g, b, a))
        }
        _ => None,
    }
}
pub(crate) fn format_color_fields(r: u8, g: u8, b: u8, a: f32) -> (String, String, String, String) {
    let ((hue, hsl_s, lightness), (_, hsv_s, value)) = rgb_to_hsl_hsv(r, g, b);
    let hex = if a < 1.0 {
        format!(
            "#{:02x}{:02x}{:02x}{:02x}",
            r,
            g,
            b,
            (a * 255.0).round() as u8
        )
    } else {
        format!("#{:02x}{:02x}{:02x}", r, g, b)
    };
    let rgb = if a < 1.0 {
        format!("rgba({}, {}, {}, {:.2})", r, g, b, a)
    } else {
        format!("rgb({r},{g},{b})")
    };
    let hsl = if a < 1.0 {
        format!(
            "hsla({}, {}%, {}%, {:.2})",
            hue.round() as i32,
            (hsl_s * 100.0).round() as i32,
            (lightness * 100.0).round() as i32,
            a
        )
    } else {
        format!(
            "hsl({}, {}%, {}%)",
            hue.round() as i32,
            (hsl_s * 100.0).round() as i32,
            (lightness * 100.0).round() as i32
        )
    };
    let hsv = if a < 1.0 {
        format!(
            "hsva({}, {}%, {}%, {:.2})",
            hue.round() as i32,
            (hsv_s * 100.0).round() as i32,
            (value * 100.0).round() as i32,
            a
        )
    } else {
        format!(
            "hsv({}, {}%, {}%)",
            hue.round() as i32,
            (hsv_s * 100.0).round() as i32,
            (value * 100.0).round() as i32
        )
    };
    (hex, rgb, hsl, hsv)
}

fn digest_hex<D: Digest>(input: &str) -> String {
    hex::encode(D::digest(input.as_bytes()))
}

fn hash_tool_output(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    [
        ("SHA-1", digest_hex::<sha1::Sha1>(input)),
        ("SHA-224", digest_hex::<sha2::Sha224>(input)),
        ("SHA-256", digest_hex::<sha2::Sha256>(input)),
        ("SHA-384", digest_hex::<sha2::Sha384>(input)),
        ("SHA-512", digest_hex::<sha2::Sha512>(input)),
        ("SHA-3", digest_hex::<sha3::Sha3_512>(input)),
        ("MD5", digest_hex::<md5::Md5>(input)),
        ("RIPEMD-160", digest_hex::<ripemd::Ripemd160>(input)),
    ]
    .into_iter()
    .map(|(label, value)| format!("{label}:\n{value}"))
    .collect::<Vec<_>>()
    .join("\n\n")
}

macro_rules! hmac_hex {
    ($digest:ty, $secret:expr, $input:expr) => {{
        use hmac::Mac as _;

        type HmacDigest = hmac::Hmac<$digest>;
        let mut mac = <HmacDigest as hmac::Mac>::new_from_slice(($secret).as_bytes())
            .expect("HMAC accepts keys of any length");
        mac.update(($input).as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }};
}

fn hmac_tool_output(input: &str, secret: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    [
        ("SHA-1", hmac_hex!(sha1::Sha1, secret, input)),
        ("SHA-224", hmac_hex!(sha2::Sha224, secret, input)),
        ("SHA-256", hmac_hex!(sha2::Sha256, secret, input)),
        ("SHA-384", hmac_hex!(sha2::Sha384, secret, input)),
        ("SHA-512", hmac_hex!(sha2::Sha512, secret, input)),
        ("SHA-3", hmac_hex!(sha3::Sha3_512, secret, input)),
        ("MD5", hmac_hex!(md5::Md5, secret, input)),
        ("RIPEMD-160", hmac_hex!(ripemd::Ripemd160, secret, input)),
    ]
    .into_iter()
    .map(|(label, value)| format!("{label}:\n{value}"))
    .collect::<Vec<_>>()
    .join("\n\n")
}

const JSON_GENERATOR_DEFAULT_SCHEMA: &str = r#"{
  "id": "string.uuid",
  "firstName": "person.firstName",
  "lastName": "person.lastName",
  "email": "internet.email",
  "_count": 3
}"#;

struct ToolJsonFaker(u64);

impl ToolJsonFaker {
    fn new() -> Self {
        let uuid = uuid::Uuid::new_v4().as_u128();
        Self((uuid as u64) ^ ((uuid >> 64) as u64) | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<'a>(&mut self, values: &'a [&'a str]) -> &'a str {
        values[(self.next() as usize) % values.len()]
    }

    fn number(&mut self, max: u64) -> u64 {
        self.next() % max
    }

    fn value(&mut self, kind: &str, row: usize) -> serde_json::Value {
        const FIRST: &[&str] = &[
            "Ava", "Liam", "Maya", "Noah", "Mina", "Oliver", "Sofia", "Ethan",
        ];
        const LAST: &[&str] = &[
            "Smith", "Patel", "Kim", "Garcia", "Brown", "Müller", "Rossi", "Dubois",
        ];
        const WORDS: &[&str] = &[
            "lorem",
            "ipsum",
            "dolor",
            "amet",
            "consectetur",
            "adipiscing",
            "integer",
            "sapien",
        ];
        const CITIES: &[&str] = &["Berlin", "Tokyo", "Paris", "New York", "Seoul", "London"];
        const COUNTRIES: &[&str] = &[
            "Germany",
            "Japan",
            "France",
            "United States",
            "Korea",
            "United Kingdom",
        ];
        const COMPANIES: &[&str] = &["Acme Corp", "Northwind", "Globex", "Initech", "Umbrella"];
        const PRODUCTS: &[&str] = &[
            "Notebook",
            "Keyboard",
            "Coffee Mug",
            "Desk Lamp",
            "Backpack",
        ];
        const DEPARTMENTS: &[&str] = &["Engineering", "Design", "Marketing", "Support", "Finance"];
        let first = self.pick(FIRST);
        let last = self.pick(LAST);
        let word = self.pick(WORDS);
        let string = |value: String| serde_json::Value::String(value);
        match kind {
            "custom.rowNumber" => serde_json::json!(row + 1),
            "string.uuid" => string(uuid::Uuid::new_v4().to_string()),
            "person.firstName" => string(first.into()),
            "person.lastName" => string(last.into()),
            "person.fullName" => string(format!("{first} {last}")),
            "person.sex" => string(self.pick(&["female", "male"]).into()),
            "person.jobTitle" => string(format!("{} Engineer", self.pick(DEPARTMENTS))),
            "internet.email" => string(format!(
                "{}.{}@example.com",
                first.to_lowercase(),
                last.to_lowercase().replace('ü', "u")
            )),
            "internet.username" => {
                string(format!("{}{}", first.to_lowercase(), self.number(10_000)))
            }
            "internet.password" => {
                string(uuid::Uuid::new_v4().simple().to_string()[..16].to_string())
            }
            "internet.url" => string(format!("https://{}.example", self.pick(WORDS))),
            "internet.ipv4" => string(format!("192.168.{}.{}", self.number(255), self.number(255))),
            "internet.ipv6" => string(format!("2001:db8::{:x}", self.number(65_535))),
            "internet.userAgent" => string("Mozilla/5.0 massCode JSON Generator".into()),
            "location.city" => string(self.pick(CITIES).into()),
            "location.country" => string(self.pick(COUNTRIES).into()),
            "location.streetAddress" => string(format!(
                "{} {} Street",
                self.number(999) + 1,
                self.pick(LAST)
            )),
            "location.zipCode" => string(format!("{:05}", self.number(100_000))),
            "location.latitude" => {
                serde_json::json!((self.number(1_800_000) as f64 / 10_000.0) - 90.0)
            }
            "location.longitude" => {
                serde_json::json!((self.number(3_600_000) as f64 / 10_000.0) - 180.0)
            }
            "finance.amount" => serde_json::json!(self.number(100_000) as f64 / 100.0),
            "finance.currencyCode" => {
                string(self.pick(&["USD", "EUR", "GBP", "JPY", "KRW"]).into())
            }
            "finance.creditCardNumber" => string(format!("4{:015}", self.number(999_999_999))),
            "finance.iban" => string(format!("DE{:020}", self.number(999_999_999))),
            "finance.bic" => string("DEUTDEFF".into()),
            "commerce.productName" => string(self.pick(PRODUCTS).into()),
            "commerce.price" => serde_json::json!((100 + self.number(20_000)) as f64 / 100.0),
            "commerce.department" => string(self.pick(DEPARTMENTS).into()),
            "company.name" => string(self.pick(COMPANIES).into()),
            "company.catchPhrase" => string(format!(
                "{} {} {}",
                word,
                self.pick(WORDS),
                self.pick(WORDS)
            )),
            "lorem.word" => string(word.into()),
            "lorem.sentence" => string(format!(
                "{} {} {} {}.",
                word,
                self.pick(WORDS),
                self.pick(WORDS),
                self.pick(WORDS)
            )),
            "lorem.paragraph" => string(format!(
                "{} {} {} {}. {} {} {}.",
                word,
                self.pick(WORDS),
                self.pick(WORDS),
                self.pick(WORDS),
                self.pick(WORDS),
                self.pick(WORDS),
                self.pick(WORDS)
            )),
            "date.past" | "date.future" | "date.recent" | "date.birthdate" => {
                let now = chrono::Utc::now();
                let days = self.number(if kind == "date.birthdate" {
                    20_000
                } else {
                    365
                }) as i64;
                let date = if kind == "date.future" {
                    now + chrono::Duration::days(days)
                } else {
                    now - chrono::Duration::days(days)
                };
                string(date.to_rfc3339())
            }
            "number.int" => serde_json::json!(self.number(100_000)),
            "number.float" => serde_json::json!(self.number(1_000_000) as f64 / 1000.0),
            "datatype.boolean" => serde_json::json!(self.number(2) == 1),
            "phone.number" => string(format!(
                "+1-555-{:03}-{:04}",
                self.number(999),
                self.number(10_000)
            )),
            "phone.imei" => string(format!("35{:013}", self.number(999_999_999))),
            "image.avatar" => string(format!(
                "https://cdn.jsdelivr.net/gh/faker-js/assets-person-portrait/{}.jpg",
                self.number(50)
            )),
            "image.url" => string(format!(
                "https://picsum.photos/seed/{}/640/480",
                self.number(10_000)
            )),
            _ => serde_json::Value::Null,
        }
    }
}

fn json_generator_tool_output(input: &str) -> String {
    let schema_text = if input.trim().is_empty() {
        JSON_GENERATOR_DEFAULT_SCHEMA
    } else {
        input.trim()
    };
    let schema = match serde_json::from_str::<serde_json::Value>(schema_text) {
        Ok(serde_json::Value::Object(schema)) => schema,
        Ok(_) => return "schema must be a JSON object mapping field names to faker types".into(),
        Err(error) => return format!("schema JSON error: {error}"),
    };
    let count = schema
        .get("_count")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(10)
        .clamp(1, 1000) as usize;
    let fields = schema
        .iter()
        .filter(|(name, _)| *name != "_count")
        .filter_map(|(name, kind)| kind.as_str().map(|kind| (name.clone(), kind.to_string())))
        .collect::<Vec<_>>();
    if fields.is_empty() {
        return String::new();
    }
    let mut faker = ToolJsonFaker::new();
    let rows = (0..count)
        .map(|row| {
            fields
                .iter()
                .map(|(name, kind)| (name.clone(), faker.value(kind, row)))
                .collect::<serde_json::Map<String, serde_json::Value>>()
        })
        .collect::<Vec<_>>();
    serde_json::to_string_pretty(&rows).unwrap_or_default()
}

fn json_diff_fragment(value: &serde_json::Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "<unprintable>".into())
}

fn diff_json_values(
    left: &serde_json::Value,
    right: &serde_json::Value,
    path: &str,
    output: &mut Vec<String>,
) {
    if output.len() >= 200 {
        return;
    }
    match (left, right) {
        (serde_json::Value::Object(left), serde_json::Value::Object(right)) => {
            for (key, left_value) in left {
                let child_path = format!("{path}.{key}");
                if let Some(right_value) = right.get(key) {
                    diff_json_values(left_value, right_value, &child_path, output);
                } else {
                    output.push(format!(
                        "removed {child_path}: {}",
                        json_diff_fragment(left_value)
                    ));
                }
            }
            for (key, right_value) in right {
                if !left.contains_key(key) {
                    output.push(format!(
                        "added {path}.{key}: {}",
                        json_diff_fragment(right_value)
                    ));
                }
            }
        }
        (serde_json::Value::Array(left), serde_json::Value::Array(right)) => {
            let shared = left.len().min(right.len());
            for index in 0..shared {
                diff_json_values(
                    &left[index],
                    &right[index],
                    &format!("{path}[{index}]"),
                    output,
                );
            }
            for (index, value) in left.iter().enumerate().skip(shared) {
                output.push(format!(
                    "removed {path}[{index}]: {}",
                    json_diff_fragment(value)
                ));
            }
            for (index, value) in right.iter().enumerate().skip(shared) {
                output.push(format!(
                    "added {path}[{index}]: {}",
                    json_diff_fragment(value)
                ));
            }
        }
        _ if left != right => output.push(format!(
            "modified {path}: {} → {}",
            json_diff_fragment(left),
            json_diff_fragment(right)
        )),
        _ => {}
    }
}

fn json_diff_tool_output(left_input: &str, right_input: &str) -> String {
    let left = serde_json::from_str::<serde_json::Value>(left_input);
    let right = serde_json::from_str::<serde_json::Value>(right_input);
    match (left, right) {
        (Err(left_error), Err(right_error)) => {
            format!("left JSON error: {left_error}\nright JSON error: {right_error}")
        }
        (Err(left_error), Ok(_)) => format!("left JSON error: {left_error}"),
        (Ok(_), Err(right_error)) => format!("right JSON error: {right_error}"),
        (Ok(left), Ok(right)) => {
            let mut output = Vec::new();
            diff_json_values(&left, &right, "$", &mut output);
            if output.is_empty() {
                "No differences".into()
            } else {
                if output.len() >= 200 {
                    output.push("… diff truncated after 200 entries".into());
                }
                output.join("\n")
            }
        }
    }
}

fn case_tool_words(input: &str) -> Vec<String> {
    let mut words = Vec::new();
    for segment in input.split(|ch: char| !ch.is_alphanumeric()) {
        if segment.is_empty() {
            continue;
        }
        let chars: Vec<char> = segment.chars().collect();
        let mut current = String::new();
        for (index, &ch) in chars.iter().enumerate() {
            let previous = index.checked_sub(1).and_then(|i| chars.get(i));
            let next = chars.get(index + 1);
            let boundary = index > 0
                && ch.is_uppercase()
                && (previous.is_some_and(|p| p.is_lowercase() || p.is_ascii_digit())
                    || (previous.is_some_and(|p| p.is_uppercase())
                        && next.is_some_and(|n| n.is_lowercase())));
            if boundary && !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            current.push(ch);
        }
        if !current.is_empty() {
            words.push(current);
        }
    }
    words
}
fn case_capitalize(word: &str) -> String {
    let lower = word.to_lowercase();
    let mut chars = lower.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().collect::<String>() + chars.as_str()
    })
}
fn case_tool_output(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let words = case_tool_words(input);
    let lowered: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
    let capitalized: Vec<String> = words.iter().map(|word| case_capitalize(word)).collect();
    let camel = if lowered.is_empty() {
        String::new()
    } else {
        let mut result = lowered[0].clone();
        for word in &capitalized[1..] {
            result.push_str(word);
        }
        result
    };
    [
        ("Uppercase", input.to_uppercase()),
        ("Lowercase", input.to_lowercase()),
        ("Camelcase", camel),
        ("Snakecase", lowered.join("_")),
        ("Kebabcase", lowered.join("-")),
        ("Pascalcase", capitalized.concat()),
        ("Constantcase", lowered.join("_").to_uppercase()),
        ("Capitalize", capitalized.join(" ")),
        ("Dotcase", lowered.join(".")),
        ("Pathcase", lowered.join("/")),
    ]
    .into_iter()
    .map(|(label, value)| format!("{label}:\n{value}"))
    .collect::<Vec<_>>()
    .join("\n\n")
}

pub(crate) fn password_tool_output(
    length: usize,
    numbers: bool,
    symbols: bool,
    uppercase: bool,
    lowercase: bool,
) -> String {
    const NUMBERS: &str = "0123456789";
    const SYMBOLS: &str = "!@#$%^&*()_+-=[]{}|;:,.<>?";
    const UPPERCASE: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const LOWERCASE: &str = "abcdefghijklmnopqrstuvwxyz";
    let mut available = String::new();
    if numbers {
        available.push_str(NUMBERS);
    }
    if symbols {
        available.push_str(SYMBOLS);
    }
    if uppercase {
        available.push_str(UPPERCASE);
    }
    if lowercase {
        available.push_str(LOWERCASE);
    }
    if available.is_empty() {
        return String::new();
    }
    let entropy_len = length.max(4) * 2 + 8;
    let mut entropy = Vec::with_capacity(entropy_len);
    while entropy.len() < entropy_len {
        entropy.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    let mut position = 0usize;
    let mut next_random = move |range: usize| -> usize {
        let byte = entropy[position % entropy.len()];
        position += 1;
        (byte as usize) % range
    };
    let pool: Vec<char> = available.chars().collect();
    let mut chars: Vec<char> = Vec::new();
    for (enabled, class) in [
        (numbers, NUMBERS),
        (symbols, SYMBOLS),
        (uppercase, UPPERCASE),
        (lowercase, LOWERCASE),
    ] {
        if enabled {
            let class_chars: Vec<char> = class.chars().collect();
            chars.push(class_chars[next_random(class_chars.len())]);
        }
    }
    while chars.len() < length {
        chars.push(pool[next_random(pool.len())]);
    }
    for index in (1..chars.len()).rev() {
        let swap = next_random(index + 1);
        chars.swap(index, swap);
    }
    chars.into_iter().collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoremType {
    Words,
    Sentences,
    Paragraphs,
}
fn lorem_random_pick<'a>(entropy: &mut usize, bytes: &[u8], range: usize) -> usize {
    let byte = bytes[*entropy % bytes.len()];
    *entropy += 1;
    (byte as usize) % range
}
pub(crate) fn lorem_tool_output(count: usize, lorem_type: LoremType) -> String {
    use crate::lorem_words::LOREM_WORDS;
    let count = count.min(1000);
    if count == 0 {
        return String::new();
    }
    let mut bytes = Vec::with_capacity(count * 128);
    while bytes.len() < count * 128 {
        bytes.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    }
    let mut position = 0usize;
    let mut word = |entropy: &mut usize, bytes: &[u8]| -> &'static str {
        LOREM_WORDS[lorem_random_pick(entropy, bytes, LOREM_WORDS.len())]
    };
    let mut sentence = |entropy: &mut usize, bytes: &[u8]| -> String {
        let length = 4 + lorem_random_pick(entropy, bytes, 7);
        let mut text = (0..length)
            .map(|_| word(entropy, bytes))
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(first) = text.get(..1) {
            text = first.to_uppercase() + text.get(1..).unwrap_or("");
        }
        text.push('.');
        text
    };
    let mut paragraph = |entropy: &mut usize, bytes: &[u8]| -> String {
        let length = 3 + lorem_random_pick(entropy, bytes, 3);
        (0..length)
            .map(|_| sentence(entropy, bytes))
            .collect::<Vec<_>>()
            .join(" ")
    };
    match lorem_type {
        LoremType::Words => (0..count)
            .map(|_| word(&mut position, &bytes))
            .collect::<Vec<_>>()
            .join(" "),
        LoremType::Sentences => (0..count)
            .map(|_| sentence(&mut position, &bytes))
            .collect::<Vec<_>>()
            .join(" "),
        LoremType::Paragraphs => (0..count)
            .map(|_| paragraph(&mut position, &bytes))
            .collect::<Vec<_>>()
            .join("\n\n"),
    }
}


fn text_diff_tool_output(left: &str, right: &str) -> String {
    use scripta_core::devtools_extra::*;
    let stats = compute_text_diff_stats(left, right, TextDiffOptions::default());
    if !stats.has_changes {
        return "No changes: the inputs are identical".to_string();
    }
    // inline line-level diff through LCS backtrace, +/- prefixed per massCode's inline mode
    let a_lines: Vec<&str> = left.split('\n').collect();
    let b_lines: Vec<&str> = right.split('\n').collect();
    let (m, n) = (a_lines.len(), b_lines.len());
    let mut table = vec![vec![0usize; n + 1]; m + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            table[i][j] = if a_lines[i] == b_lines[j] {
                table[i + 1][j + 1] + 1
            } else {
                table[i + 1][j].max(table[i][j + 1])
            };
        }
    }
    let mut body = String::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < m && j < n {
        if a_lines[i] == b_lines[j] {
            body.push_str(&format!("  {}\n", a_lines[i]));
            i += 1;
            j += 1;
        } else if table[i + 1][j] >= table[i][j + 1] {
            body.push_str(&format!("- {}\n", a_lines[i]));
            i += 1;
        } else {
            body.push_str(&format!("+ {}\n", b_lines[j]));
            j += 1;
        }
    }
    while i < m {
        body.push_str(&format!("- {}\n", a_lines[i]));
        i += 1;
    }
    while j < n {
        body.push_str(&format!("+ {}\n", b_lines[j]));
        j += 1;
    }
    format!(
        "+{} added, -{} removed\n\n{}",
        stats.added_lines,
        stats.removed_lines,
        body.trim_end()
    )
}

fn cron_tool_output(input: &str) -> String {
    use scripta_core::devtools_extra::*;
    let CronParseResult::Ok(parsed) = parse_cron_expression(input) else {
        let code = match parse_cron_expression(input) {
            CronParseResult::Error(code) => code,
            CronParseResult::Ok(_) => unreachable!(),
        };
        let label = match code {
            CronErrorCode::InvalidFieldCount => "invalid field count: cron expressions have exactly 5 fields",
            CronErrorCode::InvalidField => "invalid field",
            CronErrorCode::InvalidStep => "invalid step",
            CronErrorCode::InvalidRange => "invalid range",
            CronErrorCode::OutOfBounds => "value out of bounds",
        };
        return format!("Cron error: {label}");
    };
    let description = describe_cron(&parsed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let runs = get_next_cron_runs(&parsed, 5, now);
    let mut out = format!(
        "{}\n\nMinute: {}\nHour: {}\nDay of month: {}\nMonth: {}\nDay of week: {}",
        description.summary,
        description.field_minute,
        description.field_hour,
        description.field_day_of_month,
        description.field_month,
        description.field_day_of_week,
    );
    if !runs.is_empty() {
        out.push_str("\n\nNext runs:");
        for run in runs {
            let local: chrono::DateTime<chrono::Local> = chrono::DateTime::from_timestamp_millis(run).unwrap_or_default().into();
            out.push_str(&format!("\n{}", local.format("%Y-%m-%d %H:%M:%S")));
        }
    }
    out
}

fn timestamp_tool_output(input: &str) -> String {
    use scripta_core::devtools_extra::*;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    match parse_timestamp_input(input, TimestampUnitMode::Auto, now) {
        TimestampParseResult::Invalid => "Invalid timestamp or date string".to_string(),
        TimestampParseResult::Ok(parsed) => format!(
            "Detected: {}\n\nUnix seconds:\n{}\n\nUnix milliseconds:\n{}\n\nISO 8601 (UTC):\n{}\n\nLocal:\n{}\n\nUTC:\n{}\n\nRelative:\n{}",
            parsed.detected, parsed.unix_seconds, parsed.unix_milliseconds, parsed.iso_utc, parsed.local, parsed.utc, parsed.relative,
        ),
    }
}

fn json_formatter_tool_output(input: &str) -> String {
    use scripta_core::devtools_extra::*;
    match format_json(input, &JsonFormatOptions { mode: JsonFormatMode::Pretty, indent: JsonIndent::Two, sort_keys: false }) {
        JsonFormatResult::Ok(output) => output,
        JsonFormatResult::InvalidJson => "Invalid JSON".to_string(),
        JsonFormatResult::InvalidEscapedString => "Invalid escaped string".to_string(),
    }
}

fn jwt_tool_output(input: &str) -> String {
    use scripta_core::devtools_extra::*;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    match decode_jwt(input, now) {
        JwtDecodeResult::InvalidFormat => "Invalid JWT format: expected three dot-separated segments".to_string(),
        JwtDecodeResult::InvalidBase64 => "Invalid Base64URL encoding in header or payload".to_string(),
        JwtDecodeResult::InvalidHeaderJson => "Invalid JSON in the JWT header".to_string(),
        JwtDecodeResult::InvalidPayloadJson => "Invalid JSON in the JWT payload".to_string(),
        JwtDecodeResult::Ok(decoded) => {
            let mut out = format!(
                "Status: {}\nAlgorithm: {}\nType: {}\n\nHeader:\n{}\n\nPayload:\n{}",
                decoded.status,
                decoded.algorithm.as_deref().unwrap_or("none"),
                decoded.token_type.as_deref().unwrap_or("none"),
                decoded.header_json,
                decoded.payload_json,
            );
            if !decoded.timestamps.is_empty() {
                out.push_str("\n\nTimestamps:");
                for claim in &decoded.timestamps {
                    out.push_str(&format!(
                        "\n{}: {} ({}) — {}",
                        claim.key, claim.unix as i64, claim.utc, claim.relative
                    ));
                }
            }
            out.push_str(&format!("\n\nSignature:\n{}", decoded.signature));
            out
        }
    }
}

fn regex_tool_output(pattern: &str, text: &str) -> String {
    use scripta_core::devtools_extra::*;
    let result = evaluate_regex(pattern, "g", text);
    if !result.error.is_empty() {
        return format!("Regex error: {}", result.error);
    }
    if result.matches.is_empty() {
        return "No matches".to_string();
    }
    let mut out = format!(
        "{} match{}{}",
        result.matches.len(),
        if result.matches.len() == 1 { "" } else { "es" },
        if result.truncated { " (truncated at 1000)" } else { "" },
    );
    for item in result.matches.iter().take(50) {
        out.push_str(&format!(
            "\n\n#{} [{}..{}]: {}",
            item.index + 1,
            item.start,
            item.end,
            item.value.replace('\n', "\\n")
        ));
        for (group_index, group) in item.groups.iter().enumerate() {
            if let Some(group) = group {
                out.push_str(&format!("\n  group {}: {}", group_index + 1, group));
            }
        }
        for (name, value) in &item.named_groups {
            if let Some(value) = value {
                out.push_str(&format!("\n  {name}: {value}"));
            }
        }
    }
    out
}

fn html_entities_tool_output(input: &str, decode_mode: bool) -> String {
    use scripta_core::devtools_extra::*;
    if decode_mode {
        decode_html_entities(input)
    } else {
        encode_html_entities(input, true)
    }
}

pub(crate) fn transform_tool(tool: usize, input: &str, secret: &str, decode_mode: bool) -> String {
    use base64::Engine as _;
    match tool {
        0 => case_tool_output(input),
        1 => {
            if input.is_empty() {
                String::new()
            } else if decode_mode {
                let mut output = String::new();
                let input_chars: Vec<char> = input.chars().collect();
                let mut index = 0;
                while index < input_chars.len() {
                    let ch = input_chars[index];
                    if ch == '\\' && input_chars.get(index + 1) == Some(&'u') {
                        let hex: String = input_chars[index + 2..input_chars.len().min(index + 6)]
                            .iter()
                            .collect();
                        if hex.len() == 4 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                            if let Some(unit) =
                                u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                            {
                                output.push(unit);
                                index += 6;
                                continue;
                            }
                        }
                        output.push(ch);
                        index += 1;
                    } else {
                        output.push(ch);
                        index += 1;
                    }
                }
                output
            } else {
                input
                    .encode_utf16()
                    .map(|unit| format!("\\u{unit:04X}"))
                    .collect::<String>()
            }
        }
        2 => {
            if input.is_empty() {
                String::new()
            } else if decode_mode {
                input
                    .split_whitespace()
                    .filter_map(|token| u32::from_str_radix(token, 2).ok())
                    .filter_map(char::from_u32)
                    .collect::<String>()
            } else {
                input
                    .encode_utf16()
                    .map(|unit| format!("{unit:08b}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            }
        }
        3 => scripta_core::terminal_text::normalize_terminal_text(input),
        4 => {
            if input.is_empty() {
                String::new()
            } else if decode_mode {
                base64::engine::general_purpose::STANDARD
                    .decode(input.trim())
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .unwrap_or_default()
            } else {
                base64::engine::general_purpose::STANDARD.encode(input)
            }
        }
        5 => serde_json::from_str::<serde_json::Value>(input)
            .map_err(|error| error.to_string())
            .and_then(|json| serde_yaml::to_string(&json).map_err(|error| error.to_string()))
            .unwrap_or_else(|error| format!("JSON error: {error}")),
        6 => serde_json::from_str::<serde_json::Value>(input)
            .map_err(|error| error.to_string())
            .and_then(|json| {
                toml::to_string_pretty(&json_to_toml_value(&json))
                    .map_err(|error| error.to_string())
            })
            .unwrap_or_else(|error| format!("JSON/TOML error: {error}")),
        7 => match serde_json::from_str::<serde_json::Value>(input) {
            Ok(json) => {
                let mut output = String::new();
                json_xml(&json, "root", 0, &mut output);
                output
            }
            Err(error) => format!("JSON error: {error}"),
        },
        8 => analyze_color(input).unwrap_or_else(|error| error),
        9 => hash_tool_output(input),
        10 => hmac_tool_output(input, secret),
        11 => password_tool_output(12, true, true, true, true),
        12 => uuid::Uuid::new_v4().to_string(),
        13 => match url::Url::parse(input.trim()) {
            Ok(url) => {
                let protocol = format!("{}:", url.scheme());
                let hash = url
                    .fragment()
                    .map_or_else(String::new, |fragment| format!("#{fragment}"));
                let query = url
                    .query()
                    .map_or_else(String::new, |query| format!("?{query}"));
                let pathname = url.path().to_string();
                let host = match url.port() {
                    Some(port) => format!("{}:{port}", url.host_str().unwrap_or_default()),
                    None => url.host_str().unwrap_or_default().to_string(),
                };
                let port = url.port().map_or_else(String::new, |port| port.to_string());
                let hostname = url.host_str().unwrap_or_default().to_string();
                let origin = if matches!(url.scheme(), "http" | "https" | "ftp" | "ws" | "wss") {
                    format!("{}://{}", url.scheme(), host)
                } else {
                    "null".to_string()
                };
                [
                    ("Protocol", protocol),
                    ("Hash", hash),
                    ("Query", query),
                    ("Pathname", pathname),
                    ("Host", host),
                    ("Port", port),
                    ("Hostname", hostname),
                    ("Origin", origin),
                ]
                .into_iter()
                .map(|(label, value)| format!("{label}:\n{value}"))
                .collect::<Vec<_>>()
                .join("\n\n")
            }
            Err(error) => format!("URL error: {error}"),
        },
        14 => {
            if input.is_empty() {
                String::new()
            } else if decode_mode {
                let mut decoded_bytes = Vec::new();
                let bytes = input.as_bytes();
                let mut index = 0;
                while index < bytes.len() {
                    if bytes[index] == b'%'
                        && index + 2 < bytes.len() + 1
                        && index + 3 <= bytes.len()
                    {
                        if let Ok(value) = u8::from_str_radix(&input[index + 1..index + 3], 16) {
                            decoded_bytes.push(value);
                            index += 3;
                            continue;
                        }
                    }
                    decoded_bytes.push(bytes[index]);
                    index += 1;
                }
                String::from_utf8(decoded_bytes).unwrap_or_default()
            } else {
                input
                    .bytes()
                    .map(|byte| {
                        if byte.is_ascii_alphanumeric()
                            || matches!(
                                byte,
                                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
                            )
                        {
                            (byte as char).to_string()
                        } else {
                            format!("%{byte:02X}")
                        }
                    })
                    .collect::<String>()
            }
        }
        15 => slugify_text(input),
        16 => json_generator_tool_output(input),
        17 => lorem_tool_output(10, LoremType::Sentences),
        18 => json_diff_tool_output(input, secret),
        19 => text_diff_tool_output(input, secret),
        20 => cron_tool_output(input),
        21 => timestamp_tool_output(input),
        22 => json_formatter_tool_output(input),
        23 => jwt_tool_output(input),
        24 => regex_tool_output(input, secret),
        25 => html_entities_tool_output(input, decode_mode),
        _ => String::new(),
    }
}

