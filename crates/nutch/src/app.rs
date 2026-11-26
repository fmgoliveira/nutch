//! The UI thread: dispatcher queue, compositor, island windows, message loop.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::Instant;

use nutch_core::activity::{Kind, Payload, Scheduler};
use nutch_core::config::{Config, Shape};
use nutch_core::geometry::{scale_for_dpi, window_rect};
use nutch_core::hit::{PointerEvent, hit_shape};
use nutch_core::msg::Msg;
use nutch_core::provider::Host;
use nutch_core::shape::{Target, Variant};
use nutch_core::surface::wants_acrylic;
use nutch_core::tokens;
use nutch_render::glass;
use nutch_render::graphics::Graphics;
use nutch_render::island::Island;
use windows::Foundation::TypedEventHandler;
use windows::System::DispatcherQueueController;
use windows::UI::Composition::CompositionDrawingSurface;
use windows::UI::Composition::Compositor;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_STA, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, MSG, SetTimer, TranslateMessage, WM_TIMER,
};
use windows::core::{Interface, Result};

use crate::input::HitWindow;
use crate::monitors::{self, Monitor};
use crate::system::{self, DeviceWatch};
use crate::window::{self, REBUILD_TIMER, Window, session_event};

/// Controller timer for the next activity change.
const ACTIVITY_TIMER: usize = 3;

/// One monitor's island. Field order is drop order: the composition target is
/// released before its window is destroyed.
struct IslandWindow {
    island: Island,
    _target: DesktopWindowTarget,
    // Owned by the hit window, so it is dropped first.
    _window: Window,
    hit: HitWindow,
    canvas_width: f32,
    scale: f32,
    #[cfg(any(debug_assertions, feature = "demo"))]
    demo: Option<(crate::demo::Demo, u32)>,
}

