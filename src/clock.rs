//! Days and times, in one place: what the clock on this phone says (its own time zone, with summer time), and dates as
//! sources write them.
use crate::db::now;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
pub const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct When { pub year: i64, pub month: i64, pub day: i64, pub hour: i64, pub minute: i64, pub second: i64 }

/// A stopwatch that runs on while the phone sleeps. (`Instant` stands still then: a link of last night was "a minute old" in
/// the morning, and the private space thought you had been away for a moment.)
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Since(std::time::Duration);
impl Since {
    pub fn now() -> Self { Since(awake_or_not()) }
    pub fn elapsed(&self) -> std::time::Duration { awake_or_not().saturating_sub(self.0) }
}
#[cfg(any(target_os = "android", target_os = "linux"))]
fn awake_or_not() -> std::time::Duration {
    let mut t: libc::timespec = unsafe { std::mem::zeroed() };
    // SAFETY: only writes into the value given to it.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut t); }
    std::time::Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}
#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn awake_or_not() -> std::time::Duration {
    static FROM: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    FROM.elapsed()
}

/// How many seconds ago that was. A moment that still has to come (the clock was wrong when it was written down) was a very
/// long time ago: Lumen didn't look for new episodes any more until that day.
pub fn ago(t: i64) -> i64 { let d = now() - t; if d < -120 { i64::MAX / 4 } else { d.max(0) } }

/// What a site said the time is, next to this phone's own clock: (its time, the stopwatch then).
static TOLD: std::sync::Mutex<Option<(i64, Since)>> = std::sync::Mutex::new(None);
/// Every answer from the internet has the time in it. (`age`: how long it had been waiting somewhere on the way.)
pub fn told(date: &str, age: &str) {
    let Ok(d) = chrono::DateTime::parse_from_rfc2822(date) else { return };
    *TOLD.lock().unwrap_or_else(|e| e.into_inner()) = Some((d.timestamp() + age.parse::<i64>().unwrap_or(0).max(0), Since::now()));
}
/// Is this phone's clock right, as far as the internet knows? False as well when that isn't known yet. For what can't be taken back,
/// like deleting what you watched a week ago: a phone that wakes up in the wrong year would delete all of it.
pub fn sure() -> bool {
    TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(t, at)| (now() - t - at.elapsed().as_secs() as i64).abs() < DAY)
}

/// The number of a day (0 = 1 January 1970), and back (Howard Hinnant's "days from civil").
pub fn number(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
fn civil(n: i64) -> (i64, i64, i64) {
    let z = n + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (m <= 2) as i64, m, doy - (153 * mp + 2) / 5 + 1)
}

pub fn utc(t: i64) -> When {
    let ((year, month, day), s) = (civil(t.div_euclid(DAY)), t.rem_euclid(DAY));
    When { year, month, day, hour: s / 3600, minute: s / 60 % 60, second: s % 60 }
}
/// What the clock on this phone says.
pub fn here(t: i64) -> When {
    #[cfg(unix)]
    {
        extern "C" { fn tzset(); }
        // (you can travel while Lumen is open; but looking up the zone is a file each time, and a podcast has thousands of dates)
        static ASKED: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(-1);
        let minute = now() / 60;
        // SAFETY: tzset only reads the time zone; localtime_r only writes into the value given to it.
        if ASKED.swap(minute, std::sync::atomic::Ordering::Relaxed) != minute { unsafe { tzset() } }
        let l = unsafe { let at = t as libc::time_t; let mut l: libc::tm = std::mem::zeroed(); if libc::localtime_r(&at, &mut l).is_null() { return utc(t); } l };
        When { year: l.tm_year as i64 + 1900, month: l.tm_mon as i64 + 1, day: l.tm_mday as i64, hour: l.tm_hour as i64, minute: l.tm_min as i64, second: l.tm_sec as i64 }
    }
    #[cfg(not(unix))]
    {
        use chrono::{Datelike, Timelike};
        let Some(d) = chrono::DateTime::from_timestamp(t, 0).map(|d| d.with_timezone(&chrono::Local)) else { return utc(t) };
        When { year: d.year() as i64, month: d.month() as i64, day: d.day() as i64, hour: d.hour() as i64, minute: d.minute() as i64, second: d.second() as i64 }
    }
}
/// Midnight in UTC to the second is a date without a time: that's the same day everywhere.
fn seen(t: i64) -> When { if t.rem_euclid(DAY) == 0 { utc(t) } else { here(t) } }
impl When {
    fn number(&self) -> i64 { number(self.year, self.month, self.day) }
    /// 0 = Sunday.
    pub fn weekday(&self) -> usize { (self.number() + 4).rem_euclid(7) as usize }
    fn words(&self) -> String { format!("{} {} {}", self.day, MONTHS[(self.month - 1).clamp(0, 11) as usize], self.year) }
}

