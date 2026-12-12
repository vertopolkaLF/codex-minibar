//! A single stroke over equal-width reset periods. Inside each period
//! horizontal distance measures elapsed time between observations.
use super::{
    components::{caption, caption_strong, card, split_row},
    root::{PopupRoot, eid},
    tooltip::TipContent,
};
use crate::{
    providers::instances::ProviderId,
    quota::history::{Cycle, Series},
    settings::PopupSurface,
    ui::gui::fx,
};
use chrono::{DateTime, Local};
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    StatefulInteractiveElement, Styled, canvas, div, point, px,
};

fn date(at: i64) -> String {
    DateTime::from_timestamp(at, 0)
        .map(|d| d.with_timezone(&Local).format("%d.%m").to_string())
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

fn stroke(cycles: &[Cycle], show_used: bool) -> Vec<(f32, f32)> {
    let mut points = Vec::new();
    for (i, cycle) in cycles.iter().enumerate() {
        let Some(&(start, first)) = cycle.points.first() else {
            continue;
        };
        let x = |fraction: f32| (i as f32 + fraction) / cycles.len() as f32;
        let span = (cycle.last - start).max(1) as f32;
        points.push((x(0.), displayed(first, show_used) as f32));
        for &(at, used) in cycle.points.iter().skip(1) {
            points.push((
                x((at - start) as f32 / span),
                displayed(used, show_used) as f32,
            ));
        }
        if cycle.points.last().unwrap().0 < cycle.last || start == cycle.last {
            points.push((
                x(1.),
                displayed(cycle.points.last().unwrap().1, show_used) as f32,
            ));
        }
    }
    points
}

impl PopupRoot {
    pub(super) fn render_quota_history(
        &self,
        provider: ProviderId,
        title: &str,
        series: &Series,
        surface: PopupSurface,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = &self.palette;
        let width = self.card_inner_width(surface);
        let capacity = ((width / 42.) as usize).clamp(2, 7);
        let cycles = &series.cycles[series.cycles.len().saturating_sub(capacity)..];
        let accent = p.accent;
        let show_used = self.ui.settings.show_used_percentage;
        let points = stroke(cycles, show_used);
        let count = cycles.len();
        let grid = p.divider;
        let graph = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let Some(&(_, latest)) = points.last() else {
                    return;
                };
                let pos = |x: f32, percent: f32| {
                    point(
                        bounds.origin.x + px(3.) + (bounds.size.width - px(6.)) * x,
                        bounds.origin.y
                            + px(3.)
                            + (bounds.size.height - px(6.)) * (1. - percent / 100.),
                    )
                };
                let mut guides = PathBuilder::stroke(px(1.));
                for y in [0., 50., 100.] {
                    guides.move_to(pos(0., y));
                    guides.line_to(pos(1., y));
                }
                for i in 1..count {
                    let x = i as f32 / count as f32;
                    guides.move_to(pos(x, 0.));
                    guides.line_to(pos(x, 100.));
                }
                if let Ok(path) = guides.build() {
                    window.paint_path(path, grid);
                }
                let mut area = PathBuilder::fill();
                let mut line = PathBuilder::stroke(px(1.8));
                for (index, (x, value)) in points.into_iter().enumerate() {
                    let pt = pos(x, value);
                    if index == 0 {
                        area.move_to(pt);
                        line.move_to(pt);
                    } else {
                        area.line_to(pt);
                        line.line_to(pt);
                    }
                }
                area.line_to(pos(1., 0.));
                area.line_to(pos(0., 0.));
                area.close();
                if let Ok(path) = area.build() {
                    window.paint_path(
                        path,
                        gpui::linear_gradient(
                            180.,
                            gpui::linear_color_stop(accent.opacity(0.24), 0.),
                            gpui::linear_color_stop(accent.opacity(0.015), 1.),
                        ),
                    );
                }
                if let Ok(path) = line.build() {
                    window.paint_path(path, accent);
                }
                let end = pos(1., latest);
                window.paint_quad(
                    gpui::fill(
                        gpui::Bounds::new(
                            point(end.x - px(3.), end.y - px(3.)),
                            gpui::size(px(6.), px(6.)),
                        ),
                        accent,
                    )
                    .corner_radii(px(3.)),
                );
            },
        )
        .w_full()
        .h(px(54.))
        .flex_none();
        let graph_id = fx::key((
            "quota-summary",
            provider.id(),
            &series.id,
            surface == PopupSurface::HomeTab,
        ));
        // Both the summary and the date tips track the same card while
        // scrolling or resizing, including during the hover delay.
        let top_center = match self.tip.as_ref().map(|tip| &tip.content) {
            Some(TipContent::AboveCard {
                card, top_center, ..
            }) if *card == graph_id => top_center.clone(),
            _ => Default::default(),
        };
        let above_card = |text: String| {
            Some(TipContent::AboveCard {
                text: text.into(),
                card: graph_id,
                top_center: top_center.clone(),
            })
        };
        let mut graph = div()
            .id(eid(format!("quota-summary-{graph_id}")))
            .child(graph);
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
                graph = graph.on_hover(self.hover_content_listener(graph_id, above_card(tip), cx));
            }
        }
        let mut strip = div().flex().w_full();
        if let [cycle] = cycles
            && let Some(&(start, _)) = cycle.points.first()
        {
            let clock = |at| {
                DateTime::from_timestamp(at, 0)
                    .map(|d| {
                        self.ui
                            .settings
                            .time_format
                            .format_hm(d.with_timezone(&Local))
                    })
                    .unwrap_or_default()
            };
            let first_day = date(start);
            let last_day = date(cycle.last);
            let same_day = first_day == last_day;
            let left = if same_day {
                format!("{first_day} {}", clock(start))
            } else {
                first_day
            };
            strip = strip
                .justify_between()
                .child(caption(left, p.text_tertiary));
            if !same_day || cycle.last - start >= 60 {
                let right = if same_day {
                    clock(cycle.last)
                } else {
                    last_day
                };
                strip = strip.child(caption(right, p.text_tertiary));
            }
        } else {
            for (index, cycle) in cycles.iter().enumerate() {
                let Some(&(start, _)) = cycle.points.first() else {
                    continue;
                };
                let used = cycle.points.last().unwrap().1;
                let current = index + 1 == cycles.len();
                let id = fx::key((
                    "quota-history",
                    provider.id(),
                    &series.id,
                    surface == PopupSurface::HomeTab,
                    start,
                ));
                let tip = format!(
                    "{} – {}  ·  {}",
                    date(start),
                    date(cycle.last),
                    percentage(used, show_used)
                );
                strip = strip.child(
                    div()
                        .id(eid(format!("quota-cycle-{id}")))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .px(px(1.5))
                        .on_hover(self.hover_content_listener(id, above_card(tip), cx))
                        .child(caption(
                            date(cycle.last),
                            if used == 100 {
                                p.caution
                            } else if current {
                                p.accent_text
                            } else {
                                p.text_secondary
                            },
                        )),
                );
            }
        }
        let current = cycles
            .last()
            .and_then(|cycle| cycle.points.last())
            .map(|&(_, used)| percentage(used, show_used))
            .unwrap_or_default();
        card(p)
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
            .child(split_row(
                caption_strong(title.to_owned(), p.text_secondary)
                    .min_w_0()
                    .truncate(),
                caption_strong(current, p.accent_text).flex_none(),
            ))
            .child(graph)
            .child(strip)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn five_percent_spent_means_ninety_five_left() {
        let cycles = [Cycle {
            reset: 40,
            last: 20,
            points: vec![(10, 5)],
        }];
        assert_eq!(stroke(&cycles, false), [(0., 95.), (1., 95.)]);
        assert_eq!(stroke(&cycles, true), [(0., 5.), (1., 5.)]);
        assert_eq!(displayed(100, false), 0);
    }

    #[test]
    fn reset_connects_two_segments_at_the_same_x() {
        let cycles = [
            Cycle {
                reset: 30,
                last: 20,
                points: vec![(10, 20), (20, 90)],
            },
            Cycle {
                reset: 50,
                last: 31,
                points: vec![(31, 0)],
            },
        ];
        assert_eq!(
            stroke(&cycles, false),
            [(0., 80.), (0.5, 10.), (0.5, 100.), (1., 100.)]
        );
        assert_eq!(
            stroke(&cycles, true),
            [(0., 20.), (0.5, 90.), (0.5, 0.), (1., 0.)]
        );
    }
}
