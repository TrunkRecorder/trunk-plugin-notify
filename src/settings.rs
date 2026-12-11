//! The plugin's settings: rules, and the destinations they send to. The
//! recorder draws the form from this schema (on the plugin's own page).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use trunk_recorder_plugin::filter::patterns;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Rules
    ///
    /// What to watch for, and where to send word. Every condition a rule sets has to hold; one left
    /// empty is any. For "this or that", make two rules. A signal's Notify button (Setup, each system's
    /// Signals) adds a rule for it.
    pub rules: Vec<Rule>,
    /// Destinations
    ///
    /// Where rules send word: a webhook, a Slack app, or a command on this computer.
    pub destinations: Vec<Destination>,
    /// Link recordings from
    ///
    /// A recording goes as a file to Discord and ntfy, inside the JSON of JSON webhooks, and to commands
    /// (TRP_AUDIO), and as a file to a Slack app. Slack's webhooks can't take a file, so they need a link: this recorder's address as
    /// the people reading the message reach it (http://100.64.0.5:8091). Every recording then has a link
    /// too. Empty: no links. A link plays the call while Setup's Recording settings keep its audio.
    #[schemars(extend("format" = "uri"))]
    pub recorder_address: String,
}

/// Rule
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
#[schemars(extend(
    "x-title" = "name",
    "x-summary" = ["{event}", "{signals|any signal}", "{tones}", "{patterns}", "{systems|any system}", "TG {talkgroups}", "radio {units}", "capcode {capcodes}", "{words}", "{send}", "{recording}", "→ {to|nowhere yet}"]
))]
pub struct Rule {
    /// Name
    #[schemars(extend("x-required" = true))]
    pub name: String,
    /// On
    pub enabled: bool,
    /// When
    pub event: Event,
    /// Systems
    ///
    /// Empty: any.
    #[schemars(extend("x-systems" = true))]
    pub systems: Vec<String>,
    /// Sites
    ///
    /// Site names, as Setup has them (a system of one site: its short name). Empty: any.
    #[schemars(extend("x-when" = { "event": "control_channel" }))]
    pub sites: Vec<String>,
    /// Under, % of its usual rate
    ///
    /// Lost when a site decodes fewer control channel messages a second than this share of its usual
    /// rate (learned from its first five minutes, then over about an hour of doing well), or has no
    /// control channel. The web interface warns under 60 %.
    #[schemars(range(min = 1, max = 99), extend("x-when" = { "event": "control_channel" }))]
    pub below_pct: u32,
    /// For at least, s
    ///
    /// How long it has to last before it's lost, and before it's back.
    #[schemars(range(min = 0, max = 3600), extend("x-when" = { "event": "control_channel" }))]
    pub for_s: u32,
    /// Say when it's back
    #[schemars(extend("x-when" = { "event": "control_channel" }))]
    pub say_back: bool,
    /// Signals
    ///
    /// Which (empty: any signal of the systems'). Signals are named in Setup (each system's Signals).
    #[schemars(extend("x-signals" = true))]
    #[schemars(extend("x-when" = { "event": "signal" }))]
    pub signals: Vec<String>,
    /// Kinds of tone
    ///
    /// Empty: any.
    #[schemars(extend("x-when" = { "event": "tone" }))]
    pub patterns: Vec<Pattern>,
    /// Tones
    ///
    /// Particular tones, typed in: a page from a paging list that hasn't been heard yet, say. Empty:
    /// any tone of the kinds above. (Tones heard and named are signals: "A signal is heard".)
    #[schemars(extend("x-tones" = true, "x-when" = { "event": "tone" }))]
    pub tones: Vec<ToneSpec>,
    /// Only these talkgroups
    ///
    /// Numbers, ranges (1000-1099) and patterns (507*). Empty: any.
    #[serde(deserialize_with = "patterns")]
    pub talkgroups: Vec<String>,
    /// Not these talkgroups
    ///
    /// Never these, even when listed above: numbers, ranges and patterns.
    #[serde(deserialize_with = "patterns")]
    pub exclude_talkgroups: Vec<String>,
    /// Only these radios
    ///
    /// Radio IDs: numbers, ranges and patterns. Empty: any.
    #[serde(deserialize_with = "patterns")]
    pub units: Vec<String>,
    /// Not these radios
    ///
    /// Never these radio IDs, even when listed above.
    #[serde(deserialize_with = "patterns")]
    pub exclude_units: Vec<String>,
    /// Only these capcodes
    ///
    /// The pagers a page is for (POCSAG's RIC, FLEX's capcode): numbers, ranges (1200000-1299999) and
    /// patterns (12*). Empty: any.
    #[serde(deserialize_with = "patterns")]
    #[schemars(extend("x-when" = { "event": "page" }))]
    pub capcodes: Vec<String>,
    /// Not these capcodes
    ///
    /// Never these, even when listed above.
    #[serde(deserialize_with = "patterns")]
    #[schemars(extend("x-when" = { "event": "page" }))]
    pub exclude_capcodes: Vec<String>,
    /// Containing
    ///
    /// The message has one of these words or phrases in it (any case). Empty: any message, tone-only
    /// pages too.
    #[schemars(extend("x-when" = { "event": "page" }))]
    pub words: Vec<String>,
    /// Encryption
    #[schemars(extend("x-when" = { "event": ["call", "emergency"] }))]
    pub encrypted: Encryption,
    /// Not again within, s
    ///
    /// It fires once for the same system, talkgroup and signal (or pattern) in this long; a page, once
    /// for the same capcode and message.
    #[schemars(range(min = 0, max = 86400))]
    pub cooldown_s: u32,
    /// Title
    ///
    /// What leads ("LOCALTOWN FIRE PAGE"). Empty: the rule's name. {system}, {talkgroup}, {alpha_tag},
    /// {unit}, {unit_tag}, {signals}, {site}, {capcode}, {message} (a page's) and {text} are filled in.
    pub title: String,
    /// Message
    ///
    /// The words. Empty: what happened ({text}). The same placeholders as the title.
    #[schemars(extend("x-multiline" = true))]
    pub message: String,
    /// Send
    ///
    /// When it's heard, at once; when the call it was on ends; or both. (A radio's alarm, on no call,
    /// is sent when it's heard; a page, when its call is over and saved, which is when it comes.)
    pub send: When,
    /// With the recording
    ///
    /// The message when the call ends carries its audio (see "Link recordings from").
    #[schemars(extend("x-when" = { "send": ["call_end", "both"] }))]
    pub recording: bool,
    /// Include subsequent transmission call audio
    ///
    /// Purpose: for a short tone call when dispatch unkeys after the tones, and then keys back up to
    /// announce the call in a separate transmission. This feature waits up to 60 seconds for the next
    /// separate call on the same system and talkgroup to start, then includes its recording link.
    /// Set "Link recordings from" to use this option.
    #[schemars(extend("x-when" = { "event": ["signal", "tone"], "send": ["call_end", "both"], "recording": true }))]
    pub include_subsequent_transmission: bool,
    /// Minimum duration for a complete dispatch, s
    ///
    /// Wait for the next call when the saved audio of the initial call is shorter than this.
    #[schemars(range(min = 1), extend("x-when" = { "event": ["signal", "tone"], "send": ["call_end", "both"], "recording": true, "includeSubsequentTransmission": true }))]
    pub minimum_dispatch_s: u32,
    /// Send to
    #[schemars(extend("x-ref" = "destinations"))]
    pub to: Vec<String>,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            name: String::new(),
            enabled: true,
            event: Event::Signal,
            systems: Vec::new(),
            sites: Vec::new(),
            below_pct: 60,
            for_s: 60,
            say_back: true,
            signals: Vec::new(),
            patterns: Vec::new(),
            tones: Vec::new(),
            talkgroups: Vec::new(),
            exclude_talkgroups: Vec::new(),
            units: Vec::new(),
            exclude_units: Vec::new(),
            capcodes: Vec::new(),
            exclude_capcodes: Vec::new(),
            words: Vec::new(),
            encrypted: Encryption::Either,
            cooldown_s: 60,
            title: String::new(),
            message: String::new(),
            send: When::Heard,
            recording: false,
            include_subsequent_transmission: false,
            minimum_dispatch_s: 8,
            to: Vec::new(),
        }
    }
}

