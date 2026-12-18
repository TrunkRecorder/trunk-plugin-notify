//! Notifications — a Trunk Recorder Pro plugin: rules over what the recorder
//! hears (a system's signals, tone patterns, emergencies, calls, new
//! talkgroups and radios, pages the Pager plugin decodes), and where word of it goes: webhooks (JSON,
//! Discord, Slack, ntfy) and commands, with a call's recording to follow.

mod deliver;
mod health;
mod payload;
mod rules;
mod seen;
mod settings;
mod transmissions;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use trunk_recorder_plugin::{
    protocol::Page, Action, CallInfo, ConcludedCall, Contribution, Host, Manifest, NoConfig, Outcome, Plugin, Product, ProductData, Reply, Setup, Status,
    TonePatternEvent, Topic, UnitEvent, UnitWhat,
};

use health::{Change, Health};
use payload::Notification;
use rules::{Notice, Notifier};
use seen::Seen;
use settings::{Destination, Event, Rule, Settings, When};
use transmissions::{dispatch_audio_ms, Subsequent, Transmissions};

/// A follow-up waits this long for its call to end.
const FOLLOW_UP_WAIT: Duration = Duration::from_secs(3600);
/// Once its call has ended, this long for it to be saved (a call too short to keep never is).
const SAVE_WAIT: Duration = Duration::from_secs(60);
/// After the tone call ends, how long to wait for the next call to start.
const NEXT_CALL_WAIT: Duration = Duration::from_secs(60);
/// Audio past this size isn't attached (Discord takes 10 MB without boosts).
const MAX_ATTACH: usize = 8 << 20;
/// What's been heard is saved this often (and at shutdown).
const SAVE_EVERY: Duration = Duration::from_secs(300);

pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

/// A notification to send when its call ends (with its recording, `recording`), to its rule's
/// destinations as they were when it fired (the rules may change before the call ends).
struct FollowUp {
    n: Notification,
    to: Vec<String>,
    recording: bool,
    subsequent_threshold: Option<f64>,
    since: Instant,
    /// When its call ended (it's then waiting for the call to be saved).
    ended: Option<Instant>,
}

/// A saved call, as follow-ups tell of it.
struct Saved {
    path: String,
    call_num: u64,
    secs: f64,
    dispatch_secs: f64,
    has_audio: bool,
    url: String,
    audio: Option<deliver::Audio>,
}

/// A recorded tone call whose notification is waiting for the next transmission.
struct Dispatch {
    n: Notification,
    to: Vec<String>,
    audio: Option<deliver::Audio>,
    base: String,
    initial_secs: f64,
    next_call_by: Instant,
}

struct Notify {
    host: Host,
    settings: Settings,
    notifier: Notifier,
    sender: deliver::Sender,
    seen: Seen,
    saved: Instant,
    follow_ups: Vec<FollowUp>,
    dispatches: Vec<Dispatch>,
    transmissions: Transmissions,
    data_dir: PathBuf,
    health: Health,
    /// The last status: its time, the time taken for it, and the time here then.
    status_clock: Option<(f64, f64, f64)>,
    /// What people call each system, by short name (`system_name`).
    system_names: HashMap<String, String>,
}

impl Plugin for Notify {
    type Config = Settings;
    type SystemConfig = NoConfig;

    fn manifest() -> Manifest {
        Manifest {
            name: "Notifications".into(),
            subscribe: vec![
                Topic::TonePattern,
                Topic::CallStart,
                Topic::CallEnd,
                Topic::Unit,
                Topic::CallConcluded,
                Topic::Status,
                Topic::Product(Some(trunk_recorder_plugin::Page::KIND.into())),
            ],
            page: Some(Page { title: "Notifications".into() }),
            live_settings: true,
            contribute: vec![Contribution {
                on: "signal".into(),
                label: "Notify".into(),
                hint: "Add a notification rule for this signal".into(),
                append: "rules".into(),
                item: json!({ "name": "{name}", "event": "signal", "signals": ["{signal}"] }),
            }],
            ..trunk_recorder_plugin::manifest!()
        }
    }

    fn start(host: Host, setup: Setup<Settings, NoConfig>) -> Result<Self, String> {
        let system_names = system_names(&setup);
        let settings = setup.config;
        host.info(summary(&settings, Some(&host)));
        let sender = deliver::Sender::start(host.clone());
        let seen = Seen::load(&setup.data_dir);
        Ok(Notify {
            host,
            settings,
            notifier: Notifier::default(),
            sender,
            seen,
            saved: Instant::now(),
            follow_ups: Vec::new(),
            dispatches: Vec::new(),
            transmissions: Transmissions::default(),
            data_dir: setup.data_dir,
            health: Health::default(),
            status_clock: None,
            system_names,
        })
    }

