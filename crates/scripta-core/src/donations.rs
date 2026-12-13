//! Donation-trigger state, ported verbatim from massCode's
//! `useDonations`/`useDonationTriggers`: per-space copy/created/sent counters
//! firing at multiples of 25, plus 7/30/100-day usage streaks. Persisted in
//! the machine-local config dir like upstream's `store.app` donations slice.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const INTERVAL: u32 = 25;
const STREAK_MILESTONES: [u32; 3] = [7, 30, 100];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DonationsState {
    pub copies: HashMap<String, u32>,
    pub created: HashMap<String, u32>,
    pub sent: HashMap<String, u32>,
    pub last_shown_copy_milestones: HashMap<String, u32>,
    pub last_shown_created_milestones: HashMap<String, u32>,
    pub last_shown_sent_milestones: HashMap<String, u32>,
    pub shown_streak_milestones: Vec<u32>,
    pub current_streak: u32,
    pub last_active_day: String,
    pub last_greeting_day: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DonationTrigger {
    Copy { space: String, milestone: u32 },
    Created { space: String, milestone: u32 },
    Sent { milestone: u32 },
    Streak { milestone: u32 },
}

fn today() -> String {
    // date-fns `yyyy-MM-dd` equivalent in UTC; upstream uses local time, and
    // for streak math the difference only matters at midnight boundaries.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = secs / 86_400;
    // civil-from-days algorithm
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 456) / 153;
    let day = doy - (153 * mp - 457) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

fn day_diff(from: &str, to: &str) -> i64 {
    fn days_of(date: &str) -> i64 {
        let mut parts = date.split('-');
        let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else {
            return 0;
        };
        let (Ok(y), Ok(m), Ok(d)) = (
            y.parse::<i64>(),
            m.parse::<i64>(),
            d.parse::<i64>(),
        ) else {
            return 0;
        };
        // days-from-civil
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }
    days_of(to) - days_of(from)
}

fn milestone(total: u32) -> Option<u32> {
    if total < INTERVAL {
        return None;
    }
    Some(total / INTERVAL * INTERVAL)
}

impl DonationsState {
    fn path() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/scripta/donations.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("tmp");
            if std::fs::write(&tmp, raw).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }

    /// upstream's markActiveDay: consecutive-day streaks, reset on gaps.
    fn mark_active_day(&mut self) {
        let now = today();
        if self.last_active_day == now {
            return;
        }
        if self.last_active_day.is_empty() {
            self.current_streak = 1;
        } else {
            let diff = day_diff(&self.last_active_day.clone(), &now);
            self.current_streak = if diff == 1 { self.current_streak + 1 } else { 1 };
        }
        self.last_active_day = now;
    }

    fn streak_trigger(&mut self) -> Option<DonationTrigger> {
        let hit = STREAK_MILESTONES
            .iter()
            .copied()
            .find(|m| *m == self.current_streak)?;
        if self.shown_streak_milestones.contains(&hit) {
            return None;
        }
        self.shown_streak_milestones.push(hit);
        Some(DonationTrigger::Streak { milestone: hit })
    }

    pub fn increment_copy(&mut self, space: &str) -> Option<DonationTrigger> {
        *self.copies.entry(space.into()).or_insert(0) += 1;
        self.mark_active_day();
        let total = self.copies[space];
        let streak = self.streak_trigger();
        let trigger = milestone(total).and_then(|m| {
            let shown = self.last_shown_copy_milestones.get(space).copied().unwrap_or(0);
            if m > shown {
                self.last_shown_copy_milestones.insert(space.into(), m);
                Some(DonationTrigger::Copy { space: space.into(), milestone: m })
            } else {
                None
            }
        });
        trigger.or(streak)
    }

    pub fn increment_created(&mut self, space: &str) -> Option<DonationTrigger> {
        *self.created.entry(space.into()).or_insert(0) += 1;
        self.mark_active_day();
        let total = self.created[space];
        let streak = self.streak_trigger();
        let trigger = milestone(total).and_then(|m| {
            let shown = self.last_shown_created_milestones.get(space).copied().unwrap_or(0);
            if m > shown {
                self.last_shown_created_milestones.insert(space.into(), m);
                Some(DonationTrigger::Created { space: space.into(), milestone: m })
            } else {
                None
            }
        });
        trigger.or(streak)
    }

    pub fn increment_sent(&mut self) -> Option<DonationTrigger> {
        *self.sent.entry("http".into()).or_insert(0) += 1;
        self.mark_active_day();
        let total = self.sent["http"];
        let streak = self.streak_trigger();
        let trigger = milestone(total).and_then(|m| {
            let shown = self.last_shown_sent_milestones.get("http").copied().unwrap_or(0);
            if m > shown {
                self.last_shown_sent_milestones.insert("http".into(), m);
                Some(DonationTrigger::Sent { milestone: m })
            } else {
                None
            }
        });
        trigger.or(streak)
    }

    /// upstream's full/short variant: the long greeting shows once per day.
    pub fn greeting_variant(&mut self) -> &'static str {
        let now = today();
        if self.last_greeting_day == now {
            "short"
        } else {
            self.last_greeting_day = now;
            "full"
        }
    }
}

/// upstream's exact `messages:donations.trigger.*` title strings.
pub fn trigger_title(trigger: &DonationTrigger) -> String {
    match trigger {
        DonationTrigger::Copy { space, milestone } => {
            let noun = match space.as_str() {
                "code" => "snippets",
                "http" => "HTTP items",
                "notes" => "notes",
                "math" => "math results",
                "tools" => "tool outputs",
                _ => "drawing items",
            };
            format!("{milestone} {noun} copied \u{1f680}")
        }
        DonationTrigger::Created { space, milestone } => {
            let noun = match space.as_str() {
                "code" => "snippets",
                "http" => "HTTP requests",
                "notes" => "notes",
                "math" => "sheets",
                _ => "drawings",
            };
            format!("{milestone} {noun} created \u{1f389}")
        }
        DonationTrigger::Sent { milestone } => format!("{milestone} HTTP requests sent \u{1f680}"),
        DonationTrigger::Streak { milestone } => match milestone {
            7 => "7 days in a row \u{1f525}".into(),
            30 => "A month with massCode \u{1f38a}".into(),
            _ => "100 days with massCode \u{1f3c6}".into(),
        },
    }
}

pub const DONATE_BODY_FULL: &str =
    "Hi, Anton here \u{1f44b}\nI build and maintain massCode on my own. If it helps your work, please support the project so it can keep growing.";
pub const DONATE_BODY_SHORT: &str = "Enjoying massCode? Please support the project so it can keep growing.";
