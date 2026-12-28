# Design system

Values live in `docs/design/tokens.yaml`. This file describes how to use them. The live reference is `docs/blueprint.html` (open in a browser; hover the island, scroll over it).

## Principles

1. **Glass, not chrome.** One acrylic surface, a hairline stroke, a 1 px top highlight. No borders inside, separation comes from `tile` fills and spacing. The `hyperglass` theme is calmer and darker: vivid colors behind a near-black tint, flat faint cards, a slight bend over the outer `color.glass.lens.width`, and in place of the hairline one thin rim (`color.glass.rim`) lit from the upper left and again, fainter, at the lower right. Accents are kept light there (`color.accent_least`), with dark ink on a solid one, so that what is on stands out over a white window (D48).
2. **Icons over words.** Labels are icons (Segoe Fluent Icons). Text is only for values.
3. **Comfortable spacing.** 16 px island padding, 12 px gaps, 4 px grid.
4. **Motion is physical.** Shape changes are springs; opacity and color are short eases. Everything is interruptible.
5. **Color means something.** Accent marks active/on. `state.*` marks thresholds. Nothing else is colored except album art.

## States and geometry

| State | Size | Radius | Content |
|---|---|---|---|
| Compact | h 36, w = content (300–440) | 18 | Slots left / center / right |
| Peek | Compact + `peek_grow` on each side | h/2 | Compact content, unchanged |
| Activity | h 44 (one line) or 72 (two lines), w ≤ 440 | h/2 | Activity layout |
| Expanded | 640 × content (240–440) | 30 | Page + indicator |
| Ghost | Current size | current | Whole island at `ghost_opacity`, click-through |
| Stashed | Slides up by its height + offset + shadow | — | — |
| Hidden | Opacity 0, no hit region | — | — |

Floating shape: all four corners rounded, `offset_top_floating` from the top edge. Notch shape (setting): offset 0, with straight sides going into the screen edge. Only the push bulge curves outward there, with radius `radius.notch_flare`.

## Settings app

Laid out like Windows 11 Settings: a page list with icons on the left, then a title and grouped cards. Each row is an icon, a name, a short explanation and its control (switch, segmented choice for up to three values, dropdown, slider or hotkey recorder). It wears the island's look: acrylic behind one tinted sheet of glass, cards as tiles without borders, pill controls, ink-colored sliders and switches, and the stretched indicator dot on the open page. Appearance opens with a drawing of the island. Layout edits one profile at a time: widgets are dragged between the three slots and a tray of unused ones, and views are switched on and ordered with arrows. Widgets has a page per `widgets` block, the script widgets and the hook endpoint, and searches Open-Meteo for a weather place. Activities has a card per popup.
- **Widgets** is a list of pages in four cards (closed island, views, what is going on, more), 48 px a row: icon, name, a line about it and a chevron. The title of a page reads "Widgets", a chevron and its name, and "Widgets" or the mouse's back button leads back. A new widget gets a page of its own, not a card on another's.

## File shelf

- **Catch zone:** while a file drag is on and the pointer is within `widgets.shelf.radius` of the island, the island morphs (`spring.morph`) to the two-line activity size, 440 × 72: a drop glyph and the number of files dragged. Over the island itself the prompt takes `tile.hover_opacity`. It never expands. Leaving the zone springs it back.
- **Drop:** the `shelf.added` popup (file icon 34 px r10, count) and back.
- **Compact:** a shelf glyph with the count in the right slot while the shelf holds files.
- **Shelf view:** a grid of 48 px tiles (thumbnail or file icon, r10) with the file name as a one-line `caption` under it, 5 per row, then a clear tile. Hover shows a remove glyph in the tile's corner. The view exists only while the shelf holds files.

## Phone

- **Phone view:** three cards (`tile`, radius `concentric`), 12 px apart, as on Home. It exists only while a phone is linked, and gets 2 to 4 lines tall.
  - Left, 176 px: a drawn phone (60 × 116 px, a 2 px line in `ink.secondary`) whose screen fills from the bottom with the battery level (`accent.soft`; `state.good` with a bolt while charging, `state.warn` and `state.crit` when low), moving with `spring.morph`, and the percent on it in `title`. Under it the name in `title`, then the network and four signal bars in `caption`. A gear in the corner opens the Phone page. Out of reach, the phone is drawn at half strength and the line says so.
  - Right, on top: Ring, Send clipboard, Send files and Join hotspot as 40 px circles with an 18 px icon over a `caption`; `track` on hover.
  - Right, below: 48 px lines with a 32 px icon (r10), a title over a `caption`, and the time or buttons at the end: the call with a silence button, files on their way with their percent, the music with its buttons, then the 6 newest notifications and texts together. A click opens one of these. More than 4 lines scroll.
  - An iPhone that only tells its notifications, over Bluetooth, has no round buttons: the list takes the whole right side, 4 lines tall.
