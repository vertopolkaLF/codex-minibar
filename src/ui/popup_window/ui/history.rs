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
use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Bounds, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Path,
    PathBuilder, Pixels, Point, SharedString, StatefulInteractiveElement, Styled, Window, canvas,
    div, point, px,
};
use std::{cell::RefCell, rc::Rc};

fn date(at: i64) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|d| d.with_timezone(&Local).format("%d.%m").to_string())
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
    format!("{}  {}", date(at), clock(at, format))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    at: i64,
    used: u8,
    since: i64,
    before_reset: Option<u8>,
    gap: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Timeline {
    samples: Vec<Sample>,
    start: i64,
    end: i64,
}

impl Timeline {
    fn new(cycles: &[Cycle]) -> Option<Self> {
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
            start: samples.first()?.at,
            end: samples.last()?.at,
            samples,
        })
    }

    // Clip steps to the time range before painting. Edge points carry the
    // original change time but never create a reset or fill an offline gap.
    fn visible_samples(&self) -> Vec<Sample> {
        let start = self.samples.partition_point(|s| s.at < self.start);
        let end = self.samples.partition_point(|s| s.at <= self.end);
        let mut visible = Vec::with_capacity(end - start + 2);
        let edge = |at, sample: Sample| Sample {
            at,
            before_reset: None,
            gap: false,
            ..sample
        };
        if start > 0
            && let Some(next) = self.samples.get(start)
            && next.at > self.start
            && !next.gap
        {
            visible.push(edge(self.start, self.samples[start - 1]));
        }
        visible.extend_from_slice(&self.samples[start..end]);
        if end > 0
            && self.samples[end - 1].at < self.end
            && self.samples.get(end).is_some_and(|next| !next.gap)
        {
            visible.push(edge(self.end, self.samples[end - 1]));
        }
        visible
    }

    fn x(&self, at: i64) -> f32 {
        if self.start == self.end {
            return 1.;
        }
        (at - self.start) as f32 / (self.end - self.start) as f32
    }

    fn at(&self, x: f32) -> i64 {
        self.start + (f64::from(x.clamp(0., 1.)) * (self.end - self.start) as f64).round() as i64
    }

    fn labels(&self, width: f32, format: TimeFormat) -> Vec<String> {
        let span = self.end - self.start;
        // A zoomed day can be anywhere in the history. Keep its date visible.
        let same_day = date(self.start) == date(self.end)
            && self.samples.first().is_some_and(|s| s.at == self.start)
            && self.samples.last().is_some_and(|s| s.at == self.end);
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
            day(self.start)
                .zip(day(self.end))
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
            return vec![label(self.end)];
        }
        let mut labels: Vec<_> = (0..count)
            .map(|i| label(self.at(i as f32 / (count - 1) as f32)))
            .collect();
        labels.dedup();
        labels
    }

    // The line is a step function: between retained changes only the last
    // known percentage is available. Snap to reset markers within a few DIP.
    fn inspect(&self, x: f32, width: f32) -> (i64, Option<Sample>) {
        let at = self.at(x);
        let i = self
            .samples
            .partition_point(|s| s.at <= at)
            .saturating_sub(1);
        let current = self.samples[i];
        if let Some(reset) = self
            .samples
            .iter()
            .filter(|s| s.before_reset.is_some() && (self.start..=self.end).contains(&s.at))
            .min_by_key(|s| s.at.abs_diff(at))
            && (self.x(reset.at) - x).abs() * width <= 4.
            && (x < 1. || reset.at == self.end)
        {
            return (reset.at, Some(*reset));
        }
        if at > current.at && self.samples.get(i + 1).is_some_and(|s| s.gap) {
            return (at, None);
        }
        (at, Some(current))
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

/// Bounded cache of immutable static plot geometry (no colors), keyed per
/// visible history card and dropped whenever the popup hides.
const MAX_CACHED_PLOTS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlotGeometryKey {
    timeline: Timeline,
    ticks: usize,
    show_used: bool,
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
}

impl PlotGeometryKey {
    fn new(timeline: Timeline, ticks: usize, show_used: bool, bounds: Bounds<Pixels>) -> Self {
        Self {
            timeline,
            ticks,
            show_used,
            origin_x: f32::from(bounds.origin.x).to_bits(),
            origin_y: f32::from(bounds.origin.y).to_bits(),
            width: f32::from(bounds.size.width).to_bits(),
            height: f32::from(bounds.size.height).to_bits(),
        }
    }

    fn matches(
        &self,
        timeline: &Timeline,
        ticks: usize,
        show_used: bool,
        bounds: Bounds<Pixels>,
    ) -> bool {
        self.ticks == ticks
            && self.show_used == show_used
            && self.origin_x == f32::from(bounds.origin.x).to_bits()
            && self.origin_y == f32::from(bounds.origin.y).to_bits()
            && self.width == f32::from(bounds.size.width).to_bits()
            && self.height == f32::from(bounds.size.height).to_bits()
            && self.timeline == *timeline
    }
}

enum PlotSegment {
    Singleton(Point<Pixels>),
    AreaLine {
        area: Option<Path>,
        line: Option<Path>,
    },
}

struct ResetMarker {
    center: Point<Pixels>,
    jump: Option<Path>,
}

struct PlotGeometry {
    guides: Option<Path>,
    segments: Vec<PlotSegment>,
    resets: Vec<ResetMarker>,
    end_dot: Option<Point<Pixels>>,
}

impl PlotGeometry {
    fn build(timeline: &Timeline, ticks: usize, bounds: Bounds<Pixels>, show_used: bool) -> Self {
        let pos = |at, value: u8| {
            point(
                bounds.origin.x + px(PAD) + (bounds.size.width - px(2. * PAD)) * timeline.x(at),
                bounds.origin.y
                    + px(8.)
                    + (bounds.size.height - px(16.)) * (1. - f32::from(value) / 100.),
            )
        };
        let value = |s: &Sample| displayed(s.used, show_used);
        let mut guides = PathBuilder::stroke(px(1.));
        for y in [0, 50, 100] {
            let right = pos(timeline.end, y);
            guides.move_to(point(bounds.origin.x + px(PAD), right.y));
            guides.line_to(right);
        }
        for i in 1..ticks.saturating_sub(1) {
            let at = timeline.at(i as f32 / (ticks - 1) as f32);
            guides.move_to(pos(at, 0));
            guides.line_to(pos(at, 100));
        }
        let guides = guides.build().ok();

        let visible = timeline.visible_samples();
        let mut segments = Vec::new();
        let mut remaining = visible.as_slice();
        while let Some(first) = remaining.first() {
            let len = remaining.iter().skip(1).take_while(|s| !s.gap).count() + 1;
            let (segment, rest) = remaining.split_at(len);
            remaining = rest;
            let last = &segment[len - 1];
            if len == 1 {
                segments.push(PlotSegment::Singleton(pos(first.at, value(first))));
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
            segments.push(PlotSegment::AreaLine {
                area: area.build().ok(),
                line: line.build().ok(),
            });
        }

        let mut resets = Vec::new();
        for s in &visible {
            if let Some(before) = s.before_reset {
                let center = pos(s.at, value(s));
                // Even after an offline gap, show the jump at the first observed
                // reset. Keep the gap itself empty rather than inventing readings.
                let jump = if s.gap || s.at == timeline.start {
                    let mut jump = PathBuilder::stroke(px(1.7));
                    jump.move_to(pos(s.at, displayed(before, show_used)));
                    jump.line_to(center);
                    jump.build().ok()
                } else {
                    None
                };
                resets.push(ResetMarker { center, jump });
            }
        }

        let end_dot = timeline
            .samples
            .last()
            .filter(|s| s.at == timeline.end)
            .map(|last| pos(last.at, value(last)));

        Self {
            guides,
            segments,
            resets,
            end_dot,
        }
    }
}

struct CachedPlot {
    key: PlotGeometryKey,
    geometry: PlotGeometry,
}

type PlotSlot = Rc<RefCell<Option<CachedPlot>>>;

#[derive(Default)]
pub(in super::super) struct HistoryPlotCache {
    slots: Vec<(u64, PlotSlot)>,
}

impl HistoryPlotCache {
    pub(in super::super) fn clear(&mut self) {
        self.slots.clear();
    }

    fn slot(&mut self, card_key: u64) -> PlotSlot {
        if let Some(pos) = self.slots.iter().position(|(key, _)| *key == card_key) {
            let entry = self.slots.remove(pos);
            let slot = Rc::clone(&entry.1);
            self.slots.push(entry);
            return slot;
        }
        if self.slots.len() >= MAX_CACHED_PLOTS {
            self.slots.remove(0);
        }
        let slot = Rc::new(RefCell::new(None));
        self.slots.push((card_key, Rc::clone(&slot)));
        slot
    }
}

fn get_or_build_geometry(
    slot: &mut Option<CachedPlot>,
    timeline: Timeline,
    ticks: usize,
    bounds: Bounds<Pixels>,
    show_used: bool,
) -> (&PlotGeometry, bool) {
    if slot
        .as_ref()
        .is_some_and(|cached| cached.key.matches(&timeline, ticks, show_used, bounds))
    {
        return (&slot.as_ref().unwrap().geometry, true);
    }
    let geometry = PlotGeometry::build(&timeline, ticks, bounds, show_used);
    let key = PlotGeometryKey::new(timeline, ticks, show_used, bounds);
    (&slot.insert(CachedPlot { key, geometry }).geometry, false)
}

fn paint_timeline(
    timeline: Timeline,
    ticks: usize,
    bounds: Bounds<Pixels>,
    hover: Option<(i64, Option<Sample>)>,
    show_used: bool,
    p: &super::theme::Palette,
    cache: &PlotSlot,
    window: &mut Window,
) {
    let (start, end) = (timeline.start, timeline.end);
    let dot = |window: &mut Window, center: Point<Pixels>, r: f32, color| {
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
    };
    let mut slot = cache.borrow_mut();
    let (geometry, _) = get_or_build_geometry(&mut slot, timeline, ticks, bounds, show_used);
    if let Some(path) = &geometry.guides {
        window.paint_path(path.clone(), p.divider);
    }
    for segment in &geometry.segments {
        match segment {
            PlotSegment::Singleton(center) => dot(window, *center, 2.5, p.accent),
            PlotSegment::AreaLine { area, line } => {
                if let Some(path) = area {
                    window.paint_path(
                        path.clone(),
                        gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(p.accent.opacity(0.22), 0.),
                            gpui::linear_color_stop(p.accent.opacity(0.015), 1.),
                        ),
                    );
                }
                if let Some(path) = line {
                    window.paint_path(path.clone(), p.accent);
                }
            }
        }
    }
    for reset in &geometry.resets {
        if let Some(path) = &reset.jump {
            window.paint_path(path.clone(), p.accent);
        }
        dot(window, reset.center, 3.5, p.accent);
        dot(window, reset.center, 1.9, p.card_background);
    }
    if let Some(center) = geometry.end_dot {
        dot(window, center, 3., p.accent);
    }
    drop(slot);
    if let Some((at, sample)) = hover {
        let x = if start == end {
            1.
        } else {
            (at - start) as f32 / (end - start) as f32
        };
        let pos = |value: u8| {
            point(
                bounds.origin.x + px(PAD) + (bounds.size.width - px(2. * PAD)) * x,
                bounds.origin.y
                    + px(8.)
                    + (bounds.size.height - px(16.)) * (1. - f32::from(value) / 100.),
            )
        };
        let mut rule = PathBuilder::stroke(px(1.));
        rule.move_to(pos(0));
        rule.line_to(pos(100));
        if let Ok(path) = rule.build() {
            window.paint_path(path, p.text_secondary);
        }
        if let Some(s) = sample {
            let center = pos(displayed(s.used, show_used));
            dot(window, center, 4., p.text_primary);
            dot(window, center, 2.5, p.accent);
        }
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
        if entries.is_empty() {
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
        let fade = self
            .fx
            .value(fx::key(("quota-history-fade", card_key)), 1.0, fx::FAST);
        let graph_id = fx::key(("quota-timeline", card_key, &series.id));
        let Some(mut timeline) = Timeline::new(cycles) else {
            return div().into_any_element();
        };
        let key: ZoomKey = (provider, graph_id);
        let full = Range {
            start: timeline.start,
            end: timeline.end,
        };
        let view = self.history_zoom.shown(key, full, &mut self.fx);
        timeline.start = view.start;
        timeline.end = view.end;
        let width_plot = (width - AXIS_WIDTH - PAD * 2.).max(1.);
        let labels = timeline.labels(width_plot, time_format);
        let tick_count = labels.len();
        let mut hover = None;
        let top_center = match self.tip.as_mut() {
            Some(tip) if tip.owner == graph_id => match &mut tip.content {
                TipContent::AboveCard {
                    text,
                    top_center,
                    fraction,
                } => {
                    let (at, sample) = timeline.inspect(*fraction, width_plot);
                    *text = detail(at, sample, show_used, time_format).into();
                    hover = Some((at, sample));
                    top_center.clone()
                }
                _ => Default::default(),
            },
            _ => Default::default(),
        };
        let paint_hit = std::rc::Rc::new(std::cell::Cell::new(None::<gpui::Bounds<gpui::Pixels>>));
        let hit = paint_hit.clone();
        let fraction_at = move |position: gpui::Point<gpui::Pixels>| {
            let bounds = hit.get()?;
            let x = f32::from(position.x - bounds.origin.x) - PAD;
            Some((x / (f32::from(bounds.size.width) - 2. * PAD).max(1.)).clamp(0., 1.))
        };
        let wheel_at = fraction_at.clone();
        let pinch_at = fraction_at.clone();
        let press_at = fraction_at.clone();
        let in_gap = timeline.inspect(0., width_plot).1.is_none()
            && !timeline
                .samples
                .iter()
                .any(|s| (view.start..=view.end).contains(&s.at));
        let anchor = top_center.clone();
        let palette = p.clone();
        let plot_cache = self.history_plots.slot(card_key);
        let plot = canvas(
            move |bounds, _, _| paint_hit.set(Some(bounds)),
            move |bounds, _, window, _| {
                paint_timeline(
                    timeline,
                    tick_count,
                    bounds,
                    hover,
                    show_used,
                    &palette,
                    &plot_cache,
                    window,
                )
            },
        )
        .w_full()
        .h(px(PLOT_HEIGHT))
        .flex_none();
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
                    .child(plot)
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
        assert_eq!(plot.x(200), 0.95);
        let (at, sample) = plot.inspect(0.3, 300.);
        assert_eq!(at, 70);
        let used = sample.unwrap().used;
        assert_eq!(displayed(used, false), 95);
        assert_eq!(displayed(used, true), 5);
        let (at, sample) = plot.inspect(0.94, 300.);
        assert_eq!(at, 200);
        assert_eq!(sample.unwrap().before_reset, Some(90));
        assert_eq!(sample.unwrap().used, 0);
        let reset = detail(at, sample, false, TimeFormat::Hour24);
        assert!(reset.contains("100%") && reset.contains("10%"));
        let spent = detail(at, sample, true, TimeFormat::Hour24);
        assert!(spent.contains("0%") && spent.contains("90%"));
        assert_eq!(plot.inspect(1., 300.).1.unwrap().used, 12);
    }

    #[test]
    fn zoom_clips_steps_and_keeps_the_reset_after_missing_data() {
        let mut plot = Timeline::new(&[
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
        plot.start = 2000;
        plot.end = 4500;
        let visible = plot.visible_samples();
        assert_eq!(visible.len(), 2);
        assert!(visible[0].gap);
        assert_eq!(visible[0].before_reset, Some(99));
        assert_eq!(visible[0].at, 4000);
        assert_eq!(visible[1].at, 4500);
        assert_eq!(visible[1].before_reset, None);
        assert!(plot.inspect(0.5, 280.).1.is_none());
        assert_eq!(plot.inspect(0.8, 280.).1.unwrap().before_reset, Some(99));

        plot.start = 4100;
        plot.end = 4900;
        let visible = plot.visible_samples();
        assert_eq!(visible.len(), 2);
        assert!(
            visible
                .iter()
                .all(|s| s.since == 4000 && s.before_reset.is_none())
        );
        assert_eq!(plot.inspect(0., 280.).0, 4100);
        assert!(
            plot.labels(280., TimeFormat::Hour24)
                .iter()
                .all(|s| s.contains('.'))
        );
        plot.start = 2000;
        plot.end = 3000;
        assert!(plot.visible_samples().is_empty());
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
        assert!(plot.inspect(0.5, 300.).1.is_none());
        let single = Timeline::new(&cycles[..1]).unwrap();
        assert_eq!(single.x(10), 1.);
        assert_eq!(single.labels(300., TimeFormat::Hour24).len(), 1);
        assert_eq!(single.inspect(0.5, 300.).1.unwrap().used, 99);
    }

    #[test]
    fn axis_never_mixes_bare_dates_with_bare_times() {
        let labels = |start, last, format| {
            Timeline::new(&[Cycle {
                reset: last + 60,
                last,
                points: vec![(start, 0)],
            }])
            .unwrap()
            .labels(300., format)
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

    fn geometry_signature(geometry: &PlotGeometry) -> String {
        let mut out = format!("g:{:?}|e:{:?}", geometry.guides, geometry.end_dot);
        for segment in &geometry.segments {
            match segment {
                PlotSegment::Singleton(center) => out.push_str(&format!("|s:{center:?}")),
                PlotSegment::AreaLine { area, line } => {
                    out.push_str(&format!("|a:{area:?}|l:{line:?}"));
                }
            }
        }
        for reset in &geometry.resets {
            out.push_str(&format!("|r:{:?}:{:?}", reset.center, reset.jump));
        }
        out
    }

    #[test]
    fn geometry_cache_preserves_exact_paths_and_invalidates_every_input() {
        let cycles_a = [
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
        ];
        let mut cycles_b = cycles_a.clone();
        cycles_b[1].points[1].1 = 42;
        let mut cycles_ts = cycles_a.clone();
        cycles_ts[2].points[0].0 = 7205;

        let base = Timeline::new(&cycles_a).unwrap();
        let b0 = Bounds::new(
            point(px(12.), px(48.)),
            gpui::size(px(280.), px(PLOT_HEIGHT)),
        );
        let b_moved = Bounds::new(
            point(px(12.), px(52.)),
            gpui::size(px(280.), px(PLOT_HEIGHT)),
        );
        let b_resized = Bounds::new(
            point(px(12.), px(48.)),
            gpui::size(px(240.), px(PLOT_HEIGHT)),
        );

        let mut cache = HistoryPlotCache::default();
        let slot = cache.slot(1);
        let check = |timeline: &Timeline,
                     ticks: usize,
                     bounds: Bounds<Pixels>,
                     show_used: bool,
                     expected_hit: bool| {
            let expected =
                geometry_signature(&PlotGeometry::build(timeline, ticks, bounds, show_used));
            let mut guard = slot.borrow_mut();
            let (cached, hit) =
                get_or_build_geometry(&mut guard, timeline.clone(), ticks, bounds, show_used);
            assert_eq!(hit, expected_hit);
            assert_eq!(geometry_signature(cached), expected);
        };

        // Initial build misses; repeated hover/theme/fade repaints hit with identical paths.
        check(&base, 4, b0, false, false);
        check(&base, 4, b0, false, true);

        // Zoom and pan invalidate and produce exact geometry, including reset jump at view start.
        let mut zoomed = base.clone();
        zoomed.start = 4000;
        zoomed.end = 7500;
        check(&zoomed, 4, b0, false, false);
        check(&zoomed, 4, b0, false, true);

        let mut panned = zoomed.clone();
        panned.start = 2000;
        panned.end = 4500;
        check(&panned, 4, b0, false, false);

        // Changing series value or timestamp invalidates via exact Timeline equality.
        check(&Timeline::new(&cycles_b).unwrap(), 4, b0, false, false);
        check(&Timeline::new(&cycles_ts).unwrap(), 4, b0, false, false);

        // show_used, ticks, motion (origin shift), and resize invalidate.
        check(&base, 4, b0, false, false);
        check(&base, 4, b0, true, false);
        check(&base, 3, b0, true, false);
        check(&base, 3, b_moved, true, false);
        check(&base, 3, b_resized, true, false);
        check(&base, 3, b_resized, true, true);

        // Multiple visible charts do not thrash each other, cache stays bounded, hide clears.
        let other = cache.slot(2);
        {
            let mut guard = other.borrow_mut();
            assert!(!get_or_build_geometry(&mut guard, base.clone(), 4, b0, false).1);
            assert!(get_or_build_geometry(&mut guard, base.clone(), 4, b0, false).1);
        }
        assert!(get_or_build_geometry(&mut slot.borrow_mut(), base.clone(), 3, b_resized, true).1);
        for key in 0..(MAX_CACHED_PLOTS as u64 + 5) {
            cache.slot(100 + key);
        }
        assert_eq!(cache.slots.len(), MAX_CACHED_PLOTS);
        cache.clear();
        assert!(cache.slots.is_empty());
    }
}
