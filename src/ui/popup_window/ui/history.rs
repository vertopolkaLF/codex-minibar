//! Quota snapshots on a continuous local timeline, with explicit reset markers.
use super::{
    components::{caption, caption_strong, card, nowrap, split_row},
    controls::QuietSegment,
    root::{PopupRoot, eid},
    tooltip::TipContent,
};
use crate::{
    providers::instances::ProviderId,
    providers::registry::ProviderKind,
    quota::history::{Cycle, is_default_series},
    settings::{PopupSurface, TimeFormat},
    ui::{
        gui::{fx, kit},
        popup_window::model::QuotaHistorySeries,
    },
};
use chrono::{DateTime, Datelike, Local};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Path, PathBuilder, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, point, px,
};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

fn format_date(local: DateTime<Local>) -> String {
    format!("{:02}.{:02}", local.day(), local.month())
}

fn date(at: i64) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|d| format_date(d.with_timezone(&Local)))
        .unwrap_or_default()
}

fn clock(at: i64, format: TimeFormat) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|d| format.format_hm(d.with_timezone(&Local)))
        .unwrap_or_default()
}

fn displayed(used: u8, show_used: bool) -> u8 {
    if show_used {
        used.min(100)
    } else {
        100u8.saturating_sub(used)
    }
}

fn percentage(used: u8, show_used: bool) -> String {
    crate::i18n::format(
        if show_used {
            "quota-percent-used"
        } else {
            "quota-percent-left"
        },
        &[("value", displayed(used, show_used).to_string())],
    )
}

fn resolve_selected_index(
    kind: ProviderKind,
    entries: &[QuotaHistorySeries<'_>],
    saved_id: Option<&str>,
) -> usize {
    if let Some(saved_id) = saved_id
        && let Some(index) = entries.iter().position(|entry| entry.id == saved_id)
    {
        return index;
    }
    entries
        .iter()
        .position(|entry| is_default_series(kind, entry.id))
        .unwrap_or(0)
}

const PLOT_HEIGHT: f32 = 68.;
const PAD: f32 = 4.;
const AXIS_WIDTH: f32 = 46.;

mod zoom;
pub(super) use zoom::HistoryZoom;
use zoom::{Range, ZoomKey};

fn timestamp(at: i64, format: TimeFormat) -> String {
    match DateTime::from_timestamp(at, 0) {
        Some(d) => {
            let local = d.with_timezone(&Local);
            format!("{}  {}", format_date(local), format.format_hm(local))
        }
        None => "  ".to_owned(),
    }
}

static NEXT_TIMELINE_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    at: i64,
    used: u8,
    since: i64,
    before_reset: Option<u8>,
    gap: bool,
}

struct Timeline {
    id: u64,
    samples: Vec<Sample>,
    /// Indices into `samples` where `before_reset.is_some()` (at most `cycles.len() - 1`).
    resets: Vec<usize>,
    /// Non-empty cycle `(point_count, last)` metadata for exact shape equality against `&[Cycle]`.
    cycle_shapes: Vec<(usize, i64)>,
    full_start: i64,
    full_end: i64,
}

impl Timeline {
    fn new(cycles: &[Cycle]) -> Option<Self> {
        let capacity: usize = cycles
            .iter()
            .map(|cycle| {
                cycle.points.len()
                    + usize::from(
                        cycle
                            .points
                            .last()
                            .is_some_and(|&(last_at, _)| last_at < cycle.last),
                    )
            })
            .sum();
        if capacity == 0 {
            return None;
        }
        let mut samples = Vec::with_capacity(capacity);
        let mut resets = Vec::with_capacity(cycles.len().saturating_sub(1));
        let mut cycle_shapes = Vec::with_capacity(cycles.len());
        let mut previous: Option<(i64, u8)> = None;
        for cycle in cycles {
            let Some(&(last_at, last_used)) = cycle.points.last() else {
                continue;
            };
            cycle_shapes.push((cycle.points.len(), cycle.last));
            for (index, &(at, used)) in cycle.points.iter().enumerate() {
                let boundary = previous.filter(|_| index == 0);
                if boundary.is_some() {
                    resets.push(samples.len());
                }
                samples.push(Sample {
                    at,
                    used,
                    since: at,
                    before_reset: boundary.map(|(_, value)| value),
                    // Don't extend the previous quota over a long offline gap.
                    gap: boundary.is_some_and(|(last, _)| at - last > 15 * 60),
                });
            }
            if last_at < cycle.last {
                samples.push(Sample {
                    at: cycle.last,
                    used: last_used,
                    since: last_at,
                    before_reset: None,
                    gap: false,
                });
            }
            previous = Some((cycle.last, last_used));
        }
        Some(Self {
            id: NEXT_TIMELINE_ID.fetch_add(1, Ordering::Relaxed),
            full_start: samples.first()?.at,
            full_end: samples.last()?.at,
            samples,
            resets,
            cycle_shapes,
        })
    }

    fn full_range(&self) -> Range {
        Range {
            start: self.full_start,
            end: self.full_end,
        }
    }

    /// Exact equality against the cycle slice this timeline was built from.
    /// Every sample timestamp, value, trailing cycle end, and cycle boundary must match.
    fn matches_cycles(&self, cycles: &[Cycle]) -> bool {
        let mut shapes = self.cycle_shapes.iter().copied();
        let mut index = 0usize;
        for cycle in cycles {
            let Some(&(last_at, last_used)) = cycle.points.last() else {
                continue;
            };
            let Some((count, last)) = shapes.next() else {
                return false;
            };
            if count != cycle.points.len() || last != cycle.last {
                return false;
            }
            let Some(slice) = self.samples.get(index..index + count) else {
                return false;
            };
            if slice
                .iter()
                .zip(cycle.points.iter())
                .any(|(sample, &(at, used))| sample.at != at || sample.used != used)
            {
                return false;
            }
            index += count;
            if last_at < cycle.last {
                let Some(tail) = self.samples.get(index) else {
                    return false;
                };
                if tail.at != cycle.last || tail.used != last_used || tail.since != last_at {
                    return false;
                }
                index += 1;
            }
        }
        shapes.next().is_none() && index == self.samples.len()
    }

    // Clip steps to the time range before painting. Edge points carry the
    // original change time but never create a reset or fill an offline gap.
    fn visible_samples(&self, view: Range) -> (usize, usize, Cow<'_, [Sample]>) {
        let start = self.samples.partition_point(|s| s.at < view.start);
        let end = self.samples.partition_point(|s| s.at <= view.end);
        let edge = |at, sample: Sample| Sample {
            at,
            before_reset: None,
            gap: false,
            ..sample
        };
        let leading = if start > 0
            && let Some(next) = self.samples.get(start)
            && next.at > view.start
            && !next.gap
        {
            Some(edge(view.start, self.samples[start - 1]))
        } else {
            None
        };
        let trailing = if end > 0
            && self.samples[end - 1].at < view.end
            && self.samples.get(end).is_some_and(|next| !next.gap)
        {
            Some(edge(view.end, self.samples[end - 1]))
        } else {
            None
        };
        if leading.is_none() && trailing.is_none() {
            return (start, end, Cow::Borrowed(&self.samples[start..end]));
        }
        let mut visible = Vec::with_capacity(
            (end - start) + usize::from(leading.is_some()) + usize::from(trailing.is_some()),
        );
        if let Some(sample) = leading {
            visible.push(sample);
        }
        visible.extend_from_slice(&self.samples[start..end]);
        if let Some(sample) = trailing {
            visible.push(sample);
        }
        (start, end, Cow::Owned(visible))
    }

    fn x(view: Range, at: i64) -> f32 {
        if view.start == view.end {
            return 1.;
        }
        (at - view.start) as f32 / (view.end - view.start) as f32
    }

    fn at(view: Range, x: f32) -> i64 {
        view.start + (f64::from(x.clamp(0., 1.)) * (view.end - view.start) as f64).round() as i64
    }

    fn labels(&self, view: Range, width: f32, format: TimeFormat) -> Vec<String> {
        let span = view.end - view.start;
        // A zoomed day can be anywhere in the history. Keep its date visible.
        let same_day = self.samples.first().is_some_and(|s| s.at == view.start)
            && self.samples.last().is_some_and(|s| s.at == view.end)
            && date(view.start) == date(view.end);
        let dates_only = span >= 2 * 86400;
        let label = |at| {
            if dates_only {
                date(at)
            } else if same_day {
                clock(at, format)
            } else {
                timestamp(at, format)
            }
        };
        let max_ticks = if dates_only {
            // Count local dates, including both partial days at the edges.
            let day =
                |at| DateTime::from_timestamp(at, 0).map(|t| t.with_timezone(&Local).date_naive());
            day(view.start)
                .zip(day(view.end))
                .map_or(2, |(a, b)| (b - a).num_days() + 1)
        } else {
            span / 60 + 1
        };
        let minimum = match (dates_only, same_day, format) {
            (true, _, _) | (_, true, TimeFormat::Hour24) => 52.,
            (_, true, _) => 76.,
            (_, _, TimeFormat::Hour24) => 94.,
            _ => 120.,
        };
        let count = ((width / minimum) as usize)
            .clamp(2, 5)
            .min(max_ticks as usize);
        if count < 2 || width < 2. * minimum - 20. {
            return vec![label(view.end)];
        }
        let mut labels: Vec<_> = (0..count)
            .map(|i| label(Self::at(view, i as f32 / (count - 1) as f32)))
            .collect();
        labels.dedup();
        labels
    }

