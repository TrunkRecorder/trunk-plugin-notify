//! Rules over what's heard: a notice (a signal, a tone pattern, an
//! emergency, a call, a first, a page) fires each enabled rule whose conditions all
//! hold and that hasn't fired for the same thing within its cooldown.

use std::collections::HashMap;

use serde_json::Value;
use trunk_recorder_plugin::filter::talkgroup_matches;

use crate::payload::Notification;
use crate::settings::{tolerance, Encryption, Event, Pattern, Rule, ToneSpec};

/// Something heard, as rules see it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notice {
    pub event: Option<Event>,
    pub system: String,
    pub site: String,
    pub talkgroup: Option<u32>,
    pub alpha_tag: String,
    pub unit: Option<u32>,
    pub unit_tag: String,
    /// Signals: their ids (without the system).
    pub signals: Vec<String>,
    /// Tones and signals: the pattern (`two_tone`, …), its tones (Hz), its
    /// digits (KNOX ones: `knox`) or Morse text, and whether a tone
    /// frame named it (else it was measured in the audio).
    pub pattern: String,
    pub tones: Vec<f64>,
    pub digits: String,
    pub knox: bool,
    pub frame: bool,
    pub text: String,
    pub call_num: Option<u64>,
    /// Calls: whether it's encrypted (as far as is known when it begins).
    pub encrypted: Option<bool>,
    /// Pages: the pager it's for (POCSAG's RIC, FLEX's capcode), and its message (empty: tone only).
    pub capcode: Option<u64>,
    pub message: String,
    /// Unix s.
    pub time: f64,
    pub detail: Value,
}

/// `v` is in the allow list (an empty one: anything) and not in the deny list:
/// numbers, ranges (`1000-1099`) and patterns (`507*`). Deny wins.
fn listed(allow: &[String], deny: &[String], v: Option<u32>) -> bool {
    let named = |list: &[String]| v.is_some_and(|v| list.iter().any(|e| talkgroup_matches(e, v)));
    (allow.is_empty() || named(allow)) && !named(deny)
}

/// A rule's signal (`system:ID`, or a bare `ID` for any system's) is one heard on `system`.
fn signal_is(want: &str, system: &str, heard: &str) -> bool {
    match want.split_once(':') {
        Some((s, id)) => s.eq_ignore_ascii_case(system) && id == heard,
        None => want == heard,
    }
}

/// What was heard is tone `t`: its pattern, and its tones each within tolerance (digits and Morse: the same).
pub fn tone_is(t: &ToneSpec, n: &Notice) -> bool {
    // (KNOX digits are the pattern `digits` with `knox`, as the recorder has them; `knox` is the same.)
    let knox = t.knox || t.pattern == Pattern::Knox;
    if t.pattern.name() != n.pattern && t.pattern.name() != n.kind() {
        return false;
    }
    match t.pattern {
        Pattern::Digits | Pattern::Knox => knox == n.knox && t.digits == n.digits,
        Pattern::Morse => t.digits.eq_ignore_ascii_case(&n.digits),
        _ => {
            let tol = |f: f64| tolerance(f, n.frame) + f * t.extra_tolerance_pct / 100.0;
            t.tones_hz.len() == n.tones.len() && t.tones_hz.iter().zip(&n.tones).all(|(&want, &got)| (want - got).abs() <= tol(want))
        }
    }
}

impl Notice {
    /// Its kind of tone: its pattern, with digit strings told apart by their keypad (`digits` is DTMF, `knox` KNOX).
    pub fn kind(&self) -> &str {
        if self.pattern == "digits" && self.knox {
            "knox"
        } else {
            &self.pattern
        }
    }

    /// `system:ID` for each of its signals.
    pub fn signal_names(&self) -> Vec<String> {
        self.signals.iter().map(|s| format!("{}:{s}", self.system)).collect()
    }
}

