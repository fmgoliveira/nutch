//! The activity layer: one layout per kind of payload.

use nutch_core::activity::{Activity, Kind, Payload};
use nutch_core::text::TypeToken;
use windows::UI::Composition::{CompositionObject, ContainerVisual};
use windows::core::Result;

use super::{Ctx, center_on, container, place};

pub struct ActivityView {
    root: ContainerVisual,
    shown: Option<(Kind, Payload)>,
}

impl ActivityView {
    pub fn new(ctx: &Ctx, layer: &ContainerVisual, body: &CompositionObject) -> Result<Self> {
        let size = &ctx.tokens.size.activity;
        let root = container(
            ctx.compositor,
            ctx.px(size.width),
            ctx.px(size.height_single),
        )?;
        center_on(&root, body, 0.0)?;
        layer.Children()?.InsertAtTop(&root)?;
        Ok(Self { root, shown: None })
    }

    /// Shows `activity`, rebuilding only when it changed.
    pub fn update(&mut self, ctx: &Ctx, activity: &Activity) -> Result<()> {
        let wanted = (activity.kind, activity.payload.clone());
        if self.shown.as_ref() == Some(&wanted) {
            return Ok(());
        }
        self.root.Children()?.RemoveAll()?;
        let size = self.root.Size()?;
        match &activity.payload {
            Payload::Text(text) => {
                let max = ctx.tokens.size.activity.width - 2.0 * ctx.tokens.island.padding;
                let label = ctx.label(text, TypeToken::Body, ctx.primary(), Some(max))?;
                let (width, height) = label.size();
                place(
                    label.visual(),
                    (size.X - width) / 2.0,
                    (size.Y - height) / 2.0,
                )?;
                self.root.Children()?.InsertAtTop(label.visual())?;
            }
        }
        self.shown = Some(wanted);
        Ok(())
    }
}
