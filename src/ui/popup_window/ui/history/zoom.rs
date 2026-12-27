//! Keep the requested time range independent of popup size and polling.
use super::{PopupRoot, ProviderId, fx};
use gpui::{
    Context, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px,
};
use std::collections::HashMap;

const MIN_SPAN: i64 = 15 * 60;
pub(super) type ZoomKey = (ProviderId, u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Range {
    pub start: i64,
    pub end: i64,
}

impl Range {
    pub(super) fn span(self) -> i64 {
        self.end - self.start
    }

    fn bounded(self, start: i64, span: i64) -> Self {
        let span = span.min(self.span());
        let start = start.clamp(self.start, self.end - span);
        Self {
            start,
            end: start + span,
        }
    }

    fn zoom(self, full: Self, fraction: f32, factor: f32) -> Self {
        let span = ((self.span() as f64 / f64::from(factor)).round() as i64)
            .max(MIN_SPAN)
            .min(full.span());
        // Round both cursor offsets exactly as Timeline::at does. Rounding
        // their difference instead can drift by one second at every step.
        let offset = |seconds: i64| (seconds as f64 * f64::from(fraction)).round() as i64;
        let shift = offset(self.span()) - offset(span);
        full.bounded(self.start + shift, span)
    }
}

#[derive(Default)]
pub(in super::super) struct HistoryZoom {
    // An unpanned right edge tracks the latest poll. Historical views stay
    // anchored to absolute time while the underlying series grows.
    views: HashMap<ZoomKey, (i64, Option<i64>)>,
    drag: Option<(ZoomKey, f32, Range)>,
}

impl HistoryZoom {
    pub(in super::super) fn retain(&mut self, same_account: impl Fn(ProviderId) -> bool) {
        self.views
            .retain(|(provider, _), _| same_account(*provider));
        if self
            .drag
            .is_some_and(|((provider, _), _, _)| !same_account(provider))
        {
            self.end_drag();
        }
    }

    pub(in super::super) fn end_drag(&mut self) {
        self.drag = None;
    }

    pub(super) fn dragging(&self, key: ZoomKey) -> bool {
        self.drag.is_some_and(|(owner, ..)| owner == key)
    }

    fn target(&self, key: ZoomKey, full: Range) -> Range {
        self.views.get(&key).map_or(full, |&(span, end)| {
            full.bounded(end.unwrap_or(full.end) - span, span)
        })
    }

    fn set(&mut self, key: ZoomKey, full: Range, view: Range) {
        if view == full {
            self.views.remove(&key);
        } else {
            self.views.insert(
                key,
                (view.span(), (view.end < full.end).then_some(view.end)),
            );
        }
    }

    pub(super) fn change(&mut self, key: ZoomKey, full: Range, at: f32, factor: f32) {
        self.end_drag();
        let next = self.target(key, full).zoom(full, at, factor);
        self.set(key, full, next);
    }

    pub(super) fn press(&mut self, key: ZoomKey, full: Range, shown: Range, x: f32, double: bool) {
        self.end_drag();
        if double {
            if self.target(key, full) == full {
                self.change(key, full, x, 2.);
            } else {
                self.views.remove(&key);
            }
        } else if shown != full {
            self.drag = Some((key, x, shown));
            self.set(key, full, shown);
        }
    }

    pub(super) fn pan(&mut self, key: ZoomKey, full: Range, x: f32) {
        if let Some((owner, origin, view)) = self.drag
            && owner == key
        {
            let shift = ((origin - x) * view.span() as f32).round() as i64;
            self.set(key, full, full.bounded(view.start + shift, view.span()));
        }
    }

    pub(super) fn shown(&self, key: ZoomKey, full: Range, fx: &mut fx::Fx) -> Range {
        let target = self.target(key, full);
        // Animate offsets in seconds, avoiding precision loss from absolute Unix time.
        let mut offset = |name: &'static str, seconds: i64| {
            let id = fx::key((name, key.1));
            if self.dragging(key) {
                fx.snap(id, seconds as f32);
            }
            fx.value(id, seconds as f32, fx::FAST).round() as i64
        };
        let left = offset("quota-zoom-left", target.start - full.start);
        let right = offset("quota-zoom-right", full.end - target.end);
        full.bounded(
            full.start + left,
            (full.span() - left - right).max(MIN_SPAN),
        )
    }
}

