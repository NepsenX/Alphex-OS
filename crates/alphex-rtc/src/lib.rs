#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

//! Safe CMOS real-time-clock (RTC) register decoding model.
//!
//! The kernel reads the MC146818-compatible CMOS registers through port I/O
//! and hands the raw values to this crate. This crate performs only pure
//! validation and conversion: BCD/binary decoding, 12/24-hour handling,
//! optional century register, calendar validation and Unix timestamp
//! conversion. It contains no port I/O and no `unsafe`.
//!
//! The model is deterministic and host-testable. Hardware access, waiting
//! for `update-in-progress` (UIP) to clear, and retrying when time changes
//! across a read remain the caller's responsibility.

/// CMOS register indices (MC146818 / PC-compatible RTC).
pub const REG_SECONDS: u8 = 0x00;
pub const REG_MINUTES: u8 = 0x02;
pub const REG_HOURS: u8 = 0x04;
pub const REG_WEEKDAY: u8 = 0x06;
pub const REG_DAY_OF_MONTH: u8 = 0x07;
pub const REG_MONTH: u8 = 0x08;
pub const REG_YEAR: u8 = 0x09;
pub const REG_STATUS_A: u8 = 0x0A;
pub const REG_STATUS_B: u8 = 0x0B;
pub const REG_CENTURY: u8 = 0x32;

/// Status A update-in-progress flag.
pub const STATUS_A_UIP: u8 = 0x80;
/// Status B data-mode flag (1 = binary, 0 = BCD).
pub const STATUS_B_BINARY: u8 = 0x04;
/// Status B 24-hour mode flag (1 = 24-hour, 0 = 12-hour).
pub const STATUS_B_24_HOUR: u8 = 0x02;
/// Status B SET flag (1 = divider chain reset / clock not updating).
pub const STATUS_B_SET: u8 = 0x80;

/// Raw CMOS register snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct CmosRegisters {
    pub seconds: u8,
    pub minutes: u8,
    pub hours: u8,
    pub weekday: u8,
    pub day: u8,
    pub month: u8,
    pub year: u8,
    pub status_a: u8,
    pub status_b: u8,
    /// Optional century register (e.g. `0x19` / `0x20`).
    pub century: Option<u8>,
}

/// Validation / decoding error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RtcError {
    /// A BCD-coded field contained a non-decimal nibble.
    InvalidBcd,
    /// A decoded field is outside its valid range.
    OutOfRange,
    /// The date does not exist (for example 31 February or a non-leap 29 Feb).
    InvalidDate,
    /// The decoded year is outside the supported `1970..=9999` range.
    UnsupportedYear,
}

/// Decoded, validated calendar date and time.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// 1..=7 when supplied by the RTC; 0 means unknown.
    pub weekday: u8,
}

impl CmosRegisters {
    /// Returns true when the RTC reports an update in progress.
    pub const fn update_in_progress(&self) -> bool {
        self.status_a & STATUS_A_UIP != 0
    }

