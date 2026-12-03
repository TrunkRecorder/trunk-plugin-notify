//! Control channels' health, from the recorder's `status` (every few seconds: each site's control
//! channel and how many of its messages are decoded a second). A site is lost when it has no
//! control channel (it's searching for one) or decodes nothing on it, or when its rate falls under a share of its usual one
//! (the web interface's warning: 60 %), and either has lasted a rule's time; back when that's
//! been over as long.
//!
//! A site's usual rate is learned here, from what it decodes while it's doing well: over about an
//! hour, after its first five minutes. A rate under 80 % of it isn't learned from, so a site that
//! stays poor doesn't come to look usual. (A lasting change, say a control channel moved to
//! another site's tower, is learned at the plugin's next start.)

use std::collections::HashMap;

/// A site's usual rate counts once it's been heard this long.
pub const LEARN_S: f64 = 300.0;
/// How far back the usual rate looks (an exponential average's time constant), s.
pub const USUAL_S: f64 = 3600.0;
/// Rates under this share of the usual one aren't learned from.
pub const LEARN_FLOOR: f64 = 0.8;
/// A usual rate under this (messages a second) isn't judged (a site barely sending can't be told from one lost).
pub const MIN_USUAL: f64 = 5.0;
/// A rate under this (messages a second) is a control channel lost, usual rate or not.
pub const DEAD: f64 = 0.5;

/// One site, as `status` has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Site {
    pub system: String,
    /// Its name (a system of one site: the system's short name).
    pub site: String,
    /// The control channel decoded (none: searching).
    pub hz: Option<u64>,
    /// Messages decoded a second.
    pub rate: f64,
}

impl Site {
    fn key(&self) -> String {
        format!("{}/{}", self.system, self.site)
    }
}

/// A site's usual rate.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Usual {
    avg: f64,
    first: f64,
    last: f64,
}

impl Usual {
    /// Its rate, once it's been learned long enough to judge by.
    fn known(&self) -> Option<f64> {
        (self.last - self.first >= LEARN_S && self.avg >= MIN_USUAL).then_some(self.avg)
    }
}

/// What a rule's watch of a site found changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Lost: `usual` its usual rate, when it has one.
    Lost { usual: Option<f64> },
    /// Back, `after` seconds lost.
    Back { after: f64, usual: Option<f64> },
}

/// A rule's view of one site.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Watch {
    lost: bool,
    /// Since when what's seen has differed from `lost` (none: it hasn't).
    differs: Option<f64>,
    /// When `lost` last changed (or was first seen).
    since: f64,
}

/// Every site's usual rate, and each rule's watch of each site.
#[derive(Default)]
pub struct Health {
    usual: HashMap<String, Usual>,
    watches: HashMap<(String, String), Watch>,
}

impl Health {
    /// A site's `status` at `t`: its usual rate learned from (when it's doing well).
    pub fn learn(&mut self, s: &Site, t: f64) {
        if s.hz.is_none() || s.rate < DEAD {
            return;
        }
        match self.usual.get_mut(&s.key()) {
            None => {
                self.usual.insert(s.key(), Usual { avg: s.rate, first: t, last: t });
            }
            Some(u) => {
                let dt = (t - u.last).max(0.0);
                u.last = t;
                if u.known().is_some_and(|avg| s.rate < avg * LEARN_FLOOR) {
                    return;
                }
                // Until it's known, an average of what's been heard; then over about USUAL_S.
                let span = (t - u.first).min(USUAL_S).max(dt);
                let a = if span > 0.0 { dt / span } else { 1.0 };
                u.avg += a.min(1.0) * (s.rate - u.avg);
            }
        }
    }

    /// Whether site `s` is doing poorly by a rule's `below_pct` of its usual rate.
    pub fn poor(&self, s: &Site, below_pct: u32) -> bool {
        s.hz.is_none() || s.rate < DEAD || self.usual_of(s).is_some_and(|avg| s.rate < avg * below_pct as f64 / 100.0)
    }

    pub fn usual_of(&self, s: &Site) -> Option<f64> {
        self.usual.get(&s.key()).and_then(Usual::known)
    }

    /// Rule `rule`'s watch of site `s` at `t`: a change once what's seen has differed from what it
    /// last said for `for_s` seconds.
    pub fn watch(&mut self, rule: &str, s: &Site, below_pct: u32, for_s: u32, t: f64) -> Option<Change> {
        let poor = self.poor(s, below_pct);
        let usual = self.usual_of(s);
        let w = self.watches.entry((rule.to_string(), s.key())).or_insert(Watch { lost: false, differs: None, since: t });
        if poor == w.lost {
            w.differs = None;
            return None;
        }
        let from = *w.differs.get_or_insert(t);
        if t - from < for_s as f64 {
            return None;
        }
        let after = from - w.since;
        *w = Watch { lost: poor, differs: None, since: from };
        Some(if poor { Change::Lost { usual } } else { Change::Back { after, usual } })
    }

    /// Watches of rules no longer there are forgotten.
    pub fn keep_rules(&mut self, names: &[&str]) {
        self.watches.retain(|(r, _), _| names.contains(&r.as_str()));
    }
}

/// The time a status is taken at: the recorder's (`time`), while it moves on; while it stands
/// still, as it does while the radios send nothing (it's their samples' time), the last one's
/// plus the time since then here (`wall`). `clock` keeps the last status's time, the time taken
/// for it and the time here then.
pub fn status_time(clock: &mut Option<(f64, f64, f64)>, time: f64, wall: f64) -> f64 {
    let t = match *clock {
        Some((at, t0, wall0)) if time <= at => t0 + (wall - wall0).max(0.0),
        _ if time > 0.0 => time,
        _ => wall,
    };
    *clock = Some((time, t, wall));
    t
}

