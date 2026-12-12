use gpui::{
    BorderStyle, Bounds, ContentMask, Corners, Edges, Pixels, Rgba, Window, canvas, div, point,
    prelude::*, px, quad, rgba, size,
};

#[derive(Clone, Copy)]
pub(crate) enum ControlBorder {
    Solid(Rgba),
    Elevation {
        base: Rgba,
        edge: Rgba,
        from_bottom: bool,
    },
    LinearElevation {
        span: f32,
        from_bottom: bool,
        stops: [(f32, Rgba); 2],
    },
}

impl ControlBorder {
    fn color(self, from_edge: f32) -> Rgba {
        match self {
            Self::Solid(color) => color,
            Self::LinearElevation {
                span,
                stops: [(start, a), (end, b)],
                ..
            } => {
                let x = from_edge / span;
                if x <= start {
                    return a;
                }
                if x >= end {
                    return b;
                }
                let t = (x - start) / (end - start);
                let mix = |x, y| x + (y - x) * t;
                Rgba {
                    r: mix(a.r, b.r),
                    g: mix(a.g, b.g),
                    b: mix(a.b, b.b),
                    a: mix(a.a, b.a),
                }
            }
            Self::Elevation { base, edge, .. } => {
                // ControlElevationBorderBrush is 3 DIPs high, with stops at .33 and 1.0.
                let start = 3. * 0.33;
                let t = ((from_edge - start) / (3. - start)).clamp(0., 1.);
                let mix = |a, b| a + (b - a) * t;
                Rgba {
                    r: mix(edge.r, base.r),
                    g: mix(edge.g, base.g),
                    b: mix(edge.b, base.b),
                    a: mix(edge.a, base.a),
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FocusVisual {
    pub primary: Rgba,
    pub secondary: Option<Rgba>,
    pub radius: Option<f32>,
    /// XAML FocusVisualMargin: negative values expand the ring.
    pub margin: f32,
}

fn inset(bounds: Bounds<Pixels>, amount: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(bounds.origin.x + px(amount), bounds.origin.y + px(amount)),
        size(
            (bounds.size.width - px(amount * 2.)).max(px(0.)),
            (bounds.size.height - px(amount * 2.)).max(px(0.)),
        ),
    )
}

fn stroke(window: &mut Window, bounds: Bounds<Pixels>, radius: f32, line: f32, color: Rgba) {
    window.paint_quad(quad(
        bounds,
        Corners::all(px(radius.max(0.))),
        rgba(0),
        Edges::all(px(line)),
        color,
        BorderStyle::Solid,
    ));
}

fn paint_border(window: &mut Window, bounds: Bounds<Pixels>, radius: f32, border: ControlBorder) {
    paint_border_edges(
        window,
        bounds,
        Corners::all(px(radius)),
        Edges::all(px(1.)),
        border,
    );
}
fn paint_border_edges(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    corners: Corners<Pixels>,
    edges: Edges<Pixels>,
    border: ControlBorder,
) {
    let draw = |window: &mut Window, ink| {
        window.paint_quad(quad(
            bounds,
            corners,
            rgba(0),
            edges,
            ink,
            BorderStyle::Solid,
        ))
    };
    let (span, from_bottom) = match border {
        ControlBorder::Solid(color) => {
            draw(window, color);
            return;
        }
        ControlBorder::Elevation { from_bottom, .. } => (3., from_bottom),
        ControlBorder::LinearElevation {
            span, from_bottom, ..
        } => (span, from_bottom),
    };
    // GPUI quads accept a solid border color. Sample the same XAML ramp per physical
    // pixel and clip each stroke slice, so the rounded outline keeps its shape.
    let height = f32::from(bounds.size.height);
    let gradient_span = height.min(span);
    let step = 1. / window.scale_factor();
    let mut begin = 0.;
    while begin < gradient_span {
        let end = (begin + step).min(gradient_span);
        let top = if from_bottom { height - end } else { begin };
        let mask = Bounds::new(
            point(bounds.origin.x, bounds.origin.y + px(top)),
            size(bounds.size.width, px(end - begin)),
        );
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            draw(window, border.color((begin + end) * 0.5));
        });
        begin = end;
    }
    if height > gradient_span {
        let top = if from_bottom { 0. } else { gradient_span };
        let mask = Bounds::new(
            point(bounds.origin.x, bounds.origin.y + px(top)),
            size(bounds.size.width, px(height - gradient_span)),
        );
        window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
            draw(window, border.color(span));
        });
    }
}