    // The line is a step function: between retained changes only the last
    // known percentage is available. Snap to reset markers within a few DIP.
    fn inspect(&self, view: Range, x: f32, width: f32) -> (i64, Option<Sample>) {
        let at = Self::at(view, x);
        let i = self
            .samples
            .partition_point(|s| s.at <= at)
            .saturating_sub(1);
        let current = self.samples[i];
        if let Some(reset) = self
            .resets
            .iter()
            .map(|&idx| &self.samples[idx])
            .filter(|s| (view.start..=view.end).contains(&s.at))
            .min_by_key(|s| s.at.abs_diff(at))
            && (Self::x(view, reset.at) - x).abs() * width <= 4.
            && (x < 1. || reset.at == view.end)
        {
            return (reset.at, Some(*reset));
        }
        if at > current.at && self.samples.get(i + 1).is_some_and(|s| s.gap) {
            return (at, None);
        }
        (at, Some(current))
    }

    fn in_gap(&self, view: Range, width: f32) -> bool {
        let first_in = self.samples.partition_point(|s| s.at < view.start);
        if self.samples.get(first_in).is_some_and(|s| s.at <= view.end) {
            return false;
        }
        self.inspect(view, 0., width).1.is_none()
    }
}

fn detail(at: i64, sample: Option<Sample>, show_used: bool, format: TimeFormat) -> String {
    let when = timestamp(at, format);
    let Some(sample) = sample else {
        return format!("{when}  ·  {}", crate::i18n::tr("quota-history-gap"));
    };
    let value = percentage(sample.used, show_used);
    if let Some(before) = sample.before_reset
        && sample.at == at
    {
        let reset = crate::i18n::tr("quota-history-reset");
        let previous = crate::i18n::format(
            "quota-history-before",
            &[("value", format!("{}%", displayed(before, show_used)))],
        );
        return format!("{when}  ·  {value}\n{reset}  ·  {previous}");
    }
    let mut text = format!("{when}  ·  {value}");
    if at - sample.since >= 60 {
        let since = crate::i18n::format(
            "quota-history-since",
            &[("when", timestamp(sample.since, format))],
        );
        text.push('\n');
        text.push_str(&since);
    }
    text
}

#[inline]
fn plot_point(view: Range, bounds: Bounds<Pixels>, at: i64, value: u8) -> Point<Pixels> {
    point(
        bounds.origin.x + px(PAD) + (bounds.size.width - px(2. * PAD)) * Timeline::x(view, at),
        bounds.origin.y + px(8.) + (bounds.size.height - px(16.)) * (1. - f32::from(value) / 100.),
    )
}

fn paint_dot(window: &mut Window, center: Point<Pixels>, r: f32, color: Hsla) {
    window.paint_quad(
        gpui::fill(
            Bounds::new(
                point(center.x - px(r), center.y - px(r)),
                gpui::size(px(2. * r), px(2. * r)),
            ),
            color,
        )
        .corner_radii(px(r)),
    );
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PlotColors {
    divider: Hsla,
    accent: Hsla,
    card_background: Hsla,
}

#[derive(Clone, Copy, Debug)]
struct HoverColors {
    text_secondary: Hsla,
    text_primary: Hsla,
    accent: Hsla,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StaticPlotKey {
    timeline_id: u64,
    start: i64,
    end: i64,
    ticks: usize,
    show_used: bool,
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
}

impl StaticPlotKey {
    fn new(
        timeline_id: u64,
        view: Range,
        ticks: usize,
        bounds: Bounds<Pixels>,
        show_used: bool,
    ) -> Self {
        Self {
            timeline_id,
            start: view.start,
            end: view.end,
            ticks,
            show_used,
            origin_x: f32::from(bounds.origin.x).to_bits(),
            origin_y: f32::from(bounds.origin.y).to_bits(),
            width: f32::from(bounds.size.width).to_bits(),
            height: f32::from(bounds.size.height).to_bits(),
        }
    }
}

enum StaticSegment {
    Singleton(Point<Pixels>),
    AreaLine {
        area: Option<Path>,
        line: Option<Path>,
    },
}

struct StaticReset {
    center: Point<Pixels>,
    jump: Option<Path>,
}

struct StaticPlotGeometry {
    guides: Option<Path>,
    segments: Vec<StaticSegment>,
    resets: Vec<StaticReset>,
    end_dot: Option<Point<Pixels>>,
}

impl StaticPlotGeometry {
    fn build(
        timeline: &Timeline,
        view: Range,
        ticks: usize,
        bounds: Bounds<Pixels>,
        show_used: bool,
    ) -> Self {
        let pos = |at, value: u8| plot_point(view, bounds, at, value);
        let value = |s: &Sample| displayed(s.used, show_used);
        let mut guides_builder = PathBuilder::stroke(px(1.));
        for y in [0, 50, 100] {
            let right = pos(view.end, y);
            guides_builder.move_to(point(bounds.origin.x + px(PAD), right.y));
            guides_builder.line_to(right);
        }
        for i in 1..ticks.saturating_sub(1) {
            let at = Timeline::at(view, i as f32 / (ticks - 1) as f32);
            guides_builder.move_to(pos(at, 0));
            guides_builder.line_to(pos(at, 100));
        }
        let guides = guides_builder.build().ok();

        let (start, end, visible) = timeline.visible_samples(view);
        let mut segments = Vec::new();
        let mut remaining: &[Sample] = &visible;
        while let Some(first) = remaining.first() {
            let len = remaining.iter().skip(1).take_while(|s| !s.gap).count() + 1;
            let (segment, rest) = remaining.split_at(len);
            remaining = rest;
            let last = &segment[len - 1];
            if len == 1 {
                segments.push(StaticSegment::Singleton(pos(first.at, value(first))));
                continue;
            }
            let mut area = PathBuilder::fill();
            let mut line = PathBuilder::stroke(px(1.7));
            let first_pt = pos(first.at, value(first));
            area.move_to(first_pt);
            line.move_to(first_pt);
            for pair in segment.windows(2) {
                let h = pos(pair[1].at, value(&pair[0]));
                area.line_to(h);
                line.line_to(h);
                if pair[0].used != pair[1].used {
                    let v = pos(pair[1].at, value(&pair[1]));
                    area.line_to(v);
                    line.line_to(v);
                }
            }
            area.line_to(pos(last.at, 0));
            area.line_to(pos(first.at, 0));
            area.close();
            segments.push(StaticSegment::AreaLine {
                area: area.build().ok(),
                line: line.build().ok(),
            });
        }

        let mut resets = Vec::new();
        for &idx in &timeline.resets {
            if idx < start || idx >= end {
                continue;
            }
            let s = &timeline.samples[idx];
            if let Some(before) = s.before_reset {
                let center = pos(s.at, value(s));
                // Even after an offline gap, show the jump at the first observed
                // reset. Keep the gap itself empty rather than inventing readings.
                let jump = if s.gap || s.at == view.start {
                    let mut jump = PathBuilder::stroke(px(1.7));
                    jump.move_to(pos(s.at, displayed(before, show_used)));
                    jump.line_to(center);
                    jump.build().ok()
                } else {
                    None
                };
                resets.push(StaticReset { center, jump });
            }
        }

        let end_dot = timeline
            .samples
            .last()
            .filter(|s| s.at == view.end)
            .map(|last| pos(last.at, value(last)));

        Self {
            guides,
            segments,
            resets,
            end_dot,
        }
    }
}

fn paint_static_geometry(geometry: &StaticPlotGeometry, colors: PlotColors, window: &mut Window) {
    if let Some(guides) = &geometry.guides {
        window.paint_path(guides.clone(), colors.divider);
    }
    for segment in &geometry.segments {
        match segment {
            StaticSegment::Singleton(center) => paint_dot(window, *center, 2.5, colors.accent),
            StaticSegment::AreaLine { area, line } => {
                if let Some(path) = area {
                    window.paint_path(
                        path.clone(),
                        gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(colors.accent.opacity(0.22), 0.),
                            gpui::linear_color_stop(colors.accent.opacity(0.015), 1.),
                        ),
                    );
                }
                if let Some(path) = line {
                    window.paint_path(path.clone(), colors.accent);
                }
            }
        }
    }
    for reset in &geometry.resets {
        if let Some(jump) = &reset.jump {
            window.paint_path(jump.clone(), colors.accent);
        }
        paint_dot(window, reset.center, 3.5, colors.accent);
        paint_dot(window, reset.center, 1.9, colors.card_background);
    }
    if let Some(center) = geometry.end_dot {
        paint_dot(window, center, 3., colors.accent);
    }
}

fn paint_hover(
    view: Range,
    bounds: Bounds<Pixels>,
    hover: Option<(i64, Option<Sample>)>,
    show_used: bool,
    colors: HoverColors,
    window: &mut Window,
) {
    let Some((at, sample)) = hover else {
        return;
    };
    let pos = |at, value: u8| plot_point(view, bounds, at, value);
    let mut rule = PathBuilder::stroke(px(1.));
    rule.move_to(pos(at, 0));
    rule.line_to(pos(at, 100));
    if let Ok(path) = rule.build() {
        window.paint_path(path, colors.text_secondary);
    }
    if let Some(s) = sample {
        let center = pos(at, displayed(s.used, show_used));
        paint_dot(window, center, 4., colors.text_primary);
        paint_dot(window, center, 2.5, colors.accent);
    }
}

/// Separate cached GPUI view for the static plot layer (guides, area, line,
/// resets, end dot). Hover crosshair and dots paint in a tiny overlay canvas
/// above it so pointer movement does not rebuild, stroke, or re-bin static paths.
struct HistoryPlot {
    timeline: Arc<Timeline>,
    view: Range,
    ticks: usize,
    show_used: bool,
    scale_factor_bits: u32,
    colors: PlotColors,
    /// Reused across color-only, DPI-only, and fade-only repaints when geometry inputs match.
    geometry: Rc<RefCell<Option<(StaticPlotKey, StaticPlotGeometry)>>>,
}

impl HistoryPlot {
    fn sync(
        &mut self,
        timeline: Arc<Timeline>,
        view: Range,
        ticks: usize,
        show_used: bool,
        scale_factor_bits: u32,
        colors: PlotColors,
    ) -> bool {
        if self.timeline.id == timeline.id
            && self.view == view
            && self.ticks == ticks
            && self.show_used == show_used
            && self.scale_factor_bits == scale_factor_bits
            && self.colors == colors
        {
            return false;
        }
        self.timeline = timeline;
        self.view = view;
        self.ticks = ticks;
        self.show_used = show_used;
        self.scale_factor_bits = scale_factor_bits;
        self.colors = colors;
        true
    }
}

impl Render for HistoryPlot {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let timeline = Arc::clone(&self.timeline);
        let view = self.view;
        let ticks = self.ticks;
        let show_used = self.show_used;
        let colors = self.colors;
        let geometry = Rc::clone(&self.geometry);
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let key = StaticPlotKey::new(timeline.id, view, ticks, bounds, show_used);
                let mut slot = geometry.borrow_mut();
                let cached = match slot.as_ref() {
                    Some((cached_key, geo)) if *cached_key == key => geo,
                    _ => {
                        let built =
                            StaticPlotGeometry::build(&timeline, view, ticks, bounds, show_used);
                        &slot.insert((key, built)).1
                    }
                };
                paint_static_geometry(cached, colors, window);
            },
        )
        .size_full()
    }
}

