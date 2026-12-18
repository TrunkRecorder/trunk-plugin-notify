# Notifications for Trunk Recorder Pro

Tells you when something happens on the radio: a fire page goes out, a siren is set off, a radio
sends an emergency alarm, a talkgroup is heard for the first time, a pager is paged. Rules say what to watch for;
destinations say where word goes: Discord, Slack (webhook or app), ntfy, any webhook, or a command on the
recorder's computer. A call's recording can follow.

## Features

- Rules over a system's **signals** (named pages, sirens, DTMF strings, Morse IDs), any **tone
  pattern**, **emergencies** (a call flagged emergency, or a radio's alarm), **calls** beginning,
  and **new talkgroups** and **radios**
- **Pages** the [Pager plugin](https://github.com/TrunkRecorder/trunk-plugin-pager) decodes (POCSAG,
  FLEX), by capcode and by words in the message, with the capcode, message and the rest of the page in
  what's sent: a PagerMon-style feed to any webhook
- Narrowed by system, talkgroup, radio, capcode and encryption; a cooldown so a rule fires once per event
- Your own title and message ("LOCALTOWN FIRE PAGE"), with placeholders
- Discord embeds, Slack blocks, ntfy (title, priority, click-through), the notification's JSON,
  or a body template of your own; headers for tokens
- Commands, given the notification on stdin and as `TRP_*` variables
- **Sent when it's heard, when the call ends, or both**, and **with the recording** when the call
  ends: a file for Discord, ntfy and Slack apps, inline for JSON webhooks, a file's path for commands, a link
  where a file can't go
- **Send a test** and **Send a test recording** on each destination
- Its own page in the recorder's interface, and a **Notify** button on each signal

Needs Trunk Recorder Pro newer than v0.5.3. Built with plugin SDK 0.21.0, as in v0.6.0.

## Install

In Trunk Recorder Pro, open **Plugins**, choose **Install from GitHub…**, and enter
`TrunkRecorder/trunk-plugin-notify`. Turn it on: **Notifications** appears in the navigation.

To build it yourself:

```sh
cargo build --release
```

and add `target/release/notify` with **Add from a file…**.

## Signals

A signal is a tone pattern a system sends, with a name: `FD_PAGE`, `SIREN_SIGNAL_1`. They're
made in the recorder: in Setup, each system's **Signals** (type one in from a paging list), or
**Add** on a pattern heard on its **Tones** card (Radio system tab). Each signal's **Notify** button
there adds a rule for it here and opens this page.

## Configure

| Setting | Key | Description |
| ------- | --- | ----------- |
| Rules | `rules` | What to watch for, and where to send word (below) |
| Destinations | `destinations` | Where rules send word (below) |
| Link recordings from | `recorderAddress` | The recorder's address as people reading notifications reach it (`http://100.64.0.5:8091`): recordings are linked from it ([below](#recordings)) |

### Rules

Every condition a rule sets has to hold; one left empty is any. For "this or that", make two.

| Setting | Key | Default | Description |
| ------- | --- | ------- | ----------- |
| Name | `name` | | What it's called; the title when it has none |
| On | `enabled` | `true` | |
| When | `event` | `signal` | `signal`, `tone` (a tone is heard), `emergency`, `call`, `new_talkgroup`, `new_radio`, `control_channel` (a site's control channel is lost, or back: [below](#control-channels)) or `page` (a page is decoded: [below](#pages)) |
| Systems | `systems` | | Short names |
| Sites | `sites` | | `control_channel`: site names, as Setup has them (a system of one site: its short name); empty: any |
| Under, % of its usual rate | `belowPct` | `60` | `control_channel`: lost under this share of the site's usual rate ([below](#control-channels)) |
| For at least, s | `forS` | `60` | `control_channel`: how long it lasts before it's lost, and before it's back |
| Say when it's back | `sayBack` | `true` | `control_channel`: a second message when it has recovered |
| Signals | `signals` | | `signal`: which, as `system:ID` (an `ID` alone: any system's) |
| Kinds of tone | `patterns` | | `tone`: `two_tone`, `long`, `hi_low`, `pulsed`, `digits` (DTMF), `knox`, `morse`, `sequence`, `beep` |
| Tones | `tones` | | `tone`: particular tones, typed in ([below](#tones-typed-in)); empty: any tone of those kinds |
| Only these talkgroups | `talkgroups` | | Numbers, ranges (`1000-1099`) and patterns (`507*`); empty: any |
| Not these talkgroups | `excludeTalkgroups` | | The same; one listed in both is left out |
| Only these radios | `units` | | The same, for radio IDs |
| Not these radios | `excludeUnits` | | The same; one listed in both is left out |
| Only these capcodes | `capcodes` | | `page`: the pagers it's for (POCSAG's RIC, FLEX's capcode): numbers, ranges and patterns, as talkgroups; empty: any |
| Not these capcodes | `excludeCapcodes` | | `page`: the same; one listed in both is left out |
| Containing | `words` | | `page`: words or phrases, any of which the message has in it (any case); empty: any message, tone-only pages too |
| Encryption | `encrypted` | `either` | Calls: `either`, `encrypted` or `clear` |
| Not again within, s | `cooldownS` | `60` | Once for the same system, talkgroup and signal (or pattern) in this long; a control channel's, once for the same site lost (or back); a page's, once for the same capcode and message (a page sent twice is told once) |
| Title | `title` | | The headline. Placeholders: `{system}` `{site}` `{talkgroup}` `{alpha_tag}` `{unit}` `{unit_tag}` `{signals}` `{capcode}` `{message}` `{text}` `{rule}` `{event}` |
| Message | `message` | | The words; empty: what happened. The same placeholders |
| Send | `send` | `heard` | `heard` (at once), `call_end` (when the call it was on ends) or `both`. A radio's alarm, on no call, is sent at once ([below](#when-the-call-ends)) |
| With the recording | `recording` | `false` | The message when the call ends carries its audio ([below](#recordings)) |
| Include subsequent transmission call audio | `includeSubsequentTransmission` | `false` | For a short signal or tone recording, add a link to the next transmission ([below](#split-dispatches)) |
| Minimum duration for a complete dispatch, s | `minimumDispatchS` | `8` | Look for the next transmission when the initial recording is shorter than this |
| Send to | `to` | | Destinations, by name |

### Tones typed in

A rule for "a tone is heard" can name particular tones: a page from a paging list that hasn't been
heard on the air yet, say a Quick Call II pair at 313.0 and 1642.0 Hz. The page asks for what each kind
needs: a page's tone A and tone B, a long tone's one tone, DTMF or KNOX digits, a Morse ID's text,
and lengths only where they're played (▶ plays it; pressed again, stops). In the settings each is
`pattern`, `tonesHz` (A then B for a page), `digits` (Morse: the text), `knox` (KNOX digits) and
`lengthsS` (not matched, since pagers vary them).

A tone heard counts as one typed in as the recorder counts a signal: within ±1.5 % of it when it's
measured in the audio (P25 Phase 1, analog), and within 15.7 Hz + 0.5 % when a P25 Phase 2 tone
frame names it (those name tones only to the nearest 31.25 Hz). **Extra tolerance, %**
(`extraTolerancePct`) widens both by that much. The page says what it comes to, in Hz, for the
tones typed in. Digits and Morse match exactly.

Tones a system sends that are named in the recorder are its **signals**: "a signal is heard".

A new talkgroup or radio is one first heard after this plugin has known the system an hour, so
starting with a new system doesn't announce everything on it. What's been heard is kept in the
plugin's data folder.

### Control channels

"A control channel is lost (or back)" watches each site's control channel in the recorder's status,
which comes every few seconds. A site is **lost** when it has no control channel (the recorder is
searching for one) or decodes nothing on it, or when it decodes fewer messages a second than **Under, % of its usual rate**
of its usual rate (60 %: where the web interface warns), and that has lasted **For at least, s**. It's
**back** once it has been doing well again as long, and the message says how long it was lost:

> Control channel lost: metro north, 851.0125 MHz: 3.0 msg/s, usual 130
>
> Control channel back: metro north, 851.0125 MHz: 128 msg/s, after 12 min

A site's usual rate is learned by the plugin: what it decodes in its first five minutes, then over
about an hour of doing well. A rate under 80 % of the usual one isn't learned from, so a site that
stays poor doesn't come to look usual; a lasting change (a control channel moved) is learned again
when the plugin next starts. A site searching, or decoding nothing, from the start is lost without one. A radio that stops
sending is timed too: the recorder's status time stands still then, so the plugin's own clock counts. Each site is lost
and back on its own, so one rule can watch every site of every system.

The notification's `detail` has `state` (`lost` or `back`), `rate`, `usual`, `controlChannelHz` and,
when it's back, `lostForS`.

### Pages

"A page is decoded" takes the pages the [Pager plugin](https://github.com/TrunkRecorder/trunk-plugin-pager)
decodes on a paging channel (it must be installed and on). A rule picks pages by **capcode** and by
**words** in the message:

> Station 4 page: Page 1234567: STRUCTURE FIRE 12 MAIN ST

The notification has `capcode` and `message` (empty for a tone-only page) beside the usual keys, and
its `detail` is the page as the Pager plugin made it: `protocol` (`pocsag` or `flex`), `baud`,
`address`, `function` (POCSAG), `format`, `text`, `errors`, with the channel's `freq`, the call's
`path` and `transmission_id`. The title and message take `{capcode}` and `{message}`; so does a
webhook's own body, for a feed shaped as another service wants it:

```json
{ "address": "{capcode}", "message": "{message}", "source": "{system}" }
```

The recorder passes a page on once its call is over and saved, so a page is sent then, whatever
**Send** says, and has no recording.

### Destinations

| Setting | Key | Description |
| ------- | --- | ----------- |
| Name | `name` | What rules send to it by |
| Kind | `type` | `webhook`, `slack` (a Slack app) or `command` |
| Format | `format` | Webhooks: `json` (the notification), `discord`, `slack` or `ntfy` |
| URL | `url` | Webhooks: where to |
| Method | `method` | Webhooks: empty for POST |
| Headers | `headers` | Webhooks: one a line, `Authorization: Bearer abc` |
| Own body | `body` | Webhooks: a template in place of the format: `{title}` `{text}` `{rule}` `{event}` `{system}` `{talkgroup}` `{alpha_tag}` `{unit}` `{signals}` `{capcode}` `{message}` `{url}` `{subsequent_url}` `{playback_url}` `{json}`. One that begins `{` is sent as JSON, its values escaped |
| Bot token | `token` | Slack apps: the app's bot token (`xoxb-…`), with the `chat:write` scope, and `files:write` to send recordings |
| Channel | `channel` | Slack apps: the channel's ID (`C0123456789`). The app must be in the channel (`/invite @app`). A name works for messages, but files need the ID |
| Command | `command` | Run by the shell, with the notification's JSON on stdin and `TRP_TITLE`, `TRP_TEXT`, `TRP_RULE`, `TRP_EVENT`, `TRP_SYSTEM`, `TRP_TALKGROUP`, `TRP_UNIT`, `TRP_SIGNALS`, `TRP_CAPCODE`, `TRP_MESSAGE`, `TRP_URL`, `TRP_SUBSEQUENT_URL` and, for a recording, `TRP_AUDIO`. It has 30 seconds |

### When the call ends

A rule sent **when the call ends** (or **both**) waits for the call the event was on to be over: a
page's notification goes once the dispatcher stops talking, with how long the call ran. A call that
isn't recorded is over when it ends; a recorded one when it's saved (or a minute after it ends, if it
never is, as one too short to keep). However many times a rule fires during one call (a page and its
warble), it sends one message when the call ends.

### Recordings

A rule **with the recording** sends its call-end message with the call's audio (M4A when another plugin has the recorder make one, else WAV; up to 8 MB):

| Destination | The audio |
| ----------- | --------- |
| Discord | Attached to the message |
| ntfy | The notification's attachment |
| JSON webhook | Inline: `audio` with its `name`, `type` and `base64` |
| Slack app (`slack`) | Uploaded to the channel as a file, the message as its comment |
| Slack webhook | A link only: Slack's incoming webhooks can't take a file |
| Own body | A link only (`{url}`) |
| Command | A file of its own, `TRP_AUDIO`, there while the command runs |

**Link recordings from** gives every recording notification a link to the call as well, and is the
only way a Slack webhook gets one: set it to the recorder's address as the people reading the notifications
reach it, such as its Tailscale address. The link plays the call for as long as the recorder keeps
its audio (Setup → Recording). Empty: no links.

A webhook or Slack app that can't be reached, or answers with a server error, is tried twice more (after 2 and
10 seconds). Email and many other services are reachable through an
[Apprise API](https://github.com/caronc/apprise-api) URL.

Recordings of calls decrypted with your keys are never sent or linked.

### Split dispatches

If a dispatcher unkeys after the tones and keys up again to speak, a signal or tone rule can put
links to both recordings in the same call-end notification. Set **Link recordings from**, choose
**When the call ends** or **Both**, turn on **With the recording**, then turn on
**Include subsequent transmission call audio** and choose **Minimum duration for a complete dispatch, s**.

When the initial recording's saved audio is shorter than that duration, Notify gives the next
separate call on the same system and talkgroup 60 seconds to start after the initial call ends.
For a recording with multiple Quick Call II groups, the threshold comparison discounts the tone
audio of extra groups. Time between and after the groups counts toward the threshold.
If the next call starts in time, Notify waits for TRP to save it. If time runs out or that call has
no available audio, Notify links the original recording. Calls at or above the threshold send once
the original recording is saved. **Both** also sends an immediate alert.

TRP's **Conversations** and **Call timeout** settings affect how transmissions are grouped and
when TRP saves a call. If TRP saves the tones and speech together, the threshold applies to the
duration of that entire recording.

The tone recording keeps its usual link and attachment. The subsequent transmission is a link.
JSON uses `url` and `subsequent_url`. Add `{subsequent_url}` to custom webhook templates to include the
second link. To show just one link in a custom template, use `{playback_url}`. It links to the
subsequent transmission when available and to the original recording otherwise. When there is a
follow-up recording, the message shows its duration. Commands receive the second link in their
JSON and as `TRP_SUBSEQUENT_URL`.

## What was sent

Each notification, and how each destination took it, is in the plugin's log on its page. How
each destination is doing (up, down, its last error) is on the recorder's **Health** page.

See [example messages](example_messages.md) for what each format sends.

## License

GPL-3.0-or-later, like Trunk Recorder.
