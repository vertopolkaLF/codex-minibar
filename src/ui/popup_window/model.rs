//! Framework-free popup card plan.
//!
//! The GPUI renderer draws exactly what this module decides to show, so the
//! visibility rules (bricks, surfaces, instances, OpenRouter accounts)
//! stay unit-testable without a window.

use super::*;

/// Presentation toggles shared by every limit-like card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CardStyle {
    pub(crate) show_used_percentage: bool,
    pub(crate) show_usage_values: bool,
    pub(crate) show_usage_pace: bool,
    pub(crate) compact: bool,
}

/// Inputs for [`provider_cards`]. Interaction state stays in the renderer.
#[derive(Clone, Copy)]
pub(crate) struct CardOptions<'a> {
    pub(crate) popup_visibility: &'a PopupVisibility,
    pub(crate) surface: PopupSurface,
    pub(crate) show_provider_tabs: bool,
    pub(crate) include_usage_stats: bool,
    pub(crate) show_account_name: bool,
    /// Home widgets carry a reorder handle on their first heading.
    pub(crate) drag_handle: bool,
    pub(crate) provider_error: Option<&'a str>,
    /// Retain the card to report an in-flight/finished redemption, including
    /// after its last credit has been spent.
    pub(crate) keep_reset_card: bool,
    /// Status page of the instance's driver, when it has incidents.
    pub(crate) provider_status: Option<&'a crate::providers::status::ProviderStatus>,
    /// Draw Claude's Fable-only window inside the weekly bar instead of as
    /// its own card.
    pub(crate) merge_claude_fable: bool,
    pub(crate) now: DateTime<Utc>,
}

/// Share of Claude's all-models weekly limit that the Fable-only weekly
/// limit amounts to.
pub(crate) const CLAUDE_FABLE_WEEKLY_SHARE: f32 = 0.5;

/// Whether an additional Claude window is the model-scoped Fable limit.
pub(crate) fn is_claude_fable_limit(limit: &crate::quota::limits::AdditionalLimit) -> bool {
    limit.id.to_ascii_lowercase().contains("fable")
}

/// A sub-limit drawn as a second segment inside its parent bar. `share` is
/// the sub-limit's size as a fraction of the parent limit.
#[derive(Clone, Debug)]
pub(crate) struct LimitOverlay<'a> {
    pub(crate) title: String,
    pub(crate) window: &'a LimitWindow,
    pub(crate) share: f32,
}

impl LimitOverlay<'_> {
    /// The sub-limit's own percentage in the selected label mode.
    pub(crate) fn percent(&self, show_used_percentage: bool) -> Option<u8> {
        if show_used_percentage {
            self.window.used_percent
        } else {
            self.window.remaining_percent()
        }
    }

    /// Segment length in parent-bar percent, never longer than the parent
    /// fill: Fable usage also counts toward the all-models limit, and Fable
    /// can never have more left than the weekly limit itself.
    pub(crate) fn progress(&self, parent_progress: f64, show_used_percentage: bool) -> f64 {
        let own = f64::from(self.percent(show_used_percentage).unwrap_or(0));
        (own * f64::from(self.share)).min(parent_progress).max(0.0)
    }

    /// The model name without the provider's ` only` suffix.
    pub(crate) fn short_title(&self) -> &str {
        self.title.strip_suffix(" only").unwrap_or(&self.title)
    }

    /// Short legend such as `Fable only 42%`.
    pub(crate) fn legend(&self, show_used_percentage: bool) -> String {
        let value = self
            .percent(show_used_percentage)
            .map_or_else(|| "–".to_owned(), |value| format!("{value}%"));
        format!("{} {value}", self.title)
    }
}

/// Instance-scoped card identity, so two instances of one driver never share
/// animation state.
fn card_key(provider: ProviderId, metric: &str) -> String {
    format!("{}:{metric}", provider.id())
}

#[derive(Clone, Debug)]
pub(crate) struct HeadingCard {
    pub(crate) provider: ProviderId,
    pub(crate) first: bool,
    /// Draws the driver icon (with the instance badge) before the name.
    pub(crate) show_icon: bool,
    pub(crate) plan: Option<String>,
    pub(crate) account_name: Option<String>,
    pub(crate) balance_microusd: Option<u64>,
    pub(crate) error: Option<String>,
    pub(crate) drag_handle: bool,
    /// Worst incident whose card the user closed: a warning icon beside the
    /// name that reopens the closed cards.
    pub(crate) closed_incident: Option<crate::providers::status::IncidentImpact>,
}

pub(crate) use crate::providers::registry::LimitGroupKind;

#[derive(Clone, Debug)]
pub(crate) struct QuotaHistorySeries<'a> {
    pub(crate) id: &'a str,
    pub(crate) label: String,
    pub(crate) short_label: String,
    pub(crate) series: &'a crate::quota::history::Series,
}

#[derive(Clone, Debug)]
pub(crate) enum Card<'a> {
    Heading(HeadingCard),
    Limit {
        key: String,
        brick_id: String,
        title: String,
        window: &'a LimitWindow,
        usage_amount: Option<&'a UsageAmount>,
        disabled: bool,
        /// Claude's Fable window merged into the weekly bar.
        overlay: Option<LimitOverlay<'a>>,
    },
    Spending {
        key: String,
        brick_id: Option<String>,
        title: String,
        masked_key: Option<&'a str>,
        spending: &'a SpendingSummary,
        has_live_usage: bool,
        expired: bool,
        expires_at: Option<DateTime<Utc>>,
        /// `(account id, key id)` for the remove action of an expired key.
        delete: Option<(String, String)>,
    },
    /// The provider tab's OpenRouter key list for one account. It replaces
    /// the per-key spending cards there.
    OpenRouterKeys {
        provider: ProviderId,
        account: &'a str,
    },
    /// The provider tab's OpenCode Go key list: one row per tracked key with
    /// that key's own quota windows.
    OpenCodeGoKeys {
        provider: ProviderId,
    },
    /// Heading above one tracked key's ordinary lanes, used when the key
    /// list is turned off.
    OpenCodeGoKeyHeading {
        provider: ProviderId,
        key: &'a crate::quota::limits::OpenCodeGoKeySnapshot,
        index: usize,
    },
    AccountHeading {
        id: &'a str,
        name: &'a str,
        balance_microusd: Option<u64>,
    },
    /// Model-family quota group (such as Antigravity's Gemini or Claude + GPT
    /// pools) rendered in a subtle tray that binds the family header to its
    /// quota windows.
    LimitGroup {
        kind: LimitGroupKind,
        title: String,
        cards: Vec<Card<'a>>,
    },
    /// One announced Codex reset with this instance's reception state.
    AnnouncedReset(AnnouncedResetRow<'a>),
    /// Ongoing incidents on the driver's public status page.
    ProviderIncidents(crate::providers::status::ProviderStatus),
    /// A granted dollar balance with a progress bar: Claude's promotional
    /// cloud-session credits (which expire instead of resetting) or a credit
    /// grant such as Cursor's.
    CloudCredits {
        key: String,
        brick_id: String,
        title: &'static str,
        window: std::borrow::Cow<'a, LimitWindow>,
        credits: Option<&'a crate::quota::limits::CloudSessionCredits>,
    },
    BankedResets {
        provider: ProviderId,
        limits: &'a RateLimits,
        expansion_key: String,
    },
    QuotaHistory {
        provider: ProviderId,
        title: String,
        series: Vec<QuotaHistorySeries<'a>>,
    },
    UsageStatistics {
        provider: ProviderId,
        statistics: &'a crate::usage::UsageStatistics,
    },
    /// An OpenRouter account with a management key whose analytics have not
    /// arrived yet.
    UsageLoading,
    Credits {
        title: &'static str,
        value: String,
    },
    /// Cards that must stay glued together (an instance section or an
    /// OpenRouter account with its keys).
    Group {
        cards: Vec<Card<'a>>,
    },
}