impl Rule {
    pub fn subsequent_threshold(&self) -> Option<f64> {
        (self.enabled
            && self.include_subsequent_transmission
            && self.recording
            && matches!(self.event, Event::Signal | Event::Tone)
            && matches!(self.send, When::CallEnd | When::Both)
            && self.minimum_dispatch_s > 0)
            .then_some(f64::from(self.minimum_dispatch_s))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A signal is heard
    #[default]
    Signal,
    /// A tone is heard
    Tone,
    /// An emergency (a call, or a radio's alarm)
    Emergency,
    /// A call begins
    Call,
    /// A new talkgroup is heard
    NewTalkgroup,
    /// A new radio is heard
    NewRadio,
    /// A control channel is lost (or back)
    ControlChannel,
    /// A page is decoded (by the Pager plugin)
    Page,
}

impl Event {
    pub fn name(self) -> &'static str {
        match self {
            Event::Signal => "signal",
            Event::Tone => "tone",
            Event::Emergency => "emergency",
            Event::Call => "call",
            Event::NewTalkgroup => "new_talkgroup",
            Event::NewRadio => "new_radio",
            Event::ControlChannel => "control_channel",
            Event::Page => "page",
        }
    }
}

/// A tone typed in, as a system's signal has it (its pattern, tones or digits; its lengths are for
/// playing it, not matched).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct ToneSpec {
    pub pattern: Pattern,
    /// Hz, in order (two-tone: A then B).
    pub tones_hz: Vec<f64>,
    /// Digits; Morse: the text.
    pub digits: String,
    /// The digits are KNOX tones (else DTMF).
    pub knox: bool,
    pub lengths_s: Vec<f64>,
    /// How much further than usual ([`tolerance`]) a heard tone may be, % of it.
    pub extra_tolerance_pct: f64,
}

