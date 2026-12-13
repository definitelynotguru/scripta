//! massCode-compatible math notebook persistence and a lightweight expression evaluator.
//!
//! Sheets live in `math/.state.yaml`. The evaluator intentionally lives in core so UI rendering
//! is only layout of already-computed line results.

use std::fs;
use std::path::PathBuf;

use chrono::Datelike;
use evalexpr::{
    Context, ContextWithMutableVariables, ContextWithMutableFunctions, HashMapContext, Value,
    eval_with_context_mut,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, Result};
use crate::model::{ContentSortField, ContentSortOrder};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MathSheet {
    pub id: String,
    pub name: String,
    pub content: String,
    pub created_at: u64,
    pub updated_at: u64,
}

/// Compare sheets using massCode's content-sort contract.
///
/// Name sorting is case-insensitive; date fields use their numeric timestamps.
#[must_use]
pub fn compare_math_sheets(
    left: &MathSheet,
    right: &MathSheet,
    sort: ContentSortField,
    order: ContentSortOrder,
) -> std::cmp::Ordering {
    let ordering = match sort {
        ContentSortField::CreatedAt => left.created_at.cmp(&right.created_at),
        ContentSortField::UpdatedAt => left.updated_at.cmp(&right.updated_at),
        ContentSortField::Name => left
            .name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.name.cmp(&right.name)),
    };
    match order {
        ContentSortOrder::Asc => ordering,
        ContentSortOrder::Desc => ordering.reverse(),
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MathNotebookState {
    pub sheets: Vec<MathSheet>,
    pub active_sheet_id: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MathHighlightKind {
    Variable,
    Builtin,
    Unit,
    Keyword,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathHighlightToken {
    pub start: usize,
    pub end: usize,
    pub kind: MathHighlightKind,
}

fn math_keyword_token(token: &str) -> bool {
    matches!(token, "in" | "to" | "as" | "into" | "xor")
}

fn math_unit_token(token: &str) -> bool {
    matches!(
        token,
        "mm" | "millimeter"
            | "millimeters"
            | "cm"
            | "centimeter"
            | "centimeters"
            | "m"
            | "meter"
            | "meters"
            | "metre"
            | "metres"
            | "km"
            | "kilometer"
            | "kilometers"
            | "inch"
            | "inches"
            | "ft"
            | "foot"
            | "feet"
            | "yd"
            | "yard"
            | "yards"
            | "mi"
            | "mile"
            | "miles"
            | "nauticalmile"
            | "nauticalmiles"
            | "nmi"
            | "mg"
            | "milligram"
            | "milligrams"
            | "g"
            | "gram"
            | "grams"
            | "kg"
            | "kilogram"
            | "kilograms"
            | "oz"
            | "ounce"
            | "ounces"
            | "lb"
            | "lbs"
            | "pound"
            | "pounds"
            | "tonne"
            | "tonnes"
            | "t"
            | "ms"
            | "millisecond"
            | "milliseconds"
            | "s"
            | "sec"
            | "secs"
            | "second"
            | "seconds"
            | "min"
            | "mins"
            | "minute"
            | "minutes"
            | "h"
            | "hr"
            | "hrs"
            | "hour"
            | "hours"
            | "day"
            | "days"
            | "mcday"
            | "week"
            | "weeks"
            | "mcweek"
            | "month"
            | "months"
            | "year"
            | "years"
            | "ml"
            | "milliliter"
            | "milliliters"
            | "millilitre"
            | "millilitres"
            | "l"
            | "liter"
            | "liters"
            | "litre"
            | "litres"
            | "tsp"
            | "teaspoon"
            | "teaspoons"
            | "tbsp"
            | "tablespoon"
            | "tablespoons"
            | "cup"
            | "cups"
            | "pt"
            | "pts"
            | "px"
            | "b"
            | "byte"
            | "bytes"
            | "kb"
            | "kilobyte"
            | "kilobytes"
            | "mb"
            | "megabyte"
            | "megabytes"
            | "gb"
            | "gigabyte"
            | "gigabytes"
            | "tb"
            | "terabyte"
            | "terabytes"
            | "c"
            | "celsius"
            | "f"
            | "fahrenheit"
            | "k"
            | "kelvin"
            | "sq"
            | "square"
            | "cu"
            | "cubic"
            | "cb"
            | "usd"
            | "eur"
            | "gbp"
            | "dollar"
            | "dollars"
            | "euro"
            | "euros"
    )
}

fn math_builtin_token(token: &str) -> bool {
    matches!(
        token,
        "ln" | "log"
            | "log2"
            | "log10"
            | "exp"
            | "exp2"
            | "pow"
            | "cos"
            | "acos"
            | "cosh"
            | "acosh"
            | "sin"
            | "asin"
            | "sinh"
            | "asinh"
            | "tan"
            | "atan"
            | "atan2"
            | "tanh"
            | "atanh"
            | "sqrt"
            | "cbrt"
            | "abs"
            | "floor"
            | "ceil"
            | "round"
            | "signum"
            | "pi"
            | "e"
            | "tau"
            | "fromunix"
            | "root"
            | "now"
            | "time"
            | "prev"
            | "sum"
            | "total"
            | "avg"
            | "average"
            | "median"
            | "count"
            | "today"
            | "tomorrow"
            | "yesterday"
            | "bitand"
            | "bitor"
            | "bitxor"
            | "bitnot"
            | "unitvalue"
            | "factorial"
            | "gcd"
            | "lcm"
            | "combinations"
            | "permutations"
            | "clamp"
            | "lerp"
            | "std"
            | "variance"
            | "mode"
            | "rad"
            | "deg"
    )
}

/// Return massCode-style math editor token ranges in byte offsets.
///
/// This mirrors `math-editor-highlight.ts`: assignments anywhere in the document make matching
/// identifiers variables, comments suppress highlighting, currency symbols and units are units,
/// conversion/operator words are keywords, and known math functions are builtins.
#[must_use]
pub fn math_highlight_tokens(source: &str) -> Vec<MathHighlightToken> {
    use std::sync::LazyLock;

    static ASSIGNMENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?im)^\s*([A-Z_]\w*)\s*=(=?)").expect("assignment regex"));
    static TOKENS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)R\$|[$€£¥₽₴₩₹]|[A-Z_]\w*").expect("math token regex"));

    let assigned = ASSIGNMENT
        .captures_iter(source)
        .filter(|capture| capture.get(2).is_none_or(|extra| extra.as_str().is_empty()))
        .filter_map(|capture| capture.get(1).map(|name| name.as_str().to_string()))
        .collect::<std::collections::HashSet<_>>();
    let mut output = Vec::new();
    let mut offset = 0;
    for raw_line in source.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        if !line.trim_start().starts_with('#') && !line.trim_start().starts_with("//") {
            for found in TOKENS.find_iter(line) {
                let token = found.as_str();
                let kind = if assigned.contains(token) {
                    Some(MathHighlightKind::Variable)
                } else if matches!(token, "R$" | "$" | "€" | "£" | "¥" | "₽" | "₴" | "₩" | "₹")
                {
                    Some(MathHighlightKind::Unit)
                } else {
                    let normalized = token.to_ascii_lowercase();
                    if math_keyword_token(&normalized) {
                        Some(MathHighlightKind::Keyword)
                    } else if math_unit_token(&normalized) {
                        Some(MathHighlightKind::Unit)
                    } else if math_builtin_token(&normalized) {
                        Some(MathHighlightKind::Builtin)
                    } else {
                        None
                    }
                };
                if let Some(kind) = kind {
                    output.push(MathHighlightToken {
                        start: offset + found.start(),
                        end: offset + found.end(),
                        kind,
                    });
                }
            }
        }
        offset += raw_line.len();
    }
    output
}

