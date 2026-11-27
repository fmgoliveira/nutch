# Tasks

| # | Task | Phase | Area | Depends on |
|---|---|---|---|---|
| T01 | Scaffold the Cargo workspace and CI | 0 | infra | — |
| T02 | Per-monitor top-most island windows with Composition | 0 | render | T01 |
| T03 | Island shape with spring morphing | 0 | render | T02 |
| T04 | Acrylic glass surface | 0 | render | T03 |
| T05 | Hit-testing that follows the island shape | 0 | render | T03 |
| T06 | Text and icon rendering into composition surfaces | 0 | render | T03 |
| T07 | Perf harness and Phase 0 gate | 0 | infra | T04, T05, T06 |
| T08 | Config types, YAML loading, schema and hot reload | 1 | core | T01 |
| T09 | State store, provider contract and activity scheduler | 1 | core | T08 |
| T10 | Island state machine and input wiring | 1 | core | T05, T09 |
| T11 | Content layers, compact slots and cross-fades | 1 | render | T06, T10 |
| T12 | Expanded views pager and carousel indicator | 1 | render | T11 |
| T13 | Fullscreen hide and edge reveal | 1 | providers | T10 |
| T14 | Clock widget | 1 | widgets | T11 |
| T15 | GlazeWM workspaces | 1 | widgets | T11 |
| T16 | Active window | 1 | widgets | T11 |
| T17 | Ghost, drag-through and stash | 1 | core | T10, T05 |
| T18 | Media (SMTC): compact chip, activity and Home tile | 1 | widgets | T11, T12 |
| T19 | Audio and brightness HUD | 1 | widgets | T11, T09 |
| T20 | Battery and power | 1 | widgets | T11, T09 |
| T21 | Wi-Fi and network | 1 | widgets | T11 |
| T22 | Bluetooth | 1 | widgets | T11, T09 |
| T23 | Keyboard language | 1 | widgets | T11 |
| T24 | Monitor profiles | 1 | core | T08, T11 |
| T25 | Nutch tray icon, autostart and single instance | 1 | infra | T02 |
| T26 | Settings app shell: Appearance, Behavior, Monitors | 1 | settings | T08, T24 |
| T27 | Calendar tile in Home view | 2 | widgets | T12, T14 |
| T28 | CPU and RAM stats with System view | 2 | widgets | T12, T09 |
| T29 | GPU stats (Intel + NVIDIA) | 2 | widgets | T28 |
| T30 | Disk and network traffic | 2 | widgets | T28 |
| T31 | Weather (Open-Meteo) with automatic location | 2 | widgets | T12 |
| T32 | Claude usage widget | 2 | widgets | T11, T09 |
| T33 | Script widgets and local hook endpoint | 2 | core | T11, T09 |
| T34 | Settings: Layout and Widgets pages | 2 | settings | T26, T31, T33 |
| T35 | Controls view | 3 | widgets | T12, T19, T20, T21, T22 |
| T36 | Notifications: package identity, Inbox view and toast activity | 3 | widgets | T12, T09 |
| T37 | Update check (winget, scoop, Windows Update) | 3 | widgets | T12 |
| T38 | Research: hosting system tray icons | 3 | research | T12 |
| T39 | Tray view | 3 | widgets | T38 |
| T40 | Packaging, installer and auto-start | 3 | infra | T25, T36 |
| T41 | Themes: milky glass and graphite | 4 | render | T04, T26 |
| T42 | Per-app strip mode | 4 | render | T13 |
| T43 | Reduced motion and motion scale | 4 | render | T03, T11 |
| T44 | File shelf: catch zone and drop target | 5 | core | T10, T17 |
| T45 | Shelf view and drag-out | 5 | widgets | T12, T44 |
| T46 | Claude Code sessions: hook route and reducer | 5 | core | T33 |
| T47 | Claude view, compact state and popups | 5 | widgets | T12, T32, T46 |
| T48 | Call detection, mute hotkey and compact chip | 5 | widgets | T11, T19 |
| T49 | Call view: mute tile and device pickers | 5 | widgets | T12, T48 |
| T50 | Modern tray and island menu | 5 | infra | T25 |
| T51 | Album color on the accent | 5 | render | T18 |
