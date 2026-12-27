//! Cron expression parsing and next-run calculation, following cronie.

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// Days searched before giving up: a leap day restricted to one weekday recurs within 40 years.
const SEARCH_DAYS: i64 = 366 * 40;
/// Longest DST jump whose skipped jobs cron still runs (cronie treats more as a clock change).
const MAX_GAP_MINUTES: i64 = 180;

/// A local wall-clock minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

/// Conversion between Unix time and local wall-clock time.
pub trait Zone {
    /// The wall-clock minute shown at `time`.
    fn local(&self, time: i64) -> Civil;
    /// Every instant showing `civil`, ascending: none in a DST gap, two in an overlap.
    fn instants(&self, civil: Civil) -> Vec<i64>;
}

/// The five time fields of a cron line, one bit per allowed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expr {
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    day_star: bool,
    weekday_star: bool,
    /// Minute or hour starts with `*`: runs in both halves of an overlap, never catches up a gap.
    wildcard: bool,
}

/// When a cron job runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Schedule {
    Reboot,
    At(Expr),
}

impl Schedule {
    /// Parses `@daily`-style names or five whitespace-separated fields.
    pub fn parse(text: &str) -> Option<Self> {
        let text = match text.trim() {
            "@reboot" => return Some(Self::Reboot),
            "@yearly" | "@annually" => "0 0 1 1 *",
            "@monthly" => "0 0 1 * *",
            "@weekly" => "0 0 * * 0",
            "@daily" | "@midnight" => "0 0 * * *",
            "@hourly" => "0 * * * *",
            other => other,
        };
        let fields: Vec<&str> = text.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields[..] else {
            return None;
        };
        let mut weekdays = parse_field(weekday, 0, 7, &WEEKDAYS)?;
        // Both 0 and 7 are Sunday.
        weekdays |= weekdays >> 7;
        Some(Self::At(Expr {
            minutes: parse_field(minute, 0, 59, &[])?,
            hours: parse_field(hour, 0, 23, &[])?,
            days: parse_field(day, 1, 31, &[])?,
            months: parse_field(month, 1, 12, &MONTHS)?,
            weekdays,
            day_star: day.starts_with('*'),
            weekday_star: weekday.starts_with('*'),
            wildcard: minute.starts_with('*') || hour.starts_with('*'),
        }))
    }

    /// The first run strictly after `after`; `None` for `@reboot` and impossible dates.
    pub fn next_after(&self, after: i64, zone: &impl Zone) -> Option<i64> {
        match self {
            Self::Reboot => None,
            Self::At(expr) => expr.next_after(after, zone),
        }
    }
}

/// Parses one field: lists of `*`, values or ranges, the first two with an optional `/step`.
/// `names[0]` stands for `min`.
fn parse_field(field: &str, min: u32, max: u32, names: &[&str]) -> Option<u64> {
    let value = |text: &str| -> Option<u32> {
        let number = match names.iter().position(|n| n.eq_ignore_ascii_case(text)) {
            Some(index) => min + index as u32,
            None if text.bytes().all(|b| b.is_ascii_digit()) => text.parse().ok()?,
            None => return None,
        };
        (min..=max).contains(&number).then_some(number)
    };
    let mut bits = 0u64;
    for item in field.split(',') {
        let (range, step) = match item.split_once('/') {
            Some((range, step)) => (range, Some(step.parse::<u32>().ok().filter(|&s| s > 0)?)),
            None => (item, None),
        };
        let (low, high) = match range.split_once('-') {
            _ if range == "*" => (min, max),
            Some((low, high)) => (value(low)?, value(high)?),
            // cronie rejects a step after a single value.
            None if step.is_none() => (value(range)?, value(range)?),
            None => return None,
        };
        if low > high {
            return None;
        }
        for n in (low..=high).step_by(step.unwrap_or(1) as usize) {
            bits |= 1 << n;
        }
    }
    Some(bits)
}

fn has(bits: u64, n: u32) -> bool {
    bits & (1 << n) != 0
}

impl Expr {
    fn matches_date(&self, month: u32, day: u32, weekday: u32) -> bool {
        let day = has(self.days, day);
        let weekday = has(self.weekdays, weekday);
        has(self.months, month)
            && if self.day_star || self.weekday_star {
                day && weekday
            } else {
                day || weekday
            }
    }

