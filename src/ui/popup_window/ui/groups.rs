//! Named account groups use the same per-account snapshots as individual tabs.
use super::{
    components::{self, body_strong, caption, card, hover_layer, nowrap, split_row},
    root::{PopupRoot, eid},
    theme::Palette,
};
use crate::{
    providers::{
        instances::ProviderId,
        registry::{history_brick_id, usage_brick_id},
    },
    quota::{
        groups::Quota,
        limits::{PaceTip, RateLimits},
        widget_data,
    },
    settings::{HomeWidgetId, PopupSurface},
    ui::{
        gui::{color::HslaExt, fx, mark::icon},
        popup_window::{
            model,
            navigation::{PopupView, tab_members},
        },
    },
};
use gpui::{
    AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Transformation, Window, div, px, radians, relative,
};

fn bar(p: &Palette, remaining: u8, pace: Option<PaceTip>) -> Div {
    let color = match remaining {
        0 => p.critical,
        1..=20 => p.caution,
        _ => p.accent,
    };
    let mut track = div()
        .relative()
        .h(px(components::PROGRESS_TRACK_HEIGHT))
        .w_full()
        .rounded(px(3.))
        .bg(p.divider)
        .child(
            div()
                .h_full()
                .w(relative(f32::from(remaining) / 100.))
                .rounded(px(3.))
                .bg(color),
        );
    if let Some(pace) = pace {
        track = track.child(components::pace_tick(pace.percent as f32, p.pace_marker));
    }
    track
}

impl PopupRoot {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn group_overview(
        &mut self,
        anchor: ProviderId,
        home_widget: Option<HomeWidgetId>,
        is_first: bool,
        can_reorder: bool,
        surface: PopupSurface,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = PopupView::Accounts(anchor);
        let home = surface == PopupSurface::HomeTab;
        let ui = self.ui.clone();
        let settings = &ui.settings;
        let p = self.palette.clone();
        let members = tab_members(&settings.instances, view);
        let driver = anchor.kind();
        let group_name = settings
            .instance(anchor)
            .and_then(|i| i.group_name())
            .map(str::to_owned);
        let show_group_name = group_name
            .as_deref()
            .filter(|name| !name.eq_ignore_ascii_case(driver.display_name()));

        let link_id = fx::key(("group-heading-link", anchor.id(), home));
        let link_hover = self
            .fx
            .toggle(link_id, home && self.hovered(link_id), fx::FAST);
        let title_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .min_w_0()
            .child(
                crate::ui::gui::mark::provider_mark(
                    crate::providers::registry::icon(driver),
                    16.0,
                    p.provider_icon(driver, settings.use_colored_provider_icons),
                    None,
                    p.plate(),
                )
                .mr(px(4.0)),
            )
            .child(
                nowrap(body_strong(
                    driver.display_name(),
                    p.text_secondary.mix(p.accent_text, link_hover),
                ))
                .flex_shrink_0(),
            );

        let title_row = title_row.children(
            self.agent_badge(view, &members, surface, window, cx)
                .map(|(badge, _)| badge),
        );
        let title = if home {
            div()
                .id(eid(view.key()))
                .min_w_0()
                .cursor_pointer()
                .on_hover(self.hover_listener(link_id, None, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.account_selection.remove(&anchor);
                    if model::provider_tabs(&this.ui).contains(&view) {
                        this.navigate(view, cx);
                    } else {
                        this.navigate(PopupView::Provider(anchor), cx);
                    }
                }))
                .child(title_row)
                .into_any_element()
        } else {
            title_row.into_any_element()
        };

        let mut trailing = div().flex().flex_row().items_center().gap(px(4.0));
        if let Some(name) = show_group_name {
            trailing = trailing.child(nowrap(caption(name.to_owned(), p.text_tertiary)));
        }
        let group_widget =
            home_widget.unwrap_or_else(|| HomeWidgetId::group(driver, group_name.as_deref()));
        let group_key = group_widget.id().to_owned();
        let brick_target = super::home::HomeBrickTarget::Group {
            driver,
            group_name: group_name.clone(),
        };
        if home {
            trailing = self.with_widget_grip(trailing, group_widget, can_reorder, window, cx);
        }

        let heading = split_row(title, trailing)
            .px(px(4.0))
            .mt(px(if is_first { 0.0 } else { 8.0 }))
            .mb(px(2.0));