impl Card<'_> {
    /// Whether this card is, or a group carries, an OpenRouter key list.
    pub(crate) fn has_key_list(&self) -> bool {
        match self {
            Self::OpenRouterKeys { .. } => true,
            Self::Group { cards } => cards.iter().any(Self::has_key_list),
            _ => false,
        }
    }

    /// Whether this card is, or a group carries, a quota limit window.
    pub(crate) fn has_limits(&self) -> bool {
        match self {
            Self::Limit { .. } => true,
            Self::LimitGroup { cards, .. } | Self::Group { cards } => {
                cards.iter().any(Self::has_limits)
            }
            _ => false,
        }
    }

    /// Brick id this card corresponds to for Home editing, if individually removable.
    pub(crate) fn home_brick_id(&self, provider: ProviderId) -> Option<String> {
        let kind = provider.kind();
        match self {
            Self::Limit { brick_id, .. } | Self::CloudCredits { brick_id, .. } => {
                Some(brick_id.clone())
            }
            Self::Spending { brick_id, .. } => brick_id.clone(),
            Self::OpenCodeGoKeys { .. } => Some(crate::providers::registry::keys_brick_id(kind)),
            Self::BankedResets { .. } => Some(resets_brick_id(kind)),
            Self::QuotaHistory { .. } => Some(crate::providers::registry::history_brick_id(kind)),
            Self::UsageStatistics { .. } | Self::UsageLoading => Some(usage_brick_id(kind)),
            Self::Credits { .. } => Some(credits_brick_id(kind)),
            Self::Heading(_)
            | Self::ProviderIncidents(_)
            | Self::AnnouncedReset(_)
            | Self::AccountHeading { .. }
            | Self::OpenRouterKeys { .. }
            | Self::OpenCodeGoKeyHeading { .. }
            | Self::LimitGroup { .. }
            | Self::Group { .. } => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_usage_statistics(&self) -> bool {
        matches!(self, Self::UsageStatistics { .. })
    }

    #[cfg(test)]
    pub(crate) fn nested(&self) -> &[Card<'_>] {
        match self {
            Self::Group { cards, .. } => cards,
            _ => &[],
        }
    }

    #[cfg(test)]
    pub(crate) fn limit_title(&self) -> Option<&str> {
        match self {
            Self::Limit { title, .. } => Some(title),
            _ => None,
        }
    }
}

/// The heading's account text: a name the user gave the instance replaces
/// the account the provider reports (an email or organization), as it does
/// for every provider; the reported account only names unnamed instances.
pub(crate) fn account_heading(
    instance_name: Option<String>,
    reported: Option<&str>,
) -> Option<String> {
    instance_name.or_else(|| {
        reported
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
    })
}

/// Titles of the monthly, 5-hour and secondary quota windows of a driver.
pub(crate) fn limit_labels(kind: ProviderKind) -> (&'static str, &'static str, &'static str) {
    let titles = crate::providers::registry::descriptor(kind).limit_titles;
    (
        crate::i18n::tr(titles.monthly),
        crate::i18n::tr(titles.five_hour),
        crate::i18n::tr(titles.secondary),
    )
}

pub(crate) fn provider_cards<'a>(
    provider: ProviderId,
    is_first: bool,
    show_icon: bool,
    limits: &'a RateLimits,
    forced_resets: &'a [crate::quota::reset_detection::AnnouncedReset],
    options: &CardOptions<'_>,
) -> Vec<Card<'a>> {
    let kind = provider.kind();
    let (monthly_label, primary_label, secondary_label) = limit_labels(kind);
    let single_openrouter_account =
        kind == ProviderKind::OpenRouter && limits.openrouter_accounts.len() == 1;
    let status = options
        .provider_status
        .filter(|status| status.kind == kind && !status.incidents.is_empty());
    let heading = HeadingCard {
        provider,
        first: is_first,
        show_icon,
        plan: (!single_openrouter_account)
            .then(|| {
                limits
                    .plan_type
                    .as_deref()
                    .filter(|plan| !plan.trim().is_empty())
                    .map(capitalize_plan_name)
            })
            .flatten(),
        account_name: (options.show_account_name && !single_openrouter_account)
            .then(|| {
                account_heading(
                    Some(provider.display_name()).filter(|name| name != kind.display_name()),
                    limits.account_name.as_deref(),
                )
            })
            .flatten(),
        balance_microusd: single_openrouter_account
            .then(|| limits.openrouter_accounts[0].balance_microusd)
            .flatten(),
        error: options.provider_error.map(str::to_owned),
        drag_handle: options.drag_handle,
        closed_incident: status
            .and_then(crate::providers::status::ProviderStatus::worst_collapsed_impact),
    };
    let mut cards = vec![Card::Heading(heading)];
    // An outage explains missing or stale numbers, so it leads the section.
    // Closed incidents stay in the plan so they can fold away and back.
    if let Some(status) = status {
        cards.push(Card::ProviderIncidents(status.clone()));
    }
    let visible = |brick: &str| {
        options.popup_visibility.is_visible_for_instance(
            provider.id(),
            brick,
            options.surface,
            options.show_provider_tabs,
        )
    };
    // Go Teams members have independent limits, so Home and the provider tab
    // both list every tracked key's own windows. A single healthy key already
    // has its ordinary cards, and an error belongs to the key that produced it.
    // The list is its own card: it can be turned off per surface, and stays
    // addressable when every quota lane is hidden.
    let keys_visible = kind == ProviderKind::OpenCodeGo
        && visible(&crate::providers::registry::keys_brick_id(kind));
    let multi_key = limits.opencode_go_keys.len() > 1;
    let key_list = keys_visible
        && (multi_key
            || limits
                .opencode_go_keys
                .iter()
                .any(|key| key.error.is_some()));
    if key_list {
        cards.push(Card::OpenCodeGoKeys { provider });
    }
    // With several keys the rows replace the aggregate lanes on every
    // surface: the aggregate is the most consumed key, which the rows show.
    let key_rows_only = key_list && multi_key;
    // Turning the list off keeps the lanes, but still per key: one aggregate
    // set would hide whose quota is which.
    let key_lanes = kind == ProviderKind::OpenCodeGo && multi_key && !keys_visible;

    if kind == ProviderKind::OpenRouter {
        let spending_visible = visible(&spending_brick_id(kind));
        let usage_visible = options.include_usage_stats && visible(&usage_brick_id(kind));
        // The provider tab lists keys in one administrable list instead of a
        // spending card per tracked key; it stays even with spending hidden.
        let key_list = options.surface == PopupSurface::ProviderTab;
        if spending_visible || usage_visible || key_list {
            if !limits.openrouter_accounts.is_empty() {
                // Each account is its own group so headings and keys can
                // never be shuffled across account boundaries.
                for account in &limits.openrouter_accounts {
                    let mut strip = Vec::new();
                    if !single_openrouter_account {
                        strip.push(Card::AccountHeading {
                            id: &account.id,
                            name: &account.name,
                            balance_microusd: account.balance_microusd,
                        });
                    }
                    if key_list {
                        strip.push(Card::OpenRouterKeys {
                            provider,
                            account: &account.id,
                        });
                    }
                    for (index, api_key) in account
                        .api_keys
                        .iter()
                        .enumerate()
                        .filter(|_| spending_visible && !key_list)
                    {
                        let title = api_key
                            .local_name
                            .as_deref()
                            .or(api_key.label.as_deref())
                            .map(str::trim)
                            .filter(|label| !label.is_empty())
                            .map(str::to_owned)
                            .unwrap_or_else(|| {
                                crate::i18n::format(
                                    "key-39df89",
                                    &[("v0", (index + 1).to_string())],
                                )
                            });
                        let expired = api_key.is_expired(options.now);
                        strip.push(Card::Spending {
                            key: format!("{}-api-{}", account.id, api_key.id),
                            brick_id: Some(spending_brick_id(kind)),
                            title: title.to_uppercase(),
                            masked_key: api_key.masked_key.as_deref(),
                            spending: &api_key.spending,
                            has_live_usage: api_key.has_live_usage,
                            expired,
                            expires_at: api_key.expires_at,
                            delete: expired.then(|| (account.id.clone(), api_key.id.clone())),
                        });
                    }
                    if usage_visible {
                        strip.extend(openrouter_account_usage(provider, limits, &account.id));
                    }
                    cards.push(Card::Group { cards: strip });
                }
            } else if spending_visible && let Some(spending) = limits.spending.as_ref() {
                cards.push(spending_card(
                    card_key(provider, "spending"),
                    Some(spending_brick_id(kind)),
                    spending,
                ));
            }
        }
        return cards;
    }

    // A remote export can still be empty or delayed; keep its card visible
    // so the feature does not look like it vanished.
    let has_usage_statistics = options.include_usage_stats
        && visible(&usage_brick_id(kind))
        && (limits.usage.has_data()
            || crate::providers::registry::descriptor(kind).usage_stats
                == UsageStats::RemoteExport);
    // Claude can fold its Fable-only window into the weekly bar.
    let fable = (kind == ProviderKind::Claude && options.merge_claude_fable)
        .then(|| {
            limits.additional_limits.iter().find(|limit| {
                is_claude_fable_limit(limit) && visible(&additional_limit_brick_id(kind, &limit.id))
            })
        })
        .flatten();
    let mut fable_merged = false;
    let limits_start = cards.len();
    for section in popup_sections(kind, limits, false)
        .into_iter()
        .filter(|_| !key_rows_only && !key_lanes)
    {
        if !matches!(
            section,
            PopupSection::Monthly | PopupSection::FiveHour | PopupSection::Weekly
        ) {
            continue;
        }
        let Some(brick_id) = section_brick_id(kind, section) else {
            continue;
        };
        if !visible(&brick_id) {
            continue;
        }
        let (title, window, usage_amount, disabled) = match section {
            PopupSection::Monthly => (
                monthly_label,
                &limits.secondary,
                limits.secondary_usage_amount.as_ref(),
                false,
            ),
            PopupSection::FiveHour => (
                primary_label,
                &limits.primary,
                limits.primary_usage_amount.as_ref(),
                limits.five_hour_disabled(),
            ),
            _ => (
                secondary_label,
                &limits.secondary,
                limits.secondary_usage_amount.as_ref(),
                false,
            ),
        };
        let overlay = fable
            .filter(|_| section == PopupSection::Weekly)
            .map(|limit| LimitOverlay {
                title: crate::providers::registry::additional_label(limit),
                window: &limit.window,
                share: CLAUDE_FABLE_WEEKLY_SHARE,
            });
        fable_merged |= overlay.is_some();
        cards.push(Card::Limit {
            key: card_key(provider, section.key()),
            brick_id,
            title: title.to_uppercase(),
            window,
            usage_amount,
            disabled,
            overlay,
        });
    }
    // Claude can return extra windows such as Fable or Opus. They belong with
    // the ordinary limit cards, before banked resets, statistics, or credits.
    for limit in limits
        .additional_limits
        .iter()
        .filter(|_| !key_rows_only && !key_lanes)
    {
        let brick_id = additional_limit_brick_id(kind, &limit.id);
        if !visible(&brick_id)
            || (fable_merged && fable.is_some_and(|fable| std::ptr::eq(fable, limit)))
        {
            continue;
        }
        if kind == ProviderKind::Claude
            && limit.id == crate::providers::registry::CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID
        {
            cards.push(Card::CloudCredits {
                key: card_key(provider, &format!("additional-{}", limit.id)),
                brick_id,
                title: crate::i18n::tr("cloud-session-credits"),
                window: std::borrow::Cow::Borrowed(&limit.window),
                credits: limits.cloud_session_credits.as_ref(),
            });
            continue;
        }
        cards.push(Card::Limit {
            key: card_key(provider, &format!("additional-{}", limit.id)),
            brick_id,
            title: crate::providers::registry::additional_label(limit).to_uppercase(),
            window: &limit.window,
            usage_amount: None,
            disabled: false,
            overlay: None,
        });
    }
    group_provider_limits(provider, limits, &mut cards, limits_start);
    // With the key list off, every key keeps its ordinary lanes under its own
    // name instead of one aggregate set for the whole instance.
    if key_lanes {
        for (index, key) in limits.opencode_go_keys.iter().enumerate() {
            cards.push(Card::OpenCodeGoKeyHeading {
                provider,
                key,
                index,
            });
            // A failed key keeps its name and reason; its empty windows are
            // not samples and must not render as quota lanes.
            if key.error.is_some() {
                continue;
            }
            for metric in crate::providers::registry::descriptor(kind).metrics {
                if !visible(metric.id) {
                    continue;
                }
                let window = match metric.source {
                    crate::providers::registry::MetricSource::Primary => Some(&key.rolling),
                    crate::providers::registry::MetricSource::Secondary => Some(&key.weekly),
                    crate::providers::registry::MetricSource::Additional(id)
                        if id == crate::providers::registry::OPENCODE_GO_MONTHLY_LIMIT_ID =>
                    {
                        key.monthly.as_ref()
                    }
                    _ => None,
                };
                // A window the key does not report has no lane to draw, the
                // same rule the taskbar hover card follows.
                let Some(window) = window.filter(|window| !window.is_empty()) else {
                    continue;
                };
                cards.push(Card::Limit {
                    key: card_key(provider, &format!("key-{}-{}", key.id, metric.id)),
                    brick_id: metric.id.to_owned(),
                    title: metric.localized_label().to_uppercase(),
                    window,
                    usage_amount: None,
                    disabled: false,
                    overlay: None,
                });
            }
        }
    }
    // A Claude instance backed by an Admin API key reports organization
    // spend instead of subscription windows.
    if kind == ProviderKind::Claude
        && let Some(spending) = limits.spending.as_ref()
    {
        cards.push(spending_card(
            card_key(provider, "spending"),
            None,
            spending,
        ));
    }
    if kind == ProviderKind::Codex {
        cards.extend(
            visible_announced_resets(forced_resets, provider, options.now)
                .into_iter()
                .map(Card::AnnouncedReset),
        );
    }
    if visible(&resets_brick_id(kind))
        && (limits.available_reset_count() > 0 || options.keep_reset_card)
    {
        // Use instance identity rather than a mutable, potentially shared name.
        cards.push(Card::BankedResets {
            provider,
            limits,
            expansion_key: format!(
                "{}-{:?}",
                card_key(provider, "banked-resets"),
                options.surface,
            ),
        });
    }
    if crate::quota::history::supported(kind)
        // Home is opt-in even when only one provider is enabled and
        // the popup normally merges both surfaces.
        && options.popup_visibility.is_visible_for_instance(
            provider.id(), &crate::providers::registry::history_brick_id(kind), options.surface, true,
        )
    {
        let entries = quota_history_series(kind, limits);
        if !entries.is_empty() {
            cards.push(Card::QuotaHistory {
                provider,
                title: crate::i18n::tr("quota-history").to_owned(),
                series: entries,
            });
        }
    }
    if has_usage_statistics {
        cards.push(Card::UsageStatistics {
            provider,
            statistics: &limits.usage,
        });
    }
    if visible(&credits_brick_id(kind))
        && let Some(value) = credits_display_value(kind, limits)
    {
        // A granted dollar balance reuses Claude's credits card. Claude's own
        // cloud credits already rendered above as an additional window.
        match limits.cloud_session_credits.as_ref() {
            Some(credits) if kind != ProviderKind::Claude => cards.push(Card::CloudCredits {
                key: card_key(provider, "credits"),
                brick_id: credits_brick_id(kind),
                title: crate::i18n::tr("credits-338f52"),
                window: std::borrow::Cow::Owned(LimitWindow {
                    used_percent: Some(credits.used_percent()),
                    ..LimitWindow::default()
                }),
                credits: Some(credits),
            }),
            _ => cards.push(Card::Credits {
                title: if kind == ProviderKind::Freebuff {
                    crate::providers::registry::credits_label(kind)
                } else {
                    crate::i18n::tr("credits-338f52")
                },
                value,
            }),
        }
    }
    cards
}

