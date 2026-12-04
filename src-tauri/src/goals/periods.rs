//! Goal periods as closed ranges of local dates (Phase 4 spec §4.1). Plain
//! dates keep DST and time zones out of the maths: events carry their date.

use chrono::{Datelike, Duration, NaiveDate, Weekday};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Period {
    Week,
    Month,
    Year,
}

/// `[start, end]`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Range {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

impl Range {
    pub fn days(self) -> i64 {
        (self.end - self.start).num_days() + 1
    }

    pub fn contains(self, d: NaiveDate) -> bool {
        self.start <= d && d <= self.end
    }
}

/// The period of kind `p` that `date` falls in.
pub fn containing(date: NaiveDate, p: Period, week_start: Weekday) -> Range {
    match p {
        Period::Week => {
            let back =
                (7 + date.weekday().num_days_from_monday() - week_start.num_days_from_monday()) % 7;
            let start = date - Duration::days(i64::from(back));
            Range {
                start,
                end: start + Duration::days(6),
            }
        }
        Period::Month => {
            let start = date.with_day(1).expect("day 1 exists");
            let next = if date.month() == 12 {
                NaiveDate::from_ymd_opt(date.year() + 1, 1, 1)
            } else {
                NaiveDate::from_ymd_opt(date.year(), date.month() + 1, 1)
            }
            .expect("first of a month exists");
            Range {
                start,
                end: next - Duration::days(1),
            }
        }
        Period::Year => Range {
            start: NaiveDate::from_ymd_opt(date.year(), 1, 1).expect("1 January exists"),
            end: NaiveDate::from_ymd_opt(date.year(), 12, 31).expect("31 December exists"),
        },
    }
}

/// The period just before `r`.
pub fn previous(r: Range, p: Period, week_start: Weekday) -> Range {
    containing(r.start - Duration::days(1), p, week_start)
}

/// The `n` periods ending with the one holding `today`, oldest first.
pub fn last_n(today: NaiveDate, p: Period, week_start: Weekday, n: usize) -> Vec<Range> {
    let mut out = Vec::with_capacity(n);
    let mut r = containing(today, p, week_start);
    for _ in 0..n {
        out.push(r);
        r = previous(r, p, week_start);
    }
    out.reverse();
    out
}

pub fn parse_weekday(s: &str) -> Option<Weekday> {
    s.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    const DAYS: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];

    #[test]
    fn weeks_start_on_the_chosen_day() {
        // 2026-11-27 is a Friday.
        let r = containing(d("2026-11-27"), Period::Week, Weekday::Mon);
        assert_eq!((r.start, r.end), (d("2026-11-23"), d("2026-11-29")));
        let r = containing(d("2026-11-27"), Period::Week, Weekday::Sun);
        assert_eq!((r.start, r.end), (d("2026-11-22"), d("2026-11-28")));
        let r = containing(d("2026-11-27"), Period::Week, Weekday::Fri);
        assert_eq!((r.start, r.end), (d("2026-11-27"), d("2026-12-03")));
        let r = containing(d("2026-11-27"), Period::Week, Weekday::Sat);
        assert_eq!((r.start, r.end), (d("2026-11-21"), d("2026-11-27")));
    }

    #[test]
    fn months_and_years_are_calendar_ones() {
        let r = containing(d("2028-02-14"), Period::Month, Weekday::Mon);
        assert_eq!((r.start, r.end), (d("2028-02-01"), d("2028-02-29")));
        let r = containing(d("2026-12-31"), Period::Month, Weekday::Mon);
        assert_eq!((r.start, r.end), (d("2026-12-01"), d("2026-12-31")));
        let r = containing(d("2028-07-01"), Period::Year, Weekday::Mon);
        assert_eq!(r.days(), 366);
    }

    #[test]
    fn last_n_runs_back_without_gaps() {
        let rs = last_n(d("2026-03-10"), Period::Month, Weekday::Mon, 3);
        let starts: Vec<_> = rs.iter().map(|r| r.start).collect();
        assert_eq!(
            starts,
            vec![d("2026-01-01"), d("2026-02-01"), d("2026-03-01")]
        );
    }

    fn expected_days(p: Period, r: Range) -> i64 {
        match p {
            Period::Week => 7,
            Period::Month => {
                let y = r.start.year();
                match r.start.month() {
                    2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
                    2 => 28,
                    4 | 6 | 9 | 11 => 30,
                    _ => 31,
                }
            }
            Period::Year => {
                let y = r.start.year();
                if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                    366
                } else {
                    365
                }
            }
        }
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(
            std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(100_000)
        ))]

        #[test]
        fn every_date_is_in_exactly_one_period_and_periods_tile(
            days in -200_000i64..200_000,
            ws in 0usize..7,
            p in prop_oneof![Just(Period::Week), Just(Period::Month), Just(Period::Year)],
        ) {
            let date = d("2000-01-01") + Duration::days(days);
            let ws = DAYS[ws];
            let r = containing(date, p, ws);
            prop_assert!(r.contains(date));
            prop_assert_eq!(r.days(), expected_days(p, r));
            if p == Period::Week {
                prop_assert_eq!(r.start.weekday(), ws);
            }
            // Its neighbours touch it with no gap or overlap.
            let prev = previous(r, p, ws);
            prop_assert_eq!(prev.end + Duration::days(1), r.start);
            let next = containing(r.end + Duration::days(1), p, ws);
            prop_assert_eq!(next.start, r.end + Duration::days(1));
            // Every day in it maps back to the same period.
            for i in [0, r.days() / 2, r.days() - 1] {
                prop_assert_eq!(containing(r.start + Duration::days(i), p, ws), r);
            }
        }
    }
}