impl Default for ToneSpec {
    fn default() -> Self {
        ToneSpec { pattern: Pattern::TwoTone, tones_hz: Vec::new(), digits: String::new(), knox: false, lengths_s: Vec::new(), extra_tolerance_pct: 0.0 }
    }
}

/// How far a heard tone may be from `hz` and still be it, Hz: as the recorder matches signals.
/// Measured in audio, 1.5 % (what selective-calling decoders must accept); from Phase 2's tone frames, which name a tone on a 31.25 Hz grid,
/// 15.7 Hz and 0.5 %.
pub fn tolerance(hz: f64, from_frame: bool) -> f64 {
    if from_frame {
        15.7 + 0.005 * hz
    } else {
        0.015 * hz
    }
}

/// A tone pattern, as the call JSON's `tone_patterns` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pattern {
    /// Two-tone page
    TwoTone,
    /// Long tone
    Long,
    /// Hi-low warble
    HiLow,
    /// Pulsed tone
    Pulsed,
    /// DTMF digits
    Digits,
    /// KNOX digits
    Knox,
    /// Morse ID
    Morse,
    /// Tone sequence
    Sequence,
    /// Beep
    Beep,
}

impl Pattern {
    pub fn name(self) -> &'static str {
        match self {
            Pattern::TwoTone => "two_tone",
            Pattern::Long => "long",
            Pattern::HiLow => "hi_low",
            Pattern::Pulsed => "pulsed",
            Pattern::Digits => "digits",
            Pattern::Knox => "knox",
            Pattern::Morse => "morse",
            Pattern::Sequence => "sequence",
            Pattern::Beep => "beep",
        }
    }
}

