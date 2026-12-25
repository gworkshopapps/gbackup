//! Automatic backups: when a plan is due, and quiet reasons to hold off.

use chrono::{Local, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};

use crate::config::{Config, Plan, PlanState};

// "Let all things be done decently and in order." 1 Corinthians 14:40 (KJV)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Only when asked.
    #[default]
    Off,
    /// Every so many hours.
    Every { hours: u32 },
    /// Once a day at this local time.
    Daily { hour: u8, minute: u8 },
}

impl Schedule {
    pub fn describe(&self) -> String {
        match self {
            Schedule::Off => "Off".into(),
            Schedule::Every { hours: 1 } => "Every hour".into(),
            Schedule::Every { hours } => format!("Every {hours} hours"),
            Schedule::Daily { hour, minute } => format!("Every day at {}", clock(*hour, *minute)),
        }
    }

    /// Parse `off`, `hourly`, `every:6h`, `daily@14:30`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        match s.as_str() {
            "off" | "never" | "manual" => return Some(Schedule::Off),
            "hourly" => return Some(Schedule::Every { hours: 1 }),
            "daily" => return Some(Schedule::Daily { hour: 2, minute: 0 }),
            _ => {}
        }
        if let Some(rest) = s.strip_prefix("every:") {
            let hours: u32 = rest.trim_end_matches('h').parse().ok()?;
            return (1..=168).contains(&hours).then_some(Schedule::Every { hours });
        }
        if let Some(rest) = s.strip_prefix("daily@") {
            let (h, m) = rest.split_once(':')?;
            let (hour, minute): (u8, u8) = (h.parse().ok()?, m.parse().ok()?);
            return (hour < 24 && minute < 60).then_some(Schedule::Daily { hour, minute });
        }
        None
    }
}

pub fn clock(hour: u8, minute: u8) -> String {
    let (h12, ampm) = match hour {
        0 => (12, "AM"),
        1..=11 => (hour, "AM"),
        12 => (12, "PM"),
        _ => (hour - 12, "PM"),
    };
    format!("{h12}:{minute:02} {ampm}")
}

/// A time of day as a person types it: "1:30 PM", "1:30pm", "13:30", "1330",
/// "9", "9 am", "7.45p". `None` when it is not a time.
pub fn parse_clock(text: &str) -> Option<(u8, u8)> {
    let t = text.trim().to_ascii_lowercase();
    let (body, half) = if let Some(b) = t.strip_suffix("am").or_else(|| t.strip_suffix("a.m.")).or_else(|| t.strip_suffix('a')) {
        (b, Some(false))
    } else if let Some(b) = t.strip_suffix("pm").or_else(|| t.strip_suffix("p.m.")).or_else(|| t.strip_suffix('p')) {
        (b, Some(true))
    } else {
        (t.as_str(), None)
    };
    let body = body.trim();
    if body.is_empty() || !body.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | ' ' | 'h')) {
        return None;
    }
    let parts: Vec<&str> = body.split([':', '.', ' ', 'h']).filter(|p| !p.is_empty()).collect();
    let (h, m): (u32, u32) = match parts.as_slice() {
        [one] if one.len() <= 2 => (one.parse().ok()?, 0),
        // "130" or "1330": the last two digits are the minutes.
        [one] if one.len() <= 4 => (one[..one.len() - 2].parse().ok()?, one[one.len() - 2..].parse().ok()?),
        [h, m] if m.len() == 2 => (h.parse().ok()?, m.parse().ok()?),
        _ => return None,
    };
    if m > 59 {
        return None;
    }
    let h = match half {
        None if h <= 23 => h,
        Some(false) if (1..=12).contains(&h) => h % 12,
        Some(true) if (1..=12).contains(&h) => h % 12 + 12,
        _ => return None,
    };
    Some((h as u8, m as u8))
}

/// After a failed attempt, wait this long before trying again by itself.
const RETRY_AFTER_FAILURE_SECS: i64 = 15 * 60;

