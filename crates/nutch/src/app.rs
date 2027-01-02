//! The UI thread: dispatcher queue, compositor, island windows, message loop.

mod caffeine;
mod flavour;
mod phone;
mod popups;
mod timer;
mod tray_menu;

pub use timer::now as timer_now;

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike};
use nutch_core::accent;
use nutch_core::action::Action;
use nutch_core::activity::{self, DropTo, Kind, Payload, Scheduler};
use nutch_core::bluetooth::{self, Bluetooth};
use nutch_core::brightness::targets;
use nutch_core::call::Call;
use nutch_core::clock::{self, Tick};
use nutch_core::codes;
use nutch_core::config::{
    BrightnessOf, Config, ConfigError, HotkeyScope, Shape, View, WheelMonitor, WindowManager, file,
};
use nutch_core::fullscreen;
use nutch_core::geometry::scale_for_dpi;
use nutch_core::hit::{Button, PointerEvent};
use nutch_core::island::{Direction, Effect, Event, Visible};
use nutch_core::layout_label;
use nutch_core::media::Media;
use nutch_core::msg::Msg;
use nutch_core::notifications;
use nutch_core::power::{self, Battery};
use nutch_core::privacy::{self, Sensor};
use nutch_core::provider::{Demand, Host};
use nutch_core::self_update::{Moment, may_install};
use nutch_core::sessions;
#[cfg(debug_assertions)]
use nutch_core::shape::Target;
use nutch_core::shape::Variant;
use nutch_core::store::{Audio, Pixels, Store};
use nutch_core::surface::wants_acrylic;
use nutch_core::tokens::{self, Rgb};
use nutch_core::twins::Twins;
use nutch_core::updates::{self, Package, Source};
use nutch_core::workspaces;
use nutch_providers::audio;
use nutch_providers::self_update;
use nutch_providers::shell_icon;
use nutch_providers::tray as tray_icons;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::Compositor;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::System::Ole::{DROPEFFECT, DROPEFFECT_MOVE, DROPEFFECT_NONE, OleInitialize};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, MSG, PostQuitMessage, SetTimer,
    TranslateMessage, WM_CHAR, WM_HOTKEY, WM_INPUT, WM_MOUSEMOVE, WM_SYSCHAR, WM_TIMER,
};
use windows::core::Result;

use crate::drop_target::{Drag, Dropped};
use crate::foreground;
use crate::gestures::{self, DragWatch};
use crate::hotkeys::{self, ExpandedInput};
use crate::hud;
use crate::icon;
use crate::island_window::{
    COLLAPSE_TIMER, DragSource, HOVER_TIMER, IslandWindow, Look, REVEAL_TIMER, TIMER_SPAN,
};
use crate::keys;
use crate::language;
use crate::lock_keys::{self, Locks};
use crate::logger;
use crate::menu::{self, Menu};
use crate::monitors;
use crate::open_app;
use crate::paint::Paint;
use crate::power_actions;
use crate::providers::{self, Commands};
use crate::shelf_files;
use crate::system;
use crate::text_input::TextInput;
use crate::tray;
use crate::ui::Shared;
use crate::ui::pages::{inbox, shelf as shelf_view};
use crate::update_all;
use crate::window::{self, REBUILD_TIMER, Window, session_event};
use crate::winevents::{self, WinEvents};

/// The icon of Claude: the font has no logo, so its robot stands in.
const CLAUDE: char = '\u{E99A}';
/// One-shot controller timer that sums up the updates once the other sources
/// have had time to answer too.
const UPDATES_TIMER: usize = 9;
const UPDATES_DELAY_MS: u32 = 90_000;
/// One-shot controller timer that looks again whether an update of Nutch may be
/// installed; armed only while one waits.
const INSTALL_TIMER: usize = 15;
const INSTALL_DELAY_MS: u32 = 600_000;
/// The icon of pending updates.
const DOWNLOAD: char = '\u{E896}';
/// The icon of a layout switch.
const KEYBOARD: char = '\u{E765}';
/// `WM_MOUSELEAVE`, which lives in a feature module of its own.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Controller timer for the next activity change.
const ACTIVITY_TIMER: usize = 3;
/// Controller timer for the next change of a clock.
const CLOCK_TIMER: usize = 2;
/// Controller timer that reads the modifier and the pointer, running only while
/// the pointer is over an island, an island is ghosted or a drag is held.
const GHOST_TIMER: usize = 4;
/// One-shot controller timer that reads the layout once a switch has taken
/// effect.
const LANGUAGE_TIMER: usize = 5;
const LANGUAGE_DELAY_MS: u32 = 80;
/// One-shot controller timer that reads the lock keys once they have changed.
const LOCK_TIMER: usize = 6;
const LOCK_DELAY_MS: u32 = 30;
const GHOST_CHECK_MS: u32 = 60;
/// One-shot controller timer that tidies the pages once a closing island's
/// content has faded.
const SETTLE_TIMER: usize = 7;
/// Past the fade itself.
const SETTLE_AFTER_MS: u64 = 40;
/// One-shot controller timer that makes the glass again after the charger was
/// plugged or unplugged.
const GLASS_TIMER: usize = 8;
/// After the popup of the change has gone.
const GLASS_DELAY_MS: u32 = 2500;
/// One-shot controller timer that drops the windows of the theme before, once
/// they have faded.
const THEME_TIMER: usize = 10;
/// The glyph of a popup that says something failed.
const WARNING: char = '\u{E7BA}';
/// One-shot controller timer for the next Claude Code session to go stale.
const SESSION_TIMER: usize = 11;

/// The islands of the theme before, kept while they fade out. The islands go
/// first, since they draw with the paint.
struct Fading {
    _islands: Vec<IslandWindow>,
    _paint: Option<Paint>,
}

/// An island held open for what a tray icon put up beside it.
struct Pinned {
    island: usize,
    /// For a right click, the program whose own windows may be clicked, such
    /// as a menu and its submenus, without closing the island.
    menu_of: Option<u32>,
    /// Held for Nutch's own menu (the Apps view's window menu); let go when
    /// the menu closes.
    own_menu: bool,
}

/// A press that becomes a drag out once the pointer moves.
#[derive(Clone, Copy)]
struct Armed {
    island: usize,
    at: (i32, i32),
    source: DragSource,
}

/// A drag out of the shelf, to be run once the application is not borrowed.
struct DragOut {
    island: usize,
    window: HWND,
    ids: Vec<u64>,
    paths: Vec<String>,
    /// The target may not move the files away.
    copy_only: bool,
}

/// The file drag over an island.
#[derive(Clone)]
struct Incoming {
    island: usize,
    files: usize,
    over: bool,
    to: DropTo,
}

/// How many more ticks the catch zones stay after the button is up, so that a
/// drop is not lost to them shrinking first.
const ZONE_LINGER: u8 = 2;

struct App {
    armed: Option<Armed>,
    drag_out: Option<DragOut>,
    /// Our own drag is under way; the islands do not take it back.
    dragging_out: bool,
    incoming: Option<Incoming>,
    /// The island whose virtual files are being written.
    copying: Option<usize>,
    phone: phone::Linked,
    /// Ticks left before the catch zones are taken back.
    zones: u8,
    /// The island a drag was over at the last tick.
    drag_over: Option<usize>,
    /// The shelf items whose thumbnail has been asked for.
    thumbs_asked: HashSet<u64>,
    fading: Option<Fading>,
    /// The next rebuild cross-fades from what is on screen.
    cross_fade: bool,
    config: Arc<Config>,
    look: Look,
    battery_saver: bool,
    locked: bool,
    display_off: bool,
    providers: Host,
    commands: Commands,
    /// A stat ring or the System view is on screen.
    stats_seen: bool,
    /// The scripts last said to be on screen.
    scripts_shown: HashSet<String>,
    /// Where providers send; set once the bus is up.
    bus: Option<Sender<Msg>>,
    scheduler: Scheduler,
    /// The code last offered, to tell its repeat.
    codes: codes::Recent,
    expanded_input: Option<ExpandedInput>,
    win_events: Option<WinEvents>,
    drag_watch: Option<DragWatch>,
    /// A button is held from outside the islands.
    dragging: bool,
    /// The gesture timer runs.
    checking: bool,
    started: Instant,
    store: Store,
    /// Which uses of the camera and microphone are new.
    privacy: privacy::Tracker,
    /// The accent in use: the album's while something plays (D31), else
    /// `own_accent`.
    accent: Rgb,
    /// The Windows accent, or the configured one.
    own_accent: Rgb,
    /// Hidden by the tray menu's Pause.
    hidden: bool,
    tray: Option<tray::Icon>,
    /// The island whose view holds a slider, and whether the pointer has left
    /// it meanwhile.
    held: Option<(usize, bool)>,
    /// The notifications that have been on screen.
    seen: BTreeSet<u32>,
    /// An Inbox was on screen when last asked.
    looking: bool,
    /// The messages that both the PC and the phone tell of.
    twins: Twins,
    /// Notifications asked to be removed that Windows may still list.
    dismissed: BTreeSet<u32>,
    /// The day the updates were last summed up.
    announced: Option<String>,
    /// An update of Nutch is here and waits for a quiet moment.
    update_ready: bool,
    /// The countdown to the next summary runs.
    summing: bool,
    /// The island taking typed text, and the window that has the keyboard.
    typing: Option<(usize, TextInput)>,
    pinned: Option<Pinned>,
    tray_menu: Option<tray_menu::Watch>,
    /// The open menu, with the drawing device it made if there was none.
    menu: Option<(menu::Popup, Option<Paint>)>,
    /// The lock keys as last read.
    locks: Locks,
    /// The window the layout was last read from.
    language_window: HWND,
    /// One icon per executable path, for the active window.
    icons: HashMap<String, Option<Arc<Pixels>>>,
    /// The view each monitor showed last, by device name.
    views: HashMap<String, usize>,
    islands: Vec<IslandWindow>,
    paint: Option<Paint>,
    compositor: Compositor,
    controller: Window,
}

fn variant(shape: Shape) -> Variant {
    match shape {
        Shape::Pill => Variant::Pill,
        Shape::Notch => Variant::Notch,
    }
}

/// The scale of the sharpest monitor.
fn max_scale() -> f32 {
    monitors::enumerate()
        .iter()
        .map(|monitor| scale_for_dpi(monitor.dpi))
        .fold(1.0, f32::max)
}

impl App {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Replaces every island window with a fresh one for the current monitors.
    fn rebuild(&mut self) {
        self.close_menu();
        self.armed = None;
        self.incoming = None;
        self.zones = 0;
        // A stashed island stays stashed through it.
        let stashed: Vec<String> = self
            .islands
            .iter()
            .filter(|island| island.state.stashed())
            .map(|island| island.device.clone())
            .collect();
        for island in &self.islands {
            self.views
                .insert(island.device.clone(), island.state.view());
        }
        let old = std::mem::take(&mut self.islands);
        self.unwatch_apps();
        self.held = None;
        self.pinned = None;
        self.tray_menu = None;
        if let Some((_, input)) = self.typing.take() {
            input.close();
        }
        let old_paint = self.paint.take();
        // A change of theme lays the new islands over the old and cross-fades.
        let fade = std::mem::take(&mut self.cross_fade) && !self.hidden;
        let old = fade.then_some((old, old_paint));
        self.fading = None;
        if self.hidden {
            self.watch_expanded();
            return;
        }
        self.paint = Paint::new(&self.compositor, &self.controller)
            .inspect_err(|err| log::warn!("no drawing device, using solid: {err}"))
            .ok();
        self.own_accent = Rgb::parse(&self.config.appearance.accent)
            .or_else(system::accent)
            .unwrap_or(tokens::get().color.ink.primary);
        self.accent = self.wanted_accent();
        self.paint_accent(None);
        for monitor in monitors::enumerate() {
            let shared = self.paint.as_ref().map(|paint| Shared {
                compositor: &self.compositor,
                paint,
                config: &self.config,
                store: &self.store,
                accent: self.accent,
            });
            match IslandWindow::new(
                &self.compositor,
                &monitor,
                self.islands.len(),
                &self.controller,
                self.look,
                &self.config,
                shared.as_ref(),
                self.views.get(&monitor.device).copied().unwrap_or(0),
            ) {
                Ok(island) => {
                    log::info!("island on {:?} at {} dpi", monitor.rect, monitor.dpi);
                    self.islands.push(island);
                }
                Err(err) => log::error!("no island on {:?}: {err}", monitor.rect),
            }
        }
        self.watch_expanded();
        self.refresh();
        self.update_fullscreen();
        self.update_window();
        self.update_language(false);
        for index in 0..self.islands.len() {
            if stashed.contains(&self.islands[index].device) {
                self.event(index, Event::StashHotkey);
            }
        }
        let kind = self.scheduler.current().map(|activity| activity.kind);
        self.broadcast(Event::Activity(kind));
        if let Some((islands, paint)) = old {
            self.cross_fade_from(islands, paint);
        }
    }

