//! Flares: outward curves where the island's sides meet the screen edge. They
//! show only while a push against the edge bulges it; the notch itself has
//! straight sides.
//!
//! Each flare is a small fixed shape filled like the island and hung on one side
//! of it. It follows the body through expressions and grows out of the corner as
//! the pill turns into a notch.

use nutch_core::tokens;
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::UI::Composition::{
    CompositionBrush, CompositionObject, CompositionPath, Compositor, ContainerVisual, SpriteVisual,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_FIGURE_BEGIN, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW,
    D2D1_FIGURE_END, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_SWEEP_DIRECTION_CLOCKWISE, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, D2D1CreateFactory,
    ID2D1Factory, ID2D1Geometry, ID2D1GeometrySink,
};
use windows::Win32::System::WinRT::Graphics::Direct2D::{
    IGeometrySource2DInterop, IGeometrySource2DInterop_Impl,
};
use windows::core::{Interface, Ref, Result, h, implement};
use windows_numerics::{Vector2, Vector3};

/// Hands a Direct2D geometry to Composition.
#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Source(ID2D1Geometry);

impl IGeometrySource2D_Impl for Source_Impl {}

impl IGeometrySource2DInterop_Impl for Source_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }

    fn TryGetGeometryUsingFactory(&self, _factory: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        Err(windows::Win32::Foundation::E_NOTIMPL.into())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// The curve from the screen edge down into the island's side, for a flare of
/// radius `r` in a square of side `r + overlap` whose `overlap` columns lie
/// under the island's own edge. With `closed`, the filled region; otherwise just
/// the curve, moved `inset` into the shape, for the stroke.
fn path(side: Side, r: f32, overlap: f32, inset: Option<f32>) -> Result<CompositionPath> {
    let width = r + overlap;
    // Mirrors an x coordinate of the left flare for the right one.
    let x = |left: f32| match side {
        Side::Left => left,
        Side::Right => width - left,
    };
    let point = |left: f32, y: f32| Vector2 { X: x(left), Y: y };
    let sweep = match side {
        Side::Left => D2D1_SWEEP_DIRECTION_CLOCKWISE,
        Side::Right => D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE,
    };
    let arc = |end: Vector2, radius: f32| D2D1_ARC_SEGMENT {
        point: end,
        size: D2D_SIZE_F {
            width: radius,
            height: radius,
        },
        rotationAngle: 0.0,
        sweepDirection: sweep,
        arcSize: D2D1_ARC_SIZE_SMALL,
    };

    // SAFETY: plain geometry construction; every pointer is to a live local.
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        match inset {
            None => {
                sink.BeginFigure(point(0.0, 0.0), D2D1_FIGURE_BEGIN_FILLED);
                // Concave: centered on the square's bottom outer corner.
                sink.AddArc(&arc(point(r, r), r));
                sink.AddLine(point(width, r));
                sink.AddLine(point(width, 0.0));
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            }
            Some(d) => {
                sink.BeginFigure(point(0.0, -d), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&arc(point(r + d, r), r + d));
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
            }
        }
        sink.Close()?;
        let source: IGeometrySource2D = Source(geometry.cast()?).into();
        CompositionPath::Create(&source)
    }
}

/// Adds both flares to `root`. `brushes` fill them, bottom first, the same way
/// as the island's surfaces; the returned sprites are in the same order.
pub struct Flare {
    pub fills: Vec<SpriteVisual>,
    /// The whole flare, to show or hide.
    pub holder: ContainerVisual,
}

