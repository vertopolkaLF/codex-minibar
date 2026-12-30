//! Live widgets drawn inside the Windows taskbar.
//!
//! A dedicated thread owns a layered child window parented to Explorer's
//! `Shell_TrayWnd`, the model FluentFlyout and TrafficMonitor use. Parenting
//! attaches that thread's input queue to Explorer's, so it never does
//! anything but draw the strip: it must not share a thread with GPUI, whose
//! longer frames would freeze the taskbar. The bridge thread publishes
//! settings and limits here and performs the widgets' actions.

// The taskbar strip is a Windows Explorer feature; Linux keeps only the
// settings model it shares with the tray.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod host;
pub(crate) mod model;
#[cfg(windows)]
mod obstacles;
#[cfg(windows)]
pub(crate) mod render;

use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use crate::{
    providers::instances::ProviderId,
    quota::limits::ProviderLimits,
    settings::{Settings, TaskbarSettings},
};

/// Horizontal space between neighboring widgets, in DIPs.
pub(crate) const WIDGET_GAP: f32 = 4.0;

/// Settings the strip renders from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Config {
    pub(crate) taskbar: TaskbarSettings,
    pub(crate) colored_icons: bool,
}

impl Config {
    fn from_settings(settings: &Settings) -> Self {
        Self {
            taskbar: settings.taskbar.clone(),
            colored_icons: settings.use_colored_provider_icons,
        }
    }
}

/// Something the user asked for from a widget; performed by the bridge.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Toggle the popup, opened on the widget's provider.
    Open {
        named_group: bool,
        provider: Option<ProviderId>,
        anchor: (i32, i32),
        page: crate::settings::TaskbarClick,
    },
    /// Open Settings on the editor of this widget.
    Edit(String),
    /// Open Settings on the Taskbar page.
    Settings,
    /// Turn the widgets off.
    Hide,
    /// The app's own menu commands, as in the tray menu.
    App(crate::surfaces::tray::MenuCommand),
}

static ACTIONS: Mutex<Vec<Action>> = Mutex::new(Vec::new());
static UPDATE_AVAILABLE: AtomicBool = AtomicBool::new(false);

/// Whether the widgets' menu offers to install an update.
pub fn set_update_available(available: bool) {
    UPDATE_AVAILABLE.store(available, Ordering::SeqCst);
}

#[cfg(windows)]
fn update_available() -> bool {
    UPDATE_AVAILABLE.load(Ordering::SeqCst)
}
static BRIDGE_THREAD: AtomicU32 = AtomicU32::new(0);

/// Remembers the thread that drains [`take_actions`] so a click can wake it.
pub fn register_bridge_thread() {
    #[cfg(windows)]
    BRIDGE_THREAD.store(
        unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() },
        Ordering::SeqCst,
    );
}

fn post_action(action: Action) {
    if let Ok(mut actions) = ACTIONS.lock() {
        actions.push(action);
    }
    #[cfg(windows)]
    wake_bridge();
}

/// Interrupt the idle message wait after queuing an action. If the thread
/// or its message queue isn't ready, the regular poll still drains the action.
#[cfg(windows)]
pub(super) fn wake_bridge() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_NULL};

    let thread = BRIDGE_THREAD.load(Ordering::SeqCst);
    if thread != 0 {
        unsafe {
            PostThreadMessageW(thread, WM_NULL, 0, 0);
        }
    }
}

pub fn take_actions() -> Vec<Action> {
    ACTIONS
        .lock()
        .map(|mut actions| std::mem::take(&mut *actions))
        .unwrap_or_default()
}

/// Publishes the latest settings. The host thread starts on the first
/// publish that enables widgets and lives for the rest of the process.
pub fn publish_settings(settings: &Settings) {
    #[cfg(windows)]
    host::publish(host::Message::Config(Config::from_settings(settings)));
    #[cfg(not(windows))]
    let _ = settings;
}

/// A widget strip rendered for Settings, exactly as the taskbar draws it.
pub(crate) struct Preview {
    pub(crate) png: Vec<u8>,
    /// Size in DIPs.
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Renders `widgets` side by side on a transparent strip `height` DIPs tall.
#[cfg(windows)]
pub(crate) fn preview(
    widgets: &[crate::settings::TaskbarWidget],
    limits: &ProviderLimits,
    appearance: model::Appearance,
    scale: f32,
    height: f32,
) -> Option<Preview> {
    use std::cell::RefCell;
    thread_local! {
        static RENDERER: RefCell<Option<render::Renderer>> = const { RefCell::new(None) };
    }
    let views = widgets
        .iter()
        .map(|widget| model::resolve(widget, limits, appearance))
        .collect::<Vec<_>>();
    if views.is_empty() {
        return None;
    }
    let metrics = render::Metrics {
        scale: scale.max(0.5),
        thickness: height,
        vertical: false,
    };
    let snapshot = RENDERER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = render::Renderer::new().ok();
        }
        render::snapshot(slot.as_mut()?, &views, metrics, appearance)
    })?;
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, snapshot.width, snapshot.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&snapshot.rgba).ok()?;
    }
    Some(Preview {
        png,
        width: snapshot.width as f32 / metrics.scale,
        height: snapshot.height as f32 / metrics.scale,
    })
}

