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
    CLSID_D2D1GammaTransfer, CLSID_D2D1GaussianBlur, CLSID_D2D1Opacity,
    CLSID_D2D12DAffineTransform,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
    IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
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
    /// Set by `SetName`; property paths such as `blur.BlurAmount` use it.
    name: std::sync::Mutex<HSTRING>,
    /// Properties that can be animated by name, as (name, index).
    animatable: Vec<(&'static str, u32)>,
    properties: Vec<Property>,
    sources: Vec<IGraphicsEffectSource>,
}

impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self
            .name
            .lock()
            .map(|name| name.clone())
            .unwrap_or_default())
    }

    fn SetName(&self, name: &HSTRING) -> Result<()> {
        if let Ok(mut stored) = self.name.lock() {
            *stored = name.clone();
        }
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
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        // SAFETY: the caller passes a terminated string and valid out pointers.
        unsafe {
            let wanted = name.to_string()?;
            let found = self
                .animatable
                .iter()
                .find(|(known, _)| *known == wanted)
                .ok_or(windows::core::Error::from(E_BOUNDS))?;
            index.write(found.1);
            mapping.write(GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT);
        }
        Ok(())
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
    named(id, properties, sources, Vec::new())
}

fn named(
    id: GUID,
    properties: Vec<Property>,
    sources: Vec<IGraphicsEffectSource>,
    animatable: Vec<(&'static str, u32)>,
) -> Result<IGraphicsEffectSource> {
    let effect: IGraphicsEffect = Effect {
        id,
        name: Default::default(),
        animatable,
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

/// A blur named `blur` whose `BlurAmount` can be animated.
pub fn animatable_blur(source: IGraphicsEffectSource, deviation: f32) -> Result<IGraphicsEffect> {
    let properties = vec![
        Property::Float(deviation),
        Property::Uint(1),
        // Soft border: content fades out instead of repeating its edge.
        Property::Uint(0),
    ];
    let blur: IGraphicsEffect = named(
        CLSID_D2D1GaussianBlur,
        properties,
        vec![source],
        vec![("BlurAmount", 0)],
    )?
    .cast()?;
    blur.SetName(&HSTRING::from("blur"))?;
    Ok(blur)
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

/// `amplitude * value ^ exponent + offset` on red, green and blue.
pub fn gamma_transfer(
    source: IGraphicsEffectSource,
    amplitude: f32,
    exponent: f32,
    offset: f32,
) -> Result<IGraphicsEffectSource> {
    // Amplitude, exponent, offset and "disable" per channel, then "clamp".
    let mut properties = Vec::with_capacity(17);
    for channel in 0..4 {
        let alpha = channel == 3;
        properties.extend([
            Property::Float(if alpha { 1.0 } else { amplitude }),
            Property::Float(if alpha { 1.0 } else { exponent }),
            Property::Float(if alpha { 0.0 } else { offset }),
            Property::Bool(alpha),
        ]);
    }
    properties.push(Property::Bool(true));
    effect(CLSID_D2D1GammaTransfer, properties, vec![source])
}

/// A 2D transform named `lens` whose `TransformMatrix` can be animated.
pub fn animatable_transform(source: IGraphicsEffectSource) -> Result<IGraphicsEffect> {
    let properties = vec![
        // Linear interpolation; hard border so nothing fades to clear.
        Property::Uint(1),
        Property::Uint(1),
        Property::Floats(vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        Property::Float(0.0),
    ];
    let transform: IGraphicsEffect = named(
        CLSID_D2D12DAffineTransform,
        properties,
        vec![source],
        vec![("TransformMatrix", 2)],
    )?
    .cast()?;
    transform.SetName(&HSTRING::from("lens"))?;
    Ok(transform)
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
