//! Framework-free view model of the taskbar widgets.
//!
//! Resolves configured indicators against the live limits once, so the
//! renderer, the hover card and the Settings previews all read the same
//! labels, values and colors.

// The taskbar strip is a Windows Explorer feature; Linux keeps only the
// settings model it shares with the tray.
#![cfg_attr(not(windows), allow(dead_code))]

use chrono::{DateTime, Utc};

use crate::{
    providers::{instances::ProviderId, registry::ProviderKind},
    quota::limits::{LimitWindow, PaceTip, ProviderLimits, RateLimits},
    quota::widget_data::{IndicatorPalette, WidgetMetric},
    settings::{LimitValue, TaskbarResetDisplay, TaskbarWidget, TaskbarWidgetStyle, TrayIndicator},
};

pub(crate) use crate::quota::widget_data::Rgb;

/// Everything outside the widget list that changes how widgets look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Appearance {
    /// The taskbar (not the app) uses the light theme.
    pub(crate) light: bool,
    pub(crate) colored_icons: bool,
    pub(crate) accent: Rgb,
}

impl Appearance {
    pub(crate) fn text(self) -> Rgb {
        if self.light {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        }
    }

    /// Fluent `TextFillColorPrimary` opacity on this taskbar.
    pub(crate) fn text_alpha(self) -> f32 {
        if self.light { 0.896 } else { 1.0 }
    }

    /// Fluent `TextFillColorSecondary` opacity on this taskbar.
    pub(crate) fn secondary_alpha(self) -> f32 {
        if self.light { 0.606 } else { 0.786 }
    }

    /// Fluent system status colors, tuned per theme for contrast.
    fn palette(self) -> IndicatorPalette {
        let (critical, warning, healthy) = if self.light {
            ([196, 43, 28], [157, 93, 0], [15, 123, 15])
        } else {
            ([255, 153, 164], [252, 225, 0], [108, 203, 95])
        };
        IndicatorPalette {
            critical,
            warning,
            healthy,
            text: self.text(),
            accent: self.accent,
        }
    }

    fn provider_tint(self, provider: ProviderId) -> Rgb {
        let (red, green, blue) = crate::providers::registry::descriptor(provider.kind())
            .icon_rgb
            .pick(!self.light);
        [red, green, blue]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Icon {
    pub(crate) name: &'static str,
    pub(crate) badge: Option<crate::providers::instances::Badge>,
    pub(crate) tint: Rgb,
}

/// One resolved indicator.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub(crate) provider: ProviderId,
    /// Short name for the taskbar: `5h`, `7d`, or the full name.
    pub(crate) label: String,
    /// Full name for the hover card.
    pub(crate) full_label: String,
    /// `42%`, or an em dash while no data has arrived.
    pub(crate) value: String,
    /// Fill fraction of the displayed value, 0..=1.
    pub(crate) progress: Option<f32>,
    /// Position of an even burn and the deviation from it, in percentage points.
    pub(crate) pace: Option<PaceTip>,
    /// Bar, ring and value tint.
    pub(crate) color: Rgb,
    /// Whether `color` is a real tint rather than the text color.
    pub(crate) tinted: bool,
    pub(crate) resets_at: Option<DateTime<Utc>>,
    pub(crate) icon: Icon,
    /// Remaining or used, for the hover card's wording.
    pub(crate) limit_value: LimitValue,
    /// When the quota resets, as the widget is set to write it.
    pub(crate) reset: Option<String>,
    /// How many of a combined widget's accounts still have this quota.
    pub(crate) accounts: Option<AccountCount>,
    /// Lines below the hover bar, alongside the reset time for individual quotas.
    pub(crate) notes: Vec<String>,
    /// Individual fills in the group flyout, in member order.
    pub(crate) segments: Vec<(f32, Rgb)>,
    /// Account group name (`""` = default shared) when this row aggregates a group.
    pub(crate) group: Option<String>,
}

impl Row {
    pub(crate) fn pace_marker(&self) -> Option<f32> {
        self.pace.map(|tip| (tip.percent / 100.0) as f32)
    }

    pub(super) fn card_value(&self) -> String {
        if self.progress.is_none() {
            return self.value.clone();
        }
        let key = match self.limit_value {
            LimitValue::Remaining => "taskbar-card-left",
            LimitValue::Used => "taskbar-card-used",
        };
        crate::i18n::format(key, &[("value", self.value.clone())])
    }

    /// The card shows the full reset time even when the widget hides it.
    pub(super) fn card_detail(&self, now: DateTime<Utc>) -> Option<String> {
        if self.accounts.is_some() {
            // Combined accounts explain their availability in the notes.
            return None;
        }
        let detail = if self.progress.is_none() {
            crate::i18n::tr("taskbar-card-no-data").to_owned()
        } else {
            let reset = self.resets_at.filter(|reset| *reset > now)?;
            crate::i18n::format(
                "taskbar-card-resets",
                &[
                    ("time", crate::format::countdown(reset, now)),
                    ("clock", crate::format::reset_clock(reset)),
                ],
            )
        };
        (!detail.is_empty()).then_some(detail)
    }
}

/// Round once so the sign and the marker agree even near zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PacePercentage(i16);

impl PacePercentage {
    pub(super) fn from_tip(tip: PaceTip) -> Self {
        Self(tip.delta_percent.round() as i16)
    }

    pub(crate) fn label(self, reserve_positive: bool) -> String {
        let signed = if reserve_positive { -self.0 } else { self.0 };
        match signed {
            0 => "0%".into(),
            n => format!("{n:+}%"),
        }
    }

    /// Explain even a one-point gap when the widget actually shows it.
    fn summary(self) -> String {
        let key = match self.0 {
            1.. => "delta-in-deficit",
            0 => return crate::i18n::tr("on-pace").into(),
            _ => "delta-in-reserve",
        };
        crate::i18n::format(key, &[("delta", self.0.unsigned_abs().to_string())])
    }

    pub(crate) fn color(self, appearance: Appearance) -> Rgb {
        match self.0 {
            1.. => appearance.palette().critical,
            0 => appearance.text(),
            _ => appearance.palette().healthy,
        }
    }
}

/// Accounts of a combined widget that still have some of a quota left, out
/// of those that reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AccountCount {
    pub(crate) free: usize,
    pub(crate) total: usize,
}

impl AccountCount {
    /// `7/12`, short enough for the taskbar.
    fn short(self) -> String {
        format!("{}/{}", self.free, self.total)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WidgetView {
    pub(crate) named_group: bool,
    pub(crate) id: String,
    pub(crate) style: TaskbarWidgetStyle,
    pub(crate) icon: Option<Icon>,
    pub(crate) provider: Option<ProviderId>,
    pub(crate) rows: Vec<Row>,
    pub(crate) show_labels: bool,
    pub(crate) show_values: bool,
    pub(crate) show_account_count: bool,
    /// Marks the pace on the widget's graphics; the hover card always does.
    pub(crate) show_pace: bool,
    pub(crate) show_pace_percentage: bool,
    pub(crate) color_pace: bool,
    pub(crate) pace_reserve_positive: bool,
    /// The hover card: each provider the widget reads, in full.
    pub(crate) card: Vec<CardSection>,
}

/// One provider in the hover card: every quota it reports, not only the
/// widget's, and what it used today.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CardSection {
    pub(crate) details: Vec<(String, String)>,
    pub(crate) provider: ProviderId,
    /// Section heading: the instance, or `instance · key` for one key.
    pub(crate) title: String,
    pub(crate) icon: Icon,
    /// Provider plan, drawn beside the heading.
    pub(crate) plan: Option<String>,
    /// Masked key of a key-scoped section, drawn on its own line.
    pub(crate) key_masked: Option<String>,
    /// Why a key-scoped section has no rows: the key's own failure.
    pub(crate) error: Option<String>,
    pub(crate) rows: Vec<Row>,
    /// Today's tokens and their API value, or spend for pay-as-you-go
    /// providers; `None` without usage statistics.
    pub(crate) today: Option<String>,
}

impl WidgetView {
    pub(crate) fn pace_percentage(&self, row: &Row) -> Option<PacePercentage> {
        if !self.show_pace_percentage {
            return None;
        }
        row.pace.map(PacePercentage::from_tip)
    }

    /// Whether any row writes a signed pace, with or without its value.
    pub(crate) fn shows_pace_text(&self) -> bool {
        self.rows
            .iter()
            .any(|row| self.pace_percentage(row).is_some())
    }

    /// Whether a value or its signed pace is written beside the graphic.
    pub(crate) fn has_value_text(&self) -> bool {
        self.show_values || self.shows_pace_text()
    }

    /// Mixed instances or groups need their own mark beside each indicator.
    pub(crate) fn row_icons(&self) -> bool {
        self.icon.is_some()
            && self.rows.first().is_some_and(|first| {
                self.rows
                    .iter()
                    .any(|row| match (&first.group, &row.group) {
                        (Some(a), Some(b)) => {
                            row.provider.kind() != first.provider.kind() || a != b
                        }
                        (None, None) => row.provider != first.provider,
                        _ => true,
                    })
            })
    }

    /// Whether anything is written beside or under the graphic.
    pub(crate) fn has_text(&self) -> bool {
        self.has_value_text() || self.show_labels || self.rows.iter().any(|row| row.reset.is_some())
    }

