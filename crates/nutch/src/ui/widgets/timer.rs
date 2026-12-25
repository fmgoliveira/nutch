//! The timer's chip beside the clock: the time left while a timer runs (D54).

use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container};

pub struct Chip {
    root: ContainerVisual,
}

impl Chip {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        Ok(Self { root })
    }
}

impl Item for Chip {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, _ctx: &Ctx) -> Result<f32> {
        Ok(0.0)
    }
}
