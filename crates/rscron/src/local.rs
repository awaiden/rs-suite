//! The system's local time zone, through libc.

use crate::cron::{Civil, Zone};

/// Local time as configured by `TZ` or `/etc/localtime`.
#[derive(Debug, Clone, Copy)]
pub struct LocalZone;

fn broken_down(time: i64) -> libc::tm {
    let time = time as libc::time_t;
    // SAFETY: both pointers are valid for the call; an all-zero `tm` is a valid value, and it
    // stays that way if `localtime_r` fails on an out-of-range time.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&time, &mut tm);
        tm
    }
}

impl Zone for LocalZone {
    fn local(&self, time: i64) -> Civil {
        let tm = broken_down(time);
        Civil {
            year: i64::from(tm.tm_year) + 1900,
            month: tm.tm_mon as u32 + 1,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
        }
    }

    fn instants(&self, civil: Civil) -> Vec<i64> {
        // Ask for both DST readings and keep those that show the requested time again.
        let mut found: Vec<i64> = [0, 1]
            .into_iter()
            .filter_map(|is_dst| {
                // SAFETY: as above; `mktime` reads and normalizes the `tm` we own.
                let time = unsafe {
                    let mut tm: libc::tm = std::mem::zeroed();
                    tm.tm_year = (civil.year - 1900) as libc::c_int;
                    tm.tm_mon = civil.month as libc::c_int - 1;
                    tm.tm_mday = civil.day as libc::c_int;
                    tm.tm_hour = civil.hour as libc::c_int;
                    tm.tm_min = civil.minute as libc::c_int;
                    tm.tm_isdst = is_dst;
                    libc::mktime(&mut tm)
                };
                #[allow(clippy::useless_conversion)] // `time_t` is 32-bit on some targets.
                let time = i64::from(time);
                (self.local(time) == civil).then_some(time)
            })
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }
}

/// `YYYY-MM-DD HH:MM` in local time.
pub fn format_time(time: i64) -> String {
    let c = LocalZone.local(time);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        c.year, c.month, c.day, c.hour, c.minute
    )
}

/// RFC 3339 with the local UTC offset.
pub fn format_rfc3339(time: i64) -> String {
    let tm = broken_down(time);
    let c = LocalZone.local(time);
    #[allow(clippy::unnecessary_cast)] // `c_long` is 32-bit on some targets.
    let offset = tm.tm_gmtoff as i64;
    let sign = if offset < 0 { '-' } else { '+' };
    let offset = offset.abs();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{sign}{:02}:{:02}",
        c.year,
        c.month,
        c.day,
        c.hour,
        c.minute,
        tm.tm_sec,
        offset / 3600,
        offset % 3600 / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_round_trips() {
        // Whatever zone the test runs in, an instant is among those showing its own time.
        for time in [0, 1_798_371_600, 1_774_746_000, 1_792_890_000] {
            assert!(LocalZone.instants(LocalZone.local(time)).contains(&time));
        }
        assert_eq!(format_time(1_798_371_600).len(), 16);
        assert_eq!(format_rfc3339(1_798_371_600).len(), 25);
    }
}