#[cfg(not(windows))]
pub(crate) fn preview(
    _widgets: &[crate::settings::TaskbarWidget],
    _limits: &ProviderLimits,
    _appearance: model::Appearance,
    _scale: f32,
    _height: f32,
) -> Option<Preview> {
    None
}

/// Publishes the latest limits snapshot.
pub fn publish_limits(limits: &ProviderLimits) {
    #[cfg(windows)]
    publish_display_limits(limits.clone().for_display());
    #[cfg(not(windows))]
    let _ = limits;
}

/// Publishes a limits snapshot already prepared with [`ProviderLimits::for_display`].
pub(crate) fn publish_display_limits(limits: ProviderLimits) {
    #[cfg(windows)]
    host::publish(host::Message::Limits(limits));
    #[cfg(not(windows))]
    let _ = limits;
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::settings::choice::Choice;
    use crate::{
        providers::registry::ProviderKind,
        quota::limits::{LimitWindow, RateLimits},
        settings::{TaskbarWidget, TaskbarWidgetStyle},
    };

    fn sample() -> (Vec<TaskbarWidget>, ProviderLimits) {
        let codex = ProviderId::primary(ProviderKind::Codex);
        let window = |used| LimitWindow {
            used_percent: Some(used),
            resets_at: Some(chrono::Utc::now() + chrono::Duration::minutes(133)),
            duration_minutes: Some(300),
        };
        let limits = ProviderLimits::from_entries([(
            codex,
            RateLimits {
                primary: window(58),
                secondary: window(5),
                ..RateLimits::default()
            },
        )]);
        let widgets = TaskbarWidgetStyle::ALL
            .iter()
            .copied()
            .map(|style| TaskbarWidget {
                style,
                ..TaskbarWidget::for_provider(codex)
            })
            .collect();
        (widgets, limits)
    }

    fn measure_widget(
        limits: &ProviderLimits,
        vertical: bool,
    ) -> impl FnMut(&TaskbarWidget) -> f32 {
        let appearance = model::Appearance {
            light: false,
            colored_icons: true,
            accent: [0, 120, 212],
        };
        let mut renderer = render::Renderer::new().unwrap();
        let metrics = render::Metrics {
            scale: 1.25,
            thickness: 48.0,
            vertical,
        };
        move |widget: &TaskbarWidget| {
            let view = model::resolve(widget, limits, appearance);
            renderer.measure(&view, metrics).unwrap()
        }
    }

    #[test]
    fn vertical_graphics_show_labels_even_without_percentages() {
        let (widgets, limits) = sample();
        let mut height = measure_widget(&limits, true);
        for mut widget in widgets {
            if !matches!(
                widget.style,
                TaskbarWidgetStyle::Rings
                    | TaskbarWidgetStyle::Bars
                    | TaskbarWidgetStyle::Nested
                    | TaskbarWidgetStyle::Meters
            ) {
                continue;
            }
            widget.indicators.truncate(1);
            widget.show_values = false;
            widget.show_labels = false;
            widget.show_pace_percentage = false;
            widget.reset = crate::settings::TaskbarResetDisplay::Off;
            let plain = height(&widget);
            widget.show_labels = true;
            assert!(height(&widget) > plain, "{:?}", widget.style);
        }
    }

    #[test]
    fn pace_percentage_expands_each_text_layout_but_leaves_dials_alone() {
        let (widgets, limits) = sample();
        let mut width = measure_widget(&limits, false);
        for mut widget in widgets {
            // Keep the caption on bars to exceed their minimum width.
            if widget.style != TaskbarWidgetStyle::Bars {
                widget.show_labels = false;
                widget.reset = crate::settings::TaskbarResetDisplay::Off;
            }
            for count in [2, 1] {
                widget.indicators.truncate(count);
                widget.show_pace_percentage = false;
                let plain = width(&widget);
                widget.show_pace_percentage = true;
                widget.color_pace = false;
                let uncolored = width(&widget);
                widget.color_pace = true;
                let colored = width(&widget);

                if widget.style == TaskbarWidgetStyle::Dials {
                    assert_eq!(plain, uncolored);
                    assert_eq!(plain, colored);
                } else {
                    assert!(
                        plain < uncolored && uncolored < colored,
                        "{:?}, {count} rows",
                        widget.style
                    );
                }
            }
        }
    }

    #[test]
    fn pace_percentage_shows_without_the_quota_percentage() {
        let (widgets, limits) = sample();
        let mut width = measure_widget(&limits, false);
        for mut widget in widgets {
            widget.show_values = false;
            widget.show_labels = false;
            widget.reset = crate::settings::TaskbarResetDisplay::Off;
            widget.show_pace_percentage = false;
            let plain = width(&widget);
            widget.show_pace_percentage = true;
            let paced = width(&widget);
            if widget.style == TaskbarWidgetStyle::Dials {
                assert_eq!(plain, paced);
            } else {
                assert!(plain < paced, "{:?}", widget.style);
            }
        }
    }

    #[test]
    fn every_style_lays_out_on_a_vertical_taskbar() {
        let (widgets, limits) = sample();
        let appearance = model::Appearance {
            light: false,
            colored_icons: true,
            accent: [0, 120, 212],
        };
        let mut renderer = render::Renderer::new().expect("Direct2D is available");
        let metrics = render::Metrics {
            scale: 1.5,
            thickness: 62.0,
            vertical: true,
        };
        for widget in &widgets {
            for show in [false, true] {
                let widget = TaskbarWidget {
                    show_icon: show,
                    show_labels: show,
                    show_values: show,
                    show_pace: show,
                    show_pace_percentage: show,
                    ..widget.clone()
                };
                let view = model::resolve(&widget, &limits, appearance);
                let length = renderer
                    .measure(&view, metrics)
                    .expect("the widget lays out");
                assert!(
                    (20.0..200.0).contains(&length),
                    "{:?} is {length} DIPs tall",
                    widget.style
                );
            }
        }
    }

    #[test]
    fn previews_render_every_style_at_common_scales() {
        let (widgets, limits) = sample();
        for light in [false, true] {
            for scale in [1.0, 1.25, 1.5, 2.0] {
                let appearance = model::Appearance {
                    light,
                    colored_icons: true,
                    accent: [0, 120, 212],
                };
                let preview =
                    preview(&widgets, &limits, appearance, scale, 48.0).expect("the strip renders");
                assert!(preview.width > 200.0);
                assert!((preview.height - 48.0).abs() < 1.0);
                if let Ok(dir) = std::env::var("TASKBAR_PREVIEW_DIR") {
                    let name =
                        format!("strip-{}-{scale}.png", if light { "light" } else { "dark" });
                    std::fs::write(std::path::Path::new(&dir).join(name), &preview.png).unwrap();
                }
            }
        }
    }
}