    fn cross_fade_from(&mut self, islands: Vec<IslandWindow>, paint: Option<Paint>) {
        let new = self.islands.iter().map(|island| (island, 0.0, 1.0));
        let old = islands.iter().map(|island| (island, 1.0, 0.0));
        for (island, from, to) in new.chain(old) {
            if let Err(err) = island.cross_fade(from, to) {
                log::warn!("theme cross-fade: {err}");
            }
        }
        self.fading = Some(Fading {
            _islands: islands,
            _paint: paint,
        });
        let wait = tokens::get().motion.duration.base + SETTLE_AFTER_MS;
        self.arm(THEME_TIMER, wait as u32);
    }

    /// The accent the islands should have now.
    fn wanted_accent(&self) -> Rgb {
        let appearance = &self.config.appearance;
        let tokens = tokens::get();
        self.store
            .media
            .as_ref()
            .filter(|media| media.playing && appearance.media_tint && appearance.media_tint_accent)
            .and_then(|media| media.tint)
            .and_then(accent::album)
            // Light glass takes album colors darker (D35).
            .map(|album| {
                let ink = tokens.color.ink.primary;
                if ink.lightness() < 0.5 {
                    album.dimmed(ink, 0.55)
                } else {
                    album
                }
            })
            .unwrap_or(self.own_accent)
            // What is on must stand out from glass over a bright window (D48).
            .lifted(tokens.color.ink.primary, tokens.color.accent_least)
    }

    /// Gives the shared accent brushes their color, easing as the glass tint
    /// does when `ease_ms` is set.
    fn paint_accent(&self, ease_ms: Option<u64>) {
        let Some(paint) = &self.paint else { return };
        let soft = tokens::get().color.accent_tile_opacity;
        if let Err(err) = paint.accents.set(self.accent, soft, ease_ms) {
            log::warn!("accent: {err}");
        }
    }

    /// Redraws what the islands show from the latest data.
    fn refresh(&mut self) {
        let accent = self.wanted_accent();
        if accent != self.accent {
            self.accent = accent;
            self.paint_accent(Some(tokens::get().motion.duration.slow));
            for island in &mut self.islands {
                island.restyle();
            }
        }
        let Some(paint) = &self.paint else { return };
        let shared = Shared {
            compositor: &self.compositor,
            paint,
            config: &self.config,
            store: &self.store,
            accent: self.accent,
        };
        for island in &mut self.islands {
            island.refresh(&shared, self.scheduler.current());
        }
        let tick = self
            .islands
            .iter()
            .filter_map(|island| island.tick(&shared))
            .max();
        self.schedule_clock(tick);
    }

    /// Arms a one-shot timer for the start of the next minute (or second, if a
    /// clock shows seconds). Nothing ticks while nobody can see it.
    fn schedule_clock(&self, tick: Option<Tick>) {
        let window = Some(self.controller.hwnd());
        match tick.filter(|_| !self.providers.paused()) {
            Some(tick) => {
                let now = Local::now();
                // A little past the boundary, so an early timer cannot miss it.
                let wait = clock::until_next(tick, now.second(), now.nanosecond() / 1_000_000) + 5;
                // SAFETY: a timer on our own window.
                if unsafe { SetTimer(window, CLOCK_TIMER, wait, None) } == 0 {
                    log::warn!("SetTimer failed; the clock will not advance");
                }
            }
            // Fails when the timer is not set, which is fine.
            None => {
                // SAFETY: our own window.
                let _ = unsafe { KillTimer(window, CLOCK_TIMER) };
            }
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Redraw => self.refresh(),
            Action::Workspace(command) => self.workspace(command),
            Action::ToggleBluetooth => {
                if let Some(bluetooth) = &self.commands.bluetooth {
                    bluetooth.toggle();
                }
            }
            Action::ToggleWifi => {
                if let Some(network) = &self.commands.network {
                    network.toggle_radio();
                }
            }
            Action::ToggleDnd => {
                if let Some(dnd) = &self.commands.dnd {
                    dnd.toggle();
                }
            }
            Action::ToggleDndPopups => {
                self.store.dnd_popups = !self.store.dnd_popups;
                flavour::save(self.config.behavior.dnd_popups, self.store.dnd_popups);
                self.timer_saw_flavour();
                self.refresh();
            }
            Action::ToggleMicMute => {
                if let Some(input) = self.store.audio.input {
                    self.audio(audio::Command::SetMicMute(!input.muted));
                }
            }
            Action::ToggleCaffeine => {
                self.set_caffeine(!self.store.caffeine);
                self.refresh();
            }
            Action::ToggleCallMute => self.toggle_mute(),
            Action::ClearShelf => {
                let left = self.store.shelf.clear();
                self.shelf_changed(&left);
            }
            Action::RemoveFromShelf(id) => {
                let left: Vec<_> = self.store.shelf.remove(id).into_iter().collect();
                self.shelf_changed(&left);
            }
            Action::OpenShelved(id) => {
                if let Some(item) = self.store.shelf.get(id) {
                    let path = item.path.clone();
                    self.broadcast(Event::Escape);
                    system::open(&path);
                }
            }
            Action::Volume(percent) => {
                // Moving the slider of a muted device is asking to hear it.
                if self.store.audio.output.is_some_and(|output| output.muted) {
                    self.audio(audio::Command::SetMute(false));
                }
                self.audio(audio::Command::SetVolume(percent));
            }
            Action::MicVolume(percent) => self.audio(audio::Command::SetMicVolume(percent)),
            Action::Brightness(device, percent) => {
                let all = self.config.widgets.controls.brightness_monitor == BrightnessOf::All;
                let monitors = &mut self.store.monitors;
                // Shown at once: the monitor takes a moment, and says nothing.
                for name in targets(all, &device, self.store.panel.as_deref(), monitors).external {
                    monitors.insert(name, percent);
                }
                if let Some(brightness) = &self.commands.brightness {
                    brightness.set(device, percent);
                }
            }
            Action::WatchApps(on) => {
                if on {
                    self.audio(audio::Command::WatchApps(true));
                } else {
                    self.unwatch_apps();
                }
                self.refresh();
            }
            Action::AppVolume(key, percent) => {
                self.audio(audio::Command::SetAppVolume(key, percent));
            }
            Action::AppMute(key, muted) => self.audio(audio::Command::SetAppMute(key, muted)),
            Action::Timer(command) => self.timer_command(command),
            Action::UsePopup => self.use_popup(),
            Action::ClosePopup => self.close_popup(),
            Action::AudioDevice(id) => {
                self.audio(audio::Command::SetDefault(id));
                // The list closes, and with it the volumes of the apps.
                self.unwatch_apps();
                // The list closes now; the new device arrives on its own.
                self.refresh();
            }
            Action::PowerMode(mode) => {
                if let Some(power) = &self.commands.power {
                    power.set_mode(mode);
                }
            }
            Action::Power(action) => {
                self.broadcast(Event::Escape);
                power_actions::run(action);
            }
            Action::Layout(layout) => {
                language::switch(layout);
                self.arm(LANGUAGE_TIMER, LANGUAGE_DELAY_MS);
            }
            Action::Media(command) => {
                if let Some(media) = &self.commands.media {
                    media.run(command);
                }
            }
            Action::Dismiss(ids) => self.dismiss_notifications(ids),
            Action::ShowView(view) => self.show_view(view),
            Action::Wifi(command) => {
                if let Some(network) = &self.commands.network {
                    network.wifi(command);
                }
                self.refresh();
            }
            Action::Bluetooth(command) => {
                if let Some(bluetooth) = &self.commands.bluetooth {
                    bluetooth.manage(command);
                }
                self.refresh();
            }
            Action::Tray {
                key,
                button,
                double,
            } => {
                let icon = self.store.tray.iter().find(|icon| icon.key == key).cloned();
                if let Some(icon) = icon {
                    let press = match button {
                        Button::Left if double => tray_icons::Press::Double,
                        Button::Left => tray_icons::Press::Left,
                        Button::Right => tray_icons::Press::Right,
                        Button::Middle => tray_icons::Press::Middle,
                    };
                    // The island stays while the pointer goes to what the
                    // application puts up.
                    self.pinned = Some(Pinned {
                        island: self.island_under_pointer(),
                        menu_of: (button == Button::Right).then(|| tray_icons::process_of(&icon)),
                        own_menu: false,
                    });
                    if button == Button::Right {
                        window::menu_of(tray_icons::process_of(&icon));
                        self.watch_tray_menu(self.island_under_pointer());
                    }
                    tray_icons::press(&icon, press);
                }
            }
            Action::TrayOverflow => {
                self.broadcast(Event::Escape);
                system::open_overflow();
            }
            Action::UpdateAll(Source::Nutch) => {
                self.broadcast(Event::Escape);
                self.update_nutch();
            }
            Action::UpdateAll(source) => {
                self.broadcast(Event::Escape);
                let packages = self
                    .store
                    .updates
                    .get(&source)
                    .map_or(&[][..], Vec::as_slice);
                update_all::run(source, packages);
            }
            Action::Handled => {}
            Action::ShowPrivacy => {
                // Only the island whose dots the pointer is on takes it.
                self.broadcast(Event::Explain);
            }
            Action::Open(address) => system::open(&address),
            Action::AllowNotifications => {
                self.broadcast(Event::Escape);
                system::allow_notifications();
            }
            Action::Phone(command) => self.phone(command),
            Action::OpenApp(id) => open_app::open(&id),
            Action::RefreshClaude => {
                if let Some(claude) = &self.commands.claude {
                    claude.refresh();
                }
            }
            Action::Settings(page) => open_settings(Some(page)),
            Action::FocusSession(id) => {
                if let Some(session) = self.store.sessions.get(&id) {
                    let processes = session.processes.clone();
                    self.broadcast(Event::Escape);
                    open_app::raise(&processes);
                }
            }
            Action::FocusWindow(handle) => {
                self.broadcast(Event::Escape);
                open_app::bring_window(handle);
            }
            Action::CloseWindow(handle) => open_app::close_window(handle),
            Action::WindowMenu(handle) => {
                self.open_menu(Menu::Window { handle });
                // The island stays open beside the menu while the pointer goes
                // over to it.
                if self.menu.is_some() {
                    self.pinned = Some(Pinned {
                        island: self.island_under_pointer(),
                        menu_of: None,
                        own_menu: true,
                    });
                }
            }
        }
        // A click may have opened or closed a line to type in.
        self.watch_typing();
    }

    /// Opens the island under the pointer on `view`. Without that view there,
    /// the notification badge opens Windows' notification center instead.
    fn show_view(&mut self, view: View) {
        let island = self.island_under_pointer();
        if self
            .with_island(island, |window, shared| {
                window.select(shared, view).then_some(())
            })
            .is_some()
        {
            self.event(island, Event::OpenHotkey);
        } else {
            system::open("ms-actioncenter:");
        }
    }

    /// While an Inbox is on screen, everything in it counts as read.
    fn mark_read(&mut self) {
        let showing = self.islands.iter().any(|w| w.showing(View::Inbox));
        if showing
            && !self.looking
            && let Some(updates) = &self.commands.updates
        {
            updates.look();
        }
        self.looking = showing;
        if !showing {
            return;
        }
        if let Some(inbox) = &self.store.notifications {
            self.seen = notifications::ids(inbox.list());
        }
        if self.store.unread {
            self.store.unread = false;
            self.refresh();
        }
    }

    /// Keeps the list for the Inbox and announces what is new.
    fn on_notifications(&mut self, inbox: notifications::Inbox) {
        // A list read before the removals were done still has them.
        let listed = notifications::ids(inbox.list());
        self.dismissed.retain(|id| listed.contains(id));
        let inbox = inbox.without(&self.dismissed);
        let before = self.phone.windows.replace(inbox.clone());
        // What was there when Nutch started is not news.
        if before.is_none() {
            self.seen.extend(notifications::ids(inbox.list()));
        }
        self.show_inbox();
        let Some(before) = before else { return };
        // Do not disturb keeps the popups away, unless it is the Nutch-only
        // flavour; the Inbox has them either way.
        let quiet = self.store.dnd == Some(true) && !self.store.dnd_popups;
        if quiet {
            return;
        }
        let watched = self.islands.iter().any(|w| w.showing(View::Inbox));
        for new in notifications::arrived(before.list(), inbox.list()) {
            if watched {
                self.twins.tell(new.id);
                continue;
            }
            // The phone has said it already (D58).
            if self.twins.twin_told(new.id) {
                continue;
            }
            if self.offer_code(&new.title, &new.body, &new.app_name) {
                self.twins.tell(new.id);
                continue;
            }
            if activity::rules(Kind::Notification, &self.config).is_some() {
                self.twins.tell(new.id);
            }
            self.activity(
                Kind::Notification,
                Payload::Toast {
                    icon: new.icon.clone(),
                    title: new.title.clone(),
                    body: new.body.clone(),
                },
            );
        }
    }

    /// Keeps what a source has to update.
    fn on_updates(&mut self, source: Source, packages: Vec<Package>) {
        // One that installs by itself is announced once it has.
        let own = source == Source::Nutch;
        let quiet = own && self.updates_itself();
        let pending = !packages.is_empty() && !quiet;
        if own && packages.is_empty() {
            self.update_ready = false;
        }
        self.store.updates.insert(source, packages);
        self.refresh();
        let today = Local::now().date_naive().to_string();
        if pending && !self.summing && self.announced.as_deref() != Some(today.as_str()) {
            self.summing = true;
            self.arm(UPDATES_TIMER, UPDATES_DELAY_MS);
        }
    }

