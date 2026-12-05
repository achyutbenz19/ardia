use gpui::{
    Bounds, Corners, DrawOrder, LiquidGlassRegion, PaintNativeView, Point, Rgba, ScaledPixels,
    Scene, VisualEffectRegion,
};

type Shown = (
    Bounds<ScaledPixels>,
    Option<(Bounds<ScaledPixels>, [[f32; 2]; 3])>,
);

fn shows((visible, triangle): &Shown, at: &Point<ScaledPixels>) -> bool {
    visible.contains(at)
        && triangle.is_none_or(|(bounds, corners)| gpui::triangle_contains(bounds, corners, *at))
}

pub(super) struct Underlay<'a> {
    scene: &'a Scene,
    layers: Vec<(DrawOrder, Shown, f32)>,
    window_base: f32,
}

impl<'a> Underlay<'a> {
    pub(super) fn over_window(scene: &'a Scene, window_base: f32) -> Self {
        let mut layers = scene
            .attached_native_views()
            .map(|view| {
                (
                    view.order,
                    (view.bounds.intersect(&view.content_mask.bounds), None),
                    view.opacity,
                )
            })
            .chain(scene.visual_effect_regions.iter().map(|region| {
                (
                    region.order,
                    (
                        region.visible_bounds(),
                        region.triangle.map(|corners| (region.bounds, corners)),
                    ),
                    region.alpha,
                )
            }))
            .chain(scene.liquid_glass_regions.iter().map(|region| {
                (
                    region.order,
                    (
                        region.visible_bounds(),
                        region.triangle.map(|corners| (region.bounds, corners)),
                    ),
                    region.alpha,
                )
            }))
            .collect::<Vec<_>>();
        layers.sort_by_key(|(order, ..)| *order);
        Self {
            scene,
            layers,
            window_base: unit(window_base),
        }
    }

    pub(super) fn view_alpha(
        &self,
        order: DrawOrder,
        visible: Bounds<ScaledPixels>,
        alpha: f32,
    ) -> f32 {
        let alpha = unit(alpha);
        if alpha <= 0. || alpha >= 1. {
            return alpha;
        }
        let beneath = self
            .scene
            .native_underlay_over(self.window_base, Some(order), visible)
            .unwrap_or_else(|| self.centre_coverage(order, visible));
        (alpha / (alpha + beneath - alpha * beneath)).clamp(0., 1.)
    }

    fn centre_coverage(&self, order: DrawOrder, visible: Bounds<ScaledPixels>) -> f32 {
        let center = visible.center();
        let natives = self
            .layers
            .iter()
            .take_while(|(beneath, ..)| *beneath < order)
            .filter(|(_, shown, _)| shows(shown, &center));
        if self.window_base <= 0. {
            let kept = natives
                .map(|(.., opacity)| 1. - unit(*opacity))
                .product::<f32>();
            return 1. - kept;
        }
        let paint = self
            .scene
            .quads
            .iter()
            .filter(|quad| {
                quad.order <= order
                    && quad.content_mask.bounds.contains(&center)
                    && rounded_holds(quad.bounds, quad.corner_radii, center)
            })
            .filter_map(|quad| {
                let alpha = unit(quad.background.as_solid()?.a);
                (alpha > 0.).then_some((quad.order, false, alpha))
            });
        let mut steps = natives
            .map(|(beneath, _, opacity)| (*beneath, true, unit(*opacity)))
            .chain(paint)
            .collect::<Vec<_>>();
        steps.sort_by_key(|(beneath, native, _)| (*beneath, *native));
        steps
            .into_iter()
            .fold(self.window_base, |native_share, (_, native, alpha)| {
                if native {
                    alpha + native_share * (1. - alpha)
                } else {
                    native_share * (1. - alpha)
                }
            })
    }

    pub(super) fn glass(&self, regions: &[LiquidGlassRegion]) -> Vec<LiquidGlassRegion> {
        regions
            .iter()
            .map(|region| LiquidGlassRegion {
                alpha: self.view_alpha(region.order, region.visible_bounds(), region.alpha),
                ..*region
            })
            .collect()
    }

    pub(super) fn glass_backings(
        &self,
        regions: &[LiquidGlassRegion],
    ) -> Vec<(u64, Rgba, Bounds<ScaledPixels>)> {
        regions
            .iter()
            .filter_map(|region| {
                let (color, under) = self
                    .scene
                    .paint_beneath(region.order, region.visible_bounds())?;
                Some((region.id, color, under))
            })
            .collect()
    }

    pub(super) fn effects(&self, regions: &[VisualEffectRegion]) -> Vec<VisualEffectRegion> {
        regions
            .iter()
            .map(|region| VisualEffectRegion {
                alpha: self.view_alpha(region.order, region.visible_bounds(), region.alpha),
                ..region.clone()
            })
            .collect()
    }

    pub(super) fn native_view(&self, view: &PaintNativeView) -> PaintNativeView {
        PaintNativeView {
            opacity: self.view_alpha(
                view.order,
                view.bounds.intersect(&view.content_mask.bounds),
                view.opacity,
            ),
            ..*view
        }
    }
}

fn unit(value: f32) -> f32 {
    if value.is_nan() {
        1.
    } else {
        value.clamp(0., 1.)
    }
}

fn rounded_holds(
    shape: Bounds<ScaledPixels>,
    radii: Corners<ScaledPixels>,
    at: Point<ScaledPixels>,
) -> bool {
    if !shape.contains(&at) {
        return false;
    }
    let (left, top, right, bottom) = (
        shape.left().0,
        shape.top().0,
        shape.right().0,
        shape.bottom().0,
    );
    let (x, y) = (at.x.0, at.y.0);
    [
        (radii.top_left.0, left, top, 1., 1.),
        (radii.top_right.0, right, top, -1., 1.),
        (radii.bottom_right.0, right, bottom, -1., -1.),
        (radii.bottom_left.0, left, bottom, 1., -1.),
    ]
    .into_iter()
    .all(|(radius, corner_x, corner_y, toward_x, toward_y)| {
        let radius = radius.max(0.);
        let centre_x = corner_x + toward_x * radius;
        let centre_y = corner_y + toward_y * radius;
        let outside_x = (x - centre_x) * toward_x < 0.;
        let outside_y = (y - centre_y) * toward_y < 0.;
        !(outside_x && outside_y)
            || (x - centre_x).powi(2) + (y - centre_y).powi(2) <= radius * radius
    })
}