const MAX_CACHED_PLOTS: usize = 24;

type PlotCacheKey = (ProviderId, PopupSurface);

struct CachedPlotEntry {
    series_id: String,
    timeline: Arc<Timeline>,
    plot: Option<Entity<HistoryPlot>>,
    last_used: u64,
}

#[derive(Default)]
pub(in super::super) struct HistoryPlotCache {
    entries: HashMap<PlotCacheKey, CachedPlotEntry>,
    stamp: u64,
}

impl HistoryPlotCache {
    pub(in super::super) fn clear(&mut self) {
        self.entries.clear();
    }

    pub(in super::super) fn retain(&mut self, same_account: impl Fn(ProviderId) -> bool) {
        self.entries
            .retain(|(provider, _), _| same_account(*provider));
    }

    fn remove(&mut self, key: PlotCacheKey) {
        self.entries.remove(&key);
    }

    fn evict_if_full(&mut self) {
        if self.entries.len() >= MAX_CACHED_PLOTS
            && let Some(evict) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| *k)
        {
            self.entries.remove(&evict);
        }
    }

    fn timeline_for(
        &mut self,
        key: PlotCacheKey,
        series_id: &str,
        cycles: &[Cycle],
    ) -> Option<Arc<Timeline>> {
        self.stamp = self.stamp.wrapping_add(1);
        let stamp = self.stamp;
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used = stamp;
            if entry.series_id == series_id && entry.timeline.matches_cycles(cycles) {
                return Some(Arc::clone(&entry.timeline));
            }
            let Some(timeline) = Timeline::new(cycles).map(Arc::new) else {
                self.entries.remove(&key);
                return None;
            };
            if entry.series_id != series_id {
                entry.series_id.clear();
                entry.series_id.push_str(series_id);
            }
            entry.timeline = Arc::clone(&timeline);
            return Some(timeline);
        }
        let timeline = Timeline::new(cycles).map(Arc::new)?;
        self.evict_if_full();
        self.entries.insert(
            key,
            CachedPlotEntry {
                series_id: series_id.to_owned(),
                timeline: Arc::clone(&timeline),
                plot: None,
                last_used: stamp,
            },
        );
        Some(timeline)
    }

    fn sync_plot(
        &mut self,
        key: PlotCacheKey,
        timeline: Arc<Timeline>,
        view: Range,
        ticks: usize,
        show_used: bool,
        scale_factor_bits: u32,
        colors: PlotColors,
        cx: &mut Context<PopupRoot>,
    ) -> (Entity<HistoryPlot>, bool) {
        let entry = self
            .entries
            .get_mut(&key)
            .expect("timeline_for populates entry before sync_plot");
        if let Some(plot) = entry.plot.as_ref() {
            let changed = plot.update(cx, |plot, _| {
                plot.sync(timeline, view, ticks, show_used, scale_factor_bits, colors)
            });
            return (plot.clone(), changed);
        }
        let plot = cx.new(|_| HistoryPlot {
            timeline,
            view,
            ticks,
            show_used,
            scale_factor_bits,
            colors,
            geometry: Rc::new(RefCell::new(None)),
        });
        entry.plot = Some(plot.clone());
        (plot, true)
    }
}