    fn tone_pattern(&mut self, e: TonePatternEvent) {
        self.overdue();
        let p = &e.pattern;
        let on = on_tg(e.talkgroup, &e.alpha_tag);
        let n = Notice {
            event: Some(Event::Tone),
            system: e.short_name.clone(),
            site: e.site.clone(),
            talkgroup: Some(e.talkgroup),
            alpha_tag: e.alpha_tag.clone(),
            unit: (p.src > 0).then_some(p.src as u32),
            unit_tag: e.src_tag.clone(),
            pattern: p.pattern.name().into(),
            tones: p.tones.clone(),
            digits: p.digits.clone(),
            knox: p.knox,
            frame: p.origin == "frame",
            text: format!("{} {on}", p.text),
            call_num: Some(e.call_num),
            time: e.time,
            detail: serde_json::to_value(&e).unwrap_or_default(),
            ..Default::default()
        };
        if !p.signals.is_empty() {
            let named = p.signals.iter().map(|s| format!("{}:{s}", e.short_name)).collect::<Vec<_>>().join(", ");
            self.fire(Notice { event: Some(Event::Signal), signals: p.signals.clone(), text: format!("{named} {on}"), ..n.clone() });
        }
        self.fire(n);
    }

    fn call_start(&mut self, c: CallInfo) {
        if self.watches_transmissions() {
            self.transmissions.started(&c, Instant::now());
        }
        self.overdue();
        let unit = c.sources.last().map(|s| s.unit).or(c.units.last().copied()).filter(|&u| u != 0);
        let tag_of = |u: u32| c.sources.iter().find(|s| s.unit == u).map_or(String::new(), |s| s.tag.clone());
        let unit_tag = unit.map_or(String::new(), tag_of);
        let who = unit.map_or(String::new(), |u| format!(", unit {}", named(u, &unit_tag)));
        let n = Notice {
            event: Some(Event::Call),
            system: c.short_name.clone(),
            site: c.site.clone(),
            talkgroup: Some(c.talkgroup),
            alpha_tag: c.talkgroup_tag.clone(),
            unit,
            unit_tag,
            text: format!("Call {}{who}", on_tg(c.talkgroup, &c.talkgroup_tag)),
            call_num: Some(c.id as u64),
            encrypted: Some(c.encrypted),
            time: c.start_time,
            detail: json!({ "freq": c.freq_hz, "encrypted": c.encrypted, "recording": c.recording }),
            ..Default::default()
        };
        if c.emergency {
            self.fire(Notice { event: Some(Event::Emergency), text: format!("Emergency: {}", n.text), ..n.clone() });
        }
        // First heard: the talkgroup, and each radio on it.
        let units: Vec<u32> = c.sources.iter().map(|s| s.unit).chain(c.units.iter().copied()).collect();
        let firsts = self.seen.heard(&c.short_name, c.talkgroup, &units, now());
        if firsts.talkgroup {
            let alpha = if c.talkgroup_tag.is_empty() { String::new() } else { format!(" {}", c.talkgroup_tag) };
            self.fire(Notice {
                event: Some(Event::NewTalkgroup),
                unit: None,
                unit_tag: String::new(),
                text: format!("New talkgroup: {}{alpha}", c.talkgroup),
                ..n.clone()
            });
        }
        for u in firsts.units {
            let tag = tag_of(u);
            let text = format!("New radio: {} {}", named(u, &tag), on_tg(c.talkgroup, &c.talkgroup_tag));
            self.fire(Notice { event: Some(Event::NewRadio), unit: Some(u), unit_tag: tag, text, ..n.clone() });
        }
        self.fire(n);
        if self.saved.elapsed() > SAVE_EVERY {
            self.save();
        }
    }

    fn unit(&mut self, u: UnitEvent) {
        self.overdue();
        if u.what != UnitWhat::EmergencyAlarm || u.unit == 0 {
            return;
        }
        let alpha = u.alpha_tag.clone();
        self.fire(Notice {
            event: Some(Event::Emergency),
            system: u.short_name.clone(),
            site: u.site.clone(),
            talkgroup: u.talkgroup,
            alpha_tag: alpha.clone(),
            unit: Some(u.unit),
            unit_tag: u.tag.clone(),
            text: format!("Emergency alarm: unit {}{}", named(u.unit, &u.tag), u.talkgroup.map_or(String::new(), |tg| format!(" {}", on_tg(tg, &alpha)))),
            time: u.time,
            detail: json!({ "kind": u.what.key() }),
            ..Default::default()
        });
    }

    fn call_end(&mut self, c: CallInfo) {
        let at = Instant::now();
        if self.watches_transmissions() {
            self.transmissions.ended(&c, at);
        }
        self.overdue();
        let now = now();
        // The follow-ups about this call: its system and talkgroup, a moment it was on.
        let ours = |f: &FollowUp| {
            f.ended.is_none()
                && f.n.short_name == c.short_name
                && f.n.talkgroup == Some(c.talkgroup)
                && if f.subsequent_threshold.is_some() {
                    f.n.call_num == Some(u64::from(c.id))
                } else {
                    f.n.time >= c.start_time - 2.0 && f.n.time <= now + 2.0
                }
        };
        if c.recording {
            // Saved, they go with it (call_concluded); not, after a while (overdue).
            for f in self.follow_ups.iter_mut().filter(|f| ours(f)) {
                f.ended = Some(at);
            }
        } else {
            // Not recorded: there'll be no recording to wait for.
            let (due, keep) = std::mem::take(&mut self.follow_ups).into_iter().partition(ours);
            self.follow_ups = keep;
            self.after_call(due, None);
        }
    }

