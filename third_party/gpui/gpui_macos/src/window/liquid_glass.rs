use super::{is_macos_version_at_least, visual_effect::set_triangle_path};
use gpui::{
    BackdropAppearance, Bounds, DrawOrder, LiquidGlassRegion, LiquidGlassStyle, Rgba, ScaledPixels,
};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel},
    sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSColor, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindowOrderingMode,
};
use objc2_core_graphics::{CGColor, CGMutablePath, CGPath};
use objc2_foundation::{
    NSComparisonResult, NSOperatingSystemVersion, NSPoint, NSRect, NSSize, NSString,
};
use std::{
    cmp::Ordering,
    ffi::{CStr, c_void},
    ptr::{self, NonNull},
    sync::OnceLock,
};

const SPARE_VIEWS: usize = 8;
pub(super) const BACKING_MARGIN: f64 = 6.;
const SPARE_IDLE_SYNCS: u32 = 600;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GroupKey {
    id: u64,
    alpha: u32,
    clip: [f64; 4],
    run: u32,
    partition: u32,
}

pub(super) fn liquid_glass_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        is_macos_version_at_least(NSOperatingSystemVersion {
            majorVersion: 26,
            minorVersion: 0,
            patchVersion: 0,
        }) && AnyClass::get(c"NSGlassEffectView").is_some()
    })
}

fn glass_groups_available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| {
        liquid_glass_available()
            && AnyClass::get(c"NSGlassEffectContainerView")
                .is_some_and(|class| class.instance_method(sel!(setContentView:)).is_some())
    })
}

pub(super) fn transparent_class(
    name: &'static CStr,
    superclass: &'static AnyClass,
) -> &'static AnyClass {
    let Some(mut builder) = ClassBuilder::new(name, superclass) else {
        return AnyClass::get(name).unwrap_or(superclass);
    };
    unsafe {
        builder.add_method(
            sel!(hitTest:),
            ignore_hit_test as extern "C" fn(_, Sel, NSPoint) -> *mut AnyObject,
        );
    }
    builder.register()
}

extern "C" fn ignore_hit_test(_: &AnyObject, _: Sel, _: NSPoint) -> *mut AnyObject {
    ptr::null_mut()
}

fn glass_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| match AnyClass::get(c"NSGlassEffectView") {
        Some(glass) if liquid_glass_available() => transparent_class(c"GPUILiquidGlassView", glass),
        _ => transparent_class(c"GPUILiquidGlassVibrancyView", class!(NSVisualEffectView)),
    })
}

fn group_clip_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| transparent_class(c"GPUILiquidGlassGroupView", class!(NSView)))
}

fn group_class() -> Option<&'static AnyClass> {
    static CLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        glass_groups_available()
            .then(|| AnyClass::get(c"NSGlassEffectContainerView"))
            .flatten()
            .map(|container| transparent_class(c"GPUILiquidGlassGroupContainerView", container))
    })
}

fn slot_class() -> &'static AnyClass {
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| transparent_class(c"GPUILiquidGlassSlotView", class!(NSView)))
}

pub(super) trait PoolKey: Copy + PartialEq {
    fn same_view(&self, other: &Self) -> bool {
        self == other
    }
}

impl PoolKey for u64 {}

impl PoolKey for GroupKey {
    fn same_view(&self, other: &Self) -> bool {
        self.id == other.id && self.run == other.run && self.partition == other.partition
    }
}

type Binds<V, K, P> = dyn Fn(&PoolEntry<V, K, P>, &K, &P) -> bool;

pub(super) trait PoolOps<V, P> {
    fn create(&mut self) -> V;
    fn apply(&mut self, view: &V, placement: &P, previous: Option<&P>);
    fn is_placed(&mut self, _view: &V, _placement: &P) -> bool {
        true
    }
    fn show(&mut self, view: &V);
    fn hide(&mut self, view: &V);
    fn discard(&mut self, view: V);
}

struct PoolEntry<V, K, P> {
    view: V,
    key: Option<K>,
    applied: Option<P>,
    shown: bool,
    idle_syncs: u32,
}

pub(super) struct Pool<V, K, P> {
    entries: Vec<PoolEntry<V, K, P>>,
}

impl<V, K, P> Default for Pool<V, K, P> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<V: Clone, K: PoolKey, P: Clone + PartialEq> Pool<V, K, P> {
    fn bind(&self, wanted: &[(K, P)]) -> (Vec<Option<usize>>, Vec<bool>) {
        let mut used = vec![false; self.entries.len()];
        let mut slots = vec![None; wanted.len()];
        let passes: [&Binds<V, K, P>; 6] = [
            &|entry, key, _| entry.shown && entry.key.as_ref() == Some(key),
            &|entry, key, _| entry.shown && entry.key.is_some_and(|own| own.same_view(key)),
            &|entry, key, _| entry.key.as_ref() == Some(key),
            &|entry, _, placement| entry.applied.as_ref() == Some(placement),
            &|entry, _, _| entry.shown,
            &|_, _, _| true,
        ];
        for binds in passes {
            for (slot, (key, placement)) in slots.iter_mut().zip(wanted) {
                if slot.is_some() {
                    continue;
                }
                let found = (0..self.entries.len())
                    .find(|&index| !used[index] && binds(&self.entries[index], key, placement));
                if let Some(index) = found {
                    used[index] = true;
                    *slot = Some(index);
                }
            }
        }
        (slots, used)
    }

    #[cfg(test)]
    pub(super) fn changes_shown(&self, wanted: &[(K, P)]) -> bool {
        let (slots, used) = self.bind(wanted);
        slots
            .iter()
            .any(|slot| slot.is_none_or(|index| !self.entries[index].shown))
            || self
                .entries
                .iter()
                .zip(&used)
                .any(|(entry, used)| entry.shown && !used)
    }

    pub(super) fn changes_where(&self, wanted: &[(K, P)], moved: impl Fn(&P, &P) -> bool) -> bool {
        let (slots, used) = self.bind(wanted);
        slots.iter().zip(wanted).any(|(slot, (_, placement))| {
            slot.is_none_or(|index| {
                let entry = &self.entries[index];
                !entry.shown
                    || entry
                        .applied
                        .as_ref()
                        .is_none_or(|previous| moved(previous, placement))
            })
        }) || self
            .entries
            .iter()
            .zip(&used)
            .any(|(entry, used)| entry.shown && !used)
    }