impl PopupRoot {
    pub(super) fn history_buttons(
        &mut self,
        key: ZoomKey,
        full: Range,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let view = self.history_zoom.target(key, full);
        let mut buttons = div().flex().flex_row().gap(px(1.));
        for (icon, label, factor, enabled) in [
            ("fluent-subtract", "quota-zoom-out", 0.5, view != full),
            ("fluent-add", "quota-zoom-in", 2., view.span() > MIN_SPAN),
        ] {
            let id = fx::key((label, key.1));
            let hover = self.fx.toggle(id, enabled && self.hovered(id), fx::FASTER);
            let p = &self.palette;
            let mut button = div()
                .id(super::eid(format!("quota-zoom-{id}")))
                .size(px(21.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(p.control_radius))
                .bg(p.subtle_fill.opacity(hover))
                .child(crate::ui::gui::mark::icon(
                    icon,
                    14.,
                    if enabled {
                        p.text_primary
                    } else {
                        p.text_tertiary.opacity(0.55)
                    },
                ))
                .on_hover(
                    self.hover_listener(
                        id,
                        Some(
                            format!(
                                "{}\n{}",
                                crate::i18n::tr(label),
                                crate::i18n::tr("quota-zoom-help")
                            )
                            .into(),
                        ),
                        cx,
                    ),
                );
            if enabled {
                button = button
                    .cursor_pointer()
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
                        cx.stop_propagation();
                        // Start at the newest samples, then zoom around the visible center.
                        let at = if view.end == full.end { 1. } else { 0.5 };
                        this.history_zoom.change(key, full, at, factor);
                        cx.notify();
                    }));
            }
            buttons = buttons.child(button);
        }
        buttons
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::registry::ProviderKind;

    const FULL: Range = Range {
        start: 1_800_000_000,
        end: 1_800_086_400,
    };
    const KEY: ZoomKey = (ProviderId::primary(ProviderKind::Codex), 12);

    #[test]
    fn cursor_anchor_is_stable_at_both_edges_and_in_the_middle() {
        for x in [0., 0.25, 0.5, 1.] {
            let mut view = FULL;
            for _ in 0..10 {
                view = view.zoom(FULL, x, 2.);
                assert_eq!(
                    view.start + (view.span() as f32 * x).round() as i64,
                    FULL.start + (FULL.span() as f32 * x) as i64
                );
            }
            assert_eq!(view.span(), MIN_SPAN);
            assert_eq!(view.zoom(FULL, x, 128.), view);
            assert_eq!(view.zoom(FULL, x, 0.001), FULL);
        }
        let short = Range { start: 10, end: 11 };
        assert_eq!(short.zoom(short, 1., 2.), short);
    }

    #[test]
    fn drag_clamps_tracks_live_edge_and_keeps_each_chart_independent() {
        let mut zoom = HistoryZoom::default();
        zoom.change(KEY, FULL, 1., 2.);
        let latest = zoom.target(KEY, FULL);
        assert_eq!(latest.end, FULL.end);
        let poll = Range {
            end: FULL.end + 90,
            ..FULL
        };
        assert_eq!(zoom.target(KEY, poll).end, poll.end);
        assert_eq!(zoom.target((KEY.0, 13), poll), poll);
        zoom.press(KEY, FULL, latest, 0., false);
        zoom.pan(KEY, FULL, 1.);
        zoom.end_drag();
        let first = zoom.target(KEY, poll);
        assert_eq!(first.start, FULL.start);
        assert_eq!(first.end, latest.start);
        zoom.press(KEY, poll, first, 0.75, true);
        assert_eq!(zoom.target(KEY, poll), poll);
        zoom.press(KEY, poll, poll, 0.75, true);
        assert_ne!(zoom.target(KEY, poll), poll);
        zoom.retain(|_| false);
        assert_eq!(zoom.target(KEY, poll), poll);
    }
}
