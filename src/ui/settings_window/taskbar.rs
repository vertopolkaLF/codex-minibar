//! Taskbar: widgets drawn inside the Windows taskbar, with live previews
//! rendered by the same Direct2D code the taskbar uses.

use std::{collections::HashMap, sync::Arc};

use gpui::{
    AnyElement, Context, ImageFormat, IntoElement, ParentElement, StatefulInteractiveElement,
    Styled, Window, div, img, px,
};

use super::Host;
use super::widget_list::{Taskbar, dialog_section, style_tile, widget_providers};
use super::window::SettingsWindow;
use crate::settings::choice::Choice;
use crate::settings::{
    TaskbarAlignment, TaskbarClick, TaskbarResetDisplay, TaskbarWidget, TaskbarWidgetStyle,
    TrayIndicator,
};
use crate::ui::gui::color::rgb8;
use crate::ui::gui::fx;
use crate::ui::gui::kit::{self, Button, Kit, Row};

/// Height of the previewed taskbar, in DIPs: the Windows 11 default.
const TASKBAR_HEIGHT: f32 = 48.0;

/// Width of the widget editor.
const DIALOG_WIDTH: f32 = 640.0;
/// Style tiles per picker row.
const STYLE_COLUMNS: usize = 3;
const STYLE_GAP: f32 = 8.0;
/// Each tile's share of the dialog body (24 DIP padding on both sides).
const STYLE_TILE: f32 =
    (DIALOG_WIDTH - 48.0 - STYLE_GAP * (STYLE_COLUMNS as f32 - 1.0)) / STYLE_COLUMNS as f32;
const STYLE_PAD: f32 = 6.0;
const PLATE_PAD: f32 = 4.0;

fn style_label(style: TaskbarWidgetStyle) -> &'static str {
    crate::i18n::tr(match style {
        TaskbarWidgetStyle::Glance => "taskbar-style-glance",
        TaskbarWidgetStyle::Rings => "rings",
        TaskbarWidgetStyle::Nested => "taskbar-style-nested",
        TaskbarWidgetStyle::Dials => "taskbar-style-dials",
        TaskbarWidgetStyle::Bars => "progress-bars",
        TaskbarWidgetStyle::Meters => "taskbar-style-meters",
    })
}

fn style_hint(style: TaskbarWidgetStyle) -> &'static str {
    crate::i18n::tr(match style {
        TaskbarWidgetStyle::Glance => "taskbar-style-glance-hint",
        TaskbarWidgetStyle::Rings => "taskbar-style-rings-hint",
        TaskbarWidgetStyle::Nested => "taskbar-style-nested-hint",
        TaskbarWidgetStyle::Dials => "taskbar-style-dials-hint",
        TaskbarWidgetStyle::Bars => "taskbar-style-bars-hint",
        TaskbarWidgetStyle::Meters => "taskbar-style-meters-hint",
    })
}

/// A per-widget switch in the editor.
struct WidgetToggle {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    value: bool,
    set: fn(&mut TaskbarWidget, bool),
}

/// A row or group of rows in the editor's Content card.
enum WidgetOption {
    Toggle(WidgetToggle),
    AccountCount(WidgetToggle),
    PacePercentage(WidgetToggle),
    PaceOptions {
        color: WidgetToggle,
        reserve_positive: bool,
    },
    Reset(TaskbarResetDisplay),
}

