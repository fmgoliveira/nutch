//! Short helpers for starting Composition animations. Everything started here
//! runs in DWM; the app does nothing per frame.

use nutch_core::tokens::{self, Spring};
use windows::Foundation::{IReference, PropertyValue, TimeSpan};
use windows::UI::Composition::{
    AnimationDelayBehavior, AnimationIterationBehavior, CompositionColorBrush,
    CompositionEasingFunction, CompositionObject, Compositor,
};
use windows::core::{HSTRING, Interface, Result};
use windows_numerics::{Vector2, Vector3};

fn span(ms: u64) -> TimeSpan {
    TimeSpan {
        Duration: ms as i64 * 10_000,
    }
}

fn period(spring: Spring) -> TimeSpan {
    TimeSpan {
        Duration: (spring.period * 1.0e7).round() as i64,
    }
}

/// `easing.standard`.
pub fn standard(compositor: &Compositor) -> Result<CompositionEasingFunction> {
    bezier(compositor, tokens::get().motion.easing.standard)
}

/// `easing.exit`.
pub fn exit(compositor: &Compositor) -> Result<CompositionEasingFunction> {
    bezier(compositor, tokens::get().motion.easing.exit)
}

fn bezier(
    compositor: &Compositor,
    [x1, y1, x2, y2]: [f32; 4],
) -> Result<CompositionEasingFunction> {
    compositor
        .CreateCubicBezierEasingFunction(Vector2 { X: x1, Y: y1 }, Vector2 { X: x2, Y: y2 })?
        .cast()
}

/// Eases a scalar property from where it is to `to`, after `delay_ms`. With a
/// `from`, it starts there instead and holds it during the delay.
pub fn ease<T: Interface>(
    object: &T,
    property: &str,
    from: Option<f32>,
    to: f32,
    delay_ms: u64,
    duration_ms: u64,
) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let compositor = object.Compositor()?;
    let animation = compositor.CreateScalarKeyFrameAnimation()?;
    if let Some(from) = from {
        animation.InsertKeyFrame(0.0, from)?;
    }
    animation.InsertKeyFrameWithEasingFunction(1.0, to, &standard(&compositor)?)?;
    animation.SetDuration(span(duration_ms.max(1)))?;
    if delay_ms > 0 {
        animation.SetDelayTime(span(delay_ms))?;
        animation.SetDelayBehavior(AnimationDelayBehavior::SetInitialValueBeforeDelay)?;
    }
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Animates a scalar property from `from` to `to` along a cubic bezier.
pub fn curve<T: Interface>(
    object: &T,
    property: &str,
    from: f32,
    to: f32,
    easing: [f32; 4],
    duration_ms: u64,
) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let compositor = object.Compositor()?;
    let animation = compositor.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrame(0.0, from)?;
    animation.InsertKeyFrameWithEasingFunction(1.0, to, &bezier(&compositor, easing)?)?;
    animation.SetDuration(span(duration_ms.max(1)))?;
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Puts a scalar property at `to` after `delay_ms`, without moving through
/// what is between. Works on any property an animation can name.
pub fn snap<T: Interface>(object: &T, property: &str, to: f32, delay_ms: u64) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let animation = object.Compositor()?.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrame(1.0, to)?;
    animation.SetDuration(span(1))?;
    if delay_ms > 0 {
        animation.SetDelayTime(span(delay_ms))?;
    }
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Fades a visual out over `duration_ms` and has it back at once, for the
/// moment something moves out of sight under reduced motion.
pub fn dip<T: Interface>(object: &T, duration_ms: u64) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let animation = object.Compositor()?.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrame(0.99, 0.0)?;
    animation.InsertKeyFrame(1.0, 1.0)?;
    animation.SetDuration(span(duration_ms.max(1)))?;
    object.StartAnimation(&HSTRING::from("Opacity"), &animation)
}