- **Opened in its place:** a sheet like the grown Wi-Fi card, without a surface of its own, with a conversation (own messages at the right on `accent.soft`, the others at the left on a tile, up to 80% wide) or a notification (its text, its buttons as pills, a reply line). The back button returns.
- **Linking:** in the settings app, on its Phone page: the steps, then the phones found with a button each, then the 8-character code as the title of a row with yes and no. Linked phones are listed there and unlinked with a second click.
- **Prompt:** the file drag's prompt says `2 files to <phone>` with the phone glyph while the phone's key is held, and `<phone> is away: to the shelf` when it cannot go.
- **Compact:** `phone_battery` is the phone glyph with the percent (`state.*` when low, `state.good` while charging); `phone_badge` a message glyph with the count. Both are gone while the phone is out of reach.
- **Popups:** a notification as Windows' own; the battery as one line in `state.warn` or `state.crit`; calls, pairing and files as cards of two lines.

## Claude view

- **Compact:** the `claude` ring sweeps (a short arc rotating, Composition keyframes) while any session works; a 6 px `state.warn` dot sits on it while one needs you.
- **Cards:** up to 4, each a `tile` card (52 to 68 px) with a 36 px status circle (working: the tool's icon inside a sweeping accent ring; needs you: solid `state.warn`; idle: a muted check), the project name in `body` over the action or reason in `caption` (`state.warn` while it needs you), and the time since the prompt in a pill. At the bottom, two tiles side by side for the 5 h and 7 d usage: the name, the figure in `display_md` and a 4 px bar (color by threshold).
- **Popups:** `claude.needs_you` and `claude.done`: the Claude glyph, the project as title, the reason as the muted second line (72 px).

The forecast of a limit follows its name as a `note` in `ink.quiet`, here and on the System view's tile: the name and the figure come first, and the figure's color is the warning.

## Timer view

- **Dial:** a tile 200 px wide with the accent as a soft light behind a 166 px ring, 8 px thick with round ends, running from the accent to a lighter one (in glass themes both are lifted, to stand out over a white window). Idle it is full, around the parts of the length in `display_xl` (minutes and seconds; from an hour up also hours, in `display_md`), each with an arrow over and under it. The part being typed stands on `accent.soft`. Running, the lit part starts at the top and its far end moves back to it as one Composition animation, around the time left and the whole length as a `caption`.
- **Buttons:** three rows beside the dial. Idle: the presets (40 px pills, the chosen one on `accent.soft`), Start (48 px, accent), and a card with a round icon that starts a focus session. Running: +1 min and Stop, Pause or Resume (accent), and the card saying what runs and when it ends. The large button never moves; the content fades and the ring springs in when a timer starts or ends.
- **Compact:** the glyph (timer, focus or break) and the time left beside the clock while one runs; the secondary ink while paused.

## Popups to use

Login codes, screenshots and finished timers stay under the pointer and take a click. Code: the code in `display_lg`, under it the sender and "Click to copy", then "Copied" for a second, in `caption`. Screenshot: its picture within 48 px (radius `control`), a title and a `caption`. Timer: a glyph on a tile beside two lines.

## Call mode

- **Compact chip:** joins a slot during a call (`widgets.call.slot`, centre by default, after the clock, which stays; on the left or right, at the end nearest the centre): mic glyph + timer (`compact` type, tabular figures). Live: glyph `state.good`. Muted: mic-off glyph `state.crit` and the island stroke cross-faded to `state.crit` at 60%. No words.
- **Call view:** left column, the timer in `display_lg` over a 96 px round mute tile (`tile`; `state.crit` fill when muted, mic-off glyph). Right column, two rows (output, input): icon, device name, chevron; the chevron opens the device list in place inside the tile. A slider under each. The call app's icon and name as a `caption` at the bottom.
- **Popups:** `call.started` (app icon + name), `call.ended` (call length).

## Privacy dots

6 px dots, 5 px apart like the workspace dots, in one compact slot (`widgets.privacy.slot`, right by default, at the end nearest the centre): camera `state.good`, microphone `state.warn`, no words. During a call the call chip stands for the call's microphone, so only the camera's dot joins it. **Hover:** resting on the dots for `behavior.hover_delay` (or a click, at once) morphs the island (`spring.morph`) to the activity size with a row per dot: the dot, "Camera" or "Microphone" in `body`, and the apps in the secondary ink. It goes back when the pointer leaves the dots' place. **Popup** (`privacy.started`): app icon + name over "Camera", "Microphone" or "Camera and microphone"; with several apps, "Camera: …" over "Microphone: …".

## Menu

The tray and right-click menu: a separate popup with the island's glass, radius `concentric`, 8 px padding, rows 32 px tall (Fluent icon 16 px, 12 px gap, label `body`), hover as `tile`, separators are 8 px of space. Opens with `spring.pop` from the corner nearest the pointer.

## Getting out of the way

- **Ghost:** hold the modifier (default Alt) while the pointer is over the island. It fades to `ghost_opacity` and lets clicks through; it comes back once the modifier is released and the pointer has left.
- **Alt caveat (D18):** Nutch only reads the keyboard. Some applications show or focus their menu bar when Alt is pressed and released alone. There is no workaround; use Ctrl or Shift as the modifier if it bothers you.
- **Drag-through:** while something is dragged from another window across the island, it ghosts, and comes back when the pointer leaves it or the button is released.
- **Stash:** the stash hotkey slides every island above the screen edge, and the hotkey again brings it back. Pushing the pointer against the top centre also pulls it out: the screen edge gives way, a bulge of glass sagging out of it with the notch's curved corners, deeper and wider but ever more reluctant for `behavior.reveal_delay`, and then it springs into the island. Letting go early snaps the edge flat. It goes back after the pointer leaves, and does not open on hover during that visit. A popup (volume, brightness, lock keys, scripts and the rest) still comes out of the stash for its duration and the island goes back after it; hovering it opens nothing, a click or the open hotkey brings the island back for good. Hiding for a fullscreen app still hides popups.

## Strip

While an app with a `strip` rule is in front, the island is a `size.strip` pill (120 × 4 px) at the usual offset. Its only content is a line filling it: the accent color, as far as the playing media has got over the `track` color, or all of it when nothing plays. It takes no mouse. Pushing against the top edge gives way as for a stashed island and then opens the island; leaving it closes back to the strip. Popups come out of it at their usual size.

## Compact layout

```
[ left slot ]          [ center slot ]          [ right slot ]
 workspace dots          22:20                    wifi bt ◔ 87%
```

- To keep the right side quiet, Bluetooth shows only while something is connected, the battery is a meter ring (state colors at the thresholds, `state.good` above them, a bolt inside it while plugged in) and the keyboard code shows only off the first layout; each is a setting, and `widgets.hidden` leaves any widget off.
- Slots are configured per monitor profile (`docs/CONFIG.md`). Empty slots take 0 width; island width = padding + slots + gaps (`appearance.spacing` between items), clamped to min/max, animated with `spring.morph`.
- Center slot is centered on the island, not between neighbors.
- While media is playing, equalizer bars join the left slot after the workspace dots, which always stay.
- While media is playing and `appearance.media_tint` is on, the glass takes the album color at `appearance.tint_amount` (`color.media_tint_opacity`), as do the bars and, with `appearance.media_tint_accent`, every accent use in the island (D31): the album color moved to OKLCH lightness 0.62–0.80 and chroma ≥ 0.08; a grey album keeps the Windows accent.

## Expanded views

One view visible at a time, horizontal pages, mouse wheel to move, **no tabs**. Indicator: centered dots under the page, 12 px from the bottom padding.

| View | Layout (inside 16 px padding, 12 px gaps) |
|---|---|
| Home | 2 columns 1.4fr / 1fr. Left: media tile (art 144 px r14, and beside it a column as tall: title, artist, progress 4 px, prev/play/next 16 px icons). Right: weather tile (icon, temp `display_lg`, "City · H / L" caption). With no player loaded: calendar tile on the left. |
| Calendar | The month across the whole view, with arrows; today on the accent. It returns to the current month once the island has closed. Not in the default profiles, since Home reaches the month. A profile that lists it gets it only while a player has something loaded (always, without Home). |
| System | 4 equal tiles (CPU, RAM, GPU, NET) in a row; second row for GPU1, disk, Claude when enabled. Tile: icon top-left, value `display_md`, 60-point sparkline 30 px tall at the bottom. |
| Controls | Row 1: Wi-Fi and Bluetooth cards 60 px (an Ethernet card between them while wired): a 36 px round switch (solid accent while on), the network or device name (or device count) with a state line, and a chevron. Row 2: icon cards for DND, mic mute, Caffeine (a cup, `\u{EC32}`) and the tray beside the power mode (three icons on one card). Then the sliders (volume, brightness, mic) on one card, 38 px each. Footer: power buttons at the left (an armed one turns red for 3 s), and at the right edge the keyboard layouts next to the battery. The Wi-Fi, Ethernet and Bluetooth cards, the tray card and the slider chevrons grow over the whole view with `spring.morph`, like a System tile: a header (round back button, title, refresh, settings, switch) over a scrolling list; the one in use stands on an accent card, actions are pills ("Connect", "Disconnect", "Pair"), and the tray is a grid of icons with their names (the tooltip, else the program), six to a row. |
| Tray | Inside Controls (see above). As a view of its own, only in a profile without Controls: a grid of tray icons 20 px in 36 px cells. |
| Apps | "Open apps" in `title` with the window count in `caption` on a 36 px row (`size.apps.header`). Then rows of app icons, 20 px (`size.apps.icon`) in 36 px cells (`size.apps.cell`), each row's label in `caption` (secondary) in a 96 px column (`size.apps.label`); a row wraps when full. 4 px (`space[0]`) between rows, 16 px (`space[3]`) between this monitor's rows and the rest. The window in front on an accent tile, minimized windows at the secondary ink's opacity, hover as `tile`; the wheel scrolls what does not fit. |
| Inbox | "Notifications" with a Do not disturb button and "Clear all"; each app's icon and name over its cards: a large picture on top when the toast has one, its own 40 px picture beside the title (a circle if it asks), how long ago, and up to three lines of body; a cross replaces the time on hover. Then the updates as cards, and "Open Notification Center" at the bottom. The list scrolls. With nothing to list, a bell and "No notifications" in the middle of the smaller height. Removing takes a card away at once. |

The media tile adds shuffle and repeat where the player has them (accent while on), and a click on the progress bar seeks. A button at the end of the title's line brings up the app that is playing: its window if it has one, else the shell starts it.

The calendar is a date panel (weekday, day, month and how far it is from today; in the Calendar view also the week and day of the year) beside the six weeks around the month, weekends and the other months quieter, today on the accent. Its arrows slide the months by with `spring.page`, a click on a day shows it in the panel, and one on the month name goes back to today. It also returns to today once the island has closed; the wheel over it still changes view. The week starts on the day the system locale says. Home shows the player while one has something loaded, playing or paused, and the month otherwise. Beside the player the right column is split: the weather on top and a date card (day, weekday, month) below. The date card springs into the large calendar over the whole view, and the calendar's date panel puts it back. A click on the weather springs it down over the date card with the next hours, and another click back. Pages only come and go while the island is closed.

The weather tile shows the condition, the temperature and "City · high / low". A click cross-fades (the content transition of the motion map) to the next six hours (time, condition, temperature line) without changing the island's height, and it goes back once the island has closed. Clear and cloudy use the icon font; fog, drizzle, rain, snow and thunder are drawn in its line style, as it has no glyphs for them.

A click on a System tile grows it, with `spring.morph`, into the whole view: the history drawn large and a grid of figures (processor: usage, cores, base frequency; memory: in use, total, available, cached, swap; GPU: memory, shared memory and, on NVIDIA, temperature with its own chart, power and fan; network: speeds, bytes since the adapters started, connection and address; disks: free space; Claude: reset times). Another click puts it back (the content fades first, then the surface springs into its tile and the grid returns), and so does closing the island. Script tiles have nothing more to show.

View order, visibility and contents are config (`views:`).

## Components

| Component | Spec |
|---|---|
| Workspace dots | 6 px dots, 5 px gap, `track` color; active dot 16 px wide in `ink.primary`; with `mark_occupied`, dots of workspaces holding windows in `ink.secondary`; width animates with `spring.morph`. Hover shows the workspace name as a caption under the island (Peek). Click focuses. |
| Glyph | 14 px icon + optional value (`compact` type), 8 px between icon and value. Alert variant uses `state.*`. Badge: 6 px dot top-right in accent. |
| Meter ring | 14 px diameter, 2 px stroke, track `track`, fill `ink.primary` or `state.*` past thresholds. |
| Tile | `tile` fill, radius `concentric` (14), padding 14. Hover → `tile.hover_opacity`. Press → scale 0.98 with `spring.pop`. |
| Sparkline | 60 samples, 1.5 px stroke `ink.primary`, optional 12% area fill, last point dot 3 px. Redrawn only on new sample. |
| Slider | Track 6 px `track`, fill `ink.primary`, thumb 14 px appears on hover, in Controls and in the Call view (`ui/slider.rs`). Wheel over slider adjusts by 2. A volume row in a device list has a 32 px icon circle that mutes, the app's name and the slider under it. |
| Toggle tile | 18 px icon centered. On: background accent at `accent_tile_opacity`, icon `ink.primary`. Off: `tile`, icon `ink.secondary`. |
| Media bars (compact) | 4 equalizer bars 3 px wide, 2 px apart, centred on a 14 px line, standing at 6, 12, 8 and 14 px. Only while playing, each swings between its own height and another (Composition keyframes, not timers); still under reduced motion. No art or title. |
| Activity layouts | Lock key: a closed or open lock with CAPS, NUM or INS followed by on or off, bright when on and dim when off. Media also shows on play and pause. HUD: icon + bar + value. Media: art + title + muted artist + eq. Notification: app icon 34 px r10 + title + one-line body. Script: a centered title, with a muted body on a second line when there is one (72 px). BT: device icon + name + battery ring. |
| Carousel indicator | Dots `indicator.dot`, gap `indicator.gap`, active `dot_active_width`; width animates with `spring.page`; old dot shrinks while new one grows. Only in Expanded. |

### Glass controls

In a theme with `color.glass.touch` on (`hyperglass`), controls answer the pointer the way Apple's Liquid Glass does: quiet at rest, alive when touched. The other themes keep the behavior above.

- **Material:** cards, tiles and buttons are pieces of glass (`Panel::surface`): a clear fill, light on their upper half (`color.tile.sheen`) and a lit edge (`color.tile.rim`), all shapes of one visual. In the other themes both are 0 and the same call draws the flat tile.
- **Hover:** the whole control brightens within `duration.instant`, and a soft light (`touch.hover`) sits under the pointer, inside the control's shape. It stays lit from one control to the next.
- **Press:** the light spreads through the whole control (`touch.press`) while it swells by `touch.grow` px a side; letting go springs it back past its size (`spring.morph`). For buttons, pills, cards, tiles and list rows. A few only light up, without swelling: the arrow that opens a slider's list, device lines, app and tray icons, shelf files and sessions. In the calendar the days, the arrows, the month's name (when it leads back to today) and the date panel (when it leads back to the date card) answer; a popup answers as one control, `space[1]` inside the island's edge. In the closed island the widgets that take a click light up as capsules `size.hit_min` tall, workspaces one by one. So do the menu's rows. The song's progress bar lights up as a capsule around it.
- **Slider:** the thumb is a clear capsule that grows out of the bar on hover and to 30 × 20 (`touch.thumb`) while held. The bar stops at its edges; the capsule shows the track `touch.magnify` times larger with a round end, and stretches along a fast drag (`touch.stretch`). The wheel and outside changes glide.
- **Switch:** the knob glides over, stretched on the way, while the accent washes in or out.
- No glass on glass: only the held thumb is a piece of glass of its own; everything else is light. Nothing is drawn or animated while the pointer is elsewhere. Under reduced motion only the light changes.

## Motion map

| Transition | Shape | Content |
|---|---|---|
| Compact → Peek | `spring.pop` | none |
| Peek → Expanded | `spring.expand` | out `out_ms`; tiles in after `in_delay_ms`, `stagger_ms` apart, blur `in_blur_from`→0, scale `in_scale_from`→1 |
| Expanded → Compact | `spring.collapse` | content out first (`out_ms`), then shape |
| Compact ↔ Activity | `spring.morph` (HUD uses `spring.pop`) | cross-fade as above |
| Page change | Pages offset `spring.page` | neighbors at `page_neighbor` opacity and blur |
| Ghost | none | opacity to `ghost_opacity` in `ghost_fade_ms`, `easing.standard` |
| Stash / return | offset Y `spring.morph` | content out first |
| Workspace change | active dot width `spring.morph` | none |

Reduced motion (`appearance.reduced_motion`: `auto` follows `SPI_GETCLIENTAREAANIMATION`, live): springs become fades of `reduced_motion.replace_springs_with_fade_ms`; equalizer bars static. In practice every sprung property jumps to its value, content cross-fades over that time with no delay, stagger, blur or scale, a page change fades the new view in without sliding, and stashing fades the island out. The push against the screen edge still follows the pointer. `appearance.motion_scale` multiplies the fade too.
