//! How long ago something was, the one way every row, header and message
//! says it (`ago`): `4m` in a column, `4m ago` in a sentence, in its
//! largest unit, from under a minute to years. It took the place of the
//! eighteen functions that each said it a little differently (text.js's
//! `ago`, the boards', the relay's, the pickers').
//!
//! When something came, written for the end of a row: today's clock time
//! alone ("9:42 AM"), then "Yesterday 6:05 PM", the weekday within the
//! week ("Mon 2:10 PM"), the date within the year ("Nov 3, 2:10 PM"), and
//! the date alone before it ("Nov 3 2025"). A time still to come (a
//! meeting's start, a routine's next run) reads the same way forward
//! ("Tomorrow 3:00 PM", "Fri 2:30 PM").
//!
//! How long something took (`span`, "1h12m") and how long until a
//! reminder (`until`, "in 2h 10m") are here too.
//!
//! The Notifications view and window say this rather than how long ago
//! ("2h"), since a notification is looked back on, often days later, and
//! "3d" says less than "Mon 2:10 PM". The clock is 12-hour, as every other
//! time the workspace shows. New with this feature, with no tmux-version
//! file behind it.

use jiff::Zoned;

/// How a time gone by is said: `Short` for a column (`<1m`, `4m`), `Ago`
/// in a sentence (`just now`, `4m ago`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Short,
    Ago,
}

/// How long ago `at` (seconds since the epoch) was at `now_secs`, in its
/// largest unit: `<1m`, `4m`, `2h`, `3d`, `4mo`, `2y`, said as `said`
/// asks; empty for no time (none, or 0).
pub fn ago(at: Option<i64>, now_secs: i64, said: Said) -> String {
    let Some(at) = at.filter(|s| *s != 0) else {
        return String::new();
    };
    let s = (now_secs - at).max(0);
    let short = match s {
        ..60 if said == Said::Ago => return "just now".into(),
        ..60 => "<1m".into(),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        86_400..5_184_000 => format!("{}d", s / 86_400),
        5_184_000..63_072_000 => format!("{}mo", s / 2_592_000),
        _ => format!("{}y", s / 31_536_000),
    };
    match said {
        Said::Short => short,
        Said::Ago => format!("{short} ago"),
    }
}

/// `ms` (since the epoch) as the row's end says it, read in `now`'s time
/// zone; empty for a time that can't be.
pub fn stamp(ms: i64, now: &Zoned) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(ms) else {
        return String::new();
    };
    let at = at.to_zoned(now.time_zone().clone());
    let clock = at.strftime("%-I:%M %p");
    let days = (now.date() - at.date()).get_days();
    match days {
        0 => clock.to_string(),
        1 => format!("Yesterday {clock}"),
        -1 => format!("Tomorrow {clock}"),
        2..=6 | -6..=-2 => format!("{} {clock}", at.strftime("%a")),
        _ if at.year() == now.year() => format!("{}, {clock}", at.strftime("%b %-d")),
        _ => at.strftime("%b %-d %Y").to_string(),
    }
}

/// When a notification came, as its row says it: its stamp, or, for a
/// meeting still to come, "Starts" and when. Compared by the second, since
/// a view's now may be read in whole seconds while a notification that has
/// just come carries its milliseconds.
pub fn notice(ms: i64, now: &Zoned) -> String {
    if ms.div_euclid(1000) > now.timestamp().as_second() {
        format!("Starts {}", stamp(ms, now))
    } else {
        stamp(ms, now)
    }
}

/// How every clock time the workspace shows is written: "3:05 PM".
pub const CLOCK: &str = "%-I:%M %p";

/// `ms` as a clock time alone ("9:42 AM"), for a row under its day's
/// heading.
pub fn clock(ms: i64, now: &Zoned) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .map(|t| {
            t.to_zoned(now.time_zone().clone())
                .strftime(CLOCK)
                .to_string()
        })
        .unwrap_or_default()
}

/// `ms` for a row under its source's heading, in a narrow column: today's
/// clock time alone, then "Yest 6:05 PM", the weekday within the week
/// ("Mon 2:10 PM"), and the date before it ("Nov 3 2:10 PM", with its year
/// from another year), at most
/// `SHORT_WIDTH` columns.
pub fn short(ms: i64, now: &Zoned) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(ms) else {
        return String::new();
    };
    let at = at.to_zoned(now.time_zone().clone());
    let clock = at.strftime(CLOCK);
    match (now.date() - at.date()).get_days() {
        0 => clock.to_string(),
        1 => format!("Yest {clock}"),
        2..=6 => format!("{} {clock}", at.strftime("%a")),
        _ if at.year() == now.year() => format!("{} {clock}", at.strftime("%b %-d")),
        // Another year's: the year in its date, the time after it.
        _ => format!("{} {clock}", at.strftime("%b %-d %Y")),
    }
}

