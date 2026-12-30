//! The Settings window: shell (title bar, sidebar, content plane), live
//! state and the helpers every page uses to read and edit settings.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, ScrollEvent,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    Transformation, Window, WindowControlArea, div, point, prelude::FluentBuilder, px, radians,
};

use super::widget_list::ListEditor;
use super::{
    Host,
    nav::{NavMode, Page, Tab, first_provider_page, provider_nav_order},
    providers::{
        CredentialStatus, LiveProviderData, ProviderDialog, ProviderReadiness, provider_readiness,
    },
};
use crate::app::AppState;
use crate::providers::drivers::InstallStatus;
use crate::settings::{ProviderId, ProviderInstance, Settings, TaskbarWidget, TrayWidget, store};
use crate::ui::gui::fx;
use crate::ui::gui::{
    input::{HasInputs, InputEvent, Inputs, TextInput},
    kit::{self, Button, Handler, Kit, eid},
    mark::icon,
    theme::{Fonts, Theme},
};
use crate::update::UpdatePhase;

const T3_SECTION: &str = "providers-t3";
const SIDEBAR_WIDTH: f32 = 264.0;
/// The sidebar narrows to this width in the minimum-size window.
const SIDEBAR_MIN_WIDTH: f32 = 208.0;
/// Window widths over which the sidebar narrows from full to minimum width.
const SIDEBAR_SHRINK_FROM: f32 = 1000.0;
const SIDEBAR_SHRINK_TO: f32 = super::WINDOW_MIN_SIZE.0;
const TITLEBAR_HEIGHT: f32 = 44.0;
const NAV_ITEM_HEIGHT: f32 = 36.0;
const NAV_ITEM_GAP: f32 = 2.0;
const CONTENT_MAX_WIDTH: f32 = 1000.0;
/// Smooth wheel scrolling: one notch glides over this duration.
const SCROLL_GLIDE: Duration = Duration::from_millis(140);

/// Import can replace an account or its tracked slots without bumping the
/// credential revision. Names and badges still do not trigger key reads.
#[derive(PartialEq, Eq)]
struct DetectionInput {
    id: String,
    source: crate::providers::instances::SourceKey,
    revision: u64,
    account: Option<String>,
    keys: Vec<String>,
    management_only: bool,
}

impl DetectionInput {
    fn new(instance: &ProviderInstance, management_only: bool) -> Self {
        let account = instance.openrouter.as_ref();
        Self {
            id: instance.id.clone(),
            source: instance.source_key(),
            revision: instance.credentials_revision,
            account: account.map(|account| account.id.clone()),
            keys: if management_only {
                Vec::new()
            } else if let Some(account) = account {
                account.api_key_ids.clone()
            } else {
                instance.opencode_keys().to_vec()
            },
            management_only,
        }
    }
}

