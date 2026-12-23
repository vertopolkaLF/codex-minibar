//! First-launch flow: choose providers, a theme, a few general settings,
//! then notifications.
//! Every choice is committed as it is made so the popup, shown beside the
//! window, previews it live. Dismissing the window restores what was there
//! before, so it never leaves provider workers half-configured.

use gpui::{
    AnyElement, App, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    WindowControlArea, div, px,
};

use super::Host;
use super::appearance::ThemePicker;
use super::general::usage_refresh_labels;
use super::vscode_themes::{ThemeBrowser, ThemeBrowserUi, ThemeHost, end_theme_preview};
use crate::providers::registry::ProviderKind;
use crate::settings::choice::Choice;
use crate::settings::{ProviderInstance, Settings, TrayWidget, UsageRefreshInterval};
use crate::ui::gui::fx;
use crate::ui::gui::input::{HasInputs, Inputs};
use crate::ui::gui::kit::{self, Button, Kit, Row};
use crate::ui::gui::theme::{Fonts, Theme};
use gpui::prelude::FluentBuilder;

const DRIVERS: usize = ProviderKind::ALL.len();

/// A linked account has its own row. Only offer a generic driver when it
/// has a separate local instance or is absent altogether.
fn offer_driver(settings: &Settings, driver: ProviderKind) -> bool {
    let mut instances = settings
        .instances
        .iter()
        .filter(|i| i.driver == driver)
        .peekable();
    instances.peek().is_none() || instances.any(|i| i.t3_id.is_none())
}

/// Only default newly discovered accounts to on. A later settings commit
/// or badge refresh must not undo a switch the user just turned off.
fn enable_new_accounts(settings: &mut Settings, previous: Option<&Settings>) -> bool {
    if settings.onboarding_completed {
        return false;
    }
    let mut changed = false;
    for i in &mut settings.instances {
        if i.t3_id.is_some()
            && previous
                .and_then(|s| s.instance_by_id(&i.id))
                .is_none_or(|old| old.t3_id != i.t3_id)
        {
            i.enabled = true;
            changed = true;
        }
    }
    changed
}

/// Whether each driver (in [`ProviderKind::ALL`] order) is installed, using
/// the paths of its first instance.
fn detected_providers(settings: &Settings) -> [bool; DRIVERS] {
    ProviderKind::ALL.map(|driver| {
        if !offer_driver(settings, driver) {
            return false;
        }
        let instance = settings
            .instances
            .iter()
            .find(|instance| instance.driver == driver && instance.t3_id.is_none())
            .cloned()
            .unwrap_or_else(|| ProviderInstance::primary(driver));
        crate::providers::drivers::detect(&instance).ready()
    })
}

/// What the provider step says about each driver.
fn detection_note(driver: ProviderKind, found: bool) -> &'static str {
    let copy = crate::providers::drivers::settings_copy(driver);
    if found { copy.found } else { copy.not_found }
}

/// Whether each driver's first instance is enabled.
fn enabled_providers(settings: &Settings) -> [bool; DRIVERS] {
    ProviderKind::ALL.map(|driver| {
        settings
            .instances
            .iter()
            .find(|instance| instance.driver == driver && instance.t3_id.is_none())
            .is_some_and(|instance| instance.enabled)
    })
}

/// Turns each driver's first instance on or off, adding it when missing.
/// `automatic` sets auto-activation too; only Done passes it, so previewing
/// choices never starts a session.
fn apply_onboarding_choices(
    settings: &mut Settings,
    enabled: [bool; DRIVERS],
    automatic: Option<bool>,
) {
    for (driver, enabled) in ProviderKind::ALL.into_iter().zip(enabled) {
        if !offer_driver(settings, driver) {
            continue;
        }
        let provider = match settings
            .instances
            .iter()
            .find(|instance| instance.driver == driver && instance.t3_id.is_none())
        {
            Some(instance) => instance.provider_id(),
            None if enabled => {
                let instance = settings.new_instance(driver, driver.display_name());
                settings.add_instance(instance)
            }
            None => continue,
        };
        if let Some(instance) = settings.instance_mut(provider) {
            instance.enabled = enabled;
            if let Some(automatic) = automatic
                && crate::providers::instances::Capabilities::of(instance).auto_activation
            {
                instance.auto_activation = automatic;
            }
        }
    }
}

