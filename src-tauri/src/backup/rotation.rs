//! Grandfather-father-son rotation of library snapshots (Phase 3 spec §3.5).

use super::manifest::Kind;
use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use std::collections::{HashMap, HashSet};

/// How many buckets each tier keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tiers {
    pub hourly: u32,
    pub daily: u32,
    pub weekly: u32,
    pub monthly: u32,
}

pub const DEFAULT: Tiers = Tiers {
    hourly: 24,
    daily: 7,
    weekly: 4,
    monthly: 12,
};

/// Encrypted snapshots are full archives every time, so fewer months (spec §8).
pub const ENCRYPTED: Tiers = Tiers {
    monthly: 6,
    ..DEFAULT
};

/// `pre-restore` snapshots are kept this long, whatever the tiers say.
pub const PRE_RESTORE_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snap {
    pub at: DateTime<Utc>,
    pub kind: Kind,
}

/// Which snapshots to keep, parallel to `snaps` (valid snapshots only; failed
/// ones are left out by the caller). A snapshot is deleted only when no tier
/// keeps it. Hours are UTC hours; days, weeks and months are local to `tz`.
/// `pre-restore` snapshots stay 30 days and don't take a tier's place. The
/// newest regular snapshot is always kept, and so is anything dated after `now`
/// (the clock went back), so a clock jump never deletes recent backups.
pub fn keep<Tz: TimeZone>(snaps: &[Snap], now: DateTime<Utc>, tz: &Tz, tiers: Tiers) -> Vec<bool> {
    let mut keep = vec![false; snaps.len()];
    let regular = |i: &usize| snaps[*i].kind != Kind::PreRestore;
    let latest = (0..snaps.len())
        .filter(regular)
        .max_by_key(|&i| snaps[i].at)
        .or_else(|| (0..snaps.len()).max_by_key(|&i| snaps[i].at));
    if let Some(i) = latest {
        keep[i] = true;
    }
    let today = now.with_timezone(tz).date_naive();
    let now_hour = now.timestamp().div_euclid(3600);
    let hours: HashSet<i64> = (0..i64::from(tiers.hourly)).map(|k| now_hour - k).collect();
    let days: HashSet<NaiveDate> = (0..i64::from(tiers.daily))
        .map(|k| today - Duration::days(k))
        .collect();
    let weeks: HashSet<(i32, u32)> = (0..i64::from(tiers.weekly))
        .map(|k| week(today - Duration::weeks(k)))
        .collect();
    let months: HashSet<(i32, u32)> = {
        let mut set = HashSet::new();
        let (mut y, mut m) = (today.year(), today.month());
        for _ in 0..tiers.monthly {
            set.insert((y, m));
            (y, m) = if m == 1 { (y - 1, 12) } else { (y, m - 1) };
        }
        set
    };

    let mut by_hour: HashMap<i64, usize> = HashMap::new();
    let mut by_day: HashMap<NaiveDate, usize> = HashMap::new();
    let mut by_week: HashMap<(i32, u32), usize> = HashMap::new();
    let mut by_month: HashMap<(i32, u32), usize> = HashMap::new();
    for (i, s) in snaps.iter().enumerate() {
        if s.at > now {
            keep[i] = true;
            continue;
        }
        // Kept for their own 30 days, outside the tiers, so a restore never
        // pushes out the snapshot it restores from.
        if s.kind == Kind::PreRestore {
            keep[i] |= now - s.at < Duration::days(PRE_RESTORE_DAYS);
            continue;
        }
        let local = s.at.with_timezone(tz).date_naive();
        let h = s.at.timestamp().div_euclid(3600);
        if hours.contains(&h) {
            newest(&mut by_hour, h, i, snaps);
        }
        if days.contains(&local) {
            newest(&mut by_day, local, i, snaps);
        }
        let w = week(local);
        if weeks.contains(&w) {
            newest(&mut by_week, w, i, snaps);
        }
        let m = (local.year(), local.month());
        if months.contains(&m) {
            newest(&mut by_month, m, i, snaps);
        }
    }
    for i in by_hour
        .into_values()
        .chain(by_day.into_values())
        .chain(by_week.into_values())
        .chain(by_month.into_values())
    {
        keep[i] = true;
    }
    keep
}

fn week(d: NaiveDate) -> (i32, u32) {
    let w = d.iso_week();
    (w.year(), w.week())
}

