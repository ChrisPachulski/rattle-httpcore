//! Dates as headers have them, such as `Sun, 06 Nov 1994 08:49:37 GMT`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const LONG_DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The first second of the year 10000.
const END: u64 = 253_402_300_800;

/// Panics for a time before 1970 or after 9999.
pub fn fmt_http_date(time: SystemTime) -> String {
    let since = time
        .duration_since(UNIX_EPOCH)
        .expect("all times should be after the epoch");
    format_seconds(since.as_secs())
}

/// The same for seconds since 1970.
pub fn format_seconds(seconds: u64) -> String {
    assert!(seconds < END, "date must be before year 9999");
    let days = seconds / 86400;
    let (year, month, day) = civil(days);
    let second = seconds % 86400;
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        // 1970 began on a Thursday.
        DAYS[((days + 3) % 7) as usize],
        day,
        MONTHS[month as usize - 1],
        year,
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

/// Year, month and day of a number of days since 1970, by the usual count from 1 March of year 0.
fn civil(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// Parses the three forms that RFC 9110 names, as the `httpdate` crate does. None if it is another,
/// or no date at all.
pub fn parse_http_date(text: &str) -> Option<SystemTime> {
    if !text.is_ascii() {
        return None;
    }
    let text = text.trim();
    let fields = match fixdate(text) {
        Some(fields) => fields,
        None => match rfc850(text) {
            Some(fields) => fields,
            None => asctime(text)?,
        },
    };
    let seconds = fields.seconds()?;
    Some(UNIX_EPOCH + Duration::from_secs(seconds))
}

struct Fields {
    weekday: u64,
    year: u64,
    month: u64,
    day: u64,
    hour: u64,
    minute: u64,
    second: u64,
}

impl Fields {
    /// None if there is no such date, or it isn't on that weekday.
    fn seconds(&self) -> Option<u64> {
        if self.second > 59 || self.minute > 59 || self.hour > 23 {
            return None;
        }
        if self.day < 1 || self.day > 31 || self.year < 1970 || self.year > 9999 {
            return None;
        }
        let years = if self.month <= 2 {
            self.year - 1
        } else {
            self.year
        };
        let shifted = if self.month > 2 {
            self.month - 3
        } else {
            self.month + 9
        };
        let day_of_year = (153 * shifted + 2) / 5 + self.day - 1;
        let days = years * 365 + years / 4 - years / 100 + years / 400 + day_of_year;
        let days = days.checked_sub(719_468)?;
        if civil(days) != (self.year, self.month, self.day) || (days + 3) % 7 != self.weekday {
            return None;
        }
        Some(days * 86400 + self.hour * 3600 + self.minute * 60 + self.second)
    }
}

fn index_of(names: &[&str], name: &str) -> Option<u64> {
    names
        .iter()
        .position(|known| *known == name)
        .map(|i| i as u64)
}

fn number(digits: &str) -> Option<u64> {
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

/// Hour, minute and second of `08:49:37`.
fn clock(text: &str) -> Option<(u64, u64, u64)> {
    let bytes = text.as_bytes();
    if bytes.len() != 8 || bytes[2] != b':' || bytes[5] != b':' {
        return None;
    }
    Some((
        number(&text[..2])?,
        number(&text[3..5])?,
        number(&text[6..])?,
    ))
}

/// `Sun, 06 Nov 1994 08:49:37 GMT`.
fn fixdate(s: &str) -> Option<Fields> {
    if s.len() != 29 || &s[25..] != " GMT" || &s[3..5] != ", " {
        return None;
    }
    if &s[7..8] != " " || &s[11..12] != " " || &s[16..17] != " " {
        return None;
    }
    let (hour, minute, second) = clock(&s[17..25])?;
    Some(Fields {
        weekday: index_of(&DAYS, &s[..3])?,
        year: number(&s[12..16])?,
        month: index_of(&MONTHS, &s[8..11])? + 1,
        day: number(&s[5..7])?,
        hour,
        minute,
        second,
    })
}

/// `Sunday, 06-Nov-94 08:49:37 GMT`.
fn rfc850(s: &str) -> Option<Fields> {
    let (weekday, s) = s.split_once(", ")?;
    if s.len() != 22 || &s[18..] != " GMT" || &s[2..3] != "-" || &s[6..7] != "-" {
        return None;
    }
    // The original doesn't look at the byte between date and time.
    let (hour, minute, second) = clock(&s[10..18])?;
    let year = number(&s[7..9])?;
    Some(Fields {
        weekday: index_of(&LONG_DAYS, weekday)?,
        year: if year < 70 { year + 2000 } else { year + 1900 },
        month: index_of(&MONTHS, &s[3..6])? + 1,
        day: number(&s[..2])?,
        hour,
        minute,
        second,
    })
}

/// `Sun Nov  6 08:49:37 1994`.
fn asctime(s: &str) -> Option<Fields> {
    if s.len() != 24 || &s[3..4] != " " || &s[7..8] != " " {
        return None;
    }
    if &s[10..11] != " " || &s[19..20] != " " {
        return None;
    }
    let (hour, minute, second) = clock(&s[11..19])?;
    let day = &s[8..10];
    Some(Fields {
        weekday: index_of(&DAYS, &s[..3])?,
        year: number(&s[20..])?,
        month: index_of(&MONTHS, &s[4..7])? + 1,
        day: number(day.strip_prefix(' ').unwrap_or(day))?,
        hour,
        minute,
        second,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_forms_of_one_date() {
        let time = UNIX_EPOCH + Duration::from_secs(784_111_777);
        assert_eq!(fmt_http_date(time), "Sun, 06 Nov 1994 08:49:37 GMT");
        for text in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            " Sunday, 06-Nov-94 08:49:37 GMT ",
            "Sun Nov  6 08:49:37 1994",
            "Sun Nov 06 08:49:37 1994",
        ] {
            assert_eq!(parse_http_date(text), Some(time), "{text}");
        }
    }

    #[test]
    fn every_day_goes_both_ways() {
        let mut seconds = 0u64;
        while seconds < END {
            let text = format_seconds(seconds);
            assert_eq!(
                parse_http_date(text.as_str()),
                Some(UNIX_EPOCH + Duration::from_secs(seconds))
            );
            // 97 days and some, so that all parts change.
            seconds += 8_430_917;
        }
        assert_eq!(format_seconds(END - 1), "Fri, 31 Dec 9999 23:59:59 GMT");
    }

    #[test]
    fn refuses_other_text() {
        for text in [
            "",
            "Mon, 06 Nov 1994 08:49:37 GMT",
            "Sun, 31 Feb 1994 08:49:37 GMT",
            "Sun, 06 Nov 1994 24:49:37 GMT",
            "Sun, 06 Nov 1994 08:49:60 GMT",
            "Sun, 06 Nov 1994 08:49:37 UTC",
            "Sun, 06 nov 1994 08:49:37 GMT",
            "Sun, 0é Nov 1994 08:49:37 GM",
            "784111777",
        ] {
            assert_eq!(parse_http_date(text), None, "{text}");
        }
    }
}