    /// Whether new versions of Nutch install by themselves.
    /// Turns Caffeine on or off and keeps that for the next start. It stays
    /// off without its switch, as nothing could turn it off.
    fn set_caffeine(&mut self, on: bool) {
        let controls = &self.config.widgets.controls;
        let on = on && controls.toggles.iter().any(|name| name == "caffeine");
        self.store.caffeine = on;
        system::keep_awake(on, controls.caffeine_screen);
        caffeine::save(on);
    }

    fn updates_itself(&self) -> bool {
        self.config.widgets.updates.nutch.auto_install && self_update::from_setup()
    }

    /// Someone asked for the new version now.
    fn update_nutch(&self) {
        match &self.commands.self_update {
            Some(commands) if self_update::from_setup() => commands.install(),
            _ => {
                if let Some(page) = self_update::page() {
                    system::open(page);
                }
            }
        }
    }

    /// Installs the update that waits, or looks again later.
    fn install_when_quiet(&mut self) {
        // Switched off meanwhile, it waits for a click.
        if !self.update_ready || !self.updates_itself() {
            return;
        }
        let shelf = &self.store.shelf;
        let moment = Moment {
            locked: self.locked,
            idle_ms: system::idle_ms(),
            call: self.store.call.is_some(),
            fullscreen: system::fullscreen(),
            timer: self.store.timer.is_active(),
            files: self.copying.is_some()
                || self.dragging
                || self.dragging_out
                || !self.store.phone.transfers.is_empty()
                || (!self.config.widgets.shelf.persist && !shelf.is_empty()),
        };
        if !may_install(&moment) {
            self.arm(INSTALL_TIMER, INSTALL_DELAY_MS);
            return;
        }
        self.update_ready = false;
        if let Some(commands) = &self.commands.self_update {
            commands.install();
        }
    }

    /// Sums up the pending updates, the first time of the day.
    fn announce_updates(&mut self) {
        self.summing = false;
        let today = Local::now().date_naive().to_string();
        let quiet = self.updates_itself();
        let text = updates::summary(
            self.store
                .updates
                .iter()
                .filter(|(source, _)| **source != Source::Nutch || !quiet)
                .map(|(source, list)| (source, list.len())),
        );
        if text.is_empty() {
            return;
        }
        if update_all::announced().as_deref() != Some(today.as_str()) {
            update_all::remember(&today);
            self.activity(
                Kind::UpdatesAvailable,
                Payload::Status {
                    icon: DOWNLOAD,
                    text,
                    color: None,
                },
            );
        }
        self.announced = Some(today);
    }

    fn prompt(&mut self) {
        let Some(incoming) = self.incoming.clone() else {
            return;
        };
        self.with_island(incoming.island, |window, shared| {
            window.prompt(shared, incoming.files, incoming.over, incoming.to);
            None::<()>
        });
    }

    fn file_drag_enter(&mut self, island: usize, files: usize, at: Drag) -> bool {
        let to = self.destination(at.ctrl, at.shift);
        let Some(window) = self.islands.get_mut(island) else {
            return false;
        };
        if files == 0 || self.dragging_out || self.copying.is_some() {
            // What is under the zone gets the drag at once.
            window.set_zone(None);
            return false;
        }
        let over = window.contains(at.x, at.y);
        self.incoming = Some(Incoming {
            island,
            files,
            over,
            to,
        });
        // Drawn before the shape changes, so it is there as it fades in.
        if !self.islands[island].expanded() {
            self.prompt();
        }
        self.event(island, Event::Drag(false));
        self.event(island, Event::FileDrag(true));
        let window = &self.islands[island];
        let taken = matches!(window.state.visible(), Visible::DropTarget) || window.expanded();
        if !taken {
            self.incoming = None;
            self.islands[island].set_zone(None);
        }
        taken
    }

    fn file_drag_over(&mut self, island: usize, at: Drag) {
        let over = self
            .islands
            .get(island)
            .is_some_and(|window| window.contains(at.x, at.y));
        let to = self.destination(at.ctrl, at.shift);
        if let Some(incoming) = &mut self.incoming
            && incoming.island == island
            && (incoming.over != over || incoming.to != to)
        {
            incoming.over = over;
            incoming.to = to;
            if !self.islands[island].expanded() {
                self.prompt();
            }
        }
    }

    fn file_drag_leave(&mut self, island: usize) {
        self.incoming = None;
        self.end_file_drag(island);
    }

    fn end_file_drag(&mut self, island: usize) {
        self.event(island, Event::FileDrag(false));
        // The popup layer is the popup's again.
        self.refresh();
    }

    fn file_drop(&mut self, island: usize, dropped: Dropped, at: Drag) {
        self.incoming = None;
        let sends = matches!(self.destination(at.ctrl, at.shift), DropTo::Phone(_));
        match dropped {
            Dropped::Paths(paths) => {
                self.end_file_drag(island);
                if sends {
                    return self.send_to_phone(paths);
                }
                self.shelve(paths.into_iter().map(|path| (path, false)).collect());
            }
            Dropped::Virtual(files) => {
                // The prompt stays while they are written.
                let Some(tx) = self.bus.clone() else {
                    return self.end_file_drag(island);
                };
                self.copying = Some(island);
                self.phone.sends_saved = sends;
                let most = self.config.widgets.shelf.max_saved_mb;
                shelf_files::save_virtual(files, &self.store.shelf, most.into(), tx);
            }
        }
    }

    fn on_shelf_saved(&mut self, saved: std::result::Result<Vec<String>, bool>) {
        if let Some(island) = self.copying.take() {
            self.end_file_drag(island);
        }
        let sends = std::mem::take(&mut self.phone.sends_saved);
        if let Ok(paths) = &saved
            && sends
        {
            // They exist nowhere else, so the shelf has them too.
            self.send_to_phone(paths.clone());
        }
        match saved {
            Ok(paths) => self.shelve(paths.into_iter().map(|path| (path, true)).collect()),
            Err(full) => self.activity(
                Kind::ShelfAdded,
                Payload::Card {
                    icon: WARNING,
                    title: if full {
                        "Shelf is full".to_owned()
                    } else {
                        "Could not save the file".to_owned()
                    },
                    body: None,
                },
            ),
        }
    }

    /// Puts files on the shelf, and returns the icon of the last one.
    fn park(&mut self, files: Vec<(String, bool)>) -> Option<Arc<Pixels>> {
        let (last, _) = files.last().cloned()?;
        let most = self.config.widgets.shelf.max_items as usize;
        let left = self.store.shelf.add(files, most);
        self.shelf_changed(&left);
        let side = (inbox::ICON * max_scale()).round() as u32;
        shell_icon::of_path(&last, side, true).ok().map(Arc::new)
    }

    /// Parks files and says how many.
    fn shelve(&mut self, files: Vec<(String, bool)>) {
        let count = files.len();
        if count == 0 {
            return;
        }
        let icon = self.park(files);
        self.activity(
            Kind::ShelfAdded,
            Payload::Toast {
                icon,
                title: nutch_core::shelf::count(count),
                body: String::new(),
            },
        );
    }

    /// Cleans up after those that left, saves the list and redraws.
    fn shelf_changed(&mut self, left: &[nutch_core::shelf::Item]) {
        shelf_files::delete(left);
        if self.config.widgets.shelf.persist {
            shelf_files::save(&self.store.shelf);
        }
        let shelf = &self.store.shelf;
        self.store
            .thumbnails
            .retain(|&id, _| shelf.get(id).is_some());
        self.refresh();
        self.watch_shelf();
    }

    /// Forgets the files that are gone.
    fn prune_shelf(&mut self) {
        let left = self.store.shelf.prune(shelf_files::exists);
        if !left.is_empty() {
            self.shelf_changed(&left);
        }
    }

    /// Thumbnails are made only while the Shelf view is looked at, and let go
    /// when the island closes.
    fn watch_shelf(&mut self) {
        let looking = self.islands.iter().any(|w| w.showing(View::Shelf));
        if !looking {
            if !self.islands.iter().any(IslandWindow::expanded) {
                self.thumbs_asked.clear();
                self.store.thumbnails.clear();
            }
            return;
        }
        if self.thumbs_asked.is_empty() {
            self.prune_shelf();
        }
        let wanted: Vec<_> = self
            .store
            .shelf
            .items()
            .iter()
            .filter(|item| !self.thumbs_asked.contains(&item.id))
            .cloned()
            .collect();
        let Some(tx) = self.bus.clone().filter(|_| !wanted.is_empty()) else {
            return;
        };
        self.thumbs_asked.extend(wanted.iter().map(|item| item.id));
        let side = (shelf_view::THUMB * max_scale()).round() as u32;
        shelf_files::thumbnails(wanted, side, tx);
    }

    /// The pointer moved far enough from a press on something draggable.
    fn start_drag_out(&mut self, armed: Armed) {
        self.prune_shelf();
        let shelf = &self.store.shelf;
        let items: Vec<_> = match armed.source {
            DragSource::All => shelf.items().to_vec(),
            DragSource::One(id) => shelf.get(id).cloned().into_iter().collect(),
            DragSource::Shot => Vec::new(),
        };
        let Some(window) = self.islands.get(armed.island) else {
            return;
        };
        let shot = (armed.source == DragSource::Shot)
            .then(|| self.popup_shot())
            .flatten();
        if items.is_empty() && shot.is_none() {
            return;
        }
        self.drag_out = Some(DragOut {
            copy_only: shot.is_some(),
            island: armed.island,
            window: window.hit.window().hwnd(),
            ids: items.iter().map(|item| item.id).collect(),
            paths: items
                .into_iter()
                .map(|item| item.path)
                .chain(shot)
                .collect(),
        });
        self.dragging_out = true;
        self.event(armed.island, Event::ControlUsed);
    }

    fn dragged_out(&mut self, island: usize, ids: &[u64], effect: DROPEFFECT) {
        self.dragging_out = false;
        // Only the popup's own drag has no ids. Given up, the popup stays.
        if ids.is_empty() && effect != DROPEFFECT_NONE {
            self.finish_popup(Kind::Screenshot);
        }
        let rule = self.config.widgets.shelf.remove_on_drag_out;
        let left =
            self.store
                .shelf
                .dragged_out(ids, rule, effect == DROPEFFECT_MOVE, shelf_files::exists);
        if !left.is_empty() {
            self.shelf_changed(&left);
        }
        // The drag took the button's release and the pointer's leaving.
        if let Some(window) = self.islands.get_mut(island) {
            window.release();
        }
        let outside = gestures::cursor().is_some_and(|(x, y)| {
            self.islands
                .get(island)
                .is_some_and(|window| !window.contains(x, y))
        });
        if outside && let Some(window) = self.islands.get_mut(island) {
            window.hit.forget_hover();
            window.hover(false);
            self.event(island, Event::PointerLeave);
        }
    }

    /// One Claude Code hook: the rows and the ring follow, and what is news
    /// pops up.
    fn on_session(&mut self, hook: sessions::Hook, processes: Vec<u32>) {
        let popup = self.store.sessions.apply(hook, processes, Instant::now());
        self.watch_sessions();
        self.refresh();
        match popup {
            Some(sessions::Popup::NeedsYou { project, reason }) => self.activity(
                Kind::ClaudeNeedsYou,
                Payload::Card {
                    icon: CLAUDE,
                    title: project,
                    body: Some(reason),
                },
            ),
            Some(sessions::Popup::Done { project }) => self.activity(
                Kind::ClaudeDone,
                Payload::Card {
                    icon: CLAUDE,
                    title: project,
                    body: Some("Finished".to_owned()),
                },
            ),
            None => {}
        }
    }

    /// Drops the sessions that went silent and waits for the next one.
    fn watch_sessions(&mut self) {
        let settings = &self.config.widgets.claude.sessions;
        if !settings.enabled || !self.config.hooks.enabled {
            self.store.sessions.clear();
        }
        let stale = Duration::from_millis(settings.stale_after.as_millis());
        let now = Instant::now();
        if self.store.sessions.expire(now, stale) {
            self.refresh();
        }
        match self.store.sessions.expires_in(now, stale) {
            Some(wait) => self.arm(
                SESSION_TIMER,
                wait.as_millis().clamp(1, u32::MAX.into()) as u32,
            ),
            // Fails when the timer is not set, which is fine.
            None => {
                // SAFETY: our own window.
                let _ = unsafe { KillTimer(Some(self.controller.hwnd()), SESSION_TIMER) };
            }
        }
    }

    fn toggle_mute(&mut self) {
        if let Some(call) = &self.store.call {
            self.audio(audio::Command::SetCallMute(!call.muted));
        } else if let Some(input) = self.store.audio.input {
            self.audio(audio::Command::SetMicMute(!input.muted));
        }
    }

