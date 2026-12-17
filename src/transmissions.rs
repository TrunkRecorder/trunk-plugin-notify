//! Calls in TRP's call-number order, including calls whose recordings save out of order.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound::{Excluded, Unbounded};
use std::time::Instant;

use trunk_recorder_plugin::{CallInfo, CallRecord, ConcludedCall};

use crate::SAVE_WAIT;

/// Compare a page with multiple QC2 groups to the same call with one group.
/// Only discount the audio covered by extra groups to account for their tone time.
pub fn dispatch_audio_ms(call: &CallRecord) -> i64 {
    let audio_ms = call.audio_ms();
    let mut spans: Vec<_> = call
        .tone_patterns
        .iter()
        .filter(|p| p.pattern == "two_tone" && p.format == "Quick Call II" && p.pos.is_finite() && p.pos >= 0.0 && p.len.is_finite() && p.len > 0.0)
        .map(|p| ((p.pos * 1000.0).round() as i64, (((p.pos + p.len) * 1000.0).round() as i64).min(audio_ms)))
        .filter(|(start, end)| start < end)
        .collect();
    spans.sort_unstable();
    let mut spans = spans.into_iter();
    let Some((_, mut tone_end)) = spans.next() else { return audio_ms };
    let mut first_group = true;
    let mut extra_tone_ms = 0;
    for (start, end) in spans {
        if start >= tone_end {
            first_group = false;
        }
        if !first_group {
            extra_tone_ms += (end - start.max(tone_end)).max(0);
        }
        tone_end = tone_end.max(end);
    }
    audio_ms - extra_tone_ms
}

#[derive(Debug, PartialEq)]
pub enum Subsequent<'a> {
    Waiting,
    Done(Option<&'a RecordingLink>),
}

#[derive(Debug, PartialEq)]
pub struct RecordingLink {
    pub path: String,
    pub audio_ms: i64,
}

enum Recording {
    Started,
    Ended(Instant),
    Unavailable,
    Saved(RecordingLink),
}

impl Recording {
    fn waiting(&self, at: Instant) -> bool {
        match self {
            Self::Started => true,
            Self::Ended(end) => at.duration_since(*end) < SAVE_WAIT,
            Self::Unavailable | Self::Saved(_) => false,
        }
    }
}

struct Transmission {
    first_seen: Instant,
    recording: Recording,
}

type Calls = BTreeMap<u64, Transmission>;

#[derive(Default)]
pub struct Transmissions(HashMap<String, HashMap<u32, Calls>>);

impl Transmissions {
    fn calls(&mut self, call: &CallInfo) -> &mut Calls {
        self.0.entry(call.short_name.clone()).or_default().entry(call.talkgroup).or_default()
    }

    pub fn started(&mut self, call: &CallInfo, at: Instant) {
        self.calls(call).entry(u64::from(call.id)).or_insert(Transmission { first_seen: at, recording: Recording::Started });
    }

    pub fn ended(&mut self, call: &CallInfo, at: Instant) {
        let entry = self.calls(call).entry(u64::from(call.id)).or_insert(Transmission { first_seen: at, recording: Recording::Started });
        if matches!(entry.recording, Recording::Started) {
            entry.recording = if call.recording { Recording::Ended(at) } else { Recording::Unavailable };
        }
    }

    pub fn saved(&mut self, saved: &ConcludedCall) {
        let call = &saved.call;
        // Only consider calls observed live. The host can offer older recordings on their own.
        let Some(entry) = self.0.get_mut(&call.short_name).and_then(|groups| groups.get_mut(&call.talkgroup)).and_then(|calls| calls.get_mut(&call.call_num))
        else {
            return;
        };
        let ext = if call.decrypted {
            None
        } else if saved.files.m4a.as_ref().is_some_and(|p| p.is_file()) {
            Some("m4a")
        } else {
            saved.files.wav.is_file().then_some("wav")
        };
        entry.recording =
            ext.map_or(Recording::Unavailable, |ext| Recording::Saved(RecordingLink { path: format!("{}.{ext}", saved.path), audio_ms: call.audio_ms() }));
    }

