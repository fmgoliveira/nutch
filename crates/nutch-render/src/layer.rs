//! The content layers of the island and the cross-fade between them
//! (`docs/DESIGN.md#motion-map`): the outgoing one fades, the incoming one waits
//! for the shape, then comes in from blurred and slightly small.
//!
//! The blur exists only during the transition: a copy of the layer is drawn
//! through a blur effect, and removed when it lands.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use nutch_core::tokens;
use windows::Foundation::TypedEventHandler;
use windows::UI::Composition::{
    CompositionBatchTypes, CompositionEffectBrush, CompositionEffectSourceParameter,
    CompositionStretch, Compositor, ContainerVisual, SpriteVisual,
};
use windows::core::{HSTRING, IInspectable, Interface, Result, h};
use windows_numerics::{Vector2, Vector3};

use crate::{anim, effect};

fn fill_parent(visual: &ContainerVisual) -> Result<()> {
    visual.SetRelativeSizeAdjustment(Vector2 { X: 1.0, Y: 1.0 })
}

/// `outer` is what the island holds; `inner` is what the content goes into and
/// what the transition animates.
pub struct Layer {
    outer: ContainerVisual,
    inner: ContainerVisual,
    shown: bool,
    /// The blurred copy while a transition runs.
    copy: Option<SpriteVisual>,
    /// Counts shows and hides, so a finished transition knows if it is stale.
    generation: Arc<AtomicU32>,
}

impl Layer {
    /// A hidden layer over the whole of `parent`, which follows `body`'s size.
    pub fn new(compositor: &Compositor, parent: &ContainerVisual) -> Result<Self> {
        let outer = compositor.CreateContainerVisual()?;
        fill_parent(&outer)?;
        outer.SetOpacity(0.0)?;
        let inner = compositor.CreateContainerVisual()?;
        fill_parent(&inner)?;
        outer.Children()?.InsertAtTop(&inner)?;
        parent.Children()?.InsertAtTop(&outer)?;
        Ok(Self {
            outer,
            inner,
            shown: false,
            copy: None,
            generation: Arc::default(),
        })
    }

    pub fn content(&self) -> &ContainerVisual {
        &self.inner
    }

    pub fn shown(&self) -> bool {
        self.shown
    }

    /// Shows the layer at once, without a transition.
    pub fn show_now(&mut self) -> Result<()> {
        self.interrupt()?;
        self.shown = true;
        anim::stop(&self.outer, "Opacity")?;
        self.outer.SetOpacity(1.0)
    }

    pub fn hide(&mut self) -> Result<()> {
        if !self.shown {
            return Ok(());
        }
        self.interrupt()?;
        self.shown = false;
        let out = tokens::get().motion.content.out_ms;
        anim::ease(&self.outer, "Opacity", None, 0.0, 0, out)
    }

    /// Drops a running transition.
    fn interrupt(&mut self) -> Result<()> {
        self.generation.fetch_add(1, Ordering::Relaxed);
        if let Some(copy) = self.copy.take()
            && let Ok(parent) = self.outer.Parent()
        {
            // Fails if the transition already removed it.
            let _ = parent.Children()?.Remove(&copy);
        }
        Ok(())
    }

    /// Brings the layer in. `canvas` is the island window in pixels, which the
    /// blurred copy covers, and `center` the point it grows from.
    pub fn show(&mut self, canvas: (f32, f32), center: (f32, f32), scale: f32) -> Result<()> {
        if self.shown {
            return Ok(());
        }
        self.interrupt()?;
        self.shown = true;
        if tokens::get().motion.reduced {
            return self.fade_in();
        }
        if let Err(err) = self.show_blurred(canvas, center, scale) {
            log::warn!("cross-fade without blur: {err}");
            self.fade_in()?;
        }
        Ok(())
    }

    fn fade_in(&self) -> Result<()> {
        let motion = tokens::get().motion.content.clone();
        anim::ease(
            &self.outer,
            "Opacity",
            Some(0.0),
            1.0,
            motion.in_delay_ms,
            motion.in_ms,
        )
    }

    fn show_blurred(
        &mut self,
        canvas: (f32, f32),
        (center_x, center_y): (f32, f32),
        scale: f32,
    ) -> Result<()> {
        let motion = tokens::get().motion.content.clone();
        let compositor = self.outer.Compositor()?;
        let parent = self.outer.Parent()?;
        let (copy, brush) = blurred_copy(&self.inner, canvas, motion.in_blur_from * scale)?;
        copy.SetOpacity(0.0)?;
        copy.SetCenterPoint(Vector3 {
            X: center_x,
            Y: center_y,
            Z: 0.0,
        })?;
        let siblings = parent.Children()?;
        siblings.InsertAbove(&copy, &self.outer)?;
        anim::stop(&self.outer, "Opacity")?;
        self.outer.SetOpacity(0.0)?;

        let batch = compositor.CreateScopedBatch(CompositionBatchTypes::Animation)?;
        let (delay, duration) = (motion.in_delay_ms, motion.in_ms);
        anim::ease(&copy, "Opacity", Some(0.0), 1.0, delay, duration)?;
        for axis in ["Scale.X", "Scale.Y"] {
            anim::ease(
                &copy,
                axis,
                Some(motion.in_scale_from),
                1.0,
                delay,
                duration,
            )?;
        }
        anim::ease(
            &brush.Properties()?,
            "blur.BlurAmount",
            Some(motion.in_blur_from * scale),
            0.0,
            delay,
            duration,
        )?;
        batch.End()?;

        let outer = self.outer.clone();
        let generation = self.generation.clone();
        let started = generation.load(Ordering::Relaxed);
        self.copy = Some(copy.clone());
        batch.Completed(&TypedEventHandler::<IInspectable, _>::new(move |_, _| {
            if generation.load(Ordering::Relaxed) == started {
                outer.SetOpacity(1.0)?;
                siblings.Remove(&copy)?;
            }
            Ok(())
        }))?;
        Ok(())
    }
}

/// A sprite of the given size showing `source` through a blur of `radius`
/// pixels. The brush's `blur.BlurAmount` can be animated. It draws `source`
/// even while an ancestor of it is invisible.
pub fn blurred_copy(
    source: &ContainerVisual,
    (width, height): (f32, f32),
    radius: f32,
) -> Result<(SpriteVisual, CompositionEffectBrush)> {
    let compositor = source.Compositor()?;
    let surface = compositor.CreateVisualSurface()?;
    surface.SetSourceVisual(source)?;
    surface.SetSourceSize(Vector2 {
        X: width,
        Y: height,
    })?;
    let drawn = compositor.CreateSurfaceBrushWithSurface(&surface)?;
    drawn.SetStretch(CompositionStretch::None)?;
    drawn.SetHorizontalAlignmentRatio(0.0)?;
    drawn.SetVerticalAlignmentRatio(0.0)?;

    let graph = effect::animatable_blur(
        CompositionEffectSourceParameter::Create(h!("layer"))?.cast()?,
        radius,
    )?;
    let animatable =
        windows_collections::IIterable::<HSTRING>::from(vec![HSTRING::from("blur.BlurAmount")]);
    let brush = compositor
        .CreateEffectFactoryWithProperties(&graph, &animatable)?
        .CreateBrush()?;
    brush.SetSourceParameter(h!("layer"), &drawn)?;

    let copy = compositor.CreateSpriteVisual()?;
    copy.SetSize(Vector2 {
        X: width,
        Y: height,
    })?;
    copy.SetBrush(&brush)?;
    Ok((copy, brush))
}
