//! Only a visible popup needs live session activity.
use std::{collections::BTreeMap, time::Duration};

use gpui::{
    AnyElement, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Task, Window, div, px,
};

use super::{
    components::{self, TextMetrics, body_strong, caption, nowrap, rolling_text},
    root::{Phase, PopupRoot, eid},
    tooltip::TipContent,
};
use crate::{
    ui::{
        gui::fx,
        popup_window::{PopupSurface, PopupView, ProviderId},
    },
    usage::live::{DRIVERS, Scanner, Session, Snapshot, Source},
};

#[derive(Default)]
pub(super) struct Monitor {
    sources: Vec<Source>,
    pub(super) sessions: Snapshot,
    ready: bool,
    _task: Option<Task<()>>,
}

impl PopupRoot {
    pub(super) fn sync_agents(&mut self, cx: &mut Context<Self>) {
        if !self.ui.threads_available() {
            if !self.agents.sources.is_empty() {
                // Drop the timer and any pending scan, including on an outgoing page.
                self.agents = Monitor::default();
                self.tip = None;
            }
            return;
        }
        if !matches!(self.host.phase, Phase::Opening(_) | Phase::Open) {
            return;
        }
        let sources: Vec<_> = self
            .ui
            .thread_sources()
            .map(|i| Source {
                provider: i.provider_id(),
                home: i.config_folder(),
                excluded_profiles: if i.driver
                    == crate::providers::registry::ProviderKind::Antigravity
                    && i.is_primary()
                {
                    crate::providers::antigravity::configured_profiles(&self.ui.settings.instances)
                } else {
                    Default::default()
                },
                plan: (i.driver == crate::providers::registry::ProviderKind::Codex)
                    .then(|| self.limits.get(i.provider_id()).plan_type.clone())
                    .flatten(),
            })
            .collect();
        if sources == self.agents.sources {
            return;
        }
        // Dropping the previous GPUI task cancels its pending result, including
        // a scan of a folder that the user has just stopped monitoring.
        self.agents = Monitor::default();
        self.agents.sources = sources.clone();
        self.agents._task = Some(cx.spawn(async move |this, cx| {
            let mut scanner = Scanner::default();
            let mut sources = sources;
            loop {
                let snapshot;
                (scanner, sources, snapshot) = cx
                    .background_spawn(async move {
                        // A panic escaping GPUI's native worker callback aborts
                        // the whole tray app. Discard partial scan state on failure.
                        let snapshot =
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                scanner.scan(&sources)
                            }))
                            .unwrap_or_else(|_| {
                                crate::platform::logger::info(
                                    "Live thread scan failed; clearing the activity snapshot",
                                );
                                scanner = Scanner::default();
                                Snapshot::new()
                            });
                        (scanner, sources, snapshot)
                    })
                    .await;
                if this
                    .update(cx, |root, cx| {
                        let changed = !root.agents.ready || root.agents.sessions != snapshot;
                        root.agents.ready = true;
                        root.agents.sessions = snapshot;
                        if changed
                            || (root.pager.current == PopupView::Threads
                                && !root.agents.sessions.is_empty())
                        {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                let seconds = if crate::app::game_mode::is_active() {
                    30
                } else {
                    3
                };
                cx.background_executor()
                    .timer(Duration::from_secs(seconds))
                    .await;
            }
        }));
    }

