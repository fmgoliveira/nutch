//! What drawing needs, recreated with the island windows so that a lost or
//! replaced device is simply rebuilt.

use nutch_render::draw::Accents;
use nutch_render::glass;
use nutch_render::graphics::Graphics;
use nutch_render::text::TextEngine;
use windows::Foundation::TypedEventHandler;
use windows::UI::Composition::{CompositionDrawingSurface, Compositor};
use windows::core::Result;

use crate::system::DeviceWatch;
use crate::window::{self, Window};

pub struct Paint {
    pub noise: CompositionDrawingSurface,
    _device_watch: Option<DeviceWatch>,
    pub graphics: Graphics,
    pub text: TextEngine,
    pub accents: Accents,
}

impl Paint {
    pub fn new(compositor: &Compositor, controller: &Window) -> Result<Self> {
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
            text: TextEngine::new()?,
            accents: Accents::new(compositor)?,
        })
    }
}
