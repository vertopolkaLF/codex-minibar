//! Home widget catalog model and backward-compatible Settings mutations.

use std::collections::{BTreeMap, HashSet};

use chrono::Utc;

use super::{
    model::{self, Card, CardOptions},
    state::UiState,
};
use crate::{
    providers::{
        instances::{Capabilities, ProviderId},
        registry::{
            ProviderKind, descriptor, discovered_additional_brick_labels, history_brick_id,
            settings_brick_ids, settings_brick_label, usage_brick_id,
        },
    },
    quota::limits::{ProviderLimits, RateLimits},
    settings::{HomeWidgetId, PopupSurface, Settings},
};

/// A single addable/draggable item in the Home widget gallery.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HomeCatalogItem {
    TotalSpend,
    GroupOverview {
        driver: ProviderKind,
        group_name: Option<String>,
    },
    Brick {
        provider: ProviderId,
        brick_id: String,
    },
}

impl HomeCatalogItem {
    /// Home section widget identifier this catalog item lives inside.
    pub(crate) fn home_widget_id(&self) -> HomeWidgetId {
        match self {
            Self::TotalSpend => HomeWidgetId::total_spend(),
            Self::GroupOverview { driver, group_name } => {
                HomeWidgetId::group(*driver, group_name.as_deref())
            }
            Self::Brick { provider, .. } => HomeWidgetId::provider(*provider),
        }
    }
}

/// One brick/widget entry inside a gallery row.
#[derive(Clone, Debug)]
pub(crate) struct HomeCatalogEntry {
    pub(crate) item: HomeCatalogItem,
    pub(crate) label: String,
    pub(crate) added: bool,
}

/// Header category of a gallery row.
#[derive(Clone, Debug)]
pub(crate) enum HomeCatalogRowKind {
    Overview,
    Group {
        driver: ProviderKind,
        group_name: Option<String>,
        title: String,
    },
    Provider {
        provider: ProviderId,
        title: String,
        subtitle: Option<String>,
    },
}

/// A horizontal gallery shelf representing Overview, a group, or one provider instance.
#[derive(Clone, Debug)]
pub(crate) struct HomeCatalogRow {
    pub(crate) kind: HomeCatalogRowKind,
    pub(crate) entries: Vec<HomeCatalogEntry>,
}

/// Whether `card` renders actual Home widget content rather than structural chrome.
pub(crate) fn card_is_home_body(card: &Card<'_>) -> bool {
    match card {
        Card::Heading(_) | Card::ProviderIncidents(_) | Card::AccountHeading { .. } => false,
        Card::LimitGroup { cards, .. } | Card::Group { cards } => {
            cards.iter().any(card_is_home_body)
        }
        Card::Limit { .. }
        | Card::Spending { .. }
        | Card::OpenRouterKeys { .. }
        | Card::OpenCodeGoKeys { .. }
        | Card::OpenCodeGoKeyHeading { .. }
        | Card::AnnouncedReset(_)
        | Card::CloudCredits { .. }
        | Card::BankedResets { .. }
        | Card::QuotaHistory { .. }
        | Card::UsageStatistics { .. }
        | Card::UsageLoading
        | Card::Credits { .. } => true,
    }
}

