//! `privacy`: a dot while an app uses the camera and one while an app uses the
//! microphone (`docs/DESIGN.md#privacy-dots`). Resting on them says which.

use nutch_core::action::Action;
use nutch_core::hit::Button;
use nutch_core::privacy::{self, Sensor};
use nutch_render::draw::{Panel, v2};
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::{Ctx, container, place};

/// `docs/DESIGN.md#privacy-dots`: diameter and gap, those of the workspace
/// dots.
const DOT: f32 = 6.0;
const GAP: f32 = 5.0;

pub struct Dots {
    root: ContainerVisual,
    camera: Panel,
    microphone: Panel,
}

impl Dots {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        let root = container(ctx.compositor, 0.0, 0.0)?;
        let side = ctx.px(DOT);
        let state = &ctx.tokens.color.state;
        let dot = |color| -> Result<Panel> {
            let dot = Panel::new(ctx.compositor, side, side, side / 2.0, color, 1.0)?;
            root.Children()?.InsertAtTop(&dot.visual)?;
            Ok(dot)
        };
        let (camera, microphone) = (dot(state.good)?, dot(state.warn)?);
        Ok(Self {
            root,
            camera,
            microphone,
        })
    }
}

impl Item for Dots {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let shown = privacy::dots(&ctx.store.privacy, ctx.store.call.as_ref());
        let (side, gap) = (ctx.px(DOT), ctx.px(GAP));
        let mut width = 0.0;
        for (dot, sensor) in [
            (&self.camera, Sensor::Camera),
            (&self.microphone, Sensor::Microphone),
        ] {
            let lit = shown.iter().any(|(one, _)| *one == sensor);
            dot.visual.SetIsVisible(lit)?;
            if lit {
                if width > 0.0 {
                    width += gap;
                }
                place(&dot.visual, width, 0.0)?;
                width += side;
            }
        }
        self.root.SetSize(v2(width, side))?;
        Ok(width)
    }

    fn holds_open(&self) -> bool {
        true
    }

    fn explains(&self) -> bool {
        true
    }

    fn click(&mut self, ctx: &Ctx, button: Button, _x: f32) -> Option<Action> {
        match button {
            Button::Left => Some(Action::ShowPrivacy),
            Button::Middle => {
                let shown = privacy::dots(&ctx.store.privacy, ctx.store.call.as_ref());
                let page = match shown.first()? {
                    (Sensor::Camera, _) => "webcam",
                    (Sensor::Microphone, _) => "microphone",
                };
                Some(Action::Open(format!("ms-settings:privacy-{page}")))
            }
            _ => None,
        }
    }
}