/// "23 Dec 2026".
pub fn day(t: i64) -> String { seen(t).words() }
/// "18:05".
pub fn hm(t: i64) -> String { let w = here(t); format!("{:02}:{:02}", w.hour, w.minute) }
/// "2026-12-24 18.05.31", for the name of a file.
pub fn stamp() -> String { let w = here(now()); format!("{}-{:02}-{:02} {:02}.{:02}.{:02}", w.year, w.month, w.day, w.hour, w.minute, w.second) }
/// How many nights ago: 0 is today, 1 yesterday, -1 tomorrow.
pub fn nights(t: i64) -> i64 { here(now()).number() - seen(t).number() }
/// "Today", "Yesterday", "19 Dec", or with the year when it isn't this one.
pub fn recent(t: i64) -> String {
    match nights(t) { 0 => "Today".into(), 1 => "Yesterday".into(), _ => { let w = seen(t); let s = w.words(); if w.year == here(now()).year { s.rsplit_once(' ').map(|x| x.0.to_string()).unwrap_or(s) } else { s } } }
}
/// A date as "2026-12-20", or a moment as "2026-12-20T21:00:00.000Z".
pub fn read(s: &str) -> Option<i64> {
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) { return Some(d.timestamp()); }
    let mut p = s.get(..10)?.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| number(y, m, d) * DAY)
}
/// Is it out already? With a time: from that moment. With only a day: from that day, here.
pub fn out(s: &str) -> Option<bool> { read(s).map(|t| if t.rem_euclid(DAY) == 0 { nights(t) >= 0 } else { t <= now() }) }
/// When something comes out: "today at 21:00", "tomorrow", "on 3 Jan".
pub fn comes(t: i64) -> String {
    let at = if t.rem_euclid(DAY) == 0 { String::new() } else { format!(" at {}", hm(t)) };
    match nights(t) { 0 => format!("today{at}"), -1 => format!("tomorrow{at}"), _ => format!("on {}", recent(t)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_wrong_clock() {
        assert!(!sure(), "nobody said anything yet");
        let as_sent = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().format("%a, %d %b %Y %H:%M:%S GMT").to_string();
        for (off, age, ok) in [(0, "", true), (-7000, "7000", true), (300 * DAY, "", false), (-300 * DAY, "", false), (-30 * DAY, "2592000", true), (2 * 3600, "x", true)] {
            told(&as_sent(now() + off), age);
            assert_eq!(sure(), ok, "{off} {age}");
        }
        told("yesterday or so", "");
        assert!(sure(), "what can't be read doesn't count");
    }
    #[test]
    fn a_stopwatch_runs() {
        let t = Since::now();
        std::thread::sleep(std::time::Duration::from_millis(30));
        let e = t.elapsed();
        assert!(e >= std::time::Duration::from_millis(30) && e < std::time::Duration::from_secs(5), "{e:?}");
        assert!(Since::now() > t);
    }
    #[test]
    fn days() {
        assert_eq!((day(0), day(1_797_724_800)), ("1 Jan 1970".into(), "20 Dec 2026".into()));
        assert_eq!(utc(1_709_210_096), When { year: 2024, month: 2, day: 29, hour: 12, minute: 34, second: 56 });
        for n in [-800_000i64, -1, 0, 59, 11_016, 20_813, 47_540] { let (y, m, d) = civil(n); assert_eq!(number(y, m, d), n); }
        assert_eq!(utc(0).weekday(), 4);
        assert_eq!((read("2026-12-20"), read("2026-12-20T00:00:00.000Z"), read("2026-12-20T21:30:00+01:00")), (Some(1_797_724_800), Some(1_797_724_800), Some(1_797_798_600)));
        assert_eq!((read(""), read("soon"), read("2026-19-20"), read("éééééééééé")), (None, None, None, None));
        assert_eq!((out("2000-01-01"), out("2999-01-01T00:00:00.000Z"), out("?")), (Some(true), Some(false), None));
        // Something that's on tonight isn't out this morning.
        let iso = |t: i64| { let w = utc(t); format!("{}-{:02}-{:02}T{:02}:{:02}:{:02}.000Z", w.year, w.month, w.day, w.hour, w.minute, w.second | 1) };
        assert_eq!((out(&iso(now() + 600)), out(&iso(now() - 600))), (Some(false), Some(true)));
        assert_eq!((recent(now()), nights(now() - 7 * DAY)), ("Today".to_string(), 7));
    }
    /// Other time zones: in a process of their own, because they count for the whole program.
    #[test]
    fn zones() {
        if std::env::var("LUMEN_ZONE").is_ok() {
            println!("said {} {} {} {}", day(1_798_328_100), hm(1_798_328_100), day(1_797_724_800), hm(1_782_900_000));
            return;
        }
        for (tz, want) in [("Europe/Brussels", "said 27 Dec 2026 00:35 20 Dec 2026 12:00"), ("America/New_York", "said 26 Dec 2026 18:35 20 Dec 2026 06:00"), ("Asia/Kolkata", "said 27 Dec 2026 05:05 20 Dec 2026 15:30")] {
            let o = std::process::Command::new(std::env::current_exe().unwrap()).args(["clock::tests::zones", "--exact", "--nocapture"]).env("LUMEN_ZONE", "1").env("TZ", tz).output().unwrap();
            let s = String::from_utf8_lossy(&o.stdout).to_string();
            assert!(s.contains(want), "{tz}: {s}");
        }
    }
}