fn key_matches_source(
    provider: ProviderId,
    key: &str,
    source: crate::providers::registry::MetricSource,
) -> bool {
    use crate::providers::registry::MetricSource;
    match source {
        MetricSource::Primary => key == card_key(provider, PopupSection::FiveHour.key()),
        MetricSource::Secondary => {
            key == card_key(provider, PopupSection::Weekly.key())
                || key == card_key(provider, PopupSection::Monthly.key())
        }
        MetricSource::Additional(id) => key == card_key(provider, &format!("additional-{id}")),
    }
}

/// Providers whose quota lanes belong to distinct model families (such as
/// Antigravity's Gemini and Claude + GPT pools) regroup the limit cards built
/// from `start` under family headings so every card keeps a short cadence title.
/// Card keys stay the same, so progress animations survive the regrouping.
fn group_provider_limits<'a>(
    provider: ProviderId,
    limits: &RateLimits,
    cards: &mut Vec<Card<'a>>,
    start: usize,
) {
    let groups = crate::providers::registry::limit_groups(provider.kind());
    if !groups.iter().any(|group| group.family.is_some()) {
        return;
    }
    const SESSION: usize = 0;
    const WEEKLY: usize = 1;
    let slot_of = |key: &str| {
        groups.iter().enumerate().find_map(|(index, group)| {
            group.family?;
            if group
                .session
                .is_some_and(|source| key_matches_source(provider, key, source))
            {
                Some((index, SESSION))
            } else if group
                .weekly
                .is_some_and(|source| key_matches_source(provider, key, source))
            {
                Some((index, WEEKLY))
            } else {
                None
            }
        })
    };
    let titles = [
        crate::i18n::tr("msg-5h-session").to_uppercase(),
        crate::i18n::tr("weekly").to_uppercase(),
    ];
    let mut grouped: Vec<[Option<Card<'a>>; 2]> = vec![Default::default(); groups.len()];
    let mut rest = Vec::new();
    for card in cards.drain(start..) {
        let slot = match &card {
            Card::Limit { key, .. } => slot_of(key),
            _ => None,
        };
        match (card, slot) {
            (
                Card::Limit {
                    key,
                    brick_id,
                    window,
                    usage_amount,
                    disabled,
                    overlay,
                    ..
                },
                Some((family_index, cadence)),
            ) => {
                grouped[family_index][cadence] = Some(Card::Limit {
                    key,
                    brick_id,
                    title: titles[cadence].clone(),
                    window,
                    usage_amount,
                    disabled,
                    overlay,
                });
            }
            (other, _) => rest.push(other),
        }
    }
    for (descriptor, group) in groups.iter().zip(grouped) {
        let Some(kind) = descriptor.family else {
            continue;
        };
        let group_cards = group.into_iter().flatten().collect::<Vec<_>>();
        if group_cards.is_empty() {
            continue;
        }
        cards.push(Card::LimitGroup {
            kind,
            title: descriptor.title(limits).unwrap_or_default().to_owned(),
            cards: group_cards,
        });
    }
    cards.extend(rest);
}

fn spending_card(key: String, brick_id: Option<String>, spending: &SpendingSummary) -> Card<'_> {
    Card::Spending {
        key,
        brick_id,
        title: "SPENDING".into(),
        masked_key: None,
        spending,
        has_live_usage: true,
        expired: false,
        expires_at: None,
        delete: None,
    }
}

