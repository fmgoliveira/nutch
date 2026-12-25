//! Which providers run, given the config, and the handles for their commands.

use std::sync::mpsc::Sender;

use nutch_core::config::{Config, View, WindowManager};
use nutch_core::msg::Msg;
use nutch_core::provider::{Demand, Host, Provider, ProviderConfig};
use nutch_core::tokens;

use crate::ui::pages::{inbox, tray as tray_view};
use nutch_providers::{
    apps, audio, bluetooth, brightness, claude, disk, dnd, glazewm, gpu, hooks, komorebi, media,
    network, notifications, power, privacy, screenshots, scripts, self_update, stats, traffic,
    tray, updates, weather, wyndow,
};

/// `docs/DESIGN.md#expanded-views`: album art in the Home view.
const ART_EXPANDED: f32 = 144.0;

/// Whether any profile puts the widget in a compact slot.
pub fn used(config: &Config, widget: &str) -> bool {
    config.profiles.values().any(|profile| {
        let slots = &profile.compact;
        [&slots.left, &slots.center, &slots.right]
            .into_iter()
            .any(|slot| slot.iter().any(|name| name == widget))
    })
}

fn has_view(config: &Config, view: View) -> bool {
    config
        .profiles
        .values()
        .any(|profile| profile.views.contains(&view))
}

/// How to ask providers to do things. `None` while one is not running.
#[derive(Default)]
pub struct Commands {
    pub wyndow: Option<wyndow::Commands>,
    pub glazewm: Option<glazewm::Commands>,
    pub komorebi: Option<komorebi::Commands>,
    pub media: Option<media::Commands>,
    pub bluetooth: Option<bluetooth::Commands>,
    pub claude: Option<claude::Commands>,
    pub scripts: Option<scripts::Commands>,
    pub audio: Option<audio::Commands>,
    pub brightness: Option<brightness::Commands>,
    pub network: Option<network::Commands>,
    pub power: Option<power::Commands>,
    pub dnd: Option<dnd::Commands>,
    pub notifications: Option<notifications::Commands>,
    pub updates: Option<updates::Commands>,
    pub self_update: Option<self_update::Commands>,
}

/// Starts a polled provider, which waits until the screen asks for it.
fn start_idle(
    host: &mut Host,
    provider: Box<dyn Provider>,
    tx: &Sender<Msg>,
    cfg: &ProviderConfig,
) {
    let id = provider.id();
    if let Err(err) = host.start(provider, tx.clone(), cfg) {
        log::warn!("provider {id}: {err}");
    }
}

fn start(host: &mut Host, provider: Box<dyn Provider>, tx: &Sender<Msg>, cfg: &ProviderConfig) {
    let id = provider.id();
    match host.start(provider, tx.clone(), cfg) {
        // Everything so far is pushed by the system, so it is always wanted.
        Ok(()) => host.set_demand(id, Demand::Visible),
        Err(err) => log::warn!("provider {id}: {err}"),
    }
}

