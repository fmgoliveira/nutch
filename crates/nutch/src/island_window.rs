//! One monitor's island: its two windows, its state machine and the effects of
//! its transitions.

use nutch_core::config::Config;
use nutch_core::geometry::{Rect, scale_for_dpi, window_rect};
use nutch_core::hit::hit_shape;
use nutch_core::island::{Event, State, Visible, spring_for, step};
use nutch_core::shape::{Target, Variant};
use nutch_core::tokens;
use nutch_render::glass;
use nutch_render::island::Island;
use windows::UI::Composition::Compositor;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};
use windows::core::{Interface, Result};

use crate::input::HitWindow;
use crate::monitors::Monitor;
use crate::paint::Paint;
use crate::window::Window;

/// Controller timer ids; the island's index is added.
pub const HOVER_TIMER: usize = 100;
pub const COLLAPSE_TIMER: usize = 200;
pub const TIMER_SPAN: usize = 100;

/// What every island is built with; applied again after a rebuild.
#[derive(Clone, Copy)]
pub struct Look {
    pub variant: Variant,
    pub acrylic: bool,
}

/// Field order is drop order: the composition target is released before its
/// window is destroyed.
pub struct IslandWindow {
    pub island: Island,
    _target: DesktopWindowTarget,
    // Owned by the hit window, so it is dropped first.
    _window: Window,
    pub hit: HitWindow,
    pub state: State,
    pub monitor: Rect,
    canvas_width: f32,
    pub scale: f32,
    controller: windows::Win32::Foundation::HWND,
    index: usize,
}

impl IslandWindow {
    pub fn new(
        compositor: &Compositor,
        monitor: Monitor,
        index: usize,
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
            compact_target(),
            look.variant,
            acrylic.as_ref(),
        )?;
        island.set_acrylic(look.acrylic, false)?;
        target.SetRoot(island.visual())?;

        let created = Self {
            island,
            _target: target,
            _window: window,
            hit,
            state: State::new(1),
            monitor: monitor.rect,
            canvas_width: rect.width as f32,
            scale,
            controller: controller.hwnd(),
            index,
        };
        created.update_hit_shape()?;
        created.hit.window().show();
        created._window.show();
        Ok(created)
    }

    /// Moves the hit region to the island's target shape. Called when a morph
    /// starts, so the region leads the animation.
    pub fn update_hit_shape(&self) -> Result<()> {
        let (layout, variant) = self.island.target_layout();
        self.hit
            .set_shape(hit_shape(layout, variant, self.canvas_width, self.scale))
    }

    /// Runs the state machine and returns what is left for the application.
    pub fn handle(&mut self, event: Event, config: &Config) -> Vec<nutch_core::island::Effect> {
        use nutch_core::island::Effect;
        let (state, effects) = step(self.state, event, config);
        self.state = state;
        let mut rest = Vec::new();
        for effect in effects {
            match effect {
                Effect::StartHoverTimer => {
                    self.timer(HOVER_TIMER, Some(config.behavior.hover_delay.as_millis()));
                }
                Effect::CancelHoverTimer => self.timer(HOVER_TIMER, None),
                Effect::StartCollapseTimer => {
                    self.timer(
                        COLLAPSE_TIMER,
                        Some(config.behavior.collapse_delay.as_millis()),
                    );
                }
                Effect::CancelCollapseTimer => self.timer(COLLAPSE_TIMER, None),
                Effect::Show { from, to } => {
                    log::debug!("island {}: {from:?} -> {to:?}", self.index);
                    if let Err(err) = self.show(from, to) {
                        log::error!("transition failed: {err}");
                    }
                    rest.push(effect);
                }
                other => rest.push(other),
            }
        }
        rest
    }

    fn timer(&self, base: usize, delay_ms: Option<u64>) {
        let id = base + self.index;
        // SAFETY: timers on our own window.
        unsafe {
            match delay_ms {
                Some(delay) => {
                    let delay = delay.clamp(1, u32::MAX.into()) as u32;
                    if SetTimer(Some(self.controller), id, delay, None) == 0 {
                        log::warn!("SetTimer failed");
                    }
                }
                // Fails when the timer is not set, which is fine.
                None => {
                    let _ = KillTimer(Some(self.controller), id);
                }
            }
        }
    }

    fn show(&mut self, from: Visible, to: Visible) -> Result<()> {
        let shown = !matches!(to, Visible::Hidden | Visible::Stashed);
        self.island.set_shown(shown)?;
        if shown {
            self.island
                .set_target(self.target_for(to), spring_for(from, to))?;
            self.update_hit_shape()?;
        } else {
            self.hit.clear_shape();
        }
        Ok(())
    }

    fn target_for(&self, visible: Visible) -> Target {
        let t = tokens::get();
        let compact = compact_target();
        match visible {
            Visible::Hidden | Visible::Stashed | Visible::Compact => compact,
            Visible::Peek => Target::new(
                compact.width + 2.0 * t.size.peek_grow,
                compact.height + t.size.peek_grow,
            ),
            Visible::Activity(_) => {
                Target::new(t.size.activity.width, t.size.activity.height_single)
            }
            Visible::Expanded(_) => Target::new(t.size.expanded.width, t.size.expanded.min_height),
        }
    }

    /// Whether `(x, y)`, in screen pixels, is on the island as it is now.
    pub fn contains(&self, x: i32, y: i32) -> bool {
        let (layout, variant) = self.island.target_layout();
        let shape = hit_shape(layout, variant, self.canvas_width, self.scale);
        let window = window_rect(self.monitor, self.scale);
        let (x, y) = (x - window.x, y - window.y);
        x >= shape.left && x < shape.right && y >= shape.top && y < shape.bottom
    }

    pub fn expanded(&self) -> bool {
        matches!(self.state.visible(), Visible::Expanded(_))
    }
}

pub fn compact_target() -> Target {
    let size = &tokens::get().size.compact;
    Target::new(size.min_width, size.height)
}