/// Whether `n` is what rule `r` asks for.
pub fn matches(r: &Rule, n: &Notice) -> bool {
    r.enabled
        && n.event == Some(r.event)
        && (r.systems.is_empty() || r.systems.iter().any(|s| s.eq_ignore_ascii_case(&n.system)))
        && (r.sites.is_empty() || r.sites.iter().any(|s| s.eq_ignore_ascii_case(&n.site)))
        && listed(&r.talkgroups, &r.exclude_talkgroups, n.talkgroup)
        && listed(&r.units, &r.exclude_units, n.unit)
        && (r.signals.is_empty() || n.signals.iter().any(|h| r.signals.iter().any(|w| signal_is(w, &n.system, h))))
        && (r.patterns.is_empty() || r.patterns.iter().any(|p| p.name() == n.kind()))
        && (r.tones.is_empty() || n.event != Some(Event::Tone) || r.tones.iter().any(|t| tone_is(t, n)))
        && (n.event != Some(Event::Page) || page_is(r, n))
        && match r.encrypted {
            Encryption::Either => true,
            Encryption::Encrypted => n.encrypted == Some(true),
            Encryption::Clear => n.encrypted == Some(false),
        }
}

/// A page is one rule `r` asks for: its capcode listed, and one of its words in the message.
/// (Lists are of 32-bit numbers, as talkgroups': a capcode past them is in no list.)
fn page_is(r: &Rule, n: &Notice) -> bool {
    let words = |w: &String| !w.trim().is_empty() && n.message.to_lowercase().contains(&w.trim().to_lowercase());
    listed(&r.capcodes, &r.exclude_capcodes, n.capcode.and_then(|c| u32::try_from(c).ok()))
        && (r.words.iter().all(|w| w.trim().is_empty()) || r.words.iter().any(words))
}

/// The rules' state: when each last fired, for what.
#[derive(Default)]
pub struct Notifier {
    next_id: u64,
    fired: HashMap<String, f64>,
}

