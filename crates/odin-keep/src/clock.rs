use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Globalization::{DATE_LONGDATE, GetDateFormatEx, GetLocaleInfoEx, LOCALE_SMONTHDAY};
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime, TzSpecificLocalTimeToSystemTime,
};

const FROM_1601_TO_1970: u64 = 11_644_473_600_000;
const DAY: u64 = 86_400_000;
const TODAY: &str = "Today, {time}";
const YESTERDAY: &str = "Yesterday, {time}";

#[cfg(test)]
pub const TEXTS: [&str; 2] = [TODAY, YESTERDAY];

#[derive(Clone, Copy)]
pub struct Words {
    pub language: &'static str,
    pub clock_24h: bool,
    pub t: fn(&'static str) -> &'static str,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

fn utc(time: u64) -> Option<SYSTEMTIME> {
    let ticks = time.checked_add(FROM_1601_TO_1970)?.checked_mul(10_000)?;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut out = SYSTEMTIME::default();
    (unsafe { FileTimeToSystemTime(&raw const file, &raw mut out) } != 0).then_some(out)
}

fn from_utc(time: &SYSTEMTIME) -> Option<u64> {
    let mut file = FILETIME::default();
    let known = unsafe { SystemTimeToFileTime(time, &raw mut file) } != 0;
    let ticks = u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime);
    known.then_some(ticks / 10_000)?.checked_sub(FROM_1601_TO_1970)
}

fn local(time: u64) -> Option<SYSTEMTIME> {
    let time = utc(time)?;
    let mut out = SYSTEMTIME::default();
    (unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const time, &raw mut out) } != 0).then_some(out)
}

pub fn from_local(date: [u16; 3], clock: [u16; 3]) -> Option<u64> {
    let local = moment(date, clock);
    let mut out = SYSTEMTIME::default();
    let known = unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), &raw const local, &raw mut out) } != 0;
    known.then(|| from_utc(&out))?
}

fn moment([year, month, day]: [u16; 3], [hour, minute, second]: [u16; 3]) -> SYSTEMTIME {
    SYSTEMTIME { wYear: year, wMonth: month, wDay: day, wHour: hour, wMinute: minute, wSecond: second, ..Default::default() }
}

fn written(time: &SYSTEMTIME, between: char) -> String {
    let SYSTEMTIME { wYear, wMonth, wDay, wHour, wMinute, wSecond, .. } = time;
    format!("{wYear:04}-{wMonth:02}-{wDay:02}{between}{wHour:02}:{wMinute:02}:{wSecond:02}")
}

pub fn stamp(time: u64) -> String {
    local(time).map_or_else(|| "unknown".into(), |time| written(&time, ' '))
}

pub fn iso(time: u64) -> String {
    let time = utc(time).unwrap_or_default();
    format!("{}.{:03}Z", written(&time, 'T'), time.wMilliseconds)
}