    /// The mute hotkey is held only during a call, unless the config says
    /// always.
    fn register_mute(&self) {
        let call = &self.config.widgets.call;
        let window = self.controller.hwnd();
        let wanted =
            call.enabled && (call.hotkey_scope == HotkeyScope::Always || self.store.call.is_some());
        if wanted {
            hotkeys::register(window, hotkeys::MUTE, &call.mute_hotkey);
        } else {
            hotkeys::unregister(window, hotkeys::MUTE);
        }
    }

    fn on_call(&mut self, call: Option<Call>) {
        let before = std::mem::replace(&mut self.store.call, call.clone());
        let began = before.as_ref().map(|call| call.started);
        if call.as_ref().map(|call| call.started) != began {
            self.store.call_icon = call
                .as_ref()
                .and_then(|call| icon::of_exe(&call.path))
                .map(Arc::new);
            self.register_mute();
        }
        self.refresh();
        match (before, call) {
            (None, Some(call)) => self.activity(
                Kind::CallStarted,
                Payload::Toast {
                    icon: self.store.call_icon.clone(),
                    title: call.app,
                    body: String::new(),
                },
            ),
            (Some(before), Some(call)) if before.muted != call.muted => {
                // The open views show it on their own tiles.
                if self.controls_open() {
                    return;
                }
                let level = nutch_core::store::Level {
                    percent: self.store.audio.input.map_or(100, |input| input.percent),
                    muted: call.muted,
                };
                self.activity(
                    Kind::MicMute,
                    Payload::Level {
                        icon: hud::microphone(level),
                        percent: if call.muted { 0 } else { level.percent },
                    },
                );
            }
            _ => {}
        }
    }

    fn on_call_ended(&mut self, call: Call, length: Duration) {
        let icon = icon::of_exe(&call.path).map(Arc::new);
        self.activity(
            Kind::CallEnded,
            Payload::Toast {
                icon,
                title: call.app,
                body: nutch_core::call::timer(length),
            },
        );
    }

    fn on_privacy(&mut self, sensor: Sensor, apps: Vec<privacy::App>) {
        let uses = privacy::merge(&self.store.privacy, sensor, apps);
        let before = std::mem::replace(&mut self.store.privacy, uses);
        let news = self
            .privacy
            .update(Instant::now(), &before, &self.store.privacy);
        self.refresh();
        if privacy::dots(&self.store.privacy, self.store.call.as_ref()).is_empty() {
            // Nothing is left to explain.
            self.broadcast(Event::OverDots(false));
        }
        if let Some((title, body)) = privacy::summary(&news) {
            let icon = news.first().and_then(|one| {
                let own = one.app.icon.clone();
                own.or_else(|| icon::of_exe(&one.app.path).map(Arc::new))
            });
            self.activity(Kind::PrivacyStarted, Payload::Toast { icon, title, body });
        }
    }

    /// Stops following the volumes of the apps.
    fn unwatch_apps(&mut self) {
        self.audio(audio::Command::WatchApps(false));
        self.store.app_volumes.clear();
    }

    fn audio(&self, command: audio::Command) {
        if let Some(audio) = &self.commands.audio {
            audio.run(command);
        }
    }

    /// Whether a Controls view is open, where the sliders show the change
    /// themselves.
    fn controls_open(&self) -> bool {
        self.islands.iter().any(|w| w.showing(View::Controls))
    }

    /// Gives the keyboard to the input window while a view wants text, and
    /// back to whoever had it once it no longer does.
    fn watch_typing(&mut self) {
        let wanted = self.islands.iter().position(IslandWindow::typing);
        match (wanted, &self.typing) {
            (Some(island), None) => match TextInput::new() {
                Ok(input) => self.typing = Some((island, input)),
                Err(err) => log::warn!("cannot take the keyboard: {err}"),
            },
            (None, Some(_)) => {
                if let Some((island, input)) = self.typing.take() {
                    input.close();
                    // The collapse that was held back happens now.
                    let away = self.islands.get(island).is_some_and(|w| {
                        gestures::cursor().is_some_and(|(x, y)| !w.contains(x, y))
                    });
                    if away {
                        self.event(island, Event::PointerLeave);
                    }
                }
            }
            _ => {}
        }
    }