/// Paint a XAML inner-border-edge fill with per-edge widths and asymmetric corners.
pub(crate) fn control_chrome_edges(
    fill: Rgba,
    border: ControlBorder,
    radius: f32,
    bottom_radius: f32,
    [l, t, r, b]: [f32; 4],
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let fill_bounds = Bounds::new(
                point(bounds.origin.x + px(l), bounds.origin.y + px(t)),
                size(
                    (bounds.size.width - px(l + r)).max(px(0.)),
                    (bounds.size.height - px(t + b)).max(px(0.)),
                ),
            );
            let corner = |top, bottom| Corners {
                top_left: px(top),
                top_right: px(top),
                bottom_left: px(bottom),
                bottom_right: px(bottom),
            };
            window.paint_quad(quad(
                fill_bounds,
                Corners {
                    top_left: px((radius - l.max(t)).max(0.)),
                    top_right: px((radius - r.max(t)).max(0.)),
                    bottom_left: px((bottom_radius - l.max(b)).max(0.)),
                    bottom_right: px((bottom_radius - r.max(b)).max(0.)),
                },
                fill,
                Edges::all(px(0.)),
                rgba(0),
                BorderStyle::Solid,
            ));
            paint_border_edges(
                window,
                bounds,
                corner(radius, bottom_radius),
                Edges {
                    left: px(l),
                    top: px(t),
                    right: px(r),
                    bottom: px(b),
                },
                border,
            );
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Paint without affecting layout or hit testing.
pub(crate) fn control_chrome(
    background: Rgba,
    border: ControlBorder,
    radius: f32,
    focus: Option<FocusVisual>,
) -> impl IntoElement {
    control_chrome_sized(background, border, radius, focus, true)
}

/// XAML BackgroundSizing maps to the inner or outer border edge.
pub(crate) fn control_chrome_sized(
    background: Rgba,
    border: ControlBorder,
    radius: f32,
    focus: Option<FocusVisual>,
    inner_edge: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let inset_amount = if inner_edge { 1. } else { 0. };
            let fill_bounds = inset(bounds, inset_amount);
            window.paint_quad(quad(
                fill_bounds,
                Corners::all(px((radius - inset_amount).max(0.))),
                background,
                Edges::all(px(0.)),
                rgba(0),
                BorderStyle::Solid,
            ));
            paint_border(window, bounds, radius, border);
            if let Some(focus) = focus {
                let outline = inset(bounds, focus.margin);
                let radius = focus.radius.unwrap_or((radius - focus.margin).max(0.));
                stroke(window, outline, radius, 2., focus.primary);
                if let Some(secondary) = focus.secondary {
                    stroke(window, inset(outline, 2.), radius - 2., 1., secondary);
                }
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub(crate) fn focus_outline(light: bool, horizontal: f32, vertical: f32) -> impl IntoElement {
    let expand_x = horizontal - vertical;
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(expand_x))
        .right(px(expand_x))
        .child(control_chrome_sized(
            rgba(0),
            ControlBorder::Solid(rgba(0)),
            4.,
            Some(FocusVisual {
                primary: if light {
                    rgba(0x000000e4)
                } else {
                    rgba(0xffffffff)
                },
                secondary: Some(if light {
                    rgba(0xffffffb3)
                } else {
                    rgba(0x000000b3)
                }),
                radius: None,
                margin: vertical,
            }),
            false,
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_margin_expands_without_changing_control_bounds() {
        let b = Bounds::new(point(px(20.), px(30.)), size(px(80.), px(32.)));
        let outer = inset(b, -3.);
        assert_eq!(outer.origin, point(px(17.), px(27.)));
        assert_eq!(outer.size, size(px(86.), px(38.)));
        assert_eq!(inset(outer, 3.), b);
    }

    #[test]
    fn elevation_uses_the_pinned_gradient_stops() {
        let base = rgba(0xffffff12);
        let edge = rgba(0xffffff18);
        let stroke = ControlBorder::Elevation {
            base,
            edge,
            from_bottom: false,
        };
        assert_eq!(stroke.color(0.99), edge);
        assert_eq!(stroke.color(3.), base);
        let middle = stroke.color(2.);
        assert!(middle.a < edge.a && middle.a > base.a);
    }

    #[test]
    fn generated_textbox_rest_and_hover_use_the_bottom_ramp() {
        for light in [false, true] {
            for border in crate::generated::control_resources::textbox_borders(light) {
                let ControlBorder::LinearElevation {
                    span,
                    from_bottom,
                    stops,
                } = border
                else {
                    panic!("TextBox uses a linear brush, not the disabled solid border");
                };
                assert_eq!(span, 2.);
                assert!(from_bottom);
                assert_eq!(stops.map(|(offset, _)| offset), [0.5, 1.]);
                assert!(border.color(0.5).a > border.color(2.).a);
                assert_eq!(border.color(2.), stops[1].1);
            }
        }
    }
}