    /// Decodes and validates this snapshot.
    ///
    /// With `use_century` true, register `century` is interpreted as a
    /// two-digit century using the same BCD/binary mode as the time fields.
    /// Without a century register the year is interpreted as `2000 + year`
    /// (the common PC convention for values 0..=99).
    pub const fn decode(&self, use_century: bool) -> Result<DateTime, RtcError> {
        if self.status_b & STATUS_B_SET != 0 {
            // When SET is asserted the clock may hold partially written
            // values; callers should retry after the update completes.
            return Err(RtcError::OutOfRange);
        }
        let binary = self.status_b & STATUS_B_BINARY != 0;
        let hour_is_24 = self.status_b & STATUS_B_24_HOUR != 0;

        let second = match decode_field(self.seconds & 0x7F, binary) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let minute = match decode_field(self.minutes & 0x7F, binary) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        if second > 59 || minute > 59 {
            return Err(RtcError::OutOfRange);
        }

        let raw_hour = self.hours & 0x7F;
        let pm = self.hours & 0x80 != 0;
        let mut hour = match decode_field(raw_hour, binary) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        if hour_is_24 {
            if pm || hour > 23 {
                return Err(RtcError::OutOfRange);
            }
        } else {
            if hour == 0 || hour > 12 {
                return Err(RtcError::OutOfRange);
            }
            if hour == 12 {
                hour = 0;
            }
            if pm {
                hour += 12;
            }
        }

        let day = match decode_field(self.day, binary) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let month = match decode_field(self.month & 0x1F, binary) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        let year_lo = match decode_field(self.year, binary) {
            Ok(v) => v,
            Err(e) => return Err(e),
        };
        if month < 1 || month > 12 {
            return Err(RtcError::OutOfRange);
        }

        let year = if use_century {
            let century = match self.century {
                Some(raw) => match decode_field(raw, binary) {
                    Ok(v) => v,
                    Err(e) => return Err(e),
                },
                None => return Err(RtcError::OutOfRange),
            };
            if century > 99 {
                return Err(RtcError::OutOfRange);
            }
            century as u16 * 100 + year_lo as u16
        } else {
            if year_lo > 99 {
                return Err(RtcError::OutOfRange);
            }
            2000 + year_lo as u16
        };
        if year > 9999 {
            return Err(RtcError::UnsupportedYear);
        }
        if year < 1970 {
            return Err(RtcError::UnsupportedYear);
        }
        if day == 0 || day > days_in_month(year, month) {
            return Err(RtcError::InvalidDate);
        }
        let weekday = self.weekday & 0x07;
        if weekday > 7 {
            return Err(RtcError::OutOfRange);
        }

        Ok(DateTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
            weekday,
        })
    }
}

const fn decode_field(raw: u8, binary: bool) -> Result<u8, RtcError> {
    if binary {
        Ok(raw)
    } else {
        let hi = raw >> 4;
        let lo = raw & 0x0F;
        if hi > 9 || lo > 9 {
            return Err(RtcError::InvalidBcd);
        }
        Ok(hi * 10 + lo)
    }
}

/// Returns whether `year` is a Gregorian leap year.
pub const fn is_leap_year(year: u16) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Number of days in `month` of `year`, or 0 for an invalid month.
pub const fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

impl DateTime {
    /// Converts this validated UTC date-time to seconds since
    /// 1970-01-01T00:00:00Z.
    pub const fn to_unix_seconds(&self) -> Result<u64, RtcError> {
        if self.year < 1970 || self.year > 9999 {
            return Err(RtcError::UnsupportedYear);
        }
        if self.month < 1 || self.month > 12 {
            return Err(RtcError::OutOfRange);
        }
        if self.day < 1 || self.day > days_in_month(self.year, self.month) {
            return Err(RtcError::InvalidDate);
        }
        if self.hour > 23 || self.minute > 59 || self.second > 59 {
            return Err(RtcError::OutOfRange);
        }
        let days = days_since_unix_epoch(self.year, self.month, self.day);
        let seconds = days * 86_400
            + self.hour as u64 * 3_600
            + self.minute as u64 * 60
            + self.second as u64;
        Ok(seconds)
    }
}

/// Days since 1970-01-01 for a valid Gregorian date.
///
/// Uses the civil-from-days inverse algorithm by Howard Hinnant; all
/// intermediate values are non-negative for years >= 1970.
const fn days_since_unix_epoch(year: u16, month: u8, day: u8) -> u64 {
    let y = year as i64 - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month as i64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    if days < 0 { 0 } else { days as u64 }
}

