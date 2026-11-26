//! `media`: while something plays, equalizer bars beside the rest of its slot.
//! The title shows in the track popup and in the Home view.

use nutch_render::draw::v2;
use windows::UI::Composition::ContainerVisual;
use windows::core::Result;

use super::Item;
use crate::ui::parts::{Equalizer, media_color};
use crate::ui::{Ctx, container};

pub struct Bars {
    root: ContainerVisual,
    equalizer: Option<Equalizer>,
}

impl Bars {
    pub fn new(ctx: &Ctx) -> Result<Self> {
        Ok(Self {
            root: container(ctx.compositor, 0.0, 0.0)?,
            equalizer: None,
        })
    }
}

impl Item for Bars {
    fn visual(&self) -> &ContainerVisual {
        &self.root
    }

    fn update(&mut self, ctx: &Ctx) -> Result<f32> {
        let Some(media) = ctx.store.media.as_ref().filter(|media| media.playing) else {
            // Nothing plays: drop the bars, and their animations with them.
            if self.equalizer.take().is_some() {
                self.root.Children()?.RemoveAll()?;
            }
            return Ok(0.0);
        };
        let color = media_color(ctx, media);
        if self.equalizer.is_none() {
            let equalizer = Equalizer::new(ctx, color)?;
            let size = equalizer.root.Size()?;
            self.root.SetSize(v2(size.X, size.Y))?;
            self.root.Children()?.InsertAtTop(&equalizer.root)?;
            self.equalizer = Some(equalizer);
        }
        let Some(equalizer) = &mut self.equalizer else {
            return Ok(0.0);
        };
        equalizer.set(true, color)?;
        Ok(equalizer.root.Size()?.X)
    }
}
