//! How a redraw composes the canvas's texture: the page, then the overlay.

pub(crate) mod overlay;
mod target;

use koharu_renderer::{Drawing, Frame};
use koharu_scene::Rgba;
use kurbo::{Affine, BezPath, Size};
use vello_gpu::{
    filter_effects::{Filter, FilterFunction},
    peniko::{Color, Fill},
};

pub(crate) use target::Target;

/// How far a blurred page's pixels spread, as a deviation in its longest side:
/// no lettering on it reads, and no face or figure shows.
pub(crate) const BLUR: f64 = 1.0 / 60.0;

pub(crate) fn color(Rgba(components): Rgba) -> Color {
    Color::new(components)
}

/// `frame` painted through `to_screen` over a viewport of `size`, blurred by a
/// deviation of `blur` of its pixels, and only where `clip` is, when given.
pub(crate) fn paint(
    frame: &Frame,
    to_screen: Affine,
    size: Size,
    blur: Option<f32>,
    clip: Option<&BezPath>,
    drawing: &mut Drawing,
) -> anyhow::Result<()> {
    // What's just past the viewport's edges spreads into it too.
    let viewport = size.to_rect().inflate(
        f64::from(blur.unwrap_or_default()) * 3.0,
        f64::from(blur.unwrap_or_default()) * 3.0,
    );
    if blur.is_none() && clip.is_none() {
        return frame.paint(to_screen, viewport, drawing);
    }
    let blur = blur.map(|radius| Filter::from_function(FilterFunction::Blur { radius }));
    let scene = &mut drawing.scene;
    scene.set_transform(Affine::IDENTITY);
    scene.set_fill_rule(Fill::NonZero);
    scene.push_layer(clip, None, None, None, blur);
    frame.paint(to_screen, viewport, drawing)?;
    drawing.scene.pop_layer();
    Ok(())
}