impl IslandWindow {
    fn new(
        compositor: &Compositor,
        monitor: Monitor,
        controller: &Window,
        look: Look,
        paint: Option<&Paint>,
    ) -> Result<Self> {
        let scale = scale_for_dpi(monitor.dpi);
        let rect = window_rect(monitor.rect, scale);
        let hit = HitWindow::new(Window::hit(rect, controller)?)?;
        let window = Window::island(rect, controller, hit.window())?;

        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: the window is alive for as long as the target is (see the
        // field order above).
        let target = unsafe { interop.CreateDesktopWindowTarget(window.hwnd(), true)? };

        let acrylic = paint.and_then(|paint| {
            window
                .enable_host_backdrop()
                .and_then(|()| glass::acrylic(compositor, &paint.noise, scale))
                .inspect_err(|err| log::warn!("acrylic unavailable, using solid: {err}"))
                .ok()
        });

        let island = Island::new(
            compositor,
            rect.width as f32,
            scale,
            look.target,
            look.variant,
            acrylic.as_ref(),
        )?;
        island.set_acrylic(look.acrylic, false)?;
        target.SetRoot(island.visual())?;
        #[cfg(any(debug_assertions, feature = "demo"))]
        let demo = paint.and_then(|paint| {
            crate::demo::Demo::new(&island, &paint.graphics, &paint.text, monitor.dpi)
                .inspect_err(|err| log::warn!("no demo content: {err}"))
                .ok()
                .map(|demo| (demo, monitor.dpi))
        });

        let created = Self {
            island,
            _target: target,
            _window: window,
            hit,
            canvas_width: rect.width as f32,
            scale,
            #[cfg(any(debug_assertions, feature = "demo"))]
            demo,
        };
        created.update_hit_shape()?;
        created.hit.window().show();
        created._window.show();
        Ok(created)
    }

    /// Moves the hit region to the island's target shape. Called when a morph
    /// starts, so the region leads the animation.
    fn update_hit_shape(&self) -> Result<()> {
        let (layout, variant) = self.island.target_layout();
        self.hit
            .set_shape(hit_shape(layout, variant, self.canvas_width, self.scale))
    }
}

/// What every island currently shows; applied again after a rebuild.
#[derive(Clone, Copy)]
struct Look {
    target: Target,
    variant: Variant,
    acrylic: bool,
}

/// What drawing needs, recreated with the island windows so that a lost or
/// replaced device is simply rebuilt.
struct Paint {
    noise: CompositionDrawingSurface,
    _device_watch: Option<DeviceWatch>,
    #[cfg_attr(not(any(debug_assertions, feature = "demo")), allow(dead_code))]
    graphics: Graphics,
    #[cfg(any(debug_assertions, feature = "demo"))]
    text: nutch_render::text::TextEngine,
}

impl Paint {
    fn new(compositor: &Compositor, controller: &Window) -> Result<Self> {
        let graphics = Graphics::new(compositor)?;
        let noise = glass::noise_surface(&graphics)?;
        let controller = controller.hwnd().0 as isize;
        graphics
            .composition_device()
            .RenderingDeviceReplaced(&TypedEventHandler::new(move |_, _| {
                window::request_rebuild(controller);
                Ok(())
            }))?;
        let device_watch = DeviceWatch::new(graphics.d3d(), controller)
            .inspect_err(|err| log::warn!("cannot watch for GPU resets: {err}"))
            .ok();
        Ok(Self {
            noise,
            _device_watch: device_watch,
            graphics,
            #[cfg(any(debug_assertions, feature = "demo"))]
            text: nutch_render::text::TextEngine::new()?,
        })
    }
}

struct App {
    config: Arc<Config>,
    look: Look,
    battery_saver: bool,
    locked: bool,
    display_off: bool,
    providers: Host,
    scheduler: Scheduler,
    started: Instant,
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

fn compact_target() -> Target {
    let size = &tokens::get().size.compact;
    Target::new(size.min_width, size.height)
}

impl App {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    /// Replaces every island window with a fresh one for the current monitors.
    fn rebuild(&mut self) {
        self.islands.clear();
        self.paint = None;
        self.paint = Paint::new(&self.compositor, &self.controller)
            .inspect_err(|err| log::warn!("no drawing device, using solid: {err}"))
            .ok();
        for monitor in monitors::enumerate() {
            match IslandWindow::new(
                &self.compositor,
                monitor,
                &self.controller,
                self.look,
                self.paint.as_ref(),
            ) {
                Ok(island) => {
                    log::info!("island on {:?} at {} dpi", monitor.rect, monitor.dpi);
                    self.islands.push(island);
                }
                Err(err) => log::error!("no island on {:?}: {err}", monitor.rect),
            }
        }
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

    /// A minute passed: redraw the demo clocks.
    #[cfg(any(debug_assertions, feature = "demo"))]
    fn tick(&mut self) {
        let Some(paint) = &self.paint else { return };
        for window in &mut self.islands {
            if let Some((demo, dpi)) = &mut window.demo
                && let Err(err) = demo.tick(&paint.graphics, &paint.text, *dpi)
            {
                log::warn!("demo clock: {err}");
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
            Msg::Debug(text) => log::debug!("{text}"),
        }
    }

    fn apply_config(&mut self, config: Arc<Config>) {
        match config.tokens() {
            Ok(tokens) => tokens::set(tokens),
            Err(err) => {
                log::warn!("config error: {err}");
                return;
            }
        }
        log::info!("config applied");
        self.config = config;
        self.look = Look {
            target: compact_target(),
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
        log::debug!("activity: {:?}", self.scheduler.current().map(|a| a.kind));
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
            session_event::LOCKED => self.locked = true,
            session_event::UNLOCKED => self.locked = false,
            session_event::DISPLAY_OFF => self.display_off = true,
            session_event::DISPLAY_ON => self.display_off = false,
            _ => return,
        }
        let paused = self.locked || self.display_off;
        if paused != self.providers.paused() {
            log::info!("providers {}", if paused { "paused" } else { "resumed" });
            self.providers.set_paused(paused);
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

    /// The state machine that reacts to these is a later task.
    fn on_pointer(&mut self, island: usize, event: PointerEvent) {
        if !matches!(event, PointerEvent::Move { .. }) {
            log::debug!("island {island}: {event:?}");
        }
    }

    #[cfg(debug_assertions)]
    fn apply_debug_key(&mut self, key: crate::debug_keys::Key) {
        use crate::debug_keys::Key;
        log::debug!("debug morph");
        let spring = match key {
            Key::Size(target, spring) => {
                self.look.target = target;
                spring
            }
            Key::ToggleShape => {
                self.look.variant = self.look.variant.toggled();
                tokens::get().motion.spring.morph
            }
        };
        for window in &self.islands {
            if let Err(err) = window
                .island
                .set_variant(self.look.variant, spring)
                .and_then(|()| window.island.set_target(self.look.target, spring))
                .and_then(|()| window.update_hit_shape())
            {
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
                    self.battery_saver = message.wParam.0 != 0;
                    self.update_surface();
                    return true;
                }
                window::WM_APP_SETTINGS_CHANGED => {
                    self.update_surface();
                    return true;
                }
                window::WM_APP_SESSION => {
                    self.session(message.wParam.0);
                    return true;
                }
                _ => {}
            }
        }
        #[cfg(debug_assertions)]
        if message.message == windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY {
            let size = &tokens::get().size.activity;
            let activity = Target::new(size.width, size.height_single);
            if let Some(key) = crate::debug_keys::from_id(message.wParam.0, activity) {
                self.apply_debug_key(key);
                return true;
            }
        }
        self.pointer_message(message);
        false
    }

    fn timer(&mut self, id: usize) {
        let controller = Some(self.controller.hwnd());
        match id {
            REBUILD_TIMER => {
                // SAFETY: stops the one-shot countdown on our own window.
                if let Err(err) = unsafe { KillTimer(controller, REBUILD_TIMER) } {
                    log::warn!("KillTimer failed: {err}");
                }
                self.rebuild();
            }
            ACTIVITY_TIMER => {
                let now = self.now_ms();
                self.scheduler.tick(now);
                self.activity_changed();
            }
            #[cfg(any(debug_assertions, feature = "demo"))]
            crate::demo::CLOCK_TIMER => {
                self.tick();
                // Replaces the timer with one for the next minute.
                crate::demo::schedule_tick(self.controller.hwnd());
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
pub fn run(config: Config) -> Result<()> {
    // Must exist before the compositor and live as long as the loop does.
    let _queue = dispatcher_queue()?;
    window::register_classes()?;

    let controller = Window::controller()?;
    let controller_hwnd = controller.hwnd();
    let mut app = App {
        look: Look {
            target: compact_target(),
            variant: variant(config.appearance.shape),
            acrylic: wants_acrylic(config.appearance.surface, false, system::transparency()),
        },
        config: Arc::new(config),
        battery_saver: false,
        locked: false,
        display_off: false,
        providers: Host::default(),
        scheduler: Scheduler::default(),
        started: Instant::now(),
        islands: Vec::new(),
        paint: None,
        compositor: Compositor::new()?,
        controller,
    };
    app.rebuild();

    let tx = crate::bus::start(deliver)?;
    let _watcher = watch_config(&app.config, tx.clone());
    #[cfg(debug_assertions)]
    {
        use nutch_core::provider::Demand;
        let provider = Box::new(crate::debug_provider::DebugProvider);
        match app.providers.start(provider, tx.clone(), &app.config) {
            Ok(()) => app.providers.set_demand("debug", Demand::Visible),
            Err(err) => log::warn!("debug provider: {err}"),
        }
    }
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

    #[cfg(any(debug_assertions, feature = "demo"))]
    crate::demo::schedule_tick(controller_hwnd);

    let result = message_loop();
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
        if with_app(|app| app.window_message(&message)) != Some(true) {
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

fn watch_config(
    config: &Arc<Config>,
    tx: Sender<Msg>,
) -> Option<nutch_core::config::file::Watcher> {
    use nutch_core::config::file;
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