    pub(super) fn agent_badge(
        &mut self,
        view: PopupView,
        members: &[ProviderId],
        surface: PopupSurface,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, f32)> {
        if !DRIVERS.contains(&members.first()?.kind()) {
            return None;
        }
        let home = surface == PopupSurface::HomeTab;
        let id = fx::key(("live-agent", view, home));
        let sessions = members
            .iter()
            .filter_map(|id| self.agents.sessions.get(id))
            .flatten();
        let count = sessions.clone().count();
        let metrics = TextMetrics::new(window, self.palette.font_family.clone());
        let text = count.to_string();
        let target = if count == 0 {
            0.0
        } else {
            metrics.caption(&text).ceil() + 20.0
        };
        let width = self.fx.value(id, target, fx::FAST);
        let reveal = self
            .fx
            .toggle(fx::key(("live-reveal", id)), count > 0, fx::FAST);
        let tip = (count > 0).then(|| tooltip(sessions));
        if let Some(active) = &mut self.tip
            && active.owner == id
        {
            if let Some(tip) = &tip {
                active.content = TipContent::Text(tip.clone().into());
            } else {
                self.tip = None;
            }
        }
        if width < 0.01 {
            return None;
        }
        // Pulse once on count changes. A permanent animation would keep
        // rendering the entire pinned popup even when nothing is changing.
        let digits = self
            .fx
            .roll(fx::key(("live-count", id)), text, count as u64, fx::SETTLE);
        let pulse = (std::f32::consts::PI * digits.progress).sin().powi(2);
        let color = self.palette.positive;
        let badge = div()
            .id(eid(format!("live-agent-{}-{home}", view.key())))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(9.0))
            .h(px(18.0))
            .w(px(width))
            .overflow_hidden()
            .opacity(reveal)
            .bg(color.opacity(0.12 + 0.12 * pulse))
            .cursor_pointer()
            .on_hover(self.hover_listener(id, tip.map(Into::into), cx))
            .on_click(cx.listener(|this, _: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                this.select_view(PopupView::Threads, cx);
            }))
            .child(
                div()
                    .flex_none()
                    .ml(px(5.0))
                    .size(px(6.0))
                    .rounded_full()
                    .bg(color),
            )
            .children((count > 0).then(|| {
                rolling_text(
                    &digits,
                    window.text_system(),
                    self.palette.font_family.clone(),
                    12.0,
                    16.0,
                    FontWeight::NORMAL,
                    self.palette.text_primary,
                )
                .flex_none()
            }));
        Some((badge.into_any_element(), width))
    }

    pub(super) fn render_threads(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.palette.clone();
        let gap = self.card_gap();
        let now = chrono::Utc::now();
        let rows = ordered_threads(&self.agents.sessions);
        let scope = fx::key("threads-page");
        self.fx.mark_scope(scope);
        let header = div()
            .flex()
            .items_center()
            .gap(px(7.0))
            .child(nowrap(body_strong(
                crate::i18n::tr("active-threads"),
                palette.text_primary,
            )))
            .children(self.agents.ready.then(|| {
                div()
                    .flex_none()
                    .rounded(px(9.0))
                    .px(px(6.0))
                    .bg(palette.positive.opacity(0.12))
                    .child(components::caption_strong(
                        rows.len().to_string(),
                        palette.text_primary,
                    ))
            }));
        let colored = self.ui.settings.use_colored_provider_icons;
        let mut source = div().flex().items_center();
        for kind in DRIVERS {
            let count = rows.iter().filter(|(id, _)| id.kind() == kind).count();
            let id = fx::key(("threads-total", kind));
            let label = count.to_string();
            let target = if count == 0 {
                0.0
            } else {
                27.0 + label.len() as f32 * 8.0
            };
            let width = self.fx.value(id, target, fx::FAST);
            if width < 0.01 {
                continue;
            }
            source = source.child(
                div()
                    .id(eid(format!("threads-total-{}", kind.id())))
                    .w(px(width))
                    .overflow_hidden()
                    .on_hover(self.hover_listener(id, Some(kind.display_name().into()), cx))
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(px(4.0))
                    .child(crate::ui::gui::mark::icon(
                        crate::providers::registry::icon(kind),
                        14.0,
                        palette.provider_icon(kind, colored),
                    ))
                    .child(caption(label, palette.text_secondary).flex_none()),
            );
        }
        let mut page = div().flex().flex_col().gap(px(gap)).child(
            components::split_row(header, source)
                .px(px(4.0))
                .mb(px(2.0)),
        );
        if rows.is_empty() {
            let message = if self.agents.ready {
                "no-active-threads"
            } else {
                "checking-threads"
            };
            return page
                .child(
                    components::card(&palette)
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(66.0))
                        .gap(px(8.0))
                        .child(crate::ui::gui::mark::icon(
                            "fluent-threads",
                            18.0,
                            palette.text_tertiary,
                        ))
                        .child(caption(crate::i18n::tr(message), palette.text_secondary)),
                )
                .into_any_element();
        }

        // Stable position and identity while clocks tick and titles change.
        // Keep old threads at the top so a new task never pushes them away.
        const HEIGHT: f32 = 60.0;
        for (position, &(provider, session)) in rows.iter().enumerate() {
            let id = fx::key(("live-thread", provider, &session.id));
            let reveal = self.fx.appear_in(id, scope, fx::NORMAL);
            let y = position as f32 * (HEIGHT + gap);
            let offset = self.fx.value(fx::key(("thread-y", id)), y, fx::NORMAL) - y;

            let title = session.title.clone().unwrap_or_else(|| {
                let short = &session.id[session
                    .id
                    .ceil_char_boundary(session.id.len().saturating_sub(8))..];
                format!("{} · {short}", provider.kind().display_name())
            });
            let project = project_label(session, rows.iter().map(|(_, row)| *row));
            let mut detail = project;
            if self
                .agents
                .sources
                .iter()
                .filter(|s| s.provider.kind() == provider.kind())
                .count()
                > 1
            {
                detail.push_str(" · ");
                detail.push_str(&provider.display_name());
            }
            let elapsed = elapsed_time((now - session.started).num_seconds());
            let tooltip = format!(
                "{title}\n{}\n{detail}\n{}",
                provider.kind().display_name(),
                session.id
            );
            let badge = provider.badge();
            let gap = if badge.is_some() { 12.0 } else { 7.0 };
            let heading = div()
                .flex()
                .items_center()
                .gap(px(gap))
                .min_w_0()
                .child(crate::ui::gui::mark::provider_mark(
                    crate::providers::registry::icon(provider.kind()),
                    16.0,
                    palette.provider_icon(provider.kind(), colored),
                    badge.as_ref(),
                    palette.plate(),
                ))
                .child(nowrap(body_strong(title, palette.text_primary)).min_w_0());
            let clock = components::caption_icon_status("fluent-clock", elapsed, &palette);
            let mut metadata = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .pl(px(16.0 + gap))
                .child(
                    nowrap(caption(detail, palette.accent_text))
                        .min_w_0()
                        .flex_1(),
                );
            if let Some(model) = &session.model {
                metadata = metadata
                    .child(nowrap(caption(model.clone(), palette.text_tertiary)).max_w(px(145.0)));
            }
            page = page.child(
                components::card(&palette)
                    .id(eid(format!("thread-{}-{}", provider.id(), session.id)))
                    .relative()
                    .top(px(offset))
                    .opacity(reveal)
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(3.0))
                    .px(px(12.0))
                    .h(px(HEIGHT))
                    .flex_none()
                    .on_hover(self.hover_listener(id, Some(tooltip.into()), cx))
                    .child(components::split_row(heading, clock))
                    .child(metadata),
            );
        }
        page.into_any_element()
    }
}