pub(crate) struct SettingsWindow {
    pub(super) state: Arc<AppState>,
    pub(super) settings: Settings,
    pub(super) kit: Kit,
    pub(super) fonts: Fonts,
    /// Installed families offered by the Appearance font picker.
    pub(super) font_families: Vec<SharedString>,
    pub(super) font_picker: super::appearance::FontPicker,
    pub(super) currency_picker: super::general::CurrencyPicker,
    backdrop: super::backdrop::Backdrop,
    pub(super) focus: FocusHandle,
    // Navigation.
    pub(super) mode: NavMode,
    /// Direction of the pending sidebar swap (+1 into Providers, -1 back);
    /// consumed by the next navigation.
    pending_slide: Option<f32>,
    /// Direction the current page slid in from; 0 for in-place switches.
    nav_slide: f32,
    pub(super) root_tab: Tab,
    pub(super) return_tab: Tab,
    pub(super) page: Page,
    scroll: ScrollHandle,
    /// Page scroll position a wheel glide is heading to, while it runs.
    scroll_glide: Option<f32>,
    // Text inputs keyed by field id.
    inputs: Inputs<SettingsWindow>,
    // Provider pages.
    pub(super) install_statuses: HashMap<String, InstallStatus>,
    pub(super) credentials: HashMap<String, CredentialStatus>,
    detection_inputs: Option<Vec<DetectionInput>>,
    detection_revision: u64,
    detection_task: Option<Task<()>>,
    pub(super) status_revision: u64,
    language: crate::i18n::Language,
    pub(super) provider_dialog: Option<ProviderDialog>,
    pub(super) live: LiveProviderData,
    // Expanded cards (expanders, rules, tray widgets), by id.
    pub(super) expanded: HashSet<String>,
    // Notices, live data and modal state.
    notice: Option<(SharedString, kit::Severity, u64)>,
    notice_task: Option<Task<()>>,
    pub(super) update_phase: UpdatePhase,
    pub(super) log: SharedString,
    pub(super) streamdeck_phase: crate::surfaces::streamdeck::InstallPhase,
    pub(super) troubleshoot: Option<crate::app::troubleshoot::ToolPickerState>,
    pub(super) tray_list: ListEditor<TrayWidget>,
    pub(super) taskbar_list: ListEditor<TaskbarWidget>,
    pub(super) dock_list: ListEditor<TaskbarWidget>,
    pub(super) cmdpal_phase: crate::surfaces::cmdpal::InstallPhase,
    /// Whether the Command Palette extension package is registered.
    pub(super) cmdpal_installed: bool,
    pub(super) confirm_reset: bool,
    pub(super) clearing_usage: bool,
    /// The popup shortcut button is waiting for a key combination.
    pub(super) hotkey_recording: bool,
    /// The last combination pressed while recording had no modifier.
    pub(super) hotkey_rejected: bool,
    /// The popup shortcut as the desktop has it, and its open dialog.
    #[cfg(not(windows))]
    pub(super) desktop_shortcut: super::shortcut::DesktopShortcut,
    #[cfg(not(windows))]
    pub(super) shortcut_dialog: Option<super::shortcut::ShortcutDialog>,
    /// Dialogs that are open or still playing their exit transition.
    pub(super) overlays: Overlays,
    pub(super) tray_previews: super::tray::PreviewCache,
    pub(super) taskbar_previews: super::taskbar::PreviewCache,
    pub(super) theme_browser: super::vscode_themes::ThemeBrowser,
    _poll: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Host for SettingsWindow {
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

impl HasInputs for SettingsWindow {
    fn inputs(&self) -> &Inputs<Self> {
        &self.inputs
    }

    fn inputs_mut(&mut self) -> &mut Inputs<Self> {
        &mut self.inputs
    }
}

impl Focusable for SettingsWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SettingsWindow {
    pub(crate) fn new(state: Arc<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Always reload from disk so tray/popup open paths share the same
        // live values after an earlier toggle.
        let settings = store::read();
        let fonts = Fonts::resolve(cx);
        let page = Page::Root(Tab::General);
        let mut subscriptions = vec![cx.observe_window_appearance(window, |_, _, cx| cx.notify())];
        subscriptions.push(cx.on_release(|_, cx| {
            super::vscode_themes::end_theme_preview(cx);
            super::appearance::end_font_preview(cx);
            super::window_closed(false)
        }));
        window.on_window_should_close(cx, |_, cx| {
            super::vscode_themes::end_theme_preview(cx);
            super::appearance::end_font_preview(cx);
            super::window_closed(false);
            crate::app::hotkey::set_suspended(false);
            true
        });
        crate::app::hotkey::set_suspended(false);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let updates = Arc::clone(&state.updates);
        // Update state and the log tail are polled while the window lives.
        let poll = cx.spawn(async move |this, cx| {
            loop {
                let phase = updates.snapshot();
                let alive = this
                    .update(cx, |this, cx| {
                        let mut changed = false;
                        if this.update_phase != phase {
                            this.update_phase = phase;
                            changed = true;
                        }
                        if this.page == Page::Root(Tab::Log) {
                            let log = crate::platform::logger::tail_lines(100)
                                .unwrap_or_else(|error| error.to_string());
                            if this.log.as_ref() != log {
                                this.log = log.into();
                                changed = true;
                            }
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
            }
        });
        Self {
            update_phase: state.updates.snapshot(),
            live: LiveProviderData::from_limits(&state.current_limits().for_display()),
            backdrop: super::backdrop::Backdrop::install(window, super::WINDOW_MAX_SIZE),
            state,
            settings,
            kit: Kit::default(),
            fonts,
            font_families: crate::ui::gui::theme::installed_font_families(cx),
            font_picker: Default::default(),
            currency_picker: Default::default(),
            focus,
            mode: NavMode::Root,
            pending_slide: None,
            nav_slide: 0.0,
            root_tab: Tab::General,
            return_tab: Tab::General,
            page,
            scroll: ScrollHandle::new(),
            scroll_glide: None,
            inputs: Inputs::default(),
            install_statuses: HashMap::new(),
            credentials: HashMap::new(),
            detection_inputs: None,
            detection_revision: 0,
            detection_task: None,
            status_revision: 0,
            language: crate::i18n::current_language(),
            provider_dialog: None,
            expanded: HashSet::from([T3_SECTION.to_owned()]),
            notice: None,
            notice_task: None,
            log: SharedString::default(),
            streamdeck_phase: crate::surfaces::streamdeck::InstallPhase::Idle,
            troubleshoot: None,
            tray_list: ListEditor::default(),
            taskbar_list: ListEditor::default(),
            dock_list: ListEditor::default(),
            cmdpal_phase: crate::surfaces::cmdpal::InstallPhase::Idle,
            cmdpal_installed: crate::surfaces::cmdpal::is_installed(),
            confirm_reset: false,
            clearing_usage: false,
            hotkey_recording: false,
            hotkey_rejected: false,
            #[cfg(not(windows))]
            desktop_shortcut: super::shortcut::DesktopShortcut::load(cx),
            #[cfg(not(windows))]
            shortcut_dialog: None,
            overlays: Overlays::default(),
            tray_previews: Default::default(),
            taskbar_previews: Default::default(),
            theme_browser: Default::default(),
            _poll: poll,
            _subscriptions: subscriptions,
        }
    }

    // ----- settings ----------------------------------------------------------

    /// Adopt a committed snapshot unless more local edits are still queued;
    /// those keep showing until their own commit lands.
    pub(crate) fn apply_sync(&mut self, settings: Settings, cx: &mut Context<Self>) {
        if !store::has_pending() {
            self.settings = settings;
        }
        cx.refresh_windows();
        cx.notify();
    }

    /// Edit one instance by id.
    pub(super) fn edit_instance(
        &mut self,
        cx: &mut Context<Self>,
        provider: ProviderId,
        edit: impl FnOnce(&mut ProviderInstance),
    ) {
        self.edit(cx, move |settings| {
            if let Some(instance) = settings.instance_mut(provider) {
                edit(instance);
                instance.normalize();
            }
        });
    }

    pub(super) fn is_expanded(&self, id: &str) -> bool {
        self.expanded.contains(id)
    }

    pub(super) fn set_expanded(&mut self, id: impl Into<String>, expanded: bool) {
        let id = id.into();
        if expanded {
            self.expanded.insert(id);
        } else {
            self.expanded.remove(&id);
        }
    }

    pub(super) fn expand_handler(cx: &Context<Self>, id: impl Into<String>) -> Handler<bool> {
        let id = id.into();
        Self::h(cx, move |this, expanded, _, cx| {
            this.set_expanded(id.clone(), expanded);
            cx.notify();
        })
    }

    // ----- inputs ------------------------------------------------------------

    /// A persistent text input for `id`, synced to `value` when it changes
    /// elsewhere. `on_commit` runs on Enter ([`InputEvent::Submit`]) and when
    /// focus leaves ([`InputEvent::Blur`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn input(
        &mut self,
        id: impl Into<SharedString>,
        value: &str,
        placeholder: impl Into<SharedString>,
        password: bool,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_commit: impl Fn(&mut Self, String, InputEvent, &mut Window, &mut Context<Self>) + 'static,
    ) -> Entity<TextInput> {
        Inputs::input(
            self,
            id.into(),
            value,
            false,
            placeholder.into(),
            password,
            disabled,
            window,
            cx,
            on_commit,
        )
    }

    /// Drop inputs whose id starts with `prefix` (dialog fields), so the next
    /// dialog starts empty.
    pub(super) fn reset_inputs(&mut self, prefix: &str) {
        self.inputs.remove_prefixed(prefix);
    }

    pub(super) fn input_text(&self, id: &str, cx: &App) -> String {
        self.inputs
            .get(id)
            .map(|input| input.read(cx).text())
            .unwrap_or_default()
    }

    pub(super) fn focus_input(&self, id: &str, window: &mut Window, cx: &mut gpui::App) {
        if let Some(input) = self.inputs.get(id) {
            let focus = input.focus_handle(cx);
            window.focus(&focus, cx);
        }
    }

    // ----- notices -----------------------------------------------------------

    /// A transient success toast at the bottom of the content plane.
    pub(super) fn show_notice(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.show_notice_with_severity(kit::Severity::Success, message, cx);
    }

    pub(super) fn show_notice_with_severity(
        &mut self,
        severity: kit::Severity,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        let generation = self
            .notice
            .as_ref()
            .map_or(0, |(_, _, generation)| generation + 1);
        self.notice = Some((message.into(), severity, generation));
        self.notice_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3200))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .notice
                    .as_ref()
                    .is_some_and(|(_, _, current)| *current == generation)
                {
                    this.notice = None;
                    cx.notify();
                }
            });
        }));
        cx.notify();
    }

    // ----- navigation ----------------------------------------------------------

    pub(super) fn navigate(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page == page {
            return;
        }
        if self.credentials.values().any(CredentialStatus::failed) {
            self.status_revision = self.status_revision.wrapping_add(1);
        }
        self.page = page;
        self.stop_hotkey_recording();
        // A theme preview belongs to the Appearance page it was started on.
        super::vscode_themes::end_theme_preview(cx);
        self.font_picker.cancel_preview();
        super::appearance::end_font_preview(cx);
        self.nav_slide = self.pending_slide.take().unwrap_or(0.0);
        self.scroll = ScrollHandle::new();
        self.scroll_glide = None;
        self.kit.menus.close_silently();
        cx.notify();
    }

    /// External commands can arrive on top of a modal. Keep pending
    /// operations attached to their dialog and close any idle editors.
    pub(super) fn prepare_navigation(&mut self, cx: &mut Context<Self>) -> bool {
        if self
            .provider_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.checking)
        {
            return false;
        }
        #[cfg(not(windows))]
        {
            if self
                .shortcut_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.saving)
            {
                return false;
            }
            self.shortcut_dialog = None;
        }
        self.dismiss_provider_dialog(cx);
        self.troubleshoot = None;
        self.close_widget_dialog();
        self.close_open_vsx(cx);
        self.confirm_reset = false;
        self.kit.menus.close_silently();
        cx.notify();
        true
    }

    /// Shows a root tab, leaving the Providers drill-in if it is open.
    pub(super) fn open_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.set_mode(NavMode::Root);
        self.select_tab(tab, cx);
    }

    fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if tab == Tab::Providers {
            self.return_tab = if self.root_tab == Tab::Providers {
                Tab::General
            } else {
                self.root_tab
            };
            self.set_mode(NavMode::Providers);
            let first = first_provider_page(&self.settings.instances);
            self.navigate(first, cx);
            return;
        }
        self.root_tab = tab;
        self.navigate(Page::Root(tab), cx);
    }

    pub(super) fn leave_providers(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.provider_dialog.take() {
            dialog.login_control().cancel();
        }
        self.set_mode(NavMode::Root);
        self.root_tab = self.return_tab;
        self.navigate(Page::Root(self.return_tab), cx);
    }

    pub(super) fn select_provider(&mut self, provider: ProviderId, cx: &mut Context<Self>) {
        self.set_mode(NavMode::Providers);
        self.navigate(Page::Provider(provider), cx);
    }

    /// Switch the sidebar between the root list and the Providers pane; the
    /// next navigation slides both panes in from the side being entered.
    fn set_mode(&mut self, mode: NavMode) {
        if self.mode != mode {
            self.mode = mode;
            self.pending_slide = Some(match mode {
                NavMode::Providers => 1.0,
                NavMode::Root => -1.0,
            });
        }
    }

    // ----- provider detection --------------------------------------------------

    /// Re-run install detection when an instance's driver or paths change
    /// (or a dialog asks for a fresh look after saving credentials).
    fn refresh_detection(&mut self, cx: &mut Context<Self>) {
        let providers = self.mode == NavMode::Providers;
        if !providers && self.page != Page::Root(Tab::General) {
            return;
        }
        // General only needs the management-key status of enabled accounts.
        let relevant = |instance: &&ProviderInstance| {
            providers
                || (instance.enabled
                    && instance.driver == crate::providers::registry::ProviderKind::OpenRouter)
        };
        let inputs = self
            .settings
            .instances
            .iter()
            .filter(relevant)
            .map(|instance| DetectionInput::new(instance, !providers))
            .collect::<Vec<_>>();
        let revision = self.status_revision;
        if self.detection_inputs.as_ref() == Some(&inputs) && self.detection_revision == revision {
            return;
        }
        // Drop stale masks immediately, even when an ID was reused.
        self.detection_revision = revision;
        self.install_statuses
            .retain(|id, _| inputs.iter().any(|input| &input.id == id));
        self.credentials
            .retain(|id, _| inputs.iter().any(|input| &input.id == id));
        for input in &inputs {
            if self
                .detection_inputs
                .as_ref()
                .is_none_or(|previous| !previous.contains(input))
            {
                self.credentials.remove(&input.id);
                self.install_statuses.remove(&input.id);
            }
        }
        self.detection_inputs = Some(inputs);
        let instances: Vec<_> = self
            .settings
            .instances
            .iter()
            .filter(relevant)
            .cloned()
            .collect();
        self.detection_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let (statuses, credentials) = cx
                .background_executor()
                .spawn(async move {
                    let mut statuses = HashMap::new();
                    let mut credentials = HashMap::new();
                    for instance in &instances {
                        if providers {
                            statuses.insert(
                                instance.id.clone(),
                                crate::providers::drivers::detect(instance),
                            );
                        }
                        credentials.insert(
                            instance.id.clone(),
                            CredentialStatus::read(instance, !providers),
                        );
                    }
                    (statuses, credentials)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.install_statuses = statuses;
                this.credentials = credentials;
                cx.notify();
            });
        }));
    }

    pub(super) fn readiness(&self, provider: ProviderId) -> ProviderReadiness {
        if self
            .credentials
            .get(provider.id())
            .is_some_and(CredentialStatus::failed)
        {
            return ProviderReadiness::NeedsSetup;
        }
        self.install_statuses
            .get(provider.id())
            .map_or(ProviderReadiness::Checking, provider_readiness)
    }

    pub(super) fn install_status(&self, instance: &ProviderInstance) -> InstallStatus {
        self.install_statuses
            .get(&instance.id)
            .cloned()
            .unwrap_or_else(|| InstallStatus::checking(instance))
    }

    pub(super) fn instance(&self, provider: ProviderId) -> Option<&ProviderInstance> {
        self.settings.instance(provider)
    }

    // ----- keyboard ------------------------------------------------------------

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.record_hotkey(event, cx) {
            cx.stop_propagation();
            return;
        }
        #[cfg(not(windows))]
        if self.record_shortcut(event, cx) {
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key != "escape" {
            return;
        }
        if self.kit.menus.any_open() {
            self.kit.menus.close(window);
        } else if self.provider_dialog.is_some() {
            self.dismiss_provider_dialog(cx);
        } else if self.troubleshoot.is_some() {
            self.troubleshoot = None;
        } else if self.close_widget_dialog() || self.close_open_vsx(cx) {
        } else if self.confirm_reset {
            self.confirm_reset = false;
        } else if self.mode == NavMode::Providers {
            self.leave_providers(cx);
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    // ----- shell ------------------------------------------------------------

    fn titlebar(&self, k: &Kit) -> AnyElement {
        let theme = &k.theme;
        let caption = |id, glyph, area, close| kit::caption_button(k, id, glyph, area, close);
        kit::window_drag_area(div().id("settings-titlebar"))
            .flex()
            .items_center()
            .h(px(TITLEBAR_HEIGHT))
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
                        super::settings_window_title(),
                        12.0,
                        theme.text_secondary,
                    )),
            )
            .child(caption(
                "caption-min",
                "\u{E921}",
                WindowControlArea::Min,
                false,
            ))
            .child(caption(
                "caption-close",
                "\u{E8BB}",
                WindowControlArea::Close,
                true,
            ))
            .into_any_element()
    }

    fn nav_item(
        &self,
        k: &Kit,
        id: SharedString,
        leading: Option<AnyElement>,
        label: SharedString,
        selected: bool,
        dimmed: bool,
        trailing: Vec<AnyElement>,
        on_click: Handler<()>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = &k.theme;
        let hover = theme.subtle_hover;
        let selected_bg = theme.nav_selected;
        let key = kit::hover_key(&id);
        let (rest, target) = if selected {
            (selected_bg, selected_bg)
        } else {
            (gpui::transparent_black(), hover)
        };
        kit::hover_bg(k, div().id(eid(id)), key, rest, target)
            .flex()
            .items_center()
            .gap(px(12.0))
            .h(px(NAV_ITEM_HEIGHT))
            .px(px(14.0))
            .rounded(px(kit::CONTROL_RADIUS))
            .cursor_pointer()
            .on_click(move |_, window, cx| on_click((), window, cx))
            .children(
                leading.map(|leading| div().when(dimmed, |el| el.opacity(0.55)).child(leading)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.0))
                    .text_color(if dimmed {
                        theme.text_secondary
                    } else {
                        theme.text
                    })
                    .child(label),
            )
            .children(trailing)
    }

    /// The moving selection pill, positioned by item index.
    fn nav_indicator(k: &mut Kit, key: &str, index: Option<usize>) -> Option<AnyElement> {
        let index = index?;
        let pitch = NAV_ITEM_HEIGHT + NAV_ITEM_GAP;
        let target = index as f32 * pitch;
        let id = fx::key(("nav-pill", key));
        let (top, height) = k.fx.indicator(id, target, 16.0, fx::NORMAL);
        Some(
            div()
                .absolute()
                .left(px(0.0))
                .top(px(top + (NAV_ITEM_HEIGHT - height) / 2.0))
                .w(px(3.0))
                .h(px(height))
                .rounded_full()
                .bg(k.theme.accent)
                .into_any_element(),
        )
    }

    fn root_sidebar(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> AnyElement {
        let selected_index = Tab::ALL.iter().position(|tab| *tab == self.root_tab);
        let mut list = div().relative().flex().flex_col().gap(px(NAV_ITEM_GAP));
        for &tab in Tab::ALL {
            let trailing = if tab == Tab::Providers {
                vec![icon("caret-right", 12.0, k.theme.text_secondary).into_any_element()]
            } else {
                Vec::new()
            };
            let on_click = Self::h(cx, move |this, (), _, cx| this.select_tab(tab, cx));
            list = list.child(self.nav_item(
                k,
                format!("nav-{}", tab.tag()).into(),
                Some(crate::ui::gui::mark::image(tab.color_icon(), 18.0).into_any_element()),
                tab.label().into(),
                self.root_tab == tab,
                false,
                trailing,
                on_click,
            ));
        }
        list = list.children(Self::nav_indicator(k, "root", selected_index));
        let footer = match &self.update_phase {
            UpdatePhase::Available(update) => Some(self.update_card(k, update.version.clone())),
            _ => None,
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .id("sidebar-root-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .pt(px(4.0))
                    .child(list),
            )
            .children(footer.map(|footer| div().p(px(12.0)).child(footer)))
            .into_any_element()
    }

    fn update_card(&self, k: &Kit, version: String) -> AnyElement {
        let theme = &k.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(14.0))
            .rounded(px(kit::CARD_RADIUS))
            .bg(theme.accent_soft)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(icon("download-simple-fill", 14.0, theme.accent_text))
                    .child(kit::text(
                        crate::i18n::format(
                            "version-is-available",
                            &[("version", version.to_string())],
                        ),
                        13.0,
                        theme.text,
                    )),
            )
            .child(
                Button::new("sidebar-update", crate::i18n::tr("update-now"))
                    .accent()
                    .full_width()
                    .on_click(kit::handler(|(), _, _| install_update()))
                    .render(k),
            )
            .into_any_element()
    }

    fn providers_sidebar(&mut self, k: &mut Kit, cx: &mut Context<Self>) -> AnyElement {
        let instances = self.settings.instances.clone();
        let (enabled, disabled, synced) = provider_nav_order(&instances);
        let selected = match self.page {
            Page::Provider(provider) => Some(provider),
            _ => None,
        };
        let theme = k.theme.clone();
        let selected_index = selected.and_then(|provider| {
            enabled
                .iter()
                .position(|instance| instance.id == provider.id())
        });
        let mut list = div().relative().flex().flex_col().gap(px(NAV_ITEM_GAP));
        for instance in &enabled {
            list = list.child(self.provider_nav_item(k, instance, &instances, selected, cx));
        }
        list = list.children(Self::nav_indicator(k, "providers", selected_index));
        let open = self.is_expanded(T3_SECTION);
        let turn = k.fx.toggle(fx::key(T3_SECTION), open, fx::NORMAL);
        let height = k.fx.value(
            fx::key("t3-provider-height"),
            if open && !synced.is_empty() {
                synced.len() as f32 * (NAV_ITEM_HEIGHT + NAV_ITEM_GAP) - NAV_ITEM_GAP
            } else {
                0.0
            },
            fx::NORMAL,
        );
        let list = div()
            .flex()
            .flex_col()
            .children(kit::collapsible(
                k,
                fx::key("t3-section"),
                !synced.is_empty(),
                |k| {
                    let header = kit::hover_bg(
                        k,
                        div().id(T3_SECTION),
                        kit::hover_key(T3_SECTION),
                        gpui::transparent_black(),
                        theme.subtle_hover,
                    )
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(32.0))
                    .px(px(14.0))
                    .rounded(px(kit::CONTROL_RADIUS))
                    .cursor_pointer()
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child("T3 Code")
                    .child(
                        icon("caret-right", 12.0, theme.text_secondary).with_transformation(
                            Transformation::rotate(radians(std::f32::consts::FRAC_PI_2 * turn)),
                        ),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_expanded(T3_SECTION, !open);
                        cx.notify();
                    }));
                    let index = synced
                        .iter()
                        .position(|i| Some(i.provider_id()) == selected);
                    let mut rows = div().relative().flex().flex_col().gap(px(NAV_ITEM_GAP));
                    for instance in synced {
                        rows = rows
                            .child(self.provider_nav_item(k, instance, &instances, selected, cx));
                    }
                    div()
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(
                            div().h(px(height)).overflow_hidden().child(
                                rows.children(Self::nav_indicator(k, "t3-providers", index)),
                            ),
                        )
                        .when(!enabled.is_empty() || !disabled.is_empty(), |el| {
                            el.child(div().h(px(1.0)).mx(px(14.0)).my(px(10.0)).bg(theme.divider))
                        })
                        .into_any_element()
                },
            ))
            .child(list)
            .when(!disabled.is_empty(), |el| {
                let tiles = disabled
                    .iter()
                    .map(|instance| self.provider_nav_tile(k, instance, &instances, selected, cx))
                    .collect::<Vec<_>>();
                el.when(!enabled.is_empty(), |el| {
                    el.child(div().h(px(1.0)).mx(px(14.0)).my(px(10.0)).bg(theme.divider))
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(4.0))
                        .px(px(6.0))
                        .pb(px(8.0))
                        .children(tiles),
                )
            });

        let back = Self::h(cx, |this, (), _, cx| this.leave_providers(cx));
        let back_enabled = self.provider_dialog.is_none();
        let header = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(8.0))
            .pb(px(8.0))
            .child(
                Button::icon_only("providers-back", "caret-left")
                    .ghost()
                    .tooltip(crate::i18n::tr("back"))
                    .disabled(!back_enabled)
                    .on_click(back)
                    .render(k),
            )
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::i18n::tr("providers")),
            );
        let add = Self::h(cx, |this, (), window, cx| {
            this.open_provider_dialog(ProviderDialog::add_instance(), window, cx)
        });
        let footer = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .p(px(12.0))
            .child(
                Button::new("providers-add", crate::i18n::tr("add-provider"))
                    .accent()
                    .with_icon("plus-bold")
                    .full_width()
                    .on_click(add)
                    .render(k),
            )
            .child(Self::missing_provider_card(k));
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(
                div()
                    .id("sidebar-providers-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .child(list),
            )
            .child(footer)
            .into_any_element()
    }

    /// Sidebar footer card pointing at the two ways to get a provider added.
    fn missing_provider_card(k: &Kit) -> AnyElement {
        let theme = &k.theme;
        let action =
            |id: &'static str, glyph: &'static str, label: &'static str, url: &'static str| {
                let hover = theme.subtle_hover;
                let pressed = theme.subtle_pressed;
                kit::hover_bg(
                    k,
                    div().id(id),
                    kit::hover_key(id),
                    gpui::transparent_black(),
                    hover,
                )
                .flex()
                .items_center()
                .gap(px(10.0))
                .h(px(32.0))
                .px(px(8.0))
                .rounded(px(kit::CONTROL_RADIUS))
                .cursor_pointer()
                .active(move |style| style.bg(pressed))
                .on_click(move |_, _, _| open_url(url))
                .child(crate::ui::gui::mark::icon(glyph, 16.0, theme.accent_text))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(kit::text(label, 13.0, theme.text)),
                )
                .child(crate::ui::gui::mark::icon(
                    "arrow-square-out",
                    12.0,
                    theme.text_tertiary,
                ))
            };
        div()
            .flex()
            .flex_col()
            .rounded(px(kit::CARD_RADIUS))
            .bg(theme.card)
            .shadow(kit::card_shadow(theme))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .p(px(12.0))
                    .child(
                        div()
                            .size(px(34.0))
                            .flex_none()
                            .rounded(px(8.0))
                            .bg(theme.accent_soft)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(crate::ui::gui::mark::icon(
                                "puzzle-piece-fill",
                                16.0,
                                theme.accent_text,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .line_height(px(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(crate::i18n::tr("missing-a-provider")),
                            )
                            .child(
                                kit::text(
                                    crate::i18n::tr("ask-for-it-or-build-it-yourself"),
                                    12.0,
                                    theme.text_secondary,
                                )
                                .line_height(px(16.0)),
                            ),
                    ),
            )
            .child(div().h(px(1.0)).mx(px(12.0)).bg(theme.divider))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .p(px(4.0))
                    .child(action(
                        "missing-issue",
                        "chat-centered-text-fill",
                        crate::i18n::tr("request-a-provider"),
                        crate::update::PROVIDER_REQUEST_ISSUE_URL,
                    ))
                    .child(action(
                        "missing-pr",
                        "git-pull-request-fill",
                        crate::i18n::tr("contribute-one"),
                        crate::update::CONTRIBUTING_URL,
                    )),
            )
            .into_any_element()
    }

    fn provider_nav_item(
        &self,
        k: &Kit,
        instance: &ProviderInstance,
        instances: &[ProviderInstance],
        selected: Option<ProviderId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &k.theme;
        let provider = instance.provider_id();
        let color = if instance.enabled {
            crate::ui::gui::color::brand(instance.driver, theme.dark)
        } else {
            theme.glyph()
        };
        let badge = crate::providers::instances::shares_driver(instance, instances)
            .then(|| instance.badge());
        let mut trailing = Vec::new();
        if instance.enabled {
            let keys = instance
                .openrouter
                .as_ref()
                .map_or(0, |account| account.api_key_ids.len());
            if keys > 0 {
                trailing.push(
                    div()
                        .px(px(6.0))
                        .rounded_full()
                        .bg(theme.accent)
                        .text_size(px(11.0))
                        .text_color(theme.on_accent)
                        .child(keys.to_string())
                        .into_any_element(),
                );
            }
            match self.readiness(provider) {
                ProviderReadiness::Ready => trailing.push(kit::status_dot(theme.success)),
                ProviderReadiness::NeedsSetup => trailing.push(kit::status_dot(theme.caution)),
                ProviderReadiness::Checking => {}
            }
        }
        let on_click = Self::h(cx, move |this, (), _, cx| {
            this.select_provider(provider, cx);
        });
        let item = self.nav_item(
            k,
            format!("nav-provider-{}", instance.id).into(),
            Some(
                crate::ui::gui::mark::provider_mark(
                    crate::providers::registry::icon(instance.driver),
                    16.0,
                    color,
                    badge.as_ref(),
                    k.theme.plate(),
                )
                .into_any_element(),
            ),
            instance.display_name().into(),
            selected == Some(provider),
            !instance.enabled,
            trailing,
            on_click,
        );
        if instance.t3_id.is_some() {
            return item.into_any_element();
        }
        Self::draggable_provider(item, instance, theme, cx)
    }

    fn draggable_provider(
        item: gpui::Stateful<gpui::Div>,
        instance: &ProviderInstance,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Drag within the same group to reorder.
        let dragged = DraggedProvider {
            id: instance.id.clone(),
            enabled: instance.enabled,
            label: instance.display_name().into(),
            theme: theme.clone(),
        };
        let target_id = instance.id.clone();
        let target_enabled = instance.enabled;
        let drop_color = theme.accent_soft;
        item.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .drag_over::<DraggedProvider>(move |style, dragged, _, _| {
                if dragged.enabled == target_enabled {
                    style.bg(drop_color)
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedProvider, _, cx| {
                this.reorder_provider(&dragged.id, &target_id, cx);
            }))
            .into_any_element()
    }

    /// An icon-only tile for a provider that is turned off.
    fn provider_nav_tile(
        &self,
        k: &Kit,
        instance: &ProviderInstance,
        instances: &[ProviderInstance],
        selected: Option<ProviderId>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &k.theme;
        let provider = instance.provider_id();
        let is_selected = selected == Some(provider);
        let hover = theme.subtle_hover;
        let color = if is_selected {
            crate::ui::gui::color::brand(instance.driver, theme.dark)
        } else {
            theme.glyph()
        };
        let badge = (instance.t3_id.is_some()
            || crate::providers::instances::shares_driver(instance, instances))
        .then(|| instance.badge());
        let tile_id = format!("nav-provider-{}", instance.id);
        let (rest, target) = if is_selected {
            (theme.accent_soft, theme.accent_soft)
        } else {
            (gpui::transparent_black(), hover)
        };
        let tile = kit::hover_bg(
            k,
            div().id(eid(tile_id.clone())),
            kit::hover_key(&tile_id),
            rest,
            target,
        )
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .size(px(40.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| this.select_provider(provider, cx)))
        .child(crate::ui::gui::mark::provider_mark(
            crate::providers::registry::icon(instance.driver),
            18.0,
            color,
            badge.as_ref(),
            k.theme.plate(),
        ));
        let tile = kit::with_tooltip(k, tile, instance.display_name());
        Self::draggable_provider(tile, instance, theme, cx)
    }

    fn reorder_provider(&mut self, from: &str, to: &str, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        let (from, to) = (from.to_owned(), to.to_owned());
        self.edit(cx, move |settings| {
            let (Some(from), Some(to)) = (
                settings.resolve_provider(&from),
                settings.resolve_provider(&to),
            ) else {
                return;
            };
            let enabled = settings.is_enabled(from);
            if settings.is_enabled(to) != enabled {
                return;
            }
            let group: Vec<_> = settings
                .provider_ids()
                .into_iter()
                .filter(|provider| {
                    settings.is_enabled(*provider) == enabled
                        && (!enabled
                            || settings
                                .instance(*provider)
                                .is_some_and(|i| i.t3_id.is_none()))
                })
                .collect();
            settings.reorder_providers(from, to, &group);
        });
    }

    fn page_body(
        &mut self,
        k: &mut Kit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        match self.page {
            Page::Root(tab) => {
                let (title, mut rows) = match tab {
                    Tab::General => (crate::i18n::tr("general"), self.general_page(k, window, cx)),
                    Tab::Appearance => (
                        crate::i18n::tr("appearance"),
                        self.appearance_page(k, window, cx),
                    ),
                    Tab::Popup => (crate::i18n::tr("customize"), self.customize_page(k, cx)),
                    Tab::Schedule => (
                        crate::i18n::tr("limit-activation"),
                        self.activation_page(k, cx),
                    ),
                    Tab::Tray => (crate::i18n::tr("tray"), self.tray_page(k, window, cx)),
                    Tab::Taskbar => (crate::i18n::tr("taskbar"), self.taskbar_page(k, window, cx)),
                    Tab::Notifications => (
                        crate::i18n::tr("notifications"),
                        self.notifications_page(k, cx),
                    ),
                    Tab::Advanced => (crate::i18n::tr("advanced"), self.advanced_page(k, cx)),
                    Tab::Log => (crate::i18n::tr("log"), self.log_page(k, cx)),
                    Tab::Integrations => (
                        crate::i18n::tr("integrations"),
                        self.integrations_page(k, cx),
                    ),
                    Tab::About => ("", self.about_page(k, cx)),
                    Tab::Providers => (crate::i18n::tr("providers"), Vec::new()),
                };
                if !title.is_empty() {
                    rows.insert(0, kit::page_title(k, title));
                }
                rows
            }
            Page::Provider(provider) => self.provider_page(provider, k, window, cx),
            Page::NoProviders => self.no_providers_page(k, cx),
        }
    }

    /// Turns GPUI's instant wheel jump into a glide. GPUI's own scroll
    /// listener on the same element runs first and has already moved the
    /// offset by the wheel delta; take that back and glide there instead.
    fn on_page_wheel(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let delta = f32::from(event.delta.pixel_delta(window.line_height()).y);
        if delta == 0.0 {
            return;
        }
        let offset = self.scroll.offset();
        let current = -(f32::from(offset.y) - delta);
        self.scroll.set_offset(point(offset.x, px(-current)));
        let max = f32::from(self.scroll.max_offset().y).max(0.0);
        let base = match self.scroll_glide {
            Some(target) => target,
            None => {
                let current = current.clamp(0.0, max);
                self.kit.fx.snap(fx::key("settings-page-scroll"), current);
                current
            }
        };
        self.scroll_glide = Some((base - delta).clamp(0.0, max));
        cx.notify();
    }

    /// Advances a running wheel glide by one frame.
    fn step_scroll_glide(&mut self, k: &mut Kit) {
        let Some(target) = self.scroll_glide else {
            return;
        };
        let target = target.min(f32::from(self.scroll.max_offset().y).max(0.0));
        let y =
            k.fx.value(fx::key("settings-page-scroll"), target, SCROLL_GLIDE);
        self.scroll
            .set_offset(point(self.scroll.offset().x, px(-y)));
        if (y - target).abs() < 0.5 {
            self.scroll_glide = None;
        }
    }

    fn content(&mut self, k: &mut Kit, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.step_scroll_glide(k);
        let page_key = self.page.key();
        let rows = self.page_body(k, window, cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .w_full()
            .max_w(px(CONTENT_MAX_WIDTH))
            .children(rows);
        let body = kit::slide_in(
            k,
            format!("{page_key}-appear"),
            body.into_any_element(),
            self.nav_slide,
            false,
        );
        let scroller = div()
            .id(eid(format!("{page_key}-scroll")))
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(cx.listener(Self::on_page_wheel))
            .child(
                div()
                    .flex()
                    .justify_center()
                    .px(px(40.0))
                    .pt(px(32.0))
                    .pb(px(48.0))
                    .child(body),
            );
        let notice = self.notice.as_ref().map(|(message, severity, generation)| {
            kit::appear(
                k,
                format!("notice-{generation}"),
                div()
                    .shadow_lg()
                    .rounded(px(kit::CARD_RADIUS))
                    .child(kit::info_bar(k, *severity, message.clone()))
                    .into_any_element(),
            )
        });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded_tl(px(12.0))
            .bg(k.theme.layer)
            .overflow_hidden()
            .child(scroller)
            .children(kit::scrollbar(k, &self.scroll))
            .children(notice.map(|notice| {
                div()
                    .absolute()
                    .bottom(px(20.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(div().w_full().max_w(px(520.0)).px(px(24.0)).child(notice))
            }))
            .into_any_element()
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let language = crate::i18n::current_language();
        if self.language != language {
            self.language = language;
            self.status_revision = self.status_revision.wrapping_add(1);
        }
        window.set_window_title(super::settings_window_title());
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
        k.page_scroll = Some(self.scroll.clone());
        self.refresh_detection(cx);
        // A deleted instance must not stay selected.
        if let Page::Provider(provider) = self.page
            && self.instance(provider).is_none()
        {
            self.page = first_provider_page(&self.settings.instances);
        }

        let titlebar = self.titlebar(&k);
        let sidebar_width = sidebar_width(f32::from(window.viewport_size().width));
        let sidebar_mode = self.mode;
        let sidebar = match sidebar_mode {
            NavMode::Root => self.root_sidebar(&mut k, cx),
            NavMode::Providers => self.providers_sidebar(&mut k, cx),
        };
        let sidebar = kit::slide_in(
            &k,
            format!("sidebar-{sidebar_mode:?}"),
            sidebar,
            match sidebar_mode {
                NavMode::Providers => 1.0,
                NavMode::Root => -1.0,
            },
            true,
        );
        let content = self.content(&mut k, window, cx);
        let mut overlays: Vec<AnyElement> = Vec::new();
        overlays.extend(self.provider_dialog_overlay(&mut k, window, cx));
        overlays.extend(self.troubleshoot_overlay(&mut k, cx));
        overlays.extend(self.tray_dialog_overlay(&mut k, window, cx));
        overlays.extend(self.taskbar_dialog_overlay(&mut k, window, cx));
        overlays.extend(self.dock_dialog_overlay(&mut k, window, cx));
        overlays.extend(self.reset_confirm_overlay(&mut k, cx));
        overlays.extend(self.open_vsx_overlay(&mut k, window, cx));
        #[cfg(not(windows))]
        overlays.extend(self.shortcut_overlay(&mut k, cx));
        k.end_frame(window);
        let theme = k.theme.clone();
        self.kit = k;

        div()
            .id("settings-root")
            .on_key_down(cx.listener(Self::on_key_down))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .font_family(theme.font.clone())
            .text_color(theme.text)
            .bg(theme.window_bg)
            .child(titlebar)
            .child(
                // Focus is tracked below the title bar: a focusable element
                // prevents default on mouse down, and GPUI then swallows the
                // non-client click that would drag or press a caption button.
                div()
                    .id("settings-body")
                    .track_focus(&self.focus)
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(sidebar_width))
                            .flex_none()
                            .h_full()
                            .overflow_hidden()
                            .pb(px(4.0))
                            .child(sidebar),
                    )
                    .child(content),
            )
            .children(overlays)
    }
}

/// Sidebar width for a window `width` wide. It follows the window edge
/// continuously, so narrowing gives the page room without a layout jump.
fn sidebar_width(width: f32) -> f32 {
    let t =
        ((width - SIDEBAR_SHRINK_TO) / (SIDEBAR_SHRINK_FROM - SIDEBAR_SHRINK_TO)).clamp(0.0, 1.0);
    SIDEBAR_MIN_WIDTH + (SIDEBAR_WIDTH - SIDEBAR_MIN_WIDTH) * t
}

/// Last shown state of each dialog, kept while it fades out.
#[derive(Default)]
pub(super) struct Overlays {
    pub(super) provider: kit::Presence<ProviderDialog>,
    pub(super) troubleshoot: kit::Presence<crate::app::troubleshoot::ToolPickerState>,
    pub(super) reset: kit::Presence<()>,
    pub(super) open_vsx: kit::Presence<()>,
    #[cfg(not(windows))]
    pub(super) shortcut: kit::Presence<super::shortcut::ShortcutDialog>,
}

/// Drag payload for reordering providers in the sidebar.
#[derive(Clone)]
struct DraggedProvider {
    id: String,
    enabled: bool,
    label: SharedString,
    theme: Theme,
}

impl Render for DraggedProvider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family(self.theme.font.clone())
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(kit::CONTROL_RADIUS))
            .bg(self.theme.popover)
            .text_size(px(13.0))
            .text_color(self.theme.text)
            .shadow(kit::float_shadow(&self.theme, 6.0))
            .child(self.label.clone())
    }
}