    /// The widget with detail given up to keep its place on a crowded
    /// taskbar: reset times first, then labels, pace, values and the mark. At
    /// [`COMPACT_LEVELS`] every design becomes bare meters, the narrowest
    /// graphic. A combined quota keeps its account count (`7/12`) until the
    /// values go, since telling how many accounts are left is its purpose.
    pub(crate) fn compacted(&self, level: u8) -> Self {
        let mut view = self.clone();
        let graphic = view.style.has_graphic();
        if level >= 1 {
            let keeps_count = view.show_account_count && level < 4 && view.style.has_reset();
            for row in &mut view.rows {
                row.reset = row
                    .accounts
                    .filter(|_| keeps_count)
                    .map(AccountCount::short);
            }
            // A text design whose reset time stood in for the value.
            view.show_values |= !graphic;
        }
        if level >= 2 {
            view.show_labels = false;
        }
        if level >= 3 {
            view.show_pace_percentage = false;
        }
        if level >= 4 && graphic {
            view.show_values = false;
        }
        if level >= 5 {
            view.icon = None;
        }
        if level >= COMPACT_LEVELS {
            view.style = TaskbarWidgetStyle::Meters;
            view.rows
                .truncate(TaskbarWidgetStyle::Meters.max_indicators());
            view.show_labels = false;
            view.show_values = false;
        }
        view
    }
}

/// How many steps [`WidgetView::compacted`] takes to the shortest layout.
pub(crate) const COMPACT_LEVELS: u8 = 6;

fn icon_for(provider: ProviderId, appearance: Appearance) -> Icon {
    let descriptor = crate::providers::registry::descriptor(provider.kind());
    Icon {
        name: descriptor.icon,
        badge: provider.badge(),
        tint: if appearance.colored_icons {
            appearance.provider_tint(provider)
        } else {
            appearance.text()
        },
    }
}

/// Use the reporting window for signed pace on both the widget and card.
fn use_pace_window(metric: &mut WidgetMetric, provider: ProviderId, limits: &RateLimits) {
    use crate::providers::registry::ProviderKind;

    if provider.kind() == ProviderKind::OpenCodeGo {
        // Settings samples give every quota a duration. Go reports only the reset.
        metric.window.duration_minutes = None;
    } else if provider.kind() == ProviderKind::Codex
        && metric.id != metric.resolved_id
        && let Some(live) =
            crate::quota::widget_data::resolve_metric(provider, limits, &metric.resolved_id)
    {
        // A missing Luna Reserve can fall back to the session. Use its own deadline.
        metric.window = live.window;
    }
}

fn resolve_row(
    indicator: &TrayIndicator,
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
    show_pace_percentage: bool,
) -> Option<Row> {
    let provider = indicator.provider()?;
    let limits = limits.get(provider);
    let (label, window) = crate::quota::widget_data::resolve_indicator(provider, limits, indicator)
        .map(|mut metric| {
            if show_pace_percentage {
                use_pace_window(&mut metric, provider, limits);
            }
            (Some(metric.label), metric.window)
        })
        .unwrap_or_default();
    Some(row_for(indicator, provider, label, window, appearance, now))
}

/// The row for `window`, named by the metric's runtime `label` when it has
/// one and by the catalog otherwise.
fn row_for(
    indicator: &TrayIndicator,
    provider: ProviderId,
    label: Option<String>,
    window: LimitWindow,
    appearance: Appearance,
    now: DateTime<Utc>,
) -> Row {
    let registered = crate::providers::registry::metric(provider.kind(), &indicator.metric_id);
    let full_label = label
        .or_else(|| registered.map(|metric| metric.localized_label().to_owned()))
        .unwrap_or_else(|| indicator.metric_id.clone());
    // Runtime names (a reserve standing in for the session) stay in full.
    let label = match registered {
        Some(metric) if full_label == metric.localized_label() => {
            metric.localized_short_label().to_owned()
        }
        _ => full_label.clone(),
    };
    let pace = window.pace_tip(indicator.limit_value == LimitValue::Used, now);
    let displayed = crate::quota::widget_data::displayed_percent(&window, indicator.limit_value);
    let (color, tinted) = appearance.palette().color(
        indicator,
        window.remaining_percent(),
        appearance.provider_tint(provider),
    );
    Row {
        provider,
        label,
        full_label,
        pace,
        value: crate::quota::widget_data::percent_text(displayed),
        progress: displayed.map(|value| f32::from(value) / 100.0),
        color,
        tinted,
        resets_at: window.resets_at,
        icon: icon_for(provider, appearance),
        limit_value: indicator.limit_value,
        reset: None,
        accounts: None,
        notes: Vec::new(),
        segments: Vec::new(),
        group: None,
    }
}

/// Enabled accounts belonging to `(driver, group_name)` (`""` = default shared).
fn group_members(
    driver: ProviderKind,
    group_name: &str,
    enabled: &[ProviderId],
) -> Vec<ProviderId> {
    enabled
        .iter()
        .copied()
        .filter(|provider| {
            provider.kind() == driver
                && if group_name.is_empty() {
                    !provider.is_standalone() && provider.account_group().is_none()
                } else {
                    provider.account_group().as_deref() == Some(group_name)
                }
        })
        .collect()
}

/// Whether an account has reported any quota at all, as opposed to one that
/// has not been read yet or failed.
fn reports_any(limits: &crate::quota::limits::RateLimits) -> bool {
    [&limits.primary, &limits.secondary]
        .into_iter()
        .chain(limits.additional_limits.iter().map(|limit| &limit.window))
        .any(|window| window.used_percent.is_some())
}

fn named_row(
    indicator: &TrayIndicator,
    group_name: &str,
    members: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
) -> Option<Row> {
    let first = *members.first()?;
    let quota = crate::quota::groups::quota(members, limits, &indicator.metric_id)?;
    let capacity = quota.capacity();
    let left = quota.remaining();
    let amount = if indicator.limit_value == LimitValue::Used {
        capacity - left
    } else {
        left
    };
    let window = LimitWindow {
        used_percent: Some(((capacity - left) * 100 / capacity) as u8),
        resets_at: quota.next_reset(now).map(|(at, _)| at),
        duration_minutes: None,
    };
    let mut row = row_for(indicator, first, Some(quota.label), window, appearance, now);
    row.icon.badge = None;
    row.group = Some(group_name.to_owned());
    row.value = format!("{amount}%");
    row.progress = Some(amount as f32 / capacity as f32);
    row.accounts = Some(AccountCount {
        free: quota.segments.iter().filter(|s| s.remaining > 0).count(),
        total: quota.segments.len(),
    });
    for segment in quota.segments {
        let percent = if indicator.limit_value == LimitValue::Used {
            100 - segment.remaining
        } else {
            segment.remaining
        };
        let (color, _) = appearance.palette().color(
            indicator,
            Some(segment.remaining),
            appearance.provider_tint(segment.provider),
        );
        row.segments.push((f32::from(percent) / 100., color));
        row.notes.push(format!(
            "{} · {percent}% · {}",
            segment.provider.display_name(),
            crate::format::format_reset_in(segment.reset)
        ));
    }
    Some(row)
}

#[allow(clippy::too_many_arguments)]
fn resolve_group_row(
    indicator: &TrayIndicator,
    driver: ProviderKind,
    group_name: &str,
    enabled: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
) -> Row {
    let members = group_members(driver, group_name, enabled);
    if let Some(row) = named_row(indicator, group_name, &members, limits, appearance, now) {
        return row;
    }
    let first = members
        .into_iter()
        .next()
        .unwrap_or_else(|| ProviderId::primary(driver));
    let mut row = row_for(
        indicator,
        first,
        None,
        LimitWindow::default(),
        appearance,
        now,
    );
    row.icon.badge = None;
    row.group = Some(group_name.to_owned());
    row
}

/// One quota over several accounts, as one tank: the average of what each
/// has left (or used), how many still have some, and when the next spent one
/// comes back.
///
/// An account that reports other quotas but not this one cannot use it now
/// (Antigravity turns a family's 5h session off while its weekly allowance is
/// spent), so it counts as spent. Accounts that reported nothing yet are left
/// out, and a quota no account reports shows no data. Another quota never
/// stands in for a missing one, even for providers that allow single-account fallback.
fn combined_row(
    indicator: &TrayIndicator,
    accounts: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
) -> Option<Row> {
    combined_row_and_window(indicator, accounts, limits, appearance, now).map(|(row, _)| row)
}

/// The combined row and the window name (`5h`, `7d`) its quota has, when
/// the quota is a standard session or weekly window.
fn combined_row_and_window(
    indicator: &TrayIndicator,
    accounts: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
) -> Option<(Row, Option<&'static str>)> {
    let first = *accounts.first()?;
    let per_account = |account: ProviderId| TrayIndicator {
        provider_id: account.id().to_owned(),
        key_id: None,
        account_group: None,
        ..indicator.clone()
    };
    let mut label = None;
    let mut cadence: Option<LimitWindow> = None;
    let mut windows = accounts
        .iter()
        .filter_map(|&account| {
            let account_limits = limits.get(account);
            let exhausted_weekly = crate::providers::registry::backing_weekly_window(
                account.kind(),
                account_limits,
                &indicator.metric_id,
            )
            .filter(|window| window.blocks_session(account.kind()));
            let reported = crate::quota::widget_data::resolve_indicator(
                account,
                account_limits,
                &per_account(account),
            )
            .filter(|metric| {
                metric.resolved_id == indicator.metric_id && metric.window.used_percent.is_some()
            });
            match reported {
                Some(metric) => {
                    label.get_or_insert(metric.label);
                    cadence.get_or_insert_with(|| metric.window.clone());
                    if let Some(weekly) = exhausted_weekly {
                        Some(LimitWindow {
                            used_percent: Some(100),
                            resets_at: crate::quota::groups::exhausted_session_reset(
                                Some(&metric.window),
                                weekly,
                            ),
                            duration_minutes: None,
                        })
                    } else {
                        Some(metric.window)
                    }
                }
                None if exhausted_weekly.is_some() => Some(LimitWindow {
                    used_percent: Some(100),
                    resets_at: exhausted_weekly.and_then(|weekly| {
                        crate::quota::groups::exhausted_session_reset(None, weekly)
                    }),
                    duration_minutes: None,
                }),
                None if reports_any(account_limits) => Some(LimitWindow {
                    used_percent: Some(100),
                    ..LimitWindow::default()
                }),
                None => None,
            }
        })
        .collect::<Vec<_>>();
    if label.is_none() {
        // No account reports this quota itself.
        windows.clear();
    }
    let total = windows.len();
    let free = windows
        .iter()
        .filter(|window| window.remaining_percent().is_some_and(|left| left > 0))
        .count();
    let used_percent = (total > 0).then(|| {
        let used = windows
            .iter()
            .map(|window| usize::from(window.used_percent.unwrap_or_default().min(100)))
            .sum::<usize>();
        u8::try_from((used + total / 2) / total).unwrap_or(100)
    });
    let next_back = windows
        .iter()
        .filter(|window| window.remaining_percent() == Some(0))
        .filter_map(|window| window.resets_at)
        .filter(|at| *at > now)
        .min();
    // No duration: accounts reset at different times, so there is no pace.
    let window = LimitWindow {
        used_percent,
        resets_at: next_back,
        duration_minutes: None,
    };
    let mut row = row_for(&per_account(first), first, label, window, appearance, now);
    row.icon.badge = None;
    if total > 0 {
        let count = AccountCount { free, total };
        row.accounts = Some(count);
        row.notes.push(crate::i18n::format(
            "taskbar-accounts-free",
            &[("free", free.to_string()), ("total", total.to_string())],
        ));
        if let Some(at) = next_back {
            row.notes.push(crate::i18n::format(
                "taskbar-accounts-next",
                &[
                    ("time", crate::format::countdown(at, now)),
                    ("clock", crate::format::reset_clock(at)),
                ],
            ));
        }
    }
    let window_name = cadence.and_then(|window| {
        if window.duration_minutes == Some(FIVE_HOUR_MINUTES) {
            Some(crate::i18n::tr("short-5h"))
        } else if window.looks_like_weekly(now) {
            Some(crate::i18n::tr("short-7d"))
        } else {
            None
        }
    });
    Some((row, window_name))
}

const FIVE_HOUR_MINUTES: u32 = 300;

/// Rows of a combined widget, named by their window alone (`5h`, `7d`) when
/// the provider mark beside them says whose quotas they are and the short
/// names still tell every row apart.
fn combined_rows<'a>(
    widget: &TaskbarWidget,
    indicators: impl Iterator<Item = &'a TrayIndicator>,
    accounts: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
) -> Vec<Row> {
    let rows = indicators
        .filter_map(|indicator| {
            if widget.uses_group() {
                let first = *accounts.first()?;
                let group_name = widget.group_name().unwrap_or("");
                let row = named_row(indicator, group_name, accounts, limits, appearance, now)
                    .unwrap_or_else(|| {
                        let mut row = row_for(
                            indicator,
                            first,
                            None,
                            LimitWindow::default(),
                            appearance,
                            now,
                        );
                        row.icon.badge = None;
                        row.group = Some(group_name.to_owned());
                        row
                    });
                return Some((row, None));
            }
            combined_row_and_window(indicator, accounts, limits, appearance, now)
        })
        .collect::<Vec<_>>();
    let names = rows.iter().map(|(_, name)| *name).collect::<Vec<_>>();
    let distinct = names
        .iter()
        .enumerate()
        .all(|(index, name)| name.is_some() && !names[..index].contains(name));
    rows.into_iter()
        .map(|(mut row, name)| {
            if let Some(name) = name.filter(|_| distinct && widget.show_icon) {
                row.label = name.to_owned();
            }
            row
        })
        .collect()
}

/// Every enabled account of the widget's provider, in display order; the
/// widget's own instance until settings are published.
fn accounts_of(widget: &TaskbarWidget, enabled: &[ProviderId]) -> Vec<ProviderId> {
    let Some(first) = widget.provider() else {
        return Vec::new();
    };
    let accounts = enabled
        .iter()
        .copied()
        .filter(|provider| widget.includes_account(*provider))
        .collect::<Vec<_>>();
    if accounts.is_empty() && !widget.uses_group() {
        vec![first]
    } else {
        accounts
    }
}

pub(crate) fn resolve(
    widget: &TaskbarWidget,
    limits: &ProviderLimits,
    appearance: Appearance,
) -> WidgetView {
    let enabled = crate::providers::instances::published_enabled_providers();
    let accounts = widget
        .combines_accounts()
        .then(|| accounts_of(widget, &enabled));
    resolve_with_cards(
        widget,
        accounts.as_deref(),
        &enabled,
        limits,
        appearance,
        &Default::default(),
    )
}

/// The widget's view; `accounts` combines every listed account instead of
/// reading each indicator's own instance.
#[cfg(test)]
fn resolve_for(
    widget: &TaskbarWidget,
    accounts: Option<&[ProviderId]>,
    limits: &ProviderLimits,
    appearance: Appearance,
) -> WidgetView {
    resolve_with_cards(
        widget,
        accounts,
        accounts.unwrap_or(&[]),
        limits,
        appearance,
        &Default::default(),
    )
}

