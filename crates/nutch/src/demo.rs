//! Placeholder content for debug builds and the `demo` feature: a clock and one
//! icon, to check text rendering and measure it before the widgets exist.

use nutch_core::text::TypeToken;
use nutch_core::tokens;
use nutch_render::graphics::Graphics;
use nutch_render::icons;
use nutch_render::island::{Align, Island};
use nutch_render::text::{TextEngine, TextVisual};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::SetTimer;
use windows::core::Result;

pub const CLOCK_TIMER: usize = 2;

pub struct Demo {
    clock: TextVisual,
    icon: TextVisual,
}

impl Demo {
    pub fn new(
        island: &Island,
        graphics: &Graphics,
        engine: &TextEngine,
        dpi: u32,
    ) -> Result<Self> {
        let mut demo = Self {
            clock: TextVisual::new(&island.compositor()?)?,
            icon: TextVisual::new(&island.compositor()?)?,
        };
        let t = tokens::get();
        demo.icon.set(
            graphics,
            engine,
            &icons::WIFI.to_string(),
            TypeToken::Icon,
            t.color.ink.secondary.color,
            t.color.ink.secondary.opacity,
            dpi,
        )?;
        demo.tick(graphics, engine, dpi)?;
        island.add_content(demo.clock.visual(), Align::Center)?;
        let inset = (t.island.padding * dpi as f32 / 96.0).round();
        island.add_content(demo.icon.visual(), Align::Left(inset))?;
        Ok(demo)
    }

    /// Redraws the clock if the minute changed.
    pub fn tick(&mut self, graphics: &Graphics, engine: &TextEngine, dpi: u32) -> Result<()> {
        // SAFETY: no preconditions.
        let now = unsafe { GetLocalTime() };
        let text = format!("{:02}:{:02}", now.wHour, now.wMinute);
        self.clock.set(
            graphics,
            engine,
            &text,
            TypeToken::Compact,
            tokens::get().color.ink.primary,
            1.0,
            dpi,
        )?;
        Ok(())
    }
}

/// Arms a one-shot timer for the start of the next minute.
pub fn schedule_tick(controller: HWND) {
    // SAFETY: no preconditions.
    let now = unsafe { GetLocalTime() };
    let elapsed = u32::from(now.wSecond) * 1000 + u32::from(now.wMilliseconds);
    // A little past the boundary, so an early timer cannot miss the change.
    let wait = 60_000 - elapsed.min(59_999) + 20;
    // SAFETY: a timer on our own window.
    if unsafe { SetTimer(Some(controller), CLOCK_TIMER, wait, None) } == 0 {
        log::warn!("SetTimer failed; the demo clock will not advance");
    }
}