fn openrouter_account_usage<'a>(
    provider: ProviderId,
    limits: &'a RateLimits,
    account: &str,
) -> Option<Card<'a>> {
    let statistics = limits.usage.accounts.get(account);
    if let Some(statistics) = statistics.filter(|s| !s.daily.is_empty()) {
        return Some(Card::UsageStatistics {
            provider,
            statistics,
        });
    }
    // Account-level analytics errors are promoted to the provider error bar
    // by the background bridge; do not render a second error surface here.
    if statistics.and_then(|s| s.error.as_deref()).is_some() {
        return None;
    }
    crate::providers::openrouter::management_key_is_configured(account)
        .then_some(Card::UsageLoading)
}

/// How long a detected reset keeps its "Received" row.
const RECEIVED_RESET_VISIBLE: ChronoDuration = ChronoDuration::minutes(30);
/// How long a reset that never arrived stays visible after its deadline.
const MISSED_RESET_VISIBLE: ChronoDuration = ChronoDuration::hours(48);
const MAX_ANNOUNCED_RESET_ROWS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnnouncedResetPhase {
    /// The landing time (or deadline) is still ahead.
    Upcoming,
    /// The deadline passed and the account has not shown the reset yet.
    Missed,
    /// Detected on this account at the given time.
    Received(DateTime<Utc>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AnnouncedResetRow<'a> {
    pub provider: ProviderId,
    pub reset: &'a crate::quota::reset_detection::AnnouncedReset,
    pub phase: AnnouncedResetPhase,
}

/// Rows for one Codex instance. A missed forced reset is hidden once a later
/// forced reset reached the account, because the later one restored the
/// same limits.
pub(crate) fn visible_announced_resets(
    resets: &[crate::quota::reset_detection::AnnouncedReset],
    provider: ProviderId,
    now: DateTime<Utc>,
) -> Vec<AnnouncedResetRow<'_>> {
    use crate::quota::reset_detection::ResetKind;
    let instance = provider.id();
    let superseded = |reset: &crate::quota::reset_detection::AnnouncedReset| {
        reset.kind == ResetKind::Forced
            && resets.iter().any(|later| {
                later.kind == ResetKind::Forced
                    && later.reset_at > reset.reset_at
                    && later.received.contains_key(instance)
            })
    };
    resets
        .iter()
        .filter_map(|reset| {
            let phase = if let Some(at) = reset.received.get(instance) {
                (now - *at <= RECEIVED_RESET_VISIBLE)
                    .then_some(AnnouncedResetPhase::Received(*at))?
            } else if reset.reset_at > now {
                AnnouncedResetPhase::Upcoming
            } else if now - reset.reset_at <= MISSED_RESET_VISIBLE && !superseded(reset) {
                AnnouncedResetPhase::Missed
            } else {
                return None;
            };
            Some(AnnouncedResetRow {
                provider,
                reset,
                phase,
            })
        })
        .take(MAX_ANNOUNCED_RESET_ROWS)
        .collect()
}

