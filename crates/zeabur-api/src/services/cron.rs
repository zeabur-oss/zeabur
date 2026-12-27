//! When a CronJob next runs. Its `schedule` is read as the CronJob controller reads it, with the
//! standard parser of `robfig/cron` v3 [cron-parser] [cron-next].
//!
//! [cron-parser]: https://github.com/robfig/cron/blob/v3.0.1/parser.go
//! [cron-next]: https://github.com/robfig/cron/blob/v3.0.1/spec.go

use std::ops::RangeInclusive;

use zeabur_kube::k8s_openapi::jiff::civil::Date;
use zeabur_kube::k8s_openapi::jiff::tz::{AmbiguousOffset, TimeZone};
use zeabur_kube::k8s_openapi::jiff::{Timestamp, ToSpan as _};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// A date that never comes, such as 30 February, is given up after five years, as the controller
/// does.
const DAYS: usize = 5 * 366;

/// One field: the values it allows, and whether it is a bare `*` or `?`.
struct Field {
    values: Vec<i8>,
    star: bool,
}

impl Field {
    fn has(&self, value: i8) -> bool {
        self.values.contains(&value)
    }
}

fn number(text: &str, names: &[&str], first: i8) -> Option<i8> {
    names
        .iter()
        .position(|name| name.eq_ignore_ascii_case(text))
        .and_then(|i| i8::try_from(i).ok())
        .map_or_else(|| text.parse().ok(), |i| Some(i + first))
}

fn field(text: &str, bounds: RangeInclusive<i8>, names: &[&str]) -> Option<Field> {
    let (min, max) = (*bounds.start(), *bounds.end());
    let mut out = Field {
        values: Vec::new(),
        star: false,
    };
    for part in text.split(',').filter(|part| !part.is_empty()) {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, Some(step.parse::<u8>().ok().filter(|&s| s > 0)?)),
            None => (part, None),
        };
        let (from, to) = match range.split_once('-') {
            Some((from, to)) => (number(from, names, min)?, number(to, names, min)?),
            None if matches!(range, "*" | "?") => {
                out.star |= step.is_none_or(|s| s == 1);
                (min, max)
            }
            None => {
                let from = number(range, names, min)?;
                (from, if step.is_some() { max } else { from })
            }
        };
        if from < min || to > max || from > to {
            return None;
        }
        out.values
            .extend((from..=to).step_by(usize::from(step.unwrap_or(1))));
    }
    Some(out)
}

fn fields(text: &str) -> Option<[Field; 5]> {
    let [minute, hour, day, month, weekday] = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .try_into()
        .ok()?;
    Some([
        field(minute, 0..=59, &[])?,
        field(hour, 0..=23, &[])?,
        field(day, 1..=31, &[])?,
        field(month, 1..=12, &MONTHS)?,
        field(weekday, 0..=6, &WEEKDAYS)?,
    ])
}

/// Five numeric fields, without aliases or named months and days.
pub(crate) fn numeric(schedule: &str) -> bool {
    schedule.split_whitespace().all(|part| {
        part.split(',').all(|item| {
            !item.is_empty()
                && item
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b"-*/".contains(&b))
        })
    }) && fields(schedule).is_some()
}

