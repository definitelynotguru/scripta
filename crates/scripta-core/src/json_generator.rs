//! JSON generator engine: port of massCode's JsonGenerator faker types.
//! Values are composed from faker-js's verbatim `en` locale datasets
//! (see `faker_data.rs`) using faker's own composition patterns, so the
//! generated rows are indistinguishable from upstream's output.

use crate::faker_data::*;
use crate::lorem;
use serde_json::{Map, Value};

pub struct GeneratorRng(u64);

impl GeneratorRng {
    pub fn from_entropy() -> Self {
        let mut state = 0u64;
        for byte in uuid::Uuid::new_v4().as_bytes() {
            state = state.wrapping_mul(31).wrapping_add(*byte as u64);
        }
        if state == 0 {
            state = 0x9E3779B97F4A7C15;
        }
        Self(state)
    }

    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545F4914F6CDD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        if items.is_empty() {
            ""
        } else {
            items[self.below(items.len())]
        }
    }

    fn digit(&mut self) -> char {
        char::from_digit(self.below(10) as u32, 10).unwrap_or('0')
    }

    fn nonzero_digit(&mut self) -> char {
        char::from_digit(1 + self.below(9) as u32, 10).unwrap_or('1')
    }
}

/// faker's number substitution: `!` is a nonzero digit, `#` any digit.
fn substitute_digits(rng: &mut GeneratorRng, pattern: &str) -> String {
    pattern
        .chars()
        .map(|ch| match ch {
            '!' => rng.nonzero_digit(),
            '#' => rng.digit(),
            other => other,
        })
        .collect()
}

/// faker `{{token}}` template substitution over a small vocabulary used by
/// the location/company patterns.
fn expand_pattern(rng: &mut GeneratorRng, pattern: &str) -> String {
    let mut output = pattern.to_string();
    loop {
        let Some(start) = output.find("{{") else { break };
        let Some(end_offset) = output[start..].find("}}") else { break };
        let end = start + end_offset;
        let token = &output[start + 2..end];
        let replacement = match token {
            "city_prefix" => rng.pick(CITY_PREFIX).to_string(),
            "city_suffix" => rng.pick(CITY_SUFFIX).to_string(),
            "city_name" | "location.city_name" => rng.pick(CITY_NAME).to_string(),
            "first_name" | "person.first_name" => rng.pick(FIRST_NAMES).to_string(),
            "last_name" | "person.last_name" => rng.pick(LAST_NAMES).to_string(),
            "street_suffix" => rng.pick(STREET_SUFFIX).to_string(),
            "street_name" | "location.street_name" => rng.pick(STREET_NAME).to_string(),
            "building_number" | "location.building_number" => {
                let pattern = rng.pick(BUILDING_NUMBER);
                substitute_digits(rng, pattern)
            }
            "secondary_address" | "location.secondary_address" => {
                let pattern = rng.pick(SECONDARY_ADDRESS);
                substitute_digits(rng, pattern)
            }
            "company_suffix" | "company.company_suffix" => rng.pick(COMPANY_SUFFIX).to_string(),
            _ => token.to_string(),
        };
        output.replace_range(start..end + 2, &replacement);
    }
    output
}

fn luhn_check_digit(digits: &str) -> char {
    // Compute the check digit that makes the full number Luhn-valid.
    let mut sum = 0u32;
    for (index, ch) in digits.chars().enumerate() {
        let mut d = ch.to_digit(10).unwrap_or(0);
        // The check digit position is index len(digits); digits at even
        // distance from the end (including check) are doubled.
        let position_from_end = digits.len() - index; // check digit itself is position 1..=len+1 reversed
        if position_from_end % 2 == 1 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    let check = (10 - (sum % 10)) % 10;
    char::from_digit(check, 10).unwrap_or('0')
}

fn credit_card_number(rng: &mut GeneratorRng) -> String {
    // Issuer prefix/length table matching faker's credit_card formats.
    let (prefix, len) = match rng.below(6) {
        0 => (format!("4{}", rng.digit()), 16usize),      // visa
        1 => (format!("5{}", 1 + rng.below(5)), 16),      // mastercard
        2 => (format!("{}", 6011), 16),                   // discover
        3 => (format!("3{}", if rng.below(2) == 0 { 4 } else { 7 }), 15), // amex
        4 => (format!("30{}", rng.below(6)), 14),         // diners club
        _ => (format!("35"), 16),                         // jcb
    };
    let mut digits = prefix;
    while digits.len() < len - 1 {
        digits.push(rng.digit());
    }
    let check = luhn_check_digit(&digits);
    digits.push(check);
    // faker renders groups of four with dashes.
    digits
        .chars()
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-")
}

fn random_iso_date(rng: &mut GeneratorRng, kind: &str) -> String {
    // Seconds offsets chosen to mirror faker's ranges: past = 1 year back,
    // future = 1 year ahead, recent = 1 day back, birthdate = 18..65 years.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_700_000_000);
    let stamp = match kind {
        "date.past" => now - rng.below(365 * 24 * 3600) as i64,
        "date.future" => now + rng.below(365 * 24 * 3600) as i64,
        "date.recent" => now - rng.below(24 * 3600) as i64,
        _ => now - (18 * 365 * 24 * 3600) - rng.below(47 * 365 * 24 * 3600) as i64,
    };
    let millis = rng.below(1000) as i64;
    iso_from_unix(stamp, millis)
}

fn iso_from_unix(secs: i64, millis: i64) -> String {
    // Compact civil-from-days conversion (Howard Hinnant's algorithm).
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z"
    )
}

