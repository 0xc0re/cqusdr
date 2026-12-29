//! Dates in UTC, for the sites that want them written out.

pub const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A moment, taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: u64,
    pub minute: u64,
    pub second: u64,
    pub ms: u64,
    /// 0 for Sunday.
    pub weekday: usize,
}

impl Date {
    /// Of milliseconds since 1970.
    pub fn of(ms: u64) -> Self {
        let s = ms / 1000;
        let days = s / 86_400;
        // Counting years from March puts the leap day at the end of one.
        let z = days as i64 + 719_468;
        let era = z / 146_097;
        let day = z % 146_097;
        let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
        let of_year = day - (365 * year + year / 4 - year / 100);
        let m = (5 * of_year + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 };
        Self {
            year: year + era * 400 + i64::from(month <= 2),
            month,
            day: of_year - (153 * m + 2) / 5 + 1,
            hour: s / 3600 % 24,
            minute: s / 60 % 60,
            second: s % 60,
            ms: ms % 1000,
            weekday: ((days + 4) % 7) as usize,
        }
    }

    /// `2026-12-24T19:58:00.400Z`
    pub fn iso(&self) -> String {
        let Self { year, month, day, hour, minute, second, ms, .. } = self;
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{ms:03}Z")
    }

    /// `Thu, 24 Dec 2026 19:58:00 GMT`
    pub fn http(&self) -> String {
        let days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        let Self { year, day, hour, minute, second, .. } = self;
        let (weekday, month) = (days[self.weekday], MONTHS[self.month as usize - 1]);
        format!("{weekday}, {day:02} {month} {year:04} {hour:02}:{minute:02}:{second:02} GMT")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_out() {
        let date = Date::of(1_798_142_280_400);
        assert_eq!(date.iso(), "2026-12-24T19:58:00.400Z");
        assert_eq!(date.http(), "Thu, 24 Dec 2026 19:58:00 GMT");
        assert_eq!(Date::of(951_782_400_000).iso(), "2000-02-29T00:00:00.000Z");
        // Nothing a clock can say goes wrong.
        let _ = (Date::of(0).http(), Date::of(u64::MAX).http());
    }
}