    /// One typed character, to the view that asked for them.
    fn typed(&mut self, key: char) {
        let Some(island) = self.typing.as_ref().map(|(island, _)| *island) else {
            return;
        };
        // Ctrl+V.
        let keys: Vec<char> = if key == '\u{16}' {
            crate::text_input::clipboard()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control())
                .collect()
        } else {
            vec![key]
        };
        for key in keys {
            if let Some(action) = self.with_island(island, |window, shared| window.key(shared, key))
            {
                self.act(action);
            }
        }
        self.watch_typing();
    }

    fn event(&mut self, island: usize, event: Event) {
        let Some(window) = self.islands.get_mut(island) else {
            return;
        };
        let was_open = window.expanded();
        if self.pinned.as_ref().is_some_and(|pin| pin.island == island) {
            match event {
                // Back on the island: it closes as usual from here.
                Event::PointerEnter => self.pinned = None,
                Event::PointerLeave => return,
                _ => {}
            }
        }
        let Some(window) = self.islands.get_mut(island) else {
            return;
        };
        // While a line is typed the island stays put, wherever the pointer is.
        if event == Event::PointerLeave && window.typing() {
            return;
        }
        let on_dots = window.state.over_dots();
        let timed = window.shows_timer(&self.config);
        for effect in window.handle(event, &self.config) {
            self.effect(island, effect);
        }
        // What the dots mean is drawn where popups are, which are back after.
        if self
            .islands
            .get(island)
            .is_some_and(|window| window.state.over_dots() != on_dots)
        {
            self.refresh();
        }
        // The time left was not kept up while it was out of sight.
        if self.store.timer.is_active()
            && self
                .islands
                .get(island)
                .is_some_and(|window| window.shows_timer(&self.config) != timed)
        {
            self.refresh();
        }
        // A view that waits to be looked at is drawn now.
        if !was_open && self.islands.get(island).is_some_and(IslandWindow::expanded) {
            self.refresh();
        }
        if was_open && self.islands.get(island).is_some_and(|w| !w.expanded()) {
            if self.pinned.as_ref().is_some_and(|pin| pin.island == island) {
                self.pinned = None;
            }
            if self
                .tray_menu
                .as_ref()
                .is_some_and(|w| w.island() == island)
            {
                self.close_tray_menu();
            }
            // Nobody looks at the lists any more.
            if let Some(network) = &self.commands.network
                && !self.is_joining()
            {
                network.close();
            }
            if let Some(bluetooth) = &self.commands.bluetooth {
                bluetooth.manage(nutch_core::bluetooth::Command::Watch(false));
            }
            if !self.is_joining() {
                self.store.wifi = Default::default();
            }
            self.store.bluetooth_manage = Default::default();
            // An island that stays open may be the one showing them.
            if !self.islands.iter().any(IslandWindow::expanded) {
                self.unwatch_apps();
            }
            let wait = tokens::get().motion.content.out_ms + SETTLE_AFTER_MS;
            self.arm(SETTLE_TIMER, wait as u32);
        }
        self.watch_expanded();
        self.watch_gestures();
        self.watch_typing();
        self.mark_read();
        self.watch_shelf();
        self.watch_phone_view();
        self.watch_popup();
    }

    fn broadcast(&mut self, event: Event) {
        for island in 0..self.islands.len() {
            self.event(island, event);
        }
    }

    /// Hides the islands whose monitor has a fullscreen app (or one with a
    /// `hide` rule), turns those with a `strip` rule in front into the strip,
    /// and brings the others back.
    fn update_fullscreen(&mut self) {
        let front = foreground::window();
        let behavior = &self.config.behavior;
        let mut changes = Vec::with_capacity(self.islands.len());
        for island in &mut self.islands {
            let m = island.monitor;
            let on_this = front.as_ref().filter(|w| {
                let (x, y) = (w.rect.x + w.rect.width / 2, w.rect.y + w.rect.height / 2);
                (m.x..m.x + m.width).contains(&x) && (m.y..m.y + m.height).contains(&y)
            });
            island.fullscreen = match on_this {
                Some(window) => fullscreen::hides(behavior, window, m).then_some(window.id),
                // Focus is elsewhere; a fullscreen app stays so until it stops
                // covering its monitor. A `hide` rule needs the focus.
                None => island.fullscreen.filter(|&id| {
                    foreground::describe(HWND(id as *mut _)).is_some_and(|window| {
                        fullscreen::rule(behavior, &window.exe).is_none()
                            && fullscreen::hides(behavior, &window, m)
                    })
                }),
            };
            let strip = on_this.is_some_and(|window| fullscreen::strips(behavior, window));
            changes.push((island.fullscreen.is_some(), strip));
        }
        for (island, (hidden, strip)) in changes.into_iter().enumerate() {
            self.event(island, Event::Strip(strip));
            self.event(island, Event::Fullscreen(hidden));
        }
    }

    /// Rereads the keyboard layout. `switched` is the shell saying the user
    /// changed it; otherwise a change in the same window counts as one too.
    fn update_language(&mut self, switched: bool) {
        let activity = self.config.activities.language_changed.enabled;
        let listed = self
            .config
            .profiles
            .values()
            .any(|profile| profile.views.contains(&View::Controls));
        if !listed && !providers::used(&self.config, "language") && activity == Some(false) {
            return;
        }
        let window = language::foreground();
        let same_window = window == self.language_window;
        self.language_window = window;
        let Some(mut now) = language::read() else {
            return;
        };
        let language = &self.config.widgets.language;
        layout_label::label(&mut now.layouts, &language.labels, language.auto_labels);
        let now = Some(now);
        if now == self.store.language {
            return;
        }
        let before = std::mem::replace(&mut self.store.language, now);
        if let Some(layout) = self.store.language.as_ref().and_then(|l| l.layout()) {
            log::info!(
                "keyboard layout: {} ({}, keyboard \"{}\")",
                layout.code,
                layout.name,
                layout.keyboard
            );
        }
        self.refresh();
        let (Some(before), Some(now)) = (before, &self.store.language) else {
            return;
        };
        if before.current != now.current
            && (switched || same_window)
            && let Some(layout) = now.layout()
        {
            let text = layout.code.clone();
            self.activity(
                Kind::LanguageChanged,
                Payload::Status {
                    icon: KEYBOARD,
                    text,
                    color: None,
                },
            );
        }
    }

    /// Rereads the window in front, if a widget shows it.
    fn update_window(&mut self) {
        if !providers::used(&self.config, "active_window") {
            return;
        }
        let window = foreground::active(&mut self.icons);
        if window != self.store.window {
            self.store.window = window;
            self.refresh();
        }
    }

    fn win_event(&mut self, kind: usize) {
        if kind == winevents::FOREGROUND {
            // Another window took the keyboard: the line is given up.
            if self.typing.as_ref().is_some_and(|(_, input)| input.lost()) {
                self.typed('\u{1b}');
            }
            if let Some(events) = &mut self.win_events {
                events.follow_foreground();
            }
            self.update_fullscreen();
            self.raise_islands();
            self.update_window();
            self.update_language(false);
        } else if kind == winevents::MOVED {
            self.update_fullscreen();
        } else if kind == winevents::RENAMED {
            self.update_window();
        } else {
            self.update_language(false);
        }
    }

    /// Takes the front back from always-on-top windows that came after ours.
    /// Done when the foreground changes, which is when another app is most
    /// likely to have raised itself, and when the shell or the screen comes
    /// back.
    fn raise_islands(&self) {
        for island in &self.islands {
            island.raise();
        }
    }

    /// The pointer touched the top edge of a monitor whose island is away.
    fn edge_message(&mut self, message: &MSG) -> bool {
        let Some(index) = self
            .islands
            .iter()
            .position(|w| w.edge_window() == Some(message.hwnd))
        else {
            return false;
        };
        if message.message == WM_MOUSEMOVE {
            let effects = self.islands[index].reveal(&self.config);
            for effect in effects {
                self.effect(index, effect);
            }
            self.watch_expanded();
        } else if message.message == WM_MOUSELEAVE {
            self.event(index, Event::EdgeRelease);
        }
        true
    }

    /// Asks the window manager the workspaces came from; with `wm: auto`
    /// others run too, and Wyndow also answers as GlazeWM.
    fn workspace(&self, command: workspaces::Command) {
        match self.store.workspaces_wm {
            Some(WindowManager::Wyndow) => {
                if let Some(wyndow) = &self.commands.wyndow {
                    wyndow.run(workspaces::tiling(&command));
                }
            }
            Some(WindowManager::Glazewm) => {
                if let Some(glazewm) = &self.commands.glazewm {
                    glazewm.run(workspaces::tiling(&command));
                }
            }
            Some(WindowManager::Komorebi) => {
                if let Some(komorebi) = &self.commands.komorebi {
                    komorebi.run(command);
                }
            }
            Some(WindowManager::Auto) | None => {}
        }
    }

    /// A wheel tick on the dots: the next or previous workspace of one
    /// monitor. That is the island's own with Wyndow and GlazeWM, whose `--next-workspace`
    /// would cycle through every monitor's; with Komorebi it is
    /// `widgets.workspaces.wheel_monitor`, the focused one by default as in
    /// Komorebi's own cycling.
    fn step_workspace(&self, island: usize, direction: Direction) {
        let Some(window) = self.islands.get(island) else {
            return;
        };
        let options = &self.config.widgets.workspaces;
        let monitors = self.store.workspaces.as_deref().unwrap_or_default();
        let focused = self.store.workspaces_wm == Some(WindowManager::Komorebi)
            && options.wheel_monitor == WheelMonitor::Focused;
        let monitor = if focused {
            monitors
                .iter()
                .find(|m| m.workspaces.iter().any(|w| w.focused))
        } else {
            monitors
                .iter()
                .find(|m| m.device.eq_ignore_ascii_case(&window.device))
        };
        let Some(monitor) = monitor else {
            return;
        };
        let next = direction == Direction::Next;
        let Some((index, name)) =
            workspaces::wheel(monitor, next, options.wrap, options.hide_empty_workspaces)
        else {
            return;
        };
        self.workspace(workspaces::Command::Focus {
            device: monitor.device.clone(),
            index,
            name: name.to_owned(),
        });
    }

    /// Starts or stops the gesture check.
    fn watch_gestures(&mut self) {
        let ghost = self.config.behavior.ghost.enabled;
        let wanted = self.dragging
            || self.zones > 0
            || self
                .islands
                .iter()
                .any(|w| w.state.ghost() || ghost && w.state.pointer_over());
        if wanted == self.checking {
            return;
        }
        self.checking = wanted;
        let window = Some(self.controller.hwnd());
        // SAFETY: a timer on our own window. Killing one that is not set fails,
        // which is fine.
        unsafe {
            if wanted {
                if SetTimer(window, GHOST_TIMER, GHOST_CHECK_MS, None) == 0 {
                    log::warn!("SetTimer failed; ghost mode is unavailable");
                }
            } else {
                let _ = KillTimer(window, GHOST_TIMER);
            }
        }
    }

    /// Reads the modifier and, for ghosted or dragged-over islands, the pointer,
    /// which sends them no messages.
    fn check_gestures(&mut self) {
        let behavior = &self.config.behavior;
        let held = behavior.ghost.enabled && gestures::modifier_down(behavior.ghost.modifier);
        let cursor = gestures::cursor();
        let dragging = self.dragging && gestures::primary_button_down();
        let drag_ended = self.dragging && !dragging;
        self.dragging = dragging;
        if !dragging && self.zones > 0 {
            self.zones -= 1;
            if self.zones == 0 {
                self.islands.iter_mut().for_each(|w| w.set_zone(None));
            }
        }
        // A drag ghosts an island it has stayed over for two ticks, which
        // leaves the drop target the time to say that it brings files.
        let was_over_island = self.drag_over;
        self.drag_over = None;
        for island in 0..self.islands.len() {
            let window = &self.islands[island];
            let over = cursor.is_some_and(|(x, y)| window.contains(x, y));
            let (ghost, was_over) = (window.state.ghost(), window.state.pointer_over());
            if (ghost || dragging) && over != was_over {
                self.event(
                    island,
                    if over {
                        Event::PointerEnter
                    } else {
                        Event::PointerLeave
                    },
                );
            }
            if drag_ended {
                self.event(island, Event::Drag(false));
            } else if dragging {
                if over {
                    self.drag_over = Some(island);
                }
                let stayed = over && was_over_island == Some(island);
                let through = self.config.behavior.drag_through && self.incoming.is_none();
                self.event(island, Event::Drag(stayed && through));
            }
            let window = &self.islands[island];
            if window.state.pointer_over() || window.state.ghost() {
                self.event(island, Event::GhostModifier(held));
            }
        }
        self.watch_gestures();
    }

    /// Something outside may be being dragged.
    fn drag_started(&mut self) {
        let over =
            gestures::cursor().is_some_and(|(x, y)| self.islands.iter().any(|w| w.contains(x, y)));
        if !over {
            self.dragging = true;
            // Wide enough to hear files coming.
            self.zones = ZONE_LINGER;
            let radius = self.config.widgets.shelf.radius;
            self.islands
                .iter_mut()
                .for_each(|w| w.set_zone(Some(radius)));
            self.watch_gestures();
        }
    }

    fn effect(&mut self, island: usize, effect: Effect) {
        match effect {
            Effect::Workspace(direction) => self.step_workspace(island, direction),
            Effect::Page(direction) => {
                let Some(paint) = &self.paint else { return };
                let shared = Shared {
                    compositor: &self.compositor,
                    paint,
                    config: &self.config,
                    store: &self.store,
                    accent: self.accent,
                };
                if let Some(window) = self.islands.get_mut(island) {
                    window.page(&shared, direction);
                }
                self.mark_read();
                self.watch_shelf();
                self.watch_phone_view();
            }
            _ => {}
        }
    }

    /// Tells the polled providers whether anything on screen needs them.
    fn update_demand(&mut self) {
        let wanted = |wanted: bool| {
            if wanted {
                Demand::Visible
            } else {
                Demand::None
            }
        };
        let system = self.islands.iter().any(|w| w.showing(View::System));
        let ring = self
            .islands
            .iter()
            .any(|w| w.shows_widget(&self.config, "cpu") || w.shows_widget(&self.config, "ram"));
        // With a System view to open, CPU, memory and network keep their
        // history slowly; the GPU is left alone until it is looked at.
        let history = self
            .config
            .profiles
            .values()
            .any(|profile| profile.views.contains(&View::System));
        let sampled = |seen: bool| match seen {
            true => Demand::Visible,
            false if history => Demand::Background,
            false => Demand::None,
        };
        self.providers.set_demand("stats", sampled(system || ring));
        self.providers.set_demand("traffic", sampled(system));
        for id in ["gpu", "disk"] {
            self.providers.set_demand(id, wanted(system));
        }
        // The open windows are only followed while somebody looks at them.
        let apps = self.islands.iter().any(|w| w.showing(View::Apps));
        self.providers.set_demand("apps", wanted(apps));
        // External monitors are read when their slider comes on screen.
        let controls = self.controls_open();
        self.providers.set_demand("brightness", wanted(controls));
        // What was only stored while unseen is drawn when it comes on screen.
        let seen = system || ring;
        if seen && !self.stats_seen {
            self.stats_seen = true;
            self.refresh();
        }
        self.stats_seen = seen;
        let Some(scripts) = &self.commands.scripts else {
            return;
        };
        // An interval script runs only while its slot or tile is on screen.
        let shown: HashSet<String> = self
            .config
            .scripts
            .iter()
            .filter(|_| !self.providers.paused())
            .filter(|script| {
                system && script.view == Some(View::System)
                    || self
                        .islands
                        .iter()
                        .any(|w| w.shows_widget(&self.config, &script.id))
            })
            .map(|script| script.id.clone())
            .collect();
        if shown != self.scripts_shown {
            scripts.visible(&shown);
            self.scripts_shown = shown;
        }
    }

    /// Redraws for a new figure only if somebody can see it.
    fn refresh_stats(&mut self) {
        if self.stats_seen {
            self.refresh();
        }
    }

    /// Esc and outside clicks are watched only while an island is expanded.
    /// What the islands show also decides what is polled.
    fn watch_expanded(&mut self) {
        self.update_demand();
        let wanted = self.islands.iter().any(IslandWindow::expanded);
        if wanted && self.expanded_input.is_none() {
            self.expanded_input = Some(ExpandedInput::new(self.controller.hwnd()));
        } else if !wanted {
            self.expanded_input = None;
        }
    }

    /// Drags are watched for the shelf as much as for drag-through.
    fn watch_drags(&mut self) {
        if self.drag_watch.is_none() {
            self.drag_watch = Some(DragWatch::new(self.controller.hwnd()));
        }
    }

    fn open_menu(&mut self, kind: Menu) {
        self.close_menu();
        // While paused there are no islands and nothing to draw with.
        let own = match self.paint {
            Some(_) => None,
            None => match Paint::new(&self.compositor, &self.controller) {
                Ok(paint) => Some(paint),
                Err(err) => return log::warn!("no menu: {err}"),
            },
        };
        let Some(paint) = own.as_ref().or(self.paint.as_ref()) else {
            return;
        };
        if let Some(own) = &own {
            let soft = tokens::get().color.accent_tile_opacity;
            if let Err(err) = own.accents.set(self.accent, soft, None) {
                log::warn!("accent: {err}");
            }
        }
        let shared = Shared {
            compositor: &self.compositor,
            paint,
            config: &self.config,
            store: &self.store,
            accent: self.accent,
        };
        let popup = menu::Popup::new(
            kind,
            &self.compositor,
            &self.controller,
            &shared,
            self.look.acrylic,
        );
        match popup {
            Ok(popup) => self.menu = Some((popup, own)),
            Err(err) => log::warn!("no menu: {err}"),
        }
    }

    fn close_menu(&mut self) {
        if let Some((popup, _paint)) = self.menu.take() {
            popup.close();
        }
        // An island held open for the menu closes as usual again, at once if
        // the pointer is no longer over it.
        if let Some(pin) = self.pinned.take_if(|pin| pin.own_menu) {
            let over = gestures::cursor().is_some_and(|(x, y)| {
                self.islands
                    .get(pin.island)
                    .is_some_and(|w| w.contains(x, y))
            });
            if !over {
                self.event(pin.island, Event::PointerLeave);
            }
        }
    }

    /// Returns whether the message was consumed.
    fn menu_message(&mut self, message: &MSG) -> bool {
        let Some((popup, _)) = &mut self.menu else {
            return false;
        };
        let answer = popup.message(message);
        self.menu_answer(answer);
        // Dispatching it would only beep; the rest goes on, so that keys
        // become characters.
        message.message == WM_SYSCHAR
    }

    fn menu_answer(&mut self, answer: menu::Answer) {
        match answer {
            menu::Answer::Stay => {}
            menu::Answer::Close => self.close_menu(),
            menu::Answer::Choose(command) => {
                self.close_menu();
                self.command(command);
            }
        }
    }

    fn command(&mut self, command: menu::Command) {
        use menu::Command;
        match command {
            Command::ClearShelf => self.act(Action::ClearShelf),
            Command::CloseWindow(handle) => open_app::close_window(handle),
            Command::MinimizeWindow(handle) => open_app::minimize_window(handle),
            Command::Settings => open_settings(None),
            Command::TogglePause => {
                self.hidden = !self.hidden;
                self.rebuild();
            }
            Command::Reload => self.reload(),
            Command::OpenConfigFolder => {
                if let Some(folder) = file::path().and_then(|p| p.parent().map(PathBuf::from)) {
                    system::open(&folder.to_string_lossy());
                }
            }
            Command::OpenLogs => {
                if let Some(folder) = logger::folder() {
                    system::open(&folder.to_string_lossy());
                }
            }
            // SAFETY: ends this thread's message loop.
            Command::Quit => unsafe { PostQuitMessage(0) },
        }
    }

    /// Reads the file again, also when it has not changed.
    fn reload(&mut self) {
        let Some(path) = file::path() else { return };
        match file::load(&path) {
            Ok(config) => self.apply_config(Arc::new(config)),
            Err(err) => self.on_msg(Msg::ConfigError(err)),
        }
    }

    fn register_hotkeys(&self) {
        let window = self.controller.hwnd();
        hotkeys::register(window, hotkeys::OPEN, &self.config.behavior.open_hotkey);
        hotkeys::register(window, hotkeys::STASH, &self.config.behavior.stash_hotkey);
    }

    /// The island on the monitor the pointer is on, else the first.
    fn island_under_pointer(&self) -> usize {
        let mut point = POINT::default();
        // SAFETY: a valid out pointer.
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            return 0;
        }
        self.islands
            .iter()
            .position(|w| {
                let m = w.monitor;
                (m.x..m.x + m.width).contains(&point.x) && (m.y..m.y + m.height).contains(&point.y)
            })
            .unwrap_or(0)
    }

    fn hotkey(&mut self, id: i32) -> bool {
        match id {
            hotkeys::OPEN => {
                let island = self.island_under_pointer();
                self.event(island, Event::OpenHotkey);
            }
            hotkeys::STASH => self.broadcast(Event::StashHotkey),
            hotkeys::MUTE => self.toggle_mute(),
            // An open menu is what Esc closes first.
            hotkeys::ESCAPE if self.menu.is_some() => {
                if let Some((menu, _)) = &mut self.menu {
                    let answer = menu.escape();
                    self.menu_answer(answer);
                }
            }
            // While a line is typed, Esc only gives up on it.
            hotkeys::ESCAPE if self.typing.is_some() => self.typed('\u{1b}'),
            hotkeys::ESCAPE => self.dismiss(Event::Escape),
            _ => return false,
        }
        true
    }

    /// Closes the islands, and lets a pinned one know the pointer had left.
    fn dismiss(&mut self, event: Event) {
        let pinned = self.pinned.take();
        self.broadcast(event);
        if let Some(pin) = pinned {
            self.event(pin.island, Event::PointerLeave);
        }
    }

    fn mouse_down(&mut self, x: i32, y: i32) {
        // A click on the menu is not a click outside the island.
        if self.menu.as_ref().is_some_and(|(m, _)| m.contains(x, y)) {
            return;
        }
        // Anywhere else, the menu closes, also over the island, which never
        // takes the keyboard from it; the click then does what it would.
        if self.menu.is_some() {
            self.close_menu();
        }
        // A click on an expanded island is that island's business.
        if self
            .islands
            .iter()
            .any(|w| w.expanded() && w.contains(x, y))
        {
            return;
        }
        if let Some(pin) = &self.pinned
            && pin
                .menu_of
                .is_some_and(|process| gestures::on_menu(x, y, process))
        {
            return;
        }
        self.dismiss(Event::ClickOutside);
    }

    /// Cross-fades the surfaces if the system state now asks for the other one.
    fn update_surface(&mut self) {
        let acrylic = wants_acrylic(
            self.config.appearance.surface,
            self.battery_saver,
            system::transparency(),
        );
        if acrylic == self.look.acrylic {
            return;
        }
        self.look.acrylic = acrylic;
        log::info!("surface: {}", if acrylic { "acrylic" } else { "solid" });
        for window in &self.islands {
            if let Err(err) = window.island.set_acrylic(acrylic, true) {
                log::error!("surface cross-fade failed: {err}");
            }
        }
    }

    fn on_msg(&mut self, msg: Msg) {
        match msg {
            Msg::ConfigChanged(config) => self.apply_config(config),
            Msg::ConfigError(err) => {
                log::warn!("config error: {err}");
                self.activity(
                    Kind::ConfigError,
                    Payload::Text(format!("Config error: {err}")),
                );
            }
            Msg::ClaudeSession(hook, processes) => self.on_session(hook, processes),
            Msg::Call(call) => self.on_call(call),
            Msg::Privacy(sensor, apps) => self.on_privacy(sensor, apps),
            Msg::ShelfSaved(saved) => self.on_shelf_saved(saved),
            Msg::ShelfThumbnail(id, pixels) => {
                // Not one that closing has let go since.
                if self.thumbs_asked.contains(&id) {
                    self.store.thumbnails.insert(id, pixels);
                    self.refresh();
                }
            }
            Msg::CallEnded(call, length) => self.on_call_ended(call, length),
            Msg::AudioSwitchFailed => system::open("ms-settings:sound"),
            Msg::Workspaces(wm, workspaces)
                if workspaces::accepts(self.store.workspaces_wm, wm, workspaces.is_some()) =>
            {
                // Of the same window manager only: the first listing, or a
                // change of source, is not a switch.
                let switched = match (&self.store.workspaces, &workspaces) {
                    (Some(before), Some(after)) if self.store.workspaces_wm == Some(wm) => {
                        workspaces::switched(before, after).map(str::to_owned)
                    }
                    _ => None,
                };
                self.store.workspaces_wm = workspaces.is_some().then_some(wm);
                self.store.workspaces = workspaces;
                self.refresh();
                if let Some(name) = switched {
                    self.activity(
                        Kind::WorkspaceChanged,
                        Payload::Status {
                            icon: '\u{E8A9}',
                            text: format!("Workspace {name}"),
                            color: None,
                        },
                    );
                }
            }
            Msg::Workspaces(..) => {}
            Msg::Wyndow(event) => {
                if let Some(popup) = workspaces::wyndow_popup(&event) {
                    let color = popup.warning.then(|| tokens::get().color.state.warn);
                    self.activity(
                        popup.kind,
                        Payload::Status {
                            icon: popup.icon,
                            text: popup.text,
                            color,
                        },
                    );
                }
            }
            Msg::Media(media) => self.on_media(media),
            Msg::Battery(battery) => self.on_battery(battery),
            Msg::Bluetooth(state) => self.on_bluetooth(state),
            Msg::Notifications(inbox) => self.on_notifications(inbox),
            Msg::Updates(source, packages) => self.on_updates(source, packages),
            Msg::UpdateReady => {
                self.update_ready = true;
                self.install_when_quiet();
            }
            Msg::UpdateNote(text) => {
                self.activity(Kind::UpdatesAvailable, nutch_core::self_update::note(text));
            }
            Msg::Tray(icons) => {
                self.store.tray = icons;
                self.refresh();
            }
            Msg::Apps(apps) => {
                self.store.apps = apps;
                self.refresh();
            }
            Msg::WifiScan(scan) => {
                self.store.wifi = scan;
                self.refresh();
                self.watch_hotspot();
            }
            Msg::BluetoothManage(manage) => {
                self.store.bluetooth_manage = manage;
                self.refresh();
            }
            Msg::Devices(devices) => {
                self.store.devices = devices;
                self.refresh();
            }
            Msg::Dnd(on) => {
                self.store.dnd = on;
                self.timer_saw_dnd();
                self.refresh();
            }
            Msg::WifiRadio(on) => {
                self.store.wifi_radio = on;
                self.refresh();
            }
            Msg::Overlay(mode) => {
                self.store.overlay = mode;
                self.refresh();
            }
            Msg::Network(network) => {
                self.store.network = Some(network);
                self.refresh();
            }
            Msg::Audio(audio, switched) => self.on_audio(audio, switched),
            Msg::Brightness(percent, changed) => {
                self.store.brightness = Some(percent);
                self.refresh();
                if changed && !self.controls_open() {
                    self.activity(
                        Kind::Brightness,
                        Payload::Level {
                            icon: hud::BRIGHTNESS,
                            percent,
                        },
                    );
                }
            }
            Msg::Monitors(panel, monitors) => {
                self.store.panel = panel;
                self.store.monitors = monitors;
                self.refresh();
            }
            Msg::AppVolumes(volumes) => {
                self.store.app_volumes = volumes;
                self.refresh();
            }
            Msg::Screenshot(path, picture) => self.on_screenshot(path, picture),
            Msg::Cpu(percent, processor) => {
                let length = self.config.widgets.stats.history as usize;
                self.store.stats.cpu.push(percent, length);
                self.store.stats.processor = Some(processor);
                self.refresh_stats();
            }
            Msg::Memory(memory) => {
                let length = self.config.widgets.stats.history as usize;
                self.store.stats.memory = Some(memory);
                self.store.stats.ram.push(memory.percent(), length);
                self.refresh_stats();
            }
            Msg::Gpu(samples) => {
                let length = self.config.widgets.stats.history as usize;
                self.store.stats.set_gpus(samples, length);
                self.refresh();
            }
            Msg::Traffic(traffic) => {
                let length = self.config.widgets.stats.history as usize;
                self.store.stats.traffic = Some(traffic);
                self.store.stats.download.push(traffic.down as f32, length);
                self.store.stats.upload.push(traffic.up as f32, length);
                self.refresh_stats();
            }
            Msg::Disks(volumes) => {
                self.store.stats.volumes = volumes;
                self.refresh();
            }
            Msg::Weather(weather) => {
                self.store.weather = Some(weather);
                self.refresh();
            }
            Msg::Claude(usage) => self.on_claude(usage),
            Msg::Script(id, output) => self.on_script(id, output),
            Msg::Phone(phones) => self.on_phone(phones),
            Msg::PhoneNews(news) => self.on_phone_news(news),
            Msg::PhoneOrder(window, order) => self.order_phone(window, order),
            Msg::PhoneFiles(paths) => self.send_to_phone(paths),
            Msg::Debug(text) => log::debug!("{text}"),
        }
    }

    /// Keeps what a script widget shows, and passes on what it announces.
    fn on_script(&mut self, id: Option<String>, mut output: nutch_core::script::Output) {
        let announcement = output.activity.take();
        if let Some(id) = id
            && output.changes_widget()
            && self.store.scripts.get(&id) != Some(&output)
        {
            self.store.scripts.insert(id, output);
            self.refresh();
        }
        if let Some(note) = announcement {
            let now = self.now_ms();
            let payload = Payload::Note {
                title: note.title,
                body: note.body,
            };
            if self
                .scheduler
                .push_for(now, Kind::Script, payload, note.duration_ms, &self.config)
            {
                self.activity_changed();
            }
        }
    }

    /// Announces the limits that went past a level since the last figures.
    fn on_claude(&mut self, usage: Option<nutch_core::claude::Usage>) {
        let before = std::mem::replace(&mut self.store.claude, usage.clone());
        if before == usage {
            return;
        }
        self.refresh();
        let (Some(before), Some(now)) = (
            before.and_then(|usage| usage.record),
            usage.and_then(|usage| usage.record),
        ) else {
            return;
        };
        let at = nutch_core::claude::thresholds(&self.config);
        let crossed = nutch_core::claude::crossed(&before, &now, at);
        let Some(highest) = crossed.iter().map(|&(.., level)| level).max() else {
            return;
        };
        let state = &tokens::get().color.state;
        let color = if Some(&highest) == at.iter().max() {
            state.crit
        } else {
            state.warn
        };
        let text = crossed
            .iter()
            .map(|(name, percent, _)| format!("{name} {percent:.0}%"))
            .collect::<Vec<_>>()
            .join(" \u{b7} ");
        self.activity(
            Kind::ClaudeThreshold,
            Payload::Status {
                icon: CLAUDE,
                text,
                color: Some(color),
            },
        );
    }

    /// A new track, play or pause announces itself, once something was
    /// already known.
    fn on_media(&mut self, media: Option<Arc<Media>>) {
        let before = std::mem::replace(&mut self.store.media, media.clone());
        self.refresh();
        let (Some(before), Some(media)) = (before, media) else {
            return;
        };
        if !before.same_track(&media) || before.playing != media.playing {
            self.activity(Kind::MediaTrackChanged, Payload::Media(media));
        } else if self
            .scheduler
            .amend(Kind::MediaTrackChanged, Payload::Media(media))
        {
            // The art often follows the title.
            self.refresh();
        }
    }

    /// Shows what the user changed. A switch of device is not a change.
    fn on_audio(&mut self, audio: Audio, switched: bool) {
        let before = std::mem::replace(&mut self.store.audio, audio);
        self.refresh();
        // The open Controls view shows the change on its own sliders.
        if switched || self.controls_open() {
            return;
        }
        if let (Some(old), Some(new)) = (before.output, audio.output)
            && old != new
        {
            self.activity(
                Kind::Volume,
                Payload::Level {
                    icon: hud::volume(new),
                    percent: if new.muted { 0 } else { new.percent },
                },
            );
        }
        if let (Some(old), Some(new)) = (before.input, audio.input)
            && old.muted != new.muted
        {
            self.activity(
                Kind::MicMute,
                Payload::Level {
                    icon: hud::microphone(new),
                    percent: if new.muted { 0 } else { new.percent },
                },
            );
        }
    }

    /// Announces plugging, unplugging and the low levels of the config.
    fn on_battery(&mut self, battery: Option<Battery>) {
        let before = std::mem::replace(&mut self.store.battery, battery);
        self.refresh();
        let (Some(before), Some(now)) = (before, battery) else {
            return;
        };
        let state = &tokens::get().color.state;
        if before.on_ac != now.on_ac {
            // Windows can stop blurring behind a window on battery and does
            // not start again for one that is already there.
            if self.look.acrylic {
                self.arm(GLASS_TIMER, GLASS_DELAY_MS);
            }
            self.activity(
                Kind::PowerPlugged,
                Payload::Status {
                    icon: power::glyph(now.percent, now.on_ac),
                    text: format!("{}%", now.percent),
                    color: None,
                },
            );
        }
        let at = self.config.activities.power_low.at.clone();
        if let Some(level) = power::crossed(&before, &now, &at.unwrap_or(vec![20, 10])) {
            let color = if level <= power::CRITICAL {
                state.crit
            } else {
                state.warn
            };
            self.activity(
                Kind::PowerLow,
                Payload::Status {
                    icon: power::glyph(now.percent, false),
                    text: format!("{}%", now.percent),
                    color: Some(color),
                },
            );
        }
    }

    /// Announces devices that connect after the first listing.
    fn on_bluetooth(&mut self, state: Bluetooth) {
        let before = self.store.bluetooth.replace(state.clone());
        self.refresh();
        let Some(before) = before else { return };
        for device in bluetooth::connected(&before, &state) {
            let icon = bluetooth::icon(&self.config.widgets.bluetooth, &device.name);
            self.activity(
                Kind::BluetoothConnected,
                Payload::Device {
                    icon,
                    name: device.name.clone(),
                    battery: device.battery,
                },
            );
        }
    }

    /// Applies a change of Windows' "Animation effects" setting.
    fn update_motion(&mut self) {
        let Ok(tokens) = system::tokens(&self.config) else {
            return;
        };
        if tokens.motion.reduced == tokens::get().motion.reduced {
            return;
        }
        log::info!("reduced motion: {}", tokens.motion.reduced);
        tokens::set(tokens);
        self.rebuild();
    }

    fn apply_config(&mut self, config: Arc<Config>) {
        match system::tokens(&config) {
            Ok(tokens) => tokens::set(tokens),
            Err(err) => {
                log::warn!("config error: {err}");
                return;
            }
        }
        log::info!("config applied");
        self.cross_fade = config.appearance.theme != self.config.appearance.theme;
        let kept = self.config.widgets.shelf.persist;
        // Another window manager's dots are not this one's.
        if config.widgets.workspaces.wm != self.config.widgets.workspaces.wm {
            self.store.workspaces = None;
            self.store.workspaces_wm = None;
        }
        if config.behavior.dnd_popups != self.config.behavior.dnd_popups {
            self.store.dnd_popups = config.behavior.dnd_popups;
            flavour::forget();
            self.timer_saw_flavour();
        }
        self.timer_reconfigured(&config);
        let hides = self.config.widgets.phone.hide_duplicates;
        self.config = config;
        if self.config.widgets.phone.hide_duplicates != hides {
            self.show_inbox();
        }
        if self.store.caffeine {
            self.set_caffeine(true);
        }
        if self.config.widgets.shelf.persist && !kept {
            shelf_files::save(&self.store.shelf);
        }
        if !self.config.widgets.updates.nutch.enabled {
            self.store.updates.remove(&Source::Nutch);
            self.update_ready = false;
        }
        // The audio provider starts afresh and says if a call is on.
        self.store.call = None;
        // So do the sources of the privacy dots, and what is on is not news.
        self.store.privacy.clear();
        self.privacy = privacy::Tracker::new(Instant::now());
        self.register_mute();
        self.watch_sessions();
        self.register_hotkeys();
        self.watch_drags();
        if let Some(tx) = &self.bus {
            let scale = max_scale();
            self.commands = providers::restart(&mut self.providers, tx, &self.config, scale);
            // The new threads have been told nothing yet.
            self.scripts_shown.clear();
            self.store
                .scripts
                .retain(|id, _| self.config.scripts.iter().any(|s| s.id == *id));
            self.update_demand();
            self.watch_phone();
        }
        self.look = Look {
            variant: variant(self.config.appearance.shape),
            acrylic: wants_acrylic(
                self.config.appearance.surface,
                self.battery_saver,
                system::transparency(),
            ),
        };
        self.rebuild();
    }

    fn activity(&mut self, kind: Kind, payload: Payload) {
        let now = self.now_ms();
        if self.scheduler.push(now, kind, payload, &self.config) {
            self.activity_changed();
        }
    }

    fn activity_changed(&mut self) {
        // Content first, so the layer is ready when it fades in.
        self.refresh();
        let kind = self.scheduler.current().map(|activity| activity.kind);
        self.broadcast(Event::Activity(kind));
        self.arm_activity();
    }

    /// Sets the countdown to the end of what shows.
    fn arm_activity(&self) {
        let now = self.now_ms();
        // SAFETY: timers on our own window.
        unsafe {
            match self.scheduler.deadline_ms() {
                Some(deadline) => {
                    let wait = deadline.saturating_sub(now).clamp(1, u32::MAX.into()) as u32;
                    if SetTimer(Some(self.controller.hwnd()), ACTIVITY_TIMER, wait, None) == 0 {
                        log::warn!("SetTimer failed; the activity will not end");
                    }
                }
                // Fails if the timer is not set, which is fine.
                None => {
                    let _ = KillTimer(Some(self.controller.hwnd()), ACTIVITY_TIMER);
                }
            }
        }
    }

    fn session(&mut self, event: usize) {
        match event {
            session_event::LOCKED => {
                self.locked = true;
                if self.update_ready {
                    self.install_when_quiet();
                }
            }
            session_event::UNLOCKED => self.locked = false,
            session_event::DISPLAY_OFF => self.display_off = true,
            session_event::DISPLAY_ON => self.display_off = false,
            _ => return,
        }
        if matches!(event, session_event::UNLOCKED | session_event::DISPLAY_ON) {
            self.raise_islands();
        }
        let paused = self.locked || self.display_off;
        if paused != self.providers.paused() {
            log::info!("providers {}", if paused { "paused" } else { "resumed" });
            self.providers.set_paused(paused);
            self.update_demand();
            // Catches the clocks up, and stops or restarts their timer.
            self.refresh();
            if !paused {
                self.check_timer();
            }
        }
    }

    /// Mouse messages go to the island under the pointer.
    fn pointer_message(&mut self, message: &MSG) {
        let Some(index) = self
            .islands
            .iter()
            .position(|w| w.hit.window().hwnd() == message.hwnd)
        else {
            return;
        };
        for event in self.islands[index]
            .hit
            .translate(message)
            .into_iter()
            .flatten()
        {
            self.on_pointer(index, event);
        }
    }

    /// Runs `f` on an island with everything drawing needs.
    fn with_island<R>(
        &mut self,
        island: usize,
        f: impl FnOnce(&mut IslandWindow, &Shared) -> Option<R>,
    ) -> Option<R> {
        let paint = self.paint.as_ref()?;
        let shared = Shared {
            compositor: &self.compositor,
            paint,
            config: &self.config,
            store: &self.store,
            accent: self.accent,
        };
        f(self.islands.get_mut(island)?, &shared)
    }

    fn on_pointer(&mut self, island: usize, event: PointerEvent) {
        // In the empty strip an island holds below itself after shrinking,
        // a move or a press lets it go (see `touch_held_strip`).
        if let PointerEvent::Move { .. } | PointerEvent::Down(_) = event
            && let Some(window) = self.islands.get_mut(island)
            && window.touch_held_strip(matches!(event, PointerEvent::Down(_)))
        {
            return;
        }
        if matches!(event, PointerEvent::Enter | PointerEvent::Move { .. }) {
            let ghost = &self.config.behavior.ghost;
            let held = ghost.enabled && gestures::modifier_down(ghost.modifier);
            self.event(island, Event::GhostModifier(held));
        }
        // A held slider has the pointer until the button is up.
        if let Some((held, left)) = self.held
            && held == island
        {
            match event {
                PointerEvent::Enter => self.held = Some((held, false)),
                PointerEvent::Leave => self.held = Some((held, true)),
                PointerEvent::Move { .. } => {
                    if let Some(action) = self.with_island(island, IslandWindow::drag) {
                        self.act(action);
                    }
                }
                PointerEvent::Up(Button::Left) => {
                    self.held = None;
                    let window = &mut self.islands[island];
                    window.hit.capture(false);
                    window.release();
                    let (x, y) = window.hit.pointer();
                    let on_screen = nutch_core::geometry::window_rect(window.monitor, window.scale);
                    let over = window.contains(on_screen.x + x, on_screen.y + y);
                    if left || !over {
                        window.hit.forget_hover();
                        window.hover(false);
                        self.event(island, Event::PointerLeave);
                    }
                }
                _ => {}
            }
            return;
        }
        let event = match event {
            PointerEvent::Enter => Event::PointerEnter,
            PointerEvent::Leave => {
                self.islands[island].hover(false);
                Event::PointerLeave
            }
            PointerEvent::Wheel { delta } => {
                let action = self.paint.as_ref().and_then(|paint| {
                    let shared = Shared {
                        compositor: &self.compositor,
                        paint,
                        config: &self.config,
                        store: &self.store,
                        accent: self.accent,
                    };
                    self.islands[island].wheel(&shared, delta)
                });
                if let Some(action) = action {
                    return self.act(action);
                }
                Event::Wheel {
                    delta,
                    now_ms: self.now_ms(),
                }
            }
            PointerEvent::Swipe { delta } => Event::Swipe {
                delta,
                now_ms: self.now_ms(),
            },
            PointerEvent::Up(button) => {
                self.armed = None;
                let (x, y) = self.islands[island].hit.pointer();
                let action = self.paint.as_ref().and_then(|paint| {
                    let shared = Shared {
                        compositor: &self.compositor,
                        paint,
                        config: &self.config,
                        store: &self.store,
                        accent: self.accent,
                    };
                    self.islands[island].click(&shared, button, x, y)
                });
                match action {
                    Some(action) => {
                        self.event(island, Event::ControlUsed);
                        return self.act(action);
                    }
                    None if button == Button::Left => Event::Click,
                    None if button == Button::Right => {
                        // The island must not open under the menu.
                        self.event(island, Event::ControlUsed);
                        return self.open_menu(Menu::Island {
                            shelf: !self.store.shelf.is_empty(),
                        });
                    }
                    None => return,
                }
            }
            PointerEvent::Move { .. } => {
                if let Some(armed) = self.armed.filter(|armed| armed.island == island) {
                    if !gestures::primary_button_down() {
                        self.armed = None;
                    } else if gestures::cursor().is_some_and(|now| gestures::dragged(armed.at, now))
                    {
                        self.armed = None;
                        self.start_drag_out(armed);
                        return;
                    }
                }
                self.islands[island].hover(true);
                if tokens::get().color.glass.touch.on() {
                    self.with_island(island, |window, shared| {
                        window.glide(shared);
                        None::<()>
                    });
                }
                let on_dots = self.islands[island].over_dots();
                self.event(island, Event::OverDots(on_dots));
                let over = self.islands[island].over_control();
                Event::OverControl(over)
            }
            PointerEvent::Down(Button::Left) => {
                self.armed = self.islands[island]
                    .drag_source()
                    .zip(gestures::cursor())
                    .map(|(source, at)| Armed { island, at, source });
                if let Some(action) = self.with_island(island, IslandWindow::press) {
                    self.held = Some((island, false));
                    self.islands[island].hit.capture(true);
                    self.act(action);
                }
                return;
            }
            PointerEvent::Down(_) => return,
        };
        self.event(island, event);
    }

    /// Morphs every island, bypassing the state machine.
    #[cfg(debug_assertions)]
    fn apply_debug_key(&mut self, key: crate::debug_keys::Key) {
        use crate::debug_keys::Key;
        log::debug!("debug key");
        let event = match key {
            Key::OpenAll => Some(Event::OpenHotkey),
            Key::Stash => Some(Event::StashHotkey),
            Key::Push => Some(Event::EdgeReveal),
            _ => None,
        };
        if let Some(event) = event {
            self.broadcast(event);
            return;
        }
        if matches!(key, Key::ToggleShape) {
            self.look.variant = self.look.variant.toggled();
        }
        for window in &self.islands {
            let result = match key {
                Key::Size(target, spring) => window.island.set_target(target, spring),
                Key::OpenAll | Key::Stash | Key::Push => Ok(()),
                Key::ToggleShape => window
                    .island
                    .set_variant(self.look.variant, tokens::get().motion.spring.morph),
            };
            if let Err(err) = result.and_then(|()| window.update_hit_shape()) {
                log::error!("morph failed: {err}");
            }
        }
    }

    /// One queued window message, before it is dispatched. Returns whether it
    /// was consumed.
    fn window_message(&mut self, message: &MSG) -> bool {
        if message.hwnd == self.controller.hwnd() {
            match message.message {
                WM_TIMER => {
                    self.timer(message.wParam.0);
                    return true;
                }
                window::WM_APP_BATTERY_SAVER => {
                    let was = self.battery_saver;
                    self.battery_saver = message.wParam.0 != 0;
                    self.update_surface();
                    // The same goes for the blur after battery saver.
                    if was && !self.battery_saver {
                        self.arm(GLASS_TIMER, GLASS_DELAY_MS);
                    }
                    return true;
                }
                window::WM_APP_SETTINGS_CHANGED => {
                    self.update_surface();
                    self.update_motion();
                    if let Some(tray) = &self.tray {
                        tray.update_theme();
                    }
                    // The time or the time zone may have changed.
                    self.refresh();
                    self.check_timer();
                    return true;
                }
                window::WM_APP_SESSION => {
                    self.session(message.wParam.0);
                    return true;
                }
                window::WM_APP_MOUSE_DOWN => {
                    self.mouse_down(message.wParam.0 as i32, message.lParam.0 as i32);
                    return true;
                }
                window::WM_APP_TRAY_MENU => {
                    self.open_menu(Menu::Tray {
                        paused: self.hidden,
                        shelf: !self.store.shelf.is_empty(),
                    });
                    return true;
                }
                window::WM_APP_MENU_CLOSE => {
                    // Not a menu that has been replaced since.
                    let of = message.wParam.0;
                    if self
                        .menu
                        .as_ref()
                        .is_some_and(|(m, _)| m.hwnd().0 as usize == of)
                    {
                        self.close_menu();
                    }
                    return true;
                }
                window::WM_APP_POINTER => {
                    self.tray_menu_pointer(message.wParam.0 as i32, message.lParam.0 as i32);
                    return true;
                }
                window::WM_APP_UPDATE_CHECK => {
                    if let Some(commands) = &self.commands.self_update {
                        commands.check();
                    }
                    return true;
                }
                window::WM_APP_SECOND_LAUNCH => {
                    open_settings(None);
                    return true;
                }
                window::WM_APP_TASKBAR => {
                    if let Some(tray) = &self.tray {
                        tray.add();
                    }
                    // A restarted Explorer puts its taskbar over everything.
                    self.raise_islands();
                    return true;
                }
                window::WM_APP_LANGUAGE => {
                    self.update_language(true);
                    return true;
                }
                window::WM_APP_GESTURE => {
                    self.drag_started();
                    return true;
                }
                window::WM_APP_WIN_EVENT => {
                    self.win_event(message.wParam.0);
                    return true;
                }
                WM_HOTKEY if self.hotkey(message.wParam.0 as i32) => return true,
                _ => {}
            }
        }
        #[cfg(debug_assertions)]
        if message.message == WM_HOTKEY {
            let size = &tokens::get().size.activity;
            let activity = Target::new(size.width, size.height_single);
            if let Some(key) = crate::debug_keys::from_id(message.wParam.0, activity) {
                self.apply_debug_key(key);
                return true;
            }
        }
        if message.message == WM_INPUT {
            if let Some(key) = keys::released(message.lParam) {
                if keys::may_switch_layout(key) {
                    self.arm(LANGUAGE_TIMER, LANGUAGE_DELAY_MS);
                }
                if lock_keys::may_change(key) {
                    self.arm(LOCK_TIMER, LOCK_DELAY_MS);
                }
            }
            // Dispatched too, so the system can release the input.
            return false;
        }
        if let Some((_, input)) = &self.typing
            && message.hwnd == input.hwnd()
            && message.message == WM_CHAR
        {
            if let Some(key) = char::from_u32(message.wParam.0 as u32) {
                self.typed(key);
            }
            return true;
        }
        if self
            .menu
            .as_ref()
            .is_some_and(|(m, _)| m.hwnd() == message.hwnd)
        {
            return self.menu_message(message);
        }
        if !self.edge_message(message) {
            self.pointer_message(message);
        }
        false
    }

    /// Starts, or restarts, a countdown on the controller.
    fn arm(&self, id: usize, delay_ms: u32) {
        // SAFETY: a timer on our own window.
        if unsafe { SetTimer(Some(self.controller.hwnd()), id, delay_ms, None) } == 0 {
            log::warn!("SetTimer failed");
        }
    }

    /// Announces a lock key that changed.
    fn update_locks(&mut self) {
        let before = std::mem::replace(&mut self.locks, Locks::read());
        if let Some((name, on)) = self.locks.changed(before) {
            log::info!("{name} {}", if on { "on" } else { "off" });
            self.activity(Kind::LockKeys, Payload::Lock { name, on });
        }
    }

    fn timer(&mut self, id: usize) {
        let controller = Some(self.controller.hwnd());
        match id {
            REBUILD_TIMER => {
                // SAFETY: stops the one-shot countdown on our own window.
                if let Err(err) = unsafe { KillTimer(controller, REBUILD_TIMER) } {
                    log::warn!("KillTimer failed: {err}");
                }
                if let Some(brightness) = &self.commands.brightness {
                    brightness.displays_changed();
                }
                self.rebuild();
            }
            CLOCK_TIMER => {
                // Replaces this timer with one for the next boundary.
                self.refresh();
            }
            GHOST_TIMER => self.check_gestures(),
            GLASS_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, GLASS_TIMER) };
                log::info!("power changed: making the islands again");
                self.rebuild();
            }
            THEME_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, THEME_TIMER) };
                self.fading = None;
            }
            SETTLE_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, SETTLE_TIMER) };
                self.refresh();
            }
            UPDATES_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, UPDATES_TIMER) };
                self.announce_updates();
            }
            INSTALL_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, INSTALL_TIMER) };
                self.install_when_quiet();
            }
            LOCK_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, LOCK_TIMER) };
                self.update_locks();
            }
            LANGUAGE_TIMER => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, LANGUAGE_TIMER) };
                self.update_language(false);
            }
            SESSION_TIMER => {
                // SAFETY: this countdown fires once; watching arms it again.
                let _ = unsafe { KillTimer(controller, SESSION_TIMER) };
                self.watch_sessions();
            }
            phone::HOTSPOT_TIMER => self.hotspot_timeout(),
            phone::TWINS_TIMER => self.twins_timeout(),
            timer::TIMER_END => {
                // SAFETY: this countdown fires once.
                let _ = unsafe { KillTimer(controller, timer::TIMER_END) };
                self.check_timer();
            }
            phone::PAIRING_TIMER => self.pairing_over(),
            tray_menu::TRAY_MENU_TIMER => self.close_tray_menu(),
            ACTIVITY_TIMER => {
                let now = self.now_ms();
                self.scheduler.tick(now);
                self.activity_changed();
            }
            id if (HOVER_TIMER..REVEAL_TIMER + TIMER_SPAN).contains(&id) => {
                // SAFETY: each of these countdowns fires once.
                let _ = unsafe { KillTimer(controller, id) };
                if id < COLLAPSE_TIMER {
                    self.event(id - HOVER_TIMER, Event::HoverElapsed);
                } else if id < REVEAL_TIMER {
                    self.event(id - COLLAPSE_TIMER, Event::CollapseElapsed);
                } else {
                    self.event(id - REVEAL_TIMER, Event::RevealElapsed);
                }
            }
            _ => {}
        }
    }
}

