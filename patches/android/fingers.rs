//! (Lumen) Where a finger is at the moment a picture is made for.
//!
//! The glass measures a finger about 240 times a second, at moments of its own; the screen shows 120 pictures a second. Taking
//! the newest measurement for each picture gives steps of uneven size: a finger that moves evenly makes a list that trembles.
//! So the measurements are kept until the screen's beat, and the place *between* two of them is worked out for one fixed
//! moment (5 ms before the beat), like Android does for its own lists.

/// 5 ms before the beat there's nearly always a measurement on both sides.
pub const BEHIND: i64 = 5_000_000;
/// Without a newer one: at most half a step further than the last two went, and never more than 8 ms.
const AHEAD: i64 = 8_000_000;
const OLD: i64 = 20_000_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sample {
    /// Nanoseconds on the phone's clock.
    pub t: i64,
    pub x: f32,
    pub y: f32,
}

struct Finger {
    id: i32,
    /// Measured, and not told yet (oldest first).
    seen: Vec<Sample>,
    /// The last real one that was told.
    last: Option<Sample>,
}

/// What to tell: the finger is `at` now, and was at `before` on its way there.
#[derive(Debug, PartialEq)]
pub struct Step {
    pub id: i32,
    pub at: Sample,
    pub before: Vec<Sample>,
}

#[derive(Default)]
pub struct Fingers(Vec<Finger>);

fn between(a: Sample, b: Sample, k: f32, t: i64) -> Sample {
    Sample { t, x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k }
}