impl PopupRoot {
    pub(super) fn render_quota_history(
        &mut self,
        provider: ProviderId,
        title: &str,
        entries: &[QuotaHistorySeries<'_>],
        surface: PopupSurface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let plot_key: PlotCacheKey = (provider, surface);
        if entries.is_empty() {
            self.history_plots.remove(plot_key);
            return div().into_any_element();
        }
        let p = self.palette.clone();
        let width = self.card_inner_width(surface);
        let kind = provider.kind();
        let saved_id = self
            .history_series
            .get(&(provider, surface))
            .map(String::as_str);
        let selected = resolve_selected_index(kind, entries, saved_id);
        let active = &entries[selected];
        let series = active.series;
        let capacity = ((width / 42.) as usize).clamp(2, 7);
        let cycles = &series.cycles[series.cycles.len().saturating_sub(capacity)..];
        let show_used = self.ui.settings.show_used_percentage;
        let time_format = self.ui.settings.time_format;
        let card_key = fx::key((
            "quota-history-card",
            provider.id(),
            surface == PopupSurface::HomeTab,
        ));
        let fade_key = fx::key(("quota-history-fade", card_key));
        let fade = self.fx.value(fade_key, 1.0, fx::FAST);
        let graph_id = fx::key(("quota-timeline", card_key, &series.id));
        let Some(timeline) = self
            .history_plots
            .timeline_for(plot_key, &series.id, cycles)
        else {
            return div().into_any_element();
        };
        let key: ZoomKey = (provider, graph_id);
        let full = timeline.full_range();
        let view = self.history_zoom.shown(key, full, &mut self.fx);
        let width_plot = (width - AXIS_WIDTH - PAD * 2.).max(1.);
        let labels = timeline.labels(view, width_plot, time_format);
        let tick_count = labels.len();
        let mut hover = None;
        let top_center = match self.tip.as_mut() {
            Some(tip) if tip.owner == graph_id => match &mut tip.content {
                TipContent::AboveCard {
                    text,
                    top_center,
                    fraction,
                } => {
                    let (at, sample) = timeline.inspect(view, *fraction, width_plot);
                    *text = detail(at, sample, show_used, time_format).into();
                    hover = Some((at, sample));
                    top_center.clone()
                }
                _ => Default::default(),
            },
            _ => Default::default(),
        };
        let paint_hit = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let hit = paint_hit.clone();
        let fraction_at = move |position: Point<Pixels>| {
            let bounds = hit.get()?;
            let x = f32::from(position.x - bounds.origin.x) - PAD;
            Some((x / (f32::from(bounds.size.width) - 2. * PAD).max(1.)).clamp(0., 1.))
        };
        let wheel_at = fraction_at.clone();
        let pinch_at = fraction_at.clone();
        let press_at = fraction_at.clone();
        let in_gap = timeline.in_gap(view, width_plot);
        let anchor = top_center.clone();
        let scale_factor_bits = window.scale_factor().to_bits();
        let plot_colors = PlotColors {
            divider: p.divider,
            accent: p.accent,
            card_background: p.card_background,
        };
        let (plot_entity, plot_changed) = self.history_plots.sync_plot(
            plot_key,
            Arc::clone(&timeline),
            view,
            tick_count,
            show_used,
            scale_factor_bits,
            plot_colors,
            cx,
        );
        let cache_paint = self.cache_graph_paint()
            && !plot_changed
            && fade == 1.0
            && self.fx.is_at_target(fade_key, 1.0);
        let mut plot_style = div().size_full();
        let static_plot = if cache_paint {
            plot_entity.cached(plot_style.style().clone())
        } else {
            plot_entity.into_element()
        };
        let hover_colors = HoverColors {
            text_secondary: p.text_secondary,
            text_primary: p.text_primary,
            accent: p.accent,
        };
        // Hover crosshair and dots sit in an uncached overlay so moving the
        // pointer does not rebuild or re-bin the static plot layer.
        let hover_overlay = canvas(
            move |bounds, _, _| paint_hit.set(Some(bounds)),
            move |bounds, _, window, _| {
                paint_hover(view, bounds, hover, show_used, hover_colors, window);
            },
        )
        .absolute()
        .inset_0();
        let mut axis = div().relative().h(px(21.)).w_full();
        // A small overview track keeps panning legible even when zoomed in
        // to a flat stretch. Preserve a visible thumb at the narrowest span.
        if view != full {
            let thumb = (view.span() as f32 / full.span() as f32)
                .max(6. / width_plot)
                .min(1.);
            let left = (view.start - full.start) as f32 / (full.span() - view.span()) as f32
                * (1. - thumb);
            axis = axis.child(
                div()
                    .absolute()
                    .left(px(PAD))
                    .right(px(PAD))
                    .top(px(-3.))
                    .h(px(2.))
                    .rounded(px(1.))
                    .bg(p.divider)
                    .child(
                        div()
                            .absolute()
                            .left(gpui::relative(left))
                            .w(gpui::relative(thumb))
                            .h_full()
                            .rounded(px(1.))
                            .bg(p.accent.opacity(0.8)),
                    ),
            );
        }
        let last_index = labels.len() - 1;
        for (index, label) in labels.into_iter().enumerate() {
            let current = index == last_index;
            let mut tick = div().absolute().flex().top(px(2.5));
            if current {
                tick = tick.right_0();
            } else if index == 0 {
                tick = tick.left_0();
            } else {
                tick = tick
                    .left(gpui::relative(index as f32 / last_index as f32))
                    .ml(px(-60.))
                    .w(px(120.))
                    .justify_center();
            }
            axis = axis.child(tick.child(nowrap(caption(label, p.text_secondary))));
        }
        let release = move |this: &mut Self,
                            _: &gpui::MouseUpEvent,
                            _: &mut Window,
                            cx: &mut Context<Self>| {
            if this.history_zoom.dragging(key) {
                this.history_zoom.end_drag();
                cx.notify();
            }
        };
        let plot_column = div()
            .id(eid(format!("quota-timeline-{graph_id}")))
            .flex()
            .flex_col()
            .gap(px(2.))
            .flex_1()
            .min_w_0()
            .cursor(if self.history_zoom.dragging(key) {
                gpui::CursorStyle::ClosedHand
            } else {
                gpui::CursorStyle::Crosshair
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(PLOT_HEIGHT))
                    .flex_none()
                    .child(static_plot)
                    .child(hover_overlay)
                    .children(in_gap.then(|| {
                        div()
                            .absolute()
                            .inset_0()
                            .flex()
                            .justify_center()
                            .items_center()
                            .child(
                                caption(crate::i18n::tr("quota-history-gap"), p.text_secondary)
                                    .bg(p.card_background)
                                    .px(px(5.)),
                            )
                    })),
            )
            .child(axis)
            .on_scroll(cx.listener(move |this, event: &gpui::ScrollEvent, _, cx| {
                if event.source == gpui::ScrollSource::Touch {
                    return;
                }
                let Some(at) = wheel_at(event.position) else {
                    return;
                };
                let delta = f32::from(event.delta.pixel_delta(px(20.)).y);
                if delta == 0. {
                    return;
                }
                cx.stop_propagation();
                this.history_zoom
                    .change(key, full, at, (delta / 80.).clamp(-2., 2.).exp2());
                cx.notify();
            }))
            .on_pinch(cx.listener(move |this, event: &gpui::PinchEvent, _, cx| {
                let Some(at) = pinch_at(event.position) else {
                    return;
                };
                cx.stop_propagation();
                this.history_zoom
                    .change(key, full, at, (1. + event.delta).clamp(0.1, 10.));
                cx.notify();
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let Some(at) = press_at(event.position) else {
                        return;
                    };
                    cx.stop_propagation();
                    this.history_zoom
                        .press(key, full, view, at, event.click_count == 2);
                    cx.notify();
                }),
            )
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(release))
            .on_mouse_up_out(gpui::MouseButton::Left, cx.listener(release))
            .hover_listener_mode(gpui::HoverListenerMode::InputModalityIndependent)
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, window, cx| {
                    let Some(fraction) = fraction_at(event.position) else {
                        return;
                    };
                    if this.history_zoom.dragging(key) {
                        if event.pressed_button == Some(gpui::MouseButton::Left) {
                            this.history_zoom.pan(key, full, fraction);
                        } else {
                            this.history_zoom.end_drag();
                        }
                        cx.notify();
                    }
                    if let Some(tip) = &mut this.tip
                        && tip.owner == graph_id
                        && let TipContent::AboveCard {
                            fraction: previous, ..
                        } = &mut tip.content
                    {
                        if *previous != fraction {
                            *previous = fraction;
                            cx.notify();
                        }
                    } else {
                        this.show_tip(
                            graph_id,
                            TipContent::AboveCard {
                                fraction,
                                text: SharedString::default(),
                                top_center: anchor.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered && this.tip.as_ref().is_some_and(|tip| tip.owner == graph_id) {
                    this.tip = None;
                    cx.notify();
                }
            }));
        let y_axis = div()
            .w(px(AXIS_WIDTH))
            .pr(px(5.))
            .h(px(PLOT_HEIGHT))
            .flex_none()
            .flex()
            .flex_col()
            .items_end()
            .justify_between()
            .children(["100%", "50%", "0%"].map(|v| caption(v, p.text_tertiary)));
        let graph = div()
            .flex()
            .flex_row()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(2.))
                    .child(y_axis)
                    .child(self.history_buttons(key, full, cx)),
            )
            .child(plot_column);
        let mut summary = None;
        // Compare only closed periods. Today's partial usage would skew the average.
        if let Some((_, completed)) = cycles.split_last()
            && !completed.is_empty()
        {
            let totals = completed
                .iter()
                .filter_map(|cycle| cycle.points.last().map(|p| p.1))
                .collect::<Vec<_>>();
            if !totals.is_empty() {
                let sum = totals
                    .iter()
                    .map(|&v| usize::from(displayed(v, show_used)))
                    .sum::<usize>();
                let tip = crate::i18n::format(
                    if show_used {
                        "quota-history-summary"
                    } else {
                        "quota-history-summary-left"
                    },
                    &[
                        (
                            "average",
                            ((sum + totals.len() / 2) / totals.len()).to_string(),
                        ),
                        (
                            "hits",
                            totals.iter().filter(|&&v| v == 100).count().to_string(),
                        ),
                        ("total", totals.len().to_string()),
                    ],
                );
                summary = Some(SharedString::from(tip));
            }
        }
        let current = cycles
            .last()
            .and_then(|cycle| cycle.points.last())
            .map(|&(_, used)| percentage(used, show_used))
            .unwrap_or_default();
        let title_id = fx::key(("quota-title", card_key));
        let title_hover = self.hover_listener(title_id, summary, cx);
        let heading = |label: String| {
            caption_strong(label, p.text_secondary)
                .min_w_0()
                .truncate()
                .id(eid(format!("quota-title-{title_id}")))
                .on_hover(title_hover)
        };
        let ids: Vec<String> = entries.iter().map(|entry| entry.id.to_owned()).collect();
        let mut header_elements: Vec<AnyElement> = Vec::with_capacity(2);
        if entries.len() == 1 {
            let single_title = format!("{title} · {}", active.short_label);
            header_elements.push(
                split_row(
                    heading(single_title),
                    caption_strong(current, p.accent_text).flex_none(),
                )
                .into_any_element(),
            );
        } else if entries.len() == 2 {
            let toggle_width: f32 = entries
                .iter()
                .map(|entry| {
                    crate::ui::gui::measure_text(
                        window.text_system(),
                        p.font_family.clone(),
                        12.0,
                        FontWeight::SEMIBOLD,
                        &entry.short_label,
                    ) + 20.0
                })
                .sum();
            let segments: Vec<QuietSegment> = entries
                .iter()
                .map(|entry| QuietSegment {
                    label: entry.short_label.clone().into(),
                    tip: (entry.label != entry.short_label)
                        .then(|| SharedString::from(entry.label.clone())),
                    disabled: false,
                })
                .collect();
            let toggle_key = fx::key(("quota-history-toggle", card_key));
            let on_select = move |this: &mut Self, index: usize, cx: &mut Context<Self>| {
                if let Some(next_id) = ids.get(index) {
                    this.history_series
                        .insert((provider, surface), next_id.clone());
                    if index != selected {
                        this.fx.snap(fx::key(("quota-history-fade", card_key)), 0.0);
                        this.tip = None;
                    }
                    cx.notify();
                }
            };
            if toggle_width <= width * 0.58 {
                let control = self.segmented_control_quiet_ext(
                    toggle_key, segments, selected, on_select, window, cx,
                );
                let left_stack = div()
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .min_w_0()
                    .child(heading(title.to_owned()))
                    .child(caption_strong(current, p.accent_text).truncate());
                header_elements.push(
                    split_row(left_stack, control)
                        .items_center()
                        .into_any_element(),
                );
            } else {
                let control = self.segmented_control_quiet_wide_ext(
                    toggle_key, segments, selected, on_select, window, cx,
                );
                header_elements.push(
                    split_row(
                        heading(title.to_owned()),
                        caption_strong(current, p.accent_text).flex_none(),
                    )
                    .into_any_element(),
                );
                header_elements.push(control);
            }
        } else {
            let longest = entries
                .iter()
                .map(|entry| {
                    crate::ui::gui::measure_text(
                        window.text_system(),
                        p.font_family.clone(),
                        12.0,
                        FontWeight::SEMIBOLD,
                        &entry.label,
                    )
                })
                .fold(0.0_f32, f32::max);
            let max_dropdown = (width * 0.52).max(120.0);
            let dropdown_width = (longest + 38.0).clamp(96.0, max_dropdown);
            let options: Vec<SharedString> = entries
                .iter()
                .map(|entry| SharedString::from(entry.label.clone()))
                .collect();
            let dropdown_id = format!("quota-history-select-{card_key}");
            let root = cx.entity().downgrade();
            let control = kit::dropdown_compact(
                &self.kit,
                dropdown_id,
                options,
                Some(selected),
                false,
                dropdown_width,
                kit::handler(move |index: usize, _, cx| {
                    let _ = root.update(cx, |this, cx| {
                        if let Some(next_id) = ids.get(index) {
                            this.history_series
                                .insert((provider, surface), next_id.clone());
                            if index != selected {
                                this.fx.snap(fx::key(("quota-history-fade", card_key)), 0.0);
                                this.tip = None;
                            }
                            cx.notify();
                        }
                    });
                }),
            );
            let left_stack = div()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .min_w_0()
                .child(heading(title.to_owned()))
                .child(caption_strong(current, p.accent_text).truncate());
            header_elements.push(
                split_row(left_stack, control)
                    .items_center()
                    .into_any_element(),
            );
        }
        card(&p)
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| {
                        top_center.set(point(bounds.center().x, bounds.origin.y));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .flex()
            .flex_col()
            .gap(px(5.))
            .px(px(12.))
            .py(px(10.))
            .children(header_elements)
            .child(graph.opacity(fade))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::history::{Series, WEEKLY_SERIES_ID};

    fn local_ts(year: i32, month: u32, day: u32, hour: u32, min: u32) -> i64 {
        use chrono::TimeZone;
        Local
            .with_ymd_and_hms(year, month, day, hour, min, 0)
            .unwrap()
            .timestamp()
    }

    fn legacy_samples(cycles: &[Cycle]) -> Vec<Sample> {
        let mut samples = Vec::new();
        let mut previous: Option<(i64, u8)> = None;
        for cycle in cycles {
            let Some(&(last_at, last_used)) = cycle.points.last() else {
                continue;
            };
            for (index, &(at, used)) in cycle.points.iter().enumerate() {
                let boundary = previous.filter(|_| index == 0);
                samples.push(Sample {
                    at,
                    used,
                    since: at,
                    before_reset: boundary.map(|(_, value)| value),
                    gap: boundary.is_some_and(|(last, _)| at - last > 15 * 60),
                });
            }
            if last_at < cycle.last {
                samples.push(Sample {
                    at: cycle.last,
                    used: last_used,
                    since: last_at,
                    before_reset: None,
                    gap: false,
                });
            }
            previous = Some((cycle.last, last_used));
        }
        samples
    }

    /// Reference implementation mirroring the pre-optimization `paint_timeline`
    /// geometry construction, used for bit-for-bit headless parity verification.
    fn legacy_build_static_geometry_from_samples(
        samples: &[Sample],
        view: Range,
        ticks: usize,
        bounds: Bounds<Pixels>,
        show_used: bool,
    ) -> StaticPlotGeometry {
        let x_of = |at: i64| {
            if view.start == view.end {
                1.
            } else {
                (at - view.start) as f32 / (view.end - view.start) as f32
            }
        };
        let at_of = |x: f32| {
            view.start
                + (f64::from(x.clamp(0., 1.)) * (view.end - view.start) as f64).round() as i64
        };
        let pos = |at, value: u8| {
            point(
                bounds.origin.x + px(PAD) + (bounds.size.width - px(2. * PAD)) * x_of(at),
                bounds.origin.y
                    + px(8.)
                    + (bounds.size.height - px(16.)) * (1. - f32::from(value) / 100.),
            )
        };
        let value = |s: &Sample| displayed(s.used, show_used);

        let mut guides = PathBuilder::stroke(px(1.));
        for y in [0, 50, 100] {
            let right = pos(view.end, y);
            guides.move_to(point(bounds.origin.x + px(PAD), right.y));
            guides.line_to(right);
        }
        for i in 1..ticks.saturating_sub(1) {
            let at = at_of(i as f32 / (ticks - 1) as f32);
            guides.move_to(pos(at, 0));
            guides.line_to(pos(at, 100));
        }
        let guides = guides.build().ok();

        let start = samples.partition_point(|s| s.at < view.start);
        let end = samples.partition_point(|s| s.at <= view.end);
        let mut visible = Vec::with_capacity(end - start + 2);
        let edge = |at, sample: Sample| Sample {
            at,
            before_reset: None,
            gap: false,
            ..sample
        };
        if start > 0
            && let Some(next) = samples.get(start)
            && next.at > view.start
            && !next.gap
        {
            visible.push(edge(view.start, samples[start - 1]));
        }
        visible.extend_from_slice(&samples[start..end]);
        if end > 0
            && samples[end - 1].at < view.end
            && samples.get(end).is_some_and(|next| !next.gap)
        {
            visible.push(edge(view.end, samples[end - 1]));
        }

        let mut segments = Vec::new();
        let mut remaining = visible.as_slice();
        while let Some(first) = remaining.first() {
            let len = remaining.iter().skip(1).take_while(|s| !s.gap).count() + 1;
            let (segment, rest) = remaining.split_at(len);
            remaining = rest;
            let last = &segment[len - 1];
            if len == 1 {
                segments.push(StaticSegment::Singleton(pos(first.at, value(first))));
                continue;
            }
            let mut area = PathBuilder::fill();
            let mut line = PathBuilder::stroke(px(1.7));
            for path in [&mut area, &mut line] {
                path.move_to(pos(first.at, value(first)));
                for pair in segment.windows(2) {
                    path.line_to(pos(pair[1].at, value(&pair[0])));
                    if pair[0].used != pair[1].used {
                        path.line_to(pos(pair[1].at, value(&pair[1])));
                    }
                }
            }
            area.line_to(pos(last.at, 0));
            area.line_to(pos(first.at, 0));
            area.close();
            segments.push(StaticSegment::AreaLine {
                area: area.build().ok(),
                line: line.build().ok(),
            });
        }

        let mut resets = Vec::new();
        for s in &visible {
            if let Some(before) = s.before_reset {
                let center = pos(s.at, value(s));
                let jump = if s.gap || s.at == view.start {
                    let mut jump = PathBuilder::stroke(px(1.7));
                    jump.move_to(pos(s.at, displayed(before, show_used)));
                    jump.line_to(center);
                    jump.build().ok()
                } else {
                    None
                };
                resets.push(StaticReset { center, jump });
            }
        }

        let end_dot = samples
            .last()
            .filter(|s| s.at == view.end)
            .map(|last| pos(last.at, value(last)));

        StaticPlotGeometry {
            guides,
            segments,
            resets,
            end_dot,
        }
    }

    fn assert_geometry_equal(actual: &StaticPlotGeometry, expected: &StaticPlotGeometry) {
        assert_eq!(
            format!("{:?}", actual.guides),
            format!("{:?}", expected.guides),
            "guides path mismatch"
        );
        assert_eq!(actual.segments.len(), expected.segments.len());
        for (i, (a, e)) in actual
            .segments
            .iter()
            .zip(expected.segments.iter())
            .enumerate()
        {
            match (a, e) {
                (StaticSegment::Singleton(pa), StaticSegment::Singleton(pe)) => {
                    assert_eq!(pa, pe, "singleton segment {i} mismatch");
                }
                (
                    StaticSegment::AreaLine { area: aa, line: la },
                    StaticSegment::AreaLine { area: ae, line: le },
                ) => {
                    assert_eq!(
                        format!("{aa:?}"),
                        format!("{ae:?}"),
                        "area path segment {i} mismatch"
                    );
                    assert_eq!(
                        format!("{la:?}"),
                        format!("{le:?}"),
                        "line path segment {i} mismatch"
                    );
                }
                _ => panic!("segment {i} variant mismatch"),
            }
        }
        assert_eq!(actual.resets.len(), expected.resets.len());
        for (i, (a, e)) in actual.resets.iter().zip(expected.resets.iter()).enumerate() {
            assert_eq!(a.center, e.center, "reset {i} center mismatch");
            assert_eq!(
                format!("{:?}", a.jump),
                format!("{:?}", e.jump),
                "reset {i} jump path mismatch"
            );
        }
        assert_eq!(actual.end_dot, expected.end_dot, "end_dot mismatch");
    }

    fn synthetic_cycles(num_cycles: usize, pts_per_cycle: usize) -> Vec<Cycle> {
        let base = 1_795_000_000_i64;
        let step = 900_i64;
        let mut cycles = Vec::with_capacity(num_cycles);
        let mut t = base;
        for c in 0..num_cycles {
            let mut points = Vec::with_capacity(pts_per_cycle);
            for p in 0..pts_per_cycle {
                let used = ((p * 100) / pts_per_cycle.max(1)).min(100) as u8;
                let jittered = if p % 3 == 0 {
                    used
                } else {
                    used.saturating_add(1).min(100)
                };
                points.push((t, jittered));
                t += step;
            }
            let last = t;
            // Mix contiguous resets (<= 15 min) and offline gaps (> 15 min).
            t += if c % 3 == 1 { 3600 } else { 60 };
            cycles.push(Cycle {
                reset: last + 300,
                last,
                points,
            });
        }
        cycles
    }

    #[test]
    fn elapsed_time_and_percentages_follow_samples_in_both_modes() {
        let cycles = [
            Cycle {
                reset: 900,
                last: 190,
                points: vec![(10, 5), (100, 90)],
            },
            Cycle {
                reset: 1200,
                last: 210,
                points: vec![(200, 0), (205, 12)],
            },
        ];
        let plot = Timeline::new(&cycles).unwrap();
        let full = plot.full_range();
        assert_eq!(Timeline::x(full, 200), 0.95);
        let (at, sample) = plot.inspect(full, 0.3, 300.);
        assert_eq!(at, 70);
        let used = sample.unwrap().used;
        assert_eq!(displayed(used, false), 95);
        assert_eq!(displayed(used, true), 5);
        let (at, sample) = plot.inspect(full, 0.94, 300.);
        assert_eq!(at, 200);
        assert_eq!(sample.unwrap().before_reset, Some(90));
        assert_eq!(sample.unwrap().used, 0);
        let reset = detail(at, sample, false, TimeFormat::Hour24);
        assert!(reset.contains("100%") && reset.contains("10%"));
        let spent = detail(at, sample, true, TimeFormat::Hour24);
        assert!(spent.contains("0%") && spent.contains("90%"));
        assert_eq!(plot.inspect(full, 1., 300.).1.unwrap().used, 12);
    }

    #[test]
    fn zoom_clips_steps_and_keeps_the_reset_after_missing_data() {
        let plot = Timeline::new(&[
            Cycle {
                reset: 1100,
                last: 1000,
                points: vec![(100, 99)],
            },
            Cycle {
                reset: 8000,
                last: 7000,
                points: vec![(4000, 0), (5000, 4)],
            },
        ])
        .unwrap();
        let view = Range {
            start: 2000,
            end: 4500,
        };
        let (_, _, visible) = plot.visible_samples(view);
        assert_eq!(visible.len(), 2);
        assert!(visible[0].gap);
        assert_eq!(visible[0].before_reset, Some(99));
        assert_eq!(visible[0].at, 4000);
        assert_eq!(visible[1].at, 4500);
        assert_eq!(visible[1].before_reset, None);
        assert!(plot.inspect(view, 0.5, 280.).1.is_none());
        assert_eq!(
            plot.inspect(view, 0.8, 280.).1.unwrap().before_reset,
            Some(99)
        );
        assert!(!plot.in_gap(view, 280.));

        let view = Range {
            start: 4100,
            end: 4900,
        };
        let (_, _, visible) = plot.visible_samples(view);
        assert_eq!(visible.len(), 2);
        assert!(
            visible
                .iter()
                .all(|s| s.since == 4000 && s.before_reset.is_none())
        );
        assert_eq!(plot.inspect(view, 0., 280.).0, 4100);
        assert!(
            plot.labels(view, 280., TimeFormat::Hour24)
                .iter()
                .all(|s| s.contains('.'))
        );
        assert!(!plot.in_gap(view, 280.));

        let view = Range {
            start: 2000,
            end: 3000,
        };
        assert!(plot.visible_samples(view).2.is_empty());
        assert!(plot.in_gap(view, 280.));
    }

    #[test]
    fn gaps_do_not_invent_samples_and_singletons_stay_at_the_right_edge() {
        let cycles = [
            Cycle {
                reset: 100,
                last: 10,
                points: vec![(10, 99)],
            },
            Cycle {
                reset: 4000,
                last: 3000,
                points: vec![(3000, 0)],
            },
        ];
        let plot = Timeline::new(&cycles).unwrap();
        let full = plot.full_range();
        assert!(plot.inspect(full, 0.5, 300.).1.is_none());
        let single = Timeline::new(&cycles[..1]).unwrap();
        let single_full = single.full_range();
        assert_eq!(Timeline::x(single_full, 10), 1.);
        assert_eq!(
            single.labels(single_full, 300., TimeFormat::Hour24).len(),
            1
        );
        assert_eq!(single.inspect(single_full, 0.5, 300.).1.unwrap().used, 99);
    }

    #[test]
    fn axis_never_mixes_bare_dates_with_bare_times() {
        let labels = |start, last, format| {
            let timeline = Timeline::new(&[Cycle {
                reset: last + 60,
                last,
                points: vec![(start, 0)],
            }])
            .unwrap();
            timeline.labels(timeline.full_range(), 300., format)
        };
        let today = local_ts(2026, 12, 27, 14, 45);
        let short = labels(local_ts(2026, 12, 27, 1, 28), today, TimeFormat::Hour24);
        assert_eq!(short.first().unwrap(), "01:28");
        assert_eq!(short.last().unwrap(), "14:45");
        assert!(short.iter().all(|s| !s.contains('.')));
        let long = labels(local_ts(2026, 12, 24, 17, 27), today, TimeFormat::Hour24);
        assert_eq!(long, ["24.12", "25.12", "26.12", "27.12"]);
        assert!(long.iter().all(|s| !s.contains(':')));
        let overnight = labels(local_ts(2026, 12, 26, 23, 10), today, TimeFormat::Hour12);
        assert!(overnight.iter().all(|s| s.contains('.') && s.contains(':')));
    }

    #[test]
    fn selection_prefers_saved_id_then_provider_default_then_first() {
        let s1 = Series {
            id: "session".into(),
            ..Default::default()
        };
        let s2 = Series {
            id: WEEKLY_SERIES_ID.into(),
            ..Default::default()
        };
        let entries = [
            QuotaHistorySeries {
                id: s1.id.as_str(),
                label: "5h session".into(),
                short_label: "5h".into(),
                series: &s1,
            },
            QuotaHistorySeries {
                id: s2.id.as_str(),
                label: "Weekly".into(),
                short_label: "7d".into(),
                series: &s2,
            },
        ];
        assert_eq!(
            resolve_selected_index(ProviderKind::Codex, &entries, None),
            1
        );
        assert_eq!(
            resolve_selected_index(ProviderKind::Codex, &entries, Some("session")),
            0
        );
        assert_eq!(
            resolve_selected_index(ProviderKind::Codex, &entries, Some("missing")),
            1
        );
        assert_eq!(
            resolve_selected_index(ProviderKind::Codex, &entries[..1], Some("missing")),
            0
        );
    }

    #[test]
    fn static_geometry_matches_legacy_paint_timeline_bit_for_bit() {
        let cases: Vec<(&str, Vec<Cycle>, Vec<Range>)> = vec![
            (
                "singleton",
                vec![Cycle {
                    reset: 200,
                    last: 100,
                    points: vec![(100, 42)],
                }],
                vec![Range {
                    start: 100,
                    end: 100,
                }],
            ),
            (
                "gaps-and-resets-and-empty-cycle",
                vec![
                    Cycle {
                        reset: 50,
                        last: 50,
                        points: vec![],
                    },
                    Cycle {
                        reset: 1100,
                        last: 1000,
                        points: vec![(100, 15), (600, 99)],
                    },
                    Cycle {
                        reset: 8000,
                        last: 7000,
                        points: vec![(4000, 0), (5000, 35)],
                    },
                    Cycle {
                        reset: 9500,
                        last: 9000,
                        points: vec![(7200, 0), (8100, 60)],
                    },
                ],
                vec![
                    Range {
                        start: 100,
                        end: 9000,
                    },
                    Range {
                        start: 2000,
                        end: 4500,
                    },
                    Range {
                        start: 4000,
                        end: 7500,
                    },
                    Range {
                        start: 7200,
                        end: 8500,
                    },
                    Range {
                        start: 2000,
                        end: 3000,
                    },
                ],
            ),
            ("multi-cycle-large", synthetic_cycles(7, 250), vec![]),
        ];

        let bounds_list = [
            Bounds::new(point(px(0.), px(0.)), gpui::size(px(280.), px(PLOT_HEIGHT))),
            Bounds::new(
                point(px(58.5), px(143.25)),
                gpui::size(px(244.), px(PLOT_HEIGHT)),
            ),
        ];

        for (name, cycles, mut views) in cases {
            let timeline = Timeline::new(&cycles).unwrap();
            if views.is_empty() {
                let full = timeline.full_range();
                let span = full.span();
                views.push(full);
                views.push(Range {
                    start: full.start + span / 5,
                    end: full.end - span / 4,
                });
                views.push(Range {
                    start: full.start + span / 2,
                    end: full.end,
                });
            }
            for &view in &views {
                for &bounds in &bounds_list {
                    for show_used in [false, true] {
                        for ticks in [1, 2, 4, 5] {
                            let actual = StaticPlotGeometry::build(
                                &timeline, view, ticks, bounds, show_used,
                            );
                            let legacy = legacy_samples(&cycles);
                            let expected = legacy_build_static_geometry_from_samples(
                                &legacy, view, ticks, bounds, show_used,
                            );
                            assert_geometry_equal(&actual, &expected);
                        }
                    }
                }
            }
            assert!(
                timeline.matches_cycles(&cycles),
                "case {name} failed self shape check"
            );
        }
    }

    #[test]
    fn timeline_lookup_gap_and_timestamps_match_legacy_behavior() {
        let cycles = synthetic_cycles(7, 120);
        let timeline = Timeline::new(&cycles).unwrap();
        let full = timeline.full_range();
        let span = full.span();

        let legacy_inspect = |view: Range, x: f32, width: f32| -> (i64, Option<Sample>) {
            let at = Timeline::at(view, x);
            let i = timeline
                .samples
                .partition_point(|s| s.at <= at)
                .saturating_sub(1);
            let current = timeline.samples[i];
            if let Some(reset) = timeline
                .samples
                .iter()
                .filter(|s| s.before_reset.is_some() && (view.start..=view.end).contains(&s.at))
                .min_by_key(|s| s.at.abs_diff(at))
                && (Timeline::x(view, reset.at) - x).abs() * width <= 4.
                && (x < 1. || reset.at == view.end)
            {
                return (reset.at, Some(*reset));
            }
            if at > current.at && timeline.samples.get(i + 1).is_some_and(|s| s.gap) {
                return (at, None);
            }
            (at, Some(current))
        };

        let views = [
            full,
            Range {
                start: full.start + span / 4,
                end: full.start + span * 3 / 4,
            },
            // Range strictly inside an offline gap between cycle 1 and cycle 2.
            Range {
                start: cycles[1].last + 600,
                end: cycles[1].last + 2400,
            },
        ];

        for view in views {
            let legacy_in_gap = legacy_inspect(view, 0., 280.).1.is_none()
                && !timeline
                    .samples
                    .iter()
                    .any(|s| (view.start..=view.end).contains(&s.at));
            assert_eq!(timeline.in_gap(view, 280.), legacy_in_gap);
            for step in 0..=100 {
                let x = step as f32 / 100.;
                assert_eq!(
                    timeline.inspect(view, x, 280.),
                    legacy_inspect(view, x, 280.)
                );
            }
        }

        // Verify timestamp/date formatting parity with chrono format("%d.%m").
        for ts in [
            local_ts(2026, 1, 2, 0, 5),
            local_ts(2026, 12, 27, 14, 45),
            local_ts(2026, 7, 15, 23, 59),
        ] {
            let expected_date = DateTime::from_timestamp(ts, 0)
                .unwrap()
                .with_timezone(&Local)
                .format("%d.%m")
                .to_string();
            assert_eq!(date(ts), expected_date);
            for fmt in [TimeFormat::Hour24, TimeFormat::Hour12] {
                assert_eq!(
                    timestamp(ts, fmt),
                    format!("{}  {}", expected_date, clock(ts, fmt))
                );
            }
        }
        assert_eq!(timestamp(i64::MAX, TimeFormat::Hour24), "  ");
    }

    #[test]
    fn timeline_matches_cycles_detects_every_shape_and_value_change() {
        let base = vec![
            Cycle {
                reset: 1000,
                last: 500,
                points: vec![(100, 10), (300, 40)],
            },
            Cycle {
                reset: 2500,
                last: 1200,
                points: vec![(1100, 0), (1200, 25)],
            },
        ];
        let timeline = Timeline::new(&base).unwrap();
        assert!(timeline.matches_cycles(&base));

        // Empty cycles are skipped identically to Timeline::new.
        let mut with_empty = base.clone();
        with_empty.insert(
            1,
            Cycle {
                reset: 0,
                last: 0,
                points: vec![],
            },
        );
        assert!(timeline.matches_cycles(&with_empty));

        // Value change.
        let mut changed_val = base.clone();
        changed_val[0].points[1].1 = 41;
        assert!(!timeline.matches_cycles(&changed_val));

        // Timestamp change.
        let mut changed_ts = base.clone();
        changed_ts[1].points[0].0 = 1101;
        assert!(!timeline.matches_cycles(&changed_ts));

        // Trailing cycle.last change (with tail).
        let mut changed_tail = base.clone();
        changed_tail[0].last = 505;
        assert!(!timeline.matches_cycles(&changed_tail));

        // Cycle.last change (without tail -> adds tail).
        let mut added_tail = base.clone();
        added_tail[1].last = 1250;
        assert!(!timeline.matches_cycles(&added_tail));

        // Same flat points, different cycle boundary shape.
        let merged = vec![Cycle {
            reset: 2500,
            last: 1200,
            points: vec![(100, 10), (300, 40), (500, 40), (1100, 0), (1200, 25)],
        }];
        assert!(!timeline.matches_cycles(&merged));

        // Extra / missing cycle.
        assert!(!timeline.matches_cycles(&base[..1]));
    }

    #[test]
    fn plot_key_sync_and_cache_invalidation_cover_all_inputs_and_bounds() {
        let cycles_a = synthetic_cycles(2, 20);
        let cycles_b = synthetic_cycles(2, 21);
        let mut cache = HistoryPlotCache::default();
        let key_codex = (
            ProviderId::primary(ProviderKind::Codex),
            PopupSurface::HomeTab,
        );
        let key_claude = (
            ProviderId::primary(ProviderKind::Claude),
            PopupSurface::HomeTab,
        );

        // Timeline reuse on identical series + cycles.
        let t1 = cache.timeline_for(key_codex, "weekly", &cycles_a).unwrap();
        let t2 = cache.timeline_for(key_codex, "weekly", &cycles_a).unwrap();
        assert!(Arc::ptr_eq(&t1, &t2));

        // Series switch with identical cycles still invalidates timeline.
        let t3 = cache.timeline_for(key_codex, "session", &cycles_a).unwrap();
        assert!(!Arc::ptr_eq(&t1, &t3));
        assert_ne!(t1.id, t3.id);

        // Changed cycles invalidate timeline.
        let t4 = cache.timeline_for(key_codex, "session", &cycles_b).unwrap();
        assert_ne!(t3.id, t4.id);

        // HistoryPlot::sync detects every single input dimension.
        let base_colors = PlotColors {
            divider: gpui::hsla(0.0, 0.0, 0.5, 0.2),
            accent: gpui::hsla(0.6, 0.8, 0.5, 1.0),
            card_background: gpui::hsla(0.0, 0.0, 0.1, 1.0),
        };
        let view = t4.full_range();
        let mut plot = HistoryPlot {
            timeline: Arc::clone(&t4),
            view,
            ticks: 4,
            show_used: false,
            scale_factor_bits: 1.0_f32.to_bits(),
            colors: base_colors,
            geometry: Rc::new(RefCell::new(None)),
        };
        assert!(!plot.sync(
            Arc::clone(&t4),
            view,
            4,
            false,
            1.0_f32.to_bits(),
            base_colors
        ));
        // Timeline change
        assert!(plot.sync(
            Arc::clone(&t1),
            view,
            4,
            false,
            1.0_f32.to_bits(),
            base_colors
        ));
        // View (pan/zoom) change
        let zoomed = Range {
            start: view.start + 60,
            end: view.end,
        };
        assert!(plot.sync(
            Arc::clone(&t1),
            zoomed,
            4,
            false,
            1.0_f32.to_bits(),
            base_colors
        ));
        // Ticks change
        assert!(plot.sync(
            Arc::clone(&t1),
            zoomed,
            3,
            false,
            1.0_f32.to_bits(),
            base_colors
        ));
        // show_used change
        assert!(plot.sync(
            Arc::clone(&t1),
            zoomed,
            3,
            true,
            1.0_f32.to_bits(),
            base_colors
        ));
        // DPI / scale_factor change
        assert!(plot.sync(
            Arc::clone(&t1),
            zoomed,
            3,
            true,
            1.5_f32.to_bits(),
            base_colors
        ));
        // Each color channel independently (appearance/theme/accent change)
        let mut c_div = base_colors;
        c_div.divider = gpui::hsla(0.0, 0.0, 0.8, 0.2);
        assert!(plot.sync(Arc::clone(&t1), zoomed, 3, true, 1.5_f32.to_bits(), c_div));
        let mut c_acc = c_div;
        c_acc.accent = gpui::hsla(0.3, 0.7, 0.5, 1.0);
        assert!(plot.sync(Arc::clone(&t1), zoomed, 3, true, 1.5_f32.to_bits(), c_acc));
        let mut c_bg = c_acc;
        c_bg.card_background = gpui::hsla(0.0, 0.0, 0.95, 1.0);
        assert!(plot.sync(Arc::clone(&t1), zoomed, 3, true, 1.5_f32.to_bits(), c_bg));
        // Steady state again
        assert!(!plot.sync(Arc::clone(&t1), zoomed, 3, true, 1.5_f32.to_bits(), c_bg));

        // StaticPlotKey sensitivity to bounds origin/size.
        let b1 = Bounds::new(point(px(10.), px(20.)), gpui::size(px(280.), px(68.)));
        let b_origin = Bounds::new(point(px(10.), px(21.)), gpui::size(px(280.), px(68.)));
        let b_width = Bounds::new(point(px(10.), px(20.)), gpui::size(px(281.), px(68.)));
        let k1 = StaticPlotKey::new(t1.id, view, 4, b1, false);
        assert_ne!(k1, StaticPlotKey::new(t1.id, view, 4, b_origin, false));
        assert_ne!(k1, StaticPlotKey::new(t1.id, view, 4, b_width, false));

        // Account retain and hide clear.
        cache.timeline_for(key_claude, "weekly", &cycles_a).unwrap();
        assert_eq!(cache.entries.len(), 2);
        cache.retain(|p| p == ProviderId::primary(ProviderKind::Codex));
        assert_eq!(cache.entries.len(), 1);
        assert!(cache.entries.contains_key(&key_codex));
        cache.clear();
        assert!(cache.entries.is_empty());

        // Bounded eviction when many distinct cards are opened without hiding.
        for i in 0..(MAX_CACHED_PLOTS + 10) {
            let pid = ProviderId::new(ProviderKind::Codex, &format!("codex:{i}"));
            cache
                .timeline_for((pid, PopupSurface::HomeTab), "weekly", &cycles_a)
                .unwrap();
        }
        assert_eq!(cache.entries.len(), MAX_CACHED_PLOTS);
    }

    #[test]
    #[ignore]
    fn bench_history_plot_before_after() {
        use std::hint::black_box;
        use std::time::Instant;

        fn measure_us(iters: usize, mut f: impl FnMut()) -> f64 {
            let warmup = (iters / 10).max(5);
            for _ in 0..warmup {
                f();
            }
            let start = Instant::now();
            for _ in 0..iters {
                f();
            }
            start.elapsed().as_secs_f64() * 1_000_000.0 / iters as f64
        }

        fn legacy_date(at: i64) -> String {
            DateTime::from_timestamp(at, 0)
                .map(|d| d.with_timezone(&Local).format("%d.%m").to_string())
                .unwrap_or_default()
        }
        fn legacy_timestamp(at: i64, format: TimeFormat) -> String {
            format!("{}  {}", legacy_date(at), clock(at, format))
        }
        fn legacy_labels(
            samples: &[Sample],
            view: Range,
            width: f32,
            format: TimeFormat,
        ) -> Vec<String> {
            let span = view.end - view.start;
            let same_day = legacy_date(view.start) == legacy_date(view.end)
                && samples.first().is_some_and(|s| s.at == view.start)
                && samples.last().is_some_and(|s| s.at == view.end);
            let dates_only = span >= 2 * 86400;
            let label = |at| {
                if dates_only {
                    legacy_date(at)
                } else if same_day {
                    clock(at, format)
                } else {
                    legacy_timestamp(at, format)
                }
            };
            let max_ticks = if dates_only {
                let day = |at| {
                    DateTime::from_timestamp(at, 0).map(|t| t.with_timezone(&Local).date_naive())
                };
                day(view.start)
                    .zip(day(view.end))
                    .map_or(2, |(a, b)| (b - a).num_days() + 1)
            } else {
                span / 60 + 1
            };
            let minimum = match (dates_only, same_day, format) {
                (true, _, _) | (_, true, TimeFormat::Hour24) => 52.,
                (_, true, _) => 76.,
                (_, _, TimeFormat::Hour24) => 94.,
                _ => 120.,
            };
            let count = ((width / minimum) as usize)
                .clamp(2, 5)
                .min(max_ticks as usize);
            if count < 2 || width < 2. * minimum - 20. {
                return vec![label(view.end)];
            }
            let mut labels: Vec<_> = (0..count)
                .map(|i| label(Timeline::at(view, i as f32 / (count - 1) as f32)))
                .collect();
            labels.dedup();
            labels
        }
        fn legacy_inspect(
            samples: &[Sample],
            view: Range,
            x: f32,
            width: f32,
        ) -> (i64, Option<Sample>) {
            let at = Timeline::at(view, x);
            let i = samples.partition_point(|s| s.at <= at).saturating_sub(1);
            let current = samples[i];
            if let Some(reset) = samples
                .iter()
                .filter(|s| s.before_reset.is_some() && (view.start..=view.end).contains(&s.at))
                .min_by_key(|s| s.at.abs_diff(at))
                && (Timeline::x(view, reset.at) - x).abs() * width <= 4.
                && (x < 1. || reset.at == view.end)
            {
                return (reset.at, Some(*reset));
            }
            if at > current.at && samples.get(i + 1).is_some_and(|s| s.gap) {
                return (at, None);
            }
            (at, Some(current))
        }
        fn hover_rule_build(view: Range, bounds: Bounds<Pixels>, at: i64) -> Option<Path> {
            let mut rule = PathBuilder::stroke(px(1.));
            rule.move_to(plot_point(view, bounds, at, 0));
            rule.line_to(plot_point(view, bounds, at, 100));
            rule.build().ok()
        }
        fn legacy_frame(
            cycles: &[Cycle],
            view: Range,
            bounds: Bounds<Pixels>,
            width_plot: f32,
            fraction: f32,
            show_used: bool,
            format: TimeFormat,
        ) {
            let samples = legacy_samples(cycles);
            let labels = legacy_labels(&samples, view, width_plot, format);
            let ticks = labels.len();
            let (at, sample) = legacy_inspect(&samples, view, fraction, width_plot);
            let in_gap = legacy_inspect(&samples, view, 0., width_plot).1.is_none()
                && !samples
                    .iter()
                    .any(|s| (view.start..=view.end).contains(&s.at));
            let geo =
                legacy_build_static_geometry_from_samples(&samples, view, ticks, bounds, show_used);
            let rule = hover_rule_build(view, bounds, at);
            black_box((labels, sample, in_gap, geo.segments.len(), rule));
        }

        let bounds = Bounds::new(
            point(px(58.), px(120.)),
            gpui::size(px(280.), px(PLOT_HEIGHT)),
        );
        let width_plot = 280. - 2. * PAD;
        let fmt = TimeFormat::Hour24;
        let colors = PlotColors {
            divider: gpui::hsla(0.0, 0.0, 0.5, 0.2),
            accent: gpui::hsla(0.6, 0.8, 0.5, 1.0),
            card_background: gpui::hsla(0.0, 0.0, 0.1, 1.0),
        };
        let key = (
            ProviderId::primary(ProviderKind::Codex),
            PopupSurface::HomeTab,
        );

        println!("\n=== Quota History Plot CPU Benchmark (before vs after, release) ===");
        for (name, num_cycles, pts_per_cycle, iters_heavy, iters_light) in [
            (
                "small (1x150 = 150 pts)",
                1usize,
                150usize,
                500usize,
                5000usize,
            ),
            ("medium (7x250 = 1750 pts)", 7, 250, 200, 2000),
            ("large (7x1200 = 8400 pts)", 7, 1200, 50, 1000),
        ] {
            let cycles_a = synthetic_cycles(num_cycles, pts_per_cycle);
            let mut cycles_b = cycles_a.clone();
            if let Some(last) = cycles_b.last_mut().and_then(|c| c.points.last_mut()) {
                last.1 = last.1.saturating_add(1).min(100);
            }
            let timeline = Timeline::new(&cycles_a).unwrap();
            let full = timeline.full_range();
            let span = full.span();

            // 1. Hover (steady plot, moving pointer across 100 positions)
            let mut step = 0usize;
            let before_hover = measure_us(iters_heavy, || {
                let frac = (step % 100) as f32 / 99.;
                step += 1;
                legacy_frame(&cycles_a, full, bounds, width_plot, frac, false, fmt);
            });

            let mut cache = HistoryPlotCache::default();
            let tl = cache.timeline_for(key, "weekly", &cycles_a).unwrap();
            let ticks0 = tl.labels(full, width_plot, fmt).len();
            let mut plot = HistoryPlot {
                timeline: Arc::clone(&tl),
                view: full,
                ticks: ticks0,
                show_used: false,
                scale_factor_bits: 1.0_f32.to_bits(),
                colors,
                geometry: Rc::new(RefCell::new(Some((
                    StaticPlotKey::new(tl.id, full, ticks0, bounds, false),
                    StaticPlotGeometry::build(&tl, full, ticks0, bounds, false),
                )))),
            };
            step = 0;
            let after_hover = measure_us(iters_light, || {
                let frac = (step % 100) as f32 / 99.;
                step += 1;
                let tl = cache.timeline_for(key, "weekly", &cycles_a).unwrap();
                let labels = tl.labels(full, width_plot, fmt);
                let ticks = labels.len();
                let (at, sample) = tl.inspect(full, frac, width_plot);
                let in_gap = tl.in_gap(full, width_plot);
                let changed = plot.sync(
                    Arc::clone(&tl),
                    full,
                    ticks,
                    false,
                    1.0_f32.to_bits(),
                    colors,
                );
                debug_assert!(!changed);
                let rule = hover_rule_build(full, bounds, at);
                black_box((labels, sample, in_gap, changed, rule));
            });

            // 1b. Fade / theme-color repaint (uncached view, StaticPlotGeometry hit)
            step = 0;
            let after_fade_or_theme = measure_us(iters_light, || {
                let frac = (step % 100) as f32 / 99.;
                step += 1;
                let tl = cache.timeline_for(key, "weekly", &cycles_a).unwrap();
                let labels = tl.labels(full, width_plot, fmt);
                let ticks = labels.len();
                let (at, sample) = tl.inspect(full, frac, width_plot);
                let in_gap = tl.in_gap(full, width_plot);
                let geo_key = StaticPlotKey::new(tl.id, full, ticks, bounds, false);
                let slot = plot.geometry.borrow();
                let seg_count = match slot.as_ref() {
                    Some((k, geo)) if *k == geo_key => geo.segments.len(),
                    _ => panic!("expected StaticPlotGeometry hit"),
                };
                let rule = hover_rule_build(full, bounds, at);
                black_box((labels, sample, in_gap, seg_count, rule));
            });

            // 2. Changed series / poll update (alternating cycles_a / cycles_b)
            step = 0;
            let before_changed = measure_us(iters_heavy, || {
                let c = if step.is_multiple_of(2) {
                    &cycles_a
                } else {
                    &cycles_b
                };
                step += 1;
                legacy_frame(c, full, bounds, width_plot, 0.5, false, fmt);
            });
            step = 0;
            let after_changed = measure_us(iters_heavy, || {
                let c = if step.is_multiple_of(2) {
                    &cycles_a
                } else {
                    &cycles_b
                };
                step += 1;
                let tl = cache.timeline_for(key, "weekly", c).unwrap();
                let labels = tl.labels(full, width_plot, fmt);
                let ticks = labels.len();
                let (at, sample) = tl.inspect(full, 0.5, width_plot);
                let in_gap = tl.in_gap(full, width_plot);
                let changed = plot.sync(
                    Arc::clone(&tl),
                    full,
                    ticks,
                    false,
                    1.0_f32.to_bits(),
                    colors,
                );
                let geo = StaticPlotGeometry::build(&tl, full, ticks, bounds, false);
                let rule = hover_rule_build(full, bounds, at);
                black_box((labels, sample, in_gap, changed, geo.segments.len(), rule));
            });

            // 3. Pan (50% zoomed window sliding across timeline)
            let pan_span = (span / 2).max(900);
            let pan_max = (span - pan_span).max(1);
            step = 0;
            let before_pan = measure_us(iters_heavy, || {
                let off = ((step % 50) as i64 * pan_max) / 49;
                let view = Range {
                    start: full.start + off,
                    end: full.start + off + pan_span,
                };
                step += 1;
                legacy_frame(&cycles_a, view, bounds, width_plot, 0.5, false, fmt);
            });
            let _ = cache.timeline_for(key, "weekly", &cycles_a).unwrap();
            step = 0;
            let after_pan = measure_us(iters_heavy, || {
                let off = ((step % 50) as i64 * pan_max) / 49;
                let view = Range {
                    start: full.start + off,
                    end: full.start + off + pan_span,
                };
                step += 1;
                let tl = cache.timeline_for(key, "weekly", &cycles_a).unwrap();
                let labels = tl.labels(view, width_plot, fmt);
                let ticks = labels.len();
                let (at, sample) = tl.inspect(view, 0.5, width_plot);
                let in_gap = tl.in_gap(view, width_plot);
                let geo = StaticPlotGeometry::build(&tl, view, ticks, bounds, false);
                let rule = hover_rule_build(view, bounds, at);
                black_box((labels, sample, in_gap, geo.segments.len(), rule));
            });

            // 4. Zoom (varying zoom fraction 20%..100%)
            step = 0;
            let before_zoom = measure_us(iters_heavy, || {
                let k = (step % 20) as i64;
                let zspan = ((span * (20 + k * 4)) / 100).max(900).min(span);
                let view = Range {
                    start: full.end - zspan,
                    end: full.end,
                };
                step += 1;
                legacy_frame(&cycles_a, view, bounds, width_plot, 0.5, false, fmt);
            });
            step = 0;
            let after_zoom = measure_us(iters_heavy, || {
                let k = (step % 20) as i64;
                let zspan = ((span * (20 + k * 4)) / 100).max(900).min(span);
                let view = Range {
                    start: full.end - zspan,
                    end: full.end,
                };
                step += 1;
                let tl = cache.timeline_for(key, "weekly", &cycles_a).unwrap();
                let labels = tl.labels(view, width_plot, fmt);
                let ticks = labels.len();
                let (at, sample) = tl.inspect(view, 0.5, width_plot);
                let in_gap = tl.in_gap(view, width_plot);
                let geo = StaticPlotGeometry::build(&tl, view, ticks, bounds, false);
                let rule = hover_rule_build(view, bounds, at);
                black_box((labels, sample, in_gap, geo.segments.len(), rule));
            });

            println!("\n[{name}]");
            println!(
                "  hover (cached static):  before={before_hover:8.2} us -> after={after_hover:8.2} us ({:.1}x)",
                before_hover / after_hover
            );
            println!(
                "  fade/theme (geo hit):   before={before_hover:8.2} us -> after={after_fade_or_theme:8.2} us ({:.1}x)",
                before_hover / after_fade_or_theme
            );
            println!(
                "  changed series/poll:    before={before_changed:8.2} us -> after={after_changed:8.2} us ({:.2}x)",
                before_changed / after_changed
            );
            println!(
                "  pan (50% window):       before={before_pan:8.2} us -> after={after_pan:8.2} us ({:.2}x)",
                before_pan / after_pan
            );
            println!(
                "  zoom (20%..100% span):  before={before_zoom:8.2} us -> after={after_zoom:8.2} us ({:.2}x)",
                before_zoom / after_zoom
            );
        }
    }
}