    pub fn subsequent(&self, system: &str, talkgroup: u32, initial: u64, deadline: Instant, at: Instant) -> Subsequent<'_> {
        let next = self.0.get(system).and_then(|groups| groups.get(&talkgroup)).and_then(|calls| calls.range((Excluded(initial), Unbounded)).next());
        let recording = next.filter(|(_, call)| call.first_seen <= deadline).map(|(_, call)| &call.recording);
        match recording {
            Some(Recording::Saved(link)) => Subsequent::Done(Some(link)),
            Some(recording) if !recording.waiting(at) => Subsequent::Done(None),
            None if at >= deadline => Subsequent::Done(None),
            _ => Subsequent::Waiting,
        }
    }

    /// Keep outcomes newer than a live call or a notification that could still need them.
    pub fn prune(&mut self, at: Instant, pending: impl Fn(&str, u32) -> Option<u64>) {
        self.0.retain(|system, groups| {
            groups.retain(|&talkgroup, calls| {
                let open = calls.iter().find(|(_, call)| call.recording.waiting(at)).map(|(&num, _)| num);
                if let Some(oldest) = open.into_iter().chain(pending(system, talkgroup)).min() {
                    calls.retain(|&num, _| num >= oldest);
                } else {
                    calls.clear();
                }
                !calls.is_empty()
            });
            !groups.is_empty()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NEXT_CALL_WAIT;
    use std::time::Duration;
    use trunk_recorder_plugin::TonePattern;

    fn qc2(pos: f64, len: f64) -> TonePattern {
        TonePattern { pattern: "two_tone".into(), format: "Quick Call II".into(), pos, len, ..Default::default() }
    }

    #[test]
    fn discounts_the_second_qc2_group_even_when_it_has_no_signal_name() {
        let mut call = CallRecord { call_length_ms: 10_560, ..Default::default() };
        assert_eq!(dispatch_audio_ms(&call), 10_560);
        call.tone_patterns.push(TonePattern { signals: vec!["FIRE_PAGE".into()], ..qc2(1.28, 4.0) });
        assert_eq!(dispatch_audio_ms(&call), 10_560);
        call.tone_patterns.push(qc2(6.56, 4.0));
        assert_eq!(dispatch_audio_ms(&call), 6_560);
    }

    #[test]
    fn discounts_overlapping_extra_tones_once_and_keeps_other_audio() {
        let call = CallRecord {
            call_length_ms: 14_000,
            tone_patterns: vec![qc2(6.0, 4.0), qc2(0.0, 2.0), TonePattern { format: "other".into(), ..qc2(3.0, 1.0) }, qc2(5.0, 4.0), qc2(14.0, 2.0)],
            ..Default::default()
        };
        assert_eq!(dispatch_audio_ms(&call), 9_000);
    }

    fn call(id: u32, short_name: &str, talkgroup: u32) -> CallInfo {
        CallInfo { id, short_name: short_name.into(), talkgroup, recording: true, ..Default::default() }
    }

    fn saved(call: &CallInfo, decrypted: bool) -> ConcludedCall {
        ConcludedCall {
            path: "wood/call".into(),
            call: trunk_recorder_plugin::CallRecord {
                call_num: u64::from(call.id),
                short_name: call.short_name.clone(),
                talkgroup: call.talkgroup,
                decrypted,
                call_length_ms: 7_740,
                ..Default::default()
            },
            // The matcher only checks that there is a file for the URL.
            files: trunk_recorder_plugin::CallFiles { wav: std::env::current_exe().unwrap(), ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn waits_for_the_next_call_on_the_same_system_and_talkgroup() {
        let began = Instant::now();
        let deadline = began + NEXT_CALL_WAIT;
        let at = deadline - Duration::from_secs(1);
        let mut calls = Transmissions::default();
        let tone = call(2343, "wood", 6736);
        calls.started(&tone, began);
        calls.saved(&saved(&tone, false));
        calls.prune(began, |_, _| Some(2343));
        calls.prune(at, |_, _| Some(2343));
        assert_eq!(calls.subsequent("wood", 6736, 2343, deadline, at), Subsequent::Waiting);

        for other in [call(2344, "metro", 6736), call(2345, "wood", 6737)] {
            calls.started(&other, at);
            calls.saved(&saved(&other, false));
        }
        // An old recording offered by the host without a live start or end.
        calls.saved(&saved(&call(2346, "wood", 6736), false));
        assert_eq!(calls.subsequent("wood", 6736, 2343, deadline, at), Subsequent::Waiting);

        let dispatch = call(2347, "wood", 6736);
        calls.started(&dispatch, at);
        calls.saved(&saved(&dispatch, false));
        let Subsequent::Done(Some(link)) = calls.subsequent("wood", 6736, 2343, deadline, deadline + SAVE_WAIT) else {
            panic!("expected the saved follow-up");
        };
        assert_eq!((link.path.as_str(), link.audio_ms), ("wood/call.wav", 7_740));
    }

    #[test]
    fn falls_back_when_no_call_starts_within_60_seconds() {
        let began = Instant::now();
        let deadline = began + NEXT_CALL_WAIT;
        let mut calls = Transmissions::default();
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, deadline - Duration::from_millis(1)), Subsequent::Waiting);
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, deadline), Subsequent::Done(None));
        let late = call(2, "wood", 10);
        let after = deadline + Duration::from_millis(1);
        calls.started(&late, after);
        calls.saved(&saved(&late, false));
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, after), Subsequent::Done(None));
    }

    #[test]
    fn waits_for_the_first_call_to_save_even_if_a_later_call_saves_earlier() {
        let at = Instant::now();
        let deadline = at + NEXT_CALL_WAIT;
        let mut calls = Transmissions::default();
        let dispatch = call(2, "wood", 10);
        let later = call(3, "wood", 10);
        calls.started(&dispatch, deadline);
        calls.started(&later, deadline);
        calls.saved(&saved(&later, false));
        calls.prune(deadline, |_, _| Some(1));
        let ended = deadline + Duration::from_secs(5);
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, ended), Subsequent::Waiting);

        calls.ended(&dispatch, ended);
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, ended), Subsequent::Waiting);
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, ended + SAVE_WAIT), Subsequent::Done(None));
        calls.saved(&saved(&dispatch, true));
        assert_eq!(calls.subsequent("wood", 10, 1, deadline, ended), Subsequent::Done(None));
    }
}
