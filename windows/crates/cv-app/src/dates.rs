//! Dates the way the Mac app writes them, in US English.
use jiff::{Timestamp, ToSpan, civil::DateTime, tz::TimeZone};

/// Wall-clock time where a clip was recorded, ignoring any UTC offset.
pub fn recorded(text: &str) -> Option<DateTime> {
    let head: String = text.chars().take(19).collect();
    (head.len() == 19).then(|| head.replace(' ', "T").parse().ok()).flatten()
}

/// The engine stores UTC times such as `2026-12-22T09:30:00.123+00:00`.
pub fn engine(text: &str) -> Option<Timestamp> { text.parse().ok() }

/// `8:07 PM`, with the narrow space Apple puts before AM and PM.
pub fn time_of_day(at: DateTime) -> String { at.strftime("%-I:%M\u{202F}%p").to_string() }
/// `Jun 3, 2026`
pub fn short_day(at: DateTime) -> String { at.strftime("%b %-d, %Y").to_string() }
/// `June 2026`
pub fn month(at: DateTime) -> String { at.strftime("%B %Y").to_string() }
/// A moment in time on this PC's clock.
pub fn local(at: Timestamp) -> DateTime { TimeZone::system().to_datetime(at) }

/// When something was logged: `8:48:59 AM` today, and `Dec 22, 2026 at 9:30 PM`
/// on any other day.
pub fn logged(at: DateTime, now: DateTime) -> String {
    if at.date() == now.date() { at.strftime("%-I:%M:%S\u{202F}%p").to_string() } else { day_and_time(at) }
}
/// `Dec 22, 2026 at 9:30 PM`
pub fn day_and_time(at: DateTime) -> String { format!("{} at {}", short_day(at), time_of_day(at)) }

/// `December 22, 2026 at 9:30 PM`, Apple's long date with a short time.
pub fn long_day_and_time(at: DateTime) -> String { format!("{} at {}", at.strftime("%B %-d, %Y"), time_of_day(at)) }

const UNITS: [(i64, &str, &str); 6] = [
    (31_536_000, "y", "year"), (2_592_000, "mo", "month"), (604_800, "w", "week"),
    (86_400, "d", "day"), (3_600, "h", "hour"), (60, "m", "minute"),
];

fn unit(seconds: i64) -> Option<(i64, &'static str, &'static str)> {
    UNITS.iter().find(|u| seconds >= u.0).map(|u| (seconds / u.0, u.1, u.2))
}

/// `4h ago`, as in "Scanned 4h ago".
pub fn ago(at: Timestamp, now: Timestamp) -> String {
    let past = now.as_second() - at.as_second();
    match unit(past.abs()) {
        Some((n, short, _)) => if past < 0 { format!("in {n}{short}") } else { format!("{n}{short} ago") },
        None => format!("{}s ago", past.max(0)),
    }
}

/// `23 seconds ago`, `yesterday`, `last week`: Apple's `.relative(presentation: .named)`.
pub fn named(at: Timestamp, now: Timestamp) -> String {
    let past = (now.as_second() - at.as_second()).max(0);
    if past == 0 { return "now".into() }
    let (n, word) = unit(past).map_or((past, "second"), |u| (u.0, u.2));
    match (n, word) {
        (1, "day") => "yesterday".into(),
        (1, "week" | "month" | "year") => format!("last {word}"),
        (1, _) => format!("1 {word} ago"),
        _ => format!("{n} {word}s ago"),
    }
}

/// How long something took, for Activity: `under 1s`, `42s`, `1m 12s`.
pub fn spoken(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 { return String::new() }
    if seconds < 1.0 { return "under 1s".into() }
    let total = seconds.round() as i64;
    if seconds < 60.0 { return format!("{total}s") }
    if total < 3600 { format!("{}m {}s", total / 60, total % 60) } else { format!("{}h {}m", total / 3600, total % 3600 / 60) }
}

/// `m:ss` on the timeline.
pub fn clock(seconds: f64) -> String {
    let total = seconds.max(0.0) as i64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// The next moment a relative label can change, so an idle window can sleep.
pub fn next_change(at: Timestamp, now: Timestamp) -> std::time::Duration {
    let past = (now.as_second() - at.as_second()).max(0);
    let step = if past < 3_600 { 60 } else { 3_600 };
    let next = at.checked_add((past / step * step + step).seconds()).unwrap_or(now);
    std::time::Duration::from_secs((next.as_second() - now.as_second()).clamp(1, 3_600) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_dates_parse_with_and_without_fractions() {
        for text in ["2026-12-22T09:30:00Z", "2026-12-22T09:30:00.123Z", "2026-12-22T09:30:00+00:00", "2026-12-22T09:07:11.084221+00:00"] {
            assert!(engine(text).is_some(), "{text}");
        }
        assert!(engine("").is_none());
    }

    #[test]
    fn relative_labels_match_the_mac() {
        let now = engine("2026-12-22T12:00:00Z").unwrap();
        let at = |s: &str| engine(s).unwrap();
        assert_eq!(ago(at("2026-12-22T07:50:00Z"), now), "4h ago");
        assert_eq!(ago(at("2026-12-20T07:50:00Z"), now), "2d ago");
        assert_eq!(named(at("2026-12-22T11:59:37Z"), now), "23 seconds ago");
        assert_eq!(named(at("2026-12-21T11:00:00Z"), now), "yesterday");
        assert_eq!(named(at("2026-12-22T11:58:50Z"), now), "1 minute ago");
        assert_eq!(next_change(at("2026-12-22T11:58:50Z"), now).as_secs(), 50);
    }

    #[test]
    fn recorded_times_ignore_the_offset() {
        let at = recorded("2026-01-10T20:07:06-05:00").unwrap();
        assert_eq!(time_of_day(at), "8:07\u{202F}PM");
        assert_eq!(short_day(at), "Jan 10, 2026");
        assert_eq!(month(at), "January 2026");
        assert_eq!(logged(at, at), "8:07:06\u{202F}PM");
        assert_eq!(logged(at, recorded("2026-01-11T00:00:00").unwrap()), "Jan 10, 2026 at 8:07\u{202F}PM");
        assert!(recorded("2026-01-10").is_none() && recorded("").is_none());
        assert_eq!(spoken(72.4), "1m 12s");
        assert_eq!(spoken(0.3), "under 1s");
    }
}