/// `(label, progress, available)` for a cloud-credit balance. Expired or
/// locked credits show no progress; dollars are never estimated from the
/// rounded utilization.
pub(crate) fn cloud_session_credits_presentation(
    window: &LimitWindow,
    credits: Option<&crate::quota::limits::CloudSessionCredits>,
    show_used: bool,
    now: DateTime<Utc>,
) -> (String, f64, bool) {
    if window.resets_at.is_some_and(|at| at <= now) {
        return (crate::i18n::tr("expired").into(), 0.0, false);
    }
    if credits.is_some_and(|credits| credits.locked) {
        return (crate::i18n::tr("unavailable").into(), 0.0, false);
    }
    let (percentage, progress, _, _) = limit_card_presentation(window, show_used, false);
    let label = credits.map_or(percentage, |credits| {
        let amount = if show_used {
            credits.used_dollars
        } else {
            credits.remaining_dollars
        };
        crate::i18n::format(
            if show_used {
                "cloud-amount-used"
            } else {
                "cloud-amount-left"
            },
            &[
                ("amount", format_usd(amount)),
                ("limit", format_usd(credits.limit_dollars)),
            ],
        )
    });
    (label, progress, true)
}

/// Resolve the label/progress pair while keeping compactness tied to the
/// actual quota state rather than the selected label mode.
///
/// An exhausted limit is therefore compact in both modes: `100% used` and
/// `0% left` describe the same underlying state.
pub(crate) fn limit_card_presentation(
    window: &LimitWindow,
    show_used_percentage: bool,
    disabled: bool,
) -> (String, f64, bool, bool) {
    if disabled {
        return (crate::i18n::tr("disabled").into(), 100.0, false, false);
    }
    let remaining = window.remaining_percent();
    let percentage = if show_used_percentage {
        window.used_percent
    } else {
        remaining
    };
    let label = percentage
        .map(|value| {
            crate::i18n::format(
                if show_used_percentage {
                    "quota-percent-used"
                } else {
                    "quota-percent-left"
                },
                &[("value", value.to_string())],
            )
        })
        .unwrap_or_else(|| crate::i18n::tr("unavailable").into());
    (
        label,
        f64::from(percentage.unwrap_or(0)),
        true,
        remaining == Some(0),
    )
}

pub(crate) fn usage_amount_label(
    usage_amount: Option<&UsageAmount>,
    enabled: bool,
) -> Option<String> {
    let usage_amount = usage_amount?;
    if !enabled
        || !usage_amount.used.is_finite()
        || usage_amount.used < 0.0
        || !usage_amount.limit.is_finite()
        || usage_amount.limit <= 0.0
    {
        return None;
    }
    Some(format!(
        "({}/{})",
        format_usage_amount(usage_amount.used),
        format_usage_amount(usage_amount.limit),
    ))
}