    fn call_concluded(&mut self, c: ConcludedCall) {
        self.overdue();
        if self.watches_transmissions() {
            self.transmissions.saved(&c);
        }
        let r = &c.call;
        // The follow-ups about this call: its system and talkgroup, a moment it was on.
        let ours = |f: &FollowUp| {
            f.n.short_name == r.short_name
                && f.n.talkgroup == Some(r.talkgroup)
                && if f.subsequent_threshold.is_some() {
                    f.n.call_num == Some(r.call_num)
                } else {
                    f.n.time >= r.start_time as f64 - 2.0 && f.n.time <= r.stop_time as f64 + 2.0
                }
        };
        let (due, keep): (Vec<FollowUp>, Vec<FollowUp>) = std::mem::take(&mut self.follow_ups).into_iter().partition(ours);
        self.follow_ups = keep;
        if due.is_empty() {
            self.finish_dispatches(Instant::now());
            self.host.call_result(&c.path, Outcome::Skipped, "", "");
            return;
        }
        let recording = due.iter().any(|f| f.recording);
        // Decrypted voice goes no further than the recorder was let send it: no audio, no link.
        let (bytes, ext) = match c.files.m4a.as_ref().and_then(|p| std::fs::read(p).ok()) {
            Some(b) => (b, "m4a"),
            None => (std::fs::read(&c.files.wav).unwrap_or_default(), "wav"),
        };
        let name = format!("{}.{ext}", c.path.rsplit('/').next().unwrap_or("call"));
        let has_audio = !bytes.is_empty();
        let audio = (recording && !r.decrypted && has_audio && bytes.len() <= MAX_ATTACH).then(|| Arc::new((bytes, name)));
        let base = self.recording_base();
        let url = if base.is_empty() || r.decrypted { String::new() } else { format!("{base}/calls/{}.{ext}", c.path) };
        let saved = Saved {
            path: c.path.clone(),
            call_num: r.call_num,
            secs: r.audio_ms() as f64 / 1000.0,
            dispatch_secs: dispatch_audio_ms(r) as f64 / 1000.0,
            has_audio,
            url,
            audio,
        };
        self.after_call(due, Some(saved));
        self.finish_dispatches(Instant::now());
        self.host.call_result(&c.path, Outcome::Ok, if recording { "recording sent" } else { "sent" }, "");
    }

    // A page the Pager plugin decoded, once its call is over and saved (the recorder holds what's made
    // of a running call till then): told at once, its call being done.
    fn product(&mut self, p: Product) {
        self.overdue();
        let ProductData::Page(page) = &p.data else { return };
        let call = p.call.clone().unwrap_or_default();
        let said = if page.text.is_empty() { "(tone only)".to_string() } else { page.text.clone() };
        let mut detail = serde_json::to_value(page).unwrap_or_default();
        detail["freq"] = json!(call.freq_hz);
        detail["path"] = json!(call.path);
        detail["transmission_id"] = json!(p.transmission_id);
        self.fire(Notice {
            event: Some(Event::Page),
            system: call.short_name.clone(),
            talkgroup: (call.talkgroup != 0).then_some(call.talkgroup),
            alpha_tag: call.talkgroup_tag.clone(),
            capcode: Some(page.address),
            message: page.text.clone(),
            text: format!("Page {}: {said}", page.address),
            time: p.time,
            detail,
            ..Default::default()
        });
    }

    // Every few seconds: each site's control channel, watched by the rules for it.
    fn status(&mut self, st: Status) {
        self.overdue();
        // The recorder's time, while it moves on. It stands still while its radios send nothing (it's
        // their samples' time): then the time here, so a site lost that way is still timed.
        let t = health::status_time(&mut self.status_clock, st.time, now());
        let sites: Vec<health::Site> = st
            .systems
            .iter()
            .map(|s| health::Site {
                system: s.scope.short_name.clone(),
                site: if s.scope.site_name.is_empty() { s.scope.short_name.clone() } else { s.scope.site_name.clone() },
                hz: s.scope.control_channel_hz,
                rate: s.decode_rate,
            })
            .collect();
        for s in &sites {
            self.health.learn(s, t);
        }
        let rules: Vec<Rule> = self.settings.rules.iter().filter(|r| r.enabled && r.event == Event::ControlChannel).cloned().collect();
        self.health.keep_rules(&rules.iter().map(|r| r.name.as_str()).collect::<Vec<_>>());
        for r in &rules {
            for s in &sites {
                let Some(change) = self.health.watch(&r.name, s, r.below_pct, r.for_s, t) else { continue };
                if matches!(change, Change::Back { .. }) && !r.say_back {
                    continue;
                }
                let n = site_notice(s, change, t);
                for (_, note) in self.notifier.notice(std::slice::from_ref(r), &n) {
                    self.tell(note, &r.to, None);
                }
            }
        }
    }