// "Go to the ant, thou sluggard; consider her ways, and be wise:" Proverbs 6:6 (KJV)
/// When the plan should next run by itself (unix seconds). `None` if not scheduled.
/// A time at or before `now` means it is due.
pub fn next_run(schedule: Schedule, state: &PlanState, now: i64) -> Option<i64> {
    // A last backup dated in the future means the clock was wrong when it ran.
    // Trusting it would put the next run off until that date: treat it as unknown.
    let last_success = state.last_success_unix.filter(|t| *t <= now + 3600);
    let wanted = match schedule {
        Schedule::Off => return None,
        Schedule::Every { hours } => match last_success {
            Some(last) => last + i64::from(hours.max(1)) * 3600,
            None => now,
        },
        Schedule::Daily { hour, minute } => {
            let time = NaiveTime::from_hms_opt(u32::from(hour), u32::from(minute), 0)?;
            let now_local = Local.timestamp_opt(now, 0).single()?;
            // On the day the clocks go forward the chosen time may not exist
            // (02:30 in most of the US and Europe): use the hour after it.
            let on_day = now_local.date_naive().and_time(time);
            let today = Local
                .from_local_datetime(&on_day)
                .earliest()
                .or_else(|| Local.from_local_datetime(&(on_day + chrono::Duration::hours(1))).earliest())?
                .timestamp();
            // The most recent scheduled moment that has already passed.
            let slot = if today <= now { today } else { today - 86_400 };
            match last_success {
                Some(last) if last >= slot => slot + 86_400,
                Some(_) => slot,
                None => now,
            }
        }
    };
    // Do not hammer a destination that just failed.
    // A run that stopped only because the destination went away is not a
    // failure to cool off from: it carries on the moment it is back.
    let earliest = match (state.last_attempt_unix, &state.last_error) {
        (Some(_), Some(_)) if state.waiting_for_destination => i64::MIN,
        // A run cut off part-way (GBackup closed, the computer shut down)
        // did not fail: it carries on as soon as GBackup is back, with a
        // minute between tries so a run that dies at once cannot spin.
        (Some(attempt), _) if state.in_progress => attempt + 60,
        (Some(attempt), Some(_)) => attempt + RETRY_AFTER_FAILURE_SECS,
        _ => i64::MIN,
    };
    Some(wanted.max(earliest))
}

/// A reason to hold a due backup for now. None of these need the user to do
/// anything urgent; the backup starts by itself once the reason clears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Hold {
    /// The drive or network share is not connected.
    DestinationUnavailable,
    /// Running on battery and it is getting low.
    LowBattery { percent: u8 },
    /// The person stopped it, and has not started it again.
    StoppedByPerson,
}