/// Copies the settings onboarding edits from `from` onto `to`; providers
/// and tray widgets are handled by the callers.
fn copy_choices(from: &Settings, to: &mut Settings) {
    to.language = from.language;
    to.start_at_login = from.start_at_login;
    to.usage_refresh_interval = from.usage_refresh_interval;
    to.show_used_percentage = from.show_used_percentage;
    to.show_usage_pace = from.show_usage_pace;
    to.show_account_name = from.show_account_name;
    to.notifications = from.notifications.clone();
    to.theme = from.theme;
    to.accent_color = from.accent_color;
    to.popup_theme = from.popup_theme;
    to.popup_vscode_theme = from.popup_vscode_theme.clone();
    to.popup_vscode_contrast = from.popup_vscode_contrast;
    to.popup_vscode_tint = from.popup_vscode_tint;
}

/// A tray widget for every enabled provider that has default tray metrics.
fn default_tray_widgets(settings: &Settings) -> Vec<TrayWidget> {
    super::widget_list::widget_providers(&settings.instances, true)
        .into_iter()
        .map(TrayWidget::for_provider)
        .collect()
}

/// Puts back what onboarding changed: its choices, the providers it added
/// or toggled, and the tray widgets. Returns the providers it removed.
fn restore(original: &Settings, settings: &mut Settings) -> Vec<ProviderInstance> {
    copy_choices(original, settings);
    let added = settings
        .instances
        .iter()
        .filter(|instance| original.instance_by_id(&instance.id).is_none())
        .map(ProviderInstance::provider_id)
        .collect::<Vec<_>>();
    let removed = added
        .into_iter()
        .filter_map(|provider| settings.remove_instance(provider))
        .collect();
    for instance in &mut settings.instances {
        if let Some(before) = original.instance_by_id(&instance.id) {
            instance.enabled = before.enabled;
        }
    }
    settings.tray_widgets = original.tray_widgets.clone();
    removed
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Step {
    #[default]
    Providers,
    Theme,
    General,
    Notifications,
}

impl Step {
    const COUNT: usize = 4;

    const fn index(self) -> usize {
        match self {
            Self::Providers => 0,
            Self::Theme => 1,
            Self::General => 2,
            Self::Notifications => 3,
        }
    }

    const fn previous(self) -> Self {
        match self {
            Self::Providers | Self::Theme => Self::Providers,
            Self::General => Self::Theme,
            Self::Notifications => Self::General,
        }
    }

    const fn next(self) -> Self {
        match self {
            Self::Providers => Self::Theme,
            Self::Theme => Self::General,
            Self::General | Self::Notifications => Self::Notifications,
        }
    }
}

pub(crate) struct OnboardingWindow {
    backdrop: super::backdrop::Backdrop,
    settings: Settings,
    /// Settings as they were when the window opened; dismissing restores them.
    original: Settings,
    /// Done was saved or the window was dismissed; nothing is published after.
    settled: bool,
    /// Done is being saved.
    finishing: bool,
    theme_browser: ThemeBrowser,
    inputs: Inputs<Self>,
    detected: [bool; DRIVERS],
    enabled: [bool; DRIVERS],
    automatic: bool,
    step: Step,
    kit: Kit,
    fonts: Fonts,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl HasInputs for OnboardingWindow {
    fn inputs(&self) -> &Inputs<Self> {
        &self.inputs
    }

    fn inputs_mut(&mut self) -> &mut Inputs<Self> {
        &mut self.inputs
    }
}

impl Host for OnboardingWindow {
    fn settings(&self) -> &Settings {
        &self.settings
    }

    fn settings_mut(&mut self) -> &mut Settings {
        &mut self.settings
    }

    fn fonts(&self) -> &Fonts {
        &self.fonts
    }
}

impl ThemeHost for OnboardingWindow {
    fn theme_browser(&self) -> &ThemeBrowser {
        &self.theme_browser
    }

    fn theme_browser_mut(&mut self) -> &mut ThemeBrowser {
        &mut self.theme_browser
    }

    /// The installed theme is selected in the grid; no notice is needed.
    fn theme_installed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
    }
}

impl Focusable for OnboardingWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl OnboardingWindow {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut settings = crate::settings::store::read();
        let detected = detected_providers(&settings);
        let original = settings.clone();
        let linked_changed = enable_new_accounts(&mut settings, None);
        let automatic = settings
            .instances
            .iter()
            .any(|instance| instance.auto_activation);
        let mut subscriptions = vec![cx.observe_window_appearance(window, |_, _, cx| cx.notify())];
        subscriptions.push(cx.on_release(|this, cx| {
            this.dismiss(cx);
            super::window_closed(true);
        }));
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            let _ = this.update(cx, |this, cx| this.dismiss(cx));
            super::window_closed(true);
            true
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let onboarding = Self {
            backdrop: super::backdrop::Backdrop::install(window, super::WINDOW_MAX_SIZE),
            original,
            settings,
            settled: false,
            finishing: false,
            theme_browser: ThemeBrowser::default(),
            inputs: Inputs::default(),
            detected,
            enabled: detected,
            automatic,
            step: Step::Providers,
            kit: Kit::default(),
            fonts: Fonts::resolve(cx),
            focus,
            _subscriptions: subscriptions,
        };
        // Detected providers start on; show them in the popup right away.
        if linked_changed || onboarding.enabled != enabled_providers(&onboarding.settings) {
            onboarding.publish();
        }
        onboarding
    }

    /// Keep the wizard's snapshot current with commits from other surfaces.
    pub(crate) fn apply_sync(&mut self, mut settings: Settings, cx: &mut Context<Self>) {
        if crate::settings::store::has_pending() || self.settled || self.finishing {
            return;
        }
        let linked_changed = enable_new_accounts(&mut settings, Some(&self.settings));
        self.enabled = enabled_providers(&settings);
        self.settings = settings;
        if linked_changed {
            self.publish();
        }
        cx.refresh_windows();
        cx.notify();
    }

    /// Commit the current choices (without auto-activation) for the popup.
    fn publish(&self) {
        if self.settled {
            return;
        }
        let choices = self.settings.clone();
        let enabled = self.enabled;
        crate::settings::store::queue(move |settings| {
            copy_choices(&choices, settings);
            for i in settings.instances.iter_mut().filter(|i| i.t3_id.is_some()) {
                if let Some(choice) = choices.instance_by_id(&i.id)
                    && choice.t3_id == i.t3_id
                {
                    i.enabled = choice.enabled;
                }
            }
            apply_onboarding_choices(settings, enabled, None);
            settings.tray_widgets = default_tray_widgets(settings);
        });
    }

    fn set_enabled(&mut self, index: usize, value: bool, cx: &mut Context<Self>) {
        if self.enabled[index] != value {
            self.enabled[index] = value;
            self.publish();
            // Keep the popup on Home, where the change shows.
            crate::ui::popup_window::request_view(crate::ui::popup_window::PendingPopupView::Home);
        }
        cx.notify();
    }

    /// The window closed without Done: restore the settings it found.
    fn dismiss(&mut self, cx: &mut gpui::App) {
        end_theme_preview(cx);
        // Closing while Done is saving keeps the completed setup.
        if std::mem::replace(&mut self.settled, true) || self.finishing {
            return;
        }
        let original = self.original.clone();
        crate::settings::store::queue(move |settings| {
            for instance in restore(&original, settings) {
                crate::providers::drivers::forget_secrets(&instance);
            }
        });
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        if self.step == step {
            return;
        }
        // A theme preview belongs to the step it was started on.
        if self.step == Step::Theme {
            end_theme_preview(cx);
        }
        self.step = step;
        if step == Step::Theme {
            self.ensure_open_vsx_results(cx);
        }
        cx.notify();
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settled || self.finishing {
            return;
        }
        self.finishing = true;
        end_theme_preview(cx);
        cx.notify();
        let choices = self.settings.clone();
        let (enabled, automatic) = (self.enabled, self.automatic);
        let outcome = crate::settings::store::queue_fallible(move |settings| {
            copy_choices(&choices, settings);
            apply_onboarding_choices(settings, enabled, Some(automatic));
            settings.tray_widgets = default_tray_widgets(settings);
            settings.onboarding_completed = true;
            Ok(())
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { crate::settings::store::wait(outcome) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finishing = false;
                cx.notify();
                match result {
                    Ok(()) => {
                        this.settled = true;
                        // The popup has been previewing beside onboarding;
                        // keep it up so Done always lands on it.
                        if !crate::ui::popup_window::ensure_shown(crate::ui::popup::Origin::Cursor)
                        {
                            crate::ui::popup::arm_outside_click_grace();
                        }
                        super::window_closed(true);
                        window.remove_window();
                    }
                    Err(error) => {
                        eprintln!("failed to complete onboarding: {error:#}");
                        crate::surfaces::notifications::show_error(
                            crate::i18n::tr("setup-could-not-be-saved"),
                            &format!("{error:#}"),
                        );
                    }
                }
            });
        })
        .detach();
    }

    fn providers_step(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        // Detected providers first; detection is fixed when the window opens,
        // so the order never shifts while the user toggles.
        let mut order: Vec<(usize, ProviderKind)> =
            ProviderKind::ALL.into_iter().enumerate().collect();
        order.sort_by_key(|(index, _)| !self.detected[*index]);
        for (index, driver) in order {
            if !offer_driver(&self.settings, driver) {
                continue;
            }
            let theme = &k.theme;
            let on = self.enabled[index];
            let mark = div()
                .size(px(32.0))
                .flex_none()
                .rounded(px(8.0))
                .bg(theme.card)
                .flex()
                .items_center()
                .justify_center()
                .child(crate::ui::gui::mark::icon(
                    crate::providers::registry::icon(driver),
                    16.0,
                    if on {
                        crate::ui::gui::color::brand(driver, theme.dark)
                    } else {
                        theme.glyph()
                    },
                ))
                .into_any_element();
            let found = self.detected[index];
            let mut row = kit::Row::new(
                format!("onboarding-{}", driver.display_name()),
                driver.display_name(),
            )
            .icon(mark)
            .description(k, detection_note(driver, found));
            if crate::providers::registry::descriptor(driver).beta {
                row = row.trailing(kit::beta_chip(
                    k,
                    format!("onboarding-beta-{}", driver.id()),
                ));
            }
            if found {
                row = row.trailing(kit::chip(k, crate::i18n::tr("detected")));
            }
            let switch = kit::toggle(
                k,
                format!("onboarding-toggle-{index}"),
                on,
                false,
                Self::h(cx, move |this, value: bool, _, cx| {
                    this.set_enabled(index, value, cx)
                }),
            );
            let toggle_row = Self::h(cx, move |this, (), _, cx| {
                this.set_enabled(index, !this.enabled[index], cx)
            });
            rows.push(row.trailing(switch).on_click(toggle_row).render(k));
        }
        let mut cards = Vec::new();
        let mut linked = Vec::new();
        for instance in self.settings.instances.iter().filter(|i| i.t3_id.is_some()) {
            let id = instance.provider_id();
            let driver = instance.driver;
            let on = instance.enabled;
            let change = Self::h(cx, move |this, value: bool, _, cx| {
                this.edit(cx, move |settings| {
                    if let Some(i) = settings.instance_mut(id) {
                        i.enabled = value;
                        settings.tray_widgets = default_tray_widgets(settings);
                    }
                });
                crate::ui::popup_window::request_view(
                    crate::ui::popup_window::PendingPopupView::Home,
                );
            });
            let toggle = kit::toggle(
                k,
                format!("onboarding-t3-switch-{id}"),
                on,
                false,
                change.clone(),
            );
            let mark = crate::ui::gui::mark::provider_mark(
                crate::providers::registry::icon(driver),
                22.0,
                if on {
                    crate::ui::gui::color::brand(driver, k.theme.dark)
                } else {
                    k.theme.glyph()
                },
                Some(&instance.badge()),
                k.theme.plate(),
            )
            .into_any_element();
            let row = Row::new(format!("onboarding-t3-{id}"), instance.display_name())
                .icon(mark)
                .description(k, driver.display_name())
                .trailing(toggle)
                .on_click(kit::handler(move |(), window, cx| change(!on, window, cx)))
                .render(k);
            linked.push(row);
        }
        if let Some(section) =
            kit::collapsible(k, fx::key("onboarding-t3"), !linked.is_empty(), |k| {
                div()
                    .flex()
                    .flex_col()
                    .child(kit::section_heading(k, "T3 Code"))
                    .child(kit::card(k, linked))
                    .when(!rows.is_empty(), |el| {
                        el.child(kit::section_heading(k, crate::i18n::tr("providers")))
                    })
                    .into_any_element()
            })
        {
            cards.push(section);
        }
        if !rows.is_empty() {
            cards.push(kit::card(k, rows));
        }
        cards
    }

    fn general_step(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = &self.settings;
        let startup = kit::card_of(k, |k| {
            vec![
                kit::dropdown_row(
                    k,
                    "onboarding-language",
                    crate::i18n::tr("language"),
                    None,
                    kit::options(&crate::i18n::Language::labels()),
                    s.language.index(),
                    false,
                    Self::h(cx, |this, index: usize, _, cx| {
                        let language = crate::i18n::Language::from_index(index);
                        this.edit(cx, move |settings| settings.language = language);
                    }),
                ),
                kit::toggle_row(
                    k,
                    "onboarding-start",
                    crate::i18n::tr("start-with-windows"),
                    None,
                    s.start_at_login,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| settings.start_at_login = value);
                    }),
                ),
            ]
        });
        let features = kit::card_of(k, |k| {
            vec![
                kit::toggle_row(
                    k,
                    "onboarding-automatic",
                    crate::i18n::tr("start-5-hour-sessions-automatically"),
                    Some(
                        crate::i18n::tr(
                            "starts-a-new-codex-or-claude-session-as-soon-as-a-window-is-avail",
                        )
                        .into(),
                    ),
                    self.automatic,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.automatic = value;
                        cx.notify();
                    }),
                ),
                kit::dropdown_row(
                    k,
                    "onboarding-usage-refresh",
                    crate::i18n::tr("collect-usage-data"),
                    Some(crate::i18n::tr(
                        "scans-local-provider-history-for-usage-stats",
                    )),
                    kit::options(&usage_refresh_labels()),
                    s.usage_refresh_interval.index(),
                    false,
                    Self::h(cx, |this, index: usize, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.usage_refresh_interval =
                                UsageRefreshInterval::from_index(index)
                        });
                    }),
                ),
            ]
        });
        let customize = kit::card_of(k, |k| {
            vec![
                kit::toggle_row(
                    k,
                    "onboarding-show-used",
                    crate::i18n::tr("show-used-instead-of-remaining"),
                    None,
                    s.show_used_percentage,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| settings.show_used_percentage = value);
                    }),
                ),
                kit::toggle_row(
                    k,
                    "onboarding-pace",
                    crate::i18n::tr("show-usage-pace"),
                    Some(
                        crate::i18n::tr(
                            "marks-whether-you-re-burning-quota-faster-or-slower-than-an-even",
                        )
                        .into(),
                    ),
                    s.show_usage_pace,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| settings.show_usage_pace = value);
                    }),
                ),
                kit::toggle_row(
                    k,
                    "onboarding-account",
                    crate::i18n::tr("show-account-name"),
                    None,
                    s.show_account_name,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| settings.show_account_name = value);
                    }),
                ),
            ]
        });
        vec![
            kit::section_heading(k, crate::i18n::tr("startup")),
            startup,
            kit::section_heading(k, crate::i18n::tr("features")),
            features,
            kit::section_heading(k, crate::i18n::tr("customization")),
            customize,
        ]
    }

    fn notifications_step(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let n = &self.settings.notifications;
        let activity = kit::card_of(k, |k| {
            vec![
                kit::toggle_row(
                    k,
                    "onboarding-notif-activation-success",
                    crate::i18n::tr("successful-activations"),
                    None,
                    n.activation_success,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.notifications.activation_success = value
                        });
                    }),
                ),
                kit::toggle_row(
                    k,
                    "onboarding-notif-activation-failure",
                    crate::i18n::tr("failed-activations"),
                    None,
                    n.activation_failure,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.notifications.activation_failure = value
                        });
                    }),
                ),
                kit::toggle_row(
                    k,
                    "onboarding-notif-limits-reset",
                    crate::i18n::tr("when-limits-reset"),
                    None,
                    n.limits_changed,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.notifications.limits_changed = value
                        });
                    }),
                ),
            ]
        });
        let low = kit::card_of(k, |k| {
            vec![
                kit::toggle_row(
                    k,
                    "onboarding-notif-low-usage",
                    crate::i18n::format(
                        "when-5-hour-remaining-hits",
                        &[("v0", n.low_usage_threshold_percent.to_string())],
                    ),
                    None,
                    n.low_usage_enabled,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.notifications.low_usage_enabled = value
                        });
                    }),
                ),
                kit::toggle_row(
                    k,
                    "onboarding-notif-weekly-low-usage",
                    crate::i18n::format(
                        "when-weekly-remaining-hits",
                        &[("v0", n.weekly_low_usage_threshold_percent.to_string())],
                    ),
                    None,
                    n.weekly_low_usage_enabled,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.notifications.weekly_low_usage_enabled = value
                        });
                    }),
                ),
            ]
        });
        let updates = kit::card_of(k, |k| {
            vec![kit::toggle_row(
                k,
                "onboarding-notif-update",
                crate::i18n::tr("when-a-new-version-is-found"),
                None,
                n.update_available,
                Self::h(cx, |this, value: bool, _, cx| {
                    this.edit(cx, move |settings| {
                        settings.notifications.update_available = value
                    });
                }),
            )]
        });
        vec![
            kit::section_heading(k, crate::i18n::tr("activity")),
            activity,
            kit::section_heading(k, crate::i18n::tr("low-usage")),
            low,
            kit::section_heading(k, crate::i18n::tr("updates")),
            updates,
        ]
    }

    /// Color theme, accent and popup theme, with Open VSX search on the page.
    fn theme_step(
        &mut self,
        k: &mut Kit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let theme_cards = self.theme_cards(k, cx);
        let accent = self.settings.accent_color;
        let colors = self.accent_swatches(k, accent, cx);
        let look = kit::card_of(k, |k| {
            vec![
                Row::new("onboarding-theme", crate::i18n::tr("color-theme"))
                    .description(
                        k,
                        crate::i18n::tr("applies-to-settings-the-popup-and-its-tray-menu"),
                    )
                    .detail(div().pt(px(12.0)).child(theme_cards).into_any_element())
                    .render(k),
                Row::new("onboarding-accent", crate::i18n::tr("accent-color"))
                    .description(
                        k,
                        if cfg!(windows) {
                            crate::i18n::tr("windows-follows-your-system-accent")
                        } else {
                            crate::i18n::tr("linux-windows-follows-your-system-accent")
                        },
                    )
                    .detail(div().pt(px(12.0)).child(colors).into_any_element())
                    .render(k),
            ]
        });
        let grid = self.popup_theme_grid(k, true, cx);
        let popup = kit::row_card(
            k,
            Row::new("onboarding-popup-theme", crate::i18n::tr("popup-theme"))
                .description(
                    k,
                    if cfg!(windows) {
                        crate::i18n::tr("popup-theme-description")
                    } else {
                        crate::i18n::tr("linux-popup-theme-description")
                    },
                )
                .detail(div().pt(px(12.0)).child(grid).into_any_element()),
        );
        let browser = self.open_vsx_inline(k, window, cx);
        let more = kit::row_card(
            k,
            Row::new("onboarding-open-vsx", crate::i18n::tr("browse-open-vsx"))
                .description(k, crate::i18n::tr("browse-open-vsx-description"))
                .detail(div().pt(px(12.0)).child(browser).into_any_element()),
        );
        vec![
            look,
            kit::section_heading(k, crate::i18n::tr("popup")),
            popup,
            more,
        ]
    }

    fn step_dots(&self, k: &mut Kit) -> AnyElement {
        let index = self.step.index() as f32;
        let t = k.fx.value(fx::key("onboarding-step"), index, fx::NORMAL);
        let theme = &k.theme;
        let dot = |active: f32| {
            div()
                .h(px(6.0))
                .w(px(6.0 + 14.0 * active))
                .rounded_full()
                .bg(theme
                    .control_strong
                    .opacity(0.5)
                    .blend(theme.accent.opacity(active)))
        };
        div()
            .flex()
            .gap(px(6.0))
            .children((0..Step::COUNT).map(|i| dot((1.0 - (t - i as f32).abs()).max(0.0))))
            .into_any_element()
    }
}

