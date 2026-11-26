//! The UI thread: dispatcher queue, compositor, island windows, message loop.

use nutch_core::geometry::{scale_for_dpi, window_rect};
use nutch_render::island::Island;
use windows::System::DispatcherQueueController;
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

use crate::monitors::{self, Monitor};
use crate::window::{self, REBUILD_TIMER, Window};

/// One monitor's island. Field order is drop order: the composition target is
/// released before its window is destroyed.
struct IslandWindow {
    _island: Island,
    _target: DesktopWindowTarget,
    _window: Window,
}

impl IslandWindow {
    fn new(compositor: &Compositor, monitor: Monitor, controller: &Window) -> Result<Self> {
        let scale = scale_for_dpi(monitor.dpi);
        let rect = window_rect(monitor.rect, scale);
        let window = Window::island(rect, controller)?;

        let interop: ICompositorDesktopInterop = compositor.cast()?;
        // SAFETY: the window is alive for as long as the target is (see the
        // field order above).
        let target = unsafe { interop.CreateDesktopWindowTarget(window.hwnd(), true)? };

        let island = Island::new(compositor, rect.width as f32, scale)?;
        target.SetRoot(island.visual())?;
        window.show();

        Ok(Self {
            _island: island,
            _target: target,
            _window: window,
        })
    }
}

struct App {
    islands: Vec<IslandWindow>,
    compositor: Compositor,
    controller: Window,
}

impl App {
    /// Replaces every island window with a fresh one for the current monitors.
    fn rebuild(&mut self) {
        self.islands.clear();
        for monitor in monitors::enumerate() {
            match IslandWindow::new(&self.compositor, monitor, &self.controller) {
                Ok(island) => {
                    log::info!("island on {:?} at {} dpi", monitor.rect, monitor.dpi);
                    self.islands.push(island);
                }
                Err(err) => log::error!("no island on {:?}: {err}", monitor.rect),
            }
        }
    }
}

/// Runs the UI thread until the message loop ends.
pub fn run() -> Result<()> {
    // Must exist before the compositor and live as long as the loop does.
    let _queue = dispatcher_queue()?;
    window::register_classes()?;

    let mut app = App {
        islands: Vec::new(),
        compositor: Compositor::new()?,
        controller: Window::controller()?,
    };
    app.rebuild();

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