impl Hold {
    pub fn describe(&self) -> String {
        match self {
            Hold::DestinationUnavailable => {
                "Waiting for the backup destination to be connected. It will start by itself.".into()
            }
            Hold::StoppedByPerson => "Stopped by you. Automatic backups start again once you press Back Up Now.".into(),
            Hold::LowBattery { percent } => {
                format!("Holding off while the battery is low ({percent}%). It will start when plugged in.")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Auto {
    NotScheduled,
    /// Scheduled, not due yet.
    Waiting { next_unix: i64 },
    /// Due and nothing in the way: start it.
    Due,
    /// Due, but held for now.
    Held { hold: Hold, since_unix: i64 },
}

/// Battery percentage if the machine is running on battery, else None.
pub fn on_battery_percent() -> Option<u8> {
    let manager = starship_battery::Manager::new().ok()?;
    for battery in manager.batteries().ok()?.flatten() {
        if battery.state() == starship_battery::State::Discharging {
            let pct = battery.state_of_charge().value * 100.0;
            return Some(pct.round().clamp(0.0, 100.0) as u8);
        }
    }
    None
}

/// Battery level below which automatic backups wait for power.
pub const LOW_BATTERY_PERCENT: u8 = 30;

pub fn hold_reason(config: &Config, plan: &Plan) -> Option<Hold> {
    // Stopped by hand stays stopped: nothing is looked at or reconnected for it.
    if config.state(&plan.name).stopped_by_person {
        return Some(Hold::StoppedByPerson);
    }
    if !crate::engine::destination_available(plan) {
        // A backup of this plan running in another window or command owns
        // its destination, and does its own waiting and reconnecting: a share
        // that is slow to answer because it is being written to is left alone.
        if crate::engine::plan_lock(config, &plan.name).is_err() {
            return Some(Hold::DestinationUnavailable);
        }
        // A dropped network share is reconnected quietly when its machine
        // answers; the backup then starts on the next look.
        if crate::engine::reconnect(plan) {
            return None;
        }
        return Some(Hold::DestinationUnavailable);
    }
    if config.settings.wait_on_low_battery {
        if let Some(percent) = on_battery_percent() {
            if percent < LOW_BATTERY_PERCENT {
                return Some(Hold::LowBattery { percent });
            }
        }
    }
    None
}

pub fn auto_status(config: &Config, plan: &Plan, now: i64) -> Auto {
    let state = config.state(&plan.name);
    match next_run(plan.schedule, &state, now) {
        None => Auto::NotScheduled,
        Some(next) if next > now => Auto::Waiting { next_unix: next },
        Some(next) => match hold_reason(config, plan) {
            Some(hold) => Auto::Held { hold, since_unix: next },
            None => Auto::Due,
        },
    }
}

/// Whether GBackup should check this backup by itself now: once a week, when
/// the last backup went well and nothing holds a backup back either.
pub fn check_due(config: &Config, plan: &Plan, now: i64) -> bool {
    let state = config.state(&plan.name);
    config.settings.auto_check
        && plan.schedule != Schedule::Off
        && state.last_success_unix.is_some()
        && state.last_error.is_none()
        && !state.in_progress
        && state.check_problem.is_none()
        && state.last_check_unix.max(state.last_verified_unix).is_none_or(|t| now - t > 7 * 86_400)
        && on_battery_percent().is_none()
        && hold_reason(config, plan).is_none()
}

/// The backups with a schedule whose last good one is more than three days
/// old. One that has never finished counts from its last try, so a first
/// backup that was stopped or failed is not left unprotected without a word.
pub fn overdue(config: &Config, now: i64) -> Vec<String> {
    // One dated in the future was made with a wrong clock, and says nothing.
    let since = |s: PlanState| match s.last_success_unix {
        Some(t) if t > now + 3600 => Some(0),
        Some(t) => Some(t),
        None => s.last_attempt_unix,
    };
    config.plans.iter().filter(|p| p.schedule != Schedule::Off).filter(|p| since(config.state(&p.name)).is_some_and(|t| now - t > 3 * 86_400)).map(|p| p.name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_is_checked_once_a_week_and_never_when_that_is_off() {
        let dir = std::env::temp_dir().join(format!("gbackup-check-due-{}", std::process::id()));
        let now = 1_800_000_000;
        let mut config = Config::load_from(&dir).unwrap();
        let mut plan: Plan = toml::from_str(&format!("name = \"a\"\nsources = []\ndestination = {:?}", dir.display().to_string())).unwrap();
        plan.schedule = Schedule::Every { hours: 6 };
        // A destination that is there holds a backup.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config"), b"x").unwrap();
        let due = |change: &dyn Fn(&mut PlanState), config: &Config| {
            let mut state = PlanState { last_success_unix: Some(now - 60), ..Default::default() };
            change(&mut state);
            config.save_state("a", &state).unwrap();
            check_due(config, &plan, now)
        };
        // On a laptop that is not plugged in, nothing is due at all.
        let plugged = on_battery_percent().is_none();
        assert_eq!(due(&|_| (), &config), plugged);
        assert_eq!(due(&|s| s.last_check_unix = Some(now - 8 * 86_400), &config), plugged);
        assert!(!due(&|s| s.last_check_unix = Some(now - 86_400), &config));
        assert!(!due(&|s| s.last_verified_unix = Some(now - 86_400), &config), "a full verify counts too");
        assert!(!due(&|s| s.last_error = Some("x".into()), &config));
        assert!(!due(&|s| s.last_success_unix = None, &config));
        assert!(!due(&|s| s.check_problem = Some("x".into()), &config), "a known problem is for the person now");
        config.settings.auto_check = false;
        assert!(!due(&|_| (), &config));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_first_backup_that_never_finished_is_overdue_too() {
        let dir = std::env::temp_dir().join(format!("gbackup-overdue-{}", std::process::id()));
        let now = 1_800_000_000;
        let mut config = Config::load_from(&dir).unwrap();
        let mut plan: Plan = toml::from_str("name = \"a\"\nsources = []\ndestination = \"/nowhere\"").unwrap();
        plan.schedule = Schedule::Every { hours: 6 };
        config.plans.push(plan);
        let late = |state: PlanState| {
            config.save_state("a", &state).unwrap();
            !overdue(&config, now).is_empty()
        };
        assert!(!late(PlanState::default()), "never tried");
        assert!(!late(PlanState { last_attempt_unix: Some(now - 86_400), ..Default::default() }));
        assert!(late(PlanState { last_attempt_unix: Some(now - 4 * 86_400), stopped_by_person: true, ..Default::default() }));
        assert!(!late(PlanState { last_attempt_unix: Some(now - 4 * 86_400), last_success_unix: Some(now - 60), ..Default::default() }));
        assert!(late(PlanState { last_success_unix: Some(now - 4 * 86_400), last_attempt_unix: Some(now - 60), ..Default::default() }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_a_typed_time() {
        for (text, want) in [
            ("1:30 PM", Some((13, 30))), ("1:30pm", Some((13, 30))), ("13:30", Some((13, 30))), ("1330", Some((13, 30))),
            ("9", Some((9, 0))), ("9 am", Some((9, 0))), ("12 am", Some((0, 0))), ("12:05 pm", Some((12, 5))), ("7.45p", Some((19, 45))),
            ("0:00", Some((0, 0))), ("23:59", Some((23, 59))), ("130", Some((1, 30))), (" 6:15 a.m. ", Some((6, 15))),
            ("24:00", None), ("13 pm", None), ("9:60", None), ("soon", None), ("", None), ("1:3", None), ("-1", None),
        ] {
            assert_eq!(parse_clock(text), want, "{text:?}");
        }
    }

    fn state(last_success: Option<i64>) -> PlanState {
        PlanState { last_success_unix: last_success, ..Default::default() }
    }

    #[test]
    fn off_never_runs() {
        assert_eq!(next_run(Schedule::Off, &state(None), 1_000_000), None);
    }

    #[test]
    fn never_backed_up_is_due_now() {
        let now = 1_800_000_000;
        assert_eq!(next_run(Schedule::Every { hours: 6 }, &state(None), now), Some(now));
        assert_eq!(next_run(Schedule::Daily { hour: 2, minute: 0 }, &state(None), now), Some(now));
    }

    #[test]
    fn every_n_hours_counts_from_last_success() {
        let now = 1_800_000_000;
        let next = next_run(Schedule::Every { hours: 6 }, &state(Some(now - 3600)), now).unwrap();
        assert_eq!(next, now + 5 * 3600);
        assert!(next_run(Schedule::Every { hours: 6 }, &state(Some(now - 7 * 3600)), now).unwrap() <= now);
    }

    #[test]
    fn daily_is_due_once_the_time_has_passed() {
        let now = Local::now().timestamp();
        let lt = Local.timestamp_opt(now, 0).unwrap();
        use chrono::Timelike;
        let (h, m) = (lt.hour() as u8, lt.minute() as u8);
        // Scheduled for this very minute, last success two days ago: due.
        let s = Schedule::Daily { hour: h, minute: m };
        assert!(next_run(s, &state(Some(now - 2 * 86_400)), now).unwrap() <= now);
        // Already ran since today's slot: next is tomorrow.
        assert!(next_run(s, &state(Some(now)), now).unwrap() > now);
    }

    #[test]
    fn failure_backs_off() {
        let now = 1_800_000_000;
        let st = PlanState {
            last_attempt_unix: Some(now - 60),
            last_error: Some("boom".into()),
            ..Default::default()
        };
        assert_eq!(next_run(Schedule::Every { hours: 1 }, &st, now), Some(now - 60 + RETRY_AFTER_FAILURE_SECS));
    }

    #[test]
    fn a_dropped_destination_does_not_back_off() {
        let now = 1_800_000_000;
        let st = PlanState {
            last_attempt_unix: Some(now - 60),
            last_error: Some("not connected".into()),
            waiting_for_destination: true,
            ..Default::default()
        };
        assert_eq!(next_run(Schedule::Every { hours: 1 }, &st, now), Some(now));
    }

    #[test]
    fn parses_schedules() {
        assert_eq!(Schedule::parse("off"), Some(Schedule::Off));
        assert_eq!(Schedule::parse("hourly"), Some(Schedule::Every { hours: 1 }));
        assert_eq!(Schedule::parse("every:6h"), Some(Schedule::Every { hours: 6 }));
        assert_eq!(Schedule::parse("daily@14:30"), Some(Schedule::Daily { hour: 14, minute: 30 }));
        assert_eq!(Schedule::parse("daily@25:00"), None);
        assert_eq!(Schedule::parse("every:0h"), None);
    }
    #[test]
    fn a_run_cut_off_carries_on_within_a_minute_not_fifteen() {
        let now = 1_800_000_000;
        let state = PlanState {
            last_attempt_unix: Some(now - 120),
            last_error: Some("old trouble".into()),
            in_progress: true,
            ..PlanState::default()
        };
        assert!(next_run(Schedule::Every { hours: 24 }, &state, now).unwrap() <= now);
        let failed = PlanState { in_progress: false, ..state };
        assert!(next_run(Schedule::Every { hours: 24 }, &failed, now).unwrap() > now);
    }

}
