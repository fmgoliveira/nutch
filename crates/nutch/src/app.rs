//! The UI thread: dispatcher queue, compositor, island windows, message loop.

use nutch_core::config::{Config, Surface};
use nutch_core::geometry::{scale_for_dpi, window_rect};
use nutch_core::hit::{PointerEvent, hit_shape};
use nutch_core::shape::{Target, Variant};
use nutch_core::surface::wants_acrylic;
#[cfg(debug_assertions)]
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
    DispatchMessageW, GetMessageW, KillTimer, MSG, TranslateMessage, WM_TIMER,
};
use windows::core::{Interface, Result};

use crate::input::HitWindow;
use crate::monitors::{self, Monitor};
use crate::system::{self, DeviceWatch};
use crate::window::{self, REBUILD_TIMER, Window};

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
    look: Look,
    setting: Surface,
    battery_saver: bool,
    islands: Vec<IslandWindow>,
    paint: Option<Paint>,
    compositor: Compositor,
    controller: Window,
}

impl App {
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
        let acrylic = wants_acrylic(self.setting, self.battery_saver, system::transparency());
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
}

/// Runs the UI thread until the message loop ends.
pub fn run(config: Config) -> Result<()> {
    // Must exist before the compositor and live as long as the loop does.
    let _queue = dispatcher_queue()?;
    window::register_classes()?;

    let mut app = App {
        look: Look {
            target: Target::new(360.0, 36.0),
            variant: Variant::Pill,
            acrylic: wants_acrylic(config.appearance.surface, false, system::transparency()),
        },
        setting: config.appearance.surface,
        battery_saver: false,
        islands: Vec::new(),
        paint: None,
        compositor: Compositor::new()?,
        controller: Window::controller()?,
    };
    app.rebuild();
    // Reports the current battery saver state right away, then every change.
    let _power = system::PowerWatch::new(app.controller.hwnd())
        .inspect_err(|err| log::warn!("cannot watch battery saver: {err}"))
        .ok();

    #[cfg(debug_assertions)]
    let activity = {
        let size = &tokens::get().size.activity;
        Target::new(size.width, size.height_single)
    };
    #[cfg(debug_assertions)]
    crate::debug_keys::register(app.controller.hwnd());
    #[cfg(debug_assertions)]
    crate::debug_pipe::serve(app.controller.hwnd());

    #[cfg(any(debug_assertions, feature = "demo"))]
    crate::demo::schedule_tick(app.controller.hwnd());

    let mut message = MSG::default();
    loop {
        // SAFETY: `message` is a valid out pointer.
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            0 => return Ok(()),
            -1 => return Err(windows::core::Error::from_thread()),
            _ => {}
        }
        if message.message == WM_TIMER
            && message.hwnd == app.controller.hwnd()
            && message.wParam.0 == REBUILD_TIMER
        {
            // SAFETY: stops the one-shot countdown on our own window.
            if let Err(err) = unsafe { KillTimer(Some(message.hwnd), REBUILD_TIMER) } {
                log::warn!("KillTimer failed: {err}");
            }
            app.rebuild();
            continue;
        }
        #[cfg(any(debug_assertions, feature = "demo"))]
        if message.message == WM_TIMER
            && message.hwnd == app.controller.hwnd()
            && message.wParam.0 == crate::demo::CLOCK_TIMER
        {
            app.tick();
            // Replaces the timer with one for the next minute.
            crate::demo::schedule_tick(message.hwnd);
            continue;
        }
        if message.hwnd == app.controller.hwnd() {
            match message.message {
                window::WM_APP_BATTERY_SAVER => {
                    app.battery_saver = message.wParam.0 != 0;
                    app.update_surface();
                    continue;
                }
                window::WM_APP_SETTINGS_CHANGED => {
                    app.update_surface();
                    continue;
                }
                _ => {}
            }
        }
        #[cfg(debug_assertions)]
        if message.message == windows::Win32::UI::WindowsAndMessaging::WM_HOTKEY
            && let Some(key) = crate::debug_keys::from_id(message.wParam.0, activity)
        {
            app.apply_debug_key(key);
            continue;
        }
        app.pointer_message(&message);
        // SAFETY: dispatches the message just retrieved.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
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