/// Springs a scalar property to `to`. Under reduced motion it jumps there; what
/// should be seen to change fades by itself.
pub fn spring<T: Interface>(object: &T, property: &str, to: f32, spec: Spring) -> Result<()> {
    if tokens::get().motion.reduced {
        return snap(object, property, to, 0);
    }
    let object: CompositionObject = object.cast()?;
    let animation = object.Compositor()?.CreateSpringScalarAnimation()?;
    animation.SetDampingRatio(spec.damping)?;
    animation.SetPeriod(period(spec))?;
    let value: IReference<f32> = PropertyValue::CreateSingle(to)?.cast()?;
    animation.SetFinalValue(&value)?;
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Puts a scalar property at `from` and springs it to `to`. Nothing under
/// reduced motion but `to`.
pub fn spring_from<T: Interface>(
    object: &T,
    property: &str,
    from: f32,
    to: f32,
    spec: Spring,
) -> Result<()> {
    if tokens::get().motion.reduced {
        return snap(object, property, to, 0);
    }
    let object: CompositionObject = object.cast()?;
    let animation = object.Compositor()?.CreateSpringScalarAnimation()?;
    animation.SetDampingRatio(spec.damping)?;
    animation.SetPeriod(period(spec))?;
    let start: IReference<f32> = PropertyValue::CreateSingle(from)?.cast()?;
    animation.SetInitialValue(&start)?;
    let value: IReference<f32> = PropertyValue::CreateSingle(to)?.cast()?;
    animation.SetFinalValue(&value)?;
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Springs both channels of a `Vector2` property such as `Size`.
pub fn spring2<T: Interface>(object: &T, property: &str, to: Vector2, spec: Spring) -> Result<()> {
    spring(object, &format!("{property}.X"), to.X, spec)?;
    spring(object, &format!("{property}.Y"), to.Y, spec)
}

/// Binds a property to an expression over named objects.
pub fn bind<T: Interface>(
    object: &T,
    property: &str,
    expression: &str,
    references: &[(&str, &CompositionObject)],
) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let animation = object
        .Compositor()?
        .CreateExpressionAnimationWithExpression(&HSTRING::from(expression))?;
    for (name, reference) in references {
        animation.SetReferenceParameter(&HSTRING::from(*name), *reference)?;
    }
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Repeats a keyframe loop through `values`, evenly spaced, forever.
pub fn cycle<T: Interface>(
    object: &T,
    property: &str,
    values: &[f32],
    duration_ms: u64,
    delay_ms: u64,
) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let animation = object.Compositor()?.CreateScalarKeyFrameAnimation()?;
    let last = values.len().saturating_sub(1).max(1) as f32;
    for (index, value) in values.iter().enumerate() {
        animation.InsertKeyFrame(index as f32 / last, *value)?;
    }
    animation.SetDuration(span(duration_ms.max(1)))?;
    animation.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    animation.SetDelayTime(span(delay_ms))?;
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Repeats a loop through `(progress, value)` frames forever.
pub fn keyframes<T: Interface>(
    object: &T,
    property: &str,
    frames: &[(f32, f32)],
    duration_ms: u64,
) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let animation = object.Compositor()?.CreateScalarKeyFrameAnimation()?;
    for &(progress, value) in frames {
        animation.InsertKeyFrame(progress.clamp(0.0, 1.0), value)?;
    }
    animation.SetDuration(span(duration_ms.max(1)))?;
    animation.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Moves a scalar property linearly to `to`, as a progress bar does.
pub fn linear<T: Interface>(
    object: &T,
    property: &str,
    from: f32,
    to: f32,
    duration_ms: u64,
) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let compositor = object.Compositor()?;
    let animation = compositor.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrame(0.0, from)?;
    animation.InsertKeyFrameWithEasingFunction(
        1.0,
        to,
        &compositor.CreateLinearEasingFunction()?,
    )?;
    animation.SetDuration(span(duration_ms.max(1)))?;
    object.StartAnimation(&HSTRING::from(property), &animation)
}

/// Eases a color brush from what it shows to `to`.
pub fn color(brush: &CompositionColorBrush, to: windows::UI::Color, ms: u64) -> Result<()> {
    color_of(brush, to, ms)
}

/// The same for anything with a `Color`, such as a stop of a gradient.
pub fn color_of<T: Interface>(object: &T, to: windows::UI::Color, ms: u64) -> Result<()> {
    let object: CompositionObject = object.cast()?;
    let compositor = object.Compositor()?;
    let animation = compositor.CreateColorKeyFrameAnimation()?;
    animation.InsertKeyFrameWithEasingFunction(1.0, to, &standard(&compositor)?)?;
    animation.SetDuration(span(ms.max(1)))?;
    object.StartAnimation(&HSTRING::from("Color"), &animation)
}

pub fn stop<T: Interface>(object: &T, property: &str) -> Result<()> {
    object
        .cast::<CompositionObject>()?
        .StopAnimation(&HSTRING::from(property))
}

pub fn center_point(x: f32, y: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: 0.0 }
}
