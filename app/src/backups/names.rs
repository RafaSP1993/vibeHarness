//! Names of the copies, and which ones stay.

use std::collections::BTreeMap;

use rusqlite::Connection;
use serde::Serialize;
use store::Millis;
use time::{Date, Month, OffsetDateTime, PrimitiveDateTime, Time};
use ts_rs::TS;

/// The demo can use the same folder as the real app, so its copies have their own names.
const START: &str = if cfg!(feature = "demo") {
    "vibeharness-demo-"
} else {
    "vibeharness-"
};
const END: &str = ".vhb";

pub(crate) const DAY: Millis = 24 * 60 * 60 * 1000;
const DAYS: usize = 7;
const WEEKS: usize = 4;
/// The screens promise that nothing deleted stays longer.
const OLDEST: Millis = 35 * DAY;
const OLDEST_OF_OTHERS: Millis = 28 * DAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, rename = "BackupKind")]
pub(crate) enum Kind {
    Daily,
    Manual,
    BeforeUpdate,
    BeforeRestore,
}

const KINDS: [(Kind, &str); 4] = [
    (Kind::Daily, "daily"),
    (Kind::Manual, "manual"),
    (Kind::BeforeUpdate, "before-update"),
    (Kind::BeforeRestore, "before-restore"),
];

#[derive(Clone, Debug, PartialEq, Serialize, TS)]
#[ts(export, rename = "BackupCopy")]
pub(crate) struct Copy {
    pub name: String,
    pub kind: Kind,
    #[ts(type = "number")]
    pub at: Millis,
    #[ts(type = "number")]
    pub size: u64,
}

/// `vibeharness-20261228T203000Z-daily.vhb`, in UTC.
pub(crate) fn name(kind: Kind, at: Millis) -> String {
    let at = moment(at);
    let kind = KINDS.iter().find(|(one, _)| *one == kind);
    format!(
        "{START}{:04}{:02}{:02}T{:02}{:02}{:02}Z-{}{END}",
        at.year(),
        u8::from(at.month()),
        at.day(),
        at.hour(),
        at.minute(),
        at.second(),
        kind.map_or("", |(_, text)| text),
    )
}

/// `None` for the files of others.
pub(crate) fn parse(name: &str, size: u64) -> Option<Copy> {
    let (at, kind) = name
        .strip_prefix(START)?
        .strip_suffix(END)?
        .split_once('-')?;
    let (kind, _) = *KINDS.iter().find(|(_, text)| *text == kind)?;
    let (date, time) = at.strip_suffix('Z')?.split_once('T')?;
    if date.len() != 8 || time.len() != 6 {
        return None;
    }
    let number = |text: &str, from: usize, to: usize| -> Option<u8> {
        let digits = text.get(from..to)?;
        let valid = digits.bytes().all(|byte| byte.is_ascii_digit());
        valid.then(|| digits.parse().ok())?
    };
    let year = i32::from(number(date, 0, 2)?) * 100 + i32::from(number(date, 2, 4)?);
    let month = Month::try_from(number(date, 4, 6)?).ok()?;
    let date = Date::from_calendar_date(year, month, number(date, 6, 8)?).ok()?;
    let time = Time::from_hms(
        number(time, 0, 2)?,
        number(time, 2, 4)?,
        number(time, 4, 6)?,
    )
    .ok()?;
    let at = PrimitiveDateTime::new(date, time).assume_utc();
    Some(Copy {
        name: name.into(),
        kind,
        at: at.unix_timestamp() * 1000,
        size,
    })
}

/// If the copy of today is missing.
pub(crate) fn is_due(copies: &[Copy], now: Millis) -> bool {
    let today = moment(now).date();
    let mut daily = copies.iter().filter(|copy| copy.kind == Kind::Daily);
    !daily.any(|copy| moment(copy.at).date() == today)
}

/// Stay: the last one of each of the last 7 days and 4 weeks with copies. The other kinds, 28 days.
pub(crate) fn to_delete(copies: &[Copy], now: Millis) -> Vec<String> {
    let mut days = BTreeMap::new();
    let mut weeks = BTreeMap::new();
    let mut daily: Vec<_> = copies
        .iter()
        .filter(|copy| copy.kind == Kind::Daily)
        .collect();
    daily.sort_by_key(|copy| copy.at);
    for copy in daily {
        let date = moment(copy.at).date();
        let (year, week, _) = date.to_iso_week_date();
        days.insert(date, copy);
        weeks.insert((year, week), copy);
    }
    let days = days.into_values().rev().take(DAYS);
    let stay: Vec<_> = days.chain(weeks.into_values().rev().take(WEEKS)).collect();
    let goes = |copy: &&Copy| match copy.kind {
        Kind::Daily => now - copy.at > OLDEST || !stay.contains(copy),
        _ => now - copy.at > OLDEST_OF_OTHERS,
    };
    copies
        .iter()
        .filter(goes)
        .map(|copy| copy.name.clone())
        .collect()
}

