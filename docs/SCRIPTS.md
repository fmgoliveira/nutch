# Script widgets and the hook endpoint

Custom widgets without plugins (D16): a program prints JSON, or posts it to a local port.

## A widget

```yaml
scripts:
  - id: processes            # letters, digits, - and _; not one of Nutch's own widget names
    command: powershell -NoProfile -ExecutionPolicy Bypass -File processes.ps1
    mode: interval           # interval | stream
    interval: 30s            # interval mode; at least 1s
    render: text             # text | ring | icon
    slot: right              # left | center | right: joins that slot on every profile
    view: system             # also a tile of the System view
hooks: { enabled: false, port: 18923 }
```

- Instead of `slot`, a profile may list the `id` in `compact.left`, `center` or `right`, to place it exactly.
- `command` is started directly, without a shell and without a window. The program may be quoted; the rest of the line reaches it as written. Environment variables are not expanded. Relative paths start at the folder of the config file.
- `interval` mode runs the command only while its slot or tile is on screen, and ends a run after 30 s. `stream` mode keeps it running and reads one message per line; if it exits it is started again after 1 s, doubling to 30 s.
- Every process, and whatever it starts, is ended when the config changes or Nutch exits.
- A script without `command` is fed only by the hook endpoint.

## The message

One JSON object: the whole output of a run, or one line of a stream.

```json
{ "text": "42", "value": 42, "icon": "E9D9", "tooltip": "processes",
  "activity": { "title": "Build finished", "body": "2 warnings", "duration_ms": 4000 } }
```

| Key | Meaning |
|---|---|
| `text` | What `render: text` shows. Without it, the value as a percentage. |
| `value` | 0 to 100. What `render: ring` fills, in the state colors past the thresholds. |
| `icon` | A Segoe Fluent Icons code point in hex, such as `E706`. `render: icon` shows only this. |
| `tooltip` | The caption of the System view tile. The closed island has no tooltips. |
| `activity` | A popup: `title`, optional `body` (a second line) and `duration_ms` (500 to 60000). |

Each message replaces what the widget showed; a message with only `activity` leaves it as it is. The widget is hidden until its first message. Output that is not such an object is logged and ignored. Print UTF-8 if you use characters outside ASCII (`[Console]::OutputEncoding = [Text.Encoding]::UTF8` in PowerShell).

The popup is the `script` kind under `activities:` (default: on, 2.5 s, priority 2); `duration_ms` replaces the duration.

## PowerShell example

[`examples/scripts/processes.ps1`](examples/scripts/processes.ps1), copied next to the config file:

```powershell
$count = (Get-Process).Count
@{ text = "$count"; icon = 'E9D9'; tooltip = 'processes' } | ConvertTo-Json -Compress
```

A stream is a loop that prints a line when something changes:

```powershell
while ($true) {
    @{ text = (Get-Date -Format ss) } | ConvertTo-Json -Compress
    Start-Sleep -Seconds 1
}
```

## The hook endpoint

With `hooks.enabled: true` Nutch listens on `127.0.0.1:<port>` and nowhere else.

| Request | Body | Effect |
|---|---|---|
| `POST /activity` | a message with `activity` | shows the popup |
| `POST /widget/<id>` | any message | updates the script widget `id` |

`POST /claude` takes a Claude Code hook's stdin JSON as it is and feeds the Claude view (D27). Of it Nutch keeps the session id, the folder name of `cwd`, the tool's name, the file name or the first 40 characters of the command, and the processes the caller runs under; prompts and the rest of a tool's input are read past, never stored or logged. Its body may be up to 16 MiB.

The settings app (Widgets, Claude, "Connect Claude Code") puts this command on `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Notification`, `Stop` and `SessionEnd` in Claude Code's `settings.json` (a copy goes to `settings.json.nutch-backup` first), and "Disconnect" takes only these out again:

```
curl -s -m 1 -X POST http://127.0.0.1:18923/claude --data-binary @- || true
```

It answers `204` when taken, `400` for a body it cannot use, `404` for an unknown path or id. Requests from web pages are refused (`403`): any with an `Origin` header, or whose `Host` is not `127.0.0.1` or `localhost`. Any program running on the machine can call it; there is no authentication.

```powershell
curl.exe -X POST http://127.0.0.1:18923/activity -d '{"activity":{"title":"Hello"}}'
```

```powershell
Invoke-RestMethod -Method Post -Uri http://127.0.0.1:18923/widget/processes -Body (@{ text = '7' } | ConvertTo-Json)
```

## Claude Code hook example

In `~/.claude/settings.json`, show a popup when Claude Code finishes or waits for you:

```json
{
  "hooks": {
    "Stop": [
      { "hooks": [ { "type": "command",
        "command": "curl -s -m 2 -X POST http://127.0.0.1:18923/activity -d '{\"activity\":{\"title\":\"Claude Code\",\"body\":\"Finished\"}}'" } ] }
    ],
    "Notification": [
      { "hooks": [ { "type": "command",
        "command": "curl -s -m 2 -X POST http://127.0.0.1:18923/activity -d '{\"activity\":{\"title\":\"Claude Code\",\"body\":\"Waiting for you\"}}'" } ] }
    ]
  }
}
```