pub(super) fn format_usage_amount(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    format!("{value:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

/// Interior ticks that divide a quota window into equal buckets.
///
/// 5-hour bars get hour marks 1–4, weekly bars get day marks 1–6, and
/// monthly bars get three quarter marks (skipping 0% and 100%).
pub(crate) fn interval_tick_count(window: &LimitWindow) -> u32 {
    match window.duration_minutes {
        Some(minutes) if minutes <= 12 * 60 => 4,
        Some(minutes) if minutes <= 8 * 24 * 60 => 6,
        Some(_) => 3,
        None => 0,
    }
}

pub(crate) fn quota_history_series<'a>(
    kind: ProviderKind,
    limits: &'a RateLimits,
) -> Vec<QuotaHistorySeries<'a>> {
    use crate::providers::registry::{
        ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
        COMMAND_CODE_MONTHLY_LIMIT_ID,
    };
    use crate::quota::history::{
        ADDITIONAL_SERIES_PREFIX, ANTIGRAVITY_GEMINI_SESSION_SERIES_ID,
        ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID, SESSION_SERIES_ID, Series, WEEKLY_SERIES_ID,
        additional_series_id, is_trackable_additional, opencode_go_key_monthly_id,
        opencode_go_key_session_id,
    };

    let find = |id: &str| {
        limits
            .quota_history
            .iter()
            .find(|series| series.id == id && !series.cycles.is_empty())
    };
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_named = |series: &'a Series, label: String, short_label: String| {
        if seen.insert(series.id.as_str()) {
            entries.push(QuotaHistorySeries {
                id: series.id.as_str(),
                label,
                short_label,
                series,
            });
        }
    };

    match kind {
        ProviderKind::Antigravity => {
            for (id, key) in [
                (ANTIGRAVITY_GEMINI_SESSION_SERIES_ID, "gemini-5h"),
                (ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, "gemini-weekly"),
                (ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID, "claude-gpt-5h"),
                (ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID, "claude-gpt-weekly"),
            ] {
                if let Some(series) = find(id) {
                    let label = crate::i18n::tr(key).to_owned();
                    push_named(series, label.clone(), label);
                }
            }
        }
        ProviderKind::OpenCodeGo if !limits.opencode_go_keys.is_empty() => {
            let multi = limits.opencode_go_keys.len() > 1;
            for (index, key) in limits.opencode_go_keys.iter().enumerate() {
                let key_name = key.local_name.clone().unwrap_or_else(|| {
                    crate::i18n::format("key-39df89", &[("v0", (index + 1).to_string())])
                });
                let session_id = opencode_go_key_session_id(&key.id);
                let monthly_id = opencode_go_key_monthly_id(&key.id);
                for (series_id, long_key, short_key) in [
                    (session_id.as_str(), "msg-5h-session", "short-5h"),
                    (key.id.as_str(), "weekly", "short-7d"),
                    (monthly_id.as_str(), "monthly", "monthly"),
                ] {
                    if let Some(series) = find(series_id) {
                        let long = crate::i18n::tr(long_key);
                        let short = crate::i18n::tr(short_key);
                        let (label, short_label) = if multi {
                            (
                                format!("{key_name} · {long}"),
                                format!("{key_name} · {short}"),
                            )
                        } else {
                            (long.to_owned(), short.to_owned())
                        };
                        push_named(series, label, short_label);
                    }
                }
            }
        }
        _ => {
            if let Some(series) = find(SESSION_SERIES_ID) {
                push_named(
                    series,
                    crate::i18n::tr("msg-5h-session").to_owned(),
                    crate::i18n::tr("short-5h").to_owned(),
                );
            }
            if let Some(series) = find(WEEKLY_SERIES_ID) {
                push_named(
                    series,
                    crate::i18n::tr("weekly").to_owned(),
                    crate::i18n::tr("short-7d").to_owned(),
                );
            }
        }
    }

    let resolve_additional_label = |limit_id: &str, series: &Series| -> String {
        if let Some(limit) = limits
            .additional_limits
            .iter()
            .find(|limit| limit.id == limit_id)
        {
            return crate::providers::registry::additional_label(limit);
        }
        if kind == ProviderKind::Codex
            && limit_id.eq_ignore_ascii_case(crate::quota::limits::GPT_RESERVE_LIMIT_ID)
        {
            return crate::i18n::tr("luna-reserve").to_owned();
        }
        if limit_id == COMMAND_CODE_MONTHLY_LIMIT_ID {
            return crate::i18n::tr("monthly").to_owned();
        }
        series
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| limit_id.replace(['-', '_'], " "))
    };

    for limit in &limits.additional_limits {
        if kind == ProviderKind::Antigravity
            && (limit.id == ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID
                || limit.id == ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID)
        {
            continue;
        }
        if !is_trackable_additional(kind, &limit.id) {
            continue;
        }
        let series_id = additional_series_id(&limit.id);
        if let Some(series) = find(&series_id) {
            let label = resolve_additional_label(&limit.id, series);
            push_named(series, label.clone(), label);
        }
    }
    for series in &limits.quota_history {
        if series.cycles.is_empty() {
            continue;
        }
        let Some(limit_id) = series.id.strip_prefix(ADDITIONAL_SERIES_PREFIX) else {
            continue;
        };
        if !is_trackable_additional(kind, limit_id) {
            continue;
        }
        let label = resolve_additional_label(limit_id, series);
        push_named(series, label.clone(), label);
    }

    entries
}

pub(crate) fn latest_sampled_at(limits: &ProviderLimits) -> DateTime<Utc> {
    limits
        .iter()
        .map(|(_, limits)| limits.sampled_at)
        .max()
        .unwrap_or_default()
}

fn push_limits_layout_key(
    key: &mut String,
    snapshot: &RateLimits,
    show_used_percentage: bool,
    show_usage_pace: bool,
) {
    key.push(if snapshot.five_hour_disabled() {
        '0'
    } else {
        '1'
    });
    key.push(if snapshot.spending.is_some() {
        's'
    } else {
        '-'
    });
    match snapshot
        .quota_history
        .iter()
        .filter(|series| !series.cycles.is_empty())
        .count()
    {
        0 => key.push('-'),
        1 => key.push('q'),
        2 => key.push('Q'),
        _ => key.push('M'),
    }
    key.push(if snapshot.usage.has_data() { 'u' } else { '-' });
    key.push(if snapshot.is_free_plan() { 'f' } else { 'p' });
    let windows: Vec<&LimitWindow> = if snapshot.is_free_plan() {
        vec![&snapshot.secondary]
    } else {
        vec![&snapshot.primary, &snapshot.secondary]
    };
    for window in windows.into_iter().filter(|window| !window.is_empty()) {
        key.push(pace_label_layout_key(
            window,
            show_used_percentage,
            show_usage_pace,
        ));
    }
    for limit in &snapshot.additional_limits {
        key.push('|');
        key.push_str(&limit.id);
        key.push(pace_label_layout_key(
            &limit.window,
            show_used_percentage,
            show_usage_pace,
        ));
    }
}