    fn next_after(&self, after: i64, zone: &impl Zone) -> Option<i64> {
        let start = zone.local(after);
        // One day early: an overlap across midnight can repeat yesterday's minutes.
        let first = days_from_civil(start.year, start.month, start.day) - 1;
        for days in first..first + SEARCH_DAYS {
            let (year, month, day) = civil_from_days(days);
            // 1970-01-01 was a Thursday.
            let weekday = (days + 4).rem_euclid(7) as u32;
            if !self.matches_date(month, day, weekday) {
                continue;
            }
            let mut best: Option<i64> = None;
            for hour in (0..24).filter(|&h| has(self.hours, h)) {
                for minute in (0..60).filter(|&m| has(self.minutes, m)) {
                    let civil = Civil {
                        year,
                        month,
                        day,
                        hour,
                        minute,
                    };
                    let mut instants = zone.instants(civil);
                    if !self.wildcard {
                        if instants.is_empty() {
                            instants.extend(gap_end(civil, zone));
                        }
                        instants.truncate(1);
                    }
                    for time in instants {
                        if time > after && best.is_none_or(|b| time < b) {
                            best = Some(time);
                        }
                    }
                }
            }
            if best.is_some() {
                return best;
            }
        }
        None
    }
}

/// The first instant after the DST gap that swallowed `civil`.
fn gap_end(civil: Civil, zone: &impl Zone) -> Option<i64> {
    let start = days_from_civil(civil.year, civil.month, civil.day) * 1440
        + i64::from(civil.hour * 60 + civil.minute);
    (start + 1..=start + MAX_GAP_MINUTES).find_map(|total| {
        let (year, month, day) = civil_from_days(total.div_euclid(1440));
        let minute_of_day = total.rem_euclid(1440) as u32;
        let civil = Civil {
            year,
            month,
            day,
            hour: minute_of_day / 60,
            minute: minute_of_day % 60,
        };
        zone.instants(civil).first().copied()
    })
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
pub fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let mp = i64::from((month + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`].
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UTC+1, plus one hour from 2026-03-29 01:00 UTC to 2026-10-25 01:00 UTC (central Europe).
    struct Dst;

    const SPRING: i64 = 1_774_746_000;
    const AUTUMN: i64 = 1_792_890_000;

    fn offset(time: i64) -> i64 {
        if (SPRING..AUTUMN).contains(&time) {
            7200
        } else {
            3600
        }
    }

    fn seconds(c: Civil) -> i64 {
        days_from_civil(c.year, c.month, c.day) * 86_400 + i64::from(c.hour * 3600 + c.minute * 60)
    }

    impl Zone for Dst {
        fn local(&self, time: i64) -> Civil {
            let local = time + offset(time);
            let (year, month, day) = civil_from_days(local.div_euclid(86_400));
            let second = local.rem_euclid(86_400) as u32;
            Civil {
                year,
                month,
                day,
                hour: second / 3600,
                minute: second % 3600 / 60,
            }
        }

        fn instants(&self, civil: Civil) -> Vec<i64> {
            [7200, 3600]
                .into_iter()
                .map(|off| (seconds(civil) - off, off))
                .filter(|&(t, off)| offset(t) == off)
                .map(|(t, _)| t)
                .collect()
        }
    }

    /// Parses `YYYY-MM-DD HH:MM` as the first instant showing that time.
    fn at(text: &str) -> i64 {
        Dst.instants(civil(text))[0]
    }

    fn civil(text: &str) -> Civil {
        let n: Vec<u32> = text
            .split(['-', ' ', ':'])
            .map(|p| p.parse().unwrap())
            .collect();
        Civil {
            year: n[0].into(),
            month: n[1],
            day: n[2],
            hour: n[3],
            minute: n[4],
        }
    }

    fn next(expr: &str, after: i64) -> Option<i64> {
        Schedule::parse(expr).unwrap().next_after(after, &Dst)
    }

    fn check(expr: &str, after: &str, expected: &str) {
        assert_eq!(
            next(expr, at(after)).map(|t| Dst.local(t)),
            Some(civil(expected)),
            "{expr} after {after}"
        );
    }

    #[test]
    fn civil_days_round_trip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(civil_from_days(days_from_civil(2028, 2, 29)), (2028, 2, 29));
        for days in -800..800 {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn steps_ranges_lists_and_names() {
        // 2026-12-27 is a Sunday.
        check("*/15 * * * *", "2026-12-27 14:31", "2026-12-27 14:45");
        check("*/15 * * * *", "2026-12-27 14:45", "2026-12-27 15:00");
        check("5,35 9-17/4 * * *", "2026-12-27 09:35", "2026-12-27 13:05");
        check("0 0 * * mon-fri", "2026-12-27 14:00", "2026-12-28 00:00");
        check("0 0 * * 7", "2026-12-27 14:00", "2027-01-03 00:00");
        check("0 0 * * 5-7", "2026-12-27 14:00", "2027-01-01 00:00");
        check("30 6 1 JAN,Jul *", "2026-12-27 14:00", "2027-01-01 06:30");
        check("0 12 29 2 *", "2026-12-27 14:00", "2028-02-29 12:00");
    }

    #[test]
    fn special_names() {
        check("@hourly", "2026-12-27 14:31", "2026-12-27 15:00");
        check("@daily", "2026-12-27 14:31", "2026-12-28 00:00");
        check("@midnight", "2026-12-27 14:31", "2026-12-28 00:00");
        check("@weekly", "2026-12-28 14:31", "2027-01-03 00:00");
        check("@monthly", "2026-12-27 14:31", "2027-01-01 00:00");
        check("@yearly", "2027-01-01 00:00", "2028-01-01 00:00");
        check("@annually", "2026-12-27 14:31", "2027-01-01 00:00");
        assert_eq!(next("@reboot", 0), None);
    }

    #[test]
    fn day_of_month_or_weekday_unless_one_is_star() {
        // Both restricted: either matches.
        check("0 0 1 * mon", "2026-12-27 14:00", "2026-12-28 00:00");
        check("0 0 1 * mon", "2026-12-28 14:00", "2027-01-01 00:00");
        // A leading star makes it both: odd days that are Mondays.
        check("0 0 */2 * mon", "2026-12-27 14:00", "2027-01-11 00:00");
        check("0 0 13 * *", "2026-12-27 14:00", "2027-01-13 00:00");
    }

    #[test]
    fn invalid_and_impossible() {
        for bad in [
            "* * * *",
            "* * * * * *",
            "60 * * * *",
            "* 24 * * *",
            "* * 0 * *",
            "* * * 13 *",
            "* * * * 8",
            "5-1 * * * *",
            "*/0 * * * *",
            "5/10 * * * *",
            "0~30 * * * *",
            "* * * january *",
            "@fortnightly",
            "+5 * * * *",
        ] {
            assert_eq!(Schedule::parse(bad), None, "{bad}");
        }
        assert_eq!(next("0 0 30 2 *", 0), None);
    }

    #[test]
    fn spring_forward_runs_fixed_jobs_after_the_gap() {
        // 02:00 to 03:00 does not exist on 2026-03-29.
        check("30 2 * * *", "2026-03-29 00:00", "2026-03-29 03:00");
        check("30 2 * * *", "2026-03-29 03:00", "2026-03-30 02:30");
        // Wildcard jobs are not made up.
        check("*/30 * * * *", "2026-03-29 01:30", "2026-03-29 03:00");
        check("15 * * * *", "2026-03-29 01:15", "2026-03-29 03:15");
    }

    #[test]
    fn fall_back_runs_fixed_jobs_once_and_wildcard_jobs_twice() {
        // 02:00 to 03:00 happens twice on 2026-10-25.
        let first = AUTUMN - 1800;
        assert_eq!(Dst.local(first), civil("2026-10-25 02:30"));
        assert_eq!(next("30 2 * * *", first - 60), Some(first));
        assert_eq!(next("30 2 * * *", first), Some(at("2026-10-26 02:30")));
        assert_eq!(next("30 * * * *", first), Some(first + 3600));
        assert_eq!(next("*/30 * * * *", first), Some(AUTUMN));
    }
}