impl Fingers {
    /// A finger came down.
    pub fn down(&mut self, id: i32, s: Sample) {
        self.up(id);
        self.0.push(Finger { id, seen: Vec::new(), last: Some(s) });
    }
    pub fn up(&mut self, id: i32) {
        self.0.retain(|f| f.id != id);
    }
    pub fn none(&mut self) {
        self.0.clear();
    }
    /// It was measured here.
    pub fn saw(&mut self, id: i32, s: Sample) {
        let f = match self.0.iter().position(|f| f.id == id) {
            Some(i) => &mut self.0[i],
            None => {
                self.0.push(Finger { id, seen: Vec::new(), last: None });
                self.0.last_mut().unwrap()
            }
        };
        // (a resting finger is measured too: nothing to tell)
        let same = |o: Option<&Sample>| o.is_some_and(|o| o.x == s.x && o.y == s.y);
        if same(f.seen.last().or(f.last.as_ref())) {
            if let Some(l) = f.seen.last_mut().or(f.last.as_mut()) { l.t = l.t.max(s.t); }
            return;
        }
        f.seen.push(s);
    }
    /// There's something to tell at the next beat.
    pub fn waiting(&self) -> bool {
        self.0.iter().any(|f| !f.seen.is_empty())
    }
    /// The fingers at `t`.
    pub fn at(&mut self, t: i64) -> Vec<Step> {
        self.0.iter_mut().filter_map(|f| {
            let n = f.seen.partition_point(|s| s.t <= t);
            if let Some(next) = f.seen.get(n).copied() {
                let prev = if n > 0 { Some(f.seen[n - 1]) } else { f.last }?;
                let k = ((t - prev.t) as f64 / (next.t - prev.t).max(1) as f64).clamp(0.0, 1.0) as f32;
                let mut before: Vec<_> = f.seen.drain(..n).collect();
                if let Some(l) = before.last() { f.last = Some(*l); }
                let at = between(prev, next, k, t.max(prev.t));
                if before.last().is_some_and(|b| b.x == at.x && b.y == at.y) { before.pop(); }
                return Some(Step { id: f.id, at, before });
            }
            // Nothing newer: a little further along the way it was going.
            let newest = f.seen.pop()?;
            let prev = f.seen.last().copied().or(f.last);
            let mut before = std::mem::take(&mut f.seen);
            f.last = Some(newest);
            let step = prev.map_or(0, |p| newest.t - p.t);
            if t - newest.t > OLD || !(2_000_000..=OLD).contains(&step) {
                return Some(Step { id: f.id, at: newest, before });
            }
            let ahead = (t - newest.t).min(step / 2).min(AHEAD);
            before.push(newest);
            Some(Step { id: f.id, at: between(prev.unwrap(), newest, 1.0 + ahead as f32 / step as f32, newest.t + ahead), before })
        }).collect()
    }
    /// Everything that was measured, exactly: a finger lifts, or another comes.
    pub fn all(&mut self) -> Vec<Step> {
        self.0.iter_mut().filter_map(|f| {
            let at = f.seen.pop()?;
            f.last = Some(at);
            Some(Step { id: f.id, at, before: std::mem::take(&mut f.seen) })
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const MS: i64 = 1_000_000;
    /// A finger at 1200 dots a second, measured 240 times a second, for a screen of 120: how even are the steps?
    fn steps(resampled: bool) -> (f32, f32) {
        let (mut f, mut y, mut out) = (Fingers::default(), 0.0, Vec::new());
        f.down(1, Sample { t: 0, x: 0., y: 0. });
        let (mut k, mut newest) = (1i64, 0.0);
        for beat in 1..=120i64 {
            let now = beat * 8_333_333;
            // Measured every 4.3 ms (its own clock), known 2 ms later.
            while k * 4_300_000 + 2 * MS <= now { let t = k * 4_300_000; let p = 1.2 * t as f32 / 1e6; f.saw(1, Sample { t, x: 0., y: p }); newest = p; k += 1; }
            let to = if resampled { f.at(now - BEHIND).first().map_or(y, |s| s.at.y) } else { newest };
            out.push(to - y);
            y = to;
        }
        let out = &out[4..];
        (out.iter().copied().fold(f32::MAX, f32::min), out.iter().copied().fold(0.0, f32::max))
    }
    #[test]
    fn an_even_finger_makes_even_steps() {
        let (min, max) = steps(false);
        assert!(max - min > 4.0, "{min} {max}");
        let (min, max) = steps(true);
        println!("newest {:?}, worked out {:?}", steps(false), (min, max));
        assert!(max - min < 0.02, "{min} {max}");
    }
    #[test]
    fn nothing_is_lost_when_it_lifts() {
        let mut f = Fingers::default();
        f.down(3, Sample { t: 0, x: 5., y: 100. });
        for i in 1..=5 { f.saw(3, Sample { t: i * 4 * MS, x: 5., y: 100. - i as f32 * 10. }); }
        let s = f.at(10 * MS);
        assert_eq!((s[0].at.y, s[0].before.len()), (75., 2));
        assert!(f.waiting());
        let s = f.all();
        assert_eq!((s[0].at.y, s[0].before.len()), (50., 2));
        assert!(!f.waiting() && f.all().is_empty());
    }
    #[test]
    fn a_resting_finger_and_a_late_one() {
        let mut f = Fingers::default();
        f.down(1, Sample { t: 0, x: 0., y: 0. });
        f.saw(1, Sample { t: 4 * MS, x: 0., y: 0. });
        assert!(!f.waiting());
        f.saw(1, Sample { t: 8 * MS, x: 0., y: 8. });
        // 3 ms without news: half a step (2 ms) further, no more.
        assert_eq!(f.at(11 * MS)[0].at, Sample { t: 10 * MS, x: 0., y: 12. });
        // Long without news: where it is.
        f.saw(1, Sample { t: 12 * MS, x: 0., y: 12. });
        assert_eq!(f.at(40 * MS)[0].at.y, 12.);
        // A finger whose coming down wasn't seen.
        f.saw(2, Sample { t: 50 * MS, x: 1., y: 1. });
        assert!(f.at(40 * MS).is_empty());
        assert_eq!(f.at(60 * MS)[0].at.y, 1.);
    }
}