/// The first time after `now` that `schedule` names in `zone`; none when it names none, or is not
/// a time of day (`@every`).
pub(crate) fn next(schedule: &str, zone: &TimeZone, now: Timestamp) -> Option<Timestamp> {
    let text = match schedule.trim() {
        "@yearly" | "@annually" => "0 0 1 1 *",
        "@monthly" => "0 0 1 * *",
        "@weekly" => "0 0 * * 0",
        "@daily" | "@midnight" => "0 0 * * *",
        "@hourly" => "0 * * * *",
        other => other,
    };
    let [minute, hour, days, months, weekdays] = fields(text)?;
    let mut minutes = minute.values;
    let mut hours = hour.values;
    minutes.sort_unstable();
    hours.sort_unstable();
    let runs_on = |date: &Date| {
        let day = days.has(date.day());
        let weekday = weekdays.has(date.weekday().to_sunday_zero_offset());
        months.has(date.month())
            && if days.star || weekdays.star {
                day && weekday
            } else {
                day || weekday
            }
    };
    now.to_zoned(zone.clone())
        .date()
        .series(1.day())
        .take(DAYS)
        .filter(runs_on)
        .find_map(|date| {
            hours
                .iter()
                .flat_map(|&hour| minutes.iter().map(move |&minute| (hour, minute)))
                .flat_map(|(hour, minute)| {
                    let time = zone.to_ambiguous_timestamp(date.at(hour, minute, 0, 0));
                    // The clocks skip this time on that day, so the controller does not run then.
                    if matches!(time.offset(), AmbiguousOffset::Gap { .. }) {
                        return [None, None];
                    }
                    // The controller runs both times when the clocks repeat an hour.
                    [time.earlier().ok(), time.later().ok()]
                })
                .flatten()
                .filter(|&at| at > now)
                .min()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(now: &str, schedule: &str, zone: &TimeZone) -> Option<String> {
        next(schedule, zone, now.parse().unwrap()).map(|at| at.to_string())
    }

    #[test]
    fn the_next_run_is_the_first_time_the_schedule_names() {
        // 24 October 2026 is a Saturday.
        for (schedule, expected) in [
            ("0 2 * * *", "2026-10-25T02:00:00Z"),
            ("*/15 * * * *", "2026-10-24T09:15:00Z"),
            ("30 9-17/4 * * MON-FRI", "2026-10-26T09:30:00Z"),
            ("0 0 1 jan ?", "2027-01-01T00:00:00Z"),
            ("5/20 9 * * *", "2026-10-24T09:05:00Z"),
            ("@weekly", "2026-10-25T00:00:00Z"),
        ] {
            assert_eq!(
                after("2026-10-24T09:00:00Z", schedule, &TimeZone::UTC).as_deref(),
                Some(expected),
                "{schedule}"
            );
        }
    }

    #[test]
    fn a_day_of_the_month_and_a_weekday_mean_either_of_them() {
        let now = "2026-10-24T09:00:00Z";
        assert_eq!(
            after(now, "0 0 13 * fri", &TimeZone::UTC).as_deref(),
            Some("2026-10-30T00:00:00Z")
        );
        assert_eq!(
            after(now, "0 0 13 * *", &TimeZone::UTC).as_deref(),
            Some("2026-11-13T00:00:00Z")
        );
    }

    #[test]
    fn a_time_the_clocks_skip_waits_for_the_next_day() {
        let new_york = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        assert_eq!(
            after("2026-03-08T05:00:00Z", "30 2 * * *", &new_york).as_deref(),
            Some("2026-03-09T06:30:00Z")
        );
    }

    #[test]
    fn a_time_the_clocks_repeat_runs_twice() {
        let new_york = TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap();
        for (now, schedule, expected) in [
            ("2026-11-01T05:00:00Z", "30 1 * * *", "2026-11-01T05:30:00Z"),
            ("2026-11-01T05:45:00Z", "30 1 * * *", "2026-11-01T06:30:00Z"),
            // The first 01:30 comes before the second 01:00.
            (
                "2026-11-01T05:15:00Z",
                "0,30 1 * * *",
                "2026-11-01T05:30:00Z",
            ),
        ] {
            assert_eq!(
                after(now, schedule, &new_york).as_deref(),
                Some(expected),
                "{now}"
            );
        }
    }

    #[test]
    fn a_schedule_that_names_no_time_has_no_next_run() {
        for schedule in ["0 0 30 2 *", "@every 1h", "61 * * * *", "0 0 * *", ""] {
            assert_eq!(
                after("2026-10-24T09:00:00Z", schedule, &TimeZone::UTC),
                None,
                "{schedule}"
            );
        }
    }
}
