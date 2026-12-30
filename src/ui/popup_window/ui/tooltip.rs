//! Popup-owned tooltips.
//!
//! GPUI's built-in tooltips clamp to the window, but this window is a large
//! transparent host whose visible capsule is region-clipped. Tooltips are
//! therefore drawn inside the capsule and clamped to it, so they are never
//! cut off by the region or the monitor edge.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, Context, FontWeight, Hsla, IntoElement, ParentElement, Pixels, Point, SharedString,
    Styled, Window, div, px,
};

use super::{
    components::{self, caption, nowrap},
    root::PopupRoot,
};
use crate::ui::gui::fx;

pub(super) const TOOLTIP_DELAY: Duration = Duration::from_millis(500);
const EDGE_INSET: f32 = 6.0;
const CURSOR_GAP: f32 = 12.0;
const TEXT_MAX_WIDTH: f32 = 300.0;

#[derive(Clone, Debug)]
pub(super) enum ActivityTip {
    Usage {
        title: String,
        total: String,
        cost: String,
        requests: String,
        series: Vec<(&'static str, String, Hsla)>,
    },
    Models {
        title: String,
        metric: String,
        rows: Vec<(String, String, Hsla)>,
        footer: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct ChartTip {
    pub(super) title: String,
    /// `(icon, label, amount, icon color)` for each visible provider.
    pub(super) rows: Vec<(&'static str, String, String, Hsla)>,
    pub(super) total: String,
    pub(super) page: usize,
}

impl ChartTip {
    fn page_size(height: f32) -> usize {
        (((height - 2.0 * EDGE_INSET - 90.0) / 22.0).floor() as usize).max(1)
    }

    pub(super) fn scroll(&mut self, height: f32, delta: f32) -> bool {
        let pages = self.rows.len().div_ceil(Self::page_size(height));
        if pages <= 1 || delta == 0.0 {
            return false;
        }
        self.page = super::activity::next_page(self.page, pages, delta);
        true
    }

    fn show_page(&mut self, height: f32) {
        let size = Self::page_size(height);
        let pages = self.rows.len().div_ceil(size);
        if pages > 1 {
            let page = self.page.min(pages - 1);
            self.title = format!("{} ? {}/{}", self.title, page + 1, pages);
            self.rows.truncate((page + 1) * size);
            self.rows.drain(..page * size);
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum TipContent {
    Text(SharedString),
    AboveCard {
        text: SharedString,
        fraction: f32,
        top_center: Rc<Cell<Point<Pixels>>>,
    },
    Activity(ActivityTip),
    Chart(ChartTip),
}

pub(super) struct TipRequest {
    pub(super) owner: u64,
    pub(super) content: TipContent,
    /// Window coordinates of the pointer when the tip was requested.
    pub(super) anchor: Point<Pixels>,
    pub(super) since: Instant,
    pub(super) delayed: bool,
}

fn row(label: impl IntoElement, amount: String, color: Hsla) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(24.0))
        .w_full()
        .child(div().flex_1().min_w_0().child(label))
        .child(components::caption_strong(amount, color))
}

fn dot(color: Hsla) -> gpui::Div {
    div().size(px(6.0)).rounded(px(3.0)).flex_none().bg(color)
}

impl PopupRoot {
    /// Estimated tooltip size (DIP), used to clamp the bubble in the capsule.
    fn tip_size(&self, content: &TipContent, window: &Window) -> (f32, f32) {
        let measure = |text: &str, size: f32| {
            crate::ui::gui::measure_text(
                window.text_system(),
                self.palette.font_family.clone(),
                size,
                FontWeight::NORMAL,
                text,
            )
        };
        match content {
            TipContent::Text(text) | TipContent::AboveCard { text, .. } => {
                let mut widest = 0.0_f32;
                let mut wrapped = 0;
                for line in text.lines() {
                    let width = measure(line, 12.0);
                    widest = widest.max(width);
                    wrapped += (width / TEXT_MAX_WIDTH).ceil().max(1.0) as usize;
                }
                (
                    widest.min(TEXT_MAX_WIDTH) + 18.0,
                    wrapped.max(1) as f32 * 16.0 + 12.0,
                )
            }
            TipContent::Activity(ActivityTip::Usage { title, series, .. }) => (
                (measure(title, 14.0) + 32.0).max(230.0),
                16.0 + 20.0 + 10.0 + 44.0 + 7.0 + series.len() as f32 * 22.0 + 16.0,
            ),
            TipContent::Activity(ActivityTip::Models {
                title,
                rows,
                footer,
                ..
            }) => {
                let widest = rows
                    .iter()
                    .map(|(name, amount, _)| measure(name, 12.0) + measure(amount, 12.0))
                    .fold(0.0_f32, f32::max);
                (
                    (widest + 6.0 + 8.0 + 24.0 + 28.0)
                        .max(measure(title, 14.0) + 28.0)
                        .clamp(200.0, 330.0),
                    16.0 + 20.0
                        + 10.0
                        + 22.0
                        + rows.len().max(1) as f32 * 22.0
                        + if footer.is_some() { 16.0 } else { 0.0 },
                )
            }
            TipContent::Chart(chart) => {
                let widest = chart
                    .rows
                    .iter()
                    .map(|(_, label, amount, _)| measure(label, 12.0) + measure(amount, 12.0))
                    .fold(measure(&chart.total, 12.0) + 40.0, f32::max);
                (
                    (14.0 + 8.0 + widest + 24.0 + 28.0).max(measure(&chart.title, 14.0) + 28.0),
                    16.0 + 20.0 + 10.0 + (chart.rows.len() + 2) as f32 * 22.0,
                )
            }
        }
    }

    pub(super) fn render_tip(
        &mut self,
        capsule_width: f32,
        capsule_height: f32,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.kit.menus.any_open() {
            return None;
        }
        let tip = self.tip.as_ref()?;
        let ready = !tip.delayed || tip.since.elapsed() >= TOOLTIP_DELAY;
        let reveal = self
            .fx
            .toggle(fx::key(("tip", tip.owner, tip.since)), ready, fx::FAST);
        if !ready || reveal <= 0.001 {
            return None;
        }
        let mut content = tip.content.clone();
        if let TipContent::Chart(chart) = &mut content {
            chart.show_page(capsule_height);
        }
        let anchor = tip.anchor;
        let follows_cursor = !tip.delayed;
        let (width, height) = self.tip_size(&content, window);
        let width = width.min((capsule_width - 2.0 * EDGE_INSET).max(1.0));
        let above_card = matches!(content, TipContent::AboveCard { .. });
        let cursor = if let TipContent::AboveCard { top_center, .. } = &content {
            top_center.get()
        } else if follows_cursor {
            window.mouse_position()
        } else {
            anchor
        };
        let local_x = f32::from(cursor.x) - f32::from(self.capsule_origin.x);
        let local_y = f32::from(cursor.y) - f32::from(self.capsule_origin.y);
        let (left, top) = if above_card {
            // Never flip over the plot. At the capsule edge, pin to its top.
            (local_x - width / 2.0, local_y - CURSOR_GAP - height)
        } else if follows_cursor {
            // Charts: beside the cursor, flipping when the side is full.
            let left = if local_x + CURSOR_GAP + width <= capsule_width - EDGE_INSET {
                local_x + CURSOR_GAP
            } else {
                local_x - CURSOR_GAP - width
            };
            let top = if local_y + CURSOR_GAP + height <= capsule_height - EDGE_INSET {
                local_y + CURSOR_GAP
            } else {
                local_y - CURSOR_GAP - height
            };
            (left, top)
        } else {
            // Text: centered above the pointer, below when there is no room.
            let left = local_x - width / 2.0;
            let top = if local_y - CURSOR_GAP - height >= EDGE_INSET {
                local_y - CURSOR_GAP - height
            } else {
                local_y + CURSOR_GAP + 8.0
            };
            (left, top)
        };
        let left = left.clamp(
            EDGE_INSET,
            (capsule_width - EDGE_INSET - width).max(EDGE_INSET),
        );
        let top = top.clamp(
            EDGE_INSET,
            (capsule_height - EDGE_INSET - height).max(EDGE_INSET),
        );
        let palette = self.palette.clone();
        let bubble = div()
            .absolute()
            .left(self.capsule_origin.x + px(left))
            .rounded(px(if follows_cursor {
                6.0_f32.max(palette.control_radius)
            } else {
                palette.control_radius
            }))
            // Reveal by motion only: the surface must occlude underlying UI
            // from its first visible frame rather than fading its background.
            .bg(palette.tooltip_background.alpha(1.0))
            .border_1()
            .border_color(palette.card_stroke.opacity(4.0))
            .shadow_md();
        let slide = px((1.0 - reveal) * 4.0);
        let bubble = if above_card && local_y - CURSOR_GAP - height >= EDGE_INSET {
            // Anchor the actual bottom edge even if translated text wraps.
            bubble.bottom(window.viewport_size().height - cursor.y + px(CURSOR_GAP) - slide)
        } else {
            bubble.top(self.capsule_origin.y + px(top) + slide)
        };
        let chart_bubble = |bubble: gpui::Div| {
            bubble
                .w(px(width))
                .px(px(14.0))
                .py(px(8.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
        };
        let element = match content {
            TipContent::AboveCard { text, .. } => bubble
                .max_w(px(TEXT_MAX_WIDTH + 18.0))
                .px(px(8.))
                .py(px(5.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(
                    text.lines()
                        .enumerate()
                        .map(|(i, line)| {
                            if i == 0 {
                                components::caption_strong(line.to_owned(), palette.text_primary)
                            } else {
                                caption(line.to_owned(), palette.text_secondary)
                            }
                        })
                        .collect::<Vec<_>>(),
                ),
            TipContent::Text(text) => bubble
                .max_w(px(TEXT_MAX_WIDTH + 18.0))
                .px(px(8.0))
                .py(px(5.0))
                .children(
                    text.lines()
                        .map(|line| {
                            caption(SharedString::from(line.to_owned()), palette.text_primary)
                        })
                        .collect::<Vec<_>>(),
                ),
            TipContent::Activity(ActivityTip::Usage {
                title,
                total,
                cost,
                requests,
                series,
            }) => {
                let mut rows = div().flex().flex_col().gap(px(6.0));
                for (label, amount, color) in series {
                    rows = rows.child(row(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(dot(color))
                            .child(nowrap(caption(label, palette.text_secondary)).min_w_0()),
                        amount,
                        palette.accent_text,
                    ));
                }
                chart_bubble(bubble)
                    .child(components::body_strong(title, palette.text_primary))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_end()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .child(caption(
                                                crate::i18n::tr("tokens"),
                                                palette.text_secondary,
                                            ))
                                            .child(
                                                components::text(
                                                    total,
                                                    20.0,
                                                    26.0,
                                                    palette.text_primary,
                                                )
                                                .font_weight(FontWeight::SEMIBOLD),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .items_end()
                                            .gap(px(2.0))
                                            .child(caption(
                                                crate::i18n::tr("cost"),
                                                palette.text_secondary,
                                            ))
                                            .child(
                                                components::text(
                                                    cost,
                                                    16.0,
                                                    22.0,
                                                    palette.accent_text,
                                                )
                                                .font_weight(FontWeight::SEMIBOLD),
                                            ),
                                    ),
                            )
                            .child(components::rule(&palette))
                            .child(rows)
                            .child(caption(requests, palette.text_secondary)),
                    )
            }
            TipContent::Activity(ActivityTip::Models {
                title,
                metric,
                rows,
                footer,
            }) => {
                let mut list = div().flex().flex_col().gap(px(6.0));
                if rows.is_empty() {
                    list = list.child(caption(
                        crate::i18n::tr("no-model-data"),
                        palette.text_secondary,
                    ));
                }
                for (name, amount, color) in rows {
                    list = list.child(row(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(dot(color))
                            .child(nowrap(caption(name, palette.text_secondary))),
                        amount,
                        palette.accent_text,
                    ));
                }
                let mut body = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(caption(metric, palette.text_secondary))
                    .child(list);
                if let Some(footer) = footer {
                    body = body.child(caption(footer, palette.text_secondary));
                }
                chart_bubble(bubble)
                    .child(nowrap(components::body_strong(title, palette.text_primary)))
                    .child(body)
            }
            TipContent::Chart(chart) => {
                let mut list = div().flex().flex_col().gap(px(6.0));
                for (icon, label, amount, color) in chart.rows {
                    list = list.child(row(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(crate::ui::gui::mark::icon(icon, 14.0, color))
                            .child(nowrap(caption(label, palette.text_secondary)).min_w_0()),
                        amount,
                        palette.accent_text,
                    ));
                }
                list = list.child(components::rule(&palette)).child(row(
                    caption(crate::i18n::tr("total"), palette.text_secondary),
                    chart.total,
                    palette.accent_text,
                ));
                chart_bubble(bubble)
                    .child(nowrap(components::body_strong(
                        chart.title,
                        palette.text_primary,
                    )))
                    .child(list)
            }
        };
        Some(element.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_tip_preserves_total_and_reaches_last_provider() {
        let mut chart = ChartTip {
            title: "Today".into(),
            total: "55".into(),
            page: 0,
            rows: (1..=10)
                .map(|id| ("", id.to_string(), id.to_string(), gpui::black()))
                .collect(),
        };
        let height = 180.0;
        assert_eq!(ChartTip::page_size(height), 3);
        for _ in 0..4 {
            assert!(chart.scroll(height, -1.0));
        }
        chart.show_page(height);
        assert_eq!(chart.rows.len(), 1);
        assert_eq!(chart.rows[0].1, "10");
        assert_eq!(chart.total, "55");
    }
}