/// Only the structural part of the pace state: whether a pace label shows.
fn pace_label_layout_key(
    window: &LimitWindow,
    show_used_percentage: bool,
    show_usage_pace: bool,
) -> char {
    let (_, _, _, compact) = limit_card_presentation(window, show_used_percentage, false);
    if show_usage_pace && !compact && window.pace_tip(show_used_percentage, Utc::now()).is_some() {
        'p'
    } else {
        '-'
    }
}

/// Structural layout key of one instance's cards. A switcher change whose
/// key differs fades the page in instead of letting cards jump.
pub(crate) fn instance_layout_key(
    limits: &RateLimits,
    has_error: bool,
    show_used_percentage: bool,
    show_usage_pace: bool,
) -> String {
    let mut key = String::new();
    key.push(if has_error { '!' } else { ';' });
    // An expiring login adds a warning bar above the cards.
    let expiring = limits
        .login_expires_at
        .is_some_and(|at| at - Utc::now() <= chrono::Duration::days(3));
    key.push(if expiring { '~' } else { '.' });
    push_limits_layout_key(&mut key, limits, show_used_percentage, show_usage_pace);
    key
}

/// Provider tabs for the current settings.
pub(crate) fn provider_tabs(ui: &UiState) -> Vec<PopupView> {
    provider_tab_views(&ui.settings.instances, ui.settings.popup_tab_mode)
}

/// Provider tabs are shown only when there is more than one to choose from.
pub(crate) fn show_provider_tabs_for_settings(settings: &Settings) -> bool {
    let tabs = provider_tab_views(&settings.instances, settings.popup_tab_mode);
    tabs.len() > 1 || matches!(tabs.first(), Some(PopupView::Accounts(_)))
}

/// Provider tabs are shown only when there is more than one to choose from.
pub(crate) fn show_provider_tabs(ui: &UiState) -> bool {
    show_provider_tabs_for_settings(&ui.settings)
}

/// The instance a grouped switcher shows: the persisted choice while it is
/// still enabled, otherwise the driver's first enabled instance.
pub(crate) fn selected_group_member(ui: &UiState, driver: ProviderKind) -> Option<ProviderId> {
    let members = ui.enabled_instances_of(driver);
    ui.settings
        .grouped_tab_selection
        .get(driver.id())
        .and_then(|id| members.iter().copied().find(|member| member.id() == id))
        .or_else(|| members.first().copied())
}

/// The tab that shows `provider`, if any.
pub(crate) fn tab_for_provider(ui: &UiState, provider: ProviderId) -> Option<PopupView> {
    let tabs = provider_tabs(ui);
    if tabs.contains(&PopupView::Provider(provider)) {
        return Some(PopupView::Provider(provider));
    }
    tabs.into_iter().find(|tab| {
        super::navigation::tab_members(&ui.settings.instances, *tab).contains(&provider)
    })
}

/// Instances counted in the Usage tab and combined total spend.
pub(crate) fn spend_providers(ui: &UiState) -> Vec<ProviderId> {
    ui.settings
        .enabled_providers()
        .into_iter()
        .filter(|provider| {
            ui.usage_overview_included(*provider)
                && crate::providers::registry::descriptor(provider.kind()).include_in_total_spend
        })
        .collect()
}

pub(crate) fn show_total_spend(ui: &UiState) -> bool {
    ui.settings.usage_stats_enabled
        && ui.settings.show_total_spend_on_all_tab
        && spend_providers(ui).len() > 1
}

pub(crate) fn any_provider_enabled(ui: &UiState) -> bool {
    ui.settings
        .instances
        .iter()
        .any(|instance| instance.enabled)
}

pub(crate) fn home_widget_label(ui: &UiState, widget: &HomeWidgetId) -> String {
    if widget.is_total_spend() {
        return crate::i18n::tr("home-usage-title").into();
    }
    if let Some((driver, group_name)) = widget.parse_group() {
        return match group_name {
            Some(name) => format!("{} · {name}", driver.display_name()),
            None => driver.display_name().to_owned(),
        };
    }
    ui.settings
        .instances
        .iter()
        .find(|instance| instance.id == widget.id())
        .map(|instance| instance.provider_id().qualified_name())
        .unwrap_or_else(|| widget.id().to_owned())
}

fn widget_driver(settings: &Settings, widget: &HomeWidgetId) -> Option<ProviderKind> {
    if let Some((driver, _)) = widget.parse_group() {
        return Some(driver);
    }
    settings
        .instances
        .iter()
        .find(|instance| instance.id == widget.id())
        .map(|instance| instance.driver)
}

/// Whether `instance` currently belongs to a group with 2+ enabled accounts.
pub(crate) fn in_multi_account_group(
    instances: &[ProviderInstance],
    instance: &ProviderInstance,
) -> bool {
    let group = instance.group_kind();
    if matches!(
        group,
        crate::providers::instances::AccountGroupKind::Standalone
    ) {
        return false;
    }
    instances
        .iter()
        .filter(|other| {
            other.enabled && other.driver == instance.driver && other.group_kind() == group
        })
        .nth(1)
        .is_some()
}

/// Every Home block in its saved position, including hidden ones so they
/// keep their slot. New instances join after their driver's last block.
pub(crate) fn home_widget_order_for_settings(settings: &Settings) -> Vec<HomeWidgetId> {
    let mut available = vec![HomeWidgetId::total_spend()];
    for instance in &settings.instances {
        if instance.enabled && in_multi_account_group(&settings.instances, instance) {
            let group_widget = HomeWidgetId::group(instance.driver, instance.group_name());
            if !available.contains(&group_widget) {
                available.push(group_widget);
            }
        }
        available.push(HomeWidgetId::provider(instance.provider_id()));
    }
    if settings.popup_home_order.is_empty() {
        return available;
    }
    let mut order = Vec::new();
    for widget in &settings.popup_home_order {
        if available.contains(widget) && !order.contains(widget) {
            order.push(widget.clone());
        }
    }
    for widget in available {
        if !order.contains(&widget) {
            let driver = widget_driver(settings, &widget);
            let insert = order
                .iter()
                .rposition(|item| driver.is_some() && widget_driver(settings, item) == driver)
                .map_or(order.len(), |index| index + 1);
            order.insert(insert, widget);
        }
    }
    order
}

