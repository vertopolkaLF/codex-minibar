use std::collections::HashSet;

use chrono::TimeZone;

use super::model::*;
use super::*;
use crate::providers::worker::RequestKind;
use crate::quota::limits::OpenRouterAccountSnapshot;
use crate::settings::choice::Choice;
use crate::settings::{PopupSurface, PopupVisibility};

fn id(kind: ProviderKind) -> ProviderId {
    ProviderId::primary(kind)
}

/// The popup state the bridge would publish for `settings`.
pub(super) fn ui_from(settings: &Settings) -> UiState {
    UiState::new(settings.clone())
}

fn plan_limits(plan_type: &str) -> RateLimits {
    RateLimits {
        plan_type: Some(plan_type.into()),
        primary: LimitWindow {
            used_percent: Some(20),
            ..Default::default()
        },
        secondary: LimitWindow {
            used_percent: Some(40),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[allow(clippy::too_many_arguments)]
fn test_cards<'a>(
    provider: ProviderKind,
    is_first: bool,
    limits: &'a RateLimits,
    visibility: &PopupVisibility,
    surface: PopupSurface,
    show_provider_tabs: bool,
    include_usage_stats: bool,
    show_account_name: bool,
) -> Vec<Card<'a>> {
    provider_cards(
        provider.into(),
        is_first,
        false,
        limits,
        &[],
        &CardOptions {
            keep_reset_card: false,
            popup_visibility: visibility,
            surface,
            show_provider_tabs,
            include_usage_stats,
            show_account_name,
            drag_handle: false,
            provider_error: None,
            provider_status: None,
            merge_claude_fable: false,
            now: Utc::now(),
        },
    )
}

fn all_visible() -> PopupVisibility {
    PopupVisibility::build_defaults()
}

fn visibility_with(brick_id: &str, all_tab: bool, provider_tab: bool) -> PopupVisibility {
    let mut visibility = PopupVisibility::build_defaults();
    visibility.set_brick(brick_id, all_tab, provider_tab);
    visibility
}

/// Every card, including the ones nested inside groups.
fn flat<'a>(cards: &'a [Card<'a>]) -> impl Iterator<Item = &'a Card<'a>> {
    cards
        .iter()
        .flat_map(|card| std::iter::once(card).chain(card.nested().iter()))
}

fn has_usage_statistics(cards: &[Card<'_>]) -> bool {
    flat(cards).any(Card::is_usage_statistics)
}

fn has_banked_resets(cards: &[Card<'_>]) -> bool {
    flat(cards).any(|card| matches!(card, Card::BankedResets { .. }))
}

fn provider_page_cards(provider: ProviderKind, limits: &RateLimits) -> Vec<Card<'_>> {
    test_cards(
        provider,
        true,
        limits,
        &all_visible(),
        PopupSurface::ProviderTab,
        true,
        true,
        false,
    )
}

fn codex_limit_keys(limits: &RateLimits) -> Vec<String> {
    provider_page_cards(ProviderKind::Codex, limits)
        .into_iter()
        .filter_map(|card| match card {
            Card::Limit {
                key,
                disabled: false,
                ..
            } => Some(key),
            Card::Limit { disabled: true, .. } => panic!("disabled session must be omitted"),
            _ => None,
        })
        .collect()
}

#[test]
fn expired_at_includes_date_only_when_not_today() {
    let today = Local::now().date_naive();
    let today_at = Local
        .from_local_datetime(&today.and_hms_opt(7, 8, 0).unwrap())
        .single()
        .unwrap();
    let yesterday_at = today_at - ChronoDuration::days(1);
    let time_format = TimeFormat::current();

    assert_eq!(
        format_expired_at(today_at.with_timezone(&Utc)),
        format!("expired at {}", time_format.format_hm(today_at))
    );
    assert_eq!(
        format_expired_at(yesterday_at.with_timezone(&Utc)),
        format!(
            "expired at {} {}",
            time_format.format_hm(yesterday_at),
            yesterday_at.format("%d.%m")
        )
    );
}

#[test]
fn unavailable_sample_has_clear_copy() {
    assert_eq!(
        format_last_updated(DateTime::default(), 0),
        "Waiting for first update"
    );
    assert_eq!(format_reset_in(None), "Unavailable");
}

#[test]
fn spend_donut_segments_cover_the_ring_with_gaps() {
    use crate::usage::overview::UsageBucket;

    let cursor = UsageBucket::Instance(id(ProviderKind::Cursor));
    let claude = UsageBucket::Instance(id(ProviderKind::Claude));
    let codex = UsageBucket::Instance(id(ProviderKind::Codex));
    let ag_group = UsageBucket::Group {
        driver: ProviderKind::Antigravity,
        group_name: None,
    };

    let segments = ui::donut_segments(
        &[
            (cursor.clone(), 2_000_000),
            (claude, 1_000_000),
            (codex.clone(), 500_000),
        ],
        3_500_000,
    );
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].0, Some(cursor));
    // Each slice keeps half of a 2° gap on both ends.
    assert!((segments[0].1 - -89.0).abs() < 1e-3);
    let sweep: f32 = segments.iter().map(|(_, start, end)| end - start).sum();
    assert!((sweep - (360.0 - 6.0)).abs() < 1e-2);
    assert_eq!(ui::donut_segments(&[], 0), vec![(None, -90.0, 270.0)]);
    assert_eq!(
        ui::donut_segments(&[(codex.clone(), 5)], 5),
        vec![(Some(codex), -90.0, 270.0)]
    );
    assert_eq!(
        ui::donut_segments(&[(ag_group.clone(), 10)], 10),
        vec![(Some(ag_group), -90.0, 270.0)]
    );
}

