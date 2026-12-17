//! Days and times the way the Mac shows them: in its time zone, with its 12 or 24 hour clock.

use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
use objc2_foundation::NSString;
use std::{
    ffi::{c_char, c_int, c_long},
    time::{SystemTime, UNIX_EPOCH},
};

/// `struct tm` of macOS.
#[repr(C)]
struct Tm {
    sec: c_int,
    min: c_int,
    hour: c_int,
    mday: c_int,
    mon: c_int,
    year: c_int,
    wday: c_int,
    yday: c_int,
    isdst: c_int,
    gmtoff: c_long,
    zone: *const c_char,
}

unsafe extern "C" {
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    fn tzset();
}

/// A moment in the Mac's time zone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Local {
    /// Days since the first of January 1970 by the local calendar, so that yesterday is one less.
    pub day: i64,
    pub year: i32,
    /// 0 to 11.
    pub month: usize,
    pub date: i32,
    /// 0 is Sunday.
    pub weekday: usize,
    pub hour: i32,
    pub minute: i32,
}

impl Local {
    /// `at` is in seconds since 1970, UTC.
    pub fn new(at: i64) -> Local {
        let mut tm = Tm { sec: 0, min: 0, hour: 0, mday: 1, mon: 0, year: 70, wday: 4, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
        // SAFETY: both pointers are valid for the call, and `Tm` has the layout of the system's `struct tm`.
        unsafe { localtime_r(&at, &mut tm) };
        Local {
            day: (at + tm.gmtoff).div_euclid(86_400),
            year: tm.year + 1900,
            month: tm.mon.clamp(0, 11) as usize,
            date: tm.mday,
            weekday: tm.wday.clamp(0, 6) as usize,
            hour: tm.hour,
            minute: tm.min,
        }
    }

    pub fn now() -> Local {
        Local::new(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64))
    }

    /// "Today", "Yesterday", a weekday for the rest of the last week, then "12 December", with the year
    /// when it is another one.
    pub fn title(&self, today: &Local) -> String {
        match today.day - self.day {
            0 => "Today".into(),
            1 => "Yesterday".into(),
            2..7 => WEEKDAYS[self.weekday].into(),
            _ if self.year == today.year => format!("{} {}", self.date, MONTHS[self.month]),
            _ => format!("{} {} {}", self.date, MONTHS[self.month], self.year),
        }
    }

    /// "9:05 PM" or "21:05".
    pub fn clock(&self, twelve_hours: bool) -> String {
        let (hour, minute) = (self.hour, self.minute);
        if twelve_hours {
            format!("{}:{minute:02} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
        } else {
            format!("{hour:02}:{minute:02}")
        }
    }
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];

/// Reads the time zone again, and whether the Mac is set to a 12 hour clock. Both can change while the app runs.
pub fn twelve_hour_clock() -> bool {
    // SAFETY: plain calls with the documented arguments. The template "j" asks for the hours of this locale,
    // including the switch in System Settings, and the answer has an "a" only with a 12 hour clock.
    unsafe {
        tzset();
        let locale: Option<Retained<AnyObject>> = msg_send![class!(NSLocale), currentLocale];
        let format: Option<Retained<NSString>> = msg_send![
            class!(NSDateFormatter),
            dateFormatFromTemplate: &*NSString::from_str("j"),
            options: 0usize,
            locale: locale.as_deref(),
        ];
        format.is_none_or(|format| format.to_string().contains('a'))
    }
}

/// "3 s", "1 min 20 s", "12 min".
pub fn length(seconds: f32) -> String {
    let seconds = seconds.max(1.).round() as u32;
    match (seconds / 60, seconds % 60) {
        (0, seconds) => format!("{seconds} s"),
        (minutes @ 1..10, seconds @ 1..) => format!("{minutes} min {seconds} s"),
        (minutes, _) => format!("{minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(day: i64, year: i32, month: usize, date: i32, weekday: usize) -> Local {
        Local { day, year, month, date, weekday, hour: 0, minute: 0 }
    }

    #[test]
    fn days_have_names_people_use() {
        let today = on(100, 2026, 11, 17, 4);
        assert_eq!(today.title(&today), "Today");
        assert_eq!(on(99, 2026, 11, 16, 3).title(&today), "Yesterday");
        assert_eq!(on(98, 2026, 11, 15, 2).title(&today), "Tuesday");
        assert_eq!(on(94, 2026, 11, 11, 5).title(&today), "Friday");
        // A week ago the weekday would be the same as today's, so the date says which one.
        assert_eq!(on(93, 2026, 11, 10, 4).title(&today), "10 December");
        assert_eq!(on(-300, 2025, 11, 31, 3).title(&today), "31 December 2025");
        // Yesterday, even when it was another year.
        assert_eq!(on(0, 2026, 11, 31, 4).title(&on(1, 2027, 0, 1, 5)), "Yesterday");
    }

    #[test]
    fn both_clocks() {
        let at = |hour, minute| Local { hour, minute, ..Local::default() };
        assert_eq!(at(0, 41).clock(true), "12:41 AM");
        assert_eq!(at(12, 0).clock(true), "12:00 PM");
        assert_eq!(at(21, 5).clock(true), "9:05 PM");
        assert_eq!(at(0, 41).clock(false), "00:41");
        assert_eq!(at(21, 5).clock(false), "21:05");
    }

    #[test]
    fn the_day_number_changes_at_local_midnight() {
        // Two days, hour by hour, across whatever time zone this Mac is in.
        for hour in 0..48 {
            let (one, next) = (Local::new(1_700_000_000 + hour * 3600), Local::new(1_700_003_600 + hour * 3600));
            assert_eq!(next.day - one.day, i64::from(next.date != one.date), "{one:?} {next:?}");
        }
    }

    #[test]
    fn lengths_are_short() {
        assert_eq!(length(0.2), "1 s");
        assert_eq!(length(17.6), "18 s");
        assert_eq!(length(60.), "1 min");
        assert_eq!(length(80.), "1 min 20 s");
        assert_eq!(length(725.), "12 min");
    }
}