/// When a rule's notification goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// When it's heard
    #[default]
    Heard,
    /// When the call ends
    CallEnd,
    /// Both
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Encryption {
    /// Either
    #[default]
    Either,
    /// Encrypted only
    Encrypted,
    /// Clear only
    Clear,
}

/// Destination
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default)]
#[schemars(extend(
    "x-title" = "name",
    "x-summary" = ["{type}", "{format}", "{command}"],
    "x-actions" = [
        { "id": "test", "label": "Send a test", "hint": "Sends a test notification now, as it's set up here" },
        { "id": "test_recording", "label": "Send a test recording", "hint": "As a call's recording follows: a few seconds of a page (as a file where the destination takes one)" }
    ]
))]
pub struct Destination {
    /// Name
    ///
    /// What rules send to it by.
    #[schemars(extend("x-required" = true))]
    pub name: String,
    /// Kind
    #[serde(rename = "type")]
    pub kind: Kind,
    /// Format
    ///
    /// What's sent. JSON is the notification itself.
    #[schemars(extend("x-when" = { "type": "webhook" }))]
    pub format: Format,
    /// URL
    ///
    /// Where to. A Discord or Slack webhook's address, an ntfy topic's
    /// (https://ntfy.sh/station4), an Apprise API's.
    #[schemars(extend("x-secret" = true))]
    #[schemars(extend("x-when" = { "type": "webhook" }))]
    pub url: String,
    /// Method
    ///
    /// Empty for POST.
    #[schemars(extend("x-when" = { "type": "webhook" }))]
    pub method: String,
    /// Headers
    ///
    /// One a line, as "Authorization: Bearer abc".
    #[schemars(extend("x-multiline" = true))]
    #[schemars(extend("x-when" = { "type": "webhook" }))]
    pub headers: String,
    /// Own body
    ///
    /// A template in place of the format. {title}, {text}, {rule}, {event}, {system},
    /// {talkgroup}, {alpha_tag}, {unit}, {signals}, {capcode}, {message} (a page's), {url},
    /// {subsequent_url}, {playback_url} (the subsequent recording link if available, otherwise the
    /// original) and {json} (the notification) are filled in. One that begins { is sent as JSON,
    /// its values escaped.
    #[schemars(extend("x-multiline" = true))]
    #[schemars(extend("x-when" = { "type": "webhook" }))]
    pub body: String,
    /// Bot token
    ///
    /// A Slack app's bot token (xoxb-…), with the chat:write scope, and files:write to send recordings
    /// as files. Slack's incoming webhooks can't take a file; a bot can.
    #[schemars(extend("x-secret" = true))]
    #[schemars(extend("x-when" = { "type": "slack" }))]
    pub token: String,
    /// Channel
    ///
    /// The channel's ID (C0123456789: in Slack, its details, at the bottom). The app has to be in
    /// the channel (/invite @app). A name works for messages, not for files.
    #[schemars(extend("x-when" = { "type": "slack" }))]
    pub channel: String,
    /// Command
    ///
    /// Run by the shell as the recorder's user, given the notification's JSON on stdin and
    /// TRP_TITLE, TRP_TEXT, TRP_RULE, TRP_EVENT, TRP_SYSTEM, TRP_TALKGROUP, TRP_UNIT, TRP_SIGNALS,
    /// TRP_CAPCODE, TRP_MESSAGE (a page's) and TRP_URL. It has 30 seconds.
    #[schemars(extend("x-when" = { "type": "command" }))]
    pub command: String,
}

impl Destination {
    /// The headers it's given ("Name: value" lines).
    pub fn header_list(&self) -> Vec<(String, String)> {
        self.headers
            .lines()
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .filter(|(k, _)| !k.is_empty())
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Webhook
    #[default]
    Webhook,
    /// Slack app
    Slack,
    /// Command
    Command,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    /// JSON
    #[default]
    Json,
    /// Discord
    Discord,
    /// Slack
    Slack,
    /// ntfy
    Ntfy,
}