pub(super) fn open_url(url: &str) {
    if let Err(error) = crate::platform::shell::open_url(url) {
        eprintln!("failed to open {url}: {error:#}");
    }
}

pub(super) fn install_update() {
    // Failures are reported on the update card.
    std::thread::spawn(|| {
        let _ = crate::update::apply_pending_update();
    });
}

#[cfg(test)]
mod detection_tests {
    use super::*;
    use crate::providers::registry::ProviderKind;

    #[test]
    fn detection_tracks_credentials_and_imported_slots_but_not_names() {
        let mut instance = ProviderInstance::primary(ProviderKind::OpenRouter);
        instance.openrouter = Some(crate::settings::OpenRouterAccount::default());
        let before = DetectionInput::new(&instance, false);
        instance.name = "Another name".into();
        assert!(before == DetectionInput::new(&instance, false));
        instance.credentials_revision += 1;
        assert!(before != DetectionInput::new(&instance, false));
        instance.credentials_revision -= 1;
        instance
            .openrouter
            .as_mut()
            .unwrap()
            .api_key_ids
            .push("new".into());
        assert!(before != DetectionInput::new(&instance, false));
        let management = DetectionInput::new(&instance, true);
        assert!(management != DetectionInput::new(&instance, false));
        instance.openrouter.as_mut().unwrap().id.push_str("-other");
        assert!(management != DetectionInput::new(&instance, true));
    }
}