    pub(super) fn sync(&mut self, wanted: &[(K, P)], ops: &mut impl PoolOps<V, P>) -> Vec<V> {
        let (mut slots, mut used) = self.bind(wanted);
        for slot in &mut slots {
            if slot.is_none() {
                self.entries.push(PoolEntry {
                    view: ops.create(),
                    key: None,
                    applied: None,
                    shown: false,
                    idle_syncs: 0,
                });
                used.push(true);
                *slot = Some(self.entries.len() - 1);
            }
        }
        for (entry, used) in self.entries.iter_mut().zip(&used) {
            if *used {
                continue;
            }
            if entry.shown {
                entry.shown = false;
                entry.idle_syncs = 0;
                ops.hide(&entry.view);
            } else {
                entry.idle_syncs = entry.idle_syncs.saturating_add(1);
            }
        }
        let mut views = Vec::with_capacity(wanted.len());
        for ((key, placement), index) in wanted.iter().zip(slots.into_iter().flatten()) {
            let entry = &mut self.entries[index];
            if entry.applied.as_ref() == Some(placement) && !ops.is_placed(&entry.view, placement) {
                entry.applied = None;
            }
            if entry.applied.as_ref() != Some(placement) {
                ops.apply(&entry.view, placement, entry.applied.as_ref());
                entry.applied = Some(placement.clone());
            }
            if !entry.shown {
                ops.show(&entry.view);
                entry.shown = true;
            }
            entry.key = Some(*key);
            entry.idle_syncs = 0;
            views.push(entry.view.clone());
        }
        let mut spares = 0;
        let mut index = 0;
        while index < self.entries.len() {
            let entry = &self.entries[index];
            if !entry.shown {
                if spares >= SPARE_VIEWS || entry.idle_syncs >= SPARE_IDLE_SYNCS {
                    ops.discard(self.entries.remove(index).view);
                    continue;
                }
                spares += 1;
            }
            index += 1;
        }
        views
    }

    pub(super) fn views(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|entry| &entry.view)
    }

    pub(super) fn is_idle(&self) -> bool {
        self.entries.iter().all(|entry| !entry.shown)
    }
}

fn is_finite(region: &LiquidGlassRegion) -> bool {
    let bounds = region.bounds;
    let mask = region.content_mask;
    let values_finite = [
        bounds.origin.x,
        bounds.origin.y,
        bounds.size.width,
        bounds.size.height,
        mask.origin.x,
        mask.origin.y,
        mask.size.width,
        mask.size.height,
        region.corner_radius,
    ]
    .iter()
    .all(|value| value.0.is_finite());
    if !values_finite
        || bounds.size.width.0 <= 0.
        || bounds.size.height.0 <= 0.
        || region.corner_radius.0 < 0.
    {
        return false;
    }
    let visible = region.visible_bounds();
    visible.origin.x.0.is_finite()
        && visible.origin.y.0.is_finite()
        && visible.size.width.0.is_finite()
        && visible.size.height.0.is_finite()
        && visible.size.width.0 > 0.
        && visible.size.height.0 > 0.
}

