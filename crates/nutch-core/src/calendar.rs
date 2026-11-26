//! The month grid of the Home view. Pure.

use chrono::{Datelike, Days, Months, NaiveDate};

/// Day of the week, 0 for Monday, as `LOCALE_IFIRSTDAYOFWEEK` counts.
pub type Weekday = u32;

const NAMES: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// The dates of the six weeks the grid shows: the month, with the end of the
/// one before and the start of the one after around it.
pub fn cells(month: NaiveDate, first: Weekday) -> [NaiveDate; 42] {
    let (blanks, _) = grid(month, first);
    let start = month
        .checked_sub_days(Days::new(blanks.into()))
        .unwrap_or(month);
    std::array::from_fn(|index| {
        start
            .checked_add_days(Days::new(index as u64))
            .unwrap_or(start)
    })
}

/// How many months `date` is after the month of `today`.
pub fn months_from(today: NaiveDate, date: NaiveDate) -> i32 {
    (date.year() - today.year()) * 12 + date.month0() as i32 - today.month0() as i32
}

/// `Today`, `Tomorrow`, `In 5 days`, `3 days ago`.
pub fn distance(today: NaiveDate, date: NaiveDate) -> String {
    match (date - today).num_days() {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        days if days > 0 => format!("In {days} days"),
        days => format!("{} days ago", -days),
    }
}

/// The seven column headings of a week that starts on `first`.
pub fn headings(first: Weekday) -> [&'static str; 7] {
    std::array::from_fn(|column| NAMES[(first as usize + column) % 7])
}

/// The first day of the month `offset` months from `today`'s.
pub fn month(today: NaiveDate, offset: i32) -> NaiveDate {
    let first = today.with_day(1).unwrap_or(today);
    let months = Months::new(offset.unsigned_abs());
    if offset < 0 {
        first.checked_sub_months(months)
    } else {
        first.checked_add_months(months)
    }
    .unwrap_or(first)
}

/// Empty cells before the 1st, and how many days the month has.
pub fn grid(month: NaiveDate, first: Weekday) -> (u32, u32) {
    let blanks = (month.weekday().num_days_from_monday() + 7 - first % 7) % 7;
    let days = month
        .checked_add_months(Months::new(1))
        .and_then(|next| next.checked_sub_days(Days::new(1)))
        .map_or(31, |last| last.day());
    (blanks, days)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn the_week_starts_where_the_locale_says() {
        assert_eq!(headings(0)[0], "Mo");
        assert_eq!(headings(6), ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"]);
        // November 2026 starts on a Sunday.
        assert_eq!(grid(date(2026, 11, 1), 0), (6, 30));
        assert_eq!(grid(date(2026, 11, 1), 6), (0, 30));
        assert_eq!(grid(date(2028, 2, 1), 0), (1, 29));
    }

    #[test]
    fn six_weeks_around_the_month() {
        let cells = cells(date(2026, 11, 1), 0);
        assert_eq!(cells[0], date(2026, 10, 26));
        assert_eq!(cells[6], date(2026, 11, 1));
        assert_eq!(cells[41], date(2026, 12, 6));
        assert_eq!(months_from(date(2026, 11, 26), date(2027, 1, 3)), 2);
        assert_eq!(months_from(date(2026, 11, 26), date(2026, 10, 26)), -1);
    }

    #[test]
    fn says_how_far_a_date_is() {
        let today = date(2026, 11, 26);
        assert_eq!(distance(today, today), "Today");
        assert_eq!(distance(today, date(2026, 11, 27)), "Tomorrow");
        assert_eq!(distance(today, date(2026, 12, 1)), "In 5 days");
        assert_eq!(distance(today, date(2026, 11, 20)), "6 days ago");
    }

    #[test]
    fn months_step_across_years() {
        let today = date(2026, 11, 26);
        assert_eq!(month(today, 0), date(2026, 11, 1));
        assert_eq!(month(today, 2), date(2027, 1, 1));
        assert_eq!(month(today, -11), date(2025, 12, 1));
    }
}