        let mut column = div()
            .flex()
            .flex_col()
            .gap(px(self.card_gap()))
            .child(heading);
        for &id in &members {
            if let Some(error) = ui.provider_errors.get(&id) {
                let key = format!("{}-{surface:?}-error-{}", view.key(), id.id());
                column = column.child(
                    nowrap(caption(
                        format!("{} · {error}", id.display_name()),
                        p.caution,
                    ))
                    .id(eid(key.clone()))
                    .on_hover(self.hover_listener(
                        fx::key(&key),
                        Some(error.clone().into()),
                        cx,
                    )),
                );
            }
        }
        let mut ids = Vec::new();
        for &id in &members {
            for (metric, _) in widget_data::metric_catalog(anchor.kind(), self.limits.get(id)) {
                if !ids.contains(&metric) {
                    ids.push(metric);
                }
            }
        }
        let mut any = false;
        for metric in ids {
            let visible = if home {
                if settings.popup_visibility.is_visible_for_group(
                    &group_key,
                    &metric,
                    PopupSurface::HomeTab,
                    true,
                ) {
                    members.clone()
                } else {
                    Vec::new()
                }
            } else {
                members
                    .iter()
                    .copied()
                    .filter(|id| {
                        settings.popup_visibility.is_visible_for_instance(
                            id.id(),
                            &metric,
                            surface,
                            true,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            if let Some(quota) = crate::quota::groups::quota(&visible, &self.limits, &metric) {
                let key = format!("{}-{surface:?}-{metric}", view.key());
                let card_el = self.group_quota(key.clone(), quota, cx).into_any_element();
                let card_el = if home {
                    self.wrap_editable_home_card(
                        brick_target.clone(),
                        metric,
                        key,
                        card_el,
                        false,
                        window,
                        cx,
                    )
                } else {
                    card_el
                };
                column = column.child(card_el);
                any = true;
            }
        }
        let kind = anchor.kind();
        if crate::quota::history::supported(kind) {
            let history_brick = history_brick_id(kind);
            let visible: Vec<ProviderId> = if home {
                if settings.popup_visibility.is_visible_for_group(
                    &group_key,
                    &history_brick,
                    PopupSurface::HomeTab,
                    true,
                ) {
                    members.clone()
                } else {
                    Vec::new()
                }
            } else {
                members
                    .iter()
                    .copied()
                    .filter(|id| {
                        settings.popup_visibility.is_visible_for_instance(
                            id.id(),
                            &history_brick,
                            surface,
                            true,
                        )
                    })
                    .collect()
            };
            let series = crate::quota::groups::history_series(&visible, &self.limits);
            if !series.is_empty() {
                let synthetic = RateLimits {
                    quota_history: series,
                    ..RateLimits::default()
                };
                let entries = model::quota_history_series(kind, &synthetic);
                if !entries.is_empty() {
                    let card_el = self.render_quota_history(
                        anchor,
                        crate::i18n::tr("quota-history"),
                        &entries,
                        surface,
                        window,
                        cx,
                    );
                    let card_el = if home {
                        self.wrap_editable_home_card(
                            brick_target.clone(),
                            history_brick.clone(),
                            format!("{}-{surface:?}-{history_brick}", view.key()),
                            card_el,
                            false,
                            window,
                            cx,
                        )
                    } else {
                        card_el
                    };
                    column = column.child(card_el);
                    any = true;
                }
            }
        }
        if settings.usage_stats_enabled {
            let usage_brick = usage_brick_id(kind);
            let visible: Vec<ProviderId> = if home {
                if settings.popup_visibility.is_visible_for_group(
                    &group_key,
                    &usage_brick,
                    PopupSurface::HomeTab,
                    true,
                ) {
                    members
                        .iter()
                        .copied()
                        .filter(|id| ui.usage_stats_provider_enabled(*id))
                        .collect()
                } else {
                    Vec::new()
                }
            } else {
                members
                    .iter()
                    .copied()
                    .filter(|id| {
                        settings.popup_visibility.is_visible_for_instance(
                            id.id(),
                            &usage_brick,
                            surface,
                            true,
                        )
                    })
                    .collect()
            };
            if let Some(mut combined) = crate::quota::groups::usage(&visible, &self.limits) {
                combined.account_id = Some(format!("group:{}", anchor.id()));
                let card_el =
                    self.render_group_activity_card(anchor, &visible, &combined, window, cx);
                let card_el = if home {
                    self.wrap_editable_home_card(
                        brick_target.clone(),
                        usage_brick.clone(),
                        format!("{}-{surface:?}-{usage_brick}", view.key()),
                        card_el,
                        false,
                        window,
                        cx,
                    )
                } else {
                    card_el
                };
                column = column.child(card_el);
                any = true;
            }
        }
        if !any {
            column = column.child(caption(crate::i18n::tr("no-data"), p.text_secondary));
        }
        column.into_any_element()
    }

    fn group_quota(
        &mut self,
        key: String,
        quota: Quota,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette.clone();
        let hover_id = fx::key(("group-quota-hover", &key));
        let hover = self.fx.toggle(hover_id, self.hovered(hover_id), fx::FASTER);
        let reveal = self.fx.toggle(
            fx::key(("quota-expand", &key)),
            self.expanded_quotas.contains(&key),
            fx::NORMAL,
        );
        let spacing = 5.0_f32.min(150. / quota.segments.len() as f32);
        let mut segments = div().flex().gap(px(spacing)).w_full();
        let mut details = div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .h(px(26. * quota.segments.len() as f32 * reveal))
            .opacity(reveal);
        for segment in &quota.segments {
            let id = segment.provider;
            let name = self
                .ui
                .settings
                .instance(id)
                .map_or_else(|| id.display_name(), |i| i.display_name());
            let reset = crate::format::format_reset_in(segment.reset);
            let amount = format!("{}%", segment.remaining);
            let pace = segment.pace.filter(|_| self.ui.settings.show_usage_pace);
            let mut tip = format!("{name} · {amount} · {reset}");
            if let Some(pace) = pace {
                tip.push_str(" · ");
                tip.push_str(&pace.summary());
            }
            let tip: gpui::SharedString = tip.into();
            let part = format!("{key}-{}", id.id());
            segments = segments.child(
                div()
                    .id(eid(part.clone()))
                    .flex_1()
                    .min_w_0()
                    .py(px(4.))
                    .child(bar(&p, segment.remaining, pace))
                    .on_hover(self.hover_listener(fx::key(&part), Some(tip.clone()), cx)),
            );
            details = details.child(
                div()
                    .id(eid(format!("{part}-detail")))
                    .flex()
                    .items_center()
                    .flex_none()
                    .h(px(26.))
                    .gap(px(8.))
                    .child(nowrap(caption(name, p.text_secondary)).w(px(88.)))
                    .child(div().flex_1().child(bar(&p, segment.remaining, pace)))
                    .child(caption(amount, p.text_primary).w(px(36.)).text_right())
                    .child(
                        nowrap(caption(reset, p.text_tertiary))
                            .w(px(80.))
                            .text_right(),
                    )
                    .on_hover(self.hover_listener(fx::key((&part, "detail")), Some(tip), cx)),
            );
        }
        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                nowrap(caption(quota.label.to_uppercase(), p.text_secondary))
                    .flex_1()
                    .min_w_0(),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(px(4.))
                    .child(body_strong(
                        format!("{}%", quota.remaining()),
                        p.accent_text,
                    ))
                    .child(caption(format!("/ {}%", quota.capacity()), p.text_tertiary).pb(px(1.))),
            )
            .child(
                icon("fluent-chevron-down", 14., p.text_tertiary).with_transformation(
                    Transformation::rotate(radians(std::f32::consts::PI * reveal)),
                ),
            );
        let mut inner = div()
            .relative()
            .flex()
            .flex_col()
            .px(px(12.))
            .py(px(10.))
            .gap(px(4.))
            .child(header)
            .child(segments);
        let now = chrono::Utc::now();
        if let Some((at, amount)) = quota.next_reset(now) {
            inner = inner.child(super::components::caption_icon_status(
                super::components::RESET_ICON,
                format!(
                    "+{amount}% · {} {}",
                    crate::i18n::tr("resets-in"),
                    crate::format::countdown(at, now)
                ),
                &p,
            ));
        }
        card(&p)
            .id(eid(key.clone()))
            .relative()
            .overflow_hidden()
            .cursor_pointer()
            .on_hover(self.hover_listener(hover_id, None, cx))
            .children(hover_layer(&p, hover, p.card_radius))
            .child(inner.child(details))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.expanded_quotas.remove(&key) {
                    this.expanded_quotas.insert(key.clone());
                }
                cx.notify();
            }))
    }
}