/// What this style can show, in the order the card lists it.
fn widget_options(widget: &TaskbarWidget) -> Vec<WidgetOption> {
    let style = widget.style;
    let mut options = Vec::new();
    // Keep legacy all-account widgets editable without creating new ones.
    if widget.all_accounts {
        options.push(WidgetOption::Toggle(WidgetToggle {
            id: "all-accounts",
            title: "taskbar-all-accounts",
            description: "taskbar-all-accounts-description",
            value: widget.all_accounts,
            set: |widget, value| widget.all_accounts = value,
        }));
    }
    options.push(WidgetOption::Toggle(WidgetToggle {
        id: "icon",
        title: "taskbar-show-provider-icon",
        description: "taskbar-show-provider-icon-description",
        value: widget.show_icon,
        set: |widget, value| widget.show_icon = value,
    }));
    options.push(WidgetOption::Toggle(WidgetToggle {
        id: "values",
        title: "taskbar-show-values",
        description: "taskbar-show-values-description",
        value: widget.show_values,
        set: |widget, value| widget.show_values = value,
    }));
    // Keep both groups in the list so they can animate out when the style changes.
    options.push(WidgetOption::PacePercentage(WidgetToggle {
        id: "pace-percentage",
        title: "taskbar-show-pace-percentage",
        description: "taskbar-show-pace-percentage-description",
        value: widget.show_pace_percentage,
        set: |widget, value| widget.show_pace_percentage = value,
    }));
    options.push(WidgetOption::PaceOptions {
        color: WidgetToggle {
            id: "color-pace",
            title: "taskbar-color-pace",
            description: "taskbar-color-pace-description",
            value: widget.color_pace,
            set: |widget, value| widget.color_pace = value,
        },
        reserve_positive: widget.pace_reserve_positive,
    });
    if style.has_labels() {
        options.push(WidgetOption::Toggle(WidgetToggle {
            id: "labels",
            title: "taskbar-show-labels",
            description: "taskbar-show-labels-description",
            value: widget.show_labels,
            set: |widget, value| widget.show_labels = value,
        }));
    }
    // Keep in the list so it animates smoothly when the group or style changes.
    options.push(WidgetOption::AccountCount(WidgetToggle {
        id: "account-count",
        title: "taskbar-show-account-count",
        description: "taskbar-show-account-count-description",
        value: widget.show_account_count,
        set: |widget, value| widget.show_account_count = value,
    }));
    if style.has_reset() {
        options.push(WidgetOption::Reset(widget.reset));
    }
    if style.has_graphic() {
        options.push(WidgetOption::Toggle(WidgetToggle {
            id: "pace",
            title: "taskbar-show-pace",
            description: "taskbar-show-pace-description",
            value: widget.show_pace,
            set: |widget, value| widget.show_pace = value,
        }));
    }
    options
}

#[derive(Clone, PartialEq)]
pub(crate) struct PreviewKey {
    widgets: Vec<TaskbarWidget>,
    groups: Vec<(String, String)>,
    badges: Vec<Option<crate::providers::instances::Badge>>,
    light: bool,
    colored: bool,
    accent: [u8; 3],
    scale: u32,
    minute: u64,
}

pub(crate) type PreviewCache = HashMap<String, (PreviewKey, Arc<gpui::Image>, (f32, f32))>;

fn widget_title(index: usize) -> String {
    crate::i18n::format("widget", &[("v0", (index + 1).to_string())])
}

fn widget_summary(widget: &TaskbarWidget) -> String {
    let style = style_label(widget.style);
    let mut summary = if let Some(group) = widget.group_name() {
        format!("{style} · {group}")
    } else if widget.uses_default_group()
        && let Some(provider) = widget.provider()
    {
        format!(
            "{style} · {} ({})",
            provider.kind().display_name(),
            crate::i18n::tr("account-group-shared")
        )
    } else if widget.combines_accounts()
        && let Some(provider) = widget.provider()
    {
        let title = crate::surfaces::taskbar::model::combined_title(provider.kind());
        format!("{style} · {title}")
    } else {
        let mut providers: Vec<String> = Vec::new();
        for indicator in &widget.indicators {
            let name = if let Some((driver, group_name)) = indicator.group() {
                crate::surfaces::taskbar::model::group_title(driver, group_name)
            } else if let Some(provider) = indicator.provider() {
                provider.qualified_name()
            } else {
                continue;
            };
            if !providers.contains(&name) {
                providers.push(name);
            }
        }
        if providers.is_empty() {
            crate::i18n::format("style-no-indicators", &[("style", style.to_string())])
        } else {
            format!("{style} · {}", providers.join(", "))
        }
    };
    if !widget.enabled {
        summary.push_str(&format!(" · {}", crate::i18n::tr("off")));
    }
    summary
}

/// The Windows 11 taskbar material behind the previews.
fn taskbar_plate(light: bool) -> gpui::Hsla {
    if light {
        rgb8((0xEE, 0xEE, 0xEE))
    } else {
        rgb8((0x1C, 0x1C, 0x1C))
    }
}

