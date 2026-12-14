//! A single stroke over equal-width reset periods. Inside each period
//! horizontal distance measures elapsed time between observations.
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
    AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, PathBuilder,
    SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, point, px,
};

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

fn cycle_axis_labels(cycles: &[Cycle], format: TimeFormat) -> Vec<String> {
    let dates = cycles
        .iter()
        .map(|cycle| date(cycle.last))
        .collect::<Vec<_>>();
    let all_same_day = dates
        .first()
        .is_some_and(|first| dates.iter().all(|day| day == first));
    cycles
        .iter()
        .enumerate()
        .map(|(index, cycle)| {
            if all_same_day || (index > 0 && dates[index] == dates[index - 1]) {
                clock(cycle.last, format)
            } else {
                dates[index].clone()
            }
        })
        .collect()
}

fn cycle_tooltip(cycle: &Cycle, show_used: bool, format: TimeFormat) -> Option<String> {
    let &(start, _) = cycle.points.first()?;
    let used = cycle.points.last()?.1;
    let pct = percentage(used, show_used);
    let start_day = date(start);
    let end_day = date(cycle.last);
    Some(if start_day == end_day {
        if cycle.last - start < 60 {
            format!("{start_day} {}  ·  {pct}", clock(start, format))
        } else {
            format!(
                "{start_day} {} – {}  ·  {pct}",
                clock(start, format),
                clock(cycle.last, format)
            )
        }
    } else if cycle.last - start < 86_400 {
        format!(
            "{start_day} {} – {end_day} {}  ·  {pct}",
            clock(start, format),
            clock(cycle.last, format)
        )
    } else {
        format!("{start_day} – {end_day}  ·  {pct}")
    })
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
        let accent = p.accent;
        let show_used = self.ui.settings.show_used_percentage;
        let time_format = self.ui.settings.time_format;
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
        let card_key = fx::key((
            "quota-history-card",
            provider.id(),
            surface == PopupSurface::HomeTab,
        ));
        let fade = self
            .fx
            .value(fx::key(("quota-history-fade", card_key)), 1.0, fx::FAST);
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
            let first_day = date(start);
            let last_day = date(cycle.last);
            let same_day = first_day == last_day;
            let short_overnight = !same_day && cycle.last - start < 86_400;
            let left = if same_day || short_overnight {
                format!("{first_day} {}", clock(start, time_format))
            } else {
                first_day
            };
            strip = strip
                .justify_between()
                .child(caption(left, p.text_tertiary));
            if !same_day || cycle.last - start >= 60 {
                let right = if same_day {
                    clock(cycle.last, time_format)
                } else if short_overnight {
                    format!("{last_day} {}", clock(cycle.last, time_format))
                } else {
                    last_day
                };
                strip = strip.child(caption(right, p.text_tertiary));
            }
        } else {
            let axis_labels = cycle_axis_labels(cycles, time_format);
            for (index, (cycle, axis_label)) in cycles.iter().zip(axis_labels).enumerate() {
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
                let tip = cycle_tooltip(cycle, show_used, time_format).unwrap_or_default();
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
                        .child(nowrap(caption(
                            axis_label,
                            if used == 100 {
                                p.caution
                            } else if current {
                                p.accent_text
                            } else {
                                p.text_secondary
                            },
                        ))),
                );
            }
        }
        let current = cycles
            .last()
            .and_then(|cycle| cycle.points.last())
            .map(|&(_, used)| percentage(used, show_used))
            .unwrap_or_default();
        let ids: Vec<String> = entries.iter().map(|entry| entry.id.to_owned()).collect();
        let mut header_elements: Vec<AnyElement> = Vec::with_capacity(2);
        if entries.len() == 1 {
            let single_title = if is_default_series(kind, active.id) {
                title.to_owned()
            } else {
                format!("{title} · {}", active.short_label)
            };
            header_elements.push(
                split_row(
                    caption_strong(single_title, p.text_secondary)
                        .min_w_0()
                        .truncate(),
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
                    .child(caption_strong(title.to_owned(), p.text_secondary).truncate())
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
                        caption_strong(title.to_owned(), p.text_secondary)
                            .min_w_0()
                            .truncate(),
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
                .child(caption_strong(title.to_owned(), p.text_secondary).truncate())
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
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .opacity(fade)
                    .child(graph)
                    .child(strip),
            )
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

    #[test]
    fn axis_labels_use_clock_for_same_day_and_date_on_day_change() {
        let same_day = [
            Cycle {
                reset: 0,
                last: local_ts(2026, 12, 14, 4, 15),
                points: vec![(local_ts(2026, 12, 14, 1, 0), 10)],
            },
            Cycle {
                reset: 0,
                last: local_ts(2026, 12, 14, 10, 30),
                points: vec![(local_ts(2026, 12, 14, 6, 0), 20)],
            },
        ];
        assert_eq!(
            cycle_axis_labels(&same_day, TimeFormat::Hour24),
            ["04:15", "10:30"]
        );

        let mixed = [
            Cycle {
                reset: 0,
                last: local_ts(2026, 12, 13, 18, 0),
                points: vec![(local_ts(2026, 12, 13, 15, 0), 10)],
            },
            Cycle {
                reset: 0,
                last: local_ts(2026, 12, 13, 23, 30),
                points: vec![(local_ts(2026, 12, 13, 20, 0), 20)],
            },
            Cycle {
                reset: 0,
                last: local_ts(2026, 12, 14, 5, 15),
                points: vec![(local_ts(2026, 12, 14, 1, 0), 30)],
            },
            Cycle {
                reset: 0,
                last: local_ts(2026, 12, 14, 11, 45),
                points: vec![(local_ts(2026, 12, 14, 7, 0), 40)],
            },
        ];
        assert_eq!(
            cycle_axis_labels(&mixed, TimeFormat::Hour24),
            ["13.12", "23:30", "14.12", "11:45"]
        );
    }

    #[test]
    fn cycle_tooltips_distinguish_same_day_overnight_and_multi_day_windows() {
        let same_day = Cycle {
            reset: 0,
            last: local_ts(2026, 12, 14, 14, 20),
            points: vec![
                (local_ts(2026, 12, 14, 10, 5), 10),
                (local_ts(2026, 12, 14, 14, 20), 65),
            ],
        };
        assert_eq!(
            cycle_tooltip(&same_day, true, TimeFormat::Hour24).as_deref(),
            Some("14.12 10:05 – 14:20  ·  65% used")
        );

        let overnight = Cycle {
            reset: 0,
            last: local_ts(2026, 12, 14, 2, 10),
            points: vec![
                (local_ts(2026, 12, 13, 22, 0), 10),
                (local_ts(2026, 12, 14, 2, 10), 40),
            ],
        };
        assert_eq!(
            cycle_tooltip(&overnight, true, TimeFormat::Hour24).as_deref(),
            Some("13.12 22:00 – 14.12 02:10  ·  40% used")
        );

        let weekly = Cycle {
            reset: 0,
            last: local_ts(2026, 12, 14, 12, 0),
            points: vec![
                (local_ts(2026, 12, 7, 12, 0), 0),
                (local_ts(2026, 12, 14, 12, 0), 80),
            ],
        };
        assert_eq!(
            cycle_tooltip(&weekly, true, TimeFormat::Hour24).as_deref(),
            Some("07.12 – 14.12  ·  80% used")
        );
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
}
