//! The line of the strip (`docs/DESIGN.md#strip`): how far the playing media
//! has got, in the accent color, or a plain accent line.

use windows::UI::Composition::{CompositionObject, ContainerVisual};
use windows::core::{Interface, Result};

use nutch_render::anim;

use crate::ui::parts::Bar;
use crate::ui::{Ctx, container};

pub struct Strip {
    bar: Bar,
}

impl Strip {
    pub fn new(ctx: &Ctx, layer: &ContainerVisual, body: &CompositionObject) -> Result<Self> {
        let size = &ctx.tokens.size.strip;
        let (width, height) = (ctx.px(size.width), ctx.px(size.height));
        let holder = container(ctx.compositor, width, height)?;
        let own: CompositionObject = holder.cast()?;
        // In the middle of the part of the island that is on the screen.
        anim::bind(
            &holder,
            "Offset",
            "Vector3(Floor((body.Size.X - own.Size.X) / 2 + 0.5), \
             Max(0, -body.Offset.Y), 0)",
            &[("body", body), ("own", &own)],
        )?;
        let bar = Bar::new(ctx, width, height)?;
        holder.Children()?.InsertAtTop(&bar.root)?;
        layer.Children()?.InsertAtTop(&holder)?;
        Ok(Self { bar })
    }

    /// Follows the media; DWM extrapolates between its reports.
    pub fn update(&mut self, ctx: &Ctx) -> Result<()> {
        self.bar.fill.fill_with(&ctx.accents.solid)?;
        let playing = ctx
            .store
            .media
            .as_ref()
            .filter(|media| media.playing && media.duration_ms > 0);
        match playing {
            Some(media) => {
                let position = media.position_now();
                let fraction = position as f32 / media.duration_ms as f32;
                self.bar
                    .run(fraction, media.duration_ms.saturating_sub(position))
            }
            None => self.bar.set(1.0),
        }
    }
}