fn newest<K: std::hash::Hash + Eq>(map: &mut HashMap<K, usize>, key: K, i: usize, snaps: &[Snap]) {
    let slot = map.entry(key).or_insert(i);
    if snaps[i].at > snaps[*slot].at {
        *slot = i;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::Europe::London;

    fn t(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    fn prune(snaps: Vec<Snap>, now: DateTime<Utc>, tiers: Tiers) -> Vec<Snap> {
        let k = keep(&snaps, now, &London, tiers);
        snaps
            .into_iter()
            .zip(k)
            .filter(|(_, k)| *k)
            .map(|(s, _)| s)
            .collect()
    }

    /// An hourly run every hour and a daily run at 03:00 UTC, pruning after each.
    fn simulate(days: i64, tiers: Tiers) -> (Vec<Snap>, DateTime<Utc>) {
        let start = t("2025-01-01T00:00:00Z");
        let mut snaps = Vec::new();
        let mut now = start;
        while now < start + Duration::days(days) {
            let kind = if now.format("%H").to_string() == "03" {
                Kind::Daily
            } else {
                Kind::Hourly
            };
            snaps.push(Snap { at: now, kind });
            snaps = prune(snaps, now, tiers);
            assert!(
                snaps.len() as u32 <= tiers.hourly + tiers.daily + tiers.weekly + tiers.monthly
            );
            now += Duration::hours(1);
        }
        (snaps, now - Duration::hours(1))
    }

    #[test]
    fn a_pre_restore_snapshot_never_pushes_out_a_regular_one() {
        let hourly = Snap {
            at: t("2026-12-04T15:44:10Z"),
            kind: Kind::Hourly,
        };
        let pre = Snap {
            at: t("2026-12-04T15:44:14Z"),
            kind: Kind::PreRestore,
        };
        let now = t("2026-12-04T15:44:15Z");
        assert_eq!(prune(vec![hourly, pre], now, DEFAULT), vec![hourly, pre]);
        // Once its 30 days are up, it goes, even as the newest in its buckets.
        let later = pre.at + Duration::days(PRE_RESTORE_DAYS + 1);
        let next = Snap {
            at: later,
            kind: Kind::Hourly,
        };
        assert_eq!(
            prune(vec![hourly, pre, next], later, DEFAULT),
            vec![hourly, next]
        );
    }

    #[test]
    fn rotation_keeps_exactly_the_gfs_counts_over_400_days() {
        let (snaps, now) = simulate(400, DEFAULT);
        let local = |s: &Snap| s.at.with_timezone(&London).date_naive();
        let hours: HashSet<i64> = snaps
            .iter()
            .filter(|s| now - s.at < Duration::hours(24))
            .map(|s| s.at.timestamp() / 3600)
            .collect();
        assert_eq!(hours.len(), 24);
        let today = now.with_timezone(&London).date_naive();
        let days: HashSet<NaiveDate> = snaps
            .iter()
            .map(local)
            .filter(|d| today - *d < Duration::days(7))
            .collect();
        assert_eq!(days.len(), 7);
        let weeks: HashSet<(i32, u32)> = snaps.iter().map(|s| week(local(s))).collect();
        let last_four: HashSet<(i32, u32)> =
            (0..4).map(|k| week(today - Duration::weeks(k))).collect();
        assert!(
            last_four.is_subset(&weeks),
            "each of the last 4 ISO weeks is kept"
        );
        let months: HashSet<(i32, u32)> = snaps
            .iter()
            .map(|s| (local(s).year(), local(s).month()))
            .collect();
        assert_eq!(months.len(), 12);
        let oldest = snaps.iter().map(|s| s.at).min().unwrap();
        assert!(
            now - oldest < Duration::days(366),
            "nothing older than 12 months"
        );
        // Distinct snapshots: 24 hourly, plus the older daily, weekly and monthly ones.
        assert!(snaps.len() <= 24 + 7 + 4 + 12, "{}", snaps.len());
    }

    #[test]
    fn encrypted_rotation_keeps_six_months() {
        let (snaps, _) = simulate(400, ENCRYPTED);
        let months: HashSet<(i32, u32)> =
            snaps.iter().map(|s| (s.at.year(), s.at.month())).collect();
        assert_eq!(months.len(), 6);
    }

    #[test]
    fn the_newest_and_future_snapshots_survive_a_clock_jump() {
        let snaps = vec![
            Snap {
                at: t("2026-11-27T10:00:00Z"),
                kind: Kind::Hourly,
            },
            Snap {
                at: t("2026-11-27T11:00:00Z"),
                kind: Kind::Hourly,
            },
        ];
        // The clock went back two years.
        let k = keep(&snaps, t("2024-11-27T10:00:00Z"), &London, DEFAULT);
        assert_eq!(k, vec![true, true]);
        // Long unplugged: everything is outside every tier, but the newest stays.
        let k = keep(&snaps, t("2029-01-01T00:00:00Z"), &London, DEFAULT);
        assert_eq!(k, vec![false, true]);
    }

    #[test]
    fn pre_restore_snapshots_are_kept_for_30_days() {
        let now = t("2026-11-27T12:00:00Z");
        let snaps = vec![
            Snap {
                at: now - Duration::days(20),
                kind: Kind::PreRestore,
            },
            Snap {
                at: now - Duration::days(20) + Duration::minutes(5),
                kind: Kind::Hourly,
            },
            Snap {
                at: now - Duration::days(40),
                kind: Kind::PreRestore,
            },
            Snap {
                at: now - Duration::days(40) + Duration::minutes(5),
                kind: Kind::Hourly,
            },
            Snap {
                at: now,
                kind: Kind::Hourly,
            },
        ];
        let k = keep(&snaps, now, &London, DEFAULT);
        assert_eq!(k, vec![true, true, false, true, true]);
    }

    #[test]
    fn local_days_follow_dst() {
        // London moves to BST at 01:00 UTC on 29 March 2026. 23:30 UTC on the
        // 29th is 00:30 BST on the 30th, a different local day.
        let now = t("2026-03-31T12:00:00Z");
        let snaps = vec![
            Snap {
                at: t("2026-03-29T22:00:00Z"),
                kind: Kind::Hourly,
            },
            Snap {
                at: t("2026-03-29T23:30:00Z"),
                kind: Kind::Hourly,
            },
            Snap {
                at: now,
                kind: Kind::Hourly,
            },
        ];
        let tiers = Tiers {
            hourly: 1,
            daily: 7,
            weekly: 0,
            monthly: 0,
        };
        assert_eq!(keep(&snaps, now, &London, tiers), vec![true, true, true]);
        let utc_days = Tiers {
            hourly: 1,
            daily: 7,
            weekly: 0,
            monthly: 0,
        };
        assert_eq!(keep(&snaps, now, &Utc, utc_days), vec![false, true, true]);
    }
}
