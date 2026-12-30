//! The time of a log line.

use std::time::{SystemTime, UNIX_EPOCH};

/// `YYYY-MM-DDThh:mm:ssZ` for a number of seconds since 1970, by the usual
/// conversion of day numbers to civil dates.
pub(crate) fn utc(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Days since 1 March 0000, in eras of 400 years.
    let shifted = days + 719_468;
    let (era, day) = (shifted / 146_097, shifted % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let in_year = day - (365 * year + year / 4 - year / 100);
    let month = (5 * in_year + 2) / 153;
    let date = in_year - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    format!(
        "{:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}Z",
        era * 400 + year + next,
        rest / 3_600,
        rest / 60 % 60,
        rest % 60
    )
}

/// The seconds since 1970 of a time in the form of [`utc`], or `None` for any other
/// text.
pub(crate) fn seconds(text: &str) -> Option<u64> {
    let part = |from: usize, to: usize| text.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    // March is the first month of a year that ends with February.
    let shifted = if month > 2 {
        year
    } else {
        year.checked_sub(1)?
    };
    let in_year = (153 * ((month + 9) % 12) + 2) / 5 + day.checked_sub(1)?;
    let days = 365 * shifted + shifted / 4 - shifted / 100 + shifted / 400 + in_year;
    let clock = part(11, 13)? * 3_600 + part(14, 16)? * 60 + part(17, 19)?;
    let found = days.checked_sub(719_468)? * 86_400 + clock;
    // Whatever is not the one text of that second is refused.
    (utc(found) == text).then_some(found)
}

/// Now, in UTC.
pub(crate) fn now() -> String {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    utc(since.map_or(0, |d| d.as_secs()))
}

#[cfg(test)]
mod tests {
    use super::{seconds, utc};

    #[test]
    fn dates_by_hand() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        // `date -u -d @1767225599`, `@1709164800`, `@4107542399`.
        assert_eq!(utc(1_767_225_599), "2025-12-31T23:59:59Z");
        assert_eq!(utc(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(utc(4_107_542_399), "2100-02-28T23:59:59Z");
    }

    #[test]
    fn a_time_is_read_back() {
        for at in [
            0,
            1_767_225_599,
            1_709_164_800,
            1_709_251_199,
            4_107_542_399,
        ] {
            assert_eq!(seconds(&utc(at)), Some(at));
        }
        for bad in [
            "",
            "2026-12-30",
            "2026-13-30T10:00:00Z",
            "2026-02-30T10:00:00Z",
            "2026-12-30T10:00:00+01:00",
            "2026-12-30T10:00:00.5Z",
        ] {
            assert_eq!(seconds(bad), None, "{bad}");
        }
    }
}
