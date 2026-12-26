# Changelog

## [0.5.0]

- Each notification is also an alert on the recorder's event feed: **Lately** and
  **Events** on the dashboard, and apps connected to the recorder, listen-only ones too. A rule sent only when
  the call ends alerts then; one sent both times alerts once, when it's heard. Rules alert with or without a
  destination. A rule's **On the event feed** box, on by default, keeps it off the feed.
- Built with trunk-recorder-plugin 0.26.1 (still plugin API 2, so Trunk Recorder Pro v0.8.0 or newer).

## [0.4.2]

- Built with trunk-recorder-plugin 0.24.0, made for Trunk Recorder Pro v0.8.0 (plugin API 2): it needs that recorder.
  Each concluded call is reported on by what `call_concluded` returns (a call no rule follows is skipped, as before), so
  the card never counts one as unreported. Nothing to change in settings; a second copy of the plugin, with its own
  destinations and rules, is the recorder's now.

## [0.4.1]

- Built with trunk-recorder-plugin 0.23.0, made for Trunk Recorder Pro v0.7.0. A tone's pattern is read as the
  SDK's kind, so one a later recorder adds still reaches a rule that takes any pattern. Control channel rules read
  the recorder's new decode rate: messages a second on the air, and 0 once the radio has sent nothing for 10 s, so
  a radio that stops is now a dip.

## [0.4.0]

- A rule can watch pages: **A page is decoded** (`page`), the pages the Pager plugin decodes (POCSAG,
  FLEX), which it shares with other plugins as products of the paging channel's calls. **Only these
  capcodes** / **Not these capcodes** (`capcodes`, `excludeCapcodes`: numbers, ranges and patterns, as
  talkgroups) and **Containing** (`words`: any of them in the message, any case) narrow it. A page is told
  once per capcode and message in the cooldown, so one sent twice is one notification.
- The notification has `capcode` and `message` on a page, and its `detail` is the page (`protocol`,
  `baud`, `address`, `function`, `format`, `text`, `errors`) with the channel's `freq`, the call's `path`
  and `transmission_id`. Titles, messages and webhook bodies take `{capcode}` and `{message}`; commands get
  `TRP_CAPCODE` and `TRP_MESSAGE`. Its `severity` is `normal`; Discord shows the capcode, ntfy tags it
  `pager`.
- Pages need the Pager plugin. The recorder needs nothing new: products have been passed to plugins since v0.5.3.

## [0.3.0]

- A **Slack app** destination (`type: "slack"`, with a bot `token` and `channel`): messages go to the
  channel as blocks, and a recording is uploaded as a file with the message as its comment, which
  Slack's incoming webhooks can't do. Slack webhooks are unchanged.
- A rule can watch control channels: **A control channel is lost (or back)** (`control_channel`).
  A site is lost when it has no control channel or decodes nothing on it, or decodes under a share of its usual rate
  (**Under, % of its usual rate**, `belowPct`, 60 % as the web interface warns), for **For at
  least, s** (`forS`, 60); back when it has recovered as long, with how long it was lost (**Say
  when it's back**, `sayBack`). **Sites** (`sites`) narrows it by site name. The usual rate is
  learned from what each site decodes while it does well. It reads the recorder's `status`, so it
  works with every recorder this plugin does. Its `severity` is `high`, lost or back.
- The notification's JSON (JSON webhooks, `{json}`, a command's stdin) has `severity` (`critical` for an
  emergency, `high` for a signal, `normal`, `info` for a new talkgroup or radio), for routing it without reading
  its words; `system_name`, what Setup calls the system; and, on a recording, `follows`: the event it follows,
  which `event` no longer says. They come after the keys there were, which are as they were, as are Discord's,
  Slack's and ntfy's messages.
- Built with trunk-recorder-plugin 0.21.0, Trunk Recorder Pro v0.6.0's: TETRA systems, their voice
  mode and codec are read by name. Needs Trunk Recorder Pro newer than v0.5.3, as before.

## [0.2.4]

- Built with trunk-recorder-plugin 0.20.0, so it keeps working when a later recorder adds a kind of system,
  a reason or a mode it doesn't know. Needs Trunk Recorder Pro newer than v0.5.3.

## [0.2.3]

- Built with trunk-recorder-plugin 0.19.0 from crates.io (it was built from Trunk Recorder Pro v0.2.10's
  SDK 0.7.0): needs Trunk Recorder Pro newer than v0.5.3. A radio's emergency alarm is read as the SDK's
  `UnitWhat::EmergencyAlarm`. A tone's `detail` now also has the recorder's `system_id` (and `site`,
  `site_id` where a site heard it), as the recorder sends them.

## [0.2.2]

- Rules take exclude lists: **Not these talkgroups** (`excludeTalkgroups`) and **Not these radios**
  (`excludeUnits`), as numbers, ranges and patterns like the include lists. One listed in both is
  left out, so `"excludeTalkgroups": ["29008"]` alone is every talkgroup but 29008. The include
  lists are now titled **Only these talkgroups** and **Only these radios**; their keys are the same.

## [0.2.1]

- Moved to [TrunkRecorder](https://github.com/TrunkRecorder/trunk-plugin-notify), for the plugin
  store. Built from Trunk Recorder Pro v0.2.10 (SDK 0.7.0), the first release it fully works with.

## [0.2.0]

- For Trunk Recorder Pro with its in-band signalling restructure: tones arrive as `tone_pattern`
  events (`tone` before), KNOX digits as a `knox` flag (no `KNOX ` prefix), and talkgroup and radio
  lists use the recorder's own matcher. A tone typed into a rule is `{ "pattern": "digits",
  "digits": "072864", "knox": true }` for KNOX.
- The Notify button is on each signal in Setup, where signals are now edited.
- A rule is sent when it's heard, when the call it was on ends, or both (`send`), and with the
  call's recording when the call ends (`recording`). "Then the recording" (`followUp`) is now `send:
  both` with `recording`: set it again on rules that had it.
- Built from Trunk Recorder Pro's main (SDK 0.7.0) until that SDK is on crates.io.

## [0.1.0]

The first release: notifications as a plugin for Trunk Recorder Pro.

- Rules over a system's signals (named pages, sirens, DTMF and KNOX strings, Morse IDs), any tone
  heard (by kind, or particular tones typed in, with ▶), emergencies (a call or a radio's alarm),
  calls beginning, and new talkgroups and radios; narrowed by system, talkgroup, radio and
  encryption, with a cooldown, your own title and message
- Discord embeds, Slack blocks, ntfy, the notification's JSON or a body of your own; commands with
  the notification on stdin and `TRP_*` variables
- Then the recording: once the call is saved, its audio as a file to Discord and ntfy, inline in
  JSON, as `TRP_AUDIO` to commands, and a link where one can't go
- Send a test and Send a test recording on each destination
- Its own page in the recorder (under Plugins), a Notify button on each signal, and settings that
  take effect as they're edited
- Radios and talkgroups by name, as the recorder knows them

Needs a Trunk Recorder Pro with tone signals and plugin pages (SDK 0.6.0); built against the branch
that brings them until that SDK is published.
