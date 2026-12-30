//! Local-time buckets shared by the usage scanners, the store and the charts.

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone, Timelike};

/// Days of usage history kept on disk, and the longest history a view asks for.
pub const RETENTION_DAYS: u16 = 365;

/// Hourly buckets every scanner keeps current: the 24-hour overview plus the
/// day before it.
pub const HOURLY_WINDOW_HOURS: i64 = 48;

/// The start of the hour containing `at`. Subtracts the elapsed part instead
/// of rebuilding a wall clock, so a repeated local hour at a DST transition
/// keeps its own UTC offset.
pub fn truncate_hour<T: TimeZone>(at: DateTime<T>) -> DateTime<T> {
    let elapsed = Duration::minutes(i64::from(at.minute()))
        + Duration::seconds(i64::from(at.second()))
        + Duration::nanoseconds(i64::from(at.nanosecond()));
    at - elapsed
}

/// The first hourly bucket of the window that ends with the hour of `now`.
pub fn hourly_window_start(now: DateTime<Local>) -> DateTime<Local> {
    truncate_hour(now) - Duration::hours(HOURLY_WINDOW_HOURS - 1)
}

/// The first representable instant of this local date. A backward transition
/// can repeat midnight, and a forward transition can skip it (or a whole day).
pub fn start_of_local_day(date: NaiveDate) -> DateTime<Local> {
    let midnight = date.and_time(chrono::NaiveTime::MIN);
    first_local_instant(|seconds| {
        let time = midnight.checked_add_signed(Duration::seconds(seconds))?;
        Local.from_local_datetime(&time).earliest()
    })
    .unwrap_or_else(|| Local.from_utc_datetime(&midnight))
}

fn first_local_instant<T>(resolve: impl Fn(i64) -> Option<T>) -> Option<T> {
    if let Some(midnight) = resolve(0) {
        return Some(midnight);
    }
    // Probe by hour, then narrow the gap to the second for historical offsets.
    let mut end = (1..=24)
        .map(|hour| hour * 3600)
        .find(|&s| resolve(s).is_some())?;
    let mut start = end - 3600;
    while end - start > 1 {
        let middle = (start + end) / 2;
        if resolve(middle).is_some() {
            end = middle;
        } else {
            start = middle;
        }
    }
    resolve(end)
}

#[test]
fn skipped_midnight_starts_at_the_end_of_the_gap() {
    for first in [0, 1, 1800, 3600, 3651, 86400] {
        assert_eq!(
            first_local_instant(|s| (s >= first).then_some(s)),
            Some(first)
        );
    }
}
