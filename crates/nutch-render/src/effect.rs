//! Direct2D effect descriptions for Composition.
//!
//! Composition builds effects from objects implementing `IGraphicsEffect` plus
//! `IGraphicsEffectD2D1Interop`. Win2D normally provides them; this is the
//! small part of it that the glass needs.

use windows::Foundation::{IPropertyValue, PropertyValue};
use windows::Graphics::Effects::{
    IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
};
use windows::Win32::Foundation::E_BOUNDS;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1Border, CLSID_D2D1ColorMatrix, CLSID_D2D1Composite, CLSID_D2D1Flood,
    CLSID_D2D1GaussianBlur, CLSID_D2D1Opacity,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, Result, implement};

/// A property value, in the order Direct2D numbers the effect's properties.
#[derive(Clone)]
enum Property {
    Float(f32),
    Uint(u32),
    Bool(bool),
    Floats(Vec<f32>),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    id: GUID,
    properties: Vec<Property>,
    sources: Vec<IGraphicsEffectSource>,
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(HSTRING::new())
    }

    // Names are only needed to animate effect properties, which nothing does.
    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Ok(())
    }
}

impl IGraphicsEffectSource_Impl for Effect_Impl {}

impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.id)
    }

    fn GetNamedPropertyMapping(
        &self,
        _name: &PCWSTR,
        _index: *mut u32,
        _mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        Err(E_BOUNDS.into())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.properties.len() as u32)
    }

    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        let property = self
            .properties
            .get(index as usize)
            .ok_or(windows::core::Error::from(E_BOUNDS))?;
        let value = match property {
            Property::Float(v) => PropertyValue::CreateSingle(*v)?,
            Property::Uint(v) => PropertyValue::CreateUInt32(*v)?,
            Property::Bool(v) => PropertyValue::CreateBoolean(*v)?,
            Property::Floats(v) => PropertyValue::CreateSingleArray(v)?,
        };
        value.cast()
    }

    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        self.sources
            .get(index as usize)
            .cloned()
            .ok_or_else(|| E_BOUNDS.into())
    }

    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.sources.len() as u32)
    }
}

fn effect(
    id: GUID,
    properties: Vec<Property>,
    sources: Vec<IGraphicsEffectSource>,
) -> Result<IGraphicsEffectSource> {
    let effect: IGraphicsEffect = Effect {
        id,
        properties,
        sources,
    }
    .into();
    effect.cast()
}

pub fn gaussian_blur(
    source: IGraphicsEffectSource,
    deviation: f32,
) -> Result<IGraphicsEffectSource> {
    // Balanced optimization; hard border so the edges do not fade to clear.
    let properties = vec![
        Property::Float(deviation),
        Property::Uint(1),
        Property::Uint(1),
    ];
    effect(CLSID_D2D1GaussianBlur, properties, vec![source])
}

pub fn color_matrix(
    source: IGraphicsEffectSource,
    matrix: [f32; 20],
) -> Result<IGraphicsEffectSource> {
    // Premultiplied alpha, output clamped.
    let properties = vec![
        Property::Floats(matrix.to_vec()),
        Property::Uint(1),
        Property::Bool(true),
    ];
    effect(CLSID_D2D1ColorMatrix, properties, vec![source])
}

/// A solid color, as straight RGBA in 0..=1.
pub fn flood(rgba: [f32; 4]) -> Result<IGraphicsEffectSource> {
    effect(
        CLSID_D2D1Flood,
        vec![Property::Floats(rgba.to_vec())],
        Vec::new(),
    )
}

/// Draws each source over the one before it.
pub fn composite(sources: Vec<IGraphicsEffectSource>) -> Result<IGraphicsEffectSource> {
    effect(CLSID_D2D1Composite, vec![Property::Uint(0)], sources)
}

pub fn opacity(source: IGraphicsEffectSource, opacity: f32) -> Result<IGraphicsEffectSource> {
    effect(
        CLSID_D2D1Opacity,
        vec![Property::Float(opacity)],
        vec![source],
    )
}

/// Repeats `source` in both directions.
pub fn tile(source: IGraphicsEffectSource) -> Result<IGraphicsEffectSource> {
    let wrap = vec![Property::Uint(1), Property::Uint(1)];
    effect(CLSID_D2D1Border, wrap, vec![source])
}