thread_local! {
    /// The application, owned by the UI thread.
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Messages that arrived while the application was busy.
    static PENDING: RefCell<VecDeque<Msg>> = const { RefCell::new(VecDeque::new()) };
}

/// Runs `f` on the application unless it is already borrowed, which happens when
/// Windows calls back into us from inside one of our own calls.
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|app| {
        app.try_borrow_mut()
            .ok()
            .and_then(|mut app| app.as_mut().map(f))
    })
}

fn deliver(msg: Msg) {
    PENDING.with_borrow_mut(|pending| pending.push_back(msg));
    drain();
}

/// The settings app wants something about linking a phone.
pub fn order_phone(window: isize, order: nutch_core::phone_desk::Order) {
    deliver(Msg::PhoneOrder(window, order));
}

/// Files came into the catch zone of an island. Returns whether it takes them.
pub fn file_drag_enter(island: usize, files: usize, at: Drag) -> bool {
    let taken = with_app(|app| app.file_drag_enter(island, files, at)) == Some(true);
    drain();
    taken
}

pub fn file_drag_over(island: usize, at: Drag) {
    with_app(|app| app.file_drag_over(island, at));
    drain();
}

pub fn file_drag_leave(island: usize) {
    with_app(|app| app.file_drag_leave(island));
    drain();
}