fn native_alpha(region: &LiquidGlassRegion) -> f32 {
    if region.alpha.is_finite() {
        region.alpha.clamp(0., 1.)
    } else {
        1.
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GroupPlacement {
    pub(super) clip: [f64; 4],
    pub(super) bounds: [f64; 4],
    pub(super) alpha: f64,
}

#[derive(Clone)]
pub(super) struct GroupView {
    pub(super) clip: Retained<NSView>,
    pub(super) container: Retained<NSView>,
    pub(super) slot: Retained<NSView>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct GlassPlacement {
    pub(super) frame: [f64; 4],
    pub(super) clip: Option<[f64; 4]>,
    pub(super) corner_radius: f64,
    pub(super) tint: Option<Rgba>,
    pub(super) style: LiquidGlassStyle,
    pub(super) group: Option<GroupKey>,
    pub(super) appearance: Option<BackdropAppearance>,
    pub(super) alpha: f64,
    pub(super) holes: Vec<[f64; 4]>,
    pub(super) backing: Option<GlassBacking>,
    pub(super) triangle: Option<[[f64; 2]; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlassBacking {
    pub(super) color: Rgba,
    pub(super) frame: [f64; 4],
}

fn host_frame(
    region: &LiquidGlassRegion,
    scale_factor: f64,
    [gpui_x, gpui_y, _, gpui_height]: [f64; 4],
) -> [f64; 4] {
    let points = |value: ScaledPixels| f64::from(value) / scale_factor;
    let bounds = region.bounds;
    let (x, top) = (points(bounds.origin.x), points(bounds.origin.y));
    let (width, height) = (points(bounds.size.width), points(bounds.size.height));
    let y = gpui_y + gpui_height - top - height;
    [gpui_x + x, y, width, height]
}

fn union_rect(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let min_x = a[0].min(b[0]);
    let min_y = a[1].min(b[1]);
    let max_x = (a[0] + a[2]).max(b[0] + b[2]);
    let max_y = (a[1] + a[3]).max(b[1] + b[3]);
    [
        min_x,
        min_y,
        (max_x - min_x).max(0.),
        (max_y - min_y).max(0.),
    ]
}

impl GlassPlacement {
    fn new(
        region: &LiquidGlassRegion,
        scale_factor: f64,
        gpui_frame: [f64; 4],
        group: Option<GroupKey>,
        group_origin: [f64; 2],
        appearance: Option<BackdropAppearance>,
    ) -> Self {
        let points = |value: ScaledPixels| f64::from(value) / scale_factor;
        let [gpui_x, gpui_y, _, gpui_height] = gpui_frame;
        let bounds = region.bounds;
        let (x, top) = (points(bounds.origin.x), points(bounds.origin.y));
        let (width, height) = (points(bounds.size.width), points(bounds.size.height));
        let y = gpui_y + gpui_height - top - height;
        let frame = match group {
            Some(_) => [
                gpui_x + x - group_origin[0],
                y - group_origin[1],
                width,
                height,
            ],
            None => [gpui_x + x, y, width, height],
        };
        let clip = (group.is_none() && region.is_clipped()).then(|| {
            let visible = region.visible_bounds();
            let visible_height = points(visible.size.height);
            [
                points(visible.origin.x) - x,
                top + height - points(visible.origin.y) - visible_height,
                points(visible.size.width),
                visible_height,
            ]
        });
        Self {
            frame,
            clip,
            corner_radius: points(region.corner_radius),
            tint: region.tint,
            style: region.style,
            group,
            appearance,
            alpha: match group {
                Some(_) => 1.,
                None => f64::from(native_alpha(region)),
            },
            holes: Vec::new(),
            backing: None,
            triangle: region.triangle.map(|corners| {
                corners.map(|[x, y]| [width * f64::from(x), height * (1. - f64::from(y))])
            }),
        }
    }

    fn cut(&mut self, holes: impl IntoIterator<Item = [f64; 4]>) {
        self.holes = holes_within(self.shown(), holes);
    }

    fn shown(&self) -> [f64; 4] {
        let [_, _, width, height] = self.frame;
        match self.clip {
            Some([x, y, w, h]) => [x, y, x + w, y + h],
            None => [0., 0., width, height],
        }
    }

    fn shown_pieces(&self) -> Vec<[f64; 4]> {
        pieces_around(self.shown(), self.holes.iter().copied())
    }
}

pub(super) fn holes_within(
    [left, bottom, right, top]: [f64; 4],
    holes: impl IntoIterator<Item = [f64; 4]>,
) -> Vec<[f64; 4]> {
    holes
        .into_iter()
        .map(|[x, y, w, h]| {
            [
                x.max(left),
                y.max(bottom),
                (x + w).min(right),
                (y + h).min(top),
            ]
        })
        .filter(|[x0, y0, x1, y1]| x0 < x1 && y0 < y1)
        .map(|[x0, y0, x1, y1]| [x0, y0, x1 - x0, y1 - y0])
        .collect()
}

pub(super) fn pieces_around(
    shown: [f64; 4],
    holes: impl IntoIterator<Item = [f64; 4]>,
) -> Vec<[f64; 4]> {
    let mut pieces = vec![shown];
    for [x, y, w, h] in holes {
        let [hx0, hy0, hx1, hy1] = [x, y, x + w, y + h];
        pieces = pieces
            .into_iter()
            .flat_map(|[x0, y0, x1, y1]| {
                if hx1 <= x0 || x1 <= hx0 || hy1 <= y0 || y1 <= hy0 {
                    return vec![[x0, y0, x1, y1]];
                }
                let (mid0, mid1) = (y0.max(hy0), y1.min(hy1));
                [
                    [x0, y0, x1, hy0],
                    [x0, hy1, x1, y1],
                    [x0, mid0, hx0, mid1],
                    [hx1, mid0, x1, mid1],
                ]
                .into_iter()
                .filter(|[a, b, c, d]| a < c && b < d)
                .collect()
            })
            .collect();
    }
    pieces
}

pub(super) fn pieces_path(pieces: &[[f64; 4]]) -> impl std::ops::Deref<Target = CGMutablePath> {
    let path = CGMutablePath::new();
    for &[x0, y0, x1, y1] in pieces {
        unsafe {
            CGMutablePath::add_rect(Some(&path), ptr::null(), rect([x0, y0, x1 - x0, y1 - y0]));
        }
    }
    path
}

#[derive(Default, Debug, PartialEq)]
pub(super) struct GlassLayout {
    regions: Vec<(u64, DrawOrder, GlassPlacement)>,
    groups: Vec<(GroupKey, DrawOrder, [f64; 4])>,
}

type AlphaGroup = (u64, u32, [f64; 4]);

fn clip_frame(
    content_mask: Bounds<ScaledPixels>,
    scale_factor: f64,
    [gpui_x, gpui_y, _, gpui_height]: [f64; 4],
) -> [f64; 4] {
    let points = |value: ScaledPixels| f64::from(value) / scale_factor;
    let height = points(content_mask.size.height);
    [
        gpui_x + points(content_mask.origin.x),
        gpui_y + gpui_height - points(content_mask.origin.y) - height,
        points(content_mask.size.width),
        height,
    ]
}

#[derive(Default)]
struct GroupRuns(Vec<(AlphaGroup, u32, u32, Vec<Bounds<ScaledPixels>>)>);

impl GroupRuns {
    fn close_under(&mut self, bounds: &Bounds<ScaledPixels>, group: Option<AlphaGroup>) {
        for (id, run, _, members) in &mut self.0 {
            if Some(*id) != group && members.iter().any(|member| member.intersects(bounds)) {
                members.clear();
                *run += 1;
            }
        }
    }

    fn join(&mut self, group: AlphaGroup, bounds: Bounds<ScaledPixels>) -> GroupKey {
        let (id, alpha, clip) = group;
        let (run, partition) = match self.0.iter_mut().find(|(joined, ..)| *joined == group) {
            Some((_, run, partition, members)) => {
                members.push(bounds);
                (*run, *partition)
            }
            None => {
                let partition = self
                    .0
                    .iter()
                    .filter(|((other_id, other_alpha, _), ..)| {
                        *other_id == id && *other_alpha == alpha
                    })
                    .count() as u32;
                self.0.push((group, 0, partition, vec![bounds]));
                (0, partition)
            }
        };
        GroupKey {
            id,
            alpha,
            clip,
            run,
            partition,
        }
    }
}

impl GlassLayout {
    pub(super) fn new(
        regions: &[LiquidGlassRegion],
        occluders: impl IntoIterator<Item = (DrawOrder, Bounds<ScaledPixels>)>,
        scale_factor: f64,
        gpui_frame: [f64; 4],
        appearance: Option<BackdropAppearance>,
    ) -> Self {
        Self::with_groups(
            regions,
            occluders,
            scale_factor,
            gpui_frame,
            appearance,
            group_class().is_some(),
        )
    }

    pub(super) fn with_groups(
        regions: &[LiquidGlassRegion],
        occluders: impl IntoIterator<Item = (DrawOrder, Bounds<ScaledPixels>)>,
        scale_factor: f64,
        gpui_frame: [f64; 4],
        appearance: Option<BackdropAppearance>,
        groups_available: bool,
    ) -> Self {
        let mut layout = Self::default();
        if !scale_factor.is_finite()
            || scale_factor <= 0.
            || !gpui_frame.iter().all(|value| value.is_finite())
        {
            return layout;
        }
        let mut runs = GroupRuns::default();
        let mut occluders = occluders.into_iter().peekable();
        let mut assigned = Vec::new();
        for region in regions.iter().filter(|region| is_finite(region)) {
            while let Some((_, bounds)) = occluders.next_if(|(order, _)| *order < region.order) {
                runs.close_under(&bounds, None);
            }
            let visible = region.visible_bounds();
            let group = region
                .group_id
                .filter(|_| groups_available && region.triangle.is_none())
                .map(|group| {
                    (
                        group,
                        native_alpha(region).to_bits(),
                        clip_frame(region.content_mask, scale_factor, gpui_frame),
                    )
                });
            runs.close_under(&visible, group);
            let group = group.map(|group| runs.join(group, visible));
            if let Some(group) = group {
                let member_frame = host_frame(region, scale_factor, gpui_frame);
                match layout.groups.iter_mut().find(|(key, ..)| *key == group) {
                    Some((_, order, bounds)) => {
                        *order = (*order).max(region.order);
                        *bounds = union_rect(*bounds, member_frame);
                    }
                    None => layout.groups.push((group, region.order, member_frame)),
                }
            }
            assigned.push((region, group));
        }
        for (region, group) in assigned {
            let group_origin = group
                .and_then(|key| layout.group_origin(key))
                .unwrap_or([0., 0.]);
            layout.regions.push((
                region.id,
                region.order,
                GlassPlacement::new(
                    region,
                    scale_factor,
                    gpui_frame,
                    group,
                    group_origin,
                    appearance,
                ),
            ));
        }
        layout
    }

    fn group_origin(&self, key: GroupKey) -> Option<[f64; 2]> {
        self.groups
            .iter()
            .find(|(group, ..)| *group == key)
            .map(|(_, _, bounds)| [bounds[0], bounds[1]])
    }

    pub(super) fn is_empty(&self) -> bool {
        self.regions.is_empty()
    }

    pub(super) fn with_holes(
        mut self,
        holes: &[(DrawOrder, Bounds<ScaledPixels>)],
        scale_factor: f64,
        [gpui_x, gpui_y, _, gpui_height]: [f64; 4],
    ) -> Self {
        if holes.is_empty() {
            return self;
        }
        let points = |value: ScaledPixels| f64::from(value) / scale_factor;
        let groups = &self.groups;
        for (_, order, placement) in &mut self.regions {
            let [frame_x, frame_y, _, _] = placement.frame;
            let [origin_x, origin_y] = placement
                .group
                .and_then(|key| {
                    groups
                        .iter()
                        .find(|(group, ..)| *group == key)
                        .map(|(_, _, bounds)| [bounds[0], bounds[1]])
                })
                .unwrap_or([0., 0.]);
            let local = holes
                .iter()
                .filter(|(at, _)| at == order)
                .map(|(_, hole)| {
                    let height = points(hole.size.height);
                    [
                        gpui_x + points(hole.origin.x) - origin_x - frame_x,
                        gpui_y + gpui_height - points(hole.origin.y) - height - origin_y - frame_y,
                        points(hole.size.width),
                        height,
                    ]
                })
                .collect::<Vec<_>>();
            if !local.is_empty() {
                placement.cut(local);
            }
        }
        self
    }

    pub(super) fn with_backings(
        mut self,
        backings: &[(u64, Rgba, Bounds<ScaledPixels>)],
        scale_factor: f64,
        [gpui_x, gpui_y, _, gpui_height]: [f64; 4],
    ) -> Self {
        let points = |value: ScaledPixels| f64::from(value) / scale_factor;
        let groups = &self.groups;
        for (id, _, placement) in &mut self.regions {
            placement.backing =
                backings
                    .iter()
                    .find(|(backed, ..)| backed == id)
                    .and_then(|(_, color, under)| {
                        let [frame_x, frame_y, width, height] = placement.frame;
                        let [origin_x, origin_y] = placement
                            .group
                            .and_then(|key| {
                                groups
                                    .iter()
                                    .find(|(group, ..)| *group == key)
                                    .map(|(_, _, bounds)| [bounds[0], bounds[1]])
                            })
                            .unwrap_or([0., 0.]);
                        let under_height = points(under.size.height);
                        let left = gpui_x + points(under.origin.x) - origin_x - frame_x;
                        let bottom = gpui_y + gpui_height
                            - points(under.origin.y)
                            - under_height
                            - origin_y
                            - frame_y;
                        let right = left + points(under.size.width);
                        let top = bottom + under_height;
                        let x = left.max(-BACKING_MARGIN);
                        let y = bottom.max(-BACKING_MARGIN);
                        let frame = [
                            x,
                            y,
                            right.min(width + BACKING_MARGIN) - x,
                            top.min(height + BACKING_MARGIN) - y,
                        ];
                        (frame[2] > 0. && frame[3] > 0.).then_some(GlassBacking {
                            color: *color,
                            frame,
                        })
                    });
        }
        self
    }

    fn group_frames(&self) -> Vec<(GroupKey, GroupPlacement)> {
        self.groups
            .iter()
            .map(|(group, _, bounds)| {
                (
                    *group,
                    GroupPlacement {
                        clip: group.clip,
                        bounds: *bounds,
                        alpha: f64::from(f32::from_bits(group.alpha)),
                    },
                )
            })
            .collect()
    }

    fn wanted_views(&self) -> Vec<(u64, GlassPlacement)> {
        self.regions
            .iter()
            .map(|(id, _, placement)| (*id, placement.clone()))
            .collect()
    }

    pub(super) fn units<V: Clone>(&self, views: &[V], containers: &[V]) -> Vec<(DrawOrder, V)> {
        let mut units = self
            .regions
            .iter()
            .zip(views)
            .filter(|((_, _, placement), _)| placement.group.is_none())
            .map(|((_, order, _), view)| (*order, view.clone()))
            .chain(
                self.groups
                    .iter()
                    .zip(containers)
                    .map(|((_, order, _), container)| (*order, container.clone())),
            )
            .collect::<Vec<_>>();
        units.sort_by_key(|(order, _)| *order);
        units
    }

    pub(super) fn order_entries(&self) -> Vec<(DrawOrder, u64, u32, u32, u32, [f64; 4])> {
        let mut entries = self
            .regions
            .iter()
            .filter(|(_, _, placement)| placement.group.is_none())
            .map(|(id, order, placement)| {
                let [x0, y0, x1, y1] = placement.shown();
                let visible = [
                    placement.frame[0] + x0,
                    placement.frame[1] + y0,
                    (x1 - x0).max(0.),
                    (y1 - y0).max(0.),
                ];
                (*order, *id, 0, 0, 0, visible)
            })
            .chain(self.groups.iter().map(|(key, order, bounds)| {
                let left = key.clip[0].max(bounds[0]);
                let bottom = key.clip[1].max(bounds[1]);
                let right = (key.clip[0] + key.clip[2]).min(bounds[0] + bounds[2]);
                let top = (key.clip[1] + key.clip[3]).min(bounds[1] + bounds[3]);
                let visible = [left, bottom, (right - left).max(0.), (top - bottom).max(0.)];
                (
                    *order,
                    key.id,
                    key.alpha,
                    key.run.wrapping_add(1),
                    key.partition,
                    visible,
                )
            }))
            .collect::<Vec<_>>();
        entries.sort_by_key(|(order, ..)| *order);
        entries
    }
}

fn rects_overlap(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn group_member_orders(layout: &GlassLayout) -> Vec<(GroupKey, Vec<(u64, [f64; 4])>)> {
    layout
        .groups
        .iter()
        .map(|(group, ..)| {
            let members = layout
                .regions
                .iter()
                .filter(|(_, _, placement)| placement.group == Some(*group))
                .map(|(id, _, placement)| (*id, placement.frame))
                .collect();
            (*group, members)
        })
        .collect()
}

fn member_restacks_overlap(previous: &[(u64, [f64; 4])], next: &[(u64, [f64; 4])]) -> bool {
    for (i, (id_a, frame_a)) in next.iter().enumerate() {
        let Some(prev_a) = previous.iter().position(|(id, _)| id == id_a) else {
            continue;
        };
        for (id_b, frame_b) in &next[i + 1..] {
            let Some(prev_b) = previous.iter().position(|(id, _)| id == id_b) else {
                continue;
            };
            if prev_a > prev_b && rects_overlap(*frame_a, *frame_b) {
                return true;
            }
        }
    }
    false
}

#[derive(Default)]
pub(super) struct GlassHost {
    views: Pool<Retained<NSView>, u64, GlassPlacement>,
    groups: Pool<GroupView, GroupKey, GroupPlacement>,
    slot_members: Vec<(*const NSView, Vec<*const NSView>)>,
    group_orders: Vec<(GroupKey, Vec<(u64, [f64; 4])>)>,
}

impl GlassHost {
    pub(super) fn changes_shown(&self, layout: &GlassLayout) -> bool {
        self.groups
            .changes_where(&layout.group_frames(), |prev, next| {
                prev.clip != next.clip || prev.bounds != next.bounds
            })
            || self
                .views
                .changes_where(&layout.wanted_views(), |prev, next| {
                    prev.frame != next.frame
                        || prev.clip != next.clip
                        || prev.holes != next.holes
                        || prev.group != next.group
                        || prev.triangle != next.triangle
                })
            || group_member_orders(layout).iter().any(|(group, members)| {
                self.group_orders
                    .iter()
                    .find(|(key, _)| key == group)
                    .is_some_and(|(_, prev)| member_restacks_overlap(prev, members))
            })
    }

    pub(super) fn sync(
        &mut self,
        layout: &GlassLayout,
        host: &NSView,
        gpui_view: &NSView,
    ) -> Vec<(DrawOrder, Retained<NSView>)> {
        let group_frames = layout.group_frames();
        let mut group_ops = GroupOps {
            host,
            gpui_view,
            changed: Vec::new(),
        };
        let containers = self.groups.sync(&group_frames, &mut group_ops);
        let slots = layout
            .groups
            .iter()
            .zip(&containers)
            .map(|((group, ..), view)| (*group, view.slot.clone()))
            .collect::<Vec<_>>();
        let wanted = layout.wanted_views();
        let mut glass_ops = GlassOps {
            host,
            gpui_view,
            slots: &slots,
            changed_standalone: Vec::new(),
            changed_groups: Vec::new(),
            dirty_slots: Vec::new(),
            shown_views: Vec::new(),
        };
        let views = self.views.sync(&wanted, &mut glass_ops);
        let slot_members = slots
            .iter()
            .map(|(group, slot)| {
                let members = layout
                    .regions
                    .iter()
                    .zip(&views)
                    .filter(|((_, _, placement), _)| placement.group == Some(*group))
                    .map(|(_, view)| Retained::as_ptr(view))
                    .collect::<Vec<_>>();
                (Retained::as_ptr(slot), members)
            })
            .collect::<Vec<_>>();
        let mut membership_changed_groups = Vec::new();
        for ((slot_ptr, members), container) in slot_members.iter().zip(&containers) {
            let previous = self
                .slot_members
                .iter()
                .find(|(ptr, _)| ptr == slot_ptr)
                .map(|(_, prev)| prev);
            if previous != Some(members) {
                order_slot(&container.slot, members);
                membership_changed_groups.push(container.clone());
            }
        }
        self.slot_members = slot_members;
        self.group_orders = group_member_orders(layout);
        let mut dirty_groups = group_ops.changed;
        dirty_groups.extend(membership_changed_groups);
        for group_key in &glass_ops.changed_groups {
            if let Some((_, container)) = layout
                .groups
                .iter()
                .zip(&containers)
                .find(|((key, ..), _)| key == group_key)
            {
                dirty_groups.push(container.clone());
            }
        }
        for slot_ptr in &glass_ops.dirty_slots {
            if let Some(container) = containers
                .iter()
                .find(|container| Retained::as_ptr(&container.slot) == *slot_ptr)
            {
                dirty_groups.push(container.clone());
            }
        }
        let mut dirty_standalone = glass_ops.changed_standalone;
        for shown in glass_ops.shown_views {
            if let Some((_, container)) = slots
                .iter()
                .zip(&containers)
                .find(|((_, slot), _)| is_subview(slot, &shown))
            {
                dirty_groups.push(container.clone());
            } else {
                dirty_standalone.push(shown);
            }
        }
        let mut seen_groups: Vec<*const NSView> = Vec::new();
        for group in &dirty_groups {
            let ptr = Retained::as_ptr(&group.clip);
            if !seen_groups.contains(&ptr) {
                seen_groups.push(ptr);
                layout_group(group);
            }
        }
        let mut seen_standalone: Vec<*const NSView> = Vec::new();
        for view in &dirty_standalone {
            let ptr = Retained::as_ptr(view);
            if !seen_standalone.contains(&ptr) {
                seen_standalone.push(ptr);
                layout_view(view);
            }
        }
        let clip_views = containers
            .iter()
            .map(|group| group.clip.clone())
            .collect::<Vec<_>>();
        layout.units(&views, &clip_views)
    }

    pub(super) fn is_idle(&self) -> bool {
        self.views.is_idle() && self.groups.is_idle()
    }

    pub(super) fn owned_views(&self) -> impl Iterator<Item = &Retained<NSView>> {
        self.groups
            .views()
            .map(|group| &group.clip)
            .chain(self.views.views())
    }

    pub(super) fn remove(self) {
        for view in self.owned_views() {
            view.removeFromSuperview();
        }
    }
}

fn layout_layer(view: &NSView) {
    if let Some(layer) = layer_of(view) {
        unsafe {
            let _: () = msg_send![&*layer, layoutIfNeeded];
        }
    }
}

fn layout_view(view: &NSView) {
    if crate::main_thread_marker().is_none() || view.window().is_none() {
        return;
    }
    view.layoutSubtreeIfNeeded();
    layout_layer(view);
}

fn layout_group(group: &GroupView) {
    if crate::main_thread_marker().is_none() || group.clip.window().is_none() {
        return;
    }
    group.clip.layoutSubtreeIfNeeded();
    layout_layer(&group.container);
    layout_layer(&group.clip);
}

fn is_subview(parent: &NSView, view: &NSView) -> bool {
    unsafe { view.superview() }.is_some_and(|superview| ptr::eq(&*superview, parent))
}

fn is_below(host: &NSView, view: &NSView, gpui_view: &NSView) -> bool {
    if !is_subview(host, view) || !is_subview(host, gpui_view) {
        return false;
    }
    for subview in host.subviews().iter() {
        if ptr::eq(&*subview, view) {
            return true;
        }
        if ptr::eq(&*subview, gpui_view) {
            return false;
        }
    }
    false
}

fn order_slot(slot: &NSView, members: &[*const NSView]) -> bool {
    let current = slot
        .subviews()
        .iter()
        .map(|view| Retained::as_ptr(&view))
        .collect::<Vec<_>>();
    let in_order = current
        .iter()
        .filter(|view| members.contains(view))
        .eq(members.iter());
    if in_order {
        return false;
    }
    let mut ranking = (members, current);
    unsafe {
        slot.sortSubviewsUsingFunction_context(compare_slot_order, (&raw mut ranking).cast());
    }
    true
}

unsafe extern "C-unwind" fn compare_slot_order(
    first: NonNull<NSView>,
    second: NonNull<NSView>,
    ranking: *mut c_void,
) -> NSComparisonResult {
    let (members, current) = unsafe { &*ranking.cast::<(&[*const NSView], Vec<*const NSView>)>() };
    let rank = |view: NonNull<NSView>| {
        let view = view.as_ptr().cast_const();
        match members.iter().position(|member| *member == view) {
            Some(index) => (1, index),
            None => (
                0,
                current
                    .iter()
                    .position(|current| *current == view)
                    .unwrap_or_default(),
            ),
        }
    };
    match rank(first).cmp(&rank(second)) {
        Ordering::Less => NSComparisonResult::Ascending,
        Ordering::Equal => NSComparisonResult::Same,
        Ordering::Greater => NSComparisonResult::Descending,
    }
}

struct GlassOps<'a> {
    host: &'a NSView,
    gpui_view: &'a NSView,
    slots: &'a [(GroupKey, Retained<NSView>)],
    changed_standalone: Vec<Retained<NSView>>,
    changed_groups: Vec<GroupKey>,
    dirty_slots: Vec<*const NSView>,
    shown_views: Vec<Retained<NSView>>,
}

impl<'a> GlassOps<'a> {
    fn slot(&self, placement: &GlassPlacement) -> Option<&'a NSView> {
        let group = placement.group?;
        self.slots
            .iter()
            .find(|(id, _)| *id == group)
            .map(|(_, slot)| &**slot)
    }

    fn mark_dirty(&mut self, view: &Retained<NSView>, group: Option<GroupKey>) {
        match group {
            Some(group) => self.changed_groups.push(group),
            None => self.changed_standalone.push(view.clone()),
        }
    }
}

impl PoolOps<Retained<NSView>, GlassPlacement> for GlassOps<'_> {
    fn create(&mut self) -> Retained<NSView> {
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let view: Retained<NSView> =
            unsafe { msg_send![msg_send![glass_class(), alloc], initWithFrame: frame] };
        view.setWantsLayer(true);
        view.setHidden(true);
        if let Some(vibrancy) = view.downcast_ref::<NSVisualEffectView>() {
            vibrancy.setMaterial(NSVisualEffectMaterial::Sidebar);
            vibrancy.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
            vibrancy.setState(NSVisualEffectState::FollowsWindowActiveState);
        }
        view
    }

    fn is_placed(&mut self, view: &Retained<NSView>, placement: &GlassPlacement) -> bool {
        match self.slot(placement) {
            Some(slot) => is_subview(slot, view),
            None => is_subview(self.host, view),
        }
    }

    fn apply(
        &mut self,
        view: &Retained<NSView>,
        placement: &GlassPlacement,
        previous: Option<&GlassPlacement>,
    ) {
        let mut mutated = false;
        let slot = self.slot(placement);
        let placed = match slot {
            Some(slot) => is_subview(slot, view),
            None => is_below(self.host, view, self.gpui_view),
        };
        if !placed {
            note("add");
            mutated = true;
            if let Some(old_superview) = unsafe { view.superview() } {
                self.dirty_slots.push(Retained::as_ptr(&old_superview));
            }
            match slot {
                Some(slot) => {
                    self.dirty_slots.push(slot as *const NSView);
                    slot.addSubview(view);
                }
                None => self.host.addSubview_positioned_relativeTo(
                    view,
                    NSWindowOrderingMode::Below,
                    Some(self.gpui_view),
                ),
            }
        }
        let size_changed =
            previous.is_none_or(|previous| previous.frame[2..4] != placement.frame[2..4]);
        if previous.is_none_or(|previous| previous.frame != placement.frame) {
            note("frame");
            let target = rect(placement.frame);
            if view.frame() != target {
                mutated = true;
                view.setFrame(target);
            }
        }
        if previous.is_none_or(|previous| previous.appearance != placement.appearance) {
            note("appearance");
            mutated = true;
            view.setAppearance(appearance(placement.appearance).as_deref());
        }
        if previous.is_none_or(|previous| {
            previous.clip != placement.clip
                || previous.holes != placement.holes
                || previous.triangle != placement.triangle
                || ((placement.clip.is_some()
                    || !placement.holes.is_empty()
                    || placement.triangle.is_some())
                    && size_changed)
        }) {
            note("clip");
            mutated = true;
            set_clip(view, placement);
        }
        if previous.is_none_or(|previous| previous.alpha != placement.alpha) {
            note("alpha");
            mutated = true;
            view.setAlphaValue(placement.alpha);
        }
        if previous.is_none_or(|previous| {
            previous.corner_radius != placement.corner_radius
                || previous.tint != placement.tint
                || previous.style != placement.style
                || (view.downcast_ref::<NSVisualEffectView>().is_some() && size_changed)
        }) {
            note("style");
            mutated = true;
            style_glass(view, placement);
        }
        if previous.is_none_or(|previous| {
            previous.backing != placement.backing
                || previous.corner_radius != placement.corner_radius
                || (placement.backing.is_some() && size_changed)
        }) {
            note("backing");
            mutated = true;
            back_glass(view, placement);
        }
        if mutated {
            self.mark_dirty(view, placement.group);
        }
    }

    fn show(&mut self, view: &Retained<NSView>) {
        note("show");
        view.setHidden(false);
        self.shown_views.push(view.clone());
    }

    fn hide(&mut self, view: &Retained<NSView>) {
        note("hide");
        if let Some(old_superview) = unsafe { view.superview() } {
            self.dirty_slots.push(Retained::as_ptr(&old_superview));
        }
        view.setHidden(true);
    }

    fn discard(&mut self, view: Retained<NSView>) {
        if let Some(old_superview) = unsafe { view.superview() } {
            self.dirty_slots.push(Retained::as_ptr(&old_superview));
        }
        view.removeFromSuperview();
    }
}

struct GroupOps<'a> {
    host: &'a NSView,
    gpui_view: &'a NSView,
    changed: Vec<GroupView>,
}

impl PoolOps<GroupView, GroupPlacement> for GroupOps<'_> {
    fn create(&mut self) -> GroupView {
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
        let class = group_class().unwrap_or(slot_class());
        unsafe {
            let clip: Retained<NSView> =
                msg_send![msg_send![group_clip_class(), alloc], initWithFrame: frame];
            clip.setWantsLayer(true);
            let _: () = msg_send![&*clip, setClipsToBounds: true];
            clip.setHidden(true);
            let container: Retained<NSView> =
                msg_send![msg_send![class, alloc], initWithFrame: frame];
            let slot: Retained<NSView> =
                msg_send![msg_send![slot_class(), alloc], initWithFrame: frame];
            if group_class().is_some() {
                let _: () = msg_send![&*container, setContentView: &*slot];
            } else {
                container.addSubview(&slot);
            }
            container.setWantsLayer(true);
            clip.addSubview(&container);
            GroupView {
                clip,
                container,
                slot,
            }
        }
    }

    fn is_placed(&mut self, group: &GroupView, _placement: &GroupPlacement) -> bool {
        is_below(self.host, &group.clip, self.gpui_view)
    }

    fn apply(
        &mut self,
        group: &GroupView,
        placement: &GroupPlacement,
        previous: Option<&GroupPlacement>,
    ) {
        let mut mutated = false;
        if !is_below(self.host, &group.clip, self.gpui_view) {
            note("group add");
            mutated = true;
            self.host.addSubview_positioned_relativeTo(
                &group.clip,
                NSWindowOrderingMode::Below,
                Some(self.gpui_view),
            );
        }
        if previous.is_none_or(|previous| previous.clip != placement.clip) {
            note("group frame");
            let target = rect(placement.clip);
            if group.clip.frame() != target {
                mutated = true;
                group.clip.setFrame(target);
            }
        }
        let container_frame = [
            placement.bounds[0] - placement.clip[0],
            placement.bounds[1] - placement.clip[1],
            placement.bounds[2],
            placement.bounds[3],
        ];
        let previous_container_frame = previous.map(|previous| {
            [
                previous.bounds[0] - previous.clip[0],
                previous.bounds[1] - previous.clip[1],
                previous.bounds[2],
                previous.bounds[3],
            ]
        });
        if previous_container_frame != Some(container_frame) {
            note("group container");
            let target = rect(container_frame);
            if group.container.frame() != target {
                mutated = true;
                group.container.setFrame(target);
            }
            let translates: Bool =
                unsafe { msg_send![&*group.slot, translatesAutoresizingMaskIntoConstraints] };
            if translates.as_bool() {
                let bounds = group.container.bounds();
                if group.slot.frame() != bounds {
                    mutated = true;
                    group.slot.setFrame(bounds);
                }
            }
        }
        if previous.is_none_or(|previous| previous.bounds[2..4] != placement.bounds[2..4]) {
            mutated = true;
            group.slot.setFrame(group.container.bounds());
        }
        if previous.is_none_or(|previous| previous.alpha != placement.alpha) {
            note("group alpha");
            mutated = true;
            group.container.setAlphaValue(placement.alpha);
        }
        if mutated {
            self.changed.push(group.clone());
        }
    }

    fn show(&mut self, group: &GroupView) {
        note("group show");
        group.clip.setHidden(false);
        self.changed.push(group.clone());
    }

    fn hide(&mut self, group: &GroupView) {
        note("group hide");
        group.clip.setHidden(true);
    }

    fn discard(&mut self, group: GroupView) {
        group.clip.removeFromSuperview();
    }
}

#[cfg(test)]
thread_local! {
    static NATIVE_CALLS: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
fn note(call: &'static str) {
    NATIVE_CALLS.with_borrow_mut(|calls| calls.push(call));
}

#[cfg(not(test))]
fn note(_: &'static str) {}

fn rect([x, y, width, height]: [f64; 4]) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

pub(super) fn appearance(appearance: Option<BackdropAppearance>) -> Option<Retained<NSAppearance>> {
    let name = unsafe {
        match appearance? {
            BackdropAppearance::Light => NSAppearanceNameAqua,
            BackdropAppearance::Dark => NSAppearanceNameDarkAqua,
            BackdropAppearance::System => return None,
        }
    };
    NSAppearance::appearanceNamed(name)
}

pub(super) fn ns_color(color: Rgba, display_p3: bool) -> Retained<NSColor> {
    let channel = |value: f32| f64::from(value.clamp(0., 1.));
    let (red, green, blue, alpha) = (
        channel(color.r),
        channel(color.g),
        channel(color.b),
        channel(color.a),
    );
    if display_p3 {
        NSColor::colorWithDisplayP3Red_green_blue_alpha(red, green, blue, alpha)
    } else {
        NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, alpha)
    }
}

pub(super) unsafe fn set_layer_color(layer: &AnyObject, color: Option<&NSColor>) {
    unsafe {
        let cg_color: *const CGColor = match color {
            Some(color) => msg_send![color, CGColor],
            None => ptr::null(),
        };
        let _: () = msg_send![layer, setBackgroundColor: cg_color];
    }
}

pub(super) unsafe fn new_layer() -> Retained<AnyObject> {
    unsafe { msg_send![class!(CALayer), layer] }
}

fn layer_of(view: &NSView) -> Option<Retained<AnyObject>> {
    unsafe { msg_send![view, layer] }
}

fn clip_mask(placement: &GlassPlacement) -> Option<Retained<AnyObject>> {
    if !placement.holes.is_empty() {
        let [_, _, width, height] = placement.frame;
        let pieces = placement.shown_pieces();
        let path = pieces_path(&pieces);
        return Some(unsafe {
            let path: *const CGPath = &**path;
            let mask: Retained<AnyObject> = msg_send![class!(CAShapeLayer), layer];
            let _: () = msg_send![&*mask, setFrame: rect([0., 0., width, height])];
            let _: () = msg_send![&*mask, setPath: path];
            mask
        });
    }
    placement.clip.map(|clip| unsafe {
        let mask = new_layer();
        let _: () = msg_send![&*mask, setFrame: rect(clip)];
        set_layer_color(&mask, Some(&NSColor::blackColor()));
        mask
    })
}

fn triangle_mask(placement: &GlassPlacement, corners: [[f64; 2]; 3]) -> Retained<AnyObject> {
    let [_, _, width, height] = placement.frame;
    let [left, bottom, right, top] = placement.shown();
    unsafe {
        let container = new_layer();
        let _: () =
            msg_send![&*container, setFrame: rect([left, bottom, right - left, top - bottom])];
        let _: () = msg_send![&*container, setMasksToBounds: Bool::YES];
        let shape: Retained<AnyObject> = msg_send![class!(CAShapeLayer), layer];
        let _: () = msg_send![&*shape, setFrame: rect([-left, -bottom, width, height])];
        set_triangle_path(&shape, corners);
        if !placement.holes.is_empty() {
            let pieces = placement.shown_pieces();
            let path = pieces_path(&pieces);
            let path: *const CGPath = &**path;
            let cut: Retained<AnyObject> = msg_send![class!(CAShapeLayer), layer];
            let _: () = msg_send![&*cut, setFrame: rect([0., 0., width, height])];
            let _: () = msg_send![&*cut, setPath: path];
            let _: () = msg_send![&*shape, setMask: &*cut];
        }
        let _: () = msg_send![&*container, addSublayer: &*shape];
        container
    }
}

fn set_clip(view: &NSView, placement: &GlassPlacement) {
    let Some(layer) = layer_of(view) else {
        return;
    };
    let mask = match placement.triangle {
        Some(corners) => Some(triangle_mask(placement, corners)),
        None => clip_mask(placement),
    };
    unsafe {
        match mask {
            Some(mask) => {
                let _: () = msg_send![&*layer, setMask: &*mask];
            }
            None => {
                let _: () = msg_send![&*layer, setMask: ptr::null::<AnyObject>()];
            }
        }
    }
}

const TINT_LAYER: &str = "gpui.glass.tint";
const BACKING_LAYER: &str = "gpui.glass.backing";

fn named_sublayer(layer: &AnyObject, name: &str) -> Option<Retained<AnyObject>> {
    let name = NSString::from_str(name);
    let sublayers: Option<Retained<objc2_foundation::NSArray<AnyObject>>> =
        unsafe { msg_send![layer, sublayers] };
    sublayers.and_then(|sublayers| {
        sublayers.iter().find(|sublayer| {
            let sublayer_name: Option<Retained<NSString>> = unsafe { msg_send![&**sublayer, name] };
            sublayer_name.is_some_and(|sublayer_name| sublayer_name.isEqualToString(&name))
        })
    })
}

fn back_glass(view: &NSView, placement: &GlassPlacement) {
    if view.downcast_ref::<NSVisualEffectView>().is_some() {
        return;
    }
    let Some(layer) = layer_of(view) else {
        return;
    };
    let existing = named_sublayer(&layer, BACKING_LAYER);
    let Some(backing) = placement.backing else {
        if let Some(existing) = existing {
            let _: () = unsafe { msg_send![&*existing, removeFromSuperlayer] };
        }
        return;
    };
    let under = existing.unwrap_or_else(|| unsafe {
        let under = new_layer();
        let _: () = msg_send![&*under, setName: &*NSString::from_str(BACKING_LAYER)];
        let _: () = msg_send![&*layer, insertSublayer: &*under, atIndex: 0u32];
        under
    });
    let [x, y, width, height] = backing.frame;
    let [_, _, glass_width, glass_height] = placement.frame;
    let radius = (placement.corner_radius + BACKING_MARGIN)
        .min(width / 2.)
        .min(height / 2.)
        .max(0.);
    let whole = x <= -BACKING_MARGIN
        && y <= -BACKING_MARGIN
        && x + width >= glass_width + BACKING_MARGIN
        && y + height >= glass_height + BACKING_MARGIN;
    unsafe {
        let _: () = msg_send![&*under, setFrame: rect(backing.frame)];
        let _: () = msg_send![&*under, setCornerRadius: if whole { radius } else { 0. }];
        set_layer_color(&under, Some(&ns_color(backing.color, false)));
    }
}

fn style_glass(view: &NSView, placement: &GlassPlacement) {
    let responds =
        |selector: Sel| -> bool { unsafe { msg_send![view, respondsToSelector: selector] } };
    let tint = placement.tint.map(|tint| ns_color(tint, false));
    if view.downcast_ref::<NSVisualEffectView>().is_none() {
        unsafe {
            if responds(sel!(setCornerRadius:)) {
                let _: () = msg_send![view, setCornerRadius: placement.corner_radius];
            }
            if responds(sel!(setTintColor:)) {
                let _: () = msg_send![view, setTintColor: tint.as_deref()];
            }
            if responds(sel!(setStyle:)) {
                let style: isize = match placement.style {
                    LiquidGlassStyle::Regular => 0,
                    LiquidGlassStyle::Clear => 1,
                };
                let _: () = msg_send![view, setStyle: style];
            }
        }
        return;
    }
    let Some(layer) = layer_of(view) else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*layer, setCornerRadius: placement.corner_radius];
        let _: () = msg_send![&*layer, setCornerCurve: &*NSString::from_str("continuous")];
        let _: () = msg_send![&*layer, setMasksToBounds: Bool::new(placement.corner_radius > 0.)];
        let name = NSString::from_str(TINT_LAYER);
        let sublayers: Option<Retained<objc2_foundation::NSArray<AnyObject>>> =
            msg_send![&*layer, sublayers];
        let existing = sublayers.and_then(|sublayers| {
            sublayers.iter().find(|sublayer| {
                let sublayer_name: Option<Retained<NSString>> = msg_send![&**sublayer, name];
                sublayer_name.is_some_and(|sublayer_name| sublayer_name.isEqualToString(&name))
            })
        });
        let tint_layer = match existing {
            Some(existing) => existing,
            None => {
                let tint_layer = new_layer();
                let _: () = msg_send![&*tint_layer, setName: &*name];
                let _: () = msg_send![&*layer, addSublayer: &*tint_layer];
                tint_layer
            }
        };
        let [_, _, width, height] = placement.frame;
        let _: () = msg_send![&*tint_layer, setFrame: rect([0., 0., width, height])];
        set_layer_color(&tint_layer, tint.as_deref());
    }
}

pub(super) fn with_disabled_actions<R>(f: impl FnOnce() -> R) -> R {
    unsafe {
        let _: () = msg_send![class!(CATransaction), begin];
        let _: () = msg_send![class!(CATransaction), setDisableActions: Bool::YES];
    }
    let result = f();
    unsafe {
        let _: () = msg_send![class!(CATransaction), commit];
    }
    result
}