/// Stops what runs and starts what `config` needs.
/// `scale` is the largest of the monitors, for the size of album art.
pub fn restart(host: &mut Host, tx: &Sender<Msg>, config: &ProviderConfig, scale: f32) -> Commands {
    host.stop_all();
    let mut commands = Commands::default();
    let wheel = config.behavior.scroll.compact == nutch_core::config::CompactScroll::Workspaces;
    // The window manager popups need it too, once asked for by name.
    let a = &config.activities;
    let popups = [
        &a.workspace_changed,
        &a.wyndow_binding_mode,
        &a.wyndow_paused,
        &a.wyndow_tiling_direction,
        &a.wyndow_layout,
        &a.wyndow_scratchpad,
        &a.wyndow_config,
    ]
    .iter()
    .any(|popup| popup.enabled == Some(true));
    if used(config, "workspaces") || wheel || popups {
        let wm = config.widgets.workspaces.wm;
        let runs = |one| wm == WindowManager::Auto || wm == one;
        if runs(WindowManager::Wyndow) {
            let (provider, handle) = wyndow::Wyndow::new();
            start(host, Box::new(provider), tx, config);
            commands.wyndow = Some(handle);
        }
        if runs(WindowManager::Glazewm) {
            let (provider, handle) = glazewm::GlazeWm::new();
            start(host, Box::new(provider), tx, config);
            commands.glazewm = Some(handle);
        }
        if runs(WindowManager::Komorebi) {
            let (provider, handle) = komorebi::Komorebi::new();
            start(host, Box::new(provider), tx, config);
            commands.komorebi = Some(handle);
        }
    }
    // The Home view shows what plays even when no slot has the chip.
    let home = has_view(config, View::Home);
    if used(config, "media") || home {
        let tokens = tokens::get();
        let side = |dip: f32| (dip * scale).round() as u32;
        let (small, large) = (tokens.size.compact.height - tokens.island.gap, ART_EXPANDED);
        let (provider, handle) = media::MediaProvider::new((side(small), side(large)));
        start(host, Box::new(provider), tx, config);
        commands.media = Some(handle);
    }
    // Fetched whenever the session is on, so the tile is ready when seen.
    if home {
        let provider = weather::WeatherProvider::default();
        start(host, Box::new(provider), tx, config);
    }
    // The ring, the System view's tile and the threshold popup.
    // Also under the Claude view's rows.
    let sessions = config.hooks.enabled && config.widgets.claude.sessions.enabled;
    if used(config, "claude") || has_view(config, View::System) || sessions {
        let (provider, handle) = claude::ClaudeProvider::new();
        start(host, Box::new(provider), tx, config);
        commands.claude = Some(handle);
    }
    if config.scripts.iter().any(|script| script.command.is_some()) {
        let (provider, handle) = scripts::ScriptsProvider::new(&config.scripts);
        start(host, Box::new(provider), tx, config);
        commands.scripts = Some(handle);
    }
    if config.hooks.enabled {
        let provider = hooks::HookProvider::default();
        start(host, Box::new(provider), tx, config);
    }
    if has_view(config, View::System) || used(config, "cpu") || used(config, "ram") {
        let provider = stats::StatsProvider::default();
        start_idle(host, Box::new(provider), tx, config);
    }
    if has_view(config, View::System) {
        let provider = gpu::GpuProvider::default();
        start_idle(host, Box::new(provider), tx, config);
        let provider = traffic::TrafficProvider::default();
        start_idle(host, Box::new(provider), tx, config);
        if !config.widgets.stats.disk_volumes.is_empty() {
            let provider = disk::DiskProvider::default();
            start_idle(host, Box::new(provider), tx, config);
        }
    }
    let controls = has_view(config, View::Controls);
    let toggle = |name: &str| {
        controls
            && config
                .widgets
                .controls
                .toggles
                .iter()
                .any(|toggle| toggle == name)
    };
    let inbox = has_view(config, View::Inbox)
        || used(config, "notifications_badge")
        || config.activities.notification.enabled.unwrap_or(true);
    if inbox {
        let side = (inbox::ICON * scale).round() as u32;
        let (provider, handle) = notifications::NotificationsProvider::new(side);
        start(host, Box::new(provider), tx, config);
        commands.notifications = Some(handle);
    }
    if has_view(config, View::Inbox) || used(config, "updates_badge") {
        let (provider, handle) = updates::UpdatesProvider::new();
        start(host, Box::new(provider), tx, config);
        commands.updates = Some(handle);
    }
    // A debug build has nothing to be replaced with.
    if config.widgets.updates.nutch.enabled && !cfg!(debug_assertions) {
        let (provider, handle) = self_update::SelfUpdate::new();
        start(host, Box::new(provider), tx, config);
        commands.self_update = Some(handle);
    }
    // Popups for notifications stay away while Do not disturb is on.
    if (has_view(config, View::Tray) || controls) && config.widgets.tray.hook {
        let side = (tray_view::ICON * scale).round() as u32;
        let provider = tray::TrayProvider::new(side);
        start(host, Box::new(provider), tx, config);
    }
    // Started idle: it follows the windows only while the view is looked at.
    if has_view(config, View::Apps) {
        let side = (tokens::get().size.apps.icon * scale).round() as u32;
        let provider = apps::AppsProvider::new(side);
        start_idle(host, Box::new(provider), tx, config);
    }
    let focus = config.widgets.timer.enabled && config.widgets.timer.focus_dnd;
    if toggle("dnd") || inbox || focus {
        let (provider, handle) = dnd::DndProvider::new();
        start(host, Box::new(provider), tx, config);
        commands.dnd = Some(handle);
    }
    let shots = &config.activities.screenshot_taken;
    if config.widgets.screenshots.enabled && shots.enabled.unwrap_or(true) {
        let side = (crate::ui::activity::SHOT * scale).round() as u32;
        let provider = screenshots::ScreenshotsProvider::new(side);
        start(host, Box::new(provider), tx, config);
    }
    let activities = &config.activities;
    if controls
        || config.widgets.call.enabled
        || config.widgets.privacy.microphone
        || activities.audio_volume.enabled.unwrap_or(true)
        || activities.audio_mic_mute.enabled.unwrap_or(true)
    {
        let (provider, handle) = audio::AudioProvider::new((inbox::ICON * scale).round() as u32);
        start(host, Box::new(provider), tx, config);
        commands.audio = Some(handle);
    }
    if config.widgets.privacy.camera {
        let side = (inbox::ICON * scale).round() as u32;
        let provider = privacy::CameraProvider::new(side);
        start(host, Box::new(provider), tx, config);
    }
    if controls || activities.display_brightness.enabled.unwrap_or(true) {
        // Monitors over DDC/CI are only asked about where a slider shows them.
        let sliders = &config.widgets.controls.sliders;
        let slider = controls && sliders.iter().any(|name| name == "brightness");
        let (provider, handle) = brightness::BrightnessProvider::new(slider);
        // Started idle: the monitors are read while the view is looked at.
        // The panel's events come either way.
        start_idle(host, Box::new(provider), tx, config);
        commands.brightness = Some(handle);
    }
    let activities = &config.activities;
    if controls
        || used(config, "battery")
        || activities.power_plugged.enabled.unwrap_or(true)
        || activities.power_low.enabled.unwrap_or(true)
    {
        let (provider, handle) = power::PowerProvider::new();
        start(host, Box::new(provider), tx, config);
        commands.power = Some(handle);
    }
    if used(config, "wifi") || toggle("wifi") {
        let (provider, handle) = network::NetworkProvider::new();
        start(host, Box::new(provider), tx, config);
        commands.network = Some(handle);
    }
    if toggle("bluetooth")
        || used(config, "bluetooth")
        || config
            .activities
            .bluetooth_connected
            .enabled
            .unwrap_or(true)
    {
        let (provider, handle) = bluetooth::BluetoothProvider::new();
        start(host, Box::new(provider), tx, config);
        commands.bluetooth = Some(handle);
    }
    #[cfg(debug_assertions)]
    start(
        host,
        Box::new(crate::debug_provider::DebugProvider),
        tx,
        config,
    );
    commands
}