pub fn file_drop(island: usize, dropped: Dropped, at: Drag) {
    with_app(|app| app.file_drop(island, dropped, at));
    drain();
}

fn drain() {
    while let Some(()) = with_app(|app| {
        PENDING
            .with_borrow_mut(|pending| pending.pop_front())
            .map(|msg| app.on_msg(msg))
    })
    .flatten()
    {}
}

/// Runs the UI thread until the message loop ends.
pub fn run(config: Config, config_error: Option<ConfigError>) -> Result<()> {
    // Must exist before the compositor and live as long as the loop does.
    let _queue = dispatcher_queue()?;
    window::register_classes()?;

    let controller = Window::controller()?;
    let controller_hwnd = controller.hwnd();
    let dnd_popups = flavour::load(config.behavior.dnd_popups);
    let mut app = App {
        armed: None,
        drag_out: None,
        dragging_out: false,
        incoming: None,
        copying: None,
        phone: phone::Linked::default(),
        zones: 0,
        drag_over: None,
        thumbs_asked: HashSet::new(),
        fading: None,
        cross_fade: false,
        look: Look {
            variant: variant(config.appearance.shape),
            acrylic: wants_acrylic(config.appearance.surface, false, system::transparency()),
        },
        config: Arc::new(config),
        battery_saver: false,
        locked: false,
        display_off: false,
        providers: Host::default(),
        commands: Commands::default(),
        scripts_shown: HashSet::new(),
        stats_seen: false,
        bus: None,
        store: Store {
            dnd_popups,
            ..Store::default()
        },
        accent: tokens::get().color.ink.primary,
        own_accent: tokens::get().color.ink.primary,
        views: HashMap::new(),
        icons: HashMap::new(),
        language_window: HWND::default(),
        locks: Locks::read(),
        hidden: false,
        tray: None,
        held: None,
        pinned: None,
        tray_menu: None,
        typing: None,
        announced: None,
        update_ready: false,
        summing: false,
        seen: BTreeSet::new(),
        looking: false,
        twins: Twins::default(),
        dismissed: BTreeSet::new(),
        menu: None,
        scheduler: Scheduler::default(),
        codes: codes::Recent::default(),
        privacy: privacy::Tracker::new(Instant::now()),
        expanded_input: None,
        win_events: None,
        drag_watch: None,
        dragging: false,
        checking: false,
        started: Instant::now(),
        islands: Vec::new(),
        paint: None,
        compositor: Compositor::new()?,
        controller,
    };
    // Files are dropped through OLE, on this thread.
    // SAFETY: once, on the UI thread, whose apartment is single-threaded.
    if let Err(err) = unsafe { OleInitialize(None) } {
        log::warn!("files cannot be dropped: {err}");
    }
    if app.config.widgets.shelf.persist {
        app.store.shelf = shelf_files::load();
    }
    if caffeine::saved() {
        app.set_caffeine(true);
    }
    app.rebuild();
    app.register_hotkeys();
    app.register_mute();
    app.win_events = Some(WinEvents::new(controller_hwnd));
    app.watch_drags();
    app.tray = Some(tray::Icon::new(controller_hwnd));
    window::watch_shell(controller_hwnd);
    if let Err(err) = keys::watch(controller_hwnd) {
        log::warn!("cannot watch the keyboard: {err}");
    }

    let tx = crate::bus::start(deliver)?;
    let _watcher = watch_config(&app.config, tx.clone());
    let updated = match self_update::outcome() {
        Some(Ok(version)) => Some(format!("Nutch was updated to {version}")),
        Some(Err(version)) => Some(format!("Nutch {version} could not be installed")),
        None => None,
    };
    if let Some(text) = updated {
        log::info!("self update: {text}");
        let _ = tx.send(Msg::UpdateNote(text));
    }
    if let Some(err) = config_error {
        // Shown once the message loop runs; the receiver is there until then.
        let _ = tx.send(Msg::ConfigError(err));
    }
    app.commands = providers::restart(&mut app.providers, &tx, &app.config, max_scale());
    app.bus = Some(tx);
    app.update_demand();
    app.watch_phone();
    app.load_timer();
    APP.with_borrow_mut(|slot| *slot = Some(app));

    // Reports the current battery saver state right away, then every change.
    let _power = system::PowerWatch::new(controller_hwnd)
        .inspect_err(|err| log::warn!("cannot watch battery saver: {err}"))
        .ok();
    let _session = crate::session::SessionWatch::new(controller_hwnd)
        .inspect_err(|err| log::warn!("cannot watch the session: {err}"))
        .ok();

    #[cfg(debug_assertions)]
    crate::debug_keys::register(controller_hwnd);
    #[cfg(debug_assertions)]
    crate::debug_pipe::serve(controller_hwnd);

    let result = message_loop();
    // A shelf that is not kept takes its copies with it.
    with_app(|app| {
        if !app.config.widgets.shelf.persist {
            let left = app.store.shelf.clear();
            shelf_files::delete(&left);
        }
    });
    // Torn down here, while the dispatcher queue still exists.
    APP.with_borrow_mut(|slot| *slot = None);
    result
}