/// Every Home block in its saved position, including hidden ones so they
/// keep their slot. New instances join after their driver's last block.
pub(crate) fn home_widget_order(ui: &UiState) -> Vec<HomeWidgetId> {
    home_widget_order_for_settings(&ui.settings)
}

/// The anchor instance of a Home group overview block, when the group has 2+
/// enabled accounts and its combined overview is enabled on Home.
pub(crate) fn home_widget_group_anchor_for_settings(
    settings: &Settings,
    widget: &HomeWidgetId,
) -> Option<ProviderId> {
    let (driver, group_name) = widget.parse_group()?;
    if !settings.shows_group_on_home(driver, group_name) {
        return None;
    }
    if !settings.popup_visibility.group_visible_on_home(
        widget.id(),
        driver,
        settings.usage_stats_enabled,
    ) {
        return None;
    }
    let mut members = settings.instances.iter().filter(|instance| {
        instance.enabled
            && instance.driver == driver
            && match group_name {
                Some(name) => instance.group_name() == Some(name),
                None => !instance.is_standalone() && instance.group_name().is_none(),
            }
    });
    let first = members.next()?;
    members.next()?;
    Some(first.provider_id())
}

/// The anchor instance of a Home group overview block, when the group has 2+
/// enabled accounts and its combined overview is enabled on Home.
pub(crate) fn home_widget_group_anchor(ui: &UiState, widget: &HomeWidgetId) -> Option<ProviderId> {
    home_widget_group_anchor_for_settings(&ui.settings, widget)
}

/// The instance behind an individual Home block, when it is shown on Home.
pub(crate) fn home_widget_provider_for_settings(
    settings: &Settings,
    widget: &HomeWidgetId,
) -> Option<ProviderId> {
    let instance = settings
        .instances
        .iter()
        .find(|instance| instance.id == widget.id())?;
    let shown = if in_multi_account_group(&settings.instances, instance) {
        instance.show_individually_on_home
    } else {
        instance.show_on_home
    };
    (instance.enabled
        && shown
        && settings
            .popup_visibility
            .instance_visible_on_home(&instance.id, instance.driver))
    .then(|| instance.provider_id())
}

/// The instance behind an individual Home block, when it is shown on Home.
pub(crate) fn home_widget_provider(ui: &UiState, widget: &HomeWidgetId) -> Option<ProviderId> {
    home_widget_provider_for_settings(&ui.settings, widget)
}

pub(crate) fn visible_home_widgets_for_settings(
    settings: &Settings,
    show_spend: bool,
) -> Vec<HomeWidgetId> {
    home_widget_order_for_settings(settings)
        .into_iter()
        .filter(|widget| {
            if widget.is_total_spend() {
                show_spend
            } else if widget.parse_group().is_some() {
                home_widget_group_anchor_for_settings(settings, widget).is_some()
            } else {
                home_widget_provider_for_settings(settings, widget).is_some()
            }
        })
        .collect()
}

pub(crate) fn visible_home_widgets(ui: &UiState, show_spend: bool) -> Vec<HomeWidgetId> {
    visible_home_widgets_for_settings(&ui.settings, show_spend)
}

pub(crate) fn home_widget_right_column_for_settings(
    settings: &Settings,
    show_spend: bool,
) -> Vec<HomeWidgetId> {
    if let Some(right) = &settings.popup_home_right_column {
        return right.clone();
    }
    visible_home_widgets_for_settings(settings, show_spend)
        .into_iter()
        .skip(1)
        .step_by(2)
        .collect()
}

pub(crate) fn home_widget_right_column(ui: &UiState, show_spend: bool) -> Vec<HomeWidgetId> {
    home_widget_right_column_for_settings(&ui.settings, show_spend)
}

pub(crate) fn home_widget_drop_layout(
    ui: &UiState,
    active: &HomeWidgetId,
    over: &HomeWidgetId,
    column: Option<usize>,
    show_spend: bool,
) -> Option<(Vec<HomeWidgetId>, Vec<HomeWidgetId>)> {
    if column.is_some_and(|column| column > 1) {
        return None;
    }
    let visible = visible_home_widgets(ui, show_spend);
    let from = visible.iter().position(|w| w == active)?;
    let to = visible.iter().position(|w| w == over)?;
    let mut moved = visible.clone();
    let item = moved.remove(from);
    moved.insert(to, item);
    let mut sequence = moved.into_iter();
    let order = home_widget_order(ui)
        .into_iter()
        .map(|w| {
            if visible.contains(&w) {
                sequence.next().expect("visible slot")
            } else {
                w
            }
        })
        .collect::<Vec<_>>();
    let mut right = home_widget_right_column(ui, show_spend);
    let old_right = right.clone();
    if let Some(column) = column
        && right.contains(active) != (column == 1)
    {
        right.retain(|w| w != active);
        if column == 1 {
            right.push(active.clone());
        }
    }
    (order != home_widget_order(ui) || right != old_right).then_some((order, right))
}

/// What an account's bar says about its login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoginNotice {
    /// The login is gone; only a new sign-in brings the account back.
    SignInNeeded,
    /// The login stops renewing within Claude Code's three-day warning.
    Expiring { days_left: i64 },
}

/// The login notice for one account, if any. `error` is the account's
/// current popup error; only accounts Minibar can sign in get a notice.
pub(crate) fn login_notice(
    instance: &ProviderInstance,
    error: Option<&str>,
    limits: &RateLimits,
    now: DateTime<Utc>,
) -> Option<LoginNotice> {
    let can_sign_in = crate::providers::instances::Capabilities::reason(
        instance,
        crate::providers::instances::Capability::SignIn,
    )
    .is_none();
    // The default Claude account can read the desktop app's own session,
    // which the app keeps signed in; no sign-in is offered for it for now.
    let app_account = instance.driver == ProviderKind::Claude && instance.config_folder().is_none();
    if !can_sign_in || app_account {
        return None;
    }
    if let Some(error) = error {
        return error_needs_sign_in(error).then_some(LoginNotice::SignInNeeded);
    }
    let left = limits.login_expires_at? - now;
    let window = chrono::Duration::days(3);
    if left <= chrono::Duration::zero() || left > window {
        return None;
    }
    let day = chrono::Duration::days(1).num_milliseconds();
    let days_left = (left.num_milliseconds() + day - 1) / day;
    Some(LoginNotice::Expiring { days_left })
}

/// Login failures all end by asking for a new sign-in; every other error
/// (network, rate limits, server faults) does not.
pub(crate) fn error_needs_sign_in(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("sign in") || error.contains("sign-in")
}