fn ordered_threads(snapshot: &Snapshot) -> Vec<(ProviderId, &Session)> {
    let mut rows = snapshot
        .iter()
        .flat_map(|(&provider, sessions)| sessions.iter().map(move |row| (provider, row)))
        .collect::<Vec<_>>();
    rows.sort_by(|(a, left), (b, right)| {
        (left.started, a, &left.id).cmp(&(right.started, b, &right.id))
    });
    rows
}

fn elapsed_time(seconds: i64) -> String {
    let seconds = seconds.max(0);
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

fn project_label<'a>(session: &Session, sessions: impl Iterator<Item = &'a Session>) -> String {
    match &session.project {
        None => crate::i18n::tr("unknown-project").to_owned(),
        Some(project)
            if sessions
                .filter_map(|s| s.project.as_ref())
                .any(|other| other.key != project.key && other.name == project.name) =>
        {
            crate::usage::overview::disambiguated_name(&project.root, &project.name)
        }
        Some(project) => project.name.clone(),
    }
}

fn tooltip<'a>(sessions: impl Iterator<Item = &'a Session> + Clone) -> String {
    let mut rows = BTreeMap::new();
    for session in sessions.clone() {
        let label = project_label(session, sessions.clone());
        *rows
            .entry((label, session.model.as_deref()))
            .or_insert(0usize) += 1;
    }
    let mut lines = vec![crate::i18n::tr("active-threads").to_string()];
    let total = rows.len();
    for ((project, model), count) in rows.into_iter().take(6) {
        let model = model.map(|name| format!(" · {name}")).unwrap_or_default();
        lines.push(format!("{project}{model}  ({count})"));
    }
    if total > 6 {
        lines.push(format!("+{}", total - 6));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::registry::ProviderKind;

    #[test]
    fn thread_page_keeps_all_rows_across_instances_and_orders_by_start() {
        let primary = ProviderId::primary(ProviderKind::Codex);
        let other = ProviderId::new(ProviderKind::Codex, "codex-alt");
        let start = chrono::Utc::now();
        let row = |n| Session {
            id: format!("thread-{n}"),
            started: start + chrono::Duration::seconds(n),
            title: Some("Same title".into()),
            project: None,
            model: None,
        };
        let snapshot = Snapshot::from([
            (primary, (1..10).rev().map(row).collect()),
            (other, vec![row(0)]),
        ]);
        let rows = ordered_threads(&snapshot);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0].0, other);
        assert_eq!(rows[9].1.id, "thread-9");
        assert_eq!(elapsed_time(-1), "00:00");
        assert_eq!(elapsed_time(71), "01:11");
        assert_eq!(elapsed_time(3601), "1:00:01");
    }

    #[test]
    fn tip_groups_by_project_and_model_and_distinguishes_namesakes() {
        let session = |path: &str, model: &str| Session {
            id: "test".into(),
            started: chrono::Utc::now(),
            title: None,
            project: crate::usage::projects::resolve(path),
            model: Some(model.into()),
        };
        let sessions = [
            session("one/app", "a"),
            session("one/app", "a"),
            session("one/app", "b"),
            session("two/app", "a"),
        ];
        let tip = tooltip(sessions.iter());
        assert_eq!(tip.lines().count(), 4);
        assert!(tip.contains("one/app · a  (2)"));
        assert!(tip.contains("one/app · b  (1)"));
        assert!(tip.contains("two/app · a  (1)"));
    }
}