/// For the user, in the time of the computer, which SQLite knows.
pub(crate) fn shown(at: Millis) -> String {
    let sql = "SELECT strftime('%d/%m/%Y a las %H:%M', ?1, 'unixepoch', 'localtime')";
    Connection::open_in_memory()
        .and_then(|sqlite| sqlite.query_row(sql, [at / 1000], |row| row.get(0)))
        .unwrap_or_default()
}

fn moment(at: Millis) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(at.div_euclid(1000)).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-28, a Monday, at 20:30:00.
    const NOW: Millis = 1_798_489_800_000;
    const HOUR: Millis = 60 * 60 * 1000;

    fn copy(kind: Kind, at: Millis) -> Copy {
        parse(&name(kind, at), 1).unwrap()
    }

    #[test]
    fn a_name_says_when_and_why() {
        for (kind, text) in KINDS {
            let name = name(kind, NOW + 999);
            assert_eq!(name, format!("{START}20261228T203000Z-{text}.vhb"));
            let copy = parse(&name, 5).unwrap();
            assert_eq!((copy.kind, copy.at, copy.size), (kind, NOW, 5));
        }
    }

    #[test]
    fn the_user_sees_the_day_and_the_time() {
        // Any time zone: the day before, the same or the next one.
        let text = shown(NOW);
        let (day, time) = text.split_once("/12/2026 a las ").unwrap();
        assert!(["28", "29"].contains(&day), "{text}");
        assert_eq!(time.len(), 5);
    }

    #[test]
    fn other_names_are_not_ours() {
        let good = name(Kind::Daily, NOW);
        for (from, to) in [
            ("vibeharness", "Vibeharness"),
            ("vibeharness", "../vibeharness"),
            (".vhb", ".vhb.part"),
            (".vhb", ""),
            ("daily", "weekly"),
            ("daily", ""),
            ("20261228", "20261328"),
            ("20261228", "2026122"),
            ("20261228", "+2261228"),
            ("20261228", "2026122ñ"),
            ("203000", "250000"),
            ("203000Z", "203000"),
        ] {
            let other = good.replacen(from, to, 1);
            assert_eq!(parse(&other, 1), None, "{other}");
        }
    }

    #[test]
    fn there_is_one_daily_copy_for_each_day() {
        assert!(is_due(&[], NOW));
        assert!(is_due(&[copy(Kind::Manual, NOW)], NOW));
        let copies = [copy(Kind::Daily, NOW)];
        assert!(!is_due(&copies, NOW + 3 * HOUR));
        assert!(is_due(&copies, NOW + 4 * HOUR), "another day");
        assert!(is_due(&copies, NOW - DAY), "the clock went back");
    }

    #[test]
    fn keeps_seven_days_and_four_weeks() {
        // Two copies a day during 60 days, as a user that restores and copies.
        let mut copies: Vec<Copy> = Vec::new();
        for day in (0..60).rev() {
            for hour in [2, 0] {
                let now = NOW - day * DAY - hour * HOUR;
                copies.push(copy(Kind::Daily, now));
                let old = to_delete(&copies, now);
                copies.retain(|copy| !old.contains(&copy.name));
            }
        }
        let ages: Vec<_> = copies.iter().map(|copy| (NOW - copy.at) / DAY).collect();
        // The week of the 28th has only one day. The earlier ones end on Sunday.
        assert_eq!(ages, [15, 8, 6, 5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn nothing_is_older_than_promised() {
        let of = |kind, days| copy(kind, NOW - days * DAY);
        let copies = [
            of(Kind::Daily, 36),
            of(Kind::Daily, 34),
            of(Kind::Manual, 29),
            of(Kind::BeforeRestore, 29),
            of(Kind::BeforeUpdate, 27),
            of(Kind::Daily, 0),
        ];
        let old = to_delete(&copies, NOW);
        assert_eq!(
            old,
            [0, 2, 3].map(|place: usize| copies[place].name.clone())
        );
    }
}
