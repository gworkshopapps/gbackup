//! Plain-language formatting shared by every front end.

pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

pub fn ago(unix: Option<i64>) -> String {
    unix.map_or("never".into(), |t| ago_at(t, chrono::Utc::now().timestamp()))
}

/// How long ago that was at the moment `now`.
pub fn ago_at(t: i64, now: i64) -> String {
    let secs = (now - t).max(0);
    match secs {
        0..=59 => "just now".to_string(),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86_399 => format!("{} h ago", secs / 3600),
        86_400..=172_799 => "1 day ago".to_string(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// How long until then, for something still to come.
pub fn until(unix: i64, now: i64) -> String {
    match (unix - now).max(0) {
        0..=59 => "now".to_string(),
        s @ 60..=3599 => format!("in {} min", s / 60),
        s @ 3600..=86_399 => format!("in {} h", s / 3600),
        86_400..=172_799 => "in 1 day".to_string(),
        s => format!("in {} days", s / 86_400),
    }
}

pub fn date(unix: i64) -> String {
    chrono::DateTime::from_timestamp(unix, 0)
        .map(|d| d.with_timezone(&chrono::Local).format("%b %-d, %Y  %-I:%M %p").to_string())
        .unwrap_or_default()
}

pub fn duration(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs}s"),
        60..=3599 => format!("{}m {}s", secs / 60, secs % 60),
        _ => format!("{}h {}m", secs / 3600, (secs % 3600) / 60),
    }
}