pub fn add(
    compositor: &Compositor,
    root: &ContainerVisual,
    body: &ContainerVisual,
    brushes: &[&CompositionBrush],
    side: Side,
    scale: f32,
) -> Result<Flare> {
    let t = tokens::get();
    let r = (t.radius.notch_flare * scale).round();
    let thickness = scale.round().max(1.0);
    // Enough to hide the island's own stroke where the flare takes over.
    let overlap = thickness + 1.0;
    let size = Vector2 {
        X: r + overlap,
        Y: r,
    };

    let holder = compositor.CreateContainerVisual()?;
    holder.SetSize(size)?;

    // The blur works over a sprite's own bounds, so a sprite only as big as the
    // flare would come out a different color from the island next to it. Each
    // fill is therefore as large as the island, lined up with it, and clipped
    // down to the flare.
    let clip_geometry = compositor.CreatePathGeometryWithPath(&path(side, r, overlap, None)?)?;
    let body_object: CompositionObject = body.cast()?;
    let holder_object: CompositionObject = holder.cast()?;
    // Where the flare sits inside such a sprite.
    let inside = match side {
        Side::Left => "0",
        Side::Right => "body.Size.X - holder.Size.X",
    };
    let mut fills = Vec::with_capacity(brushes.len());
    for brush in brushes {
        let sprite = compositor.CreateSpriteVisual()?;
        sprite.SetBrush(*brush)?;
        let clip = compositor.CreateGeometricClipWithGeometry(&clip_geometry)?;
        sprite.SetClip(&clip)?;
        let sprite_object: CompositionObject = sprite.cast()?;
        let clip_object: CompositionObject = clip.cast()?;
        for (object, property, expression) in [
            (&sprite_object, h!("Size"), "body.Size".to_owned()),
            (
                &sprite_object,
                h!("Offset"),
                format!("Vector3(-({inside}), body.Offset.Y, 0)"),
            ),
            (
                &clip_object,
                h!("Offset"),
                format!("Vector2({inside}, -body.Offset.Y)"),
            ),
        ] {
            let animation =
                compositor.CreateExpressionAnimationWithExpression(&expression.into())?;
            animation.SetReferenceParameter(h!("body"), &body_object)?;
            animation.SetReferenceParameter(h!("holder"), &holder_object)?;
            object.StartAnimation(property, &animation)?;
        }
        holder.Children()?.InsertAtTop(&sprite)?;
        fills.push(sprite);
    }

    let curve = path(side, r, overlap, Some(thickness / 2.0))?;
    let stroke = compositor
        .CreateSpriteShapeWithGeometry(&compositor.CreatePathGeometryWithPath(&curve)?)?;
    let ink = crate::with_opacity(t.color.glass.stroke, t.color.glass.stroke_opacity);
    stroke.SetStrokeBrush(&compositor.CreateColorBrushWithColor(ink)?)?;
    stroke.SetStrokeThickness(thickness)?;
    let edge = compositor.CreateShapeVisual()?;
    edge.SetSize(size)?;
    edge.Shapes()?.Append(&stroke)?;
    holder.Children()?.InsertAtTop(&edge)?;

    // At the screen edge, beside the body. The body's top is above the screen in
    // a notch (`-body.Offset.Y` > 0) and below it in a pill, which sets how far
    // the flare has grown from its corner on the island.
    let (x, anchor) = match side {
        Side::Left => ("body.Offset.X - own.Size.X + overlap", size.X),
        Side::Right => ("body.Offset.X + body.Size.X - overlap", 0.0),
    };
    holder.SetCenterPoint(Vector3 {
        X: anchor,
        Y: 0.0,
        Z: 0.0,
    })?;
    let own: CompositionObject = holder.cast()?;
    let offset = compositor
        .CreateExpressionAnimationWithExpression(&format!("Vector3({x}, 0, 0)").into())?;
    offset.SetReferenceParameter(h!("body"), body)?;
    offset.SetReferenceParameter(h!("own"), &own)?;
    offset.SetScalarParameter(h!("overlap"), overlap)?;
    holder.StartAnimation(h!("Offset"), &offset)?;

    let grow = compositor.CreateExpressionAnimationWithExpression(h!(
        "Vector3(Clamp(-body.Offset.Y / r, 0, 1), Clamp(-body.Offset.Y / r, 0, 1), 1)"
    ))?;
    grow.SetReferenceParameter(h!("body"), body)?;
    grow.SetScalarParameter(h!("r"), r)?;
    holder.StartAnimation(h!("Scale"), &grow)?;

    root.Children()?.InsertAtTop(&holder)?;
    // Only the push against the screen edge shows them.
    holder.SetIsVisible(false)?;
    Ok(Flare { fills, holder })
}

/// An open line through `points`, in pixels, to be stroked.
pub fn polyline(points: &[Vector2]) -> Result<CompositionPath> {
    path_through(points, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN)
}

/// A filled polygon through `points`, in pixels.
pub fn polygon(points: &[Vector2]) -> Result<CompositionPath> {
    path_through(points, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED)
}

fn path_through(
    points: &[Vector2],
    begin: D2D1_FIGURE_BEGIN,
    end: D2D1_FIGURE_END,
) -> Result<CompositionPath> {
    let [first, rest @ ..] = points else {
        return Err(windows::Win32::Foundation::E_INVALIDARG.into());
    };
    figures(|sink| {
        // SAFETY: the sink is open for the whole closure.
        unsafe {
            sink.BeginFigure(*first, begin);
            for point in rest {
                sink.AddLine(*point);
            }
            sink.EndFigure(end);
        }
    })
}

/// The path of whatever figures `build` writes.
pub(crate) fn figures(build: impl FnOnce(&ID2D1GeometrySink)) -> Result<CompositionPath> {
    // SAFETY: plain geometry construction.
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let geometry = factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        build(&sink);
        sink.Close()?;
        let source: IGeometrySource2D = Source(geometry.cast()?).into();
        CompositionPath::Create(&source)
    }
}