    fn action(&mut self, a: Action, reply: Reply) {
        let recording = match a.action.as_str() {
            "test" => false,
            "test_recording" => true,
            other => return reply.fail(format!("No action {other}")),
        };
        let dest: Destination = match serde_json::from_value(a.value) {
            Ok(d) => d,
            Err(e) => return reply.fail(format!("Not a destination: {e}")),
        };
        // (The recorder's messages keep coming meanwhile.)
        std::thread::spawn(move || match deliver::test(&dest, recording) {
            Ok(()) => reply.ok("Sent"),
            Err(e) => reply.fail(e),
        });
    }

    // Edited on its page: taken as they come (rules' cooldowns, follow-ups and what's been heard carry on).
    fn settings(&mut self, setup: Setup<Settings, NoConfig>) -> Result<(), String> {
        // (No warnings here: a name half typed in the form would be one.)
        self.host.debug(summary(&setup.config, None));
        self.system_names = system_names(&setup);
        self.settings = setup.config;
        Ok(())
    }

    fn shutdown(&mut self, _grace: Duration) {
        self.save();
    }
}

impl Notify {
    /// Every rule `n` fires, told.
    fn fire(&mut self, n: Notice) {
        if !self.settings.rules.iter().any(|r| r.enabled && Some(r.event) == n.event) {
            return;
        }
        for (i, mut note) in self.notifier.notice(&self.settings.rules, &n) {
            let rule = &self.settings.rules[i];
            note.system_name = self.system_names.get(&note.short_name).cloned().unwrap_or_default();
            // (On no call, as a radio's alarm: there's no end to wait for.)
            let on_call = note.call_num.is_some();
            let (now, at_end) = match rule.send {
                When::Heard => (true, false),
                When::CallEnd => (!on_call, on_call),
                When::Both => (true, on_call),
            };
            if at_end {
                self.follow_ups.push(FollowUp {
                    n: note.clone(),
                    to: rule.to.clone(),
                    recording: rule.recording,
                    subsequent_threshold: rule.subsequent_threshold().filter(|_| !self.recording_base().is_empty()),
                    since: Instant::now(),
                    ended: None,
                });
            }
            if now {
                let to = rule.to.clone();
                self.tell(note, &to, None);
            }
        }
    }

    /// Follow-ups whose call ended a while ago and wasn't saved (or whose end was never heard): sent
    /// as they are.
    fn overdue(&mut self) {
        self.finish_dispatches(Instant::now());
        let late = |f: &FollowUp| f.ended.is_some_and(|t| t.elapsed() > SAVE_WAIT) || f.since.elapsed() > FOLLOW_UP_WAIT;
        if self.follow_ups.iter().any(late) {
            let (due, keep) = std::mem::take(&mut self.follow_ups).into_iter().partition(late);
            self.follow_ups = keep;
            self.after_call(due, None);
        }
    }

    /// Follow-ups whose call is over: each rule's once, however many of its notifications asked (a
    /// page and its warble), with the call as saved (its recording, when asked), or not.
    fn after_call(&mut self, due: Vec<FollowUp>, saved: Option<Saved>) {
        let mut sent: Vec<String> = Vec::new();
        for f in due {
            if sent.contains(&f.n.rule) {
                continue;
            }
            sent.push(f.n.rule.clone());
            let mut n = f.n;
            n.id = self.notifier.next_id();
            let audio = match &saved {
                Some(s) if f.recording => {
                    n.follows = std::mem::replace(&mut n.event, "recording".into());
                    n.url = s.url.clone();
                    s.audio.clone()
                }
                Some(s) => {
                    n.text = format!("{} (call over, {:.0} s)", n.text, s.secs);
                    None
                }
                None => {
                    n.text = format!("{} (call over)", n.text);
                    None
                }
            };
            if let Some(s) = &saved {
                n.call_num = Some(s.call_num);
                n.detail = json!({ "path": s.path, "length": s.secs, "heard": n.detail });
                if s.has_audio && !n.url.is_empty() && f.subsequent_threshold.is_some_and(|threshold| s.dispatch_secs < threshold) {
                    let next_call_by = f.ended.unwrap_or_else(Instant::now) + NEXT_CALL_WAIT;
                    self.dispatches.push(Dispatch { n, to: f.to, audio, base: self.recording_base().to_string(), initial_secs: s.secs, next_call_by });
                    continue;
                }
                if f.recording {
                    n.text = format!("{} (recording, {:.0} s)", n.text, s.secs);
                }
            }
            self.tell(n, &f.to, audio);
        }
    }

    fn recording_base(&self) -> &str {
        self.settings.recorder_address.trim().trim_end_matches('/')
    }

    fn watches_transmissions(&self) -> bool {
        !self.dispatches.is_empty()
            || self.follow_ups.iter().any(|f| f.subsequent_threshold.is_some())
            || (!self.recording_base().is_empty() && self.settings.rules.iter().any(|r| r.subsequent_threshold().is_some()))
    }