/// `ms` for a row under its source's heading in a column too narrow for
/// `short`: today's clock time alone, else its day alone ("Yest", "Mon",
/// "Nov 3"), so a row from another day never reads as today's; at most 8
/// columns. Its date has no year, which the two weeks a notification is
/// kept never leave in doubt.
pub fn compact(ms: i64, now: &Zoned) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(ms) else {
        return String::new();
    };
    let at = at.to_zoned(now.time_zone().clone());
    match (now.date() - at.date()).get_days() {
        0 => at.strftime(CLOCK).to_string(),
        1 => "Yest".into(),
        2..=6 => at.strftime("%a").to_string(),
        _ => at.strftime("%b %-d").to_string(),
    }
}

/// How long a stretch of seconds is, in its two largest units with no
/// space between them, a zero second unit left out: `<1m`, `12m`, `1h12m`,
/// `2h`, `2d3h`.
pub fn span(seconds: i64) -> String {
    let s = seconds.max(0);
    let two = |big: i64, big_unit: &str, small: i64, small_unit: &str| {
        if small == 0 {
            format!("{big}{big_unit}")
        } else {
            format!("{big}{big_unit}{small}{small_unit}")
        }
    };
    if s < 60 {
        "<1m".into()
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else if s < 86_400 {
        two(s / 3600, "h", s % 3600 / 60, "m")
    } else {
        two(s / 86_400, "d", s % 86_400 / 3600, "h")
    }
}

/// How long until a time in seconds, for a reminder: `in 45m`, `in 2h 10m`,
/// `in 3d`.
pub fn until(at_secs: i64, now_ms: i64) -> String {
    let m = ((at_secs * 1000 - now_ms) as f64 / 60_000.0)
        .ceil()
        .max(1.0) as i64;
    if m < 60 {
        format!("in {m}m")
    } else if m < 1440 {
        let rest = if m % 60 != 0 {
            format!(" {}m", m % 60)
        } else {
            String::new()
        };
        format!("in {}h{rest}", m / 60)
    } else {
        format!("in {}d", (m as f64 / 1440.0).round() as i64)
    }
}

/// The widest `short` writes: "Dec 30 2026 12:10 PM".
pub const SHORT_WIDTH: usize = 20;

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-11 09:42 UTC, a Wednesday.
    fn now() -> Zoned {
        jiff::civil::date(2026, 11, 11)
            .at(9, 42, 0, 0)
            .to_zoned(jiff::tz::TimeZone::UTC)
            .unwrap()
    }

    fn ms(month: i8, day: i8, hour: i8, minute: i8, year: i16) -> i64 {
        jiff::civil::date(year, month, day)
            .at(hour, minute, 0, 0)
            .to_zoned(jiff::tz::TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_millisecond()
    }

    #[test]
    fn a_narrow_rows_time_keeps_its_day() {
        assert_eq!(compact(ms(11, 11, 9, 1, 2026), &now()), "9:01 AM");
        assert_eq!(compact(ms(11, 10, 9, 42, 2026), &now()), "Yest");
        assert_eq!(compact(ms(11, 9, 9, 42, 2026), &now()), "Mon");
        assert_eq!(compact(ms(11, 3, 9, 42, 2026), &now()), "Nov 3");
        assert_eq!(compact(ms(12, 30, 9, 42, 2025), &now()), "Dec 30");
    }

    #[test]
    fn every_clock_time_is_written_the_same_twelve_hour_way() {
        let afternoon = ms(11, 11, 15, 5, 2026);
        assert_eq!(clock(afternoon, &now()), "3:05 PM");
        assert_eq!(stamp(afternoon, &now()), "3:05 PM");
        // The grid, reminders, Usage, autopilot and the Slack Home tab
        // write `CLOCK` as it reads; History, Reopen, the Inbox and the
        // menus' words name it. None writes a 24-hour clock.
        // The workspace's other crates too, which hold code that was under src.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut stack = vec![root.join("src"), root.join("crates")];
        let mut found = Vec::new();
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let twenty_four = ["\"%H:%M\"", concat!("%-", "H:%M")];
                    if twenty_four.iter().any(|f| text.contains(f)) {
                        found.push(path.display().to_string());
                    }
                }
            }
        }
        assert!(found.is_empty(), "a 24-hour clock in {found:?}");
    }

    #[test]
    fn a_stamp_says_as_much_of_the_date_as_it_needs() {
        let n = now();
        assert_eq!(stamp(ms(11, 11, 9, 42, 2026), &n), "9:42 AM");
        assert_eq!(stamp(ms(11, 10, 18, 5, 2026), &n), "Yesterday 6:05 PM");
        assert_eq!(stamp(ms(11, 8, 14, 10, 2026), &n), "Sun 2:10 PM");
        assert_eq!(stamp(ms(10, 3, 14, 10, 2026), &n), "Oct 3, 2:10 PM");
        assert_eq!(stamp(ms(11, 3, 14, 10, 2025), &n), "Nov 3 2025");
        assert_eq!(stamp(ms(11, 12, 15, 0, 2026), &n), "Tomorrow 3:00 PM");
        assert_eq!(stamp(ms(11, 13, 14, 30, 2026), &n), "Fri 2:30 PM");
        assert_eq!(stamp(ms(11, 17, 14, 30, 2026), &n), "Tue 2:30 PM");
        assert_eq!(stamp(ms(11, 18, 14, 30, 2026), &n), "Nov 18, 2:30 PM");
        assert_eq!(short(ms(11, 11, 9, 42, 2026), &n), "9:42 AM");
        assert_eq!(short(ms(11, 10, 18, 5, 2026), &n), "Yest 6:05 PM");
        assert_eq!(short(ms(11, 8, 14, 10, 2026), &n), "Sun 2:10 PM");
        assert_eq!(short(ms(10, 3, 14, 10, 2026), &n), "Oct 3 2:10 PM");
        let widest = short(ms(10, 13, 12, 10, 2026), &n);
        assert_eq!(widest, "Oct 13 12:10 PM");
        assert_eq!(short(ms(11, 3, 14, 10, 2025), &n), "Nov 3 2025 2:10 PM");
        assert_eq!(short(ms(12, 30, 12, 10, 2025), &n).len(), SHORT_WIDTH);
    }

    #[test]
    fn how_long_ago_is_said_in_its_largest_unit() {
        let now = 1_000_000_000;
        let said = |secs: i64, said| ago(Some(now - secs), now, said);
        assert_eq!(ago(None, now, Said::Short), "");
        assert_eq!(ago(Some(0), now, Said::Ago), "");
        assert_eq!(said(10, Said::Short), "<1m");
        assert_eq!(said(10, Said::Ago), "just now");
        assert_eq!(said(300, Said::Short), "5m");
        assert_eq!(said(7200, Said::Ago), "2h ago");
        assert_eq!(said(3 * 86_400, Said::Short), "3d");
        assert_eq!(said(90 * 86_400, Said::Short), "3mo");
        assert_eq!(said(800 * 86_400, Said::Ago), "2y ago");
        assert_eq!(said(-60, Said::Short), "<1m", "a time to come is now");
    }

    #[test]
    fn a_stretch_and_a_wait_read_shortly() {
        let now = 1_000_000;
        assert_eq!(span(-5), "<1m");
        assert_eq!(span(59), "<1m");
        assert_eq!(span(12 * 60 + 30), "12m");
        assert_eq!(span(72 * 60), "1h12m");
        assert_eq!(span(2 * 3600 + 20), "2h");
        assert_eq!(span(2 * 86_400 + 3 * 3600 + 59), "2d3h");
        assert_eq!(span(86_400), "1d");
        let now_ms = now * 1000;
        assert_eq!(until(now + 45 * 60, now_ms), "in 45m");
        assert_eq!(until(now + 130 * 60, now_ms), "in 2h 10m");
        assert_eq!(until(now + 120 * 60, now_ms), "in 2h");
        assert_eq!(until(now + 3 * 86_400, now_ms), "in 3d");
        assert_eq!(until(now - 5, now_ms), "in 1m");
    }

    #[test]
    fn a_meeting_to_come_says_when_it_starts() {
        let n = now();
        assert_eq!(notice(ms(11, 11, 15, 0, 2026), &n), "Starts 3:00 PM");
        assert_eq!(notice(ms(11, 11, 9, 0, 2026), &n), "9:00 AM");
        let just_now = n.timestamp().as_millisecond() + 700;
        assert_eq!(notice(just_now, &n), "9:42 AM");
    }

    #[test]
    fn a_stamp_reads_the_clock_in_nows_time_zone() {
        let n = now().with_time_zone(jiff::tz::TimeZone::fixed(jiff::tz::offset(-5)));
        assert_eq!(stamp(ms(11, 11, 9, 42, 2026), &n), "4:42 AM");
        assert_eq!(clock(ms(11, 11, 9, 42, 2026), &n), "4:42 AM");
    }
}
