//! Live currency rates for the math notebook, mirroring massCode's
//! `currencyRates.ts`: fiat from open.er-api.com, crypto from CoinGecko
//! inverted to per-USD units, merged over the previous snapshot so a partial
//! outage never loses coverage, cached in the vault for one hour.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

const CACHE_TTL_MS: u64 = 3_600_000;

/// Upstream's exact CoinGecko id mapping; rates invert the USD price.
const CRYPTO_IDS: &[(&str, &str)] = &[
    ("BTC", "bitcoin"),
    ("ETH", "ethereum"),
    ("SOL", "solana"),
    ("DOGE", "dogecoin"),
    ("XRP", "ripple"),
    ("ADA", "cardano"),
    ("DOT", "polkadot"),
    ("LTC", "litecoin"),
    ("AVAX", "avalanche-2"),
    ("SHIB", "shiba-inu"),
    ("BNB", "binancecoin"),
    ("USDT", "tether"),
    ("USDC", "usd-coin"),
    ("XLM", "stellar"),
    ("XMR", "monero"),
    ("EOS", "eos"),
    ("TRX", "tron"),
    ("DASH", "dash"),
    ("NEO", "neo"),
    ("BCH", "bitcoin-cash"),
    ("ETC", "ethereum-classic"),
];

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct CurrencyCache {
    pub rates: BTreeMap<String, f64>,
    #[serde(rename = "fetchedAt")]
    pub fetched_at: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn normalize_rates(rates: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
    let mut normalized: BTreeMap<String, f64> = rates
        .iter()
        .filter(|(_, value)| value.is_finite() && **value > 0.0)
        .map(|(code, value)| (code.clone(), *value))
        .collect();
    normalized.insert("USD".into(), 1.0);
    normalized
}

fn fetch_fiat_rates() -> Option<BTreeMap<String, f64>> {
    let mut response = ureq::get("https://open.er-api.com/v6/latest/USD")
        .call()
        .ok()?;
    let body: serde_json::Value = response.body_mut().read_json().ok()?;
    if body.get("result").and_then(|r| r.as_str()) != Some("success") {
        return None;
    }
    let rates = body.get("rates")?.as_object()?;
    let mut out = BTreeMap::new();
    for (code, value) in rates {
        if let Some(value) = value.as_f64() {
            out.insert(code.clone(), value);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn fetch_crypto_rates() -> Option<BTreeMap<String, f64>> {
    let ids = CRYPTO_IDS
        .iter()
        .map(|(_, id)| *id)
        .collect::<Vec<_>>()
        .join(",");
    let url = format!("https://api.coingecko.com/api/v3/simple/price?ids={ids}&vs_currencies=usd");
    let mut response = ureq::get(&url).call().ok()?;
    let body: serde_json::Value = response.body_mut().read_json().ok()?;
    let mut out = BTreeMap::new();
    for (code, coin_id) in CRYPTO_IDS {
        if let Some(usd) = body
            .get(coin_id)
            .and_then(|row| row.get("usd"))
            .and_then(|v| v.as_f64())
            && usd > 0.0
        {
            out.insert((*code).to_string(), 1.0 / usd);
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn cache_path(root: &Path) -> std::path::PathBuf {
    root.join(".masscode").join("currency-cache.json")
}

pub fn load_currency_cache(root: &Path) -> Option<CurrencyCache> {
    let text = fs::read_to_string(cache_path(root)).ok()?;
    serde_json::from_str(&text).ok()
}

fn store_currency_cache(root: &Path, cache: &CurrencyCache) {
    if let Some(parent) = cache_path(root).parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string(cache) {
        let _ = fs::write(cache_path(root), text);
    }
}

/// Resolve rates with upstream's cache semantics: serve the fresh cache inside
/// the TTL, otherwise fetch fiat and crypto independently, merge fresh values
/// over the previous snapshot so a one-sided outage keeps stale coverage for
/// the failing side, and fall back to the stale cache when both sides fail.
pub fn resolve_currency_rates(root: &Path) -> Option<CurrencyCache> {
    let cached = load_currency_cache(root);
    if let Some(cache) = &cached
        && now_ms().saturating_sub(cache.fetched_at) < CACHE_TTL_MS
    {
        return Some(cache.clone());
    }
    let fiat = fetch_fiat_rates();
    let crypto = fetch_crypto_rates();
    if fiat.is_none() && crypto.is_none() {
        return cached;
    }
    let mut merged = cached
        .as_ref()
        .map(|cache| cache.rates.clone())
        .unwrap_or_default();
    if let Some(fiat) = fiat {
        merged.extend(fiat);
    }
    if let Some(crypto) = crypto {
        merged.extend(crypto);
    }
    let cache = CurrencyCache {
        rates: normalize_rates(&merged),
        fetched_at: now_ms(),
    };
    store_currency_cache(root, &cache);
    Some(cache)
}

/// Force a network refresh bypassing the cache TTL, for the settings-pane
/// refresh buttons; `crypto_only` mirrors upstream's separate refresh
/// actions, merging fresh values over the cached snapshot either way.
pub fn refresh_currency_rates(root: &Path, crypto_only: bool) -> Option<CurrencyCache> {
    let cached = load_currency_cache(root);
    let fiat = if crypto_only { None } else { fetch_fiat_rates() };
    let crypto = fetch_crypto_rates();
    if fiat.is_none() && crypto.is_none() {
        return cached;
    }
    let mut merged = cached
        .as_ref()
        .map(|cache| cache.rates.clone())
        .unwrap_or_default();
    if let Some(fiat) = fiat {
        merged.extend(fiat);
    }
    if let Some(crypto) = crypto {
        merged.extend(crypto);
    }
    let cache = CurrencyCache {
        rates: normalize_rates(&merged),
        fetched_at: now_ms(),
    };
    store_currency_cache(root, &cache);
    Some(cache)
}

static ACTIVE_RATES: RwLock<Option<BTreeMap<String, f64>>> = RwLock::new(None);

/// Publish rates to the math evaluator, mirroring upstream's recreated math
/// instance once the service resolves.
pub fn set_active_currency_rates(rates: BTreeMap<String, f64>) {
    if let Ok(mut active) = ACTIVE_RATES.write() {
        *active = Some(rates);
    }
}

/// How many currency codes the active table carries, for status display.
pub fn active_currency_count() -> usize {
    ACTIVE_RATES
        .read()
        .ok()
        .and_then(|active| active.as_ref().map(|rates| rates.len()))
        .unwrap_or(0)
}

/// The per-USD rate for a currency code (USD itself is 1.0), exact-uppercase
/// first with a case-insensitive fallback so `usd` and `USD` both convert.
pub fn currency_rate(code: &str) -> Option<f64> {
    let active = ACTIVE_RATES.read().ok()?;
    let rates = active.as_ref()?;
    if let Some(rate) = rates.get(code) {
        return Some(*rate);
    }
    let upper = code.to_ascii_uppercase();
    rates.get(&upper).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_usd_at_one() {
        let mut rates = BTreeMap::new();
        rates.insert("EUR".to_string(), 0.92);
        let normalized = normalize_rates(&rates);
        assert_eq!(normalized.get("USD"), Some(&1.0));
        assert_eq!(normalized.get("EUR"), Some(&0.92));
    }
}