#[cfg(test)]
mod publish_tests {
    use super::*;
    use crate::{
        providers::registry::{
            ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID, ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID,
            ProviderKind,
        },
        quota::{
            history::{Cycle, Series},
            limits::{AdditionalLimit, LimitWindow, RateLimits},
        },
        usage::{DailyTokenUsage, TokenUsage, UsageStatistics},
    };

    #[test]
    fn display_limits_publish_path_preserves_fields_and_is_idempotent() {
        let now = chrono::Utc::now();
        let ag = ProviderId::primary(ProviderKind::Antigravity);
        let raw = ProviderLimits::from_entries([(
            ag,
            RateLimits {
                primary: LimitWindow {
                    used_percent: Some(25),
                    resets_at: Some(now + chrono::Duration::minutes(90)),
                    duration_minutes: Some(300),
                },
                secondary: LimitWindow {
                    used_percent: Some(40),
                    resets_at: Some(now + chrono::Duration::minutes(120)),
                    duration_minutes: Some(300),
                },
                additional_limits: vec![
                    AdditionalLimit {
                        id: ANTIGRAVITY_GEMINI_WEEKLY_LIMIT_ID.into(),
                        title: "Gemini weekly".into(),
                        window: LimitWindow {
                            used_percent: Some(99),
                            resets_at: Some(now + chrono::Duration::days(3)),
                            duration_minutes: Some(10_080),
                        },
                    },
                    AdditionalLimit {
                        id: ANTIGRAVITY_THIRD_PARTY_WEEKLY_LIMIT_ID.into(),
                        title: "Claude + GPT weekly".into(),
                        window: LimitWindow {
                            used_percent: Some(98),
                            resets_at: Some(now + chrono::Duration::days(2)),
                            duration_minutes: Some(10_080),
                        },
                    },
                ],
                quota_history: vec![Series {
                    id: "session".into(),
                    title: None,
                    cycles: vec![Cycle {
                        reset: now.timestamp(),
                        last: now.timestamp(),
                        points: vec![(now.timestamp(), 25)],
                    }],
                    imported: false,
                }],
                usage: UsageStatistics {
                    daily: vec![DailyTokenUsage {
                        date: now.date_naive(),
                        usage: TokenUsage {
                            input_tokens: 1_000,
                            ..TokenUsage::default()
                        },
                    }],
                    ..UsageStatistics::default()
                },
                ..RateLimits::default()
            },
        )]);

        let display = raw.clone().for_display();
        assert_eq!(raw.get(ag).primary.used_percent, Some(25));
        assert_eq!(display.get(ag).primary.used_percent, Some(100));
        assert_eq!(display.get(ag).secondary.used_percent, Some(100));
        assert_eq!(display.clone().for_display(), display);
        assert_eq!(display.get(ag).quota_history, raw.get(ag).quota_history);
        assert_eq!(display.get(ag).usage, raw.get(ag).usage);

        // Both cold-start (borrowed raw) and hot-path (owned display) publishers
        // accept snapshots without starting the taskbar host thread.
        publish_limits(&raw);
        publish_display_limits(display);
    }
}
