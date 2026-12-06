# Example messages

## The notification (format `json`)

What a webhook in the JSON format is sent, and what a command gets on stdin. `event` is
`signal`, `tone`, `emergency`, `call`, `new_talkgroup`, `new_radio`, `control_channel`, `page`, `recording` (a call's
recording, following a notification about it) or `test`. `severity` says how serious it is, for
routing it without reading the words: `critical` (an emergency), `high` (a signal, a control
channel lost or back), `normal` (a tone, a call, a page) or `info` (a new talkgroup or radio, a test). `system_name` is what Setup calls the
system, left out when it has no name.

```json
{
  "id": 3,
  "rule": "Fire pages",
  "event": "signal",
  "title": "LOCALTOWN FIRE PAGE",
  "short_name": "wood",
  "talkgroup": 1,
  "alpha_tag": "Fire Dispatch",
  "unit": 1675303,
  "unit_tag": "Engine 4",
  "signals": ["wood:FD_PAGE"],
  "text": "wood:FD_PAGE on TG 1 Fire Dispatch",
  "call_num": 18233,
  "time": 1792687369.42,
  "detail": {
    "short_name": "wood",
    "system_id": 1,
    "call_num": 18233,
    "talkgroup": 1,
    "alpha_tag": "Fire Dispatch",
    "src_tag": "Engine 4",
    "time": 1792687369.42,
    "pattern": "two_tone",
    "tones": [467.13, 1032.3],
    "lengths": [1.0, 3.02],
    "format": "Quick Call II",
    "pos": 2.14,
    "len": 4.02,
    "src": 1675303,
    "origin": "audio",
    "text": "two-tone 467.13 → 1032.3 Hz, 1 + 3.02 s (Quick Call II)",
    "signals": ["FD_PAGE"]
  },
  "severity": "high",
  "system_name": "Wood County"
}
```

Its recording, when the rule is sent when the call ends (or both) **with the recording** (without
the recording, the same with the text ending "(call over, 21 s)" and no `url` or `audio`):

```json
{
  "id": 4,
  "rule": "Fire pages",
  "event": "recording",
  "title": "LOCALTOWN FIRE PAGE",
  "short_name": "wood",
  "talkgroup": 1,
  "alpha_tag": "Fire Dispatch",
  "unit": 1675303,
  "unit_tag": "",
  "signals": ["wood:FD_PAGE"],
  "text": "wood:FD_PAGE on TG 1 Fire Dispatch (recording, 21 s)",
  "call_num": 18233,
  "url": "http://100.64.0.5:8091/calls/wood/2026/10/22/1-1792687369_452562500.m4a",
  "time": 1792687369.42,
  "detail": { "path": "wood/2026/10/22/1-1792687369_452562500", "length": 21.4 },
  "severity": "high",
  "system_name": "Wood County",
  "follows": "signal",
  "audio": { "name": "1-1792687369_452562500.m4a", "type": "audio/mp4", "base64": "AAAAHGZ0eXBNNEEg…" }
}
```

`follows` is the event the recording follows, which `event` no longer says; `severity` is that
event's. `url` is there when **Link recordings from** is set; `audio` in what JSON webhooks are sent (a
command gets the file as `TRP_AUDIO` instead).

A page (`page`): `capcode` and `message` (empty for a tone-only page), and the page itself in
`detail`:

```json
{
  "id": 7,
  "rule": "Station 4",
  "event": "page",
  "title": "Station 4 page",
  "short_name": "paging",
  "talkgroup": null,
  "alpha_tag": "",
  "unit": null,
  "unit_tag": "",
  "text": "Page 1234567: STRUCTURE FIRE 12 MAIN ST",
  "call_num": null,
  "time": 1796566723.49,
  "detail": {
    "protocol": "pocsag",
    "baud": 1200,
    "address": 1234567,
    "function": 3,
    "format": "alpha",
    "text": "STRUCTURE FIRE 12 MAIN ST",
    "freq": 152007500.0,
    "path": "paging/2026/12/6/0-1796566723_152007500",
    "transmission_id": "t-1796566723-0"
  },
  "severity": "normal",
  "capcode": 1234567,
  "message": "STRUCTURE FIRE 12 MAIN ST"
}
```

## Discord

An embed, coloured by event (signal orange, emergency red, tone blue, recording green, new purple,
control channel brown).
A recording's audio is attached as a file (multipart, the JSON as `payload_json`).

```json
{
  "username": "Trunk Recorder Pro",
  "embeds": [
    {
      "title": "LOCALTOWN FIRE PAGE",
      "description": "wood:FD_PAGE on TG 1 Fire Dispatch",
      "color": 16485376,
      "timestamp": "2026-10-22T13:22:49Z",
      "fields": [
        { "name": "System", "value": "wood", "inline": true },
        { "name": "Talkgroup", "value": "1 Fire Dispatch", "inline": true },
        { "name": "Radio", "value": "1675303", "inline": true },
        { "name": "Signal", "value": "wood:FD_PAGE", "inline": true },
        { "name": "Tones", "value": "two-tone 467.13 → 1032.3 Hz, 1 + 3.02 s (Quick Call II)", "inline": true }
      ],
      "footer": { "text": "Trunk Recorder Pro · Fire pages" }
    }
  ]
}
```

## Slack

```json
{
  "text": "LOCALTOWN FIRE PAGE: wood:FD_PAGE on TG 1 Fire Dispatch",
  "blocks": [
    { "type": "section", "text": { "type": "mrkdwn", "text": "*LOCALTOWN FIRE PAGE*\nwood:FD_PAGE on TG 1 Fire Dispatch" } },
    { "type": "context", "elements": [{ "type": "mrkdwn", "text": "*System:* wood   *Talkgroup:* 1 Fire Dispatch   *Signal:* wood:FD_PAGE" }] }
  ]
}
```

## ntfy

The words as the body, with the title and the rest in the URL's query: `title`, `tags` (`bell`,
`rotating_light`, `speaker`, `new`, `warning` for a control channel, `pager` for a page, or `radio`), `priority=high` for signals and emergencies, and
`click` (the recording's link). A recording's audio is sent as the attachment, the words then as
`message` and the file's name as `filename`.

## Commands

The notification's JSON on stdin, and:

| Variable | |
| -------- | - |
| `TRP_TITLE` | `LOCALTOWN FIRE PAGE` |
| `TRP_TEXT` | `wood:FD_PAGE on TG 1 Fire Dispatch` |
| `TRP_RULE` | `Fire pages` |
| `TRP_EVENT` | `signal` |
| `TRP_SYSTEM` | `wood` |
| `TRP_TALKGROUP` | `1` |
| `TRP_UNIT` | `1675303` |
| `TRP_CAPCODE` | A page's capcode: `1234567` |
| `TRP_MESSAGE` | A page's message |
| `TRP_SIGNALS` | `wood:FD_PAGE` |
| `TRP_URL` | a recording's link |
| `TRP_AUDIO` | a recording's audio file (removed when the command ends) |
