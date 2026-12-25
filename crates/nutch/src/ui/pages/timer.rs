//! The Timer view (D54): one card with the time, the presets and focus mode.

use windows::UI::Composition::{ContainerVisual, Visual};
use windows::core::{Interface, Result};

use super::Page;
use crate::ui::{Ctx, container};

pub struct Timer {
    root: ContainerVisual,
}

impl Timer {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let size = &ctx.tokens.size.expanded;
        let root = container(ctx.compositor, ctx.px(size.width), ctx.px(size.min_height))?;
        Ok(Self { root })
    }
}

impl Page for Timer {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn height(&self, ctx: &Ctx) -> f32 {
        ctx.tokens.size.expanded.min_height
    }

    fn update(&mut self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }

    fn tiles(&self) -> Vec<Visual> {
        self.root.cast().into_iter().collect()
    }
}