#[derive(Clone, Debug, PartialEq)]
pub struct MathNotebook {
    root: PathBuf,
    state: MathNotebookState,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MathLineResult {
    pub line: usize,
    pub output: String,
    pub error: bool,
    pub numeric_value: Option<f64>,
}

impl MathNotebook {
    /// Open or create `math/.state.yaml` inside a Markdown Vault.
    ///
    /// # Errors
    /// Returns filesystem or YAML errors.
    pub fn open(root: impl Into<PathBuf>) -> Result<Self> {
        let root = root.into().join("math");
        fs::create_dir_all(&root).map_err(|error| CoreError::io(&root, error))?;
        let state_file = root.join(".state.yaml");
        let state = if state_file.exists() {
            let source = fs::read_to_string(&state_file)
                .map_err(|error| CoreError::io(&state_file, error))?;
            serde_yaml::from_str(&source).map_err(|error| {
                CoreError::Serialize(format!("{}: {error}", state_file.display()))
            })?
        } else {
            MathNotebookState::default()
        };
        let notebook = Self { root, state };
        notebook.persist()?;
        Ok(notebook)
    }

    #[must_use]
    pub fn sheets(&self) -> &[MathSheet] {
        &self.state.sheets
    }

    #[must_use]
    pub fn active_sheet_id(&self) -> Option<&str> {
        self.state.active_sheet_id.as_deref()
    }

    #[must_use]
    pub fn sheet(&self, id: &str) -> Option<&MathSheet> {
        self.state.sheets.iter().find(|sheet| sheet.id == id)
    }

    /// Create a uniquely numbered sheet and select it.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn create_sheet(&mut self) -> Result<String> {
        let mut max = 0_u32;
        for sheet in &self.state.sheets {
            if let Some(number) = sheet
                .name
                .strip_prefix("Untitled")
                .and_then(|suffix| suffix.trim().parse::<u32>().ok())
            {
                max = max.max(number);
            }
        }
        let now = now_ms();
        let id = uuid::Uuid::new_v4().to_string();
        self.state.sheets.push(MathSheet {
            id: id.clone(),
            name: format!("Untitled {}", max + 1),
            content: String::new(),
            created_at: now,
            updated_at: now,
        });
        self.state.active_sheet_id = Some(id.clone());
        self.persist()?;
        Ok(id)
    }

    /// Select an existing sheet.
    ///
    /// # Errors
    /// Returns `sheet not found` or persistence errors.
    pub fn select_sheet(&mut self, id: Option<String>) -> Result<()> {
        if let Some(id) = &id
            && self.sheet(id).is_none()
        {
            return Err(CoreError::InvalidInput("math sheet not found"));
        }
        self.state.active_sheet_id = id;
        self.persist()
    }

    /// Replace sheet content.
    ///
    /// # Errors
    /// Returns `sheet not found` or persistence errors.
    pub fn update_sheet(&mut self, id: &str, content: String) -> Result<()> {
        let index = self
            .state
            .sheets
            .iter()
            .position(|sheet| sheet.id == id)
            .ok_or(CoreError::InvalidInput("math sheet not found"))?;
        self.state.sheets[index].content = content;
        self.state.sheets[index].updated_at = now_ms();
        self.persist()
    }

    /// Rename a sheet.
    ///
    /// # Errors
    /// Returns `sheet not found`, an invalid empty name, or persistence errors.
    pub fn rename_sheet(&mut self, id: &str, name: String) -> Result<()> {
        let name = name.trim();
        if name.is_empty() {
            return Err(CoreError::InvalidInput("math sheet name is empty"));
        }
        let index = self
            .state
            .sheets
            .iter()
            .position(|sheet| sheet.id == id)
            .ok_or(CoreError::InvalidInput("math sheet not found"))?;
        self.state.sheets[index].name = name.into();
        self.state.sheets[index].updated_at = now_ms();
        self.persist()
    }

    /// Delete a sheet and select the nearest remaining sheet.
    ///
    /// # Errors
    /// Returns persistence errors.
    pub fn delete_sheet(&mut self, id: &str) -> Result<()> {
        let index = self
            .state
            .sheets
            .iter()
            .position(|sheet| sheet.id == id)
            .ok_or(CoreError::InvalidInput("math sheet not found"))?;
        self.state.sheets.remove(index);
        if self.state.active_sheet_id.as_deref() == Some(id) {
            self.state.active_sheet_id = self
                .state
                .sheets
                .get(index.min(self.state.sheets.len().saturating_sub(1)))
                .map(|sheet| sheet.id.clone());
        }
        self.persist()
    }