    fn finish_dispatches(&mut self, at: Instant) {
        for mut d in std::mem::take(&mut self.dispatches) {
            match self.transmissions.subsequent(&d.n.short_name, d.n.talkgroup.unwrap_or_default(), d.n.call_num.unwrap_or_default(), d.next_call_by, at) {
                Subsequent::Waiting => self.dispatches.push(d),
                Subsequent::Done(recording) => {
                    d.n.text = match recording {
                        Some(r) => {
                            d.n.subsequent_url = format!("{}/calls/{}", d.base, r.path);
                            if r.audio_ms > 0 {
                                format!("{} (follow-up recording, {:.0} s)", d.n.text, r.audio_ms as f64 / 1000.0)
                            } else {
                                format!("{} (follow-up recording)", d.n.text)
                            }
                        }
                        None => format!("{} (recording, {:.0} s)", d.n.text, d.initial_secs),
                    };
                    self.tell(d.n, &d.to, d.audio);
                }
            }
        }
        self.transmissions.prune(at, |system, talkgroup| {
            self.follow_ups
                .iter()
                .filter(|f| f.subsequent_threshold.is_some())
                .map(|f| &f.n)
                .chain(self.dispatches.iter().map(|d| &d.n))
                .filter(|n| n.short_name == system && n.talkgroup == Some(talkgroup))
                .filter_map(|n| n.call_num)
                .min()
        });
    }

    /// A notification to its destinations (and the log, which keeps what was sent).
    fn tell(&mut self, n: Notification, to: &[String], audio: Option<deliver::Audio>) {
        let linked = if n.subsequent_url.is_empty() { "" } else { " (includes subsequent transmission)" };
        self.host.info(format!("{}: {}{linked}", n.title, n.text));
        for d in to.iter().filter_map(|name| self.settings.destinations.iter().find(|d| &d.name == name)) {
            self.sender.send(n.clone(), d.clone(), audio.clone());
        }
    }

    fn save(&mut self) {
        if let Err(e) = self.seen.save() {
            self.host.warn(format!("couldn't save what's been heard to {}: {e}", self.data_dir.display()));
        }
        self.saved = Instant::now();
    }
}

/// "3 rules on, 1 destination", having warned (`host`) of rules sending to destinations there aren't.
fn summary(s: &Settings, host: Option<&Host>) -> String {
    let names: Vec<&str> = s.destinations.iter().map(|d| d.name.as_str()).collect();
    for r in &s.rules {
        for to in r.to.iter().filter(|to| !names.contains(&to.as_str())) {
            if let Some(h) = host {
                h.warn(format!("Rule {}: sends to {to}, which isn't one of the destinations", r.name));
            }
        }
    }
    let on = s.rules.iter().filter(|r| r.enabled).count();
    format!("{on} rule{} on, {} destination{}", if on == 1 { "" } else { "s" }, names.len(), if names.len() == 1 { "" } else { "s" })
}

/// A site's control channel lost or back, as rules see it.
fn site_notice(s: &health::Site, change: Change, t: f64) -> Notice {
    let label = if s.site == s.system { s.system.clone() } else { format!("{} {}", s.system, s.site) };
    let on = s.hz.map_or(String::new(), |hz| format!(", {}", health::mhz(hz)));
    let (state, text, usual, after) = match change {
        Change::Lost { usual } => {
            let how = match (s.hz, usual) {
                (None, _) => "searching, none decoded".to_string(),
                (Some(_), _) if s.rate < health::DEAD => "nothing decoded".to_string(),
                (Some(_), Some(u)) => format!("{:.1} msg/s, usual {u:.0}", s.rate),
                (Some(_), None) => format!("{:.1} msg/s", s.rate),
            };
            ("lost", format!("Control channel lost: {label}{on}: {how}"), usual, None)
        }
        Change::Back { after, usual } => {
            ("back", format!("Control channel back: {label}{on}: {:.0} msg/s, after {}", s.rate, health::took(after)), usual, Some(after))
        }
    };
    Notice {
        event: Some(Event::ControlChannel),
        system: s.system.clone(),
        site: s.site.clone(),
        pattern: state.into(),
        text,
        time: t,
        detail: json!({ "state": state, "rate": s.rate, "usual": usual, "controlChannelHz": s.hz, "lostForS": after }),
        ..Default::default()
    }
}

/// Each system's name, by its short name.
fn system_names(setup: &Setup<Settings, NoConfig>) -> HashMap<String, String> {
    setup.systems.iter().map(|s| (s.short_name.clone(), s.name.clone())).collect()
}

/// "1675303 (Engine 4)", or the number alone.
fn named(unit: u32, tag: &str) -> String {
    if tag.is_empty() {
        unit.to_string()
    } else {
        format!("{unit} ({tag})")
    }
}

/// "on TG 401 Fire Dispatch".
fn on_tg(tg: u32, alpha: &str) -> String {
    if alpha.is_empty() {
        format!("on TG {tg}")
    } else {
        format!("on TG {tg} {alpha}")
    }
}