fn message_loop() -> Result<()> {
    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is a valid out pointer.
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            0 => return Ok(()),
            -1 => return Err(windows::core::Error::from_thread()),
            _ => {}
        }
        let consumed = with_app(|app| app.window_message(&message)) == Some(true);
        // Run here: a drag runs a message loop of its own.
        if let Some(drag) = with_app(|app| app.drag_out.take()).flatten() {
            let effect = shelf_files::drag_out(drag.window, &drag.paths, drag.copy_only)
                .inspect_err(|err| log::warn!("drag: {err}"))
                .unwrap_or(DROPEFFECT_NONE);
            with_app(|app| app.dragged_out(drag.island, &drag.ids, effect));
        }
        if !consumed {
            // The application is not borrowed here: dispatching may run queued
            // dispatcher work, which borrows it.
            // SAFETY: dispatches the message just retrieved.
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        drain();
    }
}

/// Starts the settings app next to this executable, on the same config.
fn open_settings(page: Option<&str>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut command = std::process::Command::new(exe.with_file_name("nutch-settings.exe"));
    if let Some(path) = file::path() {
        command.arg("--config").arg(path);
    }
    if let Some(page) = page {
        command.arg("--page").arg(page);
    }
    if let Err(err) = command.spawn() {
        log::warn!("cannot start the settings app: {err}");
    }
}

fn watch_config(
    config: &Arc<Config>,
    tx: Sender<Msg>,
) -> Option<nutch_core::config::file::Watcher> {
    let path = file::path()?;
    file::Watcher::new(path, (**config).clone(), move |report| {
        let msg = match report {
            Ok(config) => Msg::ConfigChanged(Arc::new(config)),
            Err(err) => Msg::ConfigError(err),
        };
        // The receiver only goes away on shutdown.
        let _ = tx.send(msg);
    })
    .inspect_err(|err| log::warn!("cannot watch the config file: {err}"))
    .ok()
}

fn dispatcher_queue() -> Result<DispatcherQueueController> {
    let options = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_STA,
    };
    // SAFETY: the options structure is fully initialized.
    unsafe { CreateDispatcherQueueController(options) }
}
