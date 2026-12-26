//! Sizes, speeds, counts and lengths, written the same way everywhere.

/// Every digit, in threes: "90,000".
pub fn exact(n: u64) -> String {
    let d = n.to_string();
    d.bytes().enumerate().fold(String::new(), |mut o, (i, c)| { if i > 0 && (d.len() - i) % 3 == 0 { o.push(','); } o.push(c as char); o })
}
/// "1.2 GB", "348 MB", "12 KB". (What would round to "1000 MB" is a GB.)
pub fn size(b: u64) -> String {
    let f = b as f64;
    if f >= 999.5e6 { format!("{:.1} GB", f / 1e9) } else if f >= 999.5e3 { format!("{:.0} MB", f / 1e6) } else if f >= 1e3 { format!("{:.0} KB", f / 1e3) } else { format!("{b} B") }
}
/// "4.2 MB/s", from bytes in a second.
pub fn speed(b: f64) -> String { if b >= 999.5e3 { format!("{:.1} MB/s", b / 1e6) } else { format!("{:.0} KB/s", b / 1e3) } }
/// yt-dlp's own words ("1.50MiB/s", "850.00KiB/s", "Unknown B/s") as ours.
pub fn speed_of(s: &str) -> String {
    let s = s.trim();
    let n: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let Ok(v) = n.parse::<f64>() else { return String::new() };
    let k = match s[n.len()..].trim_start().chars().next() { Some('K') => 1024.0, Some('M') => 1_048_576.0, Some('G') => 1_073_741_824.0, _ => 1.0 };
    speed(v * k)
}
/// "999", "1.2K", "45K", "3.4M": rounded down, so 999 999 isn't "1000K".
pub fn count(n: u64) -> String {
    let (d, s) = if n >= 1_000_000_000 { (1_000_000_000, "B") } else if n >= 1_000_000 { (1_000_000, "M") } else if n >= 1000 { (1000, "K") } else { return n.to_string() };
    let (whole, tenth) = (n / d, n / (d / 10) % 10);
    if whole < 10 && tenth > 0 { format!("{whole}.{tenth}{s}") } else { format!("{whole}{s}") }
}
/// "2:05", "1:02:05".
pub fn time(s: f64) -> String {
    let s = if s.is_finite() { s.max(0.0) as u64 } else { 0 };
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
/// What's left of a download, from "00:32" or "01:02:03": "32 s left", "1 h 3 min left".
pub fn left(eta: &str) -> String {
    let parts: Option<Vec<u64>> = eta.split(':').map(|p| p.trim().parse().ok()).collect();
    parts.map(|p| left_of(p.iter().fold(0u64, |a, p| a * 60 + p))).unwrap_or_default()
}
pub fn left_of(s: u64) -> String {
    let m = s.div_ceil(60);
    match (s, m) { (0..=59, _) => format!("{s} s left"), (_, 0..=59) => format!("{m} min left"), (_, m) if m >= 48 * 60 => format!("{} days left", m / 1440), (_, m) if m % 60 == 0 => format!("{} h left", m / 60), (_, m) => format!("{} h {} min left", m / 60, m % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all() {
        assert_eq!([0, 999, 1500, 999_600, 5_400_000, 999_700_000, 12_340_000_000].map(size), ["0 B", "999 B", "2 KB", "1 MB", "5 MB", "1.0 GB", "12.3 GB"]);
        assert_eq!((speed(300.0), speed(999_600.0), speed(4_200_000.0)), ("0 KB/s".into(), "1.0 MB/s".into(), "4.2 MB/s".into()));
        assert_eq!(["1.50MiB/s", " 850.00KiB/s", "Unknown B/s", "", "NA"].map(speed_of), ["1.6 MB/s", "870 KB/s", "", "", ""]);
        assert_eq!([999, 1000, 1234, 9_990, 45_600, 999_999, 2_000_000, 3_450_000, 1_200_000_000].map(count), ["999", "1K", "1.2K", "9.9K", "45K", "999K", "2M", "3.4M", "1.2B"]);
        assert_eq!([0.4, 65.0, 3725.9, f64::NAN].map(time), ["0:00", "1:05", "1:02:05", "0:00"]);
        assert_eq!(["00:32", "03:01", "59:30", "01:02:03", "80:00:00", "Unknown", ""].map(left), ["32 s left", "4 min left", "1 h left", "1 h 3 min left", "3 days left", "", ""]);
    }
}