fn resolve_with_cards(
    widget: &TaskbarWidget,
    accounts: Option<&[ProviderId]>,
    enabled: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    cards: &crate::settings::TaskbarSettings,
) -> WidgetView {
    let now = Utc::now();
    let style = widget.style;
    let reset = if style.has_reset() {
        widget.reset
    } else {
        TaskbarResetDisplay::Off
    };
    let indicators = widget.indicators.iter().take(style.max_indicators());
    let show_account_count = widget.show_account_count && style.has_reset();
    let show_pace_percentage = widget.show_pace_percentage && widget.supports_pace_percentage();
    let mut rows = match accounts {
        Some(accounts) => combined_rows(widget, indicators, accounts, limits, appearance, now),
        None => indicators
            .filter_map(|indicator| {
                if let Some((driver, group_name)) = indicator.group() {
                    Some(resolve_group_row(
                        indicator, driver, group_name, enabled, limits, appearance, now,
                    ))
                } else {
                    resolve_row(indicator, limits, appearance, now, show_pace_percentage)
                }
            })
            .collect(),
    };
    for row in &mut rows {
        let when = row
            .resets_at
            .filter(|at| *at > now)
            .and_then(|at| match reset {
                TaskbarResetDisplay::Off => None,
                TaskbarResetDisplay::Countdown => Some(crate::format::countdown(at, now)),
                TaskbarResetDisplay::Clock => Some(crate::format::reset_clock(at)),
            });
        // A combined quota says how many accounts have some left when enabled,
        // then when the next spent one is back.
        row.reset = match row.accounts {
            Some(count) if show_account_count => Some(match when {
                Some(when) => format!("{} \u{00b7} {when}", count.short()),
                None => count.short(),
            }),
            Some(_) | None => when,
        };
    }
    let (named_group, provider, icon) = match accounts {
        Some(ids) => {
            let named_group = widget.uses_group();
            let provider = if named_group {
                ids.first().copied()
            } else {
                widget.provider()
            };
            let icon = widget
                .show_icon
                .then(|| {
                    provider.map(|provider| {
                        let mut icon = icon_for(provider, appearance);
                        icon.badge = None;
                        icon
                    })
                })
                .flatten();
            (named_group, provider, icon)
        }
        None => match rows.first() {
            Some(first) => {
                let (named_group, provider) = match first.group.as_deref() {
                    Some(group_name) => (
                        true,
                        group_members(first.provider.kind(), group_name, enabled)
                            .into_iter()
                            .next(),
                    ),
                    None => (false, Some(first.provider)),
                };
                let icon = widget.show_icon.then(|| first.icon.clone());
                (named_group, provider, icon)
            }
            None => {
                let provider = widget.provider();
                let icon = widget
                    .show_icon
                    .then(|| provider.map(|provider| icon_for(provider, appearance)))
                    .flatten();
                (false, provider, icon)
            }
        },
    };
    let mut card = match accounts {
        Some(accounts) => combined_card(widget, accounts, limits, appearance, now, cards),
        None => card_sections(
            widget,
            enabled,
            limits,
            appearance,
            now,
            cards,
            show_pace_percentage,
        ),
    };
    // Keep the explanation available even when the taskbar compacts the text away.
    if show_pace_percentage {
        for row in card.iter_mut().flat_map(|section| &mut section.rows) {
            if let Some(tip) = row.pace {
                row.notes.push(PacePercentage::from_tip(tip).summary());
            }
        }
    }
    WidgetView {
        named_group,
        id: widget.id.clone(),
        style,
        icon,
        provider,
        rows,
        show_labels: widget.show_labels && style.has_labels(),
        // Text designs always say something: the percentage, unless the
        // reset time stands in for it.
        show_values: widget.show_values
            || (!style.has_graphic() && reset == TaskbarResetDisplay::Off),
        show_account_count,
        show_pace: widget.show_pace,
        show_pace_percentage,
        color_pace: widget.color_pace,
        pace_reserve_positive: widget.pace_reserve_positive,
        card,
    }
}

/// `Antigravity · all accounts`.
pub(crate) fn combined_title(kind: ProviderKind) -> String {
    crate::i18n::format(
        "taskbar-all-accounts-title",
        &[("provider", kind.display_name().to_owned())],
    )
}

/// `Antigravity · Shared (default)` or `Antigravity · Work`.
pub(crate) fn group_title(kind: ProviderKind, group_name: &str) -> String {
    let suffix = if group_name.is_empty() {
        crate::i18n::tr("account-group-shared")
    } else {
        group_name
    };
    format!("{} \u{00b7} {suffix}", kind.display_name())
}

#[allow(clippy::too_many_arguments)]
fn group_card_section(
    configured: &[&TrayIndicator],
    accounts: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
    cards: &crate::settings::TaskbarSettings,
    use_named_rows: bool,
    group_name: &str,
    title: String,
    keep_empty_rows: bool,
) -> Option<CardSection> {
    let &first = accounts.first()?;
    let limit_value = configured
        .first()
        .map_or(LimitValue::Remaining, |indicator| indicator.limit_value);
    let extras = accounts
        .iter()
        .flat_map(|&provider| limits.get(provider).additional_limits.iter())
        .map(|limit| {
            crate::providers::registry::additional_limit_brick_id(first.kind(), &limit.id)
        });
    let metrics = crate::providers::registry::settings_brick_ids(first.kind(), extras);
    let mut has_visible_metric = false;
    let rows: Vec<_> = metrics
        .iter()
        .filter(|id| {
            crate::providers::registry::metric(first.kind(), id).is_some()
                || id.contains(".additional.")
        })
        .filter_map(|metric| {
            let indicator = configured
                .iter()
                .copied()
                .find(|indicator| indicator.metric_id == *metric)
                .cloned()
                .unwrap_or_else(|| TrayIndicator {
                    limit_value,
                    ..TrayIndicator::new(first, metric.as_str())
                });
            let included = accounts
                .iter()
                .copied()
                .filter(|&p| cards.shows_card(p, metric))
                .collect::<Vec<_>>();
            has_visible_metric |= !included.is_empty();
            if use_named_rows {
                named_row(&indicator, group_name, &included, limits, appearance, now)
            } else {
                combined_row(&indicator, &included, limits, appearance, now)
            }
        })
        .filter(|row| row.accounts.is_some())
        .collect();
    let mut icon = icon_for(first, appearance);
    icon.badge = None;
    let mut details = Vec::new();
    for &account in accounts {
        let snapshot = limits.get(account);
        let mut items = hover_details(account, snapshot, cards);
        let usage = crate::providers::registry::usage_brick_id(account.kind());
        if cards.shows_card(account, &usage)
            && let Some(value) = today_usage(account, &snapshot.usage)
        {
            items.push((crate::i18n::tr("today").into(), value));
        }
        for (label, value) in items {
            details.push((format!("{} · {label}", account.qualified_name()), value));
        }
    }
    if (!has_visible_metric && details.is_empty())
        || (!keep_empty_rows && rows.is_empty() && details.is_empty())
    {
        return None;
    }
    Some(CardSection {
        details,
        provider: first,
        title,
        icon,
        plan: None,
        key_masked: None,
        error: None,
        rows,
        today: None,
    })
}

/// The hover card of a combined widget: one section with every quota the
/// provider reports, each over all accounts. The popup lists the accounts.
fn combined_card(
    widget: &TaskbarWidget,
    accounts: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
    cards: &crate::settings::TaskbarSettings,
) -> Vec<CardSection> {
    let Some(&first) = accounts.first() else {
        return Vec::new();
    };
    let configured = widget.indicators.iter().collect::<Vec<_>>();
    let group_name = widget.group_name().unwrap_or("");
    let title = if widget.uses_group() {
        group_title(first.kind(), group_name)
    } else {
        combined_title(first.kind())
    };
    group_card_section(
        &configured,
        accounts,
        limits,
        appearance,
        now,
        cards,
        widget.uses_group(),
        group_name,
        title,
        true,
    )
    .into_iter()
    .collect()
}

#[derive(PartialEq, Eq)]
enum CardTarget {
    Instance(ProviderId, Option<String>),
    Group(ProviderKind, String),
}

/// Every provider or group the widget reads, each with all of its quotas.
/// Quotas the widget shows keep its colors and remaining/used choice.
fn card_sections(
    widget: &TaskbarWidget,
    enabled: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
    cards: &crate::settings::TaskbarSettings,
    show_pace_percentage: bool,
) -> Vec<CardSection> {
    // One section per group or instance, split per key when reading single keys.
    let mut targets: Vec<CardTarget> = Vec::new();
    for indicator in &widget.indicators {
        let target = if let Some((driver, group_name)) = indicator.group() {
            CardTarget::Group(driver, group_name.to_owned())
        } else {
            let Some(provider) = indicator.provider() else {
                continue;
            };
            let key_id = crate::quota::widget_data::effective_key(indicator, limits.get(provider))
                .map(str::to_owned);
            CardTarget::Instance(provider, key_id)
        };
        if !targets.contains(&target) {
            targets.push(target);
        }
    }
    targets
        .into_iter()
        .filter_map(|target| match target {
            CardTarget::Group(driver, group_name) => {
                let members = group_members(driver, &group_name, enabled);
                let configured = widget
                    .indicators
                    .iter()
                    .filter(|indicator| indicator.group() == Some((driver, group_name.as_str())))
                    .collect::<Vec<_>>();
                group_card_section(
                    &configured,
                    &members,
                    limits,
                    appearance,
                    now,
                    cards,
                    true,
                    &group_name,
                    group_title(driver, &group_name),
                    false,
                )
            }
            CardTarget::Instance(provider, key_id) => {
                let configured = widget
                    .indicators
                    .iter()
                    .filter(|indicator| {
                        indicator.account_group.is_none()
                            && indicator.provider() == Some(provider)
                            && crate::quota::widget_data::effective_key(
                                indicator,
                                limits.get(provider),
                            )
                            .map(str::to_owned)
                                == key_id
                    })
                    .collect::<Vec<_>>();
                let rows = match key_id.as_deref() {
                    Some(key_id) => key_rows(
                        provider,
                        key_id,
                        &configured,
                        limits,
                        appearance,
                        now,
                        cards,
                    ),
                    None => aggregate_rows(
                        provider,
                        &configured,
                        limits,
                        appearance,
                        now,
                        cards,
                        show_pace_percentage,
                    ),
                };
                let provider_limits = limits.get(provider);
                let key = key_id.as_deref().and_then(|key_id| {
                    provider_limits
                        .opencode_go_keys
                        .iter()
                        .find(|key| key.id == key_id)
                });
                let (plan, key_masked) = match key_id.as_deref() {
                    Some(_) => (None, key.and_then(|key| key.masked_key.clone())),
                    None => (
                        provider_limits
                            .plan_type
                            .as_deref()
                            .filter(|plan| !plan.trim().is_empty())
                            .map(crate::format::capitalize_plan_name),
                        None,
                    ),
                };
                // A failed key has no windows to draw; its reason takes their place.
                let error = key
                    .and_then(|key| key.error.clone())
                    .filter(|_| rows.is_empty());
                Some(CardSection {
                    details: if key_id.is_none() {
                        hover_details(provider, provider_limits, cards)
                    } else {
                        Vec::new()
                    },
                    provider,
                    title: match key_id.as_deref() {
                        Some(key_id) => format!(
                            "{} \u{00b7} {}",
                            provider.qualified_name(),
                            provider
                                .key_name(key_id)
                                .unwrap_or_else(|| key_id.to_owned())
                        ),
                        None => provider.qualified_name(),
                    },
                    icon: icon_for(provider, appearance),
                    plan,
                    key_masked,
                    error,
                    rows,
                    today: (key_id.is_none()
                        && cards.shows_card(
                            provider,
                            &crate::providers::registry::usage_brick_id(provider.kind()),
                        ))
                    .then(|| today_usage(provider, &provider_limits.usage))
                    .flatten(),
                })
            }
        })
        .filter(|section| {
            !section.rows.is_empty()
                || section.today.is_some()
                || !section.details.is_empty()
                || section.error.is_some()
        })
        .collect()
}

fn hover_details(
    provider: ProviderId,
    limits: &crate::quota::limits::RateLimits,
    cards: &crate::settings::TaskbarSettings,
) -> Vec<(String, String)> {
    use crate::providers::registry;
    let kind = provider.kind();
    let visible = |id: &str| cards.shows_card(provider, id);
    let mut details = Vec::new();
    let resets = registry::resets_brick_id(kind);
    if visible(&resets) && limits.available_reset_count() > 0 {
        details.push((
            registry::brick_label(kind, &resets),
            limits.available_reset_count().to_string(),
        ));
    }
    let credits = registry::credits_brick_id(kind);
    if visible(&credits)
        && let Some(value) =
            crate::ui::popup_window::formatting::credits_display_value(kind, limits)
    {
        details.push((registry::brick_label(kind, &credits), value));
    }
    let spending = registry::spending_brick_id(kind);
    if visible(&spending)
        && let Some(summary) = &limits.spending
    {
        let mut value = crate::format::currency::format(summary.used_microusd);
        if let Some(limit) = summary.limit_microusd {
            value.push_str(&format!(" / {}", crate::format::currency::format(limit)));
        }
        details.push((registry::brick_label(kind, &spending), value));
    }
    let keys = registry::keys_brick_id(kind);
    if visible(&keys) && !limits.opencode_go_keys.is_empty() {
        let total = limits.opencode_go_keys.len();
        let healthy = limits
            .opencode_go_keys
            .iter()
            .filter(|key| key.error.is_none())
            .count();
        details.push((
            registry::brick_label(kind, &keys),
            format!("{healthy}/{total}"),
        ));
    }
    let history = registry::history_brick_id(kind);
    if visible(&history) {
        for entry in crate::ui::popup_window::model::quota_history_series(kind, limits) {
            let cycles = &entry.series.cycles;
            let values = cycles[cycles.len().saturating_sub(3)..]
                .iter()
                .filter_map(|cycle| cycle.points.last())
                .map(|(_, used)| format!("{used}%"))
                .collect::<Vec<_>>();
            if !values.is_empty() {
                details.push((
                    format!(
                        "{} · {}",
                        registry::brick_label(kind, &history),
                        entry.short_label
                    ),
                    crate::i18n::format("taskbar-card-used", &[("value", values.join(" · "))]),
                ));
            }
        }
    }
    details
}