#[test]
fn usage_statistics_section_respects_its_live_toggle() {
    let limits = RateLimits {
        usage: crate::usage::UsageStatistics {
            history: crate::usage::TokenUsage {
                requests: 1,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };

    let excluded_from_home = all_visible();
    let home_cards = test_cards(
        ProviderKind::OpenCodeZen,
        true,
        &limits,
        &excluded_from_home,
        PopupSurface::HomeTab,
        true,
        false,
        false,
    );
    assert!(!has_usage_statistics(&home_cards));

    let provider_page_cards = test_cards(
        ProviderKind::OpenCodeZen,
        true,
        &limits,
        &excluded_from_home,
        PopupSurface::ProviderTab,
        true,
        true,
        false,
    );
    assert!(has_usage_statistics(&provider_page_cards));

    let mut hidden_usage = all_visible();
    hidden_usage.set_brick("opencode.usage", false, false);
    let cards = test_cards(
        ProviderKind::OpenCodeZen,
        true,
        &limits,
        &hidden_usage,
        PopupSurface::ProviderTab,
        true,
        true,
        false,
    );
    assert!(!has_usage_statistics(&cards));
}

#[test]
fn total_spend_counts_enabled_instances_with_usage_statistics() {
    let mut settings = Settings::default();
    settings.set_enabled(id(ProviderKind::Codex), true);
    settings.set_enabled(id(ProviderKind::Claude), true);
    let ui = ui_from(&settings);
    assert_eq!(spend_providers(&ui).len(), 2);
    assert!(show_total_spend(&ui));
    settings.set_usage_stats_provider_enabled(id(ProviderKind::Codex), false);
    let ui = ui_from(&settings);
    assert_eq!(spend_providers(&ui), vec![id(ProviderKind::Claude)]);
    assert!(!show_total_spend(&ui));
    // A second Claude instance counts on its own.
    let work = settings.add_instance(ProviderInstance::new(ProviderKind::Claude, "Work"));
    let ui = ui_from(&settings);
    assert_eq!(spend_providers(&ui), vec![id(ProviderKind::Claude), work]);
}

#[test]
fn exhausted_limit_is_compact_in_both_percentage_modes() {
    let exhausted = LimitWindow {
        used_percent: Some(100),
        ..Default::default()
    };

    let (used_label, used_progress, _, used_compact) =
        limit_card_presentation(&exhausted, true, false);
    assert_eq!(used_label, "100% used");
    assert_eq!(used_progress, 100.0);
    assert!(used_compact);

    let (left_label, left_progress, _, left_compact) =
        limit_card_presentation(&exhausted, false, false);
    assert_eq!(left_label, "0% left");
    assert_eq!(left_progress, 0.0);
    assert!(left_compact);

    let fresh = LimitWindow {
        used_percent: Some(0),
        ..Default::default()
    };
    let (_, _, _, fresh_compact) = limit_card_presentation(&fresh, false, false);
    assert!(!fresh_compact);
}

#[test]
fn popup_visibility_hides_codex_resets_on_all_but_shows_on_provider_tab() {
    let mut limits = plan_limits("plus");
    limits.reset_credits = Some(crate::quota::limits::RateLimitResetCreditsSummary {
        available_count: 1,
        ..Default::default()
    });
    let visibility = visibility_with("codex.resets", false, true);
    let all_cards = test_cards(
        ProviderKind::Codex,
        true,
        &limits,
        &visibility,
        PopupSurface::HomeTab,
        true,
        true,
        false,
    );
    let tab_cards = test_cards(
        ProviderKind::Codex,
        true,
        &limits,
        &visibility,
        PopupSurface::ProviderTab,
        true,
        true,
        false,
    );
    assert!(!has_banked_resets(&all_cards));
    assert!(has_banked_resets(&tab_cards));
}

#[test]
fn reset_card_keeps_instance_identity_and_last_credit_result_surface() {
    let mut limits = plan_limits("plus");
    limits.reset_credits = Some(Default::default());
    for kind in [ProviderKind::Codex, ProviderKind::Claude] {
        for surface in [PopupSurface::HomeTab, PopupSurface::ProviderTab] {
            let visibility = all_visible();
            let cards = provider_cards(
                id(kind),
                true,
                false,
                &limits,
                &[],
                &CardOptions {
                    popup_visibility: &visibility,
                    surface,
                    show_provider_tabs: true,
                    include_usage_stats: true,
                    show_account_name: false,
                    drag_handle: false,
                    provider_error: None,
                    provider_status: None,
                    keep_reset_card: true,
                    merge_claude_fable: false,
                    now: Utc::now(),
                },
            );
            assert!(cards.iter().any(
                |card| matches!(card, Card::BankedResets { provider, .. } if *provider == id(kind))
            ));
        }
    }
}

#[test]
fn popup_visibility_union_applies_when_provider_tabs_are_hidden() {
    let visibility = visibility_with("codex.usage", false, true);
    assert!(visibility.is_visible("codex.usage", PopupSurface::HomeTab, false));
}

#[test]
fn show_on_home_off_drops_only_that_instance_from_home() {
    let mut settings = Settings::default();
    settings.set_enabled(id(ProviderKind::Codex), true);
    settings.set_enabled(id(ProviderKind::Cursor), true);
    settings
        .instance_mut(id(ProviderKind::Codex))
        .unwrap()
        .show_on_home = false;
    let ui = ui_from(&settings);
    let widgets = visible_home_widgets(&ui.settings, false);
    assert!(!widgets.contains(&HomeWidgetId::provider(id(ProviderKind::Codex))));
    assert!(widgets.contains(&HomeWidgetId::provider(id(ProviderKind::Cursor))));
    // Its tab stays.
    assert!(provider_tabs(&ui).contains(&PopupView::Provider(id(ProviderKind::Codex))));
    let limits = plan_limits("plus");
    let tab_cards = test_cards(
        ProviderKind::Codex,
        true,
        &limits,
        &ui.settings.popup_visibility,
        PopupSurface::ProviderTab,
        true,
        true,
        false,
    );
    assert!(!tab_cards.is_empty());
}

#[test]
fn format_reset_in_future_duration() {
    assert_eq!(
        format_reset_in(Some(
            Utc::now() + ChronoDuration::days(2) + ChronoDuration::minutes(1),
        )),
        "2d"
    );
}

#[test]
fn free_to_plus_replaces_monthly_with_session_and_weekly_sections() {
    assert_eq!(codex_limit_keys(&plan_limits("free")), ["codex:monthly"]);
    assert_eq!(
        codex_limit_keys(&plan_limits("plus")),
        ["codex:five-hour", "codex:weekly"]
    );
}

#[test]
fn disabled_five_hour_session_is_omitted_from_popup() {
    let mut limits = plan_limits("plus");
    limits.primary = LimitWindow::default();

    assert_eq!(codex_limit_keys(&limits), ["codex:weekly"]);
}

#[test]
fn zen_without_quota_windows_does_not_render_placeholder_limit_cards() {
    let limits = RateLimits {
        plan_type: Some("Zen · 2 models".into()),
        usage: crate::usage::UsageStatistics {
            history: crate::usage::TokenUsage {
                requests: 1,
                estimated_cost_microusd: 1_250_000,
                priced_requests: 1,
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    };
    let cards = provider_page_cards(ProviderKind::OpenCodeZen, &limits);
    assert!(has_usage_statistics(&cards));
    assert!(!cards.iter().any(|card| matches!(card, Card::Limit { .. })));
}

#[test]
fn plan_names_use_sentence_case() {
    assert_eq!(capitalize_plan_name("PLUS"), "Plus");
    assert_eq!(capitalize_plan_name("  pro  "), "Pro");
    assert_eq!(capitalize_plan_name("Google AI Pro"), "Google AI Pro");

    let limits = plan_limits("Google AI Pro");
    let visibility = all_visible();
    let cards = test_cards(
        ProviderKind::Antigravity,
        true,
        &limits,
        &visibility,
        PopupSurface::HomeTab,
        true,
        false,
        false,
    );
    let Some(Card::Heading(heading)) = cards.first() else {
        panic!("expected heading card first");
    };
    assert_eq!(heading.plan.as_deref(), Some("Google AI Pro"));
}

#[test]
fn credits_only_render_for_a_real_balance_or_unlimited_access() {
    let mut limits = plan_limits("plus");
    limits.credits.has_credits = true;
    limits.credits.balance = Some("undefined".into());
    assert_eq!(credits_display_value(ProviderKind::Codex, &limits), None);
    let has_credits = |limits: &RateLimits| {
        provider_page_cards(ProviderKind::Codex, limits)
            .iter()
            .any(|card| matches!(card, Card::Credits { .. }))
    };
    assert!(!has_credits(&limits));

    limits.credits.balance = Some("$12.50".into());
    assert_eq!(
        credits_display_value(ProviderKind::Codex, &limits).as_deref(),
        Some("$12.50")
    );
    assert!(has_credits(&limits));

    limits.credits = Default::default();
    limits.credits.unlimited = true;
    assert_eq!(
        credits_display_value(ProviderKind::Codex, &limits).as_deref(),
        Some("Unlimited")
    );
}

#[test]
fn codex_credits_display_whole_grouped_counts_without_changing_the_balance() {
    for (balance, expected) in [
        ("53556.3441260001", "53,556"),
        (" 53556.8 ", "53,557"),
        ("999.5", "1,000"),
        ("1000000", "1,000,000"),
        ("0", "0"),
        ("0.4", "0"),
    ] {
        let mut limits = plan_limits("plus");
        limits.credits.has_credits = true;
        limits.credits.balance = Some(balance.into());
        assert_eq!(
            credits_display_value(ProviderKind::Codex, &limits).as_deref(),
            Some(expected)
        );
        assert_eq!(
            credits_display_value(ProviderKind::CommandCode, &limits).as_deref(),
            Some(balance.trim())
        );
        for surface in [PopupSurface::HomeTab, PopupSurface::ProviderTab] {
            let cards = test_cards(
                ProviderKind::Codex,
                true,
                &limits,
                &all_visible(),
                surface,
                true,
                true,
                true,
            );
            assert!(
                cards
                    .iter()
                    .any(|card| matches!(card, Card::Credits { value, .. } if value == expected))
            );
        }
    }
}

#[test]
fn granted_credit_amounts_render_as_a_progress_card() {
    let mut limits = plan_limits("pro");
    limits.credits.has_credits = true;
    limits.credits.balance = Some("$12.03 / $25.00".into());
    limits.cloud_session_credits = Some(crate::quota::limits::CloudSessionCredits {
        limit_dollars: 25.0,
        used_dollars: 12.97,
        remaining_dollars: 12.03,
        locked: false,
    });
    let cards = test_cards(
        ProviderKind::Cursor,
        true,
        &limits,
        &all_visible(),
        PopupSurface::ProviderTab,
        true,
        true,
        true,
    );
    assert!(
        !cards
            .iter()
            .any(|card| matches!(card, Card::Credits { .. }))
    );
    assert!(cards.iter().any(|card| matches!(
        card,
        Card::CloudCredits { window, credits: Some(credits), .. }
            if window.used_percent == Some(52) && credits.remaining_dollars == 12.03
    )));
}

#[test]
fn antigravity_limits_group_under_family_headings() {
    use crate::providers::registry::{
        ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
    };
    let mut limits = plan_limits("Google AI Pro");
    limits.limit_name = Some("Gemini".into());
    limits.secondary_limit_name = Some("Claude + GPT".into());
    for (id, title) in [
        (
            ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            "Claude + GPT weekly",
        ),
        (ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, "Gemini weekly"),
    ] {
        limits
            .additional_limits
            .push(crate::quota::limits::AdditionalLimit {
                id: id.into(),
                title: title.into(),
                window: LimitWindow {
                    used_percent: Some(5),
                    ..Default::default()
                },
            });
    }
    let cards = test_cards(
        ProviderKind::Antigravity,
        true,
        &limits,
        &all_visible(),
        PopupSurface::ProviderTab,
        true,
        false,
        false,
    );
    assert!(cards.iter().any(Card::has_limits));
    let layout = cards
        .iter()
        .filter_map(|card| match card {
            Card::LimitGroup { kind, title, cards } => {
                let mut entries = vec![format!("# {kind:?} {title}")];
                for inner in cards {
                    if let Card::Limit { title, window, .. } = inner {
                        entries.push(format!("{title} {}", window.used_percent.unwrap_or(0)));
                    }
                }
                Some(entries)
            }
            _ => None,
        })
        .flatten()
        .collect::<Vec<_>>();
    assert_eq!(
        layout,
        vec![
            "# Gemini Gemini",
            "5H SESSION 20",
            "WEEKLY 5",
            "# ClaudeAndGpt Claude + GPT",
            "5H SESSION 40",
            "WEEKLY 5",
        ]
    );
}

#[test]
fn provider_cards_include_each_additional_limit() {
    let mut limits = plan_limits("plus");
    limits
        .additional_limits
        .push(crate::quota::limits::AdditionalLimit {
            id: "seven_day_fable".into(),
            title: "Fable".into(),
            window: LimitWindow {
                used_percent: Some(42),
                ..Default::default()
            },
        });

    let cards = test_cards(
        ProviderKind::Claude,
        true,
        &limits,
        &all_visible(),
        PopupSurface::ProviderTab,
        true,
        true,
        false,
    );
    assert_eq!(
        cards
            .iter()
            .filter_map(Card::limit_title)
            .collect::<Vec<_>>(),
        vec!["5H SESSION", "WEEKLY", "FABLE"]
    );
    assert!(!cards.iter().any(Card::is_usage_statistics));
}

#[test]
fn merged_fable_rides_in_the_weekly_bar_instead_of_its_own_card() {
    let mut limits = plan_limits("max");
    limits.secondary.used_percent = Some(30);
    limits
        .additional_limits
        .push(crate::quota::limits::AdditionalLimit {
            id: "claude-weekly-scoped-claude-fable-5-promo".into(),
            title: "Fable only".into(),
            window: LimitWindow {
                used_percent: Some(42),
                ..Default::default()
            },
        });
    let visibility = all_visible();
    let cards_with = |merge: bool| {
        provider_cards(
            ProviderKind::Claude.into(),
            true,
            false,
            &limits,
            &[],
            &CardOptions {
                keep_reset_card: false,
                popup_visibility: &visibility,
                surface: PopupSurface::ProviderTab,
                show_provider_tabs: true,
                include_usage_stats: false,
                show_account_name: false,
                drag_handle: false,
                provider_error: None,
                provider_status: None,
                merge_claude_fable: merge,
                now: Utc::now(),
            },
        )
    };

    let separate = cards_with(false);
    assert!(
        separate
            .iter()
            .filter_map(Card::limit_title)
            .any(|title| title == "FABLE ONLY")
    );

    let merged = cards_with(true);
    assert_eq!(
        merged
            .iter()
            .filter_map(Card::limit_title)
            .collect::<Vec<_>>(),
        vec!["5H SESSION", "WEEKLY"]
    );
    let overlay = merged
        .iter()
        .find_map(|card| match card {
            Card::Limit {
                title,
                overlay: Some(overlay),
                ..
            } if title == "WEEKLY" => Some(overlay.clone()),
            _ => None,
        })
        .expect("weekly carries the Fable segment");
    // 42% of a limit half the weekly size is 21% of the weekly bar.
    assert_eq!(overlay.progress(30.0, true), 21.0);
    assert_eq!(overlay.legend(true), "Fable only 42%");
    // Remaining mode: 58% of Fable is 29% of weekly, capped by the 70% left.
    assert_eq!(overlay.progress(70.0, false), 29.0);
    assert_eq!(overlay.progress(10.0, false), 10.0);
}

#[test]
fn sections_keep_banked_resets_singleton() {
    let mut limits = plan_limits("plus");
    limits.reset_credits = Some(crate::quota::limits::RateLimitResetCreditsSummary {
        available_count: 1,
        ..Default::default()
    });

    let cards = provider_page_cards(ProviderKind::Codex, &limits);
    assert_eq!(
        cards
            .iter()
            .filter(|card| matches!(card, Card::BankedResets { .. }))
            .count(),
        1
    );
}

#[test]
fn provider_error_survives_until_that_provider_succeeds() {
    let mut ui = UiState::default();

    ui.set_provider_error(id(ProviderKind::Claude), "first failure");
    assert_eq!(
        ui.provider_error(id(ProviderKind::Claude)),
        Some("first failure")
    );
    assert!(!ui.has_provider_error(id(ProviderKind::Codex)));

    ui.set_provider_error(id(ProviderKind::Claude), "updated failure");
    assert_eq!(
        ui.provider_error(id(ProviderKind::Claude)),
        Some("updated failure")
    );

    ui.clear_provider_error(id(ProviderKind::Claude));
    assert_eq!(ui.provider_error(id(ProviderKind::Claude)), None);
}

#[test]
fn repeated_network_failures_become_one_readable_provider_error() {
    let raw = "OpenRouter quota refresh failed: TEST: request https://openrouter.ai/api/v1/key: Connection Failed: Connect error: A connection attempt failed because the connected party did not properly respond (os error 10060); ".repeat(3);
    let mut ui = UiState::default();
    ui.set_provider_error(id(ProviderKind::OpenRouter), raw.clone());
    assert_eq!(
        ui.provider_error(id(ProviderKind::OpenRouter)),
        Some("The request timed out. Try refreshing again.")
    );
    ui.clear_provider_error(id(ProviderKind::OpenRouter));
    ui.set_usage_error(id(ProviderKind::OpenRouter), raw);
    assert_eq!(
        ui.provider_error(id(ProviderKind::OpenRouter)),
        Some("The request timed out. Try refreshing again.")
    );
}

#[test]
fn provider_errors_explain_http_failures_and_deduplicate_server_errors() {
    for (raw, expected) in [
        (
            "request failed: status code 401",
            "Authentication failed. Sign in again or update the provider key.",
        ),
        (
            "HTTP 429; HTTP 429; rate limited",
            "Too many requests. Wait a few minutes before refreshing again.",
        ),
        (
            "directory: HTTP 500; credits: HTTP 503; HTTP 500",
            "The provider is temporarily unavailable. Try again later.",
        ),
        (
            "Network Error: connection forcibly closed by remote host (os error 10054)",
            "The provider closed the connection. Try refreshing again.",
        ),
        (
            "parse OpenRouter analytics: invalid JSON response",
            "The provider returned an unexpected response. Try refreshing again.",
        ),
        (
            "codex stderr: unexpected status 403 Forbidden: <html>the full response</html>",
            "Access denied by the provider (HTTP 403).",
        ),
        (
            "Codex app-server response timed out",
            "The request timed out. Try refreshing again.",
        ),
        // A number that merely contains 403 is not an HTTP status.
        ("model 4030 is unavailable", "model 4030 is unavailable"),
    ] {
        assert_eq!(UiState::error_for_ui(raw), expected);
    }
    assert_eq!(
        UiState::error_for_ui("API key: HTTP 401; credits: timed out; directory: timed out"),
        "The request timed out. Try refreshing again.\nAuthentication failed. Sign in again or update the provider key."
    );
}

#[test]
fn unknown_technical_dumps_stay_in_log_but_short_domain_errors_remain_visible() {
    assert_eq!(
        UiState::error_for_ui(&"unrecognized diagnostic context; ".repeat(20)),
        "The request failed. See Log for details."
    );
    assert_eq!(
        UiState::error_for_ui("Could not load https://provider.example/internal-request"),
        "The request failed. See Log for details."
    );
    assert_eq!(
        UiState::error_for_ui("This account no longer exists."),
        "This account no longer exists."
    );
}

#[test]
fn usage_error_uses_provider_error_presentation_without_overwriting_quota_error() {
    let mut ui = UiState::default();

    ui.set_usage_error(
        id(ProviderKind::OpenRouter),
        "OpenRouter analytics request failed: TLS certificate error",
    );
    assert_eq!(
        ui.provider_error(id(ProviderKind::OpenRouter)),
        Some("The secure connection could not be verified. See Log for details.")
    );
    assert!(ui.has_provider_error(id(ProviderKind::OpenRouter)));

    ui.set_provider_error(id(ProviderKind::OpenRouter), "quota request failed");
    assert_eq!(
        ui.provider_error(id(ProviderKind::OpenRouter)),
        Some("quota request failed")
    );

    ui.clear_provider_error(id(ProviderKind::OpenRouter));
    assert_eq!(
        ui.provider_error(id(ProviderKind::OpenRouter)),
        Some("The secure connection could not be verified. See Log for details.")
    );

    ui.clear_usage_error(id(ProviderKind::OpenRouter));
    assert_eq!(ui.provider_error(id(ProviderKind::OpenRouter)), None);
}

#[test]
fn refresh_indicator_forgets_only_removed_workers() {
    let mut ui = UiState::default();
    let keep = id(ProviderKind::Claude);
    ui.request_started(id(ProviderKind::Codex), RequestKind::Limits);
    ui.request_started(keep, RequestKind::Usage);
    ui.retain_provider_requests(|provider| provider == keep);
    assert_eq!(ui.active_requests, [(keep, RequestKind::Usage)]);
    assert!(ui.refreshing);
    ui.retain_provider_requests(|_| false);
    assert!(!ui.refreshing);
}

#[test]
fn refresh_indicator_waits_for_both_limit_and_usage_requests() {
    let mut ui = UiState::default();

    ui.request_started(id(ProviderKind::Codex), RequestKind::Limits);
    ui.request_started(id(ProviderKind::Codex), RequestKind::Usage);
    assert!(ui.refreshing);

    ui.request_finished(id(ProviderKind::Codex), RequestKind::Limits);
    assert!(ui.refreshing);

    ui.request_finished(id(ProviderKind::Codex), RequestKind::Usage);
    assert!(!ui.refreshing);
}

#[test]
fn pager_queues_only_the_latest_destination() {
    let state = PagerState {
        provider_order: [
            ProviderKind::Codex,
            ProviderKind::Claude,
            ProviderKind::Cursor,
        ]
        .map(|provider| PopupView::Provider(id(provider)))
        .to_vec(),
        ..PagerState::default()
    };
    let state = reduce_pager(
        state,
        PagerAction::Select(PopupView::Provider(id(ProviderKind::Codex))),
    );
    assert_eq!(state.outgoing, Some(PopupView::Home));
    assert_eq!(state.current, PopupView::Provider(id(ProviderKind::Codex)));
    assert_eq!(state.direction, PagerDirection::Forward);

    let animation_id = state.animation_id;
    let state = reduce_pager(
        state,
        PagerAction::Select(PopupView::Provider(id(ProviderKind::Claude))),
    );
    let again = reduce_pager(state.clone(), PagerAction::Select(state.current));
    let settled = reduce_pager(again, PagerAction::AnimationFinished(animation_id));
    assert_eq!(settled.current, state.current);
    assert_eq!(settled.outgoing, None);
    assert_eq!(settled.pending, None);

    let state = reduce_pager(
        state,
        PagerAction::Select(PopupView::Provider(id(ProviderKind::Cursor))),
    );
    assert_eq!(
        state.pending,
        Some(PopupView::Provider(id(ProviderKind::Cursor)))
    );

    let state = reduce_pager(state, PagerAction::AnimationFinished(animation_id));
    assert_eq!(
        state.outgoing,
        Some(PopupView::Provider(id(ProviderKind::Codex)))
    );
    assert_eq!(state.current, PopupView::Provider(id(ProviderKind::Cursor)));
    assert_eq!(state.pending, None);
    assert_eq!(state.direction, PagerDirection::Forward);
}

#[test]
fn pager_uses_reverse_motion_for_an_earlier_tab() {
    let state = PagerState {
        current: PopupView::Provider(id(ProviderKind::Cursor)),
        ..PagerState::default()
    };
    let state = reduce_pager(state, PagerAction::Select(PopupView::Home));
    assert_eq!(
        state.outgoing,
        Some(PopupView::Provider(id(ProviderKind::Cursor)))
    );
    assert_eq!(state.current, PopupView::Home);
    assert_eq!(state.direction, PagerDirection::Backward);
    assert!(state.direction.outgoing_offset(popup::POPUP_WIDTH) > 0.0);
    assert!(state.direction.incoming_offset(popup::POPUP_WIDTH) < 0.0);
}

#[test]
fn stale_pager_completion_cannot_end_a_newer_transition() {
    let state = reduce_pager(
        PagerState::default(),
        PagerAction::Select(PopupView::Provider(id(ProviderKind::Codex))),
    );
    let unchanged = reduce_pager(
        state.clone(),
        PagerAction::AnimationFinished(state.animation_id.wrapping_sub(1)),
    );
    assert_eq!(unchanged, state);
}

#[test]
fn openrouter_places_each_chart_inside_its_own_account_on_both_surfaces() {
    let date = Local::now().date_naive();
    let mut limits = RateLimits::default();
    for (id, requests) in [("first", 2), ("second", 7)] {
        limits.openrouter_accounts.push(OpenRouterAccountSnapshot {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        });
        let mut stats = crate::usage::statistics_from_daily(
            &[crate::usage::DailyTokenUsage {
                date,
                usage: crate::usage::TokenUsage {
                    requests,
                    ..Default::default()
                },
            }],
            30,
        );
        stats.account_id = Some(id.into());
        limits.usage.accounts.insert(id.into(), stats);
    }
    {
        for surface in [PopupSurface::HomeTab, PopupSurface::ProviderTab] {
            for spending in [true, false] {
                let mut visibility = all_visible();
                visibility.set_brick("openrouter.spending", spending, spending);
                visibility.set_brick("openrouter.usage", true, true);
                let cards = test_cards(
                    ProviderKind::OpenRouter,
                    true,
                    &limits,
                    &visibility,
                    surface,
                    true,
                    true,
                    false,
                );
                // No combined chart outside the account strips.
                assert!(!cards.iter().any(Card::is_usage_statistics));
                let charts_per_account = cards
                    .iter()
                    .filter(|card| !card.nested().is_empty())
                    .map(|account| {
                        account
                            .nested()
                            .iter()
                            .filter_map(|card| match card {
                                Card::UsageStatistics { statistics, .. } => {
                                    statistics.account_id.as_deref()
                                }
                                _ => None,
                            })
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(charts_per_account, vec![vec!["first"], vec!["second"]]);
            }
        }
    }
}

#[test]
fn openrouter_provider_tab_lists_keys_instead_of_spending_cards() {
    let mut limits = RateLimits::default();
    limits.openrouter_accounts.push(OpenRouterAccountSnapshot {
        id: "account".into(),
        name: "account".into(),
        api_keys: vec![crate::quota::limits::OpenRouterApiKeySnapshot {
            id: "key".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    let spending_cards = |cards: &[Card<'_>]| {
        cards
            .iter()
            .flat_map(Card::nested)
            .filter(|card| matches!(card, Card::Spending { .. }))
            .count()
    };
    for spending in [true, false] {
        let mut visibility = all_visible();
        visibility.set_brick("openrouter.spending", spending, spending);
        let cards = test_cards(
            ProviderKind::OpenRouter,
            true,
            &limits,
            &visibility,
            PopupSurface::ProviderTab,
            true,
            false,
            false,
        );
        // The list leads the account strip and stays with spending hidden.
        let account = cards.iter().find(|card| card.has_key_list()).unwrap();
        assert!(matches!(
            account.nested().first(),
            Some(Card::OpenRouterKeys {
                account: "account",
                ..
            })
        ));
        assert_eq!(spending_cards(&cards), 0);
    }
    let home = test_cards(
        ProviderKind::OpenRouter,
        true,
        &limits,
        &all_visible(),
        PopupSurface::HomeTab,
        true,
        false,
        false,
    );
    assert!(!home.iter().any(Card::has_key_list));
    assert_eq!(spending_cards(&home), 1);
}

#[test]
fn opencode_go_lists_every_tracked_key_on_home_and_provider_tab() {
    use crate::quota::limits::{LimitWindow, OpenCodeGoKeySnapshot};

    let key = |id: &str, used: u8| OpenCodeGoKeySnapshot {
        id: id.into(),
        rolling: LimitWindow {
            used_percent: Some(used),
            ..LimitWindow::default()
        },
        weekly: LimitWindow {
            used_percent: Some(used),
            ..LimitWindow::default()
        },
        monthly: Some(LimitWindow {
            used_percent: Some(used),
            ..LimitWindow::default()
        }),
        ..OpenCodeGoKeySnapshot::default()
    };
    fn cards_for<'a>(
        limits: &'a RateLimits,
        visibility: &PopupVisibility,
        surface: PopupSurface,
    ) -> Vec<Card<'a>> {
        test_cards(
            ProviderKind::OpenCodeGo,
            true,
            limits,
            visibility,
            surface,
            true,
            false,
            false,
        )
    }
    let lists = |limits: &RateLimits, visibility: &PopupVisibility, surface| {
        cards_for(limits, visibility, surface)
            .iter()
            .filter(|card| matches!(card, Card::OpenCodeGoKeys { .. }))
            .count()
    };
    let lanes = |limits: &RateLimits, visibility: &PopupVisibility, surface| {
        cards_for(limits, visibility, surface)
            .iter()
            .filter(|card| matches!(card, Card::Limit { .. }))
            .count()
    };
    let key_headings = |limits: &RateLimits, visibility: &PopupVisibility, surface| {
        cards_for(limits, visibility, surface)
            .iter()
            .filter(|card| matches!(card, Card::OpenCodeGoKeyHeading { .. }))
            .count()
    };
    let heading_errors = |limits: &RateLimits, visibility: &PopupVisibility, surface| {
        cards_for(limits, visibility, surface)
            .iter()
            .filter_map(|card| match card {
                Card::OpenCodeGoKeyHeading { key, .. } => Some(key.error.is_some()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let surfaces = [PopupSurface::HomeTab, PopupSurface::ProviderTab];

    // Go Teams members have independent limits, so every surface lists them,
    // and the rows replace the aggregate lanes everywhere.
    let mut tracked = RateLimits::default();
    tracked.primary.used_percent = Some(10);
    tracked.secondary.used_percent = Some(20);
    tracked
        .additional_limits
        .push(crate::quota::limits::AdditionalLimit {
            id: crate::providers::registry::OPENCODE_GO_MONTHLY_LIMIT_ID.into(),
            title: "Monthly".into(),
            window: LimitWindow {
                used_percent: Some(20),
                ..LimitWindow::default()
            },
        });
    tracked.opencode_go_keys.push(key("first", 10));
    tracked.opencode_go_keys.push(key("second", 20));
    for surface in surfaces {
        assert_eq!(lists(&tracked, &all_visible(), surface), 1);
        assert_eq!(lanes(&tracked, &all_visible(), surface), 0);
    }

    // The card has its own switches: hiding it keeps the lanes, but now one
    // set per key, and each surface follows its own column.
    let hidden = visibility_with("opencode-go.keys", false, false);
    for surface in surfaces {
        assert_eq!(lists(&tracked, &hidden, surface), 0);
        assert_eq!(key_headings(&tracked, &hidden, surface), 2);
        // Three lanes per key and no aggregate monthly left over.
        assert_eq!(lanes(&tracked, &hidden, surface), 6);
    }
    // The quota switches choose the per-key columns too.
    let mut session_only = hidden.clone();
    session_only.set_brick("opencode-go.weekly", false, false);
    for surface in surfaces {
        assert_eq!(lanes(&tracked, &session_only, surface), 4);
    }

    // A failed key keeps its heading and reason, and contributes no lanes.
    let mut mixed = tracked.clone();
    mixed.opencode_go_keys[1].error = Some("OpenCode Go returned HTTP 401".into());
    for surface in surfaces {
        assert_eq!(key_headings(&mixed, &hidden, surface), 2);
        assert_eq!(heading_errors(&mixed, &hidden, surface), vec![false, true]);
        assert_eq!(lanes(&mixed, &hidden, surface), 3);
    }
    // A window the key does not report is not a lane either.
    let mut sparse = tracked.clone();
    sparse.opencode_go_keys[0].weekly = LimitWindow::default();
    for surface in surfaces {
        assert_eq!(lanes(&sparse, &hidden, surface), 5);
    }
    let home_only = visibility_with("opencode-go.keys", true, false);
    assert_eq!(lists(&tracked, &home_only, PopupSurface::HomeTab), 1);
    assert_eq!(lists(&tracked, &home_only, PopupSurface::ProviderTab), 0);

    // One healthy key already has its ordinary cards.
    let mut single = RateLimits::default();
    single.opencode_go_keys.push(key("only", 10));
    for surface in surfaces {
        assert_eq!(lists(&single, &all_visible(), surface), 0);
    }

    // A failing key stays visible even when it is the only one.
    let mut failing = RateLimits::default();
    failing.opencode_go_keys.push(OpenCodeGoKeySnapshot {
        id: "only".into(),
        error: Some("OpenCode Go API returned HTTP 401".into()),
        ..OpenCodeGoKeySnapshot::default()
    });
    for surface in surfaces {
        assert_eq!(lists(&failing, &all_visible(), surface), 1);
    }
}

#[test]
fn account_heading_prefers_the_instance_name_over_the_login() {
    use crate::ui::popup_window::model::account_heading;
    assert_eq!(
        account_heading(Some("Work".into()), Some("work@example.com")).as_deref(),
        Some("Work")
    );
    assert_eq!(
        account_heading(Some("Work".into()), None).as_deref(),
        Some("Work")
    );
    assert_eq!(
        account_heading(None, Some("ada@example.com")).as_deref(),
        Some("ada@example.com")
    );
    assert_eq!(account_heading(None, Some("  ")), None);
}

#[test]
fn duplicate_account_names_keep_separate_heading_identities() {
    let limits = RateLimits {
        openrouter_accounts: ["account-a", "account-b"]
            .into_iter()
            .map(|id| OpenRouterAccountSnapshot {
                id: id.into(),
                name: "Production".into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    for surface in [PopupSurface::HomeTab, PopupSurface::ProviderTab] {
        let cards = test_cards(
            ProviderKind::OpenRouter,
            true,
            &limits,
            &all_visible(),
            surface,
            true,
            false,
            true,
        );
        let headings = cards
            .iter()
            .flat_map(Card::nested)
            .filter_map(|card| match card {
                Card::AccountHeading { id, name, .. } => Some((*id, *name)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            headings,
            vec![("account-a", "Production"), ("account-b", "Production")]
        );
    }
}

#[test]
fn two_columns_only_widen_home_and_usage_for_every_provider() {
    for enabled in [false, true] {
        assert_eq!(PopupView::Home.uses_two_columns(enabled), enabled);
        assert_eq!(PopupView::Usage.uses_two_columns(enabled), enabled);
        for provider in ProviderKind::ALL {
            assert!(!PopupView::Provider(provider.into()).uses_two_columns(enabled));
            assert!(!PopupView::Group(provider).uses_two_columns(enabled));
        }
    }
}

#[test]
fn freebuff_has_the_same_daily_limit_and_wallet_on_home_and_provider_tab() {
    let limits = RateLimits {
        primary: LimitWindow {
            used_percent: Some(40),
            duration_minutes: Some(24 * 60),
            ..LimitWindow::default()
        },
        credits: crate::quota::limits::Credits {
            has_credits: true,
            balance: Some("2.4".into()),
            ..Default::default()
        },
        ..RateLimits::default()
    };
    for surface in [PopupSurface::HomeTab, PopupSurface::ProviderTab] {
        let cards = test_cards(
            ProviderKind::Freebuff,
            true,
            &limits,
            &all_visible(),
            surface,
            true,
            true,
            true,
        );
        assert!(cards.iter().any(|card| matches!(card,
            Card::Limit { title, window, .. }
                if title == &crate::i18n::tr("freebuff-daily-hours").to_uppercase()
                && window.used_percent == Some(40)
        )));
        assert!(cards.iter().any(|card| matches!(card,
            Card::Credits { title, value }
                if *title == crate::i18n::tr("freebuff-wallet")
                && value == &crate::i18n::format("hours-h", &[("hours", "2.4".into())])
        )));
    }
}

#[test]
fn copilot_free_shows_both_premium_and_chat_cards() {
    let limits = RateLimits {
        plan_type: Some("Copilot Free".into()),
        primary: LimitWindow {
            used_percent: Some(25),
            ..LimitWindow::default()
        },
        secondary: LimitWindow {
            used_percent: Some(30),
            ..LimitWindow::default()
        },
        ..RateLimits::default()
    };
    let cards = test_cards(
        ProviderKind::Copilot,
        true,
        &limits,
        &all_visible(),
        PopupSurface::ProviderTab,
        true,
        false,
        true,
    );
    assert!(cards.iter().any(|card| matches!(
        card,
        Card::Limit { title, window, .. }
            if title == &crate::i18n::tr("premium-requests").to_uppercase()
            && window.used_percent == Some(25)
    )));
    assert!(cards.iter().any(|card| matches!(
        card,
        Card::Limit { title, window, .. }
            if title == &crate::i18n::tr("chat").to_uppercase()
            && window.used_percent == Some(30)
    )));
}

#[test]
fn pager_slides_clear_both_pages_for_every_compact_and_wide_view_pair() {
    let views = std::iter::once(PopupView::Home)
        .chain([PopupView::Usage, PopupView::Threads])
        .chain(
            ProviderKind::ALL
                .into_iter()
                .map(|provider| PopupView::Provider(provider.into())),
        )
        .chain(ProviderKind::ALL.into_iter().map(PopupView::Group))
        .collect::<Vec<_>>();
    for two_columns in [false, true] {
        for &from in &views {
            for &to in &views {
                let width_for = |view: PopupView| {
                    if view.uses_two_columns(two_columns) {
                        popup::POPUP_WIDE_WIDTH
                    } else {
                        popup::POPUP_WIDTH
                    }
                };
                let width = pager_slide_width(from, to, two_columns);
                for direction in [PagerDirection::Forward, PagerDirection::Backward] {
                    let incoming = direction.incoming_offset(width);
                    let outgoing = direction.outgoing_offset(width);
                    assert_eq!(incoming, -outgoing);
                    assert!(incoming.abs() >= width_for(to) as f32);
                    assert!(outgoing.abs() >= width_for(from) as f32);
                    assert_eq!(
                        outgoing.is_sign_negative(),
                        direction == PagerDirection::Forward
                    );
                }
            }
        }
    }
}

/// Every primary plus a second Claude and a second Codex instance, placed
/// right after their drivers' primaries.
pub(crate) fn instance_fixture() -> Settings {
    let mut settings = Settings::default();
    let mut claude = ProviderInstance::new(ProviderKind::Claude, "Work");
    claude.id = "claude-work".into();
    settings.add_instance(claude);
    let mut codex = ProviderInstance::new(ProviderKind::Codex, "Personal");
    codex.id = "codex-personal".into();
    settings.add_instance(codex);
    settings
}

#[test]
fn hiding_the_threads_tab_keeps_the_page_and_monitor_available() {
    use crate::usage::live::{Session, Snapshot};

    let mut settings = instance_fixture();
    settings.usage_stats_enabled = true;
    for instance in &mut settings.instances {
        instance.enabled = instance.driver == ProviderKind::Codex;
        instance.usage_stats = true;
    }
    let mut ui = ui_from(&settings);
    let mut sessions = Snapshot::new();
    assert!(ui.show_threads_tab(&sessions));
    let sources = |ui: &UiState| {
        ui.thread_sources()
            .map(ProviderInstance::provider_id)
            .collect::<Vec<_>>()
    };
    let providers = sources(&ui);
    assert_eq!(providers.len(), 2);
    settings.hide_empty_threads_tab = true;
    ui.set_settings(settings.clone());
    assert!(!ui.show_threads_tab(&sessions));
    assert!(ui.threads_available());
    assert_eq!(sources(&ui), providers);
    sessions.insert(providers[0], Vec::new());
    sessions.insert(
        providers[1],
        vec![Session {
            id: "active".into(),
            title: None,
            started: chrono::Utc::now(),
            project: None,
            model: None,
        }],
    );
    assert!(ui.show_threads_tab(&sessions));
    let active = sessions.remove(&providers[1]).unwrap();
    assert!(!ui.show_threads_tab(&sessions));
    sessions.insert(providers[1], active);
    settings.show_active_threads_tab = false;
    ui.set_settings(settings.clone());
    assert!(!ui.show_threads_tab(&sessions));
    assert!(ui.threads_available());
    assert_eq!(sources(&ui), providers);
    for show in [false, true] {
        settings.active_threads_enabled = false;
        settings.show_active_threads_tab = show;
        ui.set_settings(settings.clone());
        assert!(sources(&ui).is_empty());
        assert!(!ui.show_threads_tab(&sessions));
        assert!(!ui.threads_available());
        settings.active_threads_enabled = true;
        ui.set_settings(settings.clone());
        assert_eq!(sources(&ui), providers);
        assert_eq!(ui.show_threads_tab(&sessions), show);
    }
}

#[test]
fn threads_follow_usage_and_enabled_supported_instances() {
    let mut settings = instance_fixture();
    settings.usage_stats_enabled = true;
    for instance in &mut settings.instances {
        instance.enabled = true;
        instance.usage_stats = true;
    }
    let ui = ui_from(&settings);
    for kind in ProviderKind::ALL {
        let count = ui.thread_sources().filter(|i| i.driver == kind).count();
        let expected = if matches!(
            kind,
            ProviderKind::Codex
                | ProviderKind::Claude
                | ProviderKind::Antigravity
                | ProviderKind::Cursor
        ) {
            ui.enabled_instances_of(kind).len()
        } else {
            0
        };
        assert_eq!(count, expected, "{kind:?}");
    }
    assert!(PopupView::Usage.order(&[]) < PopupView::Threads.order(&[]));
    let tab = PopupView::Provider(id(ProviderKind::Codex));
    assert!(PopupView::Threads.order(&[tab]) < tab.order(&[tab]));
    settings.usage_stats_enabled = false;
    assert_eq!(ui_from(&settings).thread_sources().count(), 0);
    settings.usage_stats_enabled = true;
    for instance in &mut settings.instances {
        if crate::usage::live::DRIVERS.contains(&instance.driver) {
            if instance.is_primary() {
                instance.enabled = false;
            } else {
                instance.usage_stats = false;
            }
        }
    }
    assert_eq!(ui_from(&settings).thread_sources().count(), 0);
}

#[test]
fn every_enabled_instance_combination_has_matching_tabs() {
    let mut base = instance_fixture();
    base.add_instance(ProviderInstance::new(ProviderKind::Antigravity, "Work"));
    let count = base.instances.len();
    for mask in crate::providers::instances::test_masks(count) {
        let mut settings = base.clone();
        for (index, instance) in settings.instances.iter_mut().enumerate() {
            instance.enabled = mask & (1 << index) != 0;
        }
        let enabled = settings.enabled_providers();
        for mode in PopupTabMode::ALL.iter().copied() {
            settings.popup_tab_mode = mode;
            let ui = ui_from(&settings);
            let tabs = provider_tabs(&ui);
            // Tab identities never repeat, so no slot can reuse another
            // tab's icon, badge or label.
            let keys = tabs.iter().map(|tab| tab.key()).collect::<HashSet<_>>();
            assert_eq!(keys.len(), tabs.len(), "mask={mask} {mode:?}");
            // Every enabled instance is shown by exactly one tab, and the
            // tab points at that instance's own snapshot.
            for provider in &enabled {
                let showing = tabs
                    .iter()
                    .filter(|tab| tab_members(&ui.settings.instances, **tab).contains(provider))
                    .count();
                assert_eq!(showing, 1, "mask={mask} {mode:?} {provider:?}");
                let tab = tab_for_provider(&ui, *provider).unwrap();
                assert!(tab_members(&ui.settings.instances, tab).contains(provider));
            }
            let members = tabs
                .iter()
                .flat_map(|tab| tab_members(&ui.settings.instances, *tab))
                .collect::<Vec<_>>();
            assert_eq!(members.len(), enabled.len());
            for tab in &tabs {
                match tab {
                    PopupView::Provider(provider) => {
                        assert!(enabled.contains(provider));
                        if mode.is_grouped() {
                            assert_eq!(ui.enabled_instances_of(provider.kind()).len(), 1);
                        }
                    }
                    PopupView::Group(driver) => {
                        assert_eq!(mode, PopupTabMode::GroupedStacked);
                        assert!(ui.enabled_instances_of(*driver).len() > 1);
                        assert_eq!(
                            tab_members(&ui.settings.instances, *tab),
                            ui.enabled_instances_of(*driver)
                        );
                    }
                    PopupView::Accounts(anchor) => {
                        assert_eq!(mode, PopupTabMode::GroupedSwitcher);
                        let members = tab_members(&ui.settings.instances, *tab);
                        assert!(members.len() > 1);
                        assert_eq!(members[0], *anchor);
                        assert_eq!(members, ui.enabled_instances_of(anchor.kind()));
                    }
                    PopupView::Home | PopupView::Usage | PopupView::Threads => {
                        panic!("not a provider tab")
                    }
                }
            }
            if mode == PopupTabMode::Separate {
                assert_eq!(
                    tabs,
                    enabled
                        .iter()
                        .map(|provider| PopupView::Provider(*provider))
                        .collect::<Vec<_>>()
                );
            }
            assert_eq!(
                show_provider_tabs(&ui.settings),
                tabs.len() > 1 || matches!(tabs.first(), Some(PopupView::Accounts(_)))
            );
            // Tabs keep the shared instance order.
            assert!(
                tabs.windows(2)
                    .all(|pair| pair[0].order(&tabs) < pair[1].order(&tabs))
            );
        }
    }
}

#[test]
fn named_accounts_exclude_work_and_keep_separate_driver_scopes() {
    let mut settings = instance_fixture();
    for instance in &mut settings.instances {
        instance.enabled = matches!(instance.driver, ProviderKind::Codex | ProviderKind::Claude);
        if instance.enabled && instance.id != "claude-work" {
            instance.account_group = "Personal".into();
        }
    }
    let work = ProviderId::new(ProviderKind::Claude, "claude-work");
    let personal = ProviderId::new(ProviderKind::Codex, "codex-personal");
    let main = id(ProviderKind::Codex);
    for mode in PopupTabMode::ALL.iter().copied() {
        settings.popup_tab_mode = mode;
        let ui = ui_from(&settings);
        let group = PopupView::Accounts(main);
        assert_eq!(provider_tabs(&ui).len(), 3);
        assert_eq!(tab_for_provider(&ui, work), Some(PopupView::Provider(work)));
        assert_eq!(tab_for_provider(&ui, personal), Some(group));
        assert_eq!(
            tab_members(&settings.instances, group),
            vec![main, personal]
        );
        assert_eq!(visible_home_widgets(&ui.settings, false).len(), 3);
    }
    let mut second = ProviderInstance::new(ProviderKind::Codex, "Team");
    second.account_group = "Team".into();
    let team = settings.add_instance(second);
    let ui = ui_from(&settings);
    // A single-account group renders as a normal Provider tab without Overview.
    assert_eq!(tab_for_provider(&ui, team), Some(PopupView::Provider(team)));
    assert_eq!(
        tab_members(&settings.instances, PopupView::Accounts(main)),
        vec![main, personal]
    );
    settings.instance_mut(main).unwrap().enabled = false;
    let ui = ui_from(&settings);
    assert_eq!(
        tab_for_provider(&ui, personal),
        Some(PopupView::Provider(personal))
    );
    assert_eq!(tab_for_provider(&ui, main), None);
}

#[test]
fn shared_group_defaults_standalone_opt_out_and_independent_home_widgets() {
    let mut settings = Settings::default();
    let main = id(ProviderKind::Codex);
    settings.instance_mut(main).unwrap().enabled = true;
    let backup = settings.add_instance(ProviderInstance::new(ProviderKind::Codex, "Backup"));
    let mut work_inst = ProviderInstance::new(ProviderKind::Codex, "Work");
    work_inst.standalone = true;
    let work = settings.add_instance(work_inst);

    let ui = ui_from(&settings);
    let shared_tab = PopupView::Accounts(main);
    assert_eq!(
        provider_tabs(&ui),
        vec![shared_tab, PopupView::Provider(work)]
    );
    assert_eq!(
        tab_members(&settings.instances, shared_tab),
        vec![main, backup]
    );

    let group_widget = HomeWidgetId::group(ProviderKind::Codex, None);
    let visible = visible_home_widgets(&ui.settings, false);
    assert_eq!(
        visible,
        vec![group_widget.clone(), HomeWidgetId::provider(work)]
    );

    // Individual accounts can be shown on Home alongside the group overview.
    settings
        .instance_mut(backup)
        .unwrap()
        .show_individually_on_home = true;
    let ui = ui_from(&settings);
    let visible = visible_home_widgets(&ui.settings, false);
    assert!(visible.contains(&group_widget));
    assert!(visible.contains(&HomeWidgetId::provider(backup)));
    assert!(visible.contains(&HomeWidgetId::provider(work)));

    // Hiding the group overview leaves individual accounts intact.
    settings.set_group_show_on_home(ProviderKind::Codex, None, false);
    let ui = ui_from(&settings);
    let visible = visible_home_widgets(&ui.settings, false);
    assert!(!visible.contains(&group_widget));
    assert!(visible.contains(&HomeWidgetId::provider(backup)));
    assert!(visible.contains(&HomeWidgetId::provider(work)));
}

#[test]
fn grouped_tab_selection_falls_back_to_the_first_enabled_member() {
    let mut settings = instance_fixture();
    for instance in &mut settings.instances {
        instance.enabled = instance.driver == ProviderKind::Claude;
    }
    settings.popup_tab_mode = PopupTabMode::GroupedSwitcher;
    let work = ProviderId::new(ProviderKind::Claude, "claude-work");
    let ui = ui_from(&settings);
    assert_eq!(
        provider_tabs(&ui),
        vec![PopupView::Accounts(id(ProviderKind::Claude))]
    );
    assert_eq!(
        selected_group_member(&ui, ProviderKind::Claude),
        Some(id(ProviderKind::Claude))
    );
    assert_eq!(
        tab_for_provider(&ui, work),
        Some(PopupView::Accounts(id(ProviderKind::Claude)))
    );
    settings
        .grouped_tab_selection
        .insert("claude".into(), "claude-work".into());
    assert_eq!(
        selected_group_member(&ui_from(&settings), ProviderKind::Claude),
        Some(work)
    );
    let anchor = id(ProviderKind::Claude);
    let restored = |settings: &Settings| {
        saved_account_selection(
            settings,
            anchor,
            &tab_members(&settings.instances, PopupView::Accounts(anchor)),
        )
    };
    assert_eq!(restored(&settings), Some(work));
    settings.set_enabled(work, false);
    assert_eq!(restored(&settings), None);
    let ui = ui_from(&settings);
    assert_eq!(
        selected_group_member(&ui, ProviderKind::Claude),
        Some(id(ProviderKind::Claude))
    );
    // One enabled instance is unaffected by grouping.
    assert_eq!(
        provider_tabs(&ui),
        vec![PopupView::Provider(id(ProviderKind::Claude))]
    );
}

#[test]
fn grouped_tabs_reorder_as_blocks_and_keep_disabled_slots() {
    let mut settings = instance_fixture();
    for instance in &mut settings.instances {
        instance.enabled = matches!(instance.driver, ProviderKind::Claude | ProviderKind::Cursor);
    }
    settings.popup_tab_mode = PopupTabMode::GroupedStacked;
    let ui = ui_from(&settings);
    let tabs = provider_tabs(&ui);
    let cursor = PopupView::Provider(id(ProviderKind::Cursor));
    let claude = PopupView::Group(ProviderKind::Claude);
    assert_eq!(tabs, vec![claude, cursor]);
    let order = reordered_instance_ids(&ui.settings.instances, &tabs, cursor, claude).unwrap();
    let mut reordered = settings.clone();
    reordered.apply_instance_order(&order);
    let ids = reordered
        .instances
        .iter()
        .map(|instance| instance.id.as_str())
        .collect::<Vec<_>>();
    let position = |id: &str| ids.iter().position(|item| *item == id).unwrap();
    assert!(position("cursor") < position("claude"));
    assert_eq!(position("claude-work"), position("claude") + 1);
    // Disabled instances keep their slots.
    for (index, instance) in settings.instances.iter().enumerate() {
        if !instance.enabled {
            assert_eq!(ids[index], instance.id);
        }
    }
    assert_eq!(provider_tabs(&ui_from(&reordered)), vec![cursor, claude]);
    assert!(reordered_instance_ids(&ui.settings.instances, &tabs, claude, claude).is_none());

    let by_id = |id: &str| {
        settings
            .instances
            .iter()
            .find(|instance| instance.id == id)
            .unwrap()
            .clone()
    };
    let instances = ["claude", "claude-work", "codex", "cursor"].map(by_id);
    assert_eq!(
        reordered_instance_ids(&instances, &tabs, cursor, claude).unwrap(),
        ["cursor", "claude", "codex", "claude-work"]
    );
}

#[test]
fn home_instances_move_independently_and_restore_hidden_positions() {
    let mut settings = instance_fixture();
    for instance in &mut settings.instances {
        instance.enabled = matches!(instance.driver, ProviderKind::Claude | ProviderKind::Cursor);
    }
    let work_id = ProviderId::new(ProviderKind::Claude, "claude-work");
    settings
        .instance_mut(work_id)
        .unwrap()
        .show_individually_on_home = true;
    let primary = HomeWidgetId::provider(id(ProviderKind::Claude));
    let work = HomeWidgetId("claude-work".into());
    let group = HomeWidgetId::group(ProviderKind::Claude, None);
    let cursor = HomeWidgetId::provider(id(ProviderKind::Cursor));
    let mut ui = ui_from(&settings);
    assert_ne!(primary, work);
    let initial = home_widget_order(&ui.settings);
    let visible = visible_home_widgets(&ui.settings, false);
    assert!(visible.contains(&work));
    assert!(visible.contains(&group));
    assert!(initial.contains(&primary));
    assert!(!visible.contains(&primary));
    let group_was_right = home_widget_right_column(&ui.settings, false).contains(&group);
    let (order, right) = home_widget_drop_layout(&ui, &work, &cursor, Some(1), false).unwrap();
    assert_eq!(
        order.iter().position(|w| w == &primary),
        initial.iter().position(|w| w == &primary)
    );
    assert_eq!(
        order.iter().position(|w| w == &group),
        initial.iter().position(|w| w == &group)
    );
    assert!(right.contains(&work));
    assert_eq!(right.contains(&group), group_was_right);
    settings.popup_home_order = order;
    settings.popup_home_right_column = Some(right);
    let restored: Settings = toml::from_str(&toml::to_string(&settings).unwrap()).unwrap();
    assert_eq!(restored.popup_home_order, settings.popup_home_order);
    ui = ui_from(&restored);
    // Hiding an individual account from a group keeps its slot.
    settings
        .instance_mut(work_id)
        .unwrap()
        .show_individually_on_home = false;
    ui.set_settings(settings.clone());
    assert!(!visible_home_widgets(&ui.settings, false).contains(&work));
    let hidden_slot = home_widget_order(&ui.settings)
        .iter()
        .position(|w| w == &work)
        .unwrap();
    let (order, _) = home_widget_drop_layout(&ui, &group, &cursor, None, false).unwrap();
    assert_eq!(order.iter().position(|w| w == &work), Some(hidden_slot));
    settings.popup_home_order = order;
    settings
        .instance_mut(work_id)
        .unwrap()
        .show_individually_on_home = true;
    ui.set_settings(settings.clone());
    assert!(visible_home_widgets(&ui.settings, false).contains(&work));
    assert!(home_widget_right_column(&ui.settings, false).contains(&work));
}

#[test]
fn new_instances_join_home_after_their_driver() {
    let mut settings = Settings::default();
    settings.set_enabled(id(ProviderKind::Claude), true);
    settings.set_enabled(id(ProviderKind::Cursor), true);
    let ui = ui_from(&settings);
    settings.popup_home_order = home_widget_order(&ui.settings);
    let mut work = ProviderInstance::new(ProviderKind::Claude, "Work");
    work.id = "claude-work".into();
    settings.add_instance(work);
    let ui = ui_from(&settings);
    let order = home_widget_order(&ui.settings);
    let claude = order
        .iter()
        .position(|w| w == &HomeWidgetId::provider(id(ProviderKind::Claude)))
        .unwrap();
    let group = HomeWidgetId::group(ProviderKind::Claude, None);
    assert_eq!(order[claude + 1], group);
    assert_eq!(order[claude + 2], HomeWidgetId("claude-work".into()));
    let visible = visible_home_widgets(&ui.settings, false);
    assert_eq!(visible.len(), 2);
    assert!(visible.contains(&group));
    assert!(visible.contains(&HomeWidgetId::provider(id(ProviderKind::Cursor))));
    assert!(!visible.contains(&HomeWidgetId("claude-work".into())));
    assert_eq!(
        home_widget_right_column(&ui.settings, false),
        [visible[1].clone()]
    );
    let legacy: Settings = toml::from_str("version = 39\n").unwrap();
    assert!(legacy.popup_home_order.is_empty());
    assert!(legacy.popup_home_right_column.is_none());
}

#[test]
fn popup_first_frame_excludes_openrouter_usage_without_a_management_key() {
    let mut settings = Settings::default();
    settings.set_usage_stats_provider_enabled(id(ProviderKind::Claude), false);
    // The raw preference may still include OpenRouter. The first render must
    // use the same effective filter as live updates.
    assert!(settings.usage_stats_provider_enabled(id(ProviderKind::OpenRouter)));
    let initial = ui_from(&settings);
    assert!(!initial.usage_stats_provider_enabled(id(ProviderKind::OpenRouter)));
    assert!(!initial.usage_stats_provider_enabled(id(ProviderKind::Claude)));
    assert!(initial.usage_stats_provider_enabled(id(ProviderKind::Codex)));
}

#[test]
fn cloud_credit_balances_use_dollars_and_expired_or_locked_credits_have_no_progress() {
    let now = Utc::now();
    let mut window = LimitWindow {
        used_percent: Some(1),
        resets_at: Some(now + ChronoDuration::days(1)),
        ..Default::default()
    };
    let mut credits = crate::quota::limits::CloudSessionCredits {
        limit_dollars: 100.0,
        used_dollars: 1.0,
        remaining_dollars: 99.0,
        locked: false,
    };
    assert_eq!(
        cloud_session_credits_presentation(&window, Some(&credits), false, now),
        ("$99.00 of $100.00 left".into(), 99.0, true)
    );
    assert_eq!(
        cloud_session_credits_presentation(&window, Some(&credits), true, now),
        ("$1.00 of $100.00 used".into(), 1.0, true)
    );
    assert_eq!(
        cloud_session_credits_presentation(&window, None, false, now).0,
        "99% left"
    );
    credits.locked = true;
    assert_eq!(
        cloud_session_credits_presentation(&window, Some(&credits), false, now),
        ("Unavailable".into(), 0.0, false)
    );
    window.resets_at = Some(now);
    assert_eq!(
        cloud_session_credits_presentation(&window, Some(&credits), false, now),
        ("Expired".into(), 0.0, false)
    );
}

#[test]
fn login_notices_offer_sign_in_only_where_minibar_can_sign_in() {
    let now = Utc::now();
    let claude = ProviderInstance::new(ProviderKind::Claude, "Work");
    let openrouter = ProviderInstance::new(ProviderKind::OpenRouter, "Keys");
    let fine = RateLimits::default();
    let expiring = RateLimits {
        login_expires_at: Some(now + chrono::Duration::hours(30)),
        ..RateLimits::default()
    };
    let later = RateLimits {
        login_expires_at: Some(now + chrono::Duration::days(10)),
        ..RateLimits::default()
    };
    let lost = "Claude no longer accepts this login. Use Sign in for this instance in Settings > Providers.";

    assert_eq!(
        model::login_notice(&claude, Some(lost), &fine, now),
        Some(model::LoginNotice::SignInNeeded)
    );
    assert_eq!(
        model::login_notice(
            &claude,
            Some("The request timed out. Try refreshing again."),
            &expiring,
            now
        ),
        None
    );
    assert_eq!(
        model::login_notice(&claude, None, &expiring, now),
        Some(model::LoginNotice::Expiring { days_left: 2 })
    );
    assert_eq!(model::login_notice(&claude, None, &later, now), None);
    let app = ProviderInstance::primary(ProviderKind::Claude);
    assert_eq!(model::login_notice(&app, Some(lost), &expiring, now), None);
    assert_eq!(model::login_notice(&claude, None, &fine, now), None);
    assert_eq!(
        model::login_notice(
            &openrouter,
            Some("Authentication failed. Sign in again or update the provider key."),
            &fine,
            now
        ),
        None
    );
}

#[test]
fn announced_reset_rows_track_reception_per_instance() {
    use crate::quota::reset_detection::{AnnouncedReset, ResetKind, ResetTiming};
    let now = Utc.with_ymd_and_hms(2026, 10, 23, 12, 0, 0).unwrap();
    let codex = id(ProviderKind::Codex);
    let other = ProviderId::new(ProviderKind::Codex, "codex-work");
    let reset = |id: &str, kind, hours: i64| AnnouncedReset {
        id: id.into(),
        kind,
        timing: ResetTiming::Exact,
        source_url: None,
        label: None,
        reset_at: now + ChronoDuration::hours(hours),
        not_before: None,
        received: Default::default(),
    };
    let mut resets = vec![
        reset("long-missed", ResetKind::Forced, -72),
        reset("superseded", ResetKind::Forced, -30),
        reset("missed-banked", ResetKind::Banked, -20),
        reset("received", ResetKind::Forced, -2),
        reset("upcoming", ResetKind::Forced, 3),
    ];
    resets[3]
        .received
        .insert(codex.id().to_owned(), now - ChronoDuration::minutes(10));

    let phases = |provider| {
        visible_announced_resets(&resets, provider, now)
            .into_iter()
            .map(|row| (row.reset.id.as_str(), row.phase))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        phases(codex),
        [
            ("missed-banked", AnnouncedResetPhase::Missed),
            (
                "received",
                AnnouncedResetPhase::Received(now - ChronoDuration::minutes(10))
            ),
            ("upcoming", AnnouncedResetPhase::Upcoming),
        ]
    );
    assert_eq!(
        phases(other),
        [
            ("superseded", AnnouncedResetPhase::Missed),
            ("missed-banked", AnnouncedResetPhase::Missed),
            ("received", AnnouncedResetPhase::Missed),
        ]
    );
}
#[test]
fn action_bar_visibility_setting_only_controls_the_regular_popup() {
    for floating in [false, true] {
        for shown in [false, true] {
            let settings = Settings {
                popup_floating: floating,
                show_popup_action_bar: shown,
                ..Settings::default()
            };
            let mut ui = ui_from(&settings);
            assert_eq!(ui.settings.popup_floating, floating);
            assert_eq!(ui.compact_bar_visible(), floating || shown);
            let updated = Settings {
                popup_floating: !floating,
                show_popup_action_bar: !shown,
                ..settings
            };
            ui.set_settings(updated);
            assert_eq!(ui.settings.popup_floating, !floating);
            assert_eq!(ui.settings.show_popup_action_bar, !shown);
            assert_eq!(ui.compact_bar_visible(), !floating || !shown);
        }
    }
}

#[test]
fn weekly_history_is_an_independent_per_instance_brick() {
    let kind = ProviderKind::Codex;
    let mut limits = plan_limits("plus");
    limits.sampled_at = Utc::now();
    limits.secondary.resets_at = Some(limits.sampled_at + chrono::Duration::days(3));
    limits.quota_history = crate::quota::history::record(kind, &RateLimits::default(), &limits);
    let brick = crate::providers::registry::history_brick_id(kind);
    let shown = |visibility: &PopupVisibility, surface| {
        test_cards(kind, true, &limits, visibility, surface, true, false, false)
            .iter()
            .any(|card| matches!(card, Card::QuotaHistory { .. }))
    };
    let mut visibility = all_visible();
    assert!(shown(&visibility, PopupSurface::ProviderTab));
    assert!(!shown(&visibility, PopupSurface::HomeTab));
    assert!(
        !test_cards(
            kind,
            true,
            &limits,
            &visibility,
            PopupSurface::HomeTab,
            false,
            false,
            false
        )
        .iter()
        .any(|card| matches!(card, Card::QuotaHistory { .. }))
    );
    visibility.set_instance_brick("other", &brick, true, false);
    assert!(!shown(&visibility, PopupSurface::HomeTab));
    visibility.set_instance_brick(id(kind).id(), &brick, true, false);
    assert!(shown(&visibility, PopupSurface::HomeTab));
    assert!(!shown(&visibility, PopupSurface::ProviderTab));
}

#[test]
fn quota_history_card_collects_session_weekly_and_additional_series_per_provider() {
    use crate::providers::registry::{
        ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
        CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID, COMMAND_CODE_MONTHLY_LIMIT_ID,
    };
    use crate::quota::history::{
        ANTIGRAVITY_GEMINI_SESSION_SERIES_ID, ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID,
        SESSION_SERIES_ID, WEEKLY_SERIES_ID, additional_series_id, opencode_go_key_monthly_id,
        opencode_go_key_session_id,
    };
    use crate::quota::limits::{AdditionalLimit, GPT_RESERVE_LIMIT_ID, OpenCodeGoKeySnapshot};

    let now = Utc::now();
    let window_5h = LimitWindow {
        used_percent: Some(25),
        resets_at: Some(now + chrono::Duration::hours(3)),
        duration_minutes: Some(300),
    };
    let window_7d = LimitWindow {
        used_percent: Some(40),
        resets_at: Some(now + chrono::Duration::days(4)),
        duration_minutes: Some(10080),
    };
    let window_30d = LimitWindow {
        used_percent: Some(55),
        resets_at: Some(now + chrono::Duration::days(20)),
        duration_minutes: Some(43200),
    };
    let history_ids = |kind: ProviderKind, limits: &RateLimits| -> Vec<String> {
        let cards = test_cards(
            kind,
            true,
            limits,
            &all_visible(),
            PopupSurface::ProviderTab,
            true,
            false,
            false,
        );
        let history_cards: Vec<_> = cards
            .iter()
            .filter_map(|card| match card {
                Card::QuotaHistory { series, .. } => Some(series),
                _ => None,
            })
            .collect();
        assert_eq!(history_cards.len(), 1);
        history_cards[0]
            .iter()
            .map(|entry| entry.id.to_owned())
            .collect()
    };

    // Codex: 2 series without Luna Reserve, 3 with Luna Reserve.
    let mut codex = RateLimits {
        sampled_at: now,
        primary: window_5h.clone(),
        secondary: window_7d.clone(),
        ..Default::default()
    };
    codex.quota_history =
        crate::quota::history::record(ProviderKind::Codex, &RateLimits::default(), &codex);
    assert_eq!(
        history_ids(ProviderKind::Codex, &codex),
        [SESSION_SERIES_ID, WEEKLY_SERIES_ID]
    );
    codex.additional_limits.push(AdditionalLimit {
        id: GPT_RESERVE_LIMIT_ID.into(),
        title: "Luna Reserve".into(),
        window: window_5h.clone(),
    });
    codex.sampled_at = now + chrono::Duration::minutes(1);
    codex.quota_history =
        crate::quota::history::record(ProviderKind::Codex, &RateLimits::default(), &codex);
    assert_eq!(
        history_ids(ProviderKind::Codex, &codex),
        [
            SESSION_SERIES_ID.to_owned(),
            WEEKLY_SERIES_ID.to_owned(),
            additional_series_id(GPT_RESERVE_LIMIT_ID),
        ]
    );

    // Claude: excludes promotional cloud-session credits, keeps Fable.
    let mut claude = RateLimits {
        sampled_at: now,
        primary: window_5h.clone(),
        secondary: window_7d.clone(),
        additional_limits: vec![
            AdditionalLimit {
                id: "fable".into(),
                title: "Fable only".into(),
                window: window_7d.clone(),
            },
            AdditionalLimit {
                id: CLAUDE_CLOUD_SESSION_CREDITS_LIMIT_ID.into(),
                title: "Extra".into(),
                window: window_30d.clone(),
            },
        ],
        ..Default::default()
    };
    claude.quota_history =
        crate::quota::history::record(ProviderKind::Claude, &RateLimits::default(), &claude);
    assert_eq!(
        history_ids(ProviderKind::Claude, &claude),
        [
            SESSION_SERIES_ID.to_owned(),
            WEEKLY_SERIES_ID.to_owned(),
            additional_series_id("fable"),
        ]
    );

    // CommandCode: 3 series (session, weekly, monthly).
    let mut command_code = RateLimits {
        sampled_at: now,
        primary: window_5h.clone(),
        secondary: window_7d.clone(),
        additional_limits: vec![AdditionalLimit {
            id: COMMAND_CODE_MONTHLY_LIMIT_ID.into(),
            title: "Monthly".into(),
            window: window_30d.clone(),
        }],
        ..Default::default()
    };
    command_code.quota_history = crate::quota::history::record(
        ProviderKind::CommandCode,
        &RateLimits::default(),
        &command_code,
    );
    assert_eq!(
        history_ids(ProviderKind::CommandCode, &command_code),
        [
            SESSION_SERIES_ID.to_owned(),
            WEEKLY_SERIES_ID.to_owned(),
            additional_series_id(COMMAND_CODE_MONTHLY_LIMIT_ID),
        ]
    );

    // Antigravity: single card with all 4 pools.
    let mut ag = RateLimits {
        sampled_at: now,
        primary: window_5h.clone(),
        secondary: window_5h.clone(),
        additional_limits: vec![
            AdditionalLimit {
                id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                title: "Gemini weekly".into(),
                window: window_7d.clone(),
            },
            AdditionalLimit {
                id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                title: "Claude + GPT weekly".into(),
                window: window_7d.clone(),
            },
        ],
        ..Default::default()
    };
    ag.quota_history =
        crate::quota::history::record(ProviderKind::Antigravity, &RateLimits::default(), &ag);
    assert_eq!(
        history_ids(ProviderKind::Antigravity, &ag),
        [
            ANTIGRAVITY_GEMINI_SESSION_SERIES_ID,
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID,
            ANTIGRAVITY_THIRD_PARTY_SESSION_SERIES_ID,
            ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
        ]
    );

    // OpenCode Go: single key drops key prefix, multi-key prefixes labels on one card.
    let mut go_single = RateLimits {
        sampled_at: now,
        opencode_go_keys: vec![OpenCodeGoKeySnapshot {
            id: "k1".into(),
            local_name: Some("Primary".into()),
            rolling: window_5h.clone(),
            weekly: window_7d.clone(),
            monthly: None,
            ..Default::default()
        }],
        ..Default::default()
    };
    go_single.quota_history =
        crate::quota::history::record(ProviderKind::OpenCodeGo, &RateLimits::default(), &go_single);
    let single_entries = quota_history_series(ProviderKind::OpenCodeGo, &go_single);
    assert_eq!(
        single_entries.iter().map(|e| e.id).collect::<Vec<_>>(),
        [opencode_go_key_session_id("k1"), "k1".to_owned()]
    );
    assert!(!single_entries[0].label.contains("Primary"));

    let mut go_multi = RateLimits {
        sampled_at: now,
        opencode_go_keys: vec![
            OpenCodeGoKeySnapshot {
                id: "k1".into(),
                local_name: Some("Work".into()),
                rolling: window_5h.clone(),
                weekly: window_7d.clone(),
                monthly: Some(window_30d.clone()),
                ..Default::default()
            },
            OpenCodeGoKeySnapshot {
                id: "k2".into(),
                local_name: Some("Personal".into()),
                rolling: window_5h,
                weekly: window_7d,
                monthly: None,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    go_multi.quota_history =
        crate::quota::history::record(ProviderKind::OpenCodeGo, &RateLimits::default(), &go_multi);
    let multi_ids = history_ids(ProviderKind::OpenCodeGo, &go_multi);
    assert_eq!(
        multi_ids,
        [
            opencode_go_key_session_id("k1"),
            "k1".to_owned(),
            opencode_go_key_monthly_id("k1"),
            opencode_go_key_session_id("k2"),
            "k2".to_owned(),
        ]
    );
    let multi_entries = quota_history_series(ProviderKind::OpenCodeGo, &go_multi);
    assert!(multi_entries[0].label.starts_with("Work · "));
    assert!(multi_entries[3].label.starts_with("Personal · "));
}

fn reference_provider_tab_views(
    instances: &[ProviderInstance],
    mode: PopupTabMode,
) -> Vec<PopupView> {
    let enabled = instances
        .iter()
        .filter(|instance| instance.enabled)
        .collect::<Vec<_>>();
    let mut views = Vec::with_capacity(enabled.len());
    for instance in &enabled {
        let peers = enabled
            .iter()
            .filter(|other| instance.same_group(other))
            .collect::<Vec<_>>();
        let view = if peers.len() >= 2 {
            if instance.group_name().is_some() {
                PopupView::Accounts(peers[0].provider_id())
            } else {
                match mode {
                    PopupTabMode::GroupedSwitcher => PopupView::Accounts(peers[0].provider_id()),
                    PopupTabMode::GroupedStacked => PopupView::Group(instance.driver),
                    PopupTabMode::Separate => PopupView::Provider(instance.provider_id()),
                }
            }
        } else {
            PopupView::Provider(instance.provider_id())
        };
        if !views.contains(&view) {
            views.push(view);
        }
    }
    views
}

fn reference_in_multi_account_group(
    instances: &[ProviderInstance],
    instance: &ProviderInstance,
) -> bool {
    !instance.is_standalone()
        && instances
            .iter()
            .filter(|other| other.enabled && instance.same_group(other))
            .count()
            >= 2
}

fn assert_tabs_and_groups_match_reference(instances: &[ProviderInstance], label: &str) {
    for mode in PopupTabMode::ALL.iter().copied() {
        let actual = provider_tab_views(instances, mode);
        let expected = reference_provider_tab_views(instances, mode);
        assert_eq!(actual, expected, "{label} mode={mode:?}");
    }
    for (index, instance) in instances.iter().enumerate() {
        assert_eq!(
            in_multi_account_group(instances, instance),
            reference_in_multi_account_group(instances, instance),
            "{label} in_multi_account_group index={index} id={}",
            instance.id,
        );
    }
}

#[test]
fn provider_tab_views_and_multi_account_group_match_reference_on_edge_cases() {
    assert_tabs_and_groups_match_reference(&[], "empty");
    for mode in PopupTabMode::ALL.iter().copied() {
        assert!(provider_tab_views(&[], mode).is_empty());
    }

    // All disabled across shared, named and standalone.
    let mut all_disabled = vec![
        ProviderInstance::primary(ProviderKind::Codex),
        ProviderInstance::new(ProviderKind::Codex, "Disabled Shared"),
        ProviderInstance::new(ProviderKind::Codex, "Disabled Named A"),
        ProviderInstance::new(ProviderKind::Codex, "Disabled Named B"),
        ProviderInstance::new(ProviderKind::Claude, "Disabled Standalone"),
    ];
    all_disabled[2].account_group = "Team".into();
    all_disabled[3].account_group = "Team".into();
    all_disabled[4].standalone = true;
    for instance in &mut all_disabled {
        instance.enabled = false;
    }
    assert_tabs_and_groups_match_reference(&all_disabled, "all_disabled");

    // Disabled leading member, whitespace-trimmed named groups, standalone +
    // named precedence, single-member named group, and cross-driver scopes.
    let mut mixed = Vec::new();
    let mut disabled_lead = ProviderInstance::new(ProviderKind::Codex, "Lead Disabled");
    disabled_lead.enabled = false;
    mixed.push(disabled_lead);

    let mut whitespace_shared_a = ProviderInstance::new(ProviderKind::Codex, "WS Shared A");
    whitespace_shared_a.account_group = "   ".into();
    mixed.push(whitespace_shared_a);

    let mut whitespace_standalone = ProviderInstance::new(ProviderKind::Codex, "WS Standalone");
    whitespace_standalone.account_group = "\t ".into();
    whitespace_standalone.standalone = true;
    mixed.push(whitespace_standalone);

    let mut named_disabled = ProviderInstance::new(ProviderKind::Codex, "Named Disabled");
    named_disabled.account_group = "Alpha".into();
    named_disabled.enabled = false;
    mixed.push(named_disabled);

    let mut named_a = ProviderInstance::new(ProviderKind::Codex, "Named A");
    named_a.account_group = " Alpha ".into();
    named_a.standalone = true; // Named group overrides standalone.
    mixed.push(named_a);

    let mut named_other_driver = ProviderInstance::new(ProviderKind::Claude, "Claude Alpha");
    named_other_driver.account_group = "Alpha".into();
    mixed.push(named_other_driver);

    let mut shared_b = ProviderInstance::new(ProviderKind::Codex, "Shared B");
    shared_b.account_group.clear();
    mixed.push(shared_b);

    let mut named_b = ProviderInstance::new(ProviderKind::Codex, "Named B");
    named_b.account_group = "Alpha".into();
    mixed.push(named_b);

    let mut named_solo = ProviderInstance::new(ProviderKind::Codex, "Named Solo");
    named_solo.account_group = "Solo".into();
    mixed.push(named_solo);

    let mut disabled_solo = ProviderInstance::new(ProviderKind::Codex, "Disabled Solo");
    disabled_solo.account_group = "Solo".into();
    disabled_solo.enabled = false;
    mixed.push(disabled_solo);

    assert_tabs_and_groups_match_reference(&mixed, "mixed_edge_cases");
}

#[test]
fn provider_tab_views_cover_all_providers_pairs_inline_spill_and_resorting() {
    // Every provider driver: singletons, then interleaved pairs.
    let mut all_single: Vec<_> = ProviderKind::ALL
        .into_iter()
        .map(|kind| {
            let mut instance = ProviderInstance::primary(kind);
            instance.enabled = true;
            instance
        })
        .collect();
    assert_tabs_and_groups_match_reference(&all_single, "all_providers_single");

    let second_wave: Vec<_> = ProviderKind::ALL
        .into_iter()
        .map(|kind| ProviderInstance::new(kind, format!("{}-2", kind.id())))
        .collect();
    all_single.extend(second_wave);
    assert_tabs_and_groups_match_reference(&all_single, "all_providers_interleaved_pairs");

    // Named pairs spanning inline capacity (8) into HashMap spill (12+ groups),
    // interleaved with standalone, shared and disabled instances.
    let mut pairs = Vec::new();
    for group_index in 0..16 {
        let driver = ProviderKind::ALL[group_index % ProviderKind::ALL.len()];
        let mut first = ProviderInstance::new(driver, format!("g{group_index}-a"));
        first.account_group = format!("team-{group_index}");
        pairs.push(first);
    }
    let mut standalone = ProviderInstance::new(ProviderKind::Codex, "Standalone");
    standalone.standalone = true;
    pairs.push(standalone);
    pairs.push(ProviderInstance::new(ProviderKind::Codex, "Shared-1"));
    let mut disabled = ProviderInstance::new(ProviderKind::Codex, "Disabled-Mid");
    disabled.enabled = false;
    pairs.push(disabled);
    pairs.push(ProviderInstance::new(ProviderKind::Codex, "Shared-2"));
    // Add second member for even-numbered groups (pairs) and a 3rd for multiples of 4.
    for group_index in (0..16).step_by(2) {
        let driver = ProviderKind::ALL[group_index % ProviderKind::ALL.len()];
        let mut second = ProviderInstance::new(driver, format!("g{group_index}-b"));
        second.account_group = format!("team-{group_index}");
        pairs.push(second);
        if group_index % 4 == 0 {
            let mut third = ProviderInstance::new(driver, format!("g{group_index}-c"));
            third.account_group = format!("team-{group_index}");
            pairs.push(third);
        }
    }
    assert_tabs_and_groups_match_reference(&pairs, "named_pairs_spill_initial");

    // Re-sort via reverse, rotations, and tab drag reordering.
    let mut reversed = pairs.clone();
    reversed.reverse();
    assert_tabs_and_groups_match_reference(&reversed, "named_pairs_reversed");

    let mut rotated = pairs.clone();
    for step in [1, 7, 13] {
        rotated.rotate_left(step);
        assert_tabs_and_groups_match_reference(&rotated, &format!("named_pairs_rotated_{step}"));
    }

    for mode in PopupTabMode::ALL.iter().copied() {
        let mut settings = Settings {
            instances: pairs.clone(),
            popup_tab_mode: mode,
            ..Default::default()
        };
        let tabs = provider_tab_views(&settings.instances, mode);
        assert!(tabs.len() >= 3);
        let last = *tabs.last().unwrap();
        let first = tabs[0];
        let reordered =
            reordered_instance_ids(&settings.instances, &tabs, last, first).expect("reorder");
        settings.apply_instance_order(&reordered);
        assert_tabs_and_groups_match_reference(
            &settings.instances,
            &format!("after_tab_reorder_{mode:?}"),
        );
    }
}

#[test]
fn provider_tab_views_deduplicates_duplicate_provider_ids() {
    let dup = |driver: ProviderKind, id: &str, standalone: bool, group: &str| {
        let mut instance = ProviderInstance::new(driver, id);
        instance.id = id.into();
        instance.standalone = standalone;
        instance.account_group = group.into();
        instance
    };

    // Small-slice path (<= 16 instances, linear duplicate detection).
    let duplicate_standalone = vec![
        dup(ProviderKind::Codex, "dup-s", true, ""),
        dup(ProviderKind::Codex, "dup-s", true, ""),
    ];
    assert_tabs_and_groups_match_reference(&duplicate_standalone, "dup_standalone");

    let duplicate_shared = vec![
        dup(ProviderKind::Codex, "dup-sh", false, ""),
        dup(ProviderKind::Codex, "dup-sh", false, ""),
    ];
    assert_tabs_and_groups_match_reference(&duplicate_shared, "dup_shared_pair");

    let standalone_then_solo_shared = vec![
        dup(ProviderKind::Codex, "dup-x", true, ""),
        dup(ProviderKind::Codex, "dup-x", false, ""),
    ];
    assert_tabs_and_groups_match_reference(&standalone_then_solo_shared, "standalone_solo_shared");

    let standalone_then_shared_pair = vec![
        dup(ProviderKind::Codex, "dup-x", true, ""),
        dup(ProviderKind::Codex, "dup-x", false, ""),
        dup(ProviderKind::Codex, "dup-y", false, ""),
    ];
    assert_tabs_and_groups_match_reference(&standalone_then_shared_pair, "standalone_shared_pair");

    let shared_pair_then_standalone = vec![
        dup(ProviderKind::Codex, "dup-x", false, ""),
        dup(ProviderKind::Codex, "dup-y", false, ""),
        dup(ProviderKind::Codex, "dup-x", true, ""),
    ];
    assert_tabs_and_groups_match_reference(&shared_pair_then_standalone, "shared_pair_standalone");

    let duplicate_named_solo = vec![
        dup(ProviderKind::Codex, "dup-n", false, "Team A"),
        dup(ProviderKind::Codex, "dup-n", false, "Team B"),
    ];
    assert_tabs_and_groups_match_reference(&duplicate_named_solo, "dup_named_solo");

    let duplicate_named_anchors = vec![
        dup(ProviderKind::Codex, "dup-anchor", false, "Team A"),
        dup(ProviderKind::Codex, "other-a", false, "Team A"),
        dup(ProviderKind::Codex, "dup-anchor", false, "Team B"),
        dup(ProviderKind::Codex, "other-b", false, "Team B"),
    ];
    assert_tabs_and_groups_match_reference(&duplicate_named_anchors, "dup_named_anchors");

    // Large-slice path (> 16 instances, HashSet duplicate detection).
    let mut large_with_dups: Vec<_> = (0..20)
        .map(|i| dup(ProviderKind::Claude, &format!("claude-{i}"), true, ""))
        .collect();
    large_with_dups.push(dup(ProviderKind::Claude, "claude-3", true, ""));
    large_with_dups.extend(shared_pair_then_standalone);
    large_with_dups.extend(duplicate_named_anchors);
    large_with_dups.push(dup(ProviderKind::Codex, "dup-x", true, ""));
    assert_tabs_and_groups_match_reference(&large_with_dups, "large_with_dups");
}