/// "57 min", "2 h 5 min", "40 s".
pub fn took(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min", s / 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// "857.6875 MHz".
pub fn mhz(hz: u64) -> String {
    let s = format!("{:.4}", hz as f64 / 1e6);
    format!("{} MHz", s.trim_end_matches('0').trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(rate: f64, hz: Option<u64>) -> Site {
        Site { system: "metro".into(), site: "north".into(), hz, rate }
    }

    /// A healthy site's rate for `secs`, every 3 s from `t0`; returns the time after.
    fn healthy(h: &mut Health, rate: f64, t0: f64, secs: f64) -> f64 {
        let mut t = t0;
        while t < t0 + secs {
            h.learn(&site(rate, Some(851_012_500)), t);
            t += 3.0;
        }
        t
    }

    #[test]
    fn a_usual_rate_is_learned_after_five_minutes() {
        let mut h = Health::default();
        let t = healthy(&mut h, 40.0, 0.0, 200.0);
        assert_eq!(h.usual_of(&site(40.0, Some(1))), None, "too soon");
        healthy(&mut h, 40.0, t, 200.0);
        assert!((h.usual_of(&site(40.0, Some(1))).unwrap() - 40.0).abs() < 0.01);
        // Poor by 60 % of it, not by 30 %.
        assert!(h.poor(&site(20.0, Some(1)), 60) && !h.poor(&site(20.0, Some(1)), 30));
        // Searching is poor at any share.
        assert!(h.poor(&site(0.0, None), 1));
    }

    #[test]
    fn poor_rates_arent_learned() {
        let mut h = Health::default();
        let t = healthy(&mut h, 130.0, 0.0, 600.0);
        // Two hours at 5 msg/s: still judged against 130.
        let t = healthy(&mut h, 5.0, t, 7200.0);
        assert!((h.usual_of(&site(5.0, Some(1))).unwrap() - 130.0).abs() < 0.01);
        // A small dip is learned from.
        healthy(&mut h, 120.0, t, 3600.0);
        assert!(h.usual_of(&site(0.0, Some(1))).unwrap() < 126.0);
    }

    #[test]
    fn lost_then_back_each_once_they_have_lasted() {
        let mut h = Health::default();
        let mut t = healthy(&mut h, 130.0, 0.0, 600.0);
        let mut changes = Vec::new();
        let mut step = |h: &mut Health, rate: f64, secs: f64, t: &mut f64| {
            let end = *t + secs;
            while *t < end {
                let s = site(rate, Some(857_687_500));
                h.learn(&s, *t);
                if let Some(c) = h.watch("ml", &s, 60, 60, *t) {
                    changes.push((*t, c));
                }
                *t += 3.0;
            }
        };
        // A 30 s dip: nothing.
        step(&mut h, 3.0, 30.0, &mut t);
        step(&mut h, 130.0, 30.0, &mut t);
        // Ten minutes at 3 msg/s: lost once, 60 s in.
        let start = t;
        step(&mut h, 3.0, 600.0, &mut t);
        // A minute and more back: back, after about ten minutes.
        step(&mut h, 128.0, 120.0, &mut t);
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(matches!(changes[0].1, Change::Lost { usual: Some(u) } if (u - 130.0).abs() < 0.5));
        assert!((changes[0].0 - start - 60.0).abs() <= 3.0);
        match changes[1].1 {
            Change::Back { after, .. } => assert!((after - 600.0).abs() <= 3.0, "{after}"),
            c => panic!("{c:?}"),
        }
    }

    #[test]
    fn decoding_nothing_from_the_start_is_lost() {
        let mut h = Health::default();
        let mut got = None;
        for i in 0..40 {
            let s = site(0.0, Some(858_487_500));
            h.learn(&s, i as f64 * 3.0);
            got = got.or(h.watch("any", &s, 60, 60, i as f64 * 3.0));
        }
        assert_eq!(got, Some(Change::Lost { usual: None }));
    }

    #[test]
    fn searching_from_the_start_is_lost() {
        let mut h = Health::default();
        let mut got = None;
        for i in 0..40 {
            let s = site(0.0, None);
            h.learn(&s, i as f64 * 3.0);
            got = got.or(h.watch("any", &s, 60, 60, i as f64 * 3.0));
        }
        assert_eq!(got, Some(Change::Lost { usual: None }));
    }

    #[test]
    fn a_status_time_standing_still_is_timed_here() {
        let mut clock = None;
        assert_eq!(status_time(&mut clock, 1000.0, 5000.0), 1000.0);
        assert_eq!(status_time(&mut clock, 1005.0, 5005.0), 1005.0, "the recorder's while it moves on");
        // Its radios stop: the same time, while 5 s pass here each.
        assert_eq!(status_time(&mut clock, 1005.0, 5010.0), 1010.0);
        assert_eq!(status_time(&mut clock, 1005.0, 5015.0), 1015.0);
        // Moving on again: the recorder's.
        assert_eq!(status_time(&mut clock, 1012.0, 5020.0), 1012.0);
        assert_eq!(status_time(&mut None, 0.0, 7.0), 7.0, "none given: here");
    }

    #[test]
    fn words() {
        assert_eq!((took(40.0), took(600.0), took(7500.0)), ("40 s".into(), "10 min".into(), "2 h 5 min".into()));
        assert_eq!((mhz(857_687_500), mhz(851_000_000)), ("857.6875 MHz".into(), "851 MHz".into()));
    }
}