/// Brick ids offered on Home for `provider`, including runtime-discovered windows.
pub(crate) fn home_gallery_brick_ids(
    provider: ProviderKind,
    limits: Option<&RateLimits>,
) -> Vec<String> {
    let extra_ids = limits
        .map(|snapshot| {
            discovered_additional_brick_labels(provider, snapshot)
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut ids = settings_brick_ids(provider, extra_ids);
    if provider == ProviderKind::OpenRouter {
        // OpenRouter's `openrouter.limit` metric feeds tray widgets; Home only renders
        // `openrouter.usage` and `openrouter.spending`.
        ids.retain(|id| id != "openrouter.limit");
    }
    ids
}

fn brick_surface_visible_on_home(
    settings: &Settings,
    provider: ProviderId,
    brick_id: &str,
    show_tabs: bool,
) -> bool {
    let surface_tabs = if brick_id == history_brick_id(provider.kind()) {
        // History is always evaluated as tabbed on Home (`model::provider_cards` passes `true`).
        true
    } else {
        show_tabs
    };
    settings.popup_visibility.is_visible_for_instance(
        provider.id(),
        brick_id,
        PopupSurface::HomeTab,
        surface_tabs,
    )
}

/// Whether `brick_id` of `provider` is currently enabled for display on Home.
pub(crate) fn is_brick_on_home(ui: &UiState, provider: ProviderId, brick_id: &str) -> bool {
    if model::home_widget_provider_for_settings(&ui.settings, &HomeWidgetId::provider(provider))
        .is_none()
    {
        return false;
    }
    if brick_id == usage_brick_id(provider.kind()) && !ui.usage_stats_provider_enabled(provider) {
        return false;
    }
    let show_tabs = model::show_provider_tabs_for_settings(&ui.settings);
    brick_surface_visible_on_home(&ui.settings, provider, brick_id, show_tabs)
}

/// Whether a gallery item is currently shown on Home.
pub(crate) fn is_catalog_item_on_home(ui: &UiState, item: &HomeCatalogItem) -> bool {
    match item {
        HomeCatalogItem::TotalSpend => model::show_total_spend(ui) && model::show_provider_tabs(ui),
        HomeCatalogItem::GroupOverview { driver, group_name } => {
            let widget = HomeWidgetId::group(*driver, group_name.as_deref());
            model::home_widget_group_anchor(ui, &widget).is_some()
        }
        HomeCatalogItem::Brick { provider, brick_id } => is_brick_on_home(ui, *provider, brick_id),
    }
}

fn provider_row_subtitle(provider: ProviderId, limits: &RateLimits, title: &str) -> Option<String> {
    let plan = limits
        .plan_type
        .as_deref()
        .map(str::trim)
        .filter(|plan| !plan.is_empty());
    let account = limits
        .account_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != title);
    match (plan, account) {
        (Some(plan), Some(account)) => Some(format!("{plan} · {account}")),
        (Some(plan), None) => Some(plan.to_owned()),
        (None, Some(account)) => Some(account.to_owned()),
        (None, None) => None,
    }
    .filter(|_| !provider.id().is_empty())
}

/// Builds the full Home widget gallery rows in display order.
pub(crate) fn build_home_catalog(ui: &UiState, limits: &ProviderLimits) -> Vec<HomeCatalogRow> {
    let mut rows = Vec::new();
    if model::show_provider_tabs(ui) && model::spend_providers(ui).len() > 1 {
        let item = HomeCatalogItem::TotalSpend;
        let added = is_catalog_item_on_home(ui, &item);
        rows.push(HomeCatalogRow {
            kind: HomeCatalogRowKind::Overview,
            entries: vec![HomeCatalogEntry {
                item,
                label: crate::i18n::tr("home-usage-title").into(),
                added,
            }],
        });
    }

    let mut emitted_groups = HashSet::new();
    for instance in ui
        .settings
        .instances
        .iter()
        .filter(|instance| instance.enabled)
    {
        if model::in_multi_account_group(&ui.settings.instances, instance) {
            let group_key = (instance.driver, instance.group_name().map(str::to_owned));
            if emitted_groups.insert(group_key.clone()) {
                let widget = HomeWidgetId::group(group_key.0, group_key.1.as_deref());
                let item = HomeCatalogItem::GroupOverview {
                    driver: group_key.0,
                    group_name: group_key.1.clone(),
                };
                let added = is_catalog_item_on_home(ui, &item);
                rows.push(HomeCatalogRow {
                    kind: HomeCatalogRowKind::Group {
                        driver: group_key.0,
                        group_name: group_key.1,
                        title: model::home_widget_label(ui, &widget),
                    },
                    entries: vec![HomeCatalogEntry {
                        item,
                        label: crate::i18n::tr("group-overview").into(),
                        added,
                    }],
                });
            }
        }

        let provider = instance.provider_id();
        let snapshot = limits.get(provider);
        let discovered: BTreeMap<String, String> =
            discovered_additional_brick_labels(provider.kind(), snapshot)
                .into_iter()
                .collect();
        let title = provider.qualified_name();
        let subtitle = provider_row_subtitle(provider, snapshot, &title);
        let allow_usage =
            Capabilities::of(instance).usage_stats && instance.has_usage_stats_credential();
        let usage_id = usage_brick_id(provider.kind());
        let entries = home_gallery_brick_ids(provider.kind(), Some(snapshot))
            .into_iter()
            .filter(|brick_id| *brick_id != usage_id || allow_usage)
            .map(|brick_id| {
                let label = settings_brick_label(provider.kind(), &brick_id, &discovered);
                let item = HomeCatalogItem::Brick { provider, brick_id };
                let added = is_catalog_item_on_home(ui, &item);
                HomeCatalogEntry { item, label, added }
            })
            .collect();
        rows.push(HomeCatalogRow {
            kind: HomeCatalogRowKind::Provider {
                provider,
                title,
                subtitle,
            },
            entries,
        });
    }

    rows
}

fn show_total_spend_for_settings(settings: &Settings) -> bool {
    if !settings.usage_stats_enabled
        || !settings.show_total_spend_on_all_tab
        || !model::show_provider_tabs_for_settings(settings)
    {
        return false;
    }
    settings
        .instances
        .iter()
        .filter(|instance| {
            instance.enabled
                && instance.in_usage_overview
                && descriptor(instance.driver).include_in_total_spend
                && instance.collects_usage_stats()
        })
        .count()
        > 1
}

/// Positions `widget` on Home according to the dropped target widget and/or column.
pub(crate) fn place_home_widget(
    settings: &mut Settings,
    widget: &HomeWidgetId,
    target_widget: Option<&HomeWidgetId>,
    target_column: Option<usize>,
) {
    if target_widget.is_none() && target_column.is_none() {
        return;
    }
    let show_spend = show_total_spend_for_settings(settings);
    let current_right = target_column
        .filter(|column| *column <= 1)
        .map(|_| model::home_widget_right_column_for_settings(settings, show_spend));

    let mut order = model::home_widget_order_for_settings(settings);
    if let Some(over) = target_widget {
        if over != widget {
            if let Some(from) = order.iter().position(|item| item == widget) {
                order.remove(from);
            }
            if let Some(to) = order.iter().position(|item| item == over) {
                order.insert(to, widget.clone());
            } else {
                order.push(widget.clone());
            }
        }
    } else if target_column.is_some() {
        order.retain(|item| item != widget);
        order.push(widget.clone());
    }
    settings.popup_home_order = order;

    if let (Some(column), Some(mut right)) = (target_column.filter(|c| *c <= 1), current_right) {
        if column == 1 {
            if !right.contains(widget) {
                right.push(widget.clone());
            }
        } else {
            right.retain(|item| item != widget);
        }
        settings.popup_home_right_column = Some(right);
    }
}

/// Enables a catalog item on Home while synchronizing legacy per-provider and
/// per-brick visibility settings.
pub(crate) fn add_catalog_item_to_home(
    settings: &mut Settings,
    limits: Option<&RateLimits>,
    item: &HomeCatalogItem,
    target_widget: Option<&HomeWidgetId>,
    target_column: Option<usize>,
) {
    let widget = item.home_widget_id();
    match item {
        HomeCatalogItem::TotalSpend => {
            settings.usage_stats_enabled = true;
            settings.show_total_spend_on_all_tab = true;
            place_home_widget(settings, &widget, target_widget, target_column);
        }
        HomeCatalogItem::GroupOverview { driver, group_name } => {
            settings.set_group_show_on_home(*driver, group_name.as_deref(), true);
            place_home_widget(settings, &widget, target_widget, target_column);
        }
        HomeCatalogItem::Brick { provider, brick_id } => {
            let Some(in_group) = settings
                .instance(*provider)
                .map(|instance| model::in_multi_account_group(&settings.instances, instance))
            else {
                return;
            };
            let show_tabs = model::show_provider_tabs_for_settings(settings);
            let was_visible_on_home =
                model::home_widget_provider_for_settings(settings, &widget).is_some();
            let history_id = history_brick_id(provider.kind());

            // When re-introducing a hidden provider via a single brick, isolate
            // Home visibility to that brick instead of dumping every default brick.
            if !was_visible_on_home {
                for other in home_gallery_brick_ids(provider.kind(), limits) {
                    if other == *brick_id {
                        continue;
                    }
                    let prev = settings
                        .popup_visibility
                        .instance_visibility_for(provider.id(), &other);
                    let keep_provider_tab = if show_tabs || other == history_id {
                        prev.provider_tab
                    } else {
                        false
                    };
                    settings.popup_visibility.set_instance_brick(
                        provider.id(),
                        other,
                        false,
                        keep_provider_tab,
                    );
                }
            }

            let prev = settings
                .popup_visibility
                .instance_visibility_for(provider.id(), brick_id);
            settings.popup_visibility.set_instance_brick(
                provider.id(),
                brick_id.clone(),
                true,
                if show_tabs { prev.provider_tab } else { true },
            );

            if *brick_id == usage_brick_id(provider.kind()) {
                settings.usage_stats_enabled = true;
                settings.set_usage_stats_provider_enabled(*provider, true);
            }

            if let Some(instance) = settings.instance_mut(*provider) {
                if in_group {
                    instance.show_individually_on_home = true;
                } else {
                    instance.show_on_home = true;
                }
            }

            if !was_visible_on_home {
                place_home_widget(settings, &widget, target_widget, target_column);
            }
        }
    }
}

/// Removes one brick of `provider` from Home and turns off its Home section
/// flag if no visible Home body card remains.
pub(crate) fn remove_brick_from_home(
    settings: &mut Settings,
    limits: Option<&RateLimits>,
    provider: ProviderId,
    brick_id: &str,
) {
    let show_tabs = model::show_provider_tabs_for_settings(settings);
    let history_id = history_brick_id(provider.kind());
    let prev = settings
        .popup_visibility
        .instance_visibility_for(provider.id(), brick_id);
    let keep_provider_tab = if show_tabs || brick_id == history_id {
        prev.provider_tab
    } else {
        false
    };
    settings
        .popup_visibility
        .set_instance_brick(provider.id(), brick_id, false, keep_provider_tab);

    let usage_id = usage_brick_id(provider.kind());
    let any_brick_visible = home_gallery_brick_ids(provider.kind(), limits)
        .into_iter()
        .any(|id| {
            if id == usage_id
                && !settings
                    .instance(provider)
                    .is_some_and(|instance| instance.collects_usage_stats())
            {
                return false;
            }
            brick_surface_visible_on_home(settings, provider, &id, show_tabs)
        });

    let has_rendered_body = limits.is_some_and(|snapshot| {
        let options = CardOptions {
            keep_reset_card: false,
            popup_visibility: &settings.popup_visibility,
            surface: PopupSurface::HomeTab,
            show_provider_tabs: show_tabs,
            include_usage_stats: settings
                .instance(provider)
                .is_some_and(|instance| instance.collects_usage_stats()),
            show_account_name: settings.show_account_name,
            drag_handle: false,
            provider_error: None,
            provider_status: None,
            merge_claude_fable: settings.merge_claude_fable_into_weekly,
            now: Utc::now(),
        };
        model::provider_cards(provider, false, true, snapshot, &[], &options)
            .iter()
            .any(card_is_home_body)
    });

    if !any_brick_visible || (limits.is_some() && !has_rendered_body) {
        let in_group = settings
            .instance(provider)
            .is_some_and(|instance| model::in_multi_account_group(&settings.instances, instance));
        if let Some(instance) = settings.instance_mut(provider) {
            if in_group {
                instance.show_individually_on_home = false;
            } else {
                instance.show_on_home = false;
            }
        }
    }
}

/// Removes an entire Home section (Total Spend, group overview, or provider instance)
/// while keeping per-brick preferences intact for Settings compatibility.
pub(crate) fn remove_section_from_home(settings: &mut Settings, widget: &HomeWidgetId) {
    if widget.is_total_spend() {
        settings.show_total_spend_on_all_tab = false;
        return;
    }
    if let Some((driver, group_name)) = widget.parse_group() {
        settings.set_group_show_on_home(driver, group_name, false);
        return;
    }
    if let Some(provider) = settings.resolve_provider(widget.id()) {
        let in_group = settings
            .instance(provider)
            .is_some_and(|instance| model::in_multi_account_group(&settings.instances, instance));
        if let Some(instance) = settings.instance_mut(provider) {
            if in_group {
                instance.show_individually_on_home = false;
            } else {
                instance.show_on_home = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::instances::ProviderInstance;

    fn bare_settings(enabled: &[ProviderKind]) -> Settings {
        let mut settings = Settings::default();
        for instance in &mut settings.instances {
            instance.enabled = enabled.contains(&instance.driver);
        }
        settings
    }

    fn ui_from(settings: &Settings) -> UiState {
        UiState::new(settings.clone())
    }

    #[test]
    fn zero_enabled_providers_yields_empty_catalog() {
        let settings = bare_settings(&[]);
        let ui = ui_from(&settings);
        let rows = build_home_catalog(&ui, &ProviderLimits::default());
        assert!(rows.is_empty());
    }

    #[test]
    fn single_provider_catalog_omits_overview_and_roundtrips_last_brick() {
        let mut settings = bare_settings(&[ProviderKind::Codex]);
        let codex = ProviderId::primary(ProviderKind::Codex);
        let ui = ui_from(&settings);
        let rows = build_home_catalog(&ui, &ProviderLimits::default());
        assert_eq!(rows.len(), 1);
        assert!(
            matches!(rows[0].kind, HomeCatalogRowKind::Provider { provider, .. } if provider == codex)
        );

        let visible_bricks: Vec<String> = rows[0]
            .entries
            .iter()
            .filter(|entry| entry.added)
            .filter_map(|entry| match &entry.item {
                HomeCatalogItem::Brick { brick_id, .. } => Some(brick_id.clone()),
                _ => None,
            })
            .collect();
        assert!(!visible_bricks.is_empty());

        for brick_id in &visible_bricks {
            remove_brick_from_home(&mut settings, None, codex, brick_id);
        }
        assert!(!settings.instance(codex).unwrap().show_on_home);
        let ui_after_remove = ui_from(&settings);
        let rows_after_remove = build_home_catalog(&ui_after_remove, &ProviderLimits::default());
        assert!(
            rows_after_remove[0]
                .entries
                .iter()
                .all(|entry| !entry.added)
        );

        add_catalog_item_to_home(
            &mut settings,
            None,
            &HomeCatalogItem::Brick {
                provider: codex,
                brick_id: "codex.weekly".to_owned(),
            },
            None,
            None,
        );
        assert!(settings.instance(codex).unwrap().show_on_home);
        let ui_readded = ui_from(&settings);
        assert!(is_brick_on_home(&ui_readded, codex, "codex.weekly"));
        assert!(!is_brick_on_home(&ui_readded, codex, "codex.session"));
    }

    #[test]
    fn pair_of_providers_supports_overview_placement_and_preserves_existing_slot() {
        let mut settings = bare_settings(&[ProviderKind::Codex, ProviderKind::Claude]);
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);
        let claude_widget = HomeWidgetId::provider(claude);
        let codex_widget = HomeWidgetId::provider(codex);

        let ui = ui_from(&settings);
        let rows = build_home_catalog(&ui, &ProviderLimits::default());
        assert!(matches!(rows[0].kind, HomeCatalogRowKind::Overview));
        assert!(rows[0].entries[0].added);

        // Removing TotalSpend disables show_total_spend_on_all_tab, then adding restores it.
        remove_section_from_home(&mut settings, &HomeWidgetId::total_spend());
        assert!(!settings.show_total_spend_on_all_tab);
        add_catalog_item_to_home(
            &mut settings,
            None,
            &HomeCatalogItem::TotalSpend,
            Some(&codex_widget),
            Some(0),
        );
        assert!(settings.show_total_spend_on_all_tab);
        assert!(settings.usage_stats_enabled);

        // Hide Claude completely, while keeping a provider_tab preference.
        settings
            .popup_visibility
            .set_instance_brick(claude.id(), "claude.weekly", true, true);
        remove_section_from_home(&mut settings, &claude_widget);
        assert!(!settings.instance(claude).unwrap().show_on_home);

        // Add one Claude brick targeting Codex's slot in column 1.
        add_catalog_item_to_home(
            &mut settings,
            None,
            &HomeCatalogItem::Brick {
                provider: claude,
                brick_id: "claude.session".to_owned(),
            },
            Some(&codex_widget),
            Some(1),
        );
        assert!(settings.instance(claude).unwrap().show_on_home);
        assert!(
            settings
                .popup_visibility
                .instance_visibility_for(claude.id(), "claude.session")
                .all_tab
        );
        assert!(
            !settings
                .popup_visibility
                .instance_visibility_for(claude.id(), "claude.weekly")
                .all_tab
        );
        assert!(
            settings
                .popup_visibility
                .instance_visibility_for(claude.id(), "claude.weekly")
                .provider_tab
        );
        let order_before = settings.popup_home_order.clone();
        let right_before = settings.popup_home_right_column.clone();
        let claude_idx = order_before
            .iter()
            .position(|w| w == &claude_widget)
            .unwrap();
        let codex_idx = order_before
            .iter()
            .position(|w| w == &codex_widget)
            .unwrap();
        assert!(claude_idx < codex_idx);
        assert!(right_before.as_ref().unwrap().contains(&claude_widget));

        // Adding a second brick to an already-visible provider must keep its Home slot/column.
        add_catalog_item_to_home(
            &mut settings,
            None,
            &HomeCatalogItem::Brick {
                provider: claude,
                brick_id: "claude.weekly".to_owned(),
            },
            None,
            Some(0),
        );
        assert_eq!(settings.popup_home_order, order_before);
        assert_eq!(settings.popup_home_right_column, right_before);
        let ui_after = ui_from(&settings);
        assert!(is_brick_on_home(&ui_after, claude, "claude.session"));
        assert!(is_brick_on_home(&ui_after, claude, "claude.weekly"));
    }

    #[test]
    fn multi_account_group_emits_overview_and_normalizes_group_order() {
        let mut settings = bare_settings(&[ProviderKind::Claude]);
        let primary = ProviderId::primary(ProviderKind::Claude);
        let mut work = ProviderInstance::new(ProviderKind::Claude, "Work");
        work.id = "claude-work".into();
        let work_id = work.provider_id();
        settings.add_instance(work);
        let group_widget = HomeWidgetId::group(ProviderKind::Claude, None);

        let ui = ui_from(&settings);
        let rows = build_home_catalog(&ui, &ProviderLimits::default());
        assert!(rows.iter().any(|row| matches!(
            &row.kind,
            HomeCatalogRowKind::Group {
                driver: ProviderKind::Claude,
                group_name: None,
                ..
            }
        )));

        // Turning off group overview preserves individual ability and vice versa.
        remove_section_from_home(&mut settings, &group_widget);
        assert!(!settings.shows_group_on_home(ProviderKind::Claude, None));

        add_catalog_item_to_home(
            &mut settings,
            None,
            &HomeCatalogItem::Brick {
                provider: work_id,
                brick_id: "claude.session".to_owned(),
            },
            None,
            None,
        );
        assert!(
            settings
                .instance(work_id)
                .unwrap()
                .show_individually_on_home
        );
        assert!(!settings.shows_group_on_home(ProviderKind::Claude, None));

        add_catalog_item_to_home(
            &mut settings,
            None,
            &HomeCatalogItem::GroupOverview {
                driver: ProviderKind::Claude,
                group_name: None,
            },
            Some(&HomeWidgetId::provider(work_id)),
            Some(1),
        );
        assert!(settings.shows_group_on_home(ProviderKind::Claude, None));
        assert!(
            settings
                .instance(work_id)
                .unwrap()
                .show_individually_on_home
        );
        assert!(
            !settings
                .instance(primary)
                .unwrap()
                .show_individually_on_home
        );

        settings.normalize_all();
        assert!(settings.popup_home_order.contains(&group_widget));
        assert!(
            settings
                .popup_home_right_column
                .as_ref()
                .is_some_and(|right| right.contains(&group_widget))
        );
    }

    #[test]
    fn openrouter_without_management_key_omits_limit_and_usage_bricks() {
        let settings = bare_settings(&[ProviderKind::OpenRouter]);
        let openrouter = ProviderId::primary(ProviderKind::OpenRouter);
        let ui = ui_from(&settings);
        let rows = build_home_catalog(&ui, &ProviderLimits::default());
        assert_eq!(rows.len(), 1);
        let brick_ids: Vec<&str> = rows[0]
            .entries
            .iter()
            .filter_map(|entry| match &entry.item {
                HomeCatalogItem::Brick { provider, brick_id } if *provider == openrouter => {
                    Some(brick_id.as_str())
                }
                _ => None,
            })
            .collect();
        assert!(!brick_ids.contains(&"openrouter.limit"));
        assert!(!brick_ids.contains(&"openrouter.usage"));
        assert!(brick_ids.contains(&"openrouter.spending"));
    }

    #[test]
    fn remove_section_preserves_per_brick_home_visibility() {
        let mut settings = bare_settings(&[ProviderKind::Codex]);
        let codex = ProviderId::primary(ProviderKind::Codex);
        settings
            .popup_visibility
            .set_instance_brick(codex.id(), "codex.weekly", true, true);
        settings
            .popup_visibility
            .set_instance_brick(codex.id(), "codex.session", false, true);

        remove_section_from_home(&mut settings, &HomeWidgetId::provider(codex));
        assert!(!settings.instance(codex).unwrap().show_on_home);
        assert!(
            settings
                .popup_visibility
                .instance_visibility_for(codex.id(), "codex.weekly")
                .all_tab
        );
        assert!(
            !settings
                .popup_visibility
                .instance_visibility_for(codex.id(), "codex.session")
                .all_tab
        );
    }
}