impl Render for OnboardingWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(super::onboarding_window_title());
        let mut k = std::mem::take(&mut self.kit);
        let mut theme = Theme::resolve(
            self.settings.theme,
            self.settings.accent_color,
            window.appearance(),
            self.fonts.clone(),
        );
        theme.font = crate::ui::popup_window::ui::theme::ui_font_family(
            self.settings.font_family.as_deref(),
            &self.fonts.text,
        );
        if self.backdrop.mica() {
            theme = theme.with_mica();
        }
        self.backdrop.sync(theme.dark, window.appearance());
        k.begin_frame(theme, window);
        let (heading, description, rows) = match self.step {
            Step::Providers => (
                crate::i18n::tr("choose-providers"),
                crate::i18n::tr(
                    "we-turned-on-the-providers-found-on-this-pc-you-can-change-this-l",
                ),
                self.providers_step(&mut k, cx),
            ),
            Step::Theme => (
                crate::i18n::tr("choose-a-theme"),
                crate::i18n::tr("theme-step-description"),
                self.theme_step(&mut k, window, cx),
            ),
            Step::General => (
                crate::i18n::tr("general-settings"),
                crate::i18n::tr("you-can-change-these-later-in-settings"),
                self.general_step(&mut k, cx),
            ),
            Step::Notifications => (
                crate::i18n::tr("notifications"),
                crate::i18n::tr(
                    "turn-off-anything-you-don-t-want-to-hear-about-you-can-change-the",
                ),
                self.notifications_step(&mut k, cx),
            ),
        };
        let theme = k.theme.clone();
        let body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(28.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading),
            )
            .child(div().pb(px(12.0)).child(kit::caption(&k, description)))
            .children(rows)
            .into_any_element();
        let body = kit::appear(&k, format!("onboarding-{:?}", self.step), body);
        let dots = self.step_dots(&mut k);
        let back: AnyElement = match self.step {
            Step::Providers => div().into_any_element(),
            Step::Theme | Step::General | Step::Notifications => {
                Button::new("onboarding-back", crate::i18n::tr("back"))
                    .on_click(Self::h(cx, |this, (), _, cx| {
                        this.go(this.step.previous(), cx)
                    }))
                    .render(&k)
            }
        };
        let action = match self.step {
            Step::Providers | Step::Theme | Step::General => {
                Button::new("onboarding-continue", crate::i18n::tr("continue"))
                    .accent()
                    .on_click(Self::h(cx, |this, (), _, cx| this.go(this.step.next(), cx)))
            }
            Step::Notifications => Button::new("onboarding-done", crate::i18n::tr("done"))
                .accent()
                .disabled(self.finishing)
                .on_click(Self::h(cx, |this, (), window, cx| this.finish(window, cx))),
        }
        .render(&k);
        let minimize = kit::caption_button(
            &k,
            "onboarding-min",
            "\u{E921}",
            WindowControlArea::Min,
            false,
        );
        let close = kit::caption_button(
            &k,
            "onboarding-close",
            "\u{E8BB}",
            WindowControlArea::Close,
            true,
        );
        k.end_frame(window);
        self.kit = k;

        div()
            .id("onboarding-root")
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme.font.clone())
            .text_color(theme.text)
            .bg(theme.window_bg)
            .child(
                kit::window_drag_area(div().id("onboarding-titlebar"))
                    .flex()
                    .items_center()
                    .h(px(40.0))
                    .flex_none()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .pl(px(16.0))
                            .flex_1()
                            .child(crate::ui::gui::mark::image("color/app-icon-32.png", 16.0))
                            .child(kit::text(
                                SharedString::from(super::onboarding_window_title()),
                                12.0,
                                theme.text_secondary,
                            )),
                    )
                    .child(minimize)
                    .child(close),
            )
            .child(
                // Focus is tracked below the title bar so title bar clicks
                // reach Windows (see the Settings window).
                div()
                    .id("onboarding-scroll")
                    .track_focus(&self.focus)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(36.0))
                    .pt(px(12.0))
                    .pb(px(20.0))
                    .child(body),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(36.0))
                    .py(px(16.0))
                    .border_t_1()
                    .border_color(theme.divider)
                    .bg(theme.layer)
                    .child(div().flex_1().child(dots))
                    .child(back)
                    .child(action),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::AppTheme;

    #[test]
    fn restore_undoes_previewed_choices_and_added_providers() {
        let mut original = Settings::default();
        for instance in &mut original.instances {
            instance.enabled = false;
        }
        let mut settings = original.clone();
        let mut choices = original.clone();
        choices.theme = AppTheme::Dark;
        choices.show_usage_pace = !original.show_usage_pace;
        copy_choices(&choices, &mut settings);
        apply_onboarding_choices(&mut settings, [true; DRIVERS], None);
        settings.tray_widgets = default_tray_widgets(&settings);
        assert!(ProviderKind::ALL.iter().all(|driver| {
            settings
                .instances
                .iter()
                .any(|instance| instance.driver == *driver && instance.enabled)
        }));

        restore(&original, &mut settings);

        assert_eq!(settings.theme, original.theme);
        assert_eq!(settings.show_usage_pace, original.show_usage_pace);
        assert_eq!(settings.tray_widgets, original.tray_widgets);
        let ids = |settings: &Settings| {
            settings
                .instances
                .iter()
                .map(|instance| (instance.id.clone(), instance.enabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&settings), ids(&original));
    }

    #[test]
    fn linked_accounts_start_on_once_and_keep_independent_switches() {
        let driver = ProviderKind::Antigravity;
        let mut settings = Settings {
            instances: Vec::new(),
            ..Default::default()
        };
        let add = |s: &mut Settings, name: &str| {
            let mut i = s.new_instance(driver, name);
            i.t3_id = Some(name.into());
            i.enabled = false;
            s.add_instance(i)
        };
        let first = add(&mut settings, "S");
        let second = add(&mut settings, "M");
        assert!(enable_new_accounts(&mut settings, None));
        assert!(settings.instance(second).unwrap().enabled);
        assert!(!offer_driver(&settings, driver));
        let previous = settings.clone();
        settings.instance_mut(second).unwrap().enabled = false;
        let third = add(&mut settings, "E");
        assert!(enable_new_accounts(&mut settings, Some(&previous)));
        let previous = settings.clone();
        settings.instance_mut(second).unwrap().t3_accent = Some(0x8d4ec5);
        assert!(!enable_new_accounts(&mut settings, Some(&previous)));
        apply_onboarding_choices(&mut settings, [false; DRIVERS], Some(false));
        assert!(settings.instance(first).unwrap().enabled);
        assert!(!settings.instance(second).unwrap().enabled);
        assert!(settings.instance(third).unwrap().enabled);
        settings.onboarding_completed = true;
        assert!(!enable_new_accounts(&mut settings, None));
        let local = settings.add_instance(ProviderInstance::new(driver, "local"));
        assert!(offer_driver(&settings, driver));
        apply_onboarding_choices(&mut settings, [false; DRIVERS], None);
        assert!(!settings.instance(local).unwrap().enabled);
        assert!(settings.instance(first).unwrap().enabled);
    }

    #[test]
    fn dismissing_keeps_synced_accounts() {
        let original = Settings::default();
        let mut settings = original.clone();
        let mut account = ProviderInstance::new(ProviderKind::Antigravity, "S");
        account.t3_id = Some("antigravity".into());
        let id = settings.add_instance(account);
        restore(&original, &mut settings);
        assert!(settings.instance(id).is_some());
    }

    #[test]
    fn previews_leave_auto_activation_alone() {
        let mut settings = Settings::default();
        let before = settings
            .instances
            .iter()
            .map(|instance| instance.auto_activation)
            .collect::<Vec<_>>();
        apply_onboarding_choices(&mut settings, [true; DRIVERS], None);
        let after = settings
            .instances
            .iter()
            .take(before.len())
            .map(|instance| instance.auto_activation)
            .collect::<Vec<_>>();
        assert_eq!(before, after);
    }

    #[test]
    fn onboarding_automatic_activation_never_enables_antigravity_secondary_pool() {
        let mut settings = Settings::default();
        apply_onboarding_choices(&mut settings, [true; DRIVERS], Some(true));
        let antigravity = settings
            .instances
            .iter()
            .find(|instance| instance.driver == ProviderKind::Antigravity)
            .expect("antigravity instance");
        assert!(antigravity.enabled);
        assert!(antigravity.auto_activation);
        assert!(!antigravity.auto_activation_secondary);
    }
}