pub fn numbers<const N: usize>(text: &str, between: char) -> Option<[u16; N]> {
    let mut parts = text.split(between);
    let mut out = [0; N];
    for number in &mut out {
        *number = parts.next().filter(|part| part.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

pub fn from_iso(text: &str) -> Option<u64> {
    let (date, clock) = text.strip_suffix('Z')?.split_once('T')?;
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, "0"));
    let [thousandths] = numbers(fraction, '.')?;
    let time = SYSTEMTIME { wMilliseconds: thousandths, ..moment(numbers(date, '-')?, numbers(clock, ':')?) };
    from_utc(&time)
}

fn day_number(time: &SYSTEMTIME) -> Option<u64> {
    from_utc(&moment([time.wYear, time.wMonth, time.wDay], [0; 3])).map(|time| time / DAY)
}

fn hours(time: &SYSTEMTIME, clock_24h: bool) -> String {
    let (hour, minute) = (time.wHour, time.wMinute);
    if clock_24h {
        return format!("{hour:02}:{minute:02}");
    }
    let half = if hour < 12 { "AM" } else { "PM" };
    format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
}

fn date(time: &SYSTEMTIME, language: &str, with_year: bool) -> String {
    let region = match language {
        "en" => "en-GB",
        "zh" => "zh-CN",
        "pt" => "pt-BR",
        other => other,
    };
    let region: Vec<u16> = region.encode_utf16().chain([0]).collect();
    let mut order = [0_u16; 80];
    let mut text = [0_u16; 128];
    let length = unsafe {
        let own_order = !with_year
            && GetLocaleInfoEx(region.as_ptr(), LOCALE_SMONTHDAY, order.as_mut_ptr(), order.len() as i32) > 0;
        let (kind, order) = if own_order { (0, order.as_ptr()) } else { (DATE_LONGDATE, std::ptr::null()) };
        GetDateFormatEx(region.as_ptr(), kind, time, order, text.as_mut_ptr(), text.len() as i32, std::ptr::null())
    };
    match usize::try_from(length) {
        Ok(length @ 1..) => String::from_utf16_lossy(&text[..length - 1]),
        _ => format!("{:04}-{:02}-{:02}", time.wYear, time.wMonth, time.wDay),
    }
}

pub fn day_title(day: &str, language: &str) -> Option<String> {
    let [year, month, date_of_month] = numbers(day, '-')?;
    let time = SYSTEMTIME { wYear: year, wMonth: month, wDay: date_of_month, ..Default::default() };
    let this_year = local(now()).is_some_and(|today| today.wYear == year);
    Some(date(&time, language, !this_year))
}

pub fn day_name(time: u64, words: Words) -> String {
    local(time).map_or_else(String::new, |time| format!("{}, {}", date(&time, words.language, false), hours(&time, words.clock_24h)))
}

pub fn when(time: u64, now: u64, words: Words) -> String {
    let (Some(then), Some(today)) = (local(time), local(now)) else {
        return String::new();
    };
    let clock = hours(&then, words.clock_24h);
    let days = day_number(&today).zip(day_number(&then)).and_then(|(today, then)| today.checked_sub(then));
    match days {
        Some(0) => (words.t)(TODAY).replace("{time}", &clock),
        Some(1) => (words.t)(YESTERDAY).replace("{time}", &clock),
        _ => format!("{}, {clock}", date(&then, words.language, then.wYear != today.wYear)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENGLISH: Words = Words { language: "en", clock_24h: true, t: |text| text };

    #[test]
    fn times_go_out_and_come_back() {
        assert_eq!(iso(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(from_iso("2026-12-31T10:20:30.045Z").map(iso).as_deref(), Some("2026-12-31T10:20:30.045Z"));
        assert_eq!(from_iso("2026-12-31T10:20:30Z").map(iso).as_deref(), Some("2026-12-31T10:20:30.000Z"));
        for bad in ["", "Z", "TZ", "2026-02-30T10:00:00Z", "2026-13-01T10:00:00Z", "+026-12-31T10:00:00Z", "2026-12-31", "1800-01-01T00:00:00Z", "2026-12-31T1ж:00:00Z"] {
            assert_eq!(from_iso(bad), None, "{bad}");
        }
        let time = from_local([2026, 7, 5], [9, 8, 7]).unwrap();
        assert_eq!(stamp(time), "2026-07-05 09:08:07");
        assert_eq!(stamp(u64::MAX), "unknown");
    }

    #[test]
    fn days_are_told_the_way_people_do() {
        let at = |day, hour| from_local([2026, 12, day], [hour, 5, 0]).unwrap();
        let now = at(31, 0);
        assert_eq!(when(at(31, 0), now, ENGLISH), "Today, 00:05");
        assert_eq!(when(at(30, 23), now, ENGLISH), "Yesterday, 23:05");
        assert_eq!(when(at(29, 14), now, ENGLISH), "29 December, 14:05");
        assert_eq!(when(at(29, 14), now, Words { clock_24h: false, ..ENGLISH }), "29 December, 2:05 PM");
        assert_eq!(when(at(31, 0), at(29, 0), ENGLISH), "31 December, 00:05");
        assert!(when(from_local([2020, 1, 2], [3, 4, 5]).unwrap(), now, ENGLISH).contains("2020"));
        assert_eq!(when(u64::MAX, now, ENGLISH), "");
        assert_eq!(day_name(at(29, 0), Words { language: "ru", ..ENGLISH }), "29 декабря, 00:05");
        assert_eq!(day_title(&stamp(super::now())[..10], "en").unwrap(), date(&local(super::now()).unwrap(), "en", false));
        assert!(day_title("2020-12-29", "ru").unwrap().contains("2020"));
        assert_eq!(day_title("yesterday", "en"), None);
    }

    #[test]
    fn every_language_has_dates() {
        let time = from_local([2026, 12, 29], [0, 0, 0]).unwrap();
        for language in ["en", "ru", "uk", "de", "es", "fr", "pl", "it", "pt", "tr", "zh", "ja", "ko"] {
            let name = day_name(time, Words { language, ..ENGLISH });
            assert!(name.contains("29") && !name.starts_with("2026"), "{language}: {name}");
        }
    }
}