impl Notifier {
    pub fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The rules `n` fires (each at most once in its cooldown for the same
    /// thing), as notifications, with each rule's place in `rules`.
    pub fn notice(&mut self, rules: &[Rule], n: &Notice) -> Vec<(usize, Notification)> {
        let mut out = Vec::new();
        for (i, r) in rules.iter().enumerate().filter(|(_, r)| matches(r, n)) {
            // (A control channel's is its site's: each site is lost and back on its own.)
            let site = if n.event == Some(Event::ControlChannel) { n.site.as_str() } else { "" };
            let what = format!("{}|{}|{site}|{:?}|{}|{}|{:?}|{}", r.name, n.system, n.talkgroup, n.signals.join(","), n.pattern, n.capcode, n.message);
            if self.fired.get(&what).is_some_and(|&t| n.time - t < r.cooldown_s as f64) {
                continue;
            }
            self.fired.insert(what, n.time);
            out.push((i, notification(self.next_id(), r, n)));
        }
        // (What's past every cooldown is forgotten.)
        if self.fired.len() > 1000 {
            let longest = rules.iter().map(|r| r.cooldown_s).max().unwrap_or(0) as f64;
            self.fired.retain(|_, &mut t| n.time - t < longest);
        }
        out
    }
}

/// A rule's template filled in from what was heard (plain words, no escaping).
fn fill(template: &str, r: &Rule, n: &Notice) -> String {
    let opt = |v: Option<u32>| v.map_or(String::new(), |v| v.to_string());
    [
        ("{text}", n.text.clone()),
        ("{rule}", r.name.clone()),
        ("{event}", n.event.map_or("", Event::name).to_string()),
        ("{system}", n.system.clone()),
        ("{site}", n.site.clone()),
        ("{talkgroup}", opt(n.talkgroup)),
        ("{alpha_tag}", n.alpha_tag.clone()),
        ("{unit}", opt(n.unit)),
        ("{unit_tag}", n.unit_tag.clone()),
        ("{signals}", n.signal_names().join(", ")),
        ("{capcode}", n.capcode.map_or(String::new(), |c| c.to_string())),
        ("{message}", n.message.clone()),
    ]
    .iter()
    .fold(template.to_string(), |s, (k, v)| s.replace(k, v))
}

fn notification(id: u64, r: &Rule, n: &Notice) -> Notification {
    Notification {
        id,
        rule: r.name.clone(),
        event: n.event.map_or("", Event::name).to_string(),
        title: if r.title.trim().is_empty() { r.name.clone() } else { fill(&r.title, r, n) },
        short_name: n.system.clone(),
        site: n.site.clone(),
        talkgroup: n.talkgroup,
        alpha_tag: n.alpha_tag.clone(),
        unit: n.unit,
        unit_tag: n.unit_tag.clone(),
        signals: n.signal_names(),
        text: if r.message.trim().is_empty() { n.text.clone() } else { fill(&r.message, r, n) },
        call_num: n.call_num,
        url: String::new(),
        subsequent_url: String::new(),
        time: n.time,
        detail: n.detail.clone(),
        severity: crate::payload::severity(n.event.map_or("", Event::name)).into(),
        system_name: String::new(),
        follows: String::new(),
        capcode: n.capcode,
        message: n.message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rule(v: Value) -> Rule {
        serde_json::from_value(v).unwrap()
    }

    fn heard(system: &str, tg: u32, signals: &[&str], t: f64) -> Notice {
        Notice {
            event: Some(Event::Signal),
            system: system.into(),
            talkgroup: Some(tg),
            signals: signals.iter().map(|s| s.to_string()).collect(),
            pattern: "two_tone".into(),
            text: "page".into(),
            time: t,
            ..Default::default()
        }
    }

    #[test]
    fn rules_narrow_by_each_condition() {
        let r = rule(json!({ "name": "csp", "systems": ["CLMRN"], "talkgroups": ["401"], "signals": ["CLMRN:CSP_FIRE"], "to": ["hook"] }));
        assert!(matches(&r, &heard("CLMRN", 401, &["CSP_FIRE"], 0.0)));
        assert!(matches(&r, &heard("clmrn", 401, &["OTHER", "CSP_FIRE"], 0.0)), "the system's case; any of its signals");
        assert!(!matches(&r, &heard("wood", 401, &["CSP_FIRE"], 0.0)));
        assert!(!matches(&r, &heard("CLMRN", 402, &["CSP_FIRE"], 0.0)));
        assert!(!matches(&r, &heard("CLMRN", 401, &["OTHER"], 0.0)));
        // A signal named without its system: any system's.
        assert!(matches(&rule(json!({ "name": "any", "signals": ["CSP_FIRE"] })), &heard("wood", 1, &["CSP_FIRE"], 0.0)));
        // Empty conditions: any.
        assert!(matches(&rule(json!({ "name": "wood", "systems": ["wood"] })), &heard("wood", 3, &["SIREN_SIGNAL_1"], 0.0)));
        assert!(!matches(&rule(json!({ "name": "x", "enabled": false })), &heard("wood", 3, &["S"], 0.0)));
        // Another event.
        let em = rule(json!({ "name": "em", "event": "emergency", "units": ["1670000-1679999"] }));
        let alarm = Notice { event: Some(Event::Emergency), system: "wood".into(), unit: Some(1675303), ..Default::default() };
        assert!(matches(&em, &alarm) && !matches(&em, &Notice { unit: Some(42), ..alarm.clone() }));
        // Patterns.
        let pages = rule(json!({ "name": "p", "event": "tone", "patterns": ["two_tone", "hi_low"] }));
        let tone = Notice { event: Some(Event::Tone), pattern: "hi_low".into(), ..Default::default() };
        assert!(matches(&pages, &tone) && !matches(&pages, &Notice { pattern: "morse".into(), ..tone.clone() }));
    }

    #[test]
    fn exclude_lists_win() {
        // Every talkgroup but one noisy channel.
        let em = rule(json!({ "name": "em", "event": "emergency", "excludeTalkgroups": ["29008"] }));
        let alarm =
            |tg: u32, unit: u32| Notice { event: Some(Event::Emergency), system: "x".into(), talkgroup: Some(tg), unit: Some(unit), ..Default::default() };
        assert!(matches(&em, &alarm(29007, 1)) && matches(&em, &alarm(65535, 1)));
        assert!(!matches(&em, &alarm(29008, 1)));
        // An alarm on no talkgroup isn't excluded.
        assert!(matches(&em, &Notice { talkgroup: None, ..alarm(0, 1) }));
        // Both lists: exclude wins; ranges and patterns too.
        let r = rule(
            json!({ "name": "r", "event": "emergency", "talkgroups": ["29000-29999"], "excludeTalkgroups": ["2900?"], "excludeUnits": ["1670000-1679999"] }),
        );
        assert!(matches(&r, &alarm(29010, 1)));
        assert!(!matches(&r, &alarm(29005, 1)), "allowed and excluded");
        assert!(!matches(&r, &alarm(28000, 1)), "not allowed");
        assert!(!matches(&r, &alarm(29010, 1675303)), "an excluded radio");
    }

    #[test]
    fn tones_typed_in() {
        // QC2 313.0 / 1642.0, never heard: the audio measures it near, a Phase 2 tone frame on its grid.
        let r = rule(json!({ "name": "rare", "event": "tone", "tones": [{ "pattern": "two_tone", "tonesHz": [313.0, 1642.0] }] }));
        let page =
            |tones: [f64; 2], frame: bool| Notice { event: Some(Event::Tone), pattern: "two_tone".into(), tones: tones.to_vec(), frame, ..Default::default() };
        assert!(matches(&r, &page([314.5, 1650.0], false)));
        assert!(!matches(&r, &page([330.0, 1642.0], false)), "A 5 % off");
        assert!(matches(&r, &page([312.5, 1656.25], true)), "a tone frame's 31.25 Hz steps");
        assert!(!matches(&r, &page([1642.0, 313.0], false)), "B then A");
        // Digits, exactly; KNOX only when it says.
        let keys = rule(json!({ "name": "siren", "event": "tone", "tones": [{ "pattern": "digits", "digits": "072864" }] }));
        let digits = |d: &str| Notice {
            event: Some(Event::Tone),
            pattern: "digits".into(),
            knox: d.starts_with('K'),
            digits: d.trim_start_matches('K').into(),
            ..Default::default()
        };
        assert!(matches(&keys, &digits("072864")) && !matches(&keys, &digits("K072864")));
        let knox = rule(json!({ "name": "siren", "event": "tone", "tones": [{ "pattern": "digits", "digits": "072864", "knox": true }] }));
        assert!(matches(&knox, &digits("K072864")) && !matches(&knox, &digits("072864")));
        // A little further, when it says.
        let wide = rule(json!({ "name": "rare", "event": "tone", "tones": [{ "pattern": "two_tone", "tonesHz": [313.0, 1642.0], "extraTolerancePct": 5 }] }));
        assert!(matches(&wide, &page([330.0, 1642.0], false)), "within 1.5 % + 5 %");
        // DTMF and KNOX are kinds apart.
        let knox_only = rule(json!({ "name": "k", "event": "tone", "patterns": ["knox"] }));
        assert!(matches(&knox_only, &digits("K072864")) && !matches(&knox_only, &digits("072864")));
        let dtmf_only = rule(json!({ "name": "d", "event": "tone", "patterns": ["digits"] }));
        assert!(matches(&dtmf_only, &digits("072864")) && !matches(&dtmf_only, &digits("K072864")));
        // None typed in: any tone.
        assert!(matches(&rule(json!({ "name": "any", "event": "tone" })), &page([1.0, 2.0], false)));
    }

    #[test]
    fn a_rule_fires_once_in_its_cooldown() {
        let rules = [rule(json!({ "name": "csp", "signals": ["CSP_FIRE"], "cooldownS": 60, "to": ["hook"] }))];
        let mut n = Notifier::default();
        let fired = n.notice(&rules, &heard("CLMRN", 401, &["CSP_FIRE"], 100.0));
        assert_eq!(fired.len(), 1);
        assert_eq!((fired[0].0, fired[0].1.rule.as_str(), fired[0].1.id), (0, "csp", 1));
        assert!(n.notice(&rules, &heard("CLMRN", 401, &["CSP_FIRE"], 130.0)).is_empty(), "within the cooldown");
        assert_eq!(n.notice(&rules, &heard("CLMRN", 402, &["CSP_FIRE"], 130.0)).len(), 1, "another talkgroup is another thing");
        assert_eq!(n.notice(&rules, &heard("CLMRN", 401, &["CSP_FIRE"], 161.0)).len(), 1, "after it");
    }

    #[test]
    fn pages_by_capcode_and_words() {
        let page = |capcode: u64, message: &str, t: f64| Notice {
            event: Some(Event::Page),
            system: "paging".into(),
            capcode: Some(capcode),
            message: message.into(),
            time: t,
            ..Default::default()
        };
        let r = rule(json!({ "name": "Station 4", "event": "page", "capcodes": ["1234567", "1300000-1300099"], "excludeCapcodes": ["1300050"] }));
        assert!(matches(&r, &page(1234567, "", 0.0)) && matches(&r, &page(1300010, "", 0.0)));
        assert!(!matches(&r, &page(1300050, "", 0.0)), "excluded");
        assert!(!matches(&r, &page(42, "", 0.0)));
        assert!(!matches(&r, &Notice { event: Some(Event::Signal), ..page(1234567, "", 0.0) }), "not a page");
        // Words: any of them, any case; none: any message, tone-only pages too.
        let fire = rule(json!({ "name": "Fire", "event": "page", "words": ["STRUCTURE FIRE", "smoke"] }));
        assert!(matches(&fire, &page(1, "Structure fire 12 Main St", 0.0)) && matches(&fire, &page(2, "SMOKE INVESTIGATION", 0.0)));
        assert!(!matches(&fire, &page(1, "MEDICAL", 0.0)) && !matches(&fire, &page(1, "", 0.0)));
        assert!(matches(&rule(json!({ "name": "any", "event": "page" })), &page(1, "", 0.0)));
        // A capcode past 32 bits is in no list.
        assert!(!matches(&r, &page(5_000_000_000, "", 0.0)));
        assert!(matches(&rule(json!({ "name": "x", "event": "page", "excludeCapcodes": ["1"] })), &page(5_000_000_000, "", 0.0)));
        // Once for the same capcode and message in the cooldown: a page sent twice is told once.
        let rules = [rule(json!({ "name": "all", "event": "page", "message": "{capcode}: {message}" }))];
        let mut n = Notifier::default();
        let first = n.notice(&rules, &page(1234567, "MVA I-95", 100.0));
        assert_eq!((first.len(), first[0].1.text.as_str(), first[0].1.capcode), (1, "1234567: MVA I-95", Some(1234567)));
        assert!(n.notice(&rules, &page(1234567, "MVA I-95", 110.0)).is_empty());
        assert_eq!(n.notice(&rules, &page(1234567, "CANCEL", 110.0)).len(), 1, "another message");
        assert_eq!(n.notice(&rules, &page(7654321, "MVA I-95", 110.0)).len(), 1, "another pager");
    }

    #[test]
    fn titles_messages_and_encryption() {
        let r = rule(json!({ "name": "Fire", "event": "signal", "title": "LOCALTOWN FIRE PAGE", "message": "{signals} on {alpha_tag}: {text}" }));
        let mut n = Notifier::default();
        let heard = Notice { alpha_tag: "Fire Dispatch".into(), text: "two-tone 467.1 → 1032.3 Hz".into(), ..heard("wood", 1, &["FD_PAGE"], 0.0) };
        let (_, f) = n.notice(&[r], &heard).remove(0);
        assert_eq!(
            (f.title.as_str(), f.text.as_str(), f.rule.as_str()),
            ("LOCALTOWN FIRE PAGE", "wood:FD_PAGE on Fire Dispatch: two-tone 467.1 → 1032.3 Hz", "Fire")
        );
        assert_eq!(f.signals, ["wood:FD_PAGE"]);
        // Clear calls only.
        let clear = rule(json!({ "name": "c", "event": "call", "encrypted": "clear" }));
        let call = Notice { event: Some(Event::Call), encrypted: Some(false), ..Default::default() };
        assert!(matches(&clear, &call) && !matches(&clear, &Notice { encrypted: Some(true), ..call.clone() }));
    }
}