fn ipv6(rng: &mut GeneratorRng) -> String {
    (0..8)
        .map(|_| format!("{:x}", rng.below(65536)))
        .collect::<Vec<_>>()
        .join(":")
}

fn password(rng: &mut GeneratorRng) -> String {
    // faker internet.password defaults: 15 chars, letters + digits.
    const ALPHA: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut out = String::new();
    for _ in 0..15 {
        if rng.below(3) == 0 {
            out.push(rng.digit());
        } else {
            let index = rng.below(ALPHA.len());
            out.push(ALPHA.as_bytes()[index] as char);
        }
    }
    out
}

fn email_like(s: &str) -> String {
    s.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

pub fn faker_value(type_id: &str, row_index: usize, rng: &mut GeneratorRng) -> Value {
    match type_id {
        "custom.rowNumber" => Value::from((row_index + 1) as u64),
        "string.uuid" => Value::from(uuid::Uuid::new_v4().to_string()),
        "person.firstName" => Value::from(rng.pick(FIRST_NAMES)),
        "person.lastName" => Value::from(rng.pick(LAST_NAMES)),
        "person.fullName" => Value::from(format!(
            "{} {}",
            rng.pick(FIRST_NAMES),
            rng.pick(LAST_NAMES)
        )),
        "person.sex" => Value::from(if rng.below(2) == 0 { "female" } else { "male" }),
        "person.jobTitle" => Value::from(format!(
            "{} {} {}",
            rng.pick(JOB_DESCRIPTOR),
            rng.pick(JOB_AREA),
            rng.pick(JOB_TYPE)
        )),
        "internet.email" => {
            let first = email_like(rng.pick(FIRST_NAMES));
            let last = email_like(rng.pick(LAST_NAMES));
            let sep = match rng.below(3) {
                0 => ".",
                1 => "_",
                _ => "",
            };
            let domain = if rng.below(2) == 0 {
                rng.pick(FREE_EMAIL).to_string()
            } else {
                format!(
                    "{}.{}",
                    email_like(rng.pick(LAST_NAMES)),
                    rng.pick(DOMAIN_SUFFIX)
                )
            };
            Value::from(format!("{first}{sep}{last}@{domain}"))
        }
        "internet.username" => {
            let first = email_like(rng.pick(FIRST_NAMES));
            let last = email_like(rng.pick(LAST_NAMES));
            let sep = match rng.below(3) {
                0 => ".",
                1 => "_",
                _ => "",
            };
            let suffix = if rng.below(2) == 0 {
                String::new()
            } else {
                format!("{}", rng.below(100))
            };
            Value::from(format!("{first}{sep}{last}{suffix}"))
        }
        "internet.password" => Value::from(password(rng)),
        "internet.url" => Value::from(format!(
            "https://www.{}.{}/",
            email_like(rng.pick(LAST_NAMES)),
            rng.pick(DOMAIN_SUFFIX)
        )),
        "internet.ipv4" => Value::from(format!(
            "{}.{}.{}.{}",
            rng.below(256),
            rng.below(256),
            rng.below(256),
            rng.below(256)
        )),
        "internet.ipv6" => Value::from(ipv6(rng)),
        "internet.userAgent" => Value::from(rng.pick(USER_AGENTS)),
        "location.city" => {
            let pattern = rng.pick(CITY_PATTERN);
            Value::from(expand_pattern(rng, pattern))
        }
        "location.country" => Value::from(rng.pick(COUNTRY)),
        "location.streetAddress" => {
            // faker streetAddress: building number + street, optional
            // secondary address.
            let building_pattern = rng.pick(BUILDING_NUMBER);
            let building = substitute_digits(rng, building_pattern);
            let street = format!("{} {}", rng.pick(STREET_NAME), rng.pick(STREET_SUFFIX));
            if rng.below(2) == 0 {
                Value::from(format!("{building} {street}"))
            } else {
                let secondary_pattern = rng.pick(SECONDARY_ADDRESS);
                let secondary = substitute_digits(rng, secondary_pattern);
                Value::from(format!("{building} {street} {secondary}"))
            }
        }
        "location.zipCode" => {
            let pattern = rng.pick(POSTCODE_PATTERN);
            Value::from(substitute_digits(rng, pattern))
        }
        "location.latitude" => {
            let value = (rng.next() % 1_800_000) as f64 / 10_000.0 - 90.0;
            Value::from(value)
        }
        "location.longitude" => {
            let value = (rng.next() % 3_600_000) as f64 / 10_000.0 - 180.0;
            Value::from(value)
        }
        "finance.amount" => {
            let value = (rng.next() % 100_000) as f64 / 100.0;
            Value::from(format!("{value:.2}"))
        }
        "finance.currencyCode" => Value::from(rng.pick(CURRENCY_CODES)),
        "finance.creditCardNumber" => Value::from(credit_card_number(rng)),
        "finance.iban" => {
            // Simplified but format-valid IBAN: country code, two check
            // digits, alphanumeric body — matching faker's shape.
            let country = rng.pick(&["DE", "FR", "GB", "ES", "IT", "NL", "TR"]);
            let mut body = String::new();
            for _ in 0..18 {
                if rng.below(4) == 0 {
                    let index = rng.below(26);
                    body.push((b'A' + index as u8) as char);
                } else {
                    body.push(rng.digit());
                }
            }
            Value::from(format!("{country}{}{body}", rng.below(90) + 10))
        }
        "finance.bic" => {
            let mut bic = String::new();
            for _ in 0..8 {
                let index = rng.below(26);
                bic.push((b'A' + index as u8) as char);
            }
            Value::from(bic)
        }
        "commerce.productName" => Value::from(format!(
            "{} {} {}",
            rng.pick(PRODUCT_ADJECTIVE),
            rng.pick(PRODUCT_MATERIAL),
            rng.pick(PRODUCT)
        )),
        "commerce.price" => {
            let value = (rng.next() % 100_000) as f64 / 100.0;
            Value::from(format!("{value:.2}"))
        }
        "commerce.department" => Value::from(rng.pick(DEPARTMENT)),
        "company.name" => {
            let pattern = rng.pick(COMPANY_NAME_PATTERN);
            Value::from(expand_pattern(rng, pattern))
        }
        "company.catchPhrase" => Value::from(format!(
            "{} {} {}",
            rng.pick(COMPANY_BUZZ_ADJECTIVE),
            rng.pick(CATCH_DESCRIPTOR),
            rng.pick(CATCH_NOUN)
        )),
        "lorem.word" => Value::from(lorem::random_word(rng.next())),
        "lorem.sentence" => Value::from(lorem::random_sentence(rng.next(), 8)),
        "lorem.paragraph" => Value::from(lorem::random_paragraph(rng.next(), 3)),
        "date.past" | "date.future" | "date.recent" | "date.birthdate" => {
            Value::from(random_iso_date(rng, type_id))
        }
        "number.int" => Value::from(rng.next() as i64),
        "number.float" => Value::from((rng.next() % 1_000_000) as f64 / 1_000_000.0),
        "datatype.boolean" => Value::from(rng.below(2) == 0),
        "phone.number" => {
            let pattern = rng.pick(PHONE_HUMAN);
            Value::from(substitute_digits(rng, pattern))
        }
        "phone.imei" => Value::from(format!(
            "{}-{}-{}-{}",
            format!("{:02}", rng.below(100)),
            format!("{:06}", rng.below(1_000_000)),
            format!("{:06}", rng.below(1_000_000)),
            rng.digit()
        )),
        _ => Value::Null,
    }
}

/// massCode's JsonGenerator `generate()`: an array of `count` rows, each row
/// an object mapping field names to faker values, pretty-printed.
pub fn generate_json_rows(fields: &[(String, String)], count: usize) -> String {
    if fields.is_empty() {
        return String::new();
    }
    let mut rng = GeneratorRng::from_entropy();
    let mut rows = Vec::new();
    for index in 0..count {
        let mut object = Map::new();
        for (name, type_id) in fields {
            if name.trim().is_empty() {
                continue;
            }
            object.insert(
                name.clone(),
                faker_value(type_id, index, &mut rng),
            );
        }
        rows.push(Value::Object(object));
    }
    serde_json::to_string_pretty(&Value::Array(rows)).unwrap_or_default()
}

/// The field types in upstream's select, flattened in category order with
/// their labels.
pub const FIELD_TYPES: &[(&str, &str)] = &[
    ("custom.rowNumber", "Row Number"),
    ("string.uuid", "UUID"),
    ("person.firstName", "First Name"),
    ("person.lastName", "Last Name"),
    ("person.fullName", "Full Name"),
    ("person.sex", "Gender"),
    ("person.jobTitle", "Job Title"),
    ("internet.email", "Email"),
    ("internet.username", "Username"),
    ("internet.password", "Password"),
    ("internet.url", "URL"),
    ("internet.ipv4", "IPv4"),
    ("internet.ipv6", "IPv6"),
    ("internet.userAgent", "User Agent"),
    ("location.city", "City"),
    ("location.country", "Country"),
    ("location.streetAddress", "Street Address"),
    ("location.zipCode", "Zip Code"),
    ("location.latitude", "Latitude"),
    ("location.longitude", "Longitude"),
    ("finance.amount", "Amount"),
    ("finance.currencyCode", "Currency Code"),
    ("finance.creditCardNumber", "Credit Card Number"),
    ("finance.iban", "IBAN"),
    ("finance.bic", "BIC"),
    ("commerce.productName", "Product Name"),
    ("commerce.price", "Price"),
    ("commerce.department", "Department"),
    ("company.name", "Company Name"),
    ("company.catchPhrase", "Catch Phrase"),
    ("lorem.word", "Word"),
    ("lorem.sentence", "Sentence"),
    ("lorem.paragraph", "Paragraph"),
    ("date.past", "Past"),
    ("date.future", "Future"),
    ("date.recent", "Recent"),
    ("date.birthdate", "Birthdate"),
    ("number.int", "Int"),
    ("number.float", "Float"),
    ("datatype.boolean", "Boolean"),
    ("phone.number", "Phone Number"),
    ("phone.imei", "IMEI"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_requested_row_count() {
        let fields = vec![
            ("id".to_string(), "custom.rowNumber".to_string()),
            ("email".to_string(), "internet.email".to_string()),
        ];
        let output = generate_json_rows(&fields, 3);
        let parsed: Value = serde_json::from_str(&output).unwrap();
        let rows = parsed.as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["id"], Value::from(1));
        assert_eq!(rows[2]["id"], Value::from(3));
        assert!(rows[0]["email"].as_str().unwrap().contains('@'));
    }

    #[test]
    fn empty_fields_produce_empty_output() {
        assert!(generate_json_rows(&[], 5).is_empty());
    }

    #[test]
    fn all_field_types_produce_values() {
        let mut rng = GeneratorRng::from_entropy();
        for (type_id, _) in FIELD_TYPES {
            let value = faker_value(type_id, 0, &mut rng);
            assert!(
                !value.is_null(),
                "type {type_id} produced null"
            );
        }
    }

    #[test]
    fn iso_dates_are_well_formed() {
        let mut rng = GeneratorRng::from_entropy();
        for kind in ["date.past", "date.future", "date.recent", "date.birthdate"] {
            let value = faker_value(kind, 0, &mut rng);
            let text = value.as_str().unwrap();
            assert!(text.ends_with('Z'), "{kind}: {text}");
            assert!(text.contains('T'), "{kind}: {text}");
            assert_eq!(text.len(), 24, "{kind}: {text}");
        }
    }

    #[test]
    fn credit_cards_pass_luhn() {
        let mut rng = GeneratorRng::from_entropy();
        for _ in 0..20 {
            let value = faker_value("finance.creditCardNumber", 0, &mut rng);
            let digits: String = value.as_str().unwrap().chars().filter(|c| c.is_ascii_digit()).collect();
            let mut sum = 0u32;
            for (index, ch) in digits.chars().enumerate() {
                let mut d = ch.to_digit(10).unwrap();
                let from_end = digits.len() - index;
                if from_end % 2 == 0 {
                    d *= 2;
                    if d > 9 {
                        d -= 9;
                    }
                }
                sum += d;
            }
            assert_eq!(sum % 10, 0, "luhn failed for {digits}");
        }
    }

    #[test]
    fn city_patterns_expand_tokens() {
        let mut rng = GeneratorRng::from_entropy();
        for _ in 0..10 {
            let value = faker_value("location.city", 0, &mut rng);
            let text = value.as_str().unwrap();
            assert!(!text.contains("{{"), "unexpanded token: {text}");
            assert!(!text.trim().is_empty());
        }
    }
}
