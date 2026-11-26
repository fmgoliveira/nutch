//! The weather Segoe Fluent Icons has no glyph for: fog, drizzle, rain, snow
//! and thunder, drawn as a cloud over its mark in the font's line style.

use nutch_core::tokens::Rgb;
use nutch_core::weather::Condition;
use windows::UI::Composition::{
    CompositionColorBrush, CompositionPath, CompositionStrokeCap, CompositionStrokeLineJoin,
    Compositor, ShapeVisual,
};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN,
};
use windows::core::Result;
use windows_numerics::Vector2;

use crate::draw::v2;
use crate::flare::figures;

/// The side of the square the shapes are written in.
const GRID: f32 = 20.0;
/// Line width on that grid, matching the font's.
const STROKE: f32 = 1.3;

/// Straight marks under the cloud, as pairs of ends on the grid.
type Marks = &'static [[(f32, f32); 2]];

const FOG: Marks = &[[(4.0, 15.0), (16.0, 15.0)], [(6.0, 18.0), (14.0, 18.0)]];
const DRIZZLE: Marks = &[
    [(6.5, 14.5), (6.2, 15.2)],
    [(10.5, 14.5), (10.2, 15.2)],
    [(14.5, 14.5), (14.2, 15.2)],
    [(8.5, 17.4), (8.2, 18.1)],
    [(12.5, 17.4), (12.2, 18.1)],
];
const RAIN: Marks = &[
    [(7.0, 14.5), (5.6, 18.2)],
    [(11.0, 14.5), (9.6, 18.2)],
    [(15.0, 14.5), (13.6, 18.2)],
];
const SNOW: Marks = &[
    [(5.4, 14.6), (7.6, 16.8)],
    [(7.6, 14.6), (5.4, 16.8)],
    [(12.4, 14.6), (14.6, 16.8)],
    [(14.6, 14.6), (12.4, 16.8)],
    [(8.9, 17.0), (11.1, 19.2)],
    [(11.1, 17.0), (8.9, 19.2)],
];
const BOLT: [(f32, f32); 4] = [(11.2, 13.4), (8.4, 16.4), (11.2, 16.4), (9.0, 19.4)];

/// The cloud, above the marks.
fn cloud(scale: f32) -> Result<CompositionPath> {
    let at = |x: f32, y: f32| v2(x * scale, y * scale);
    let bezier = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| D2D1_BEZIER_SEGMENT {
        point1: at(a.0, a.1),
        point2: at(b.0, b.1),
        point3: at(c.0, c.1),
    };
    figures(|sink| {
        // SAFETY: the sink is open for the whole closure.
        unsafe {
            sink.BeginFigure(at(5.2, 12.0), D2D1_FIGURE_BEGIN_HOLLOW);
            for segment in [
                bezier((3.3, 12.0), (2.0, 10.7), (2.0, 9.2)),
                bezier((2.0, 7.6), (3.3, 6.4), (5.0, 6.4)),
                bezier((5.4, 3.8), (7.5, 2.0), (10.0, 2.0)),
                bezier((12.5, 2.0), (14.6, 3.8), (15.0, 6.4)),
                bezier((16.7, 6.4), (18.0, 7.6), (18.0, 9.2)),
                bezier((18.0, 10.7), (16.7, 12.0), (14.8, 12.0)),
            ] {
                sink.AddBezier(&segment);
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
    })
}

fn lines(points: &[Vector2]) -> Result<CompositionPath> {
    figures(|sink| {
        // SAFETY: as above.
        unsafe {
            sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_HOLLOW);
            for &point in &points[1..] {
                sink.AddLine(point);
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
    })
}

fn stroke(
    compositor: &Compositor,
    visual: &ShapeVisual,
    path: &CompositionPath,
    brush: &CompositionColorBrush,
    width: f32,
) -> Result<()> {
    let geometry = compositor.CreatePathGeometryWithPath(path)?;
    let shape = compositor.CreateSpriteShapeWithGeometry(&geometry)?;
    shape.SetStrokeBrush(brush)?;
    shape.SetStrokeThickness(width)?;
    shape.SetStrokeStartCap(CompositionStrokeCap::Round)?;
    shape.SetStrokeEndCap(CompositionStrokeCap::Round)?;
    shape.SetStrokeLineJoin(CompositionStrokeLineJoin::Round)?;
    visual.Shapes()?.Append(&shape)
}

/// The icon of `condition` in a square of `side` pixels, or `None` for the
/// ones the icon font draws itself (clear and cloudy).
pub fn icon(
    compositor: &Compositor,
    condition: Condition,
    side: f32,
    color: Rgb,
    opacity: f32,
) -> Result<Option<ShapeVisual>> {
    let marks: Marks = match condition {
        Condition::Clear | Condition::Cloudy => return Ok(None),
        Condition::Fog => FOG,
        Condition::Drizzle => DRIZZLE,
        Condition::Rain => RAIN,
        Condition::Snow => SNOW,
        Condition::Thunder => &[],
    };
    let scale = side / GRID;
    let width = STROKE * scale;
    let visual = compositor.CreateShapeVisual()?;
    visual.SetSize(v2(side, side))?;
    let brush = compositor.CreateColorBrushWithColor(crate::with_opacity(color, opacity))?;
    stroke(compositor, &visual, &cloud(scale)?, &brush, width)?;
    let at = |(x, y): (f32, f32)| v2(x * scale, y * scale);
    for &[from, to] in marks {
        let path = lines(&[at(from), at(to)])?;
        stroke(compositor, &visual, &path, &brush, width)?;
    }
    if condition == Condition::Thunder {
        stroke(compositor, &visual, &lines(&BOLT.map(at))?, &brush, width)?;
    }
    Ok(Some(visual))
}