/// The quotas of one tracked key, in catalog order.
fn key_rows(
    provider: ProviderId,
    key_id: &str,
    configured: &[&TrayIndicator],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
    cards: &crate::settings::TaskbarSettings,
) -> Vec<Row> {
    let limit_value = configured
        .first()
        .map_or(LimitValue::Remaining, |indicator| indicator.limit_value);
    crate::providers::opencode::key_metric_ids()
        .into_iter()
        .filter(|metric_id| cards.shows_card(provider, metric_id))
        .filter_map(|metric_id| {
            let indicator = configured
                .iter()
                .find(|indicator| indicator.metric_id == metric_id)
                .map(|indicator| (*indicator).clone())
                .unwrap_or_else(|| TrayIndicator {
                    limit_value,
                    ..TrayIndicator::for_key(provider, key_id, metric_id)
                });
            // A window the key does not report has no lane to draw.
            let metric = crate::quota::widget_data::resolve_indicator(
                provider,
                limits.get(provider),
                &indicator,
            )?;
            if metric.window.is_empty() {
                return None;
            }
            Some(row_for(
                &indicator,
                provider,
                Some(metric.label),
                metric.window,
                appearance,
                now,
            ))
        })
        .collect()
}

/// Every quota an instance reports, deduplicated by the metric it resolves to.
fn aggregate_rows(
    provider: ProviderId,
    configured: &[&TrayIndicator],
    limits: &ProviderLimits,
    appearance: Appearance,
    now: DateTime<Utc>,
    cards: &crate::settings::TaskbarSettings,
    show_pace_percentage: bool,
) -> Vec<Row> {
    use crate::quota::widget_data::{metric_catalog, resolve_metric};

    let limit_value = configured
        .first()
        .map_or(LimitValue::Remaining, |indicator| indicator.limit_value);
    let limits = limits.get(provider);
    let mut unique: Vec<(WidgetMetric, Option<&TrayIndicator>)> = Vec::new();
    let mut seen = std::collections::HashMap::new();
    for (id, _) in metric_catalog(provider.kind(), limits) {
        let Some(mut metric) = resolve_metric(provider, limits, &id) else {
            continue;
        };
        if !cards.shows_card(provider, &metric.resolved_id) {
            continue;
        }
        if show_pace_percentage {
            use_pace_window(&mut metric, provider, limits);
        }
        let indicator = configured.iter().copied().find(|i| i.metric_id == id);
        let alias = seen
            .get(&metric.resolved_id)
            .or_else(|| seen.get(&metric.label))
            .copied();
        let index = alias.unwrap_or(unique.len());
        seen.insert(metric.resolved_id.clone(), index);
        seen.insert(metric.label.clone(), index);
        if let Some(index) = alias {
            // A session and a weekly reserve can share the Luna Reserve label.
            // Prefer the selected window, keeping both if both are selected.
            if !show_pace_percentage || indicator.is_none() {
                continue;
            }
            let (other, selected) = &mut unique[index];
            if selected.is_none() {
                *other = metric;
                *selected = indicator;
                continue;
            }
            if other.window == metric.window {
                continue;
            }
        }
        unique.push((metric, indicator));
    }
    unique
        .into_iter()
        .map(|(metric, indicator)| {
            let indicator = indicator.cloned().unwrap_or_else(|| TrayIndicator {
                limit_value,
                ..TrayIndicator::new(provider, metric.id)
            });
            row_for(
                &indicator,
                provider,
                Some(metric.label),
                metric.window,
                appearance,
                now,
            )
        })
        .collect()
}

/// `1.2M tokens · ≈ $3.40`, or `$1.23 · 45 requests` for providers billed
/// per request.
fn today_usage(provider: ProviderId, usage: &crate::usage::UsageStatistics) -> Option<String> {
    if !usage.has_data() {
        return None;
    }
    let today = &usage.today;
    if crate::providers::registry::descriptor(provider.kind()).usage_value
        == crate::providers::registry::UsageValue::Spend
    {
        return Some(format!(
            "{} \u{00b7} {}",
            crate::format::currency::format(today.estimated_cost_microusd),
            crate::i18n::format("requests", &[("v0", today.requests.to_string())]),
        ));
    }
    let tokens = crate::i18n::format(
        "taskbar-card-tokens",
        &[(
            "count",
            crate::format::format_token_count(today.total_tokens()),
        )],
    );
    Some(match today.estimated_api_value_usd() {
        Some(value) => format!(
            "{tokens} \u{00b7} \u{2248} {}",
            crate::format::currency::format_dollars(value)
        ),
        None => tokens,
    })
}

/// Whether a widget shows: while any instance it reads is enabled, or for a
/// combined/group indicator, any matching enabled account.
pub(crate) fn is_visible(widget: &TaskbarWidget, enabled: &[ProviderId]) -> bool {
    if !widget.enabled {
        return false;
    }
    if widget.combines_accounts() {
        return enabled
            .iter()
            .any(|&provider| widget.includes_account(provider));
    }
    widget.indicators.iter().any(|indicator| {
        if indicator.account_group.is_some() {
            enabled
                .iter()
                .any(|&provider| indicator.includes_account(provider))
        } else {
            indicator
                .provider()
                .is_some_and(|provider| enabled.contains(&provider))
        }
    })
}