/// Splits Unix seconds into `(seconds, nanoseconds)` for the ABI clock record.
pub fn unix_seconds_to_record(seconds: u64) -> [u8; 16] {
    let mut record = [0u8; 16];
    record[..8].copy_from_slice(&seconds.to_le_bytes());
    record[8..].copy_from_slice(&0u64.to_le_bytes());
    record
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bcd(v: u8) -> u8 {
        (v / 10) << 4 | (v % 10)
    }

    fn regs_24h_bcd() -> CmosRegisters {
        CmosRegisters {
            seconds: bcd(45),
            minutes: bcd(30),
            hours: bcd(14),
            weekday: 3,
            day: bcd(1),
            month: bcd(1),
            year: bcd(24),
            status_a: 0x26,
            status_b: STATUS_B_24_HOUR,
            century: Some(bcd(20)),
        }
    }

    #[test]
    fn decodes_24h_bcd_with_century() {
        let dt = regs_24h_bcd().decode(true).unwrap();
        assert_eq!(
            dt,
            DateTime {
                year: 2024,
                month: 1,
                day: 1,
                hour: 14,
                minute: 30,
                second: 45,
                weekday: 3
            }
        );
        assert_eq!(dt.to_unix_seconds().unwrap(), 1_704_119_445);
    }

    #[test]
    fn decodes_24h_binary() {
        let mut r = regs_24h_bcd();
        r.seconds = 59;
        r.minutes = 58;
        r.hours = 23;
        r.day = 31;
        r.month = 12;
        r.year = 99;
        r.status_b = STATUS_B_BINARY | STATUS_B_24_HOUR;
        r.century = Some(20);
        let dt = r.decode(true).unwrap();
        assert_eq!(
            dt,
            DateTime {
                year: 2099,
                month: 12,
                day: 31,
                hour: 23,
                minute: 58,
                second: 59,
                weekday: 3
            }
        );
        assert_eq!(dt.to_unix_seconds().unwrap(), 4_102_444_739);
    }

    #[test]
    fn decodes_12h_bcd_am_pm_and_midnight() {
        let mut r = regs_24h_bcd();
        r.status_b = 0; // 12h BCD
        r.hours = bcd(12); // 12 AM -> 00
        assert_eq!(r.decode(true).unwrap().hour, 0);
        r.hours = bcd(12) | 0x80; // 12 PM -> 12
        assert_eq!(r.decode(true).unwrap().hour, 12);
        r.hours = bcd(1) | 0x80; // 1 PM -> 13
        assert_eq!(r.decode(true).unwrap().hour, 13);
        r.hours = bcd(11); // 11 AM -> 11
        assert_eq!(r.decode(true).unwrap().hour, 11);
    }

    #[test]
    fn decade_boundary_and_leap_day() {
        let mut r = regs_24h_bcd();
        r.day = bcd(29);
        r.month = bcd(2);
        r.year = bcd(24);
        assert_eq!(r.decode(true).unwrap().day, 29);
        r.year = bcd(23);
        assert_eq!(r.decode(true), Err(RtcError::InvalidDate));
        r.year = bcd(0); // century 20 -> year 2000 is a leap year
        assert_eq!(r.decode(true).unwrap().year, 2000);
        r.year = bcd(69);
        r.century = Some(bcd(19)); // 1969 unsupported
        r.day = bcd(31);
        r.month = bcd(12);
        assert_eq!(r.decode(true), Err(RtcError::UnsupportedYear));
    }

    #[test]
    fn bcd_rejects_non_decimal_nibbles() {
        let mut r = regs_24h_bcd();
        r.seconds = 0x5A;
        assert_eq!(r.decode(true), Err(RtcError::InvalidBcd));
        r = regs_24h_bcd();
        r.minutes = 0x6A;
        assert_eq!(r.decode(true), Err(RtcError::InvalidBcd));
        r.minutes = 0x60;
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
    }

    #[test]
    fn rejects_out_of_range_fields() {
        let mut r = regs_24h_bcd();
        r.seconds = 0x60; // 60 BCD
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
        let mut r = regs_24h_bcd();
        r.minutes = 0x60;
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
        let mut r = regs_24h_bcd();
        r.hours = 0x24; // 24
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
        let mut r = regs_24h_bcd();
        r.month = 0x13; // 13
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
    }

    #[test]
    fn rejects_invalid_12h_values() {
        let mut r = regs_24h_bcd();
        r.status_b = 0;
        r.hours = 0; // 0 is not valid in 12h mode
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
        r.hours = bcd(13);
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
        r.hours = bcd(5) | 0x80; // 1..12 only; reserve bit 7 for PM
        assert_eq!(r.decode(true).unwrap().hour, 17);
    }

    #[test]
    fn rejects_set_and_missing_century() {
        let mut r = regs_24h_bcd();
        r.status_b |= STATUS_B_SET;
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
        let mut r = regs_24h_bcd();
        r.century = None;
        assert_eq!(r.decode(true), Err(RtcError::OutOfRange));
    }

    #[test]
    fn no_century_defaults_to_2000s_and_century_range() {
        let mut r = regs_24h_bcd();
        r.century = None;
        assert_eq!(r.decode(false).unwrap().year, 2024);
        r.century = Some(bcd(18));
        assert_eq!(r.decode(true), Err(RtcError::UnsupportedYear));
        r.century = Some(bcd(100));
        assert_eq!(r.decode(true), Err(RtcError::InvalidBcd));
    }

    #[test]
    fn detects_update_in_progress() {
        let mut r = regs_24h_bcd();
        assert!(!r.update_in_progress());
        r.status_a |= STATUS_A_UIP;
        assert!(r.update_in_progress());
    }

    #[test]
    fn month_days_and_leap_years() {
        assert!(is_leap_year(2000));
        assert!(!is_leap_year(1900));
        assert!(is_leap_year(2024));
        assert!(!is_leap_year(2100));
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2023, 2), 28);
        assert_eq!(days_in_month(2024, 4), 30);
        assert_eq!(days_in_month(2024, 12), 31);
        assert_eq!(days_in_month(2024, 13), 0);
    }

    #[test]
    fn unix_epoch_and_known_timestamps() {
        let epoch = DateTime {
            year: 1970,
            month: 1,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            weekday: 0,
        };
        assert_eq!(epoch.to_unix_seconds().unwrap(), 0);
        let y2k = DateTime {
            year: 2000,
            month: 2,
            day: 29,
            hour: 12,
            minute: 0,
            second: 0,
            weekday: 0,
        };
        assert_eq!(y2k.to_unix_seconds().unwrap(), 951_825_600);
        let record = unix_seconds_to_record(951_825_600);
        assert_eq!(&record[..8], &951_825_600u64.to_le_bytes());
        assert_eq!(&record[8..], &0u64.to_le_bytes());
    }

    #[test]
    fn date_time_validation_errors() {
        let bad = DateTime {
            year: 1969,
            month: 12,
            day: 31,
            hour: 23,
            minute: 59,
            second: 59,
            weekday: 0,
        };
        assert_eq!(bad.to_unix_seconds(), Err(RtcError::UnsupportedYear));
        let bad = DateTime {
            year: 2024,
            month: 13,
            day: 1,
            hour: 0,
            minute: 0,
            second: 0,
            weekday: 0,
        };
        assert_eq!(bad.to_unix_seconds(), Err(RtcError::OutOfRange));
        let bad = DateTime {
            year: 2024,
            month: 2,
            day: 30,
            hour: 0,
            minute: 0,
            second: 0,
            weekday: 0,
        };
        assert_eq!(bad.to_unix_seconds(), Err(RtcError::InvalidDate));
        let bad = DateTime {
            year: 2024,
            month: 1,
            day: 1,
            hour: 24,
            minute: 0,
            second: 0,
            weekday: 0,
        };
        assert_eq!(bad.to_unix_seconds(), Err(RtcError::OutOfRange));
    }

    #[test]
    fn weekday_zero_to_seven() {
        let mut r = regs_24h_bcd();
        r.weekday = 7;
        assert_eq!(r.decode(true).unwrap().weekday, 7);
        r.weekday = 6;
        assert_eq!(r.decode(true).unwrap().weekday, 6);
        r.weekday = 0; // unknown
        assert_eq!(r.decode(true).unwrap().weekday, 0);
    }
}