    fn persist(&self) -> Result<()> {
        let path = self.root.join(".state.yaml");
        let text = serde_yaml::to_string(&self.state)
            .map_err(|error| CoreError::Serialize(format!("math state: {error}")))?;
        let temporary = self.root.join(".state.tmp");
        fs::write(&temporary, text).map_err(|error| CoreError::io(&temporary, error))?;
        fs::rename(&temporary, &path).map_err(|error| CoreError::io(&path, error))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathFormatSettings {
    pub locale: String,
    pub decimal_places: usize,
    pub date_format: String,
}

impl Default for MathFormatSettings {
    fn default() -> Self {
        Self {
            locale: "en-US".into(),
            decimal_places: 6,
            date_format: "numeric".into(),
        }
    }
}

fn math_locale(settings: &MathFormatSettings) -> icu_locale_core::Locale {
    settings
        .locale
        .parse()
        .unwrap_or_else(|_| "en-US".parse().expect("fallback locale"))
}

fn format_math_number_with_locale(value: f64, settings: &MathFormatSettings) -> String {
    if value.is_nan() || value.is_infinite() {
        return value.to_string();
    }
    let decimals = settings.decimal_places.min(14);
    let mut text = format!("{value:.decimals$}");
    if decimals > 0 && text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    let Ok(decimal) = text.parse::<icu_decimal::input::Decimal>() else {
        return text;
    };
    let Ok(formatter) =
        icu_decimal::DecimalFormatter::try_new(math_locale(settings).into(), Default::default())
    else {
        return text;
    };
    formatter.format(&decimal).to_string()
}

fn format_math_date_with_locale(date: chrono::NaiveDate, settings: &MathFormatSettings) -> String {
    let (_, locale) = crate::math_date_data::MATH_DATE_LOCALES
        .iter()
        .find(|(name, _)| *name == settings.locale)
        .unwrap_or(&crate::math_date_data::MATH_DATE_LOCALES[0]);
    let (pattern, months) = match settings.date_format.as_str() {
        "short" => (locale.short_pattern, &locale.short_months),
        "long" => (locale.long_pattern, &locale.long_months),
        _ => (locale.numeric_pattern, &locale.short_months),
    };
    let day = date.day().to_string();
    let padded_day = format!("{:02}", date.day());
    let month_number = date.month().to_string();
    let padded_month = format!("{:02}", date.month());
    let month_name = months[(date.month() - 1) as usize];
    let year = date.year().to_string();
    pattern
        .replace("{dd}", &padded_day)
        .replace("{d}", &day)
        .replace("{mm}", &padded_month)
        .replace(
            "{m}",
            if settings.date_format == "numeric" {
                &month_number
            } else {
                &month_name
            },
        )
        .replace("{y}", &year)
}

/// Apply massCode math locale/decimal/date display preferences to an evaluator output.
///
/// The evaluator stores machine-readable numeric output; this function only changes presentation,
/// preserving unit/date suffixes and nonnumeric errors.
#[must_use]
pub fn format_math_output(output: &str, settings: &MathFormatSettings) -> String {
    let output = output.trim();
    if output.is_empty() || output.starts_with("0x") {
        return output.to_string();
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(output, "%Y-%m-%d") {
        return format_math_date_with_locale(date, settings);
    }
    let numeric_end = output
        .char_indices()
        .take_while(|(index, ch)| {
            *index == 0 && *ch == '-'
                || ch.is_ascii_digit()
                || (*index > 0 && *ch == '.' && !output[..*index].contains('.'))
        })
        .map(|(index, ch)| index + ch.len_utf8())
        .last()
        .unwrap_or(0);
    if numeric_end == 0 {
        return output.to_string();
    }
    let (number, suffix) = output.split_at(numeric_end);
    let Ok(value) = number.parse::<f64>() else {
        return output.to_string();
    };
    format!(
        "{}{}",
        format_math_number_with_locale(value, settings),
        suffix
    )
}

fn format_number(value: f64) -> String {
    if value.is_nan() || value.is_infinite() {
        return value.to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{value:.0}")
    } else {
        let text = format!("{value:.10}");
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn unit_factor(unit: &str) -> Option<(f64, &'static str)> {
    let normalized = unit.to_ascii_lowercase().replace(' ', "");
    Some(match normalized.as_str() {
        "mm" | "millimeter" | "millimeters" => (0.001, "length"),
        "cm" | "centimeter" | "centimeters" => (0.01, "length"),
        "m" | "meter" | "meters" | "metre" | "metres" => (1.0, "length"),
        "km" | "kilometer" | "kilometers" => (1000.0, "length"),
        "in" | "inch" | "inches" => (0.0254, "length"),
        "ft" | "foot" | "feet" => (0.3048, "length"),
        "yd" | "yard" | "yards" => (0.9144, "length"),
        "mi" | "mile" | "miles" => (1_609.344, "length"),
        "nauticalmile" | "nauticalmiles" | "nmi" => (1852.0, "length"),
        "mg" | "milligram" | "milligrams" => (0.000_001, "mass"),
        "g" | "gram" | "grams" => (0.001, "mass"),
        "kg" | "kilogram" | "kilograms" => (1.0, "mass"),
        "oz" | "ounce" | "ounces" => (0.028_349_523_125, "mass"),
        "lb" | "lbs" | "pound" | "pounds" => (0.453_592_37, "mass"),
        "tonne" | "tonnes" | "t" => (1_000.0, "mass"),
        "ms" | "millisecond" | "milliseconds" => (0.001, "time"),
        "s" | "sec" | "secs" | "second" | "seconds" => (1.0, "time"),
        "min" | "mins" | "minute" | "minutes" => (60.0, "time"),
        "h" | "hr" | "hrs" | "hour" | "hours" => (3600.0, "time"),
        "day" | "days" | "mcday" => (86_400.0, "time"),
        "week" | "weeks" | "mcweek" => (604_800.0, "time"),
        "ml" | "milliliter" | "milliliters" | "millilitre" | "millilitres" => (0.001, "volume"),
        "l" | "liter" | "liters" | "litre" | "litres" => (1.0, "volume"),
        "tsp" | "teaspoon" | "teaspoons" => (0.004_928_921_593_75, "volume"),
        "tbsp" | "tablespoon" | "tablespoons" => (0.014_786_764_781_25, "volume"),
        "cup" | "cups" => (0.236_588_236_5, "volume"),
        "pt" | "pts" => (1.333_333_333_333_3, "css"),
        "px" => (1.0, "css"),
        "b" | "byte" | "bytes" => (1.0, "digital"),
        "kb" | "kilobyte" | "kilobytes" => (1_000.0, "digital"),
        "mb" | "megabyte" | "megabytes" => (1_000_000.0, "digital"),
        "gb" | "gigabyte" | "gigabytes" => (1_000_000_000.0, "digital"),
        "tb" | "terabyte" | "terabytes" => (1_000_000_000_000.0, "digital"),
        _ => return None,
    })
}

/// Currency codes resolve through the live rates table as a `currency`
/// dimension whose canonical base is the US dollar: since rates are units
/// per USD, the canonical factor is `1 / rate`.
fn conversion_currency_factor(unit: &str) -> Option<(f64, &'static str)> {
    crate::currency::currency_rate(unit).map(|rate| (1.0 / rate, "currency"))
}

fn temperature_to_celsius(value: f64, unit: &str) -> Option<f64> {
    match unit.to_ascii_lowercase().as_str() {
        "c" | "celsius" | "°c" => Some(value),
        "f" | "fahrenheit" | "°f" => Some((value - 32.0) * 5.0 / 9.0),
        "k" | "kelvin" => Some(value - 273.15),
        _ => None,
    }
}

fn celsius_to_temperature(value: f64, unit: &str) -> Option<(f64, &'static str)> {
    match unit.to_ascii_lowercase().as_str() {
        "c" | "celsius" | "°c" => Some((value, "°C")),
        "f" | "fahrenheit" | "°f" => Some((value * 9.0 / 5.0 + 32.0, "°F")),
        "k" | "kelvin" => Some((value + 273.15, "K")),
        _ => None,
    }
}

fn evaluate_unit_conversion(
    expression: &str,
    context: &mut HashMapContext,
) -> Option<std::result::Result<String, String>> {
    let regex = Regex::new(r"(?i)^(.+?)\s*([a-zA-Z°]+)\s+(?:to|into|as)\s+([a-zA-Z°]+)$")
        .expect("unit conversion regex");
    let capture = regex.captures(expression)?;
    let numeric_expression = capture.get(1)?.as_str().trim();
    let source_unit = capture.get(2)?.as_str();
    let target_unit = capture.get(3)?.as_str();
    if matches!(
        target_unit.to_ascii_lowercase().as_str(),
        "hex" | "sci" | "number" | "dec" | "fraction" | "multiplier"
    ) {
        return None;
    }
    let value = match eval_with_context_mut(numeric_expression, context) {
        Ok(Value::Float(value)) => value,
        Ok(Value::Int(value)) => value as f64,
        Ok(_) => return Some(Err("conversion source is not numeric".into())),
        Err(error) => return Some(Err(error.to_string())),
    };
    if let Some(celsius) = temperature_to_celsius(value, source_unit) {
        return Some(
            celsius_to_temperature(celsius, target_unit)
                .map(|(converted, suffix)| format!("{} {}", format_number(converted), suffix))
                .ok_or_else(|| format!("cannot convert {source_unit} to {target_unit}")),
        );
    }
    let (source_factor, source_kind) = unit_factor(source_unit)
        .or_else(|| conversion_currency_factor(source_unit))?;
    let (target_factor, target_kind) = unit_factor(target_unit)
        .or_else(|| conversion_currency_factor(target_unit))?;
    if source_kind != target_kind {
        return Some(Err(format!(
            "cannot convert {source_unit} to {target_unit}"
        )));
    }
    let converted = value * source_factor / target_factor;
    Some(Ok(format!("{} {}", format_number(converted), target_unit)))
}

/// Pre-currency-support behavior for non-conversion lines: drop currency
/// symbols and words so money arithmetic still evaluates numerically.
fn rewrite_currency_strip(expression: String) -> String {
    let mut output = expression;
    output = Regex::new(r"(?i)(?:US\$|NZ\$|CA\$|C\$|AU\$|A\$|HK\$|S\$|NT\$|R\$|\$|\u{20ac}|\u{00a3}|\u{00a5}|\u{20bd}|\u{20b4}|\u{20a9}|\u{20b9})\s*(\d+(?:\.\d+)?)")
        .expect("currency symbol strip regex")
        .replace_all(&output, "$1")
        .into_owned();
    output = Regex::new(r"(?i)(\d+(?:\.\d+)?)\s+(dollars?|euros?|pounds?|roubles?|rubles?|yen|yuan|rupees?|reais|real|pesos?|usd|eur|gbp)\b")
        .expect("currency word strip regex")
        .replace_all(&output, "$1")
        .into_owned();
    output
}

/// massCode's currency rewrite pair: symbol-prefix amounts become
/// `<amount> <CODE>` (`$100` -> `100 USD`, `R$5` -> `5 BRL`), then currency
/// word names rewrite likewise, except `pound(s)` in a weight context where
/// the mass unit wins. Ordered exactly like upstream so multi-char symbols
/// match before the bare `$`.
fn rewrite_currency(expression: String) -> String {
    const SYMBOLS: &[(&str, &str)] = &[
        ("US$", "USD"),
        ("NZ$", "NZD"),
        ("CA$", "CAD"),
        ("C$", "CAD"),
        ("AU$", "AUD"),
        ("A$", "AUD"),
        ("HK$", "HKD"),
        ("S$", "SGD"),
        ("NT$", "TWD"),
        ("R$", "BRL"),
        ("$", "USD"),
        ("\u{20ac}", "EUR"),
        ("\u{00a3}", "GBP"),
        ("\u{00a5}", "JPY"),
        ("\u{20bd}", "RUB"),
        ("\u{20b4}", "UAH"),
        ("\u{20a9}", "KRW"),
        ("\u{20b9}", "INR"),
    ];
    const WORDS: &[(&str, &str)] = &[
        ("dollars?", "USD"),
        ("euros?", "EUR"),
        ("pounds?", "GBP"),
        ("roubles?", "RUB"),
        ("rubles?", "RUB"),
        ("yen", "JPY"),
        ("yuan", "CNY"),
        ("rupees?", "INR"),
        ("reais", "BRL"),
        ("real", "BRL"),
        ("pesos?", "MXN"),
    ];
    let mut output = expression;
    for (symbol, code) in SYMBOLS {
        let escaped = regex::escape(symbol);
        let pattern = format!("{escaped}\\s*(\\d+(?:\\.\\d+)?)\\b");
        output = Regex::new(&pattern)
            .expect("currency symbol regex")
            .replace_all(&output, format!("$1 {code}").as_str())
            .into_owned();
    }
    let weight_context = Regex::new(r"(?i)\b(?:lb|lbs|kg|gram|grams|ounce|ounces|tonne|tonnes|stone|stones|centner|centners|carat|carats)\b")
        .expect("weight context regex")
        .is_match(&output);
    for (word, code) in WORDS {
        let pattern = format!("(?i)(\\d+(?:\\.\\d+)?)\\s+({word})\\b");
        let regex = Regex::new(&pattern).expect("currency word regex");
        output = regex
            .replace_all(&output, |captures: &regex::Captures| {
                let word_text = captures.get(2).map(|m| m.as_str()).unwrap_or("");
                if weight_context
                    && matches!(word_text.to_ascii_lowercase().as_str(), "pound" | "pounds")
                {
                    return captures.get(0).map(|m| m.as_str()).unwrap_or("").to_string();
                }
                format!("{} {code}", captures.get(1).map(|m| m.as_str()).unwrap_or(""))
            })
            .into_owned();
    }
    output
}

fn rewrite_math_expression(expression: &str) -> String {
    let mut output = expression.trim().to_string();
    if Regex::new(r"(?i)\s(?:to|into|as)\s")
        .expect("conversion operator regex")
        .is_match(&output)
    {
        output = rewrite_currency(output);
    } else {
        // evalexpr has no unit values, so outside conversions currency
        // markers strip away and arithmetic keeps the plain numeric result.
        output = rewrite_currency_strip(output);
    }
    // massCode scales rule, verbatim: suffix multipliers before word operators.
    // lowercase k and uppercase M/B/T are case-sensitive upstream; `km`/`mm`
    // unit conversions are safe because `k`+`m` has no word boundary.
    let scales = [
        (r"(\d+(?:\.\d+)?)\s*k\b", "($1 * 1000)"),
        (r"(\d+(?:\.\d+)?)\s*M\b", "($1 * 1000000)"),
        (r"(\d+(?:\.\d+)?)\s*(?:bn|B)\b", "($1 * 1000000000)"),
        (r"(\d+(?:\.\d+)?)\s*(?:tn|T)\b", "($1 * 1000000000000)"),
        (r"(?i)(\d+(?:\.\d+)?)\s+trillion\b", "($1 * 1000000000000)"),
        (r"(?i)(\d+(?:\.\d+)?)\s+billion\b", "($1 * 1000000000)"),
        (r"(?i)(\d+(?:\.\d+)?)\s+million\b", "($1 * 1000000)"),
        (r"(?i)(\d+(?:\.\d+)?)\s+thousand\b", "($1 * 1000)"),
    ];
    for (pattern, replacement) in scales {
        output = Regex::new(pattern)
            .expect("scales regex")
            .replace_all(&output, replacement)
            .into_owned();
    }
    let replacements = [
        (r"(?i)\bmultiplied by\b", "*"),
        (r"(?i)\bdivide by\b", "/"),
        (r"(?i)\btimes\b", "*"),
        (r"(?i)\bplus\b", "+"),
        (r"(?i)\bminus\b", "-"),
        (r"(?i)\bmod\b", "%"),
        (r"(?i)\bto the power of\b", "^"),
    ];
    for (pattern, replacement) in replacements {
        output = Regex::new(pattern)
            .expect("word operator regex")
            .replace_all(&output, replacement)
            .into_owned();
    }
    output = Regex::new(r"(?i)^square root of\s+(.+)$")
        .expect("sqrt words regex")
        .replace(&output, "sqrt($1)")
        .into_owned();
    output = Regex::new(r"(?i)^sqrt\s+(.+)$")
        .expect("sqrt regex")
        .replace(&output, "sqrt($1)")
        .into_owned();
    output = Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*%\s+of\s+(.+)$")
        .expect("percent of regex")
        .replace(&output, "($1 / 100.0) * ($2)")
        .into_owned();
    output = Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*%\s+on\s+(.+)$")
        .expect("percent on regex")
        .replace(&output, "($2) * (1.0 + $1 / 100.0)")
        .into_owned();
    output = Regex::new(r"(?i)^(.+?)\s+as a\s*%\s+of\s+(.+)$")
        .expect("as percent regex")
        .replace(&output, "($1 / $2) * 100.0")
        .into_owned();
    output = Regex::new(r"(?i)^(.+?)\s+as\s*%\s*$")
        .expect("decimal percent regex")
        .replace(&output, "($1) * 100.0")
        .into_owned();
    output = Regex::new(r"(?i)^(\d+\s*/\s*\d+)\s+of\s+(.+)$")
        .expect("fraction of regex")
        .replace(&output, "($1) * ($2)")
        .into_owned();
    output = Regex::new(r"(?i)([-+]?\d+(?:\.\d+)?)\s*\+\s*(\d+(?:\.\d+)?)%")
        .expect("plus percent regex")
        .replace_all(&output, "($1) * (1.0 + ($2) / 100.0)")
        .into_owned();
    output = Regex::new(r"(?i)([-+]?\d+(?:\.\d+)?)\s*-\s*(\d+(?:\.\d+)?)%")
        .expect("minus percent regex")
        .replace_all(&output, "($1) * (1.0 - ($2) / 100.0)")
        .into_owned();
    output = Regex::new(r"(^|[^0-9.])(\d+)\s*/\s*(\d+)([^0-9.]|$)")
        .expect("integer division regex")
        .replace_all(&output, "$1$2.0/$3.0$4")
        .into_owned();
    output = Regex::new(r"(?i)(\d+(?:\.\d+)?)k\b")
        .expect("k suffix regex")
        .replace_all(&output, "($1 * 1000)")
        .into_owned();
    output = Regex::new(r"(\d+(?:\.\d+)?)M\b")
        .expect("m suffix regex")
        .replace_all(&output, "($1 * 1000000)")
        .into_owned();
    output = Regex::new(r"(?i)(\d+(?:\.\d+)?)\s+billion\b")
        .expect("billion regex")
        .replace_all(&output, "($1 * 1000000000)")
        .into_owned();
    output = Regex::new(r"(?i)(\d+(?:\.\d+)?)\s+degrees?\b|(\d+(?:\.\d+)?)°")
        .expect("degree regex")
        .replace_all(&output, "$1$2")
        .into_owned();
    output = Regex::new(r"(\d)\s+(\d{3}\b)")
        .expect("thousands regex")
        .replace_all(&output, "$1$2")
        .into_owned();
    output = Regex::new(r"(\d)\s*\(")
        .expect("implicit multiplication regex")
        .replace_all(&output, "$1 * (")
        .into_owned();
    output
}

fn parse_math_date(value: &str) -> Option<chrono::NaiveDate> {
    let value = value.trim().trim_end_matches('.');
    let today = chrono::Local::now().date_naive();
    match value.to_ascii_lowercase().as_str() {
        "today" => return Some(today),
        "tomorrow" => return Some(today + chrono::Duration::days(1)),
        "yesterday" => return Some(today - chrono::Duration::days(1)),
        _ => {}
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        return Some(date);
    }
    for format in [
        "%B %d %Y",
        "%B %d, %Y",
        "%b %d %Y",
        "%b %d, %Y",
        "%d %B %Y",
        "%d %b %Y",
    ] {
        if let Ok(date) = chrono::NaiveDate::parse_from_str(value, format) {
            return Some(date);
        }
    }
    let year = today.year();
    for format in ["%B %d %Y", "%B %d, %Y", "%b %d %Y", "%b %d, %Y"] {
        if let Ok(date) = chrono::NaiveDate::parse_from_str(&format!("{value} {year}"), format) {
            return Some(date);
        }
    }
    None
}

fn format_math_date(date: chrono::NaiveDate) -> String {
    date.format("%Y-%m-%d").to_string()
}

fn evaluate_calendar_expression(expression: &str) -> Option<String> {
    use regex::Regex;
    let lower = expression.trim().to_ascii_lowercase();
    if lower == "today" || lower == "tomorrow" || lower == "yesterday" {
        return parse_math_date(&lower).map(format_math_date);
    }
    if lower == "now" || lower == "current timestamp" {
        return Some(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    }
    if lower == "week of year" {
        return Some(chrono::Local::now().iso_week().week().to_string());
    }
    if let Some(capture) =
        Regex::new(r"(?i)^(\d+)\s+(days?|weeks?|months?|years?)\s+(ago|from now)$")
            .expect("relative date regex")
            .captures(expression)
    {
        let amount = capture[1].parse::<i64>().ok()?;
        let sign = if capture[3].eq_ignore_ascii_case("ago") {
            -1
        } else {
            1
        };
        let today = chrono::Local::now().date_naive();
        let date = match capture[2].to_ascii_lowercase().as_str() {
            unit if unit.starts_with("day") => today + chrono::Duration::days(sign * amount),
            unit if unit.starts_with("week") => today + chrono::Duration::weeks(sign * amount),
            unit if unit.starts_with("month") => {
                if sign >= 0 {
                    today + chrono::Months::new(amount as u32)
                } else {
                    today - chrono::Months::new(amount as u32)
                }
            }
            _ => {
                if sign >= 0 {
                    today + chrono::Months::new((amount * 12) as u32)
                } else {
                    today - chrono::Months::new((amount * 12) as u32)
                }
            }
        };
        return Some(format_math_date(date));
    }
    if let Some(capture) =
        Regex::new(r"(?i)^(.+?)\s*([+-])\s*(\d+)\s+(days?|weeks?|months?|years?)$")
            .expect("date arithmetic regex")
            .captures(expression)
    {
        let start = parse_math_date(&capture[1])?;
        let amount = capture[3].parse::<i64>().ok()? * if &capture[2] == "+" { 1 } else { -1 };
        let date = match capture[4].to_ascii_lowercase().as_str() {
            unit if unit.starts_with("day") => start + chrono::Duration::days(amount),
            unit if unit.starts_with("week") => start + chrono::Duration::weeks(amount),
            unit if unit.starts_with("month") => {
                if amount >= 0 {
                    start + chrono::Months::new(amount as u32)
                } else {
                    start - chrono::Months::new((-amount) as u32)
                }
            }
            _ => {
                if amount >= 0 {
                    start + chrono::Months::new((amount * 12) as u32)
                } else {
                    start - chrono::Months::new((-amount * 12) as u32)
                }
            }
        };
        return Some(format_math_date(date));
    }
    if let Some(capture) = Regex::new(r"(?i)^days\s+(since|till|until)\s+(.+)$")
        .expect("days since regex")
        .captures(expression)
    {
        let date = parse_math_date(&capture[2])?;
        let today = chrono::Local::now().date_naive();
        let days = if capture[1].eq_ignore_ascii_case("since") {
            (today - date).num_days()
        } else {
            (date - today).num_days()
        };
        return Some(format!("{} days", format_number(days as f64)));
    }
    if let Some(capture) = Regex::new(r"(?i)^days between\s+(.+?)\s+and\s+(.+)$")
        .expect("days between regex")
        .captures(expression)
    {
        let start = parse_math_date(&capture[1])?;
        let end = parse_math_date(&capture[2])?;
        return Some(format!(
            "{} days",
            format_number((end - start).num_days() as f64)
        ));
    }
    if let Some(capture) = Regex::new(r"(?i)^day of (?:the )?week(?: on)?\s+(.+)$")
        .expect("weekday regex")
        .captures(expression)
    {
        let date = parse_math_date(&capture[1])?;
        return Some(date.format("%A").to_string());
    }
    if let Some(capture) = Regex::new(r"(?i)^days in\s+([A-Za-z]+)(?:\s+(\d{4}))?$")
        .expect("days in month regex")
        .captures(expression)
    {
        let year = capture.get(2).map_or_else(
            || chrono::Local::now().year(),
            |m| m.as_str().parse().unwrap_or(2000),
        );
        let month = match capture[1].to_ascii_lowercase().as_str() {
            "january" | "jan" => 1,
            "february" | "feb" => 2,
            "march" | "mar" => 3,
            "april" | "apr" => 4,
            "may" => 5,
            "june" | "jun" => 6,
            "july" | "jul" => 7,
            "august" | "aug" => 8,
            "september" | "sep" => 9,
            "october" | "oct" => 10,
            "november" | "nov" => 11,
            "december" | "dec" => 12,
            _ => return None,
        };
        let first = chrono::NaiveDate::from_ymd_opt(year, month, 1)?;
        let next = if month == 12 {
            chrono::NaiveDate::from_ymd_opt(year + 1, 1, 1)?
        } else {
            chrono::NaiveDate::from_ymd_opt(year, month + 1, 1)?
        };
        return Some((next - first).num_days().to_string());
    }
    None
}

fn evaluate_aggregate_expression(expression: &str) -> Option<std::result::Result<String, String>> {
    let regex = Regex::new(r"(?i)^(sum|total|average|avg|median|count)\s+of\s+(.+)$")
        .expect("aggregate regex");
    let capture = regex.captures(expression)?;
    let operation = capture[1].to_ascii_lowercase();
    let list = &capture[2];
    let mut values = Regex::new(r"(-?\d+(?:\.\d+)?)")
        .expect("number regex")
        .captures_iter(list)
        .filter_map(|capture| capture[1].parse::<f64>().ok())
        .collect::<Vec<_>>();
    if values.is_empty() {
        return Some(Err("aggregate has no numeric values".into()));
    }
    let result = match operation.as_str() {
        "sum" | "total" => values.iter().sum(),
        "average" | "avg" => values.iter().sum::<f64>() / values.len() as f64,
        "median" => {
            values.sort_by(f64::total_cmp);
            let middle = values.len() / 2;
            if values.len() % 2 == 0 {
                (values[middle - 1] + values[middle]) / 2.0
            } else {
                values[middle]
            }
        }
        "count" => values.len() as f64,
        _ => return None,
    };
    Some(Ok(format_number(result)))
}

fn evaluate_output_modifier(
    expression: &str,
    context: &mut HashMapContext,
) -> Option<std::result::Result<String, String>> {
    use regex::Regex;
    if let Some(capture) = Regex::new(r"(?i)^(.+?)\s+to\s+(\d+)\s+dp$")
        .expect("dp regex")
        .captures(expression)
    {
        let decimals = capture[2].parse::<usize>().ok()?;
        return Some(
            eval_with_context_mut(&rewrite_math_expression(&capture[1]), context)
                .map_err(|error| error.to_string())
                .and_then(|value| {
                    let number = match value {
                        Value::Float(v) => v,
                        Value::Int(v) => v as f64,
                        _ => return Err("rounding target is not numeric".into()),
                    };
                    Ok(format!("{number:.decimals$}"))
                }),
        );
    }
    if let Some(capture) = Regex::new(r"(?i)^(.+?)\s+to nearest\s+(\d+(?:\.\d+)?)$")
        .expect("nearest regex")
        .captures(expression)
    {
        let step = capture[2].parse::<f64>().ok()?;
        return Some(
            eval_with_context_mut(&rewrite_math_expression(&capture[1]), context)
                .map_err(|error| error.to_string())
                .and_then(|value| {
                    let number = match value {
                        Value::Float(v) => v,
                        Value::Int(v) => v as f64,
                        _ => return Err("rounding target is not numeric".into()),
                    };
                    Ok(format_number((number / step).round() * step))
                }),
        );
    }
    if let Some(capture) = Regex::new(r"(?i)^(.+?)\s+rounded$")
        .expect("rounded regex")
        .captures(expression)
    {
        return Some(
            eval_with_context_mut(&rewrite_math_expression(&capture[1]), context)
                .map_err(|error| error.to_string())
                .and_then(|value| {
                    let number = match value {
                        Value::Float(v) => v,
                        Value::Int(v) => v as f64,
                        _ => return Err("rounding target is not numeric".into()),
                    };
                    Ok(format_number(number.round()))
                }),
        );
    }
    if let Some(capture) = Regex::new(r"(?i)^(.+?)\s+in\s+(hex|sci)$")
        .expect("format regex")
        .captures(expression)
    {
        let format = capture[2].to_ascii_lowercase();
        return Some(
            eval_with_context_mut(&rewrite_math_expression(&capture[1]), context)
                .map_err(|error| error.to_string())
                .and_then(|value| {
                    let number = match value {
                        Value::Float(v) => v,
                        Value::Int(v) => v as f64,
                        _ => return Err("format target is not numeric".into()),
                    };
                    Ok(if format == "hex" {
                        format!("0x{:x}", number.round() as i64)
                    } else {
                        format!("{number:e}")
                    })
                }),
        );
    }
    None
}

#[derive(Default)]
struct MathEvaluationResults {
    results: Vec<MathLineResult>,
    numeric_block: Vec<(f64, Option<String>)>,
}

impl MathEvaluationResults {
    fn push(&mut self, line: usize, output: String, error: bool) {
        if !error {
            if let Some(entry) = numeric_math_output(&output) {
                self.numeric_block.push(entry);
            }
        }
        let numeric_value = (!error)
            .then(|| numeric_math_output(&output).map(|(value, _)| value))
            .flatten();
        self.results.push(MathLineResult {
            line,
            output,
            error,
            numeric_value,
        });
    }

    fn reset_numeric_block(&mut self) {
        self.numeric_block.clear();
    }
}

fn numeric_math_output(output: &str) -> Option<(f64, Option<String>)> {
    let output = output.trim();
    if let Ok(value) = output.parse::<f64>() {
        return Some((value, None));
    }
    let (number, unit) = output.split_once(' ')?;
    let value = number.parse::<f64>().ok()?;
    let unit = unit.trim();
    (!unit.is_empty()).then(|| (value, Some(unit.to_string())))
}

fn evaluate_block_aggregate(
    keyword: &str,
    entries: &[(f64, Option<String>)],
) -> Option<(f64, Option<String>)> {
    let keyword = keyword.to_ascii_lowercase();
    if !matches!(
        keyword.as_str(),
        "sum" | "total" | "average" | "avg" | "median" | "count"
    ) {
        return None;
    }
    let mut units = entries.iter().filter_map(|(_, unit)| unit.clone());
    let first_unit = units.next();
    let mixed_units = units.any(|unit| Some(unit.clone()) != first_unit)
        || entries
            .iter()
            .any(|(_, unit)| unit.is_none() != first_unit.is_none());
    if mixed_units && keyword != "count" {
        return None;
    }
    let mut values = entries.iter().map(|(value, _)| *value).collect::<Vec<_>>();
    let value = match keyword.as_str() {
        "sum" | "total" => values.iter().sum(),
        "average" | "avg" => {
            if values.is_empty() {
                0.0
            } else {
                values.iter().sum::<f64>() / values.len() as f64
            }
        }
        "median" => {
            if values.is_empty() {
                0.0
            } else {
                values.sort_by(f64::total_cmp);
                let middle = values.len() / 2;
                if values.len() % 2 == 0 {
                    (values[middle - 1] + values[middle]) / 2.0
                } else {
                    values[middle]
                }
            }
        }
        "count" => values.len() as f64,
        _ => return None,
    };
    Some((value, if keyword == "count" { None } else { first_unit }))
}

/// Evaluate each non-empty, non-comment line with assignments preserved downward.
///
/// This is a compact Rust evaluator for parity bootstrapping, not yet massCode's full math.js
/// unit/date/currency pipeline.
#[must_use]
/// numeric coercion shared by the extra statistics/number-theory functions
fn value_as_float(value: &Value) -> std::result::Result<f64, evalexpr::EvalexprError> {
    match value {
        Value::Float(value) => Ok(*value),
        Value::Int(value) => Ok(*value as f64),
        _ => Err(evalexpr::EvalexprError::expected_number(value.clone())),
    }
}

fn tuple_values(value: &Value) -> Vec<Value> {
    match value {
        Value::Tuple(values) => values.clone(),
        single => vec![single.clone()],
    }
}

fn value_as_int(value: &Value) -> std::result::Result<i64, evalexpr::EvalexprError> {
    match value {
        Value::Int(value) => Ok(*value),
        Value::Float(value) if value.fract() == 0.0 => Ok(*value as i64),
        _ => Err(evalexpr::EvalexprError::expected_int(value.clone())),
    }
}

fn register_mathjs_functions(context: &mut HashMapContext) {
    use evalexpr::{EvalexprError, Function};
    let unary = |f: fn(f64) -> f64| {
        Function::new(move |value| {
            Ok(Value::Float(f(value_as_float(value)?)))
        })
    };
    context
        .set_function("factorial".into(), Function::new(|value| {
            let n = value_as_int(value)?;
            if !(0..=170).contains(&n) {
                return Err(EvalexprError::CustomMessage("factorial needs an integer in 0..=170".into()));
            }
            Ok(Value::Float((1..=n).map(|x| x as f64).product()))
        }))
        .ok();
    context
        .set_function("gcd".into(), Function::new(|value| {
            let mut numbers = tuple_values(value)
                .iter()
                .map(value_as_int)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if numbers.is_empty() {
                return Err(EvalexprError::CustomMessage("gcd needs arguments".into()));
            }
            let mut result = numbers.remove(0).abs();
            for number in numbers {
                let mut a = result;
                let mut b = number.abs();
                while b != 0 {
                    let r = a % b;
                    a = b;
                    b = r;
                }
                result = a;
            }
            Ok(Value::Int(result))
        }))
        .ok();
    context
        .set_function("lcm".into(), Function::new(|value| {
            let numbers = tuple_values(value)
                .iter()
                .map(value_as_int)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if numbers.is_empty() {
                return Err(EvalexprError::CustomMessage("lcm needs arguments".into()));
            }
            let mut result = numbers[0].abs();
            for number in &numbers[1..] {
                let mut a = result;
                let mut b = number.abs();
                while b != 0 {
                    let r = a % b;
                    a = b;
                    b = r;
                }
                let gcd = a.max(1);
                result = result / gcd * number.abs();
            }
            Ok(Value::Int(result))
        }))
        .ok();
    context
        .set_function("combinations".into(), Function::new(|value| {
            let args = tuple_values(value);
            if args.len() != 2 {
                return Err(EvalexprError::CustomMessage("combinations needs (n, k)".into()));
            }
            let n = value_as_int(&args[0])?;
            let k = value_as_int(&args[1])?;
            if n < 0 || k < 0 || k > n {
                return Err(EvalexprError::CustomMessage("combinations needs 0 <= k <= n".into()));
            }
            let k = k.min(n - k) as u64;
            let mut result = 1.0f64;
            for index in 0..k {
                result *= (n as u64 - index) as f64 / (index + 1) as f64;
            }
            Ok(Value::Float(result.round()))
        }))
        .ok();
    context
        .set_function("permutations".into(), Function::new(|value| {
            let args = tuple_values(value);
            if args.len() != 2 {
                return Err(EvalexprError::CustomMessage("permutations needs (n, k)".into()));
            }
            let n = value_as_int(&args[0])?;
            let k = value_as_int(&args[1])?;
            if n < 0 || k < 0 || k > n {
                return Err(EvalexprError::CustomMessage("permutations needs 0 <= k <= n".into()));
            }
            let mut result = 1.0f64;
            for index in 0..k as u64 {
                result *= (n as u64 - index) as f64;
            }
            Ok(Value::Float(result))
        }))
        .ok();
    context
        .set_function("clamp".into(), Function::new(|value| {
            let args = tuple_values(value);
            if args.len() != 3 {
                return Err(EvalexprError::CustomMessage("clamp needs (value, min, max)".into()));
            }
            let x = value_as_float(&args[0])?;
            let lo = value_as_float(&args[1])?;
            let hi = value_as_float(&args[2])?;
            Ok(Value::Float(x.clamp(lo, hi)))
        }))
        .ok();
    context
        .set_function("lerp".into(), Function::new(|value| {
            let args = tuple_values(value);
            if args.len() != 3 {
                return Err(EvalexprError::CustomMessage("lerp needs (a, b, t)".into()));
            }
            let a = value_as_float(&args[0])?;
            let b = value_as_float(&args[1])?;
            let t = value_as_float(&args[2])?;
            Ok(Value::Float(a + (b - a) * t))
        }))
        .ok();
    context
        .set_function("std".into(), Function::new(|value| {
            let numbers = tuple_values(value)
                .iter()
                .map(value_as_float)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if numbers.len() < 2 {
                return Err(EvalexprError::CustomMessage("std needs at least two values".into()));
            }
            let mean = numbers.iter().sum::<f64>() / numbers.len() as f64;
            let variance = numbers.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (numbers.len() - 1) as f64;
            Ok(Value::Float(variance.sqrt()))
        }))
        .ok();
    context
        .set_function("variance".into(), Function::new(|value| {
            let numbers = tuple_values(value)
                .iter()
                .map(value_as_float)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if numbers.len() < 2 {
                return Err(EvalexprError::CustomMessage("variance needs at least two values".into()));
            }
            let mean = numbers.iter().sum::<f64>() / numbers.len() as f64;
            Ok(Value::Float(numbers.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (numbers.len() - 1) as f64))
        }))
        .ok();
    context
        .set_function("mode".into(), Function::new(|value| {
            let numbers = tuple_values(value)
                .iter()
                .map(value_as_int)
                .collect::<std::result::Result<Vec<_>, _>>()?;
            if numbers.is_empty() {
                return Err(EvalexprError::CustomMessage("mode needs arguments".into()));
            }
            let mut counts = std::collections::HashMap::new();
            for number in &numbers {
                *counts.entry(*number).or_insert(0usize) += 1;
            }
            let best = numbers
                .iter()
                .max_by_key(|number| counts.get(*number).copied().unwrap_or(0))
                .copied()
                .unwrap_or(0);
            Ok(Value::Int(best))
        }))
        .ok();
    context.set_function("rad".into(), unary(f64::to_radians)).ok();
    context.set_function("deg".into(), unary(f64::to_degrees)).ok();
}

pub fn evaluate_math_lines(source: &str) -> Vec<MathLineResult> {
    let mut context = HashMapContext::new();
    register_mathjs_functions(&mut context);
    let _ = context.set_value("pi".into(), std::f64::consts::PI.into());
    let _ = context.set_value("e".into(), std::f64::consts::E.into());
    let mut evaluated = MathEvaluationResults::default();
    for (index, line) in source.lines().enumerate() {
        let expression = line.trim();
        if expression.is_empty() {
            evaluated.reset_numeric_block();
            continue;
        }
        if expression.starts_with('#') || expression.starts_with("//") {
            continue;
        }
        let previous_expression;
        let expression = if expression.contains("prev") {
            if let Some((value, _)) = evaluated.numeric_block.last() {
                previous_expression = Regex::new(r"\bprev\b")
                    .expect("prev regex")
                    .replace_all(expression, format!("({})", format_number(*value)))
                    .into_owned();
                previous_expression.as_str()
            } else {
                expression
            }
        } else {
            expression
        };
        if let Some((value, unit)) = evaluate_block_aggregate(expression, &evaluated.numeric_block)
        {
            let output = unit.map_or_else(
                || format_number(value),
                |unit| format!("{} {}", format_number(value), unit),
            );
            evaluated.push(index + 1, output, false);
            continue;
        }
        if let Some(output) = evaluate_calendar_expression(expression) {
            evaluated.push(index + 1, output, false);
            continue;
        }
        if let Some(result) = evaluate_aggregate_expression(expression) {
            let (output, error) = match result {
                Ok(output) => (output, false),
                Err(output) => (output, true),
            };
            evaluated.push(index + 1, output, error);
            continue;
        }
        if let Some(result) = evaluate_output_modifier(expression, &mut context) {
            let (output, error) = match result {
                Ok(output) => (output, false),
                Err(output) => (output, true),
            };
            evaluated.push(index + 1, output, error);
            continue;
        }
        let currency_rewritten = rewrite_currency(expression.to_string());
        let expression = currency_rewritten.as_str();
        if let Some(result) = evaluate_unit_conversion(expression, &mut context) {
            let (output, error) = match result {
                Ok(output) => (output, false),
                Err(output) => (output, true),
            };
            evaluated.push(index + 1, output, error);
            continue;
        }
        let mut normalized = rewrite_math_expression(expression).replace('^', "**");
        for function in [
            "ln", "log", "log2", "log10", "exp", "exp2", "pow", "cos", "acos", "cosh", "acosh",
            "sin", "asin", "sinh", "asinh", "tan", "atan", "atan2", "tanh", "atanh", "sqrt",
            "cbrt", "hypot", "abs",
        ] {
            if !normalized.contains(&format!("math::{function}")) {
                normalized =
                    normalized.replace(&format!("{function}("), &format!("math::{function}("));
            }
        }
        match eval_with_context_mut(&normalized, &mut context) {
            Ok(value) => {
                let assigned = if value == Value::Empty {
                    normalized.split_once('=').and_then(|(target, _)| {
                        let target = target.trim();
                        (!target.is_empty()
                            && target
                                .chars()
                                .all(|ch| ch == '_' || ch.is_ascii_alphanumeric()))
                        .then(|| context.get_value(target).cloned())
                        .flatten()
                    })
                } else {
                    None
                };
                let value = assigned.as_ref().unwrap_or(&value);
                let output = format_math_value(value);
                if output != "()" {
                    evaluated.push(index + 1, output, false);
                }
            }
            Err(error) => evaluated.push(index + 1, error.to_string(), true),
        }
    }
    evaluated.results
}

fn format_math_value(value: &Value) -> String {
    match value {
        Value::Float(value) => {
            if value.fract() == 0.0 && value.abs() < 1e15 {
                format!("{value:.0}")
            } else {
                let text = format!("{value:.10}");
                text.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
        Value::Int(value) => value.to_string(),
        Value::Boolean(value) => value.to_string(),
        Value::String(value) => value.clone(),
        Value::Tuple(values) => format!(
            "({})",
            values
                .iter()
                .map(format_math_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Empty => "()".into(),
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