fn main() {
    trunk_recorder_plugin::run::<Notify>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use trunk_recorder_plugin::{testing, HostMessage, PatternKind, TonePattern};

    fn tone(signals: &[&str]) -> TonePatternEvent {
        TonePatternEvent {
            short_name: "wood".into(),
            talkgroup: 1,
            alpha_tag: "Fire Dispatch".into(),
            time: now(),
            pattern: TonePattern {
                pattern: PatternKind::TwoTone,
                tones: vec![467.1, 1032.3],
                text: "two-tone 467.1 → 1032.3 Hz".into(),
                signals: signals.iter().map(|s| s.to_string()).collect(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// A signal heard: its rule fires (to a command destination, which writes what it got).
    #[cfg(unix)]
    #[test]
    fn a_signal_fires_its_rule() {
        let dir = testing::temp_dir("notify");
        let out = dir.join("got.json");
        let config = json!({
            "rules": [
                { "name": "Fire page", "event": "signal", "signals": ["wood:FD_PAGE"], "title": "LOCALTOWN FIRE PAGE", "to": ["log"] },
                { "name": "Any tone", "event": "tone", "patterns": ["morse"], "to": ["log"] }
            ],
            "destinations": [{ "name": "log", "type": "command", "command": format!("cat > {}", out.display()) }]
        });
        let hello = testing::hello(&dir, config);
        let run = testing::run::<Notify>([HostMessage::Hello(hello), HostMessage::TonePattern(tone(&["FD_PAGE"])), HostMessage::TonePattern(tone(&[]))]);
        assert!(run.ready());
        // (The sending thread may still be at it.)
        for _ in 0..50 {
            if out.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let got: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(
            (got["title"].as_str(), got["event"].as_str(), got["signals"][0].as_str()),
            (Some("LOCALTOWN FIRE PAGE"), Some("signal"), Some("wood:FD_PAGE"))
        );
        assert_eq!(got["severity"].as_str(), Some("high"));
        assert!(run.logs().iter().any(|(_, l)| l.contains("LOCALTOWN FIRE PAGE: wood:FD_PAGE on TG 1 Fire Dispatch")), "{:?}", run.logs());
        assert!(!run.logs().iter().any(|(_, l)| l.contains("Any tone")), "not Morse");
    }

    /// A site's control channel: lost when it falls far under its usual rate for a minute, back
    /// once it has recovered for one; a short dip says nothing, and another site isn't the rule's.
    #[cfg(unix)]
    #[test]
    fn a_control_channel_lost_and_back() {
        let dir = testing::temp_dir("notify-cc");
        let out = dir.join("got.txt");
        let config = json!({
            "rules": [{ "name": "CC", "event": "control_channel", "systems": ["metro"], "sites": ["north"], "to": ["log"] }],
            "destinations": [{ "name": "log", "type": "command", "command": format!("(echo \"$TRP_EVENT|$TRP_TEXT\") >> {}", out.display()) }]
        });
        let mut msgs = vec![HostMessage::Hello(testing::hello(&dir, config))];
        let mut t = 1_800_000_000.0;
        let mut status = |north: f64, south: f64, secs: f64| {
            let end = t + secs;
            while t < end {
                let site = |name: &str, rate: f64| trunk_recorder_plugin::SystemStatus {
                    scope: trunk_recorder_plugin::SiteScope {
                        short_name: "metro".into(),
                        site_name: name.into(),
                        control_channel_hz: Some(851_012_500),
                        ..Default::default()
                    },
                    decode_rate: rate,
                    ..Default::default()
                };
                msgs.push(HostMessage::Status(Status { time: t, systems: vec![site("north", north), site("south", south)], ..Default::default() }));
                t += 3.0;
            }
        };
        status(130.0, 40.0, 600.0); // learned
        status(3.0, 40.0, 30.0); // a dip
        status(130.0, 40.0, 60.0);
        status(3.0, 2.0, 300.0); // lost (south too, but it isn't the rule's)
        status(128.0, 40.0, 120.0); // back
        let run = testing::run::<Notify>(msgs);
        assert!(run.ready());
        let mut lines = Vec::new();
        for _ in 0..50 {
            lines = std::fs::read_to_string(&out).unwrap_or_default().lines().map(String::from).collect::<Vec<_>>();
            if lines.len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        lines.sort_by_key(|l| l.contains("back"));
        assert_eq!(
            lines,
            [
                "control_channel|Control channel lost: metro north, 851.0125 MHz: 3.0 msg/s, usual 130",
                "control_channel|Control channel back: metro north, 851.0125 MHz: 128 msg/s, after 5 min",
            ]
        );
    }

    /// A page the Pager plugin decoded: the rule for its capcode fires, with the page in the JSON.
    #[cfg(unix)]
    #[test]
    fn a_page_fires_its_rule() {
        let dir = testing::temp_dir("notify-page");
        let out = dir.join("got.json");
        let config = json!({
            "rules": [
                { "name": "Station 4", "event": "page", "capcodes": ["1234567"], "title": "{capcode}", "to": ["log"] },
                { "name": "Other pagers", "event": "page", "capcodes": ["42"], "to": ["log"] }
            ],
            "destinations": [{ "name": "log", "type": "command", "command": format!("cat > {}", out.display()) }]
        });
        let page =
            trunk_recorder_plugin::Page { protocol: "pocsag".into(), baud: 1200, address: 1234567, text: "MVA I-95 NB MM 12".into(), ..Default::default() };
        let product = Product {
            transmission_id: "t-1".into(),
            time: now(),
            call: Some(trunk_recorder_plugin::ProductCall { short_name: "paging".into(), freq_hz: 152_007_500.0, ..Default::default() }),
            data: ProductData::Page(page),
            ..Default::default()
        };
        let run = testing::run::<Notify>([HostMessage::Hello(testing::hello(&dir, config)), HostMessage::Product(product)]);
        assert!(run.ready());
        for _ in 0..50 {
            if out.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let got: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
        assert_eq!(
            (got["event"].as_str(), got["title"].as_str(), got["capcode"].as_u64(), got["message"].as_str(), got["text"].as_str()),
            (Some("page"), Some("1234567"), Some(1234567), Some("MVA I-95 NB MM 12"), Some("Page 1234567: MVA I-95 NB MM 12"))
        );
        assert_eq!((got["short_name"].as_str(), got["talkgroup"].as_u64()), (Some("paging"), None));
        assert_eq!(
            (got["detail"]["protocol"].as_str(), got["detail"]["baud"].as_u64(), got["detail"]["freq"].as_f64()),
            (Some("pocsag"), Some(1200), Some(152_007_500.0))
        );
        assert!(!run.logs().iter().any(|(_, l)| l.contains("Other pagers")));
    }

    #[test]
    fn the_manifest_offers_a_page_and_a_button() {
        let m = trunk_recorder_plugin::describe::<Notify>();
        assert_eq!(m.page.as_ref().map(|p| p.title.as_str()), Some("Notifications"));
        assert_eq!(m.contribute[0].append, "rules");
        assert!(m.subscribe.iter().any(|t| t.name() == "product.page"), "{:?}", m.subscribe);
        let schema = m.config.unwrap();
        assert_eq!(schema["properties"]["destinations"]["items"]["x-actions"][0]["id"], "test");
        assert_eq!(schema["properties"]["rules"]["items"]["properties"]["to"]["x-ref"], "destinations");
        let fields = &schema["properties"]["rules"]["items"]["properties"];
        assert_eq!(fields["includeSubsequentTransmission"]["x-when"], json!({ "event": ["signal", "tone"], "send": ["call_end", "both"], "recording": true }));
        assert_eq!(fields["minimumDispatchS"]["x-when"]["includeSubsequentTransmission"], true);
        assert_eq!(fields["minimumDispatchS"]["default"], 8);
    }

    #[cfg(unix)]
    #[test]
    fn a_short_tone_call_includes_the_next_transmission_in_either_save_order() {
        for gap_ms in [500, -3_500] {
            check_split_dispatch(false, gap_ms);
            check_split_dispatch(true, gap_ms);
        }
    }

    #[test]
    fn a_short_tone_call_sends_its_original_recording_after_60_seconds() {
        let dir = testing::temp_dir("notify-dispatch-timeout");
        let (host, captured) = testing::capture();
        let settings = Settings {
            recorder_address: "https://recorder.example".into(),
            rules: vec![Rule { name: "Fire page".into(), send: When::CallEnd, recording: true, include_subsequent_transmission: true, ..Default::default() }],
            ..Default::default()
        };
        let setup = Setup {
            config: settings,
            systems: Vec::new(),
            host: Default::default(),
            capture_dir: dir.clone(),
            data_dir: dir.clone(),
            audio_formats: Vec::new(),
        };
        let mut notify = Notify::start(host, setup).unwrap();
        let saved = testing::call(&dir, "wood", 1);
        let expected = format!("https://recorder.example/calls/{}.m4a", saved.path);
        let call = CallInfo { id: 1, short_name: "wood".into(), talkgroup: 1, recording: true, ..Default::default() };
        notify.call_start(call.clone());
        notify.tone_pattern(TonePatternEvent { call_num: 1, ..tone(&["FD_PAGE"]) });
        notify.call_end(call);
        let ended = notify.follow_ups[0].ended.unwrap();
        let deadline = ended + NEXT_CALL_WAIT;
        notify.call_concluded(saved);
        assert_eq!(notify.dispatches[0].next_call_by, deadline);
        assert_eq!(notify.dispatches[0].n.url, expected);

        notify.finish_dispatches(deadline - Duration::from_millis(1));
        assert_eq!(notify.dispatches.len(), 1);
        notify.finish_dispatches(deadline);
        assert!(notify.dispatches.is_empty());

        let expected_message = "Fire page: wood:FD_PAGE on TG 1 Fire Dispatch (recording, 3 s)";
        let sent = captured.output().logs().into_iter().filter(|(_, line)| line == expected_message).count();
        assert_eq!(sent, 1);
    }

    #[cfg(unix)]
    fn check_split_dispatch(dispatch_first: bool, gap_ms: i64) {
        let dir = testing::temp_dir("notify-dispatch");
        let out = dir.join("got.jsonl");
        let wav = dir.join("recording.wav");
        std::fs::write(&wav, b"fake recording for the test").unwrap();
        let rule = |name, min| {
            json!({
                "name": name, "signals": ["wood:FD_PAGE"], "send": "call_end", "recording": true,
                "includeSubsequentTransmission": true, "minimumDispatchS": min, "to": ["log"]
            })
        };
        let config = json!({
            "recorderAddress": "https://recorder.example",
            "rules": [rule("Short tone", 8), rule("Exactly at threshold", 3)],
            "destinations": [{ "name": "log", "type": "command", "command": format!("cat >> '{}' && printf '\\n' >> '{}'", out.display(), out.display()) }]
        });
        let time_ms = 1_800_000_000_000;
        let signal = TonePatternEvent { call_num: 42, time: time_ms as f64 / 1000.0 + 2.0, ..tone(&["FD_PAGE"]) };
        let call = |id, start_ms| CallInfo {
            id,
            short_name: "wood".into(),
            talkgroup: 1,
            start_time: start_ms as f64 / 1000.0,
            recording: true,
            ..Default::default()
        };
        let saved = |id, path: &str, start, stop| {
            HostMessage::CallConcluded(ConcludedCall {
                path: path.into(),
                call: trunk_recorder_plugin::CallRecord {
                    call_num: id,
                    short_name: "wood".into(),
                    talkgroup: 1,
                    start_time: start / 1000,
                    stop_time: stop / 1000,
                    start_time_ms: start,
                    stop_time_ms: stop,
                    call_length_ms: stop - start,
                    ..Default::default()
                },
                files: trunk_recorder_plugin::CallFiles { wav: wav.clone(), ..Default::default() },
                ..Default::default()
            })
        };
        let dispatch_start = time_ms + 3_000 + gap_ms;
        let tone_saved = saved(42, "wood/tones", time_ms, time_ms + 3_000);
        let dispatch_saved = saved(43, "wood/dispatch", dispatch_start, dispatch_start + 12_000);
        let dispatch_started = HostMessage::CallStart(call(43, dispatch_start));
        let events = [
            HostMessage::Hello(testing::hello(&dir, config)),
            HostMessage::CallStart(call(42, time_ms)),
            HostMessage::TonePattern(signal),
            HostMessage::CallEnd(call(42, time_ms)),
        ];
        let tail = if dispatch_first { [dispatch_started, dispatch_saved, tone_saved] } else { [tone_saved, dispatch_started, dispatch_saved] };
        let run = testing::run::<Notify>(events.into_iter().chain(tail));
        assert!(run.ready());
        let mut notes = Vec::<serde_json::Value>::new();
        for _ in 0..50 {
            notes = std::fs::read_to_string(&out).unwrap_or_default().lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
            if notes.len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(notes.len(), 2);
        let paired = notes.iter().find(|n| n["rule"] == "Short tone").unwrap();
        assert_eq!(paired["call_num"], 42);
        assert_eq!(paired["url"], "https://recorder.example/calls/wood/tones.wav");
        assert_eq!(paired["subsequent_url"], "https://recorder.example/calls/wood/dispatch.wav");
        assert_eq!(paired["detail"]["length"], 3.0);
        assert_eq!(paired["text"], "wood:FD_PAGE on TG 1 Fire Dispatch (follow-up recording, 12 s)");
        let pushover = payload::render(r#"{"message":"{text}","url":"{playback_url}"}"#, &serde_json::from_value(paired.clone()).unwrap());
        let pushover: serde_json::Value = serde_json::from_str(&pushover).unwrap();
        assert_eq!(pushover["message"], paired["text"]);
        assert_eq!(pushover["url"], paired["subsequent_url"]);
        let single = notes.iter().find(|n| n["rule"] == "Exactly at threshold").unwrap();
        assert_eq!(single["url"], paired["url"]);
        assert_eq!(single["text"], "wood:FD_PAGE on TG 1 Fire Dispatch (recording, 3 s)");
        assert!(single.get("subsequent_url").is_none());
    }

    /// When the call ends: nothing as it's heard, then its words once the call is over (not
    /// recorded here, so at once); both: each.
    #[cfg(unix)]
    #[test]
    fn sent_when_the_call_ends() {
        let dir = testing::temp_dir("notify-end");
        let out = dir.join("got.txt");
        let config = json!({
            "rules": [
                { "name": "At the end", "event": "signal", "send": "call_end", "to": ["log"] },
                { "name": "Twice", "event": "signal", "send": "both", "to": ["log"] }
            ],
            "destinations": [{ "name": "log", "type": "command", "command": format!("(echo \"$TRP_RULE|$TRP_TEXT\") >> {}", out.display()) }]
        });
        let hello = testing::hello(&dir, config);
        let page = tone(&["FD_PAGE"]);
        let end = CallInfo { short_name: "wood".into(), talkgroup: 1, start_time: page.time - 5.0, recording: false, ..Default::default() };
        let run = testing::run::<Notify>([HostMessage::Hello(hello), HostMessage::TonePattern(page), HostMessage::CallEnd(end)]);
        assert!(run.ready());
        let lines = |n: usize| {
            for _ in 0..50 {
                if std::fs::read_to_string(&out).is_ok_and(|t| t.lines().count() >= n) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let mut l: Vec<String> = std::fs::read_to_string(&out).unwrap_or_default().lines().map(String::from).collect();
            l.sort();
            l
        };
        assert_eq!(
            lines(3),
            [
                "At the end|wood:FD_PAGE on TG 1 Fire Dispatch (call over)",
                "Twice|wood:FD_PAGE on TG 1 Fire Dispatch",
                "Twice|wood:FD_PAGE on TG 1 Fire Dispatch (call over)",
            ]
        );
    }
}