impl SettingsWindow {
    /// The widgets rendered exactly as the taskbar draws them, with sample
    /// quotas, at their natural size.
    fn taskbar_preview(
        &mut self,
        key: String,
        widgets: &[TaskbarWidget],
        window: &Window,
    ) -> Option<AnyElement> {
        let (image, size) = self.taskbar_image(key, widgets, window)?;
        Some(
            img(image)
                .w(px(size.0))
                .h(px(size.1))
                .flex_none()
                .into_any_element(),
        )
    }

    /// The rendered strip and its size in DIPs, keyed by `key` in the
    /// preview cache.
    fn taskbar_image(
        &mut self,
        key: String,
        widgets: &[TaskbarWidget],
        window: &Window,
    ) -> Option<(Arc<gpui::Image>, (f32, f32))> {
        let light = crate::platform::win32::shell_uses_light_theme();
        let scale = window.scale_factor();
        let cache_key = PreviewKey {
            widgets: widgets.to_vec(),
            groups: self
                .settings
                .instances
                .iter()
                .filter(|i| i.enabled)
                .map(|i| {
                    let tag = match i.group_kind() {
                        crate::providers::instances::AccountGroupKind::Shared => String::new(),
                        crate::providers::instances::AccountGroupKind::Standalone => {
                            "\0standalone".to_owned()
                        }
                        crate::providers::instances::AccountGroupKind::Named(name) => {
                            name.to_owned()
                        }
                    };
                    (i.id.clone(), tag)
                })
                .collect(),
            badges: widgets
                .iter()
                .flat_map(|widget| widget.indicators.iter())
                .filter(|indicator| indicator.account_group.is_none())
                .filter_map(TrayIndicator::provider)
                .map(|provider| provider.badge())
                .collect(),
            light,
            colored: self.settings.use_colored_provider_icons,
            accent: crate::ui::theme::current_accent_rgb(),
            scale: (scale * 100.0).round() as u32,
            minute: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs() / 60),
        };
        let (image, size) = match self.taskbar_previews.get(&key) {
            Some((cached, image, size)) if *cached == cache_key => (Arc::clone(image), *size),
            _ => {
                let appearance = crate::surfaces::taskbar::model::Appearance {
                    light,
                    colored_icons: cache_key.colored,
                    accent: cache_key.accent,
                };
                let preview = crate::surfaces::taskbar::preview(
                    widgets,
                    &super::widget_list::preview_limits(&self.settings.instances),
                    appearance,
                    scale,
                    TASKBAR_HEIGHT,
                )?;
                let image = Arc::new(gpui::Image::from_bytes(ImageFormat::Png, preview.png));
                let size = (preview.width, preview.height);
                self.taskbar_previews
                    .insert(key, (cache_key, Arc::clone(&image), size));
                (image, size)
            }
        };
        Some((image, size))
    }

    /// A widget on a slice of taskbar, as tall as the real one.
    fn taskbar_tile(
        &mut self,
        key: String,
        widgets: &[TaskbarWidget],
        window: &Window,
    ) -> AnyElement {
        let light = crate::platform::win32::shell_uses_light_theme();
        div()
            .h(px(TASKBAR_HEIGHT))
            .flex_none()
            .px(px(4.0))
            .rounded(px(6.0))
            .bg(taskbar_plate(light))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .children(self.taskbar_preview(key, widgets, window))
            .into_any_element()
    }

    /// The whole strip beside a mock notification area and clock.
    fn taskbar_mock(&mut self, k: &Kit, widgets: &[TaskbarWidget], window: &Window) -> AnyElement {
        let light = crate::platform::win32::shell_uses_light_theme();
        let text = if light {
            rgb8((0x1A, 0x1A, 0x1A))
        } else {
            rgb8((0xFF, 0xFF, 0xFF))
        };
        let now = chrono::Local::now();
        let clock = div()
            .flex()
            .flex_col()
            .items_end()
            .px(px(8.0))
            .text_size(px(12.0))
            .line_height(px(16.0))
            .text_color(text)
            .child(crate::settings::TimeFormat::current().format_hm(now))
            .child(now.format("%d.%m.%Y").to_string());
        let strip = self.taskbar_preview("taskbar-strip".into(), widgets, window);
        let start = self.settings.taskbar.alignment == TaskbarAlignment::Start;
        let bar = div()
            .h(px(TASKBAR_HEIGHT))
            .w_full()
            .rounded(px(kit::CARD_RADIUS))
            .bg(taskbar_plate(light))
            .border_1()
            .border_color(k.theme.divider)
            .flex()
            .items_center()
            .overflow_hidden();
        let bar = if start {
            bar.pl(px(6.0)).children(strip).child(div().flex_1())
        } else {
            bar.child(div().flex_1()).children(strip)
        };
        bar.child(
            div()
                .px(px(6.0))
                .child(crate::ui::gui::mark::icon("caret-up", 12.0, text)),
        )
        .child(clock)
        .into_any_element()
    }

    pub(super) fn taskbar_page(
        &mut self,
        k: &mut Kit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let taskbar = self.settings.taskbar.clone();
        let enabled_providers = widget_providers(&self.settings.instances, true);
        let mut rows = vec![kit::caption(k, crate::i18n::tr("taskbar-page-caption"))];

        let alignment_index = match taskbar.alignment {
            TaskbarAlignment::Tray => 0,
            TaskbarAlignment::Start => 1,
        };
        rows.push(kit::card_of(k, |k| {
            vec![
                kit::toggle_row(
                    k,
                    "taskbar-enabled",
                    crate::i18n::tr("taskbar-show-widgets"),
                    Some(crate::i18n::tr("taskbar-show-widgets-description").into()),
                    taskbar.enabled,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| {
                            settings.taskbar.enabled = value;
                            // Turning widgets on for the first time shows one.
                            if value
                                && settings.taskbar.widgets.is_empty()
                                && let Some(provider) =
                                    widget_providers(&settings.instances, true).first()
                            {
                                let widget = TaskbarWidget::for_provider(*provider);
                                settings.taskbar.widgets.push(widget);
                            }
                        })
                    }),
                ),
                kit::dropdown_row(
                    k,
                    "taskbar-alignment",
                    crate::i18n::tr("taskbar-position"),
                    Some(crate::i18n::tr("taskbar-position-description")),
                    kit::options(&[
                        crate::i18n::tr("taskbar-position-tray"),
                        crate::i18n::tr("taskbar-position-start"),
                    ]),
                    alignment_index,
                    false,
                    Self::h(cx, |this, index: usize, _, cx| {
                        let alignment = if index == 1 {
                            TaskbarAlignment::Start
                        } else {
                            TaskbarAlignment::Tray
                        };
                        this.edit(cx, move |settings| settings.taskbar.alignment = alignment);
                    }),
                ),
                kit::dropdown_row(
                    k,
                    "taskbar-click",
                    crate::i18n::tr("taskbar-click"),
                    Some(crate::i18n::tr("taskbar-click-description")),
                    kit::options(&[
                        crate::i18n::tr("taskbar-click-nearest"),
                        crate::i18n::tr("taskbar-click-tab"),
                        crate::i18n::tr("taskbar-click-home"),
                    ]),
                    taskbar.click.index(),
                    false,
                    Self::h(cx, |this, index: usize, _, cx| {
                        let click = TaskbarClick::ALL.get(index).copied().unwrap_or_default();
                        this.edit(cx, move |settings| settings.taskbar.click = click);
                    }),
                ),
                kit::toggle_row(
                    k,
                    "taskbar-cycle",
                    crate::i18n::tr("taskbar-cycle"),
                    Some(crate::i18n::tr("taskbar-cycle-description").into()),
                    taskbar.cycle,
                    Self::h(cx, |this, value: bool, _, cx| {
                        this.edit(cx, move |settings| settings.taskbar.cycle = value)
                    }),
                ),
            ]
        }));

        let mut visible = taskbar
            .widgets
            .iter()
            .filter(|widget| widget.is_visible_for(&self.settings.instances))
            .cloned()
            .collect::<Vec<_>>();
        if taskbar.cycle {
            // The taskbar starts the cycle on the first widget.
            visible.truncate(1);
        }
        if !visible.is_empty() {
            rows.push(kit::section_heading(k, crate::i18n::tr("preview")));
            let mock = self.taskbar_mock(k, &visible, window);
            rows.push(mock);
        }

        rows.push(kit::section_heading(k, crate::i18n::tr("taskbar-widgets")));
        let empty = Row::new("taskbar-empty", crate::i18n::tr("taskbar-no-widgets"))
            .description(k, crate::i18n::tr("taskbar-no-widgets-description"));
        rows.extend(
            self.widget_list::<Taskbar>(k, cx, empty, |this, k, cx, index, widget| {
                let tile = this.taskbar_tile(
                    format!("row-{}", widget.id),
                    std::slice::from_ref(widget),
                    window,
                );
                let toggle = kit::toggle(
                    k,
                    format!("taskbar-enabled-{}", widget.id),
                    widget.enabled,
                    false,
                    Self::h(cx, move |this, enabled: bool, _, cx| {
                        this.update_widgets::<Taskbar>(cx, |widgets| {
                            if let Some(widget) = widgets.get_mut(index) {
                                widget.enabled = enabled;
                            }
                        });
                    }),
                );
                Row::new(format!("taskbar-row-{}", widget.id), widget_title(index))
                    .icon(tile)
                    .description(k, widget_summary(widget))
                    .trailing(toggle)
            }),
        );
        let first = enabled_providers.first().copied();
        let add_widget = Self::h(cx, move |this, (), _, cx| {
            if let Some(provider) = first {
                this.add_widget::<Taskbar>(TaskbarWidget::for_provider(provider), cx);
            }
        });
        rows.push(
            div()
                .flex()
                .gap(px(8.0))
                .pt(px(8.0))
                .child(
                    Button::new("taskbar-add-widget", crate::i18n::tr("add-widget"))
                        .accent()
                        .with_icon("plus-bold")
                        .disabled(enabled_providers.is_empty())
                        .on_click(add_widget)
                        .render(k),
                )
                .into_any_element(),
        );
        rows
    }

    fn widget_option_handler<T: 'static>(
        cx: &Context<Self>,
        index: usize,
        set: fn(&mut TaskbarWidget, T),
    ) -> kit::Handler<T> {
        Self::h(cx, move |this, value, _, cx| {
            this.update_widgets::<Taskbar>(cx, |widgets| {
                if let Some(widget) = widgets.get_mut(index) {
                    set(widget, value);
                }
            })
        })
    }

    /// The widget editor: preview, style, provider mark and indicators.
    /// Every choice applies to the taskbar immediately.
    pub(super) fn taskbar_dialog_overlay(
        &mut self,
        k: &mut Kit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (dialog, index, widget, phase) = self.widget_dialog::<Taskbar>(k)?;
        let tile = self.taskbar_tile(
            format!("dialog-{}", widget.id),
            std::slice::from_ref(&widget),
            window,
        );
        let header = div()
            .flex()
            .items_center()
            .gap(px(14.0))
            .child(tile)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(kit::dialog_title(k, widget_title(index)))
                    .child(kit::caption(k, widget_summary(&widget))),
            )
            .into_any_element();
        let mut body = vec![header];
        body.push(dialog_section(
            k,
            crate::i18n::tr("style"),
            style_hint(widget.style),
        ));
        body.push(self.taskbar_style_picker(k, index, &widget, window, cx));
        body.push(dialog_section(
            k,
            crate::i18n::tr("taskbar-content"),
            crate::i18n::tr("taskbar-content-hint"),
        ));
        let has_indicator_group = widget
            .indicators
            .iter()
            .any(|indicator| indicator.account_group.is_some());
        let kind = widget
            .indicators
            .iter()
            .find_map(TrayIndicator::provider_kind);
        if let Some(driver) = kind
            && widget.single_provider()
            && (!has_indicator_group || widget.account_group.is_some())
        {
            let shared_count = self
                .settings
                .instances
                .iter()
                .filter(|i| i.driver == driver && !i.is_standalone() && i.group_name().is_none())
                .count();
            let mut named_groups = self
                .settings
                .instances
                .iter()
                .filter(|i| i.driver == driver)
                .filter_map(|i| i.group_name().map(str::to_owned))
                .collect::<Vec<_>>();
            if let Some(current) = widget.group_name() {
                named_groups.push(current.to_owned());
            }
            named_groups.sort();
            named_groups.dedup();
            let include_shared = shared_count >= 2 || widget.uses_default_group();
            if include_shared || !named_groups.is_empty() {
                let mut choices: Vec<Option<(crate::providers::registry::ProviderKind, String)>> =
                    vec![None];
                let mut labels: Vec<gpui::SharedString> = vec![crate::i18n::tr("none").into()];
                if include_shared {
                    choices.push(Some((driver, String::new())));
                    labels.push(crate::i18n::tr("account-group-shared").into());
                }
                for name in named_groups {
                    labels.push(name.clone().into());
                    choices.push(Some((driver, name)));
                }
                let selected = if widget.uses_default_group() {
                    choices
                        .iter()
                        .position(|c| matches!(c, Some((_, name)) if name.is_empty()))
                        .unwrap_or(0)
                } else if let Some(current) = widget.group_name() {
                    choices
                        .iter()
                        .position(|c| matches!(c, Some((_, name)) if name == current))
                        .unwrap_or(0)
                } else {
                    0
                };
                body.push(kit::card(
                    k,
                    vec![kit::dropdown_row(
                        k,
                        &format!("taskbar-group-{}", widget.id),
                        crate::i18n::tr("account-group"),
                        None,
                        labels,
                        selected,
                        false,
                        Self::h(cx, move |this, choice: usize, _, cx| {
                            let group = choices.get(choice).cloned().flatten();
                            this.update_widgets::<Taskbar>(cx, |widgets| {
                                if let Some(widget) = widgets.get_mut(index) {
                                    widget.all_accounts = false;
                                    widget.account_group = group.clone();
                                }
                            });
                        }),
                    )],
                ));
            }
        }
        let options = widget_options(&widget);
        let widget_id = &widget.id;
        let supports_pace = widget.supports_pace_percentage();
        let supports_account_count = widget.supports_account_count();
        let toggle_row = |k: &mut Kit, toggle: WidgetToggle| {
            kit::toggle_row(
                k,
                format!("taskbar-{widget_id}-{}", toggle.id),
                crate::i18n::tr(toggle.title),
                Some(crate::i18n::tr(toggle.description).into()),
                toggle.value,
                Self::widget_option_handler(cx, index, toggle.set),
            )
        };

        let pace_options = |k: &mut Kit, color: WidgetToggle, reserve_positive: bool| {
            let color = toggle_row(k, color);
            let sign = kit::dropdown_row(
                k,
                &format!("taskbar-{widget_id}-pace-sign"),
                crate::i18n::tr("taskbar-pace-sign"),
                None,
                kit::options(&[
                    crate::i18n::tr("taskbar-pace-sign-deficit"),
                    crate::i18n::tr("taskbar-pace-sign-reserve"),
                ]),
                usize::from(reserve_positive),
                false,
                Self::widget_option_handler(cx, index, |widget, choice| {
                    widget.pace_reserve_positive = choice == 1;
                }),
            );
            div()
                .flex()
                .flex_col()
                .child(color)
                .child(div().px(px(kit::ROW_PADDING_X)).child(kit::divider(k)))
                .child(sign)
                .into_any_element()
        };
        body.push(kit::card_of(k, |k| {
            options
                .into_iter()
                .filter_map(|option| match option {
                    WidgetOption::Toggle(toggle) => Some(toggle_row(k, toggle)),
                    WidgetOption::AccountCount(toggle) => kit::collapsible(
                        k,
                        fx::key(("taskbar-account-count", widget_id)),
                        supports_account_count,
                        |k| toggle_row(k, toggle),
                    ),
                    WidgetOption::PacePercentage(toggle) => kit::collapsible(
                        k,
                        fx::key(("taskbar-pace-percentage", widget_id)),
                        supports_pace,
                        |k| toggle_row(k, toggle),
                    ),
                    WidgetOption::PaceOptions {
                        color,
                        reserve_positive,
                    } => kit::collapsible(
                        k,
                        fx::key(("taskbar-pace-options", widget_id)),
                        supports_pace && widget.show_pace_percentage,
                        |k| pace_options(k, color, reserve_positive),
                    ),
                    WidgetOption::Reset(reset) => Some(kit::dropdown_row(
                        k,
                        &format!("taskbar-{widget_id}-reset"),
                        crate::i18n::tr("taskbar-reset-time"),
                        Some(crate::i18n::tr("taskbar-reset-time-description")),
                        kit::options(&[
                            crate::i18n::tr("taskbar-reset-off"),
                            crate::i18n::tr("taskbar-reset-countdown"),
                            crate::i18n::tr("taskbar-reset-clock"),
                        ]),
                        reset.index(),
                        false,
                        Self::widget_option_handler(cx, index, |widget, choice| {
                            widget.reset = TaskbarResetDisplay::ALL
                                .get(choice)
                                .copied()
                                .unwrap_or_default();
                        }),
                    )),
                })
                .collect()
        }));
        let max = widget.style.max_indicators();
        body.push(dialog_section(
            k,
            crate::i18n::tr("indicators"),
            crate::i18n::format(
                "up-to-max-indicators-quotas-drawn-in-this-order-expand-one-to-cha",
                &[("max_indicators", max.to_string())],
            ),
        ));
        let indicators = self.indicator_editor::<Taskbar>(
            k,
            index,
            &widget.id,
            &widget.indicators,
            max,
            false,
            dialog.expanded,
            window,
            cx,
        );
        body.push(kit::appear(
            k,
            format!("taskbar-dlg-{}-{max}", widget.id),
            indicators,
        ));
        Some(self.widget_dialog_frame::<Taskbar>(
            k,
            cx,
            &widget.id,
            index,
            phase,
            DIALOG_WIDTH,
            body,
        ))
    }

    /// One tile per style, each previewing this widget drawn that way, in
    /// rows of equal tiles. Previews wider than a tile scale down to fit.
    fn taskbar_style_picker(
        &mut self,
        k: &Kit,
        index: usize,
        widget: &TaskbarWidget,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let light = crate::platform::win32::shell_uses_light_theme();
        let tiles = TaskbarWidgetStyle::ALL
            .iter()
            .copied()
            .map(|style| {
                let selected = style == widget.style;
                let mut variant = widget.clone();
                variant.style = style;
                variant.normalize();
                let preview = self
                    .taskbar_image(
                        format!("style-{}-{}", widget.id, style.index()),
                        std::slice::from_ref(&variant),
                        window,
                    )
                    .map(|(image, (width, height))| {
                        // Wide designs shrink to the tile. Sized here: GPUI's
                        // object fit reads device pixels as DIPs.
                        let room = STYLE_TILE - 2.0 - STYLE_PAD * 2.0 - PLATE_PAD * 2.0;
                        let fit = (room / width).min(TASKBAR_HEIGHT / height).min(1.0);
                        img(image)
                            .w(px(width * fit))
                            .h(px(height * fit))
                            .flex_none()
                    });
                let plate = div()
                    .w_full()
                    .h(px(TASKBAR_HEIGHT))
                    .flex_none()
                    .px(px(PLATE_PAD))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .bg(taskbar_plate(light))
                    .overflow_hidden()
                    .children(preview)
                    .into_any_element();
                style_tile(
                    k,
                    format!("taskbar-style-{}", style.index()),
                    selected,
                    plate,
                    style_label(style),
                )
                .w(px(STYLE_TILE))
                .flex_none()
                .p(px(STYLE_PAD))
                .pb(px(8.0))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.update_widgets::<Taskbar>(cx, |widgets| {
                        if let Some(widget) = widgets.get_mut(index) {
                            widget.style = style;
                        }
                    })
                }))
                .into_any_element()
            })
            .collect::<Vec<_>>();
        let mut rows = Vec::new();
        let mut tiles = tiles.into_iter().peekable();
        while tiles.peek().is_some() {
            rows.push(
                div()
                    .flex()
                    .gap(px(STYLE_GAP))
                    .children(tiles.by_ref().take(STYLE_COLUMNS))
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(STYLE_GAP))
            .children(rows)
            .into_any_element()
    }
}