/// Widgets that have at least one enabled instance, resolved in order.
pub(crate) fn resolve_visible(
    settings: &crate::settings::TaskbarSettings,
    enabled: &[ProviderId],
    limits: &ProviderLimits,
    appearance: Appearance,
) -> Vec<WidgetView> {
    settings
        .widgets
        .iter()
        .filter(|widget| is_visible(widget, enabled))
        .map(|widget| {
            let accounts = widget
                .combines_accounts()
                .then(|| accounts_of(widget, enabled));
            resolve_with_cards(
                widget,
                accounts.as_deref(),
                enabled,
                limits,
                appearance,
                settings,
            )
        })
        .filter(|view| !view.rows.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        providers::registry::ProviderKind,
        quota::limits::{LimitWindow, RateLimits},
    };

    fn appearance(light: bool) -> Appearance {
        Appearance {
            light,
            colored_icons: true,
            accent: [0, 120, 212],
        }
    }

    fn limits(session_used: u8, weekly_used: u8) -> ProviderLimits {
        let codex = ProviderId::primary(ProviderKind::Codex);
        ProviderLimits::from_entries([(
            codex,
            RateLimits {
                primary: LimitWindow {
                    used_percent: Some(session_used),
                    duration_minutes: Some(300),
                    resets_at: Some(Utc::now() + chrono::Duration::minutes(133)),
                },
                secondary: LimitWindow {
                    used_percent: Some(weekly_used),
                    duration_minutes: Some(10_080),
                    resets_at: Some(Utc::now() + chrono::Duration::days(3)),
                },
                ..RateLimits::default()
            },
        )])
    }

    #[test]
    fn preset_resolves_remaining_percentages_with_status_colors() {
        let widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        let view = resolve(&widget, &limits(58, 95), appearance(false));
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].value, "42%");
        assert_eq!(view.rows[0].progress, Some(0.42));
        assert_eq!(view.rows[0].color, [252, 225, 0]);
        assert_eq!(view.rows[1].value, "5%");
        assert_eq!(view.rows[1].color, [255, 153, 164]);
        assert!(view.icon.is_some());
    }

    #[test]
    fn used_values_and_light_theme_colors() {
        let mut widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        widget.indicators[0].limit_value = LimitValue::Used;
        let view = resolve(&widget, &limits(10, 0), appearance(true));
        assert_eq!(view.rows[0].value, "10%");
        // Status severity still follows what is left.
        assert_eq!(view.rows[0].color, [15, 123, 15]);
    }

    #[test]
    fn missing_data_shows_a_dash_in_the_text_color() {
        let widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        let view = resolve(&widget, &ProviderLimits::default(), appearance(false));
        assert_eq!(view.rows[0].value, "\u{2014}");
        assert_eq!(view.rows[0].progress, None);
        assert!(!view.rows[0].tinted);
    }

    #[test]
    fn style_caps_the_number_of_rows() {
        let mut widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        let provider = ProviderId::primary(ProviderKind::Codex);
        widget.indicators = vec![
            TrayIndicator::new(provider, "codex.session"),
            TrayIndicator::new(provider, "codex.weekly"),
            TrayIndicator::new(provider, "codex.session"),
        ];
        widget.style = TaskbarWidgetStyle::Glance;
        assert_eq!(
            resolve(&widget, &limits(0, 0), appearance(false))
                .rows
                .len(),
            2
        );
        widget.style = TaskbarWidgetStyle::Rings;
        assert_eq!(
            resolve(&widget, &limits(0, 0), appearance(false))
                .rows
                .len(),
            3
        );
    }

    #[test]
    fn hidden_icon_and_disabled_instances() {
        let provider = ProviderId::primary(ProviderKind::Codex);
        let mut widget = TaskbarWidget::for_provider(provider);
        widget.show_icon = false;
        assert!(
            resolve(&widget, &limits(0, 0), appearance(false))
                .icon
                .is_none()
        );
        let widgets = crate::settings::TaskbarSettings {
            widgets: vec![widget],
            ..Default::default()
        };
        assert!(resolve_visible(&widgets, &[], &limits(0, 0), appearance(false)).is_empty());
        assert_eq!(
            resolve_visible(&widgets, &[provider], &limits(0, 0), appearance(false)).len(),
            1
        );
    }

    #[test]
    fn standard_windows_get_short_labels_and_a_pace() {
        let widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        let view = resolve(&widget, &limits(58, 5), appearance(false));
        assert_eq!(view.rows[0].label, crate::i18n::tr("short-5h"));
        assert_eq!(view.rows[1].label, crate::i18n::tr("short-7d"));
        assert_eq!(view.rows[0].full_label, crate::i18n::tr("msg-5h-session"));
        // 167 of 300 minutes gone: an even burn leaves about 44 % now.
        let pace = view.rows[0].pace_marker().expect("the session has a pace");
        assert!((pace - 0.443).abs() < 0.01, "{pace}");
        assert!(view.show_pace);
    }

    fn codex_with_pace() -> TaskbarWidget {
        TaskbarWidget {
            show_pace_percentage: true,
            ..TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex))
        }
    }

    #[test]
    fn pace_settings_are_opt_in_and_round_trip() {
        let widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        let saved = serde_json::to_string(&widget).unwrap();
        assert!(!saved.contains("show_pace_percentage"));
        assert!(!saved.contains("color_pace"));

        let mut widget: TaskbarWidget = serde_json::from_str(&saved).unwrap();
        let view = resolve(&widget, &limits(79, 46), appearance(false));
        assert!(!view.show_pace_percentage);
        assert!(view.color_pace);
        assert!(view.card[0].rows.iter().all(|row| row.notes.is_empty()));

        widget.show_pace_percentage = true;
        widget.color_pace = false;
        widget.pace_reserve_positive = true;
        let saved = toml::to_string(&widget).unwrap();
        let restored: TaskbarWidget = toml::from_str(&saved).unwrap();
        assert_eq!(restored, widget);
    }

    #[test]
    fn signed_pace_uses_the_same_window_regardless_of_value_mode_or_marker() {
        let mut widget = codex_with_pace();
        widget.show_pace = false;
        // Expected usage is 55.67% for the session and 57.14% for the week.
        for light in [false, true] {
            let theme = appearance(light);
            for mode in [LimitValue::Remaining, LimitValue::Used] {
                widget.indicators[0].limit_value = mode;
                let view = resolve(&widget, &limits(79, 46), theme);
                assert!(!view.show_pace);
                let over = view.pace_percentage(&view.rows[0]).unwrap();
                let under = view.pace_percentage(&view.rows[1]).unwrap();
                assert_eq!(over.label(view.pace_reserve_positive), "+23%");
                assert_eq!(over.color(theme), theme.palette().critical);
                assert_eq!(under.label(view.pace_reserve_positive), "-11%");
                assert_eq!(under.color(theme), theme.palette().healthy);
            }
            let view = resolve(&widget, &limits(56, 57), theme);
            for row in &view.rows {
                let even = view.pace_percentage(row).unwrap();
                assert_eq!(even.label(view.pace_reserve_positive), "0%");
                assert_eq!(even.color(theme), theme.text());
            }
        }
    }

    #[test]
    fn reversing_the_pace_sign_preserves_colors_and_hover_text() {
        let mut widget = codex_with_pace();
        let data = limits(79, 46);
        let theme = appearance(false);
        let normal = resolve(&widget, &data, theme);
        widget.pace_reserve_positive = true;
        let flipped = resolve(&widget, &data, theme);
        for (row, label, color) in [
            (0, "-23%", theme.palette().critical),
            (1, "+11%", theme.palette().healthy),
        ] {
            let pace = flipped.pace_percentage(&flipped.rows[row]).unwrap();
            assert_eq!(pace.label(flipped.pace_reserve_positive), label);
            assert_eq!(pace.color(theme), color);
            assert_eq!(
                normal.card[0].rows[row].notes,
                flipped.card[0].rows[row].notes
            );
        }

        let rows = &normal.card[0].rows;
        let message = |key, delta: &str| crate::i18n::format(key, &[("delta", delta.to_owned())]);
        assert_eq!(rows[0].notes, [message("delta-in-deficit", "23")]);
        assert_eq!(rows[1].notes, [message("delta-in-reserve", "11")]);
        assert!(rows[0].resets_at.is_some());
        assert_eq!(PacePercentage(0).label(true), "0%");
        assert_eq!(PacePercentage(0).summary(), crate::i18n::tr("on-pace"));
        assert_eq!(
            PacePercentage(1).summary(),
            message("delta-in-deficit", "1")
        );
    }

    #[test]
    fn hiding_a_quota_on_hover_keeps_its_pace_on_the_taskbar() {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let mut settings = crate::settings::TaskbarSettings {
            widgets: vec![codex_with_pace()],
            ..Default::default()
        };
        settings
            .hover_cards
            .entry(codex.id().into())
            .or_default()
            .insert("codex.session".into(), false);

        let view =
            resolve_visible(&settings, &[codex], &limits(79, 46), appearance(false)).remove(0);
        assert_eq!(
            view.pace_percentage(&view.rows[0]),
            Some(PacePercentage(23))
        );
        let rows = &view.card[0].rows;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].notes, [PacePercentage(-11).summary()]);
    }

    #[test]
    fn reserve_hover_uses_the_selected_window_even_when_a_session_has_the_same_label() {
        use crate::quota::limits::{AdditionalLimit, GPT_RESERVE_LIMIT_ID, LUNA_RESERVE_TITLE};

        let codex = ProviderId::primary(ProviderKind::Codex);
        let mut widget = TaskbarWidget::for_provider(codex);
        widget.indicators = vec![TrayIndicator::new(codex, "codex.lunaReserve")];
        let mut data = limits(100, 20);
        let now = Utc::now();
        let session = now + chrono::Duration::minutes(60);
        let weekly = now + chrono::Duration::days(6);
        data.get_mut(codex).primary.resets_at = Some(session);
        data.get_mut(codex).secondary.resets_at = Some(weekly);

        // Without signed pace, keep the original weekly reset for a missing reserve.
        let original = resolve(&widget, &data, appearance(false));
        assert_eq!(original.rows[0].resets_at, Some(weekly));
        widget.show_pace_percentage = true;
        let fallback = resolve(&widget, &data, appearance(false));
        assert_eq!(fallback.rows[0].resets_at, Some(session));
        assert_eq!(fallback.card[0].rows[0].resets_at, Some(session));
        data.get_mut(codex).additional_limits.push(AdditionalLimit {
            id: GPT_RESERVE_LIMIT_ID.into(),
            title: LUNA_RESERVE_TITLE.into(),
            window: LimitWindow {
                used_percent: Some(40),
                ..Default::default()
            },
        });
        // The same 40% used is a deficit for the week and a reserve for the session.
        let view = resolve(&widget, &data, appearance(false));
        let reserve = &view.card[0].rows[0];
        assert_eq!(reserve.resets_at, Some(weekly));
        assert_eq!(reserve.notes, [PacePercentage(26).summary()]);

        widget
            .indicators
            .push(TrayIndicator::new(codex, "codex.session"));
        let view = resolve(&widget, &data, appearance(false));
        for (reset, delta) in [(session, -40), (weekly, 26)] {
            assert!(view.card[0].rows.iter().any(
                |r| r.resets_at == Some(reset) && r.notes == [PacePercentage(delta).summary()]
            ));
        }
    }

    #[test]
    fn mixed_preview_keeps_the_go_reset_without_a_signed_pace() {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let mut widget = TaskbarWidget::for_provider(codex);
        let go = ProviderId::primary(ProviderKind::OpenCodeGo);
        widget.indicators[1] = TrayIndicator::new(go, "opencode-go.session");
        let mut data = limits(79, 46);
        // Settings uses a five-hour sample for all providers.
        data.get_mut(go).primary = data.get(codex).primary.clone();
        let original = resolve(&widget, &data, appearance(false));
        widget.show_pace_percentage = true;
        let signed = resolve(&widget, &data, appearance(false));
        assert!(signed.pace_percentage(&signed.rows[0]).is_some());
        assert!(signed.pace_percentage(&signed.rows[1]).is_none());
        assert!(signed.card[1].rows[0].notes.is_empty());
        assert!(signed.rows[1].resets_at.is_some());
        assert_eq!(signed.rows[1].resets_at, original.rows[1].resets_at);
    }

    #[test]
    fn exhausted_quota_still_shows_the_fraction_of_time_left() {
        let mut widget = codex_with_pace();
        widget.color_pace = false;
        let view = resolve(&widget, &limits(100, 100), appearance(false));
        assert!(!view.color_pace);
        let row = &view.rows[0];
        assert_eq!(row.value, "0%");
        // 133 of 300 minutes remain.
        let pace = view.pace_percentage(row).unwrap();
        assert_eq!(pace.label(view.pace_reserve_positive), "+44%");
    }

    #[test]
    fn pace_percentage_needs_a_pace_but_not_a_visible_value() {
        let mut widget = codex_with_pace();
        let missing = resolve(&widget, &ProviderLimits::default(), appearance(false));
        assert_eq!(missing.pace_percentage(&missing.rows[0]), None);

        let data = limits(79, 46);
        let with_data = |widget: &TaskbarWidget| resolve(widget, &data, appearance(false));
        let view = with_data(&widget);
        assert!(view.compacted(2).show_pace_percentage);
        let compact = view.compacted(3);
        assert!(compact.show_values);
        assert!(!compact.show_pace_percentage);
        assert_eq!(compact.card, view.card);

        widget.style = TaskbarWidgetStyle::Dials;
        assert!(!with_data(&widget).show_pace_percentage);
        widget.style = TaskbarWidgetStyle::Rings;
        widget.show_values = false;
        let view = with_data(&widget);
        assert!(view.show_pace_percentage);
        assert!(!view.show_values);
        assert!(view.pace_percentage(&view.rows[0]).is_some());
        assert!(view.has_value_text());
        widget.show_values = true;
        assert!(with_data(&widget).show_pace_percentage);
        widget.all_accounts = true;
        assert!(!with_data(&widget).show_pace_percentage);
    }

    #[test]
    fn reset_time_follows_the_widget_setting() {
        let provider = ProviderId::primary(ProviderKind::Codex);
        let mut widget = TaskbarWidget::for_provider(provider);
        let view = resolve(&widget, &limits(10, 0), appearance(false));
        assert!(
            view.rows[0]
                .reset
                .as_deref()
                .is_some_and(|left| left.starts_with("2h"))
        );
        widget.reset = TaskbarResetDisplay::Clock;
        let view = resolve(&widget, &limits(10, 0), appearance(false));
        assert!(
            view.rows[0]
                .reset
                .as_deref()
                .is_some_and(|clock| clock.contains(':'))
        );
        widget.reset = TaskbarResetDisplay::Off;
        widget.show_values = false;
        let view = resolve(&widget, &limits(10, 0), appearance(false));
        assert!(view.rows[0].reset.is_none());
        // A Glance with nothing else to say keeps its percentages.
        assert!(view.show_values);
        widget.style = TaskbarWidgetStyle::Rings;
        let view = resolve(&widget, &limits(10, 0), appearance(false));
        assert!(!view.show_values);
        assert!(view.has_text(), "labels still show");
        widget.show_labels = false;
        let view = resolve(&widget, &limits(10, 0), appearance(false));
        assert!(!view.has_text());
    }

    #[test]
    fn named_group_preserves_sum_and_individual_fills() {
        let members = (0..3)
            .map(|n| {
                crate::providers::instances::ProviderInstance::new(
                    ProviderKind::Codex,
                    n.to_string(),
                )
                .provider_id()
            })
            .collect::<Vec<_>>();
        let mut limits = ProviderLimits::default();
        for (id, used) in members.iter().zip([20, 50, 80]) {
            limits.get_mut(*id).primary.used_percent = Some(used);
        }
        let widget = TaskbarWidget {
            account_group: Some((ProviderKind::Codex, "Personal".into())),
            ..TaskbarWidget::for_provider(members[0])
        };
        let view = resolve_for(&widget, Some(&members), &limits, appearance(false));
        assert_eq!(view.rows[0].value, "150%");
        assert_eq!(view.rows[1].progress, None);
        assert_eq!(view.card[0].rows.len(), 1);
        assert_eq!(view.rows[0].progress, Some(0.5));
        assert_eq!(
            view.card[0].rows[0]
                .segments
                .iter()
                .map(|s| s.0)
                .collect::<Vec<_>>(),
            vec![0.8, 0.5, 0.2]
        );
        assert!(view.card[0].title.contains("Personal"));
    }

    #[test]
    fn hover_preferences_do_not_change_strip_or_other_surfaces() {
        let provider = ProviderId::primary(ProviderKind::Codex);
        let widget = TaskbarWidget::for_provider(provider);
        let mut limits = limits(30, 10);
        limits.get_mut(provider).primary.resets_at = None;
        limits.get_mut(provider).secondary.resets_at = None;
        limits.get_mut(provider).credits = crate::quota::limits::Credits {
            unlimited: true,
            ..Default::default()
        };
        let original = resolve(&widget, &limits, appearance(false));
        let mut settings = crate::settings::TaskbarSettings {
            widgets: vec![widget.clone()],
            ..Default::default()
        };
        let mut overrides = std::collections::BTreeMap::new();
        for id in crate::providers::registry::catalog_brick_ids(provider.kind()) {
            overrides.insert(id, false);
        }
        settings.hover_cards.insert(provider.id().into(), overrides);
        let view = resolve_visible(&settings, &[provider], &limits, appearance(false)).remove(0);
        assert_eq!(original.rows, view.rows);
        assert!(view.card.is_empty());
        settings.hover_cards.get_mut(provider.id()).unwrap().insert(
            crate::providers::registry::credits_brick_id(provider.kind()),
            true,
        );
        let view = resolve_visible(&settings, &[provider], &limits, appearance(false)).remove(0);
        assert!(view.card[0].rows.is_empty());
        assert_eq!(view.card[0].details[0].1, crate::i18n::tr("unlimited"));
        assert_eq!(original, resolve(&widget, &limits, appearance(false)));
    }

    #[test]
    fn hover_card_shows_every_quota_and_today() {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let mut widget = TaskbarWidget::for_provider(codex);
        // The widget shows only the weekly quota, used.
        widget.indicators = vec![TrayIndicator {
            limit_value: LimitValue::Used,
            ..TrayIndicator::new(codex, "codex.weekly")
        }];
        let mut limits = limits(58, 5);
        let usage = crate::usage::TokenUsage {
            input_tokens: 1_000_000,
            output_tokens: 200_000,
            requests: 12,
            ..Default::default()
        };
        limits.get_mut(codex).usage = crate::usage::UsageStatistics {
            today: usage.clone(),
            history: usage,
            ..Default::default()
        };
        let view = resolve(&widget, &limits, appearance(false));
        assert_eq!(view.rows.len(), 1);
        let [section] = view.card.as_slice() else {
            panic!("one provider");
        };
        assert!(section.rows.len() >= 2, "session and weekly");
        let mut labels = section
            .rows
            .iter()
            .map(|row| row.full_label.clone())
            .collect::<Vec<_>>();
        labels.dedup();
        assert_eq!(
            labels.len(),
            section.rows.len(),
            "each quota once: {labels:?}"
        );
        let weekly = section
            .rows
            .iter()
            .find(|row| row.label == crate::i18n::tr("short-7d"))
            .expect("weekly row");
        assert_eq!(weekly.value, "5%", "keeps the widget's used choice");
        let session = &section.rows[0];
        assert_eq!(session.value, "58%", "the others follow it");
        assert!(
            section
                .today
                .as_deref()
                .is_some_and(|today| today.contains("1.2M"))
        );
    }

    #[test]
    fn retired_compact_style_reads_as_glance() {
        let widget: TaskbarWidget = toml::from_str("style = \"compact\"").unwrap();
        assert_eq!(widget.style, TaskbarWidgetStyle::Glance);
    }

    #[test]
    fn a_removed_key_keeps_the_instance_heading_and_metadata() {
        use crate::providers::registry::ProviderKind;

        let provider = ProviderId::primary(ProviderKind::OpenCodeGo);
        let mut limits = ProviderLimits::default();
        {
            let snapshot = limits.get_mut(provider);
            snapshot.primary.used_percent = Some(10);
            snapshot.secondary.used_percent = Some(20);
            snapshot.plan_type = Some("Go".into());
        }
        let widget = TaskbarWidget {
            style: TaskbarWidgetStyle::Glance,
            show_icon: false,
            indicators: vec![TrayIndicator::for_key(
                provider,
                "gone",
                "opencode-go.weekly",
            )],
            ..TaskbarWidget::for_provider(provider)
        };
        let view = resolve(
            &widget,
            &limits,
            Appearance {
                light: false,
                colored_icons: false,
                accent: [0, 0, 0],
            },
        );
        assert_eq!(view.card.len(), 1);
        assert_eq!(view.card[0].title, provider.qualified_name());
        assert_eq!(view.card[0].plan.as_deref(), Some("Go"));
        assert_eq!(view.card[0].key_masked, None);
        assert_eq!(view.rows[0].value, "80%");
    }

    #[test]
    fn a_key_section_keeps_its_masked_key_off_the_heading() {
        let provider = ProviderId::primary(ProviderKind::OpenCodeGo);
        let mut limits = ProviderLimits::default();
        {
            let snapshot = limits.get_mut(provider);
            snapshot.plan_type = Some("Go".into());
            snapshot.opencode_go_keys = vec![crate::quota::limits::OpenCodeGoKeySnapshot {
                id: "key-a".into(),
                masked_key: Some("\u{2026}f9eV".into()),
                rolling: LimitWindow {
                    used_percent: Some(10),
                    ..LimitWindow::default()
                },
                weekly: LimitWindow {
                    used_percent: Some(20),
                    ..LimitWindow::default()
                },
                ..Default::default()
            }];
        }
        let widget = TaskbarWidget {
            style: TaskbarWidgetStyle::Glance,
            show_icon: false,
            indicators: vec![TrayIndicator::for_key(
                provider,
                "key-a",
                "opencode-go.weekly",
            )],
            ..TaskbarWidget::for_provider(provider)
        };
        let view = resolve(
            &widget,
            &limits,
            Appearance {
                light: false,
                colored_icons: false,
                accent: [0, 0, 0],
            },
        );
        assert_eq!(view.card.len(), 1);
        assert_eq!(view.card[0].plan, None);
        assert_eq!(view.card[0].key_masked.as_deref(), Some("\u{2026}f9eV"));
        assert!(view.card[0].title.contains("OpenCode Go"));
        assert_eq!(view.card[0].rows.len(), 2);
    }

    #[test]
    fn a_key_section_skips_a_window_the_key_does_not_report() {
        let provider = ProviderId::primary(ProviderKind::OpenCodeGo);
        let mut limits = ProviderLimits::default();
        {
            let snapshot = limits.get_mut(provider);
            snapshot.opencode_go_keys = vec![crate::quota::limits::OpenCodeGoKeySnapshot {
                id: "key-a".into(),
                // Only the weekly window came back; the rolling one is empty.
                weekly: LimitWindow {
                    used_percent: Some(20),
                    ..LimitWindow::default()
                },
                ..Default::default()
            }];
        }
        let widget = TaskbarWidget {
            style: TaskbarWidgetStyle::Glance,
            show_icon: false,
            indicators: vec![TrayIndicator::for_key(
                provider,
                "key-a",
                "opencode-go.rolling",
            )],
            ..TaskbarWidget::for_provider(provider)
        };
        let view = resolve(&widget, &limits, appearance(false));
        let [section] = view.card.as_slice() else {
            panic!("one key section");
        };
        assert_eq!(section.rows.len(), 1, "only the populated window");
        assert_eq!(section.rows[0].label, crate::i18n::tr("short-7d"));
        assert_eq!(section.rows[0].value, "80%");
        assert_eq!(section.error, None);
    }

    #[test]
    fn a_failed_key_keeps_its_reason_instead_of_empty_rows() {
        let provider = ProviderId::primary(ProviderKind::OpenCodeGo);
        let mut limits = ProviderLimits::default();
        {
            let snapshot = limits.get_mut(provider);
            snapshot.opencode_go_keys = vec![crate::quota::limits::OpenCodeGoKeySnapshot {
                id: "key-a".into(),
                masked_key: Some("…f9eV".into()),
                error: Some("OpenCode Go returned HTTP 401".into()),
                ..Default::default()
            }];
        }
        let widget = TaskbarWidget {
            style: TaskbarWidgetStyle::Glance,
            show_icon: false,
            indicators: vec![TrayIndicator::for_key(
                provider,
                "key-a",
                "opencode-go.rolling",
            )],
            ..TaskbarWidget::for_provider(provider)
        };
        let view = resolve(&widget, &limits, appearance(false));
        let [section] = view.card.as_slice() else {
            panic!("one key section");
        };
        assert!(section.rows.is_empty(), "empty windows are not lanes");
        assert_eq!(
            section.error.as_deref(),
            Some("OpenCode Go returned HTTP 401")
        );
        assert_eq!(section.key_masked.as_deref(), Some("…f9eV"));
        assert!(section.title.contains("OpenCode Go"));
    }

    fn antigravity_accounts() -> [ProviderId; 4] {
        let kind = ProviderKind::Antigravity;
        [
            ProviderId::primary(kind),
            ProviderId::new(kind, "antigravity-b"),
            ProviderId::new(kind, "antigravity-c"),
            ProviderId::new(kind, "antigravity-d"),
        ]
    }

    fn gemini_session(used: u8, resets_at: DateTime<Utc>) -> RateLimits {
        RateLimits {
            primary: LimitWindow {
                used_percent: Some(used),
                resets_at: Some(resets_at),
                duration_minutes: Some(300),
            },
            ..RateLimits::default()
        }
    }

    #[test]
    fn antigravity_glance_keeps_missing_windows_separate_and_recovers() {
        use crate::providers::registry::{
            self, ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
        };
        use crate::quota::limits::AdditionalLimit;

        let provider = ProviderId::primary(ProviderKind::Antigravity);
        let now = Utc::now();
        let session_reset = now + chrono::Duration::hours(4);
        let weekly_reset = now + chrono::Duration::days(6);
        let label = |id| {
            registry::metric(provider.kind(), id)
                .unwrap()
                .localized_label()
        };
        for (session, weekly, source) in [
            (
                "antigravity.gemini",
                "antigravity.geminiWeekly",
                ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID,
            ),
            (
                "antigravity.thirdParty",
                "antigravity.thirdPartyWeekly",
                ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            ),
        ] {
            let widget = TaskbarWidget {
                indicators: vec![
                    TrayIndicator::new(provider, session),
                    TrayIndicator::new(provider, weekly),
                ],
                ..TaskbarWidget::for_provider(provider)
            };
            let mut data = ProviderLimits::default();
            data.get_mut(provider).additional_limits = vec![AdditionalLimit {
                id: source.into(),
                title: label(weekly).into(),
                window: LimitWindow {
                    used_percent: Some(1),
                    resets_at: Some(weekly_reset),
                    duration_minutes: Some(10_080),
                },
            }];
            let missing = resolve(&widget, &data, appearance(false)).rows;
            assert_eq!(missing.len(), 2);
            assert_eq!(missing[0].label, label(session));
            assert_eq!(missing[0].value, "\u{2014}");
            assert_eq!(missing[0].reset, None);
            assert_eq!(missing[0].resets_at, None);
            assert_eq!(missing[1].label, label(weekly));
            assert_eq!(missing[1].value, "99%");
            assert_eq!(missing[1].resets_at, Some(weekly_reset));

            let window = LimitWindow {
                used_percent: Some(20),
                resets_at: Some(session_reset),
                duration_minutes: Some(300),
            };
            let limits = data.get_mut(provider);
            if session == "antigravity.gemini" {
                limits.primary = window;
            } else {
                limits.secondary = window;
            }
            let restored = resolve(&widget, &data, appearance(false)).rows;
            assert_eq!(restored[0].label, missing[0].label);
            assert_eq!(restored[0].value, "80%");
            assert_eq!(restored[0].resets_at, Some(session_reset));
            assert_eq!(restored[1].resets_at, Some(weekly_reset));

            data.get_mut(provider).additional_limits.clear();
            let session_only = resolve(&widget, &data, appearance(false)).rows;
            assert_eq!(session_only[1].label, label(weekly));
            assert_eq!(session_only[1].value, "\u{2014}");
            assert_eq!(session_only[1].reset, None);
        }
    }

    #[test]
    fn combined_widget_averages_accounts_and_counts_the_ones_with_quota() {
        let accounts = antigravity_accounts();
        let soon = Utc::now() + chrono::Duration::minutes(40);
        let later = Utc::now() + chrono::Duration::minutes(120);
        // One account with 80 % left, two spent, one without data yet.
        let limits = ProviderLimits::from_entries([
            (accounts[0], gemini_session(20, later)),
            (accounts[1], gemini_session(100, later)),
            (accounts[2], gemini_session(100, soon)),
        ]);
        let widget = TaskbarWidget {
            all_accounts: true,
            indicators: vec![TrayIndicator::new(accounts[0], "antigravity.gemini")],
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let view = resolve_for(&widget, Some(&accounts), &limits, appearance(false));
        let [row] = view.rows.as_slice() else {
            panic!("one combined row");
        };
        // (80 + 0 + 0) / 3 left.
        assert_eq!(row.value, "27%");
        assert_eq!(row.accounts, Some(AccountCount { free: 1, total: 3 }));
        assert_eq!(row.resets_at, Some(soon), "the next spent account back");
        assert!(
            row.reset
                .as_deref()
                .is_some_and(|text| text.starts_with("1/3 \u{00b7} ")),
            "{:?}",
            row.reset
        );
        assert_eq!(row.pace, None, "accounts reset at different times");
        assert!(row.icon.badge.is_none());
        // A crowded taskbar drops the time first and the count only with the values.
        for (level, count) in [(1, Some("1/3")), (3, Some("1/3")), (4, None)] {
            assert_eq!(
                view.compacted(level).rows[0].reset.as_deref(),
                count,
                "level {level}"
            );
        }
        let [section] = view.card.as_slice() else {
            panic!("one summary section");
        };
        assert!(section.title.contains("Antigravity"));
        assert_eq!(section.rows.len(), 1, "only quotas some account reports");
        assert_eq!(section.rows[0].notes.len(), 2, "count and next return");
    }

    #[test]
    fn combined_widget_with_every_account_free_writes_only_the_count() {
        let accounts = antigravity_accounts();
        let later = Utc::now() + chrono::Duration::minutes(120);
        let limits = ProviderLimits::from_entries(
            accounts.map(|account| (account, gemini_session(40, later))),
        );
        let widget = TaskbarWidget {
            all_accounts: true,
            indicators: vec![TrayIndicator::new(accounts[0], "antigravity.gemini")],
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let view = resolve_for(&widget, Some(&accounts), &limits, appearance(false));
        assert_eq!(view.rows[0].value, "60%");
        assert_eq!(view.rows[0].reset.as_deref(), Some("4/4"));
        assert_eq!(view.card[0].rows[0].notes.len(), 1);
    }

    #[test]
    fn combined_widget_never_averages_a_stand_in_quota() {
        let accounts = [
            ProviderId::primary(ProviderKind::Codex),
            ProviderId::new(ProviderKind::Codex, "codex-b"),
        ];
        // Only the 5h session is known; the weekly row must not borrow it.
        let mut limits = limits(30, 0);
        limits.get_mut(accounts[0]).secondary = LimitWindow::default();
        let widget = TaskbarWidget {
            all_accounts: true,
            indicators: vec![TrayIndicator::new(accounts[0], "codex.weekly")],
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let view = resolve_for(&widget, Some(&accounts), &limits, appearance(false));
        assert_eq!(view.rows[0].value, "\u{2014}");
        assert_eq!(view.rows[0].accounts, None);
        // A plain widget on that account still falls back to the session.
        let single = TaskbarWidget {
            all_accounts: false,
            ..widget
        };
        assert_eq!(
            resolve_for(&single, None, &limits, appearance(false)).rows[0].value,
            "70%"
        );
    }

    #[test]
    fn an_account_without_the_quota_counts_as_spent() {
        let accounts = antigravity_accounts();
        let later = Utc::now() + chrono::Duration::minutes(120);
        // The second account's weekly allowance is spent, so Antigravity
        // turned its 5h session off: it reports only the weekly lane.
        let weekly_spent = RateLimits {
            additional_limits: vec![crate::quota::limits::AdditionalLimit {
                id: crate::providers::registry::ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                title: "Gemini weekly".into(),
                window: LimitWindow {
                    used_percent: Some(100),
                    resets_at: Some(later),
                    duration_minutes: Some(10_080),
                },
            }],
            ..RateLimits::default()
        };
        let limits = ProviderLimits::from_entries([
            (accounts[0], gemini_session(20, later)),
            (accounts[1], weekly_spent),
        ]);
        let widget = TaskbarWidget {
            all_accounts: true,
            indicators: vec![TrayIndicator::new(accounts[0], "antigravity.gemini")],
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let view = resolve_for(&widget, Some(&accounts), &limits, appearance(false));
        // (80 + 0) / 2: the two accounts not read yet stay out.
        assert_eq!(view.rows[0].value, "40%");
        assert_eq!(
            view.rows[0].accounts,
            Some(AccountCount { free: 1, total: 2 })
        );
        // No account reports Claude + GPT, so the card leaves it out.
        assert!(
            view.card[0]
                .rows
                .iter()
                .all(|row| !row.full_label.contains("GPT"))
        );
    }

    #[test]
    fn combined_rows_take_window_names_only_while_they_stay_distinct() {
        let accounts = antigravity_accounts();
        let later = Utc::now() + chrono::Duration::minutes(120);
        let mut both = gemini_session(20, later);
        both.secondary = LimitWindow {
            used_percent: Some(10),
            resets_at: Some(later),
            duration_minutes: Some(300),
        };
        both.additional_limits = vec![crate::quota::limits::AdditionalLimit {
            id: crate::providers::registry::ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(50),
                resets_at: Some(Utc::now() + chrono::Duration::days(3)),
                duration_minutes: Some(10_080),
            },
        }];
        let limits = ProviderLimits::from_entries([(accounts[0], both)]);
        let widget = |metrics: [&str; 2]| TaskbarWidget {
            all_accounts: true,
            indicators: metrics
                .iter()
                .map(|metric| TrayIndicator::new(accounts[0], *metric))
                .collect(),
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let labels = |widget: &TaskbarWidget| {
            resolve_for(widget, Some(&accounts), &limits, appearance(false))
                .rows
                .into_iter()
                .map(|row| row.label)
                .collect::<Vec<_>>()
        };
        let gemini = widget(["antigravity.gemini", "antigravity.geminiWeekly"]);
        assert_eq!(
            labels(&gemini),
            [crate::i18n::tr("short-5h"), crate::i18n::tr("short-7d")]
        );
        // Without the mark, "5h" would not say whose quota it is.
        let unmarked = TaskbarWidget {
            show_icon: false,
            ..gemini.clone()
        };
        assert_ne!(labels(&unmarked)[0], crate::i18n::tr("short-5h"));
        // Two 5h sessions keep their full names apart.
        let sessions = labels(&widget(["antigravity.gemini", "antigravity.thirdParty"]));
        assert_ne!(sessions[0], sessions[1]);
        assert_ne!(sessions[0], crate::i18n::tr("short-5h"));
    }

    #[test]
    fn combined_widget_without_data_shows_a_dash() {
        let accounts = antigravity_accounts();
        let widget = TaskbarWidget {
            all_accounts: true,
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let view = resolve_for(
            &widget,
            Some(&accounts),
            &ProviderLimits::default(),
            appearance(false),
        );
        assert_eq!(view.rows[0].value, "\u{2014}");
        assert_eq!(view.rows[0].accounts, None);
        assert_eq!(view.rows[0].reset, None);
        assert!(view.card[0].rows.is_empty());
    }

    #[test]
    fn combined_widget_follows_every_enabled_account_of_its_provider() {
        let [first, other, ..] = antigravity_accounts();
        let codex = ProviderId::primary(ProviderKind::Codex);
        let widget = TaskbarWidget {
            all_accounts: true,
            ..TaskbarWidget::for_provider(first)
        };
        assert!(is_visible(&widget, &[other]));
        assert!(!is_visible(&widget, &[codex]));
        assert_eq!(accounts_of(&widget, &[codex, other]), vec![other]);
        assert_eq!(accounts_of(&widget, &[]), vec![first]);
        let single = TaskbarWidget::for_provider(first);
        assert!(
            !is_visible(&single, &[other]),
            "a plain widget reads one account"
        );
    }

    #[test]
    fn a_widget_mixing_providers_never_combines_accounts() {
        let [first, other, ..] = antigravity_accounts();
        let codex = ProviderId::primary(ProviderKind::Codex);
        let widget = TaskbarWidget {
            all_accounts: true,
            indicators: vec![
                TrayIndicator::new(first, "antigravity.gemini"),
                TrayIndicator::new(codex, "codex.session"),
            ],
            ..TaskbarWidget::for_provider(first)
        };
        assert!(!widget.single_provider());
        assert!(!widget.combines_accounts());
        // Each indicator reads its own instance again, so the Codex row
        // keeps the Codex quota instead of looking for it in Antigravity.
        assert!(is_visible(&widget, &[codex]));
        assert!(!is_visible(&widget, &[other]));
        let view = resolve_visible(
            &crate::settings::TaskbarSettings {
                widgets: vec![widget],
                ..Default::default()
            },
            &[first, codex],
            &limits(30, 10),
            appearance(false),
        );
        assert!(view[0].rows.iter().all(|row| row.accounts.is_none()));
        assert!(view[0].rows.iter().any(|row| row.value == "70%"));
    }

    #[test]
    fn mixed_widget_with_shared_antigravity_preserves_other_metrics_and_shows_combined_and_individual_hover()
     {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-maria");
        let emilio = ProviderId::new(ProviderKind::Antigravity, "antigravity-emilio");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-stacy");
        // No instance uses the primary "antigravity" id; all three are non-primary.
        let enabled = [codex, maria, emilio, stacy];

        let mut limits = limits(79, 46);
        let now = Utc::now();
        let soon = now + chrono::Duration::minutes(40);
        let later = now + chrono::Duration::minutes(120);
        limits.get_mut(maria).primary = LimitWindow {
            used_percent: Some(20),
            resets_at: Some(later),
            duration_minutes: Some(300),
        };
        limits.get_mut(emilio).primary = LimitWindow {
            used_percent: Some(50),
            resets_at: Some(later),
            duration_minutes: Some(300),
        };
        limits.get_mut(stacy).primary = LimitWindow {
            used_percent: Some(100),
            resets_at: Some(soon),
            duration_minutes: Some(300),
        };
        limits.get_mut(maria).secondary = LimitWindow {
            used_percent: Some(10),
            resets_at: Some(later),
            duration_minutes: Some(300),
        };

        let mut codex_indicator = TrayIndicator::new(codex, "codex.session");
        codex_indicator.limit_value = LimitValue::Remaining;
        let shared_agy =
            TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini");
        let widget = TaskbarWidget {
            show_pace_percentage: true,
            indicators: vec![codex_indicator, shared_agy],
            ..TaskbarWidget::for_provider(codex)
        };
        assert!(is_visible(&widget, &enabled));

        let settings = crate::settings::TaskbarSettings {
            widgets: vec![widget],
            ..Default::default()
        };
        let mut views = resolve_visible(&settings, &enabled, &limits, appearance(false));
        assert_eq!(views.len(), 1);
        let view = views.remove(0);

        assert!(!view.named_group);
        assert_eq!(view.provider, Some(codex));
        assert!(view.row_icons());
        assert!(view.show_pace_percentage);
        assert_eq!(view.rows.len(), 2);

        // Codex keeps its exact percentage, pace, and reset untouched.
        assert_eq!(view.rows[0].value, "21%");
        assert!(view.pace_percentage(&view.rows[0]).is_some());
        assert!(view.rows[0].accounts.is_none());

        // Shared Antigravity shows summed remaining (80 + 50 + 0 = 130%) and 2/3 free.
        assert_eq!(view.rows[1].value, "130%");
        assert_eq!(view.rows[1].group.as_deref(), Some(""));
        assert_eq!(
            view.rows[1].accounts,
            Some(AccountCount { free: 2, total: 3 })
        );
        assert!(view.rows[1].icon.badge.is_none());
        assert!(view.rows[1].pace.is_none());

        // Hover card has Codex individually + Antigravity Shared with combined + per-account data.
        assert_eq!(view.card.len(), 2);
        assert_eq!(view.card[0].provider, codex);
        assert!(view.card[0].rows.len() >= 2);
        let agy_card = &view.card[1];
        assert_eq!(agy_card.title, group_title(ProviderKind::Antigravity, ""));
        assert!(agy_card.icon.badge.is_none());
        assert_eq!(agy_card.rows.len(), 2);
        assert_eq!(agy_card.rows[0].value, "130%");
        assert_eq!(
            agy_card.rows[0]
                .segments
                .iter()
                .map(|s| s.0)
                .collect::<Vec<_>>(),
            vec![0.8, 0.5, 0.0]
        );
        assert_eq!(agy_card.rows[0].notes.len(), 3);
        assert!(agy_card.rows[0].notes[0].contains("80%"));
        assert!(agy_card.rows[0].notes[1].contains("50%"));
        assert!(agy_card.rows[0].notes[2].contains("0%"));
    }

    #[test]
    fn mixed_widget_with_shared_and_individual_antigravity_keeps_both_sections() {
        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-maria");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-stacy");
        let enabled = [maria, stacy];

        let mut limits = ProviderLimits::default();
        limits.get_mut(maria).primary.used_percent = Some(20);
        limits.get_mut(stacy).primary.used_percent = Some(60);
        limits.get_mut(stacy).secondary.used_percent = Some(30);

        let shared = TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini");
        let individual = TrayIndicator::new(stacy, "antigravity.thirdParty");
        let widget = TaskbarWidget {
            indicators: vec![shared, individual],
            ..TaskbarWidget::for_provider(stacy)
        };
        let settings = crate::settings::TaskbarSettings {
            widgets: vec![widget],
            ..Default::default()
        };
        let view = resolve_visible(&settings, &enabled, &limits, appearance(false)).remove(0);

        assert!(view.named_group);
        assert_eq!(view.provider, Some(maria));
        assert!(view.row_icons());
        assert_eq!(view.rows[0].value, "120%");
        assert_eq!(view.rows[1].value, "70%");
        assert_eq!(view.card.len(), 2);
        assert_eq!(
            view.card[0].title,
            group_title(ProviderKind::Antigravity, "")
        );
        assert_eq!(view.card[0].rows[0].segments.len(), 2);
        assert_eq!(view.card[1].provider, stacy);
    }

    #[test]
    fn pure_group_indicators_share_one_leading_icon_and_one_card_section() {
        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-maria");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-stacy");
        let enabled = [maria, stacy];

        let mut limits = ProviderLimits::default();
        limits.get_mut(maria).primary.used_percent = Some(25);
        limits.get_mut(stacy).primary.used_percent = Some(50);
        limits.get_mut(maria).secondary.used_percent = Some(10);
        limits.get_mut(stacy).secondary.used_percent = Some(20);

        let mut g1 = TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini");
        g1.limit_value = LimitValue::Used;
        let g2 = TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.thirdParty");
        let widget = TaskbarWidget {
            indicators: vec![g1, g2],
            ..TaskbarWidget::for_provider(maria)
        };
        let settings = crate::settings::TaskbarSettings {
            widgets: vec![widget],
            ..Default::default()
        };
        let view = resolve_visible(&settings, &enabled, &limits, appearance(false)).remove(0);

        assert!(view.named_group);
        assert_eq!(view.provider, Some(maria));
        assert!(!view.row_icons());
        assert!(view.icon.as_ref().is_some_and(|icon| icon.badge.is_none()));
        assert_eq!(view.rows[0].value, "75%");
        assert_eq!(view.rows[1].value, "170%");
        assert_eq!(view.card.len(), 1);
        assert_eq!(view.card[0].rows[0].value, "75%");
        assert_eq!(view.card[0].rows[0].limit_value, LimitValue::Used);
        assert_eq!(view.card[0].rows[1].value, "170%");
        assert_eq!(view.card[0].rows[1].limit_value, LimitValue::Remaining);
    }

    #[test]
    fn leading_removed_indicator_derives_group_header_from_first_resolved_row() {
        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-maria");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-stacy");
        let enabled = [maria, stacy];

        let mut limits = ProviderLimits::default();
        limits.get_mut(maria).primary.used_percent = Some(20);
        limits.get_mut(stacy).primary.used_percent = Some(60);

        let mut removed = TrayIndicator::new(maria, "codex.session");
        removed.provider_id = "deleted-provider".into();
        let shared = TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini");
        let widget = TaskbarWidget {
            indicators: vec![removed, shared],
            ..TaskbarWidget::for_provider(maria)
        };
        let settings = crate::settings::TaskbarSettings {
            widgets: vec![widget],
            ..Default::default()
        };
        let view = resolve_visible(&settings, &enabled, &limits, appearance(false)).remove(0);

        assert!(view.named_group);
        assert_eq!(view.provider, Some(maria));
        assert!(
            view.icon
                .as_ref()
                .is_some_and(|icon| icon.name == "antigravity" && icon.badge.is_none())
        );
        assert_eq!(view.rows.len(), 1);
        assert_eq!(view.rows[0].value, "120%");
    }

    #[test]
    fn hiding_account_count_omits_fraction_from_taskbar_and_compaction_while_keeping_card_breakdown()
     {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-maria");
        let emilio = ProviderId::new(ProviderKind::Antigravity, "antigravity-emilio");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-stacy");
        let enabled = [codex, maria, emilio, stacy];

        let mut limits = limits(79, 46);
        let now = Utc::now();
        let soon = now + chrono::Duration::minutes(40);
        let later = now + chrono::Duration::minutes(120);
        limits.get_mut(maria).primary = gemini_session(20, later).primary;
        limits.get_mut(emilio).primary = gemini_session(50, later).primary;
        limits.get_mut(stacy).primary = gemini_session(100, soon).primary;

        // 1) Widget-level grouped widget with show_account_count = false.
        let mut grouped = TaskbarWidget {
            account_group: Some((ProviderKind::Antigravity, String::new())),
            show_account_count: false,
            reset: TaskbarResetDisplay::Countdown,
            indicators: vec![TrayIndicator::new(maria, "antigravity.gemini")],
            ..TaskbarWidget::for_provider(maria)
        };
        let settings = crate::settings::TaskbarSettings {
            widgets: vec![grouped.clone()],
            ..Default::default()
        };
        let view = resolve_visible(&settings, &enabled, &limits, appearance(false)).remove(0);
        assert!(!view.show_account_count);
        assert_eq!(
            view.rows[0].accounts,
            Some(AccountCount { free: 2, total: 3 })
        );
        let reset = view.rows[0].reset.as_deref().expect("reset countdown");
        assert!(!reset.contains('/'), "{reset}");
        assert!(view.compacted(1).rows[0].reset.is_none());
        assert!(view.compacted(3).rows[0].reset.is_none());
        assert_eq!(view.card[0].rows[0].segments.len(), 3);
        assert_eq!(view.card[0].rows[0].notes.len(), 3);

        grouped.reset = TaskbarResetDisplay::Off;
        let off_settings = crate::settings::TaskbarSettings {
            widgets: vec![grouped],
            ..Default::default()
        };
        let off_view =
            resolve_visible(&off_settings, &enabled, &limits, appearance(false)).remove(0);
        assert_eq!(off_view.rows[0].reset, None);

        // 2) Mixed widget with per-indicator group and show_account_count = false.
        let mixed = TaskbarWidget {
            show_account_count: false,
            reset: TaskbarResetDisplay::Countdown,
            indicators: vec![
                TrayIndicator::new(codex, "codex.session"),
                TrayIndicator::for_group(ProviderKind::Antigravity, "", "antigravity.gemini"),
            ],
            ..TaskbarWidget::for_provider(codex)
        };
        let mixed_settings = crate::settings::TaskbarSettings {
            widgets: vec![mixed],
            ..Default::default()
        };
        let mixed_view =
            resolve_visible(&mixed_settings, &enabled, &limits, appearance(false)).remove(0);
        let agy_reset = mixed_view.rows[1]
            .reset
            .as_deref()
            .expect("agy reset countdown");
        assert!(!agy_reset.contains('/'), "{agy_reset}");
        assert!(mixed_view.compacted(1).rows[1].reset.is_none());
        assert_eq!(mixed_view.card[1].rows[0].segments.len(), 3);
        assert_eq!(mixed_view.card[1].rows[0].notes.len(), 3);
    }

    #[test]
    fn shared_group_widget_and_hover_card_exclude_five_hour_when_weekly_is_at_or_below_two_percent()
    {
        use crate::{
            providers::registry::ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, quota::limits::AdditionalLimit,
        };

        let maria = ProviderId::new(ProviderKind::Antigravity, "antigravity-gate-maria");
        let emilio = ProviderId::new(ProviderKind::Antigravity, "antigravity-gate-emilio");
        let stacy = ProviderId::new(ProviderKind::Antigravity, "antigravity-gate-stacy");
        let enabled = [maria, emilio, stacy];

        let now = Utc::now();
        let maria_5h_reset = now
            + chrono::Duration::hours(5)
            + chrono::Duration::minutes(1)
            + chrono::Duration::seconds(30);
        let maria_weekly_reset = now
            + chrono::Duration::days(3)
            + chrono::Duration::hours(6)
            + chrono::Duration::minutes(30);
        let emilio_5h_reset = now
            + chrono::Duration::hours(4)
            + chrono::Duration::minutes(53)
            + chrono::Duration::seconds(30);
        let emilio_weekly_reset = now
            + chrono::Duration::days(6)
            + chrono::Duration::hours(18)
            + chrono::Duration::minutes(30);
        let stacy_5h_reset = now + chrono::Duration::minutes(24) + chrono::Duration::seconds(30);
        let stacy_weekly_reset = now
            + chrono::Duration::days(3)
            + chrono::Duration::hours(1)
            + chrono::Duration::minutes(30);

        let mut limits = ProviderLimits::default();
        limits.get_mut(maria).primary = gemini_session(0, maria_5h_reset).primary;
        limits.get_mut(maria).additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(100),
                resets_at: Some(maria_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];
        limits.get_mut(emilio).primary = gemini_session(0, emilio_5h_reset).primary;
        limits.get_mut(emilio).additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(25),
                resets_at: Some(emilio_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];
        limits.get_mut(stacy).primary = gemini_session(68, stacy_5h_reset).primary;
        limits.get_mut(stacy).additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(98),
                resets_at: Some(stacy_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];

        let widget = TaskbarWidget {
            account_group: Some((ProviderKind::Antigravity, String::new())),
            indicators: vec![
                TrayIndicator::new(maria, "antigravity.gemini"),
                TrayIndicator::new(maria, "antigravity.geminiWeekly"),
            ],
            ..TaskbarWidget::for_provider(maria)
        };
        let settings = crate::settings::TaskbarSettings {
            widgets: vec![widget.clone()],
            ..Default::default()
        };
        let view = resolve_visible(&settings, &enabled, &limits, appearance(false)).remove(0);

        assert_eq!(view.rows[0].value, "100%");
        assert_eq!(
            view.rows[0].accounts,
            Some(AccountCount { free: 1, total: 3 })
        );
        assert_eq!(view.rows[1].value, "77%");

        let card_rows = &view.card[0].rows;
        let gemini_5h = card_rows
            .iter()
            .find(|row| row.full_label == "Gemini 5h")
            .expect("Gemini 5h card row");
        assert_eq!(gemini_5h.value, "100%");
        assert_eq!(
            gemini_5h
                .segments
                .iter()
                .map(|segment| segment.0)
                .collect::<Vec<_>>(),
            vec![0.0, 1.0, 0.0]
        );
        assert!(gemini_5h.notes[0].contains("0%"), "{}", gemini_5h.notes[0]);
        assert!(
            gemini_5h.notes[0].contains(&crate::format::format_reset_in(Some(maria_weekly_reset))),
            "{}",
            gemini_5h.notes[0]
        );
        assert!(
            !gemini_5h.notes[0].contains(&crate::format::format_reset_in(Some(maria_5h_reset))),
            "{}",
            gemini_5h.notes[0]
        );

        let gemini_weekly = card_rows
            .iter()
            .find(|row| row.full_label == "Gemini weekly")
            .expect("Gemini weekly card row");
        assert_eq!(gemini_weekly.value, "77%");

        // Remaining -> Used mode sums blocked 5h as 100% used (300 - 100 = 200%).
        let mut used_widget = widget;
        for indicator in &mut used_widget.indicators {
            indicator.limit_value = LimitValue::Used;
        }
        let used_settings = crate::settings::TaskbarSettings {
            widgets: vec![used_widget],
            ..Default::default()
        };
        let used_view =
            resolve_visible(&used_settings, &enabled, &limits, appearance(false)).remove(0);
        assert_eq!(used_view.rows[0].value, "200%");
        let used_5h = used_view.card[0]
            .rows
            .iter()
            .find(|row| row.full_label == "Gemini 5h")
            .expect("Gemini 5h used card row");
        assert_eq!(used_5h.value, "200%");
        assert_eq!(used_5h.segments[0].0, 1.0);
    }

    #[test]
    fn combined_all_accounts_widget_excludes_five_hour_when_weekly_is_zero() {
        use crate::{
            providers::registry::ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, quota::limits::AdditionalLimit,
        };

        let accounts = antigravity_accounts();
        let now = Utc::now();
        let blocked_5h_reset = now + chrono::Duration::hours(5);
        let blocked_weekly_reset = now + chrono::Duration::days(3);
        let healthy_5h_reset = now + chrono::Duration::hours(4);

        let mut blocked = gemini_session(0, blocked_5h_reset);
        blocked.additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(100),
                resets_at: Some(blocked_weekly_reset),
                duration_minutes: Some(10_080),
            },
        }];

        let mut healthy = gemini_session(0, healthy_5h_reset);
        healthy.additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(25),
                resets_at: Some(now + chrono::Duration::days(6)),
                duration_minutes: Some(10_080),
            },
        }];

        let mut third = gemini_session(68, healthy_5h_reset);
        third.additional_limits = vec![AdditionalLimit {
            id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
            title: "Gemini weekly".into(),
            window: LimitWindow {
                used_percent: Some(97),
                resets_at: Some(now + chrono::Duration::days(3)),
                duration_minutes: Some(10_080),
            },
        }];

        let limits = ProviderLimits::from_entries([
            (accounts[0], blocked),
            (accounts[1], healthy),
            (accounts[2], third),
        ]);
        let widget = TaskbarWidget {
            all_accounts: true,
            indicators: vec![TrayIndicator::new(accounts[0], "antigravity.gemini")],
            ..TaskbarWidget::for_provider(accounts[0])
        };
        let view = resolve_for(&widget, Some(&accounts[..3]), &limits, appearance(false));
        let [row] = view.rows.as_slice() else {
            panic!("one combined row");
        };
        // (0 + 100 + 32) / 3 = 44% left, and only 2 of 3 accounts are usable.
        assert_eq!(row.value, "44%");
        assert_eq!(row.accounts, Some(AccountCount { free: 2, total: 3 }));
        assert_eq!(row.resets_at, Some(blocked_weekly_reset));

        // If the third account is spent on 5h before the blocked weekly resets, next reset picks 5h.
        let mut third_spent = limits.clone();
        third_spent.get_mut(accounts[2]).primary.used_percent = Some(100);
        let spent_view = resolve_for(
            &widget,
            Some(&accounts[..3]),
            &third_spent,
            appearance(false),
        );
        assert_eq!(spent_view.rows[0].value, "33%");
        assert_eq!(
            spent_view.rows[0].accounts,
            Some(AccountCount { free: 1, total: 3 })
        );
        assert_eq!(spent_view.rows[0].resets_at, Some(healthy_5h_reset));
    }
}
