//! Modular Home widget gallery window shown while editing Home.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(not(windows))]
use gpui::Pixels;
use gpui::{
    AnyElement, App, AppContext, Bounds, ClickEvent, Context, DragMoveEvent, Entity, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseUpEvent,
    ParentElement, PathBuilder, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Subscription, TitlebarOptions, Transformation, Window, WindowBackgroundAppearance,
    WindowBounds, WindowControlArea, WindowHandle, WindowKind, WindowOptions, canvas, div, point,
    px, radians, relative, size,
};

use super::{
    components::{body_strong, caption, nowrap},
    drag_bridge,
    root::{PopupRoot, SnapshotSlot, eid},
    theme::Palette,
};
use crate::{
    providers::{
        instances::ProviderId,
        registry::{
            self, ProviderKind, credits_brick_id, history_brick_id, keys_brick_id, resets_brick_id,
            spending_brick_id, usage_brick_id,
        },
    },
    quota::limits::{LimitWindow, RateLimits},
    ui::{
        gui::{
            color::{HslaExt, system_dark},
            fx::{self, Fx},
            kit::{self, Kit},
            mark::{icon, provider_mark},
            theme::{Fonts, Theme},
        },
        popup_window::{
            formatting::credits_display_value,
            home_gallery::{
                self, HomeCatalogEntry, HomeCatalogItem, HomeCatalogRow, HomeCatalogRowKind,
            },
            model,
            state::UiState,
        },
        settings_window::backdrop::Backdrop,
    },
    usage::overview::UsageBucket,
};

const GALLERY_WIDTH: f32 = 560.0;
const GALLERY_HEIGHT: f32 = 600.0;
const GALLERY_MIN_SIZE: (f32, f32) = (420.0, 360.0);
const GALLERY_MAX_SIZE: (f32, f32) = (960.0, 900.0);
const TITLEBAR_HEIGHT: f32 = 38.0;
const TILE_WIDTH: f32 = 196.0;
const SHELF_GAP: f32 = 8.0;
const SHELF_SCROLL_STEP: f32 = TILE_WIDTH + SHELF_GAP;
/// Body padding (16 + 16) plus the scrollbar gutter (`pr(10)`) beside the shelf.
const SHELF_HORIZONTAL_CHROME: f32 = 42.0;

fn shelf_content_width(count: usize) -> f32 {
    if count == 0 {
        0.0
    } else {
        count as f32 * TILE_WIDTH + (count - 1) as f32 * SHELF_GAP
    }
}

/// Whether the shelf overflows, and which arrows can move, from the window
/// width of this frame. `ScrollHandle::max_offset` is still the previous
/// frame's value during render, so a narrower window would keep the arrows
/// hidden until something else repainted.
fn shelf_scroll_state(count: usize, window_width: f32, offset_x: f32) -> (bool, bool, bool) {
    if window_width <= 1.0 {
        let scrollable = count > 2;
        return (scrollable, offset_x < -0.5, scrollable);
    }
    let viewport = (window_width - SHELF_HORIZONTAL_CHROME).max(0.0);
    let max_x = (shelf_content_width(count) - viewport).max(0.0);
    let scrollable = max_x > 0.5;
    let can_left = offset_x < -0.5;
    let can_right = scrollable && offset_x > -max_x + 0.5;
    (scrollable, can_left, can_right)
}

fn nudge_shelf(handle: &ScrollHandle, delta_x: f32) {
    let offset = handle.offset();
    let max = f32::from(handle.max_offset().x).max(0.0);
    let next_x = (f32::from(offset.x) + delta_x).clamp(-max, 0.0);
    handle.set_offset(point(px(next_x), offset.y));
}

static GALLERY_OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static GALLERY_WINDOW: RefCell<Option<WindowHandle<GalleryWindow>>> = const { RefCell::new(None) };
    static GALLERY_OPENING: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn is_open() -> bool {
    GALLERY_OPEN.load(Ordering::SeqCst)
}

pub(crate) fn open(popup: Entity<PopupRoot>, cx: &mut App) {
    if let Some(handle) = GALLERY_WINDOW.with(|slot| *slot.borrow()) {
        let alive = handle
            .update(cx, |_, window, cx| {
                activate_window(window);
                cx.notify();
            })
            .is_ok();
        if alive {
            GALLERY_OPEN.store(true, Ordering::SeqCst);
            return;
        }
        GALLERY_WINDOW.with(|slot| slot.borrow_mut().take());
    }
    if GALLERY_OPENING.with(|slot| slot.get()) {
        return;
    }
    GALLERY_OPENING.with(|slot| slot.set(true));
    GALLERY_OPEN.store(true, Ordering::SeqCst);

    cx.spawn(async move |cx| {
        let options = cx.update(|cx| gallery_window_options(cx));
        let opened = cx
            .open_window(options, {
                let popup = popup.clone();
                move |window, cx| cx.new(|cx| GalleryWindow::new(popup, window, cx))
            })
            .await;

        let handle = match opened {
            Ok(handle) => handle,
            Err(error) => {
                GALLERY_OPENING.with(|slot| slot.set(false));
                GALLERY_OPEN.store(false, Ordering::SeqCst);
                eprintln!("Could not open home widget gallery: {error:#}");
                return;
            }
        };

        let still_editing =
            GALLERY_OPEN.load(Ordering::SeqCst) && popup.update(cx, |root, _| root.home_editing);
        GALLERY_OPENING.with(|slot| slot.set(false));
        if !still_editing {
            GALLERY_OPEN.store(false, Ordering::SeqCst);
            drag_bridge::clear_gallery();
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            return;
        }

        GALLERY_WINDOW.with(|slot| *slot.borrow_mut() = Some(handle));

        #[cfg(windows)]
        let positioned = position_beside_popup_windows(&handle, cx);

        let _ = handle.update(cx, |_, window, _| activate_window(window));

        #[cfg(windows)]
        if !positioned {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(60))
                .await;
            if GALLERY_OPEN.load(Ordering::SeqCst) {
                let _ = position_beside_popup_windows(&handle, cx);
            }
        }
    })
    .detach();
}

pub(crate) fn close(cx: &mut App) {
    GALLERY_OPEN.store(false, Ordering::SeqCst);
    GALLERY_OPENING.with(|slot| slot.set(false));
    drag_bridge::clear_gallery();
    drag_bridge::reset_hover();
    let Some(handle) = GALLERY_WINDOW.with(|slot| slot.borrow_mut().take()) else {
        return;
    };
    cx.spawn(async move |cx| {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    })
    .detach();
}

pub(crate) fn refresh(cx: &mut App) {
    let Some(handle) = GALLERY_WINDOW.with(|slot| *slot.borrow()) else {
        return;
    };
    cx.spawn(async move |cx| {
        let _ = handle.update(cx, |_, _, cx| cx.notify());
    })
    .detach();
}

pub(crate) fn set_remove_hover(label: Option<SharedString>, cx: &mut App) {
    let Some(handle) = GALLERY_WINDOW.with(|slot| *slot.borrow()) else {
        return;
    };
    cx.spawn(async move |cx| {
        let _ = handle.update(cx, |gallery, _, cx| {
            if gallery.remove_hover != label {
                gallery.remove_hover = label;
                cx.notify();
            }
        });
    })
    .detach();
}

fn activate_window(window: &gpui::Window) {
    #[cfg(not(windows))]
    if let Some(token) = crate::platform::linux::instance::take_activation_token() {
        crate::platform::linux::window::activate_window_with_token(window, token);
        return;
    }
    window.activate_window();
}

fn gallery_window_options(cx: &App) -> WindowOptions {
    #[cfg(not(windows))]
    let bounds = linux_initial_bounds(cx);
    #[cfg(windows)]
    let bounds = Bounds::centered(None, size(px(GALLERY_WIDTH), px(GALLERY_HEIGHT)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(crate::i18n::tr("home-widgets").into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(0.0), px(0.0))),
        }),
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_movable: true,
        is_resizable: true,
        is_minimizable: false,
        display_id: None,
        #[cfg(windows)]
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        #[cfg(not(windows))]
        window_background: WindowBackgroundAppearance::Opaque,
        #[cfg(windows)]
        app_id: Some("CodexMinibar".into()),
        #[cfg(not(windows))]
        app_id: Some(crate::platform::linux::identity::APP_ID.into()),
        window_min_size: Some(size(px(GALLERY_MIN_SIZE.0), px(GALLERY_MIN_SIZE.1))),
        window_decorations: (!cfg!(windows)).then_some(gpui::WindowDecorations::Client),
        tabbing_identifier: None,
        ..Default::default()
    }
}

#[cfg(not(windows))]
fn linux_initial_bounds(cx: &App) -> Bounds<Pixels> {
    if cx.compositor_name() == "X11"
        && let Some(popup) = drag_bridge::popup_bounds()
    {
        let gap = px(12.0);
        let x = if popup.origin.x - gap - px(GALLERY_WIDTH) >= px(16.0) {
            popup.origin.x - gap - px(GALLERY_WIDTH)
        } else {
            popup.origin.x + popup.size.width + gap
        };
        let y = (popup.origin.y + popup.size.height - px(GALLERY_HEIGHT)).max(px(24.0));
        return Bounds {
            origin: point(x, y),
            size: size(px(GALLERY_WIDTH), px(GALLERY_HEIGHT)),
        };
    }
    Bounds::centered(None, size(px(GALLERY_WIDTH), px(GALLERY_HEIGHT)), cx)
}

#[cfg(windows)]
fn position_beside_popup_windows(
    handle: &WindowHandle<GalleryWindow>,
    cx: &mut gpui::AsyncApp,
) -> bool {
    let surface = crate::ui::popup::surface_rect();
    if surface.right <= surface.left || surface.bottom <= surface.top {
        return false;
    }
    let hwnd = handle
        .update(cx, |_, window, _| crate::ui::gui::hwnd_from_window(window))
        .ok()
        .flatten();
    let Some(hwnd) = hwnd else {
        return false;
    };
    let anchor_x = (surface.left + surface.right) / 2;
    let anchor_y = (surface.top + surface.bottom) / 2;
    let monitor = super::win32::monitor_for_point(anchor_x, anchor_y);
    let scale = monitor.scale();
    let margin = (12.0 * scale).round() as i32;
    let gap = (12.0 * scale).round() as i32;
    let width = (f64::from(GALLERY_WIDTH) * scale)
        .round()
        .min(f64::from((monitor.work.width() - margin * 2).max(320))) as i32;
    let height = (f64::from(GALLERY_HEIGHT) * scale)
        .round()
        .min(f64::from((monitor.work.height() - margin * 2).max(280))) as i32;

    let left = if surface.left - gap - width >= monitor.work.left + margin {
        surface.left - gap - width
    } else if surface.right + gap + width <= monitor.work.right - margin {
        surface.right + gap
    } else {
        (monitor.work.left + margin)
            .max((surface.left - gap - width).min(monitor.work.right - margin - width))
    };
    let top = (surface.bottom - height).clamp(
        monitor.work.top + margin,
        (monitor.work.bottom - margin - height).max(monitor.work.top + margin),
    );
    let rect = super::win32::Rect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    };
    super::win32::place_topmost(hwnd, rect);
    if super::win32::window_rect(hwnd) != rect {
        super::win32::place_topmost(hwnd, rect);
    }
    true
}

#[derive(Clone)]
struct GalleryDrag {
    item: HomeCatalogItem,
    label: SharedString,
    palette: Palette,
    source_window: gpui::WindowId,
}

impl Render for GalleryDrag {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if window.window_handle().window_id() != self.source_window || drag_bridge::is_over_popup()
        {
            return div();
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(6.0))
            .bg(self.palette.solid_background.opacity(0.95))
            .border_1()
            .border_color(self.palette.accent.opacity(0.65))
            .shadow_md()
            .font_family(self.palette.font_family.clone())
            .child(icon("fluent-drag", 14.0, self.palette.chrome_icon))
            .child(body_strong(self.label.clone(), self.palette.text_primary))
    }
}

pub(crate) struct GalleryWindow {
    popup: Entity<PopupRoot>,
    backdrop: Backdrop,
    kit: Kit,
    fx: Fx,
    focus: FocusHandle,
    scroll: ScrollHandle,
    row_scrolls: HashMap<String, ScrollHandle>,
    active_drag: Option<GalleryDrag>,
    remove_hover: Option<SharedString>,
    hovered: Option<u64>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for GalleryWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl GalleryWindow {
    fn new(popup: Entity<PopupRoot>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let backdrop = Backdrop::install(window, GALLERY_MAX_SIZE);
        #[cfg(windows)]
        if let Some(hwnd) = crate::ui::gui::hwnd_from_window(window) {
            super::win32::set_topmost(hwnd);
        }
        let appearance = cx.observe_window_appearance(window, |_, _, cx| cx.notify());
        let popup_on_close = popup.clone();
        window.on_window_should_close(cx, move |_, cx| {
            on_gallery_closing(&popup_on_close, cx);
            true
        });
        let popup_on_release = popup.clone();
        let release = cx.on_release(move |_, cx| {
            on_gallery_closing(&popup_on_release, cx);
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            popup,
            backdrop,
            kit: Kit::default(),
            fx: Fx::default(),
            focus,
            scroll: ScrollHandle::new(),
            row_scrolls: HashMap::new(),
            active_drag: None,
            remove_hover: None,
            hovered: None,
            _subscriptions: vec![appearance, release],
        }
    }

    fn row_scroll(&mut self, key: &str) -> ScrollHandle {
        self.row_scrolls.entry(key.to_owned()).or_default().clone()
    }

    fn hover_listener(
        &self,
        id: u64,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        let entity = cx.entity().downgrade();
        move |inside: &bool, _, cx| {
            let _ = entity.update(cx, |this, cx| {
                let next = if *inside {
                    Some(id)
                } else if this.hovered == Some(id) {
                    None
                } else {
                    return;
                };
                if this.hovered != next {
                    this.hovered = next;
                    cx.notify();
                }
            });
        }
    }

    fn clear_popup_hover(&self, cx: &mut App) {
        let popup = self.popup.clone();
        cx.spawn(async move |cx| {
            popup.update(cx, |root, cx| root.set_gallery_drag_hover(None, cx));
        })
        .detach();
    }

    fn titlebar(&self, palette: &Palette) -> AnyElement {
        let theme = &self.kit.theme;
        kit::window_drag_area(div().id("gallery-titlebar"))
            .flex()
            .flex_row()
            .items_center()
            .h(px(TITLEBAR_HEIGHT))
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .flex_1()
                    .pl(px(14.0))
                    .child(icon("fluent-home", 15.0, palette.accent_text))
                    .child(caption(
                        crate::i18n::tr("home-widgets"),
                        theme.text_secondary,
                    )),
            )
            .child(kit::caption_button(
                &self.kit,
                "gallery-close",
                "\u{E8BB}",
                WindowControlArea::Close,
                true,
            ))
            .into_any_element()
    }

    fn render_row(
        &mut self,
        row: &HomeCatalogRow,
        ui: &UiState,
        limits: &RateLimitsSnapshot<'_>,
        spend_entries: &[(UsageBucket, u64)],
        palette: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colored = ui.settings.use_colored_provider_icons;
        let (row_key, header_icon, title, subtitle) = match &row.kind {
            HomeCatalogRowKind::Overview => (
                "overview".to_owned(),
                icon("fluent-chart", 16.0, palette.accent_text).into_any_element(),
                crate::i18n::tr("home-usage-title").to_owned(),
                None,
            ),
            HomeCatalogRowKind::Group {
                driver,
                group_name,
                title,
            } => {
                let key = format!(
                    "group:{}:{}",
                    driver.id(),
                    group_name.as_deref().unwrap_or("")
                );
                let mark = provider_mark(
                    registry::icon(*driver),
                    16.0,
                    palette.provider_icon(*driver, colored),
                    None,
                    palette.plate(),
                )
                .into_any_element();
                (key, mark, title.clone(), None)
            }
            HomeCatalogRowKind::Provider {
                provider,
                title,
                subtitle,
            } => {
                let mark = provider_mark(
                    registry::icon(provider.kind()),
                    16.0,
                    palette.provider_icon(provider.kind(), colored),
                    provider.badge().as_ref(),
                    palette.plate(),
                )
                .into_any_element();
                (
                    format!("provider:{}", provider.id()),
                    mark,
                    title.clone(),
                    subtitle.clone(),
                )
            }
        };

        let added_count = row.entries.iter().filter(|entry| entry.added).count();
        let total_count = row.entries.len();
        let shelf_id = format!("gallery-shelf-{row_key}");
        let shelf_handle = self.row_scroll(&row_key);
        let (scrollable, can_left, can_right) = shelf_scroll_state(
            total_count,
            f32::from(window.viewport_size().width),
            f32::from(shelf_handle.offset().x),
        );

        let mut header_left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .min_w_0()
            .child(header_icon)
            .child(nowrap(body_strong(title, palette.text_primary)).flex_shrink_0());
        if let Some(sub) = subtitle {
            header_left = header_left.child(nowrap(caption(sub, palette.text_tertiary)).min_w_0());
        }

        let mut header_right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .child(caption(
                format!("{added_count}/{total_count}"),
                if added_count > 0 {
                    palette.accent_text
                } else {
                    palette.text_tertiary
                },
            ));
        if scrollable {
            let left_handle = shelf_handle.clone();
            let right_handle = shelf_handle.clone();
            let left_id = fx::key(("shelf-left", &row_key));
            let right_id = fx::key(("shelf-right", &row_key));
            header_right = header_right
                .child(self.shelf_nav_button(
                    left_id,
                    format!("{shelf_id}-left"),
                    true,
                    can_left,
                    palette,
                    cx.listener(move |_, _, _, cx| {
                        nudge_shelf(&left_handle, SHELF_SCROLL_STEP);
                        cx.notify();
                    }),
                    cx,
                ))
                .child(self.shelf_nav_button(
                    right_id,
                    format!("{shelf_id}-right"),
                    false,
                    can_right,
                    palette,
                    cx.listener(move |_, _, _, cx| {
                        nudge_shelf(&right_handle, -SHELF_SCROLL_STEP);
                        cx.notify();
                    }),
                    cx,
                ));
        }

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(header_left.flex_1())
            .child(header_right.flex_none());

        let tiles = row
            .entries
            .iter()
            .map(|entry| {
                self.render_entry_tile(
                    &row_key,
                    entry,
                    ui,
                    limits,
                    spend_entries,
                    palette,
                    window,
                    cx,
                )
            })
            .collect::<Vec<_>>();

        // Tiles are direct flex children. A row stretched to the shelf reports
        // no overflow, so the arrows, Shift-scroll and the touchpad cannot move.
        // Vertical wheel stays on the page: the platform puts Shift-scroll and
        // horizontal touchpad gestures on X, and the axis lock keeps them there.
        let shelf = div()
            .id(eid(shelf_id))
            .w_full()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(SHELF_GAP))
            .pb(px(4.0))
            .overflow_x_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&shelf_handle)
            .children(tiles);

        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .pb(px(6.0))
            .child(header)
            .child(shelf)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn shelf_nav_button(
        &mut self,
        fx_id: u64,
        element_id: String,
        left: bool,
        enabled: bool,
        palette: &Palette,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hover = self.fx.toggle(
            fx::key(("shelf-btn-fx", fx_id)),
            enabled && self.hovered == Some(fx_id),
            fx::FASTER,
        );
        let angle = if left {
            std::f32::consts::FRAC_PI_2
        } else {
            -std::f32::consts::FRAC_PI_2
        };
        let mut button = div()
            .id(eid(element_id))
            .size(px(22.0))
            .rounded(px(palette.control_radius))
            .flex()
            .items_center()
            .justify_center()
            .opacity(if enabled { 1.0 } else { 0.35 });
        if enabled {
            button = button
                .bg(palette.subtle_fill.opacity(hover))
                .cursor_pointer()
                .on_hover(self.hover_listener(fx_id, cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |event, window, cx| {
                    cx.stop_propagation();
                    on_click(event, window, cx);
                });
        }
        button
            .child(
                icon(
                    "fluent-chevron-down",
                    12.0,
                    palette
                        .text_tertiary
                        .mix(palette.text_primary, if enabled { hover } else { 0.0 }),
                )
                .with_transformation(Transformation::rotate(radians(angle))),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_entry_tile(
        &mut self,
        row_key: &str,
        entry: &HomeCatalogEntry,
        ui: &UiState,
        limits: &RateLimitsSnapshot<'_>,
        spend_entries: &[(UsageBucket, u64)],
        palette: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item_key = match &entry.item {
            HomeCatalogItem::TotalSpend => "total_spend".to_owned(),
            HomeCatalogItem::GroupBrick {
                driver,
                group_name,
                brick_id,
            } => format!(
                "group:{}:{}:{brick_id}",
                driver.id(),
                group_name.as_deref().unwrap_or("")
            ),
            HomeCatalogItem::Brick { provider, brick_id } => {
                format!("{}:{brick_id}", provider.id())
            }
        };
        let tile_fx_id = fx::key(("gallery-tile", row_key, &item_key));
        let is_hovered = !entry.added && self.hovered == Some(tile_fx_id);
        let hover = self.fx.toggle(
            fx::key(("gallery-tile-hover", tile_fx_id)),
            is_hovered,
            fx::FASTER,
        );
        let is_dragged = self
            .active_drag
            .as_ref()
            .is_some_and(|drag| drag.item == entry.item);

        let add_fx_id = fx::key(("gallery-add-btn", row_key, &item_key));
        let add_hover = self.fx.toggle(
            fx::key(("gallery-add-hover", add_fx_id)),
            self.hovered == Some(add_fx_id),
            fx::FASTER,
        );

        let badge = if entry.added {
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(palette.accent.alpha(0.14))
                .child(icon("fluent-checkmark", 10.0, palette.accent_text))
                .child(caption(
                    crate::i18n::tr("home-widget-added"),
                    palette.accent_text,
                ))
                .into_any_element()
        } else {
            let item = entry.item.clone();
            div()
                .id(eid(format!("gallery-add-{row_key}-{item_key}")))
                .flex_none()
                .size(px(22.0))
                .rounded(px(5.0))
                .bg(palette.accent.alpha(0.12 + 0.14 * add_hover))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_hover(self.hover_listener(add_fx_id, cx))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    let item = item.clone();
                    this.popup
                        .update(cx, |root, cx| root.add_gallery_item(item, cx));
                }))
                .child(icon("fluent-add", 12.0, palette.accent_text))
                .into_any_element()
        };

        let preview = self.render_preview(&entry.item, ui, limits, spend_entries, palette);

        let border = if is_hovered {
            palette.accent.alpha(0.65)
        } else {
            palette.card_stroke
        };
        let opacity = if entry.added {
            0.55
        } else if is_dragged {
            0.4
        } else {
            1.0
        };

        let mut tile = div()
            .id(eid(format!("gallery-tile-{row_key}-{item_key}")))
            .flex_none()
            .w(px(TILE_WIDTH))
            .min_h(px(106.0))
            .p(px(10.0))
            .rounded(px(palette.card_radius))
            .bg(palette
                .card_background
                .mix(palette.subtle_fill, hover * 0.45))
            .border_1()
            .border_color(border)
            .opacity(opacity)
            .flex()
            .flex_col()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(nowrap(caption(entry.label.clone(), palette.text_primary)).flex_1())
                    .child(badge),
            )
            .child(preview);

        if !entry.added {
            tile = tile.on_hover(self.hover_listener(tile_fx_id, cx));
            if drag_bridge::supports_cross_window_drag(cx) {
                let drag = GalleryDrag {
                    item: entry.item.clone(),
                    label: entry.label.clone().into(),
                    palette: palette.clone(),
                    source_window: window.window_handle().window_id(),
                };
                let this_entity = cx.entity();
                tile = tile.cursor_grab().on_drag(drag, move |drag, _, _, cx| {
                    let stored = drag.clone();
                    this_entity.update(cx, |this, cx| {
                        this.active_drag = Some(stored);
                        cx.notify();
                    });
                    cx.new(|_| drag.clone())
                });
            } else {
                let item = entry.item.clone();
                tile = tile.cursor_pointer().on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        let item = item.clone();
                        this.popup
                            .update(cx, |root, cx| root.add_gallery_item(item, cx));
                    },
                ));
            }
        }

        tile.into_any_element()
    }

    fn render_preview(
        &self,
        item: &HomeCatalogItem,
        ui: &UiState,
        limits: &RateLimitsSnapshot<'_>,
        spend_entries: &[(UsageBucket, u64)],
        palette: &Palette,
    ) -> AnyElement {
        match item {
            HomeCatalogItem::TotalSpend => preview_total_spend(ui, spend_entries, palette),
            HomeCatalogItem::GroupBrick {
                driver,
                group_name,
                brick_id,
            } => preview_group_brick(
                *driver,
                group_name.as_deref(),
                brick_id,
                ui,
                limits,
                palette,
            ),
            HomeCatalogItem::Brick { provider, brick_id } => {
                preview_brick(*provider, brick_id, ui, limits.get(*provider), palette)
            }
        }
    }
}

struct RateLimitsSnapshot<'a>(&'a crate::quota::limits::ProviderLimits);

impl<'a> RateLimitsSnapshot<'a> {
    fn get(&self, provider: ProviderId) -> &'a RateLimits {
        self.0.get(provider)
    }
}

impl Render for GalleryWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_bridge::register_gallery_frame(window);
        if !cx.has_active_drag() && self.active_drag.take().is_some() {
            drag_bridge::set_over_popup(false);
            self.clear_popup_hover(cx);
        }

        let (ui, limits, palette, kit_fonts) = {
            let root = self.popup.read(cx);
            (
                Rc::clone(&root.ui),
                Rc::clone(&root.limits),
                root.palette_for(system_dark(window)),
                root.kit_fonts.clone(),
            )
        };
        let accent = crate::ui::theme::accent_ramp(ui.settings.accent_color);
        let combine_map = crate::usage::overview::usage_bucket_map(&ui.settings);
        let spend_entries = self
            .popup
            .read(cx)
            .snapshots
            .get(&SnapshotSlot::Spend)
            .map(|cache| {
                crate::usage::overview::spend_entries_with_groups(&cache.value, &combine_map)
            })
            .unwrap_or_default();

        self.backdrop.sync(palette.dark, window.appearance());
        self.fx.begin_frame(crate::ui::theme::animations_enabled());
        let mut kit_theme = Theme::new(
            palette.dark,
            accent,
            Fonts {
                text: palette.font_family.clone(),
                ..kit_fonts
            },
        );
        if self.backdrop.mica() {
            kit_theme = kit_theme.with_mica();
        }
        self.kit.begin_frame(kit_theme, window);

        let rows = home_gallery::build_home_catalog(&ui, &limits);
        let limit_ref = RateLimitsSnapshot(&limits);
        let row_elements = rows
            .iter()
            .map(|row| self.render_row(row, &ui, &limit_ref, &spend_entries, &palette, window, cx))
            .collect::<Vec<_>>();

        let remove_active = self.remove_hover.is_some();
        let remove_reveal =
            self.fx
                .toggle(fx::key("gallery-remove-overlay"), remove_active, fx::FAST);
        let remove_label = self.remove_hover.clone();

        let hint_key = if drag_bridge::supports_cross_window_drag(cx) {
            "home-widgets-hint"
        } else {
            "home-widgets-hint-wayland"
        };

        let titlebar = self.titlebar(&palette);
        let scrollbar = kit::scrollbar(&self.kit, &self.scroll);
        let bg = self.kit.theme.window_bg;
        let animating = self.fx.is_animating();
        self.kit.end_frame(window);
        if animating {
            window.request_animation_frame();
        }

        let scroll_content = if row_elements.is_empty() {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .px(px(24.0))
                .child(icon("fluent-home", 22.0, palette.accent_text))
                .child(body_strong(
                    crate::i18n::tr("no-providers-enabled"),
                    palette.text_primary,
                ))
                .child(caption(
                    crate::i18n::tr("turn-one-on-in-settings-providers"),
                    palette.text_tertiary,
                ))
                .into_any_element()
        } else {
            div()
                .id("gallery-rows-scroll")
                .size_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&self.scroll)
                .pr(px(10.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .children(row_elements)
                .into_any_element()
        };

        let mut body = div()
            .id("gallery-body")
            .track_focus(&self.focus)
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(px(16.0))
            .pb(px(14.0))
            .gap(px(10.0))
            .on_key_down(cx.listener(|_, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    window.remove_window();
                }
            }))
            .child(caption(crate::i18n::tr(hint_key), palette.text_tertiary))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(scroll_content)
                    .children(scrollbar),
            );

        if remove_reveal >= 0.001 {
            let mut overlay = div()
                .absolute()
                .inset(px(10.0))
                .rounded(px(palette.card_radius))
                .bg(palette.solid_background.opacity(0.88 * remove_reveal))
                .border_2()
                .border_color(palette.critical.alpha(0.75 * remove_reveal))
                .opacity(remove_reveal)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .size(px(40.0))
                        .rounded(px(20.0))
                        .bg(palette.critical_background.opacity(0.9))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("fluent-delete", 20.0, palette.critical)),
                )
                .child(body_strong(
                    crate::i18n::tr("home-widget-drop-to-remove"),
                    palette.text_primary,
                ));
            if let Some(label) = remove_label {
                overlay = overlay.child(caption(label, palette.text_secondary));
            }
            body = body.child(overlay);
        }

        div()
            .id("gallery-window-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(bg)
            .font_family(palette.font_family.clone())
            .text_color(palette.text_primary)
            .on_drag_move::<GalleryDrag>(cx.listener(
                |this, event: &DragMoveEvent<GalleryDrag>, window, cx| {
                    let hit = drag_bridge::hit_test_popup(window, event.event.position);
                    drag_bridge::set_over_popup(hit.is_some());
                    let drag = event.drag(cx);
                    let hover = hit.map(|pos| (drag.item.clone(), drag.label.clone(), pos));
                    this.popup
                        .update(cx, |root, cx| root.set_gallery_drag_hover(hover, cx));
                },
            ))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    let Some(drag) = this.active_drag.take() else {
                        return;
                    };
                    let hit = drag_bridge::hit_test_popup(window, event.position);
                    drag_bridge::set_over_popup(false);
                    if let Some(pos) = hit {
                        this.popup
                            .update(cx, |root, cx| root.commit_gallery_drop(drag.item, pos, cx));
                    } else {
                        this.popup
                            .update(cx, |root, cx| root.set_gallery_drag_hover(None, cx));
                    }
                    cx.notify();
                }),
            )
            .capture_any_mouse_up(cx.listener(|this, event: &MouseUpEvent, window, cx| {
                if event.button != MouseButton::Left {
                    return;
                }
                let Some(drag) = this.active_drag.take() else {
                    return;
                };
                let hit = drag_bridge::hit_test_popup(window, event.position);
                drag_bridge::set_over_popup(false);
                if let Some(pos) = hit {
                    this.popup
                        .update(cx, |root, cx| root.commit_gallery_drop(drag.item, pos, cx));
                } else {
                    this.popup
                        .update(cx, |root, cx| root.set_gallery_drag_hover(None, cx));
                }
                cx.notify();
            }))
            .child(titlebar)
            .child(body)
    }
}

fn on_gallery_closing(popup: &Entity<PopupRoot>, cx: &mut App) {
    GALLERY_OPEN.store(false, Ordering::SeqCst);
    GALLERY_OPENING.with(|slot| slot.set(false));
    GALLERY_WINDOW.with(|slot| slot.borrow_mut().take());
    drag_bridge::clear_gallery();
    drag_bridge::reset_hover();
    let popup = popup.clone();
    cx.spawn(async move |cx| {
        popup.update(cx, |root, cx| {
            if root.home_editing {
                root.set_home_editing(false, cx);
            }
        });
    })
    .detach();
}

fn bar_fill(palette: &Palette, remaining_percent: u8) -> gpui::Hsla {
    match remaining_percent {
        0 => palette.critical,
        1..=20 => palette.caution,
        _ => palette.accent,
    }
}

fn mini_progress_bar(palette: &Palette, used_percent: u8, remaining_percent: u8) -> AnyElement {
    let ratio = f32::from(used_percent).clamp(0.0, 100.0) / 100.0;
    div()
        .h(px(6.0))
        .w_full()
        .rounded(px(3.0))
        .bg(palette.divider)
        .overflow_hidden()
        .child(
            div()
                .h_full()
                .w(relative(ratio))
                .rounded(px(3.0))
                .bg(bar_fill(palette, remaining_percent)),
        )
        .into_any_element()
}

fn preview_total_spend(
    ui: &UiState,
    spend_entries: &[(UsageBucket, u64)],
    palette: &Palette,
) -> AnyElement {
    let providers = model::spend_providers(ui);
    let total: u64 = spend_entries
        .iter()
        .fold(0, |acc, (_, v)| acc.saturating_add(*v));
    let label = crate::format::currency::format(total);

    let bar = if total > 0 && !spend_entries.is_empty() {
        let mut row = div().flex().flex_row().gap(px(2.0)).h(px(8.0)).w_full();
        for (bucket, amount) in spend_entries {
            if *amount == 0 {
                continue;
            }
            let frac = (*amount as f32 / total as f32).max(0.04);
            row = row.child(
                div()
                    .h_full()
                    .w(relative(frac))
                    .rounded(px(3.0))
                    .bg(palette.spend_color_for(bucket)),
            );
        }
        row
    } else {
        let combine_map = crate::usage::overview::usage_bucket_map(&ui.settings);
        let mut buckets = Vec::new();
        for provider in providers {
            let bucket = combine_map
                .get(&provider)
                .cloned()
                .unwrap_or(UsageBucket::Instance(provider));
            if !buckets.contains(&bucket) {
                buckets.push(bucket);
            }
        }
        let mut row = div().flex().flex_row().gap(px(2.0)).h(px(8.0)).w_full();
        if buckets.is_empty() {
            row = row.child(div().h_full().flex_1().rounded(px(3.0)).bg(palette.accent));
        } else {
            for bucket in buckets {
                row = row.child(
                    div()
                        .h_full()
                        .flex_1()
                        .rounded(px(3.0))
                        .bg(palette.spend_color_for(&bucket)),
                );
            }
        }
        row
    };

    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(body_strong(label, palette.text_primary))
        .child(bar)
        .into_any_element()
}

fn mini_segmented_bars(
    palette: &Palette,
    segments: &[(u8, Option<crate::quota::limits::PaceTip>)],
) -> AnyElement {
    let count = segments.len().max(1);
    let spacing = 4.0_f32.min(120.0 / count as f32);
    let mut row = div().flex().flex_row().gap(px(spacing)).w_full();
    for &(remaining, pace) in segments {
        let ratio = f32::from(remaining).clamp(0.0, 100.0) / 100.0;
        let mut track = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h(px(6.0))
            .rounded(px(3.0))
            .bg(palette.divider)
            .child(
                div()
                    .h_full()
                    .w(relative(ratio))
                    .rounded(px(3.0))
                    .bg(bar_fill(palette, remaining)),
            );
        if let Some(pace) = pace {
            track = track.child(super::components::pace_dot(
                pace.percent as f32,
                super::components::pace_dot_color(palette, pace),
            ));
        }
        row = row.child(track);
    }
    row.into_any_element()
}

fn preview_group_brick(
    driver: ProviderKind,
    group_name: Option<&str>,
    brick_id: &str,
    ui: &UiState,
    limits: &RateLimitsSnapshot<'_>,
    palette: &Palette,
) -> AnyElement {
    let members = home_gallery::group_members(&ui.settings.instances, driver, group_name);
    if brick_id == history_brick_id(driver) {
        let synthetic = RateLimits {
            quota_history: crate::quota::groups::history_series(&members, limits.0),
            ..RateLimits::default()
        };
        return preview_history(driver, &synthetic, palette);
    }
    if brick_id == usage_brick_id(driver) {
        let usage_members: Vec<ProviderId> = members
            .iter()
            .copied()
            .filter(|id| ui.usage_stats_provider_enabled(*id))
            .collect();
        let synthetic = RateLimits {
            usage: crate::quota::groups::usage(&usage_members, limits.0).unwrap_or_default(),
            ..RateLimits::default()
        };
        return preview_usage(&synthetic, palette);
    }

    let (total_remaining, capacity, segments, live) =
        match crate::quota::groups::quota(&members, limits.0, brick_id) {
            Some(quota) => {
                let remaining = quota.remaining();
                let capacity = quota.capacity();
                let show_pace = ui.settings.show_usage_pace;
                let segments = quota
                    .segments
                    .iter()
                    .map(|segment| (segment.remaining, segment.pace.filter(|_| show_pace)))
                    .collect::<Vec<_>>();
                (remaining, capacity, segments, true)
            }
            None => {
                let samples = [68_u8, 42, 82];
                let count = members.len().max(2);
                let segments = (0..count)
                    .map(|idx| (samples[idx % samples.len()], None))
                    .collect::<Vec<_>>();
                let remaining: usize = segments.iter().map(|(value, _)| usize::from(*value)).sum();
                (remaining, count * 100, segments, false)
            }
        };

    let header = div()
        .flex()
        .flex_row()
        .items_baseline()
        .justify_between()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(4.0))
                .child(body_strong(
                    format!("{total_remaining}%"),
                    if live {
                        palette.accent_text
                    } else {
                        palette.text_secondary
                    },
                ))
                .child(caption(format!("/ {capacity}%"), palette.text_tertiary)),
        )
        .when(!live, |el| {
            el.child(caption(
                crate::i18n::tr("home-widget-sample"),
                palette.text_tertiary,
            ))
        });

    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(header)
        .child(mini_segmented_bars(palette, &segments))
        .into_any_element()
}

fn brick_window<'a>(
    kind: ProviderKind,
    limits: &'a RateLimits,
    brick_id: &str,
) -> Option<&'a LimitWindow> {
    if let Some(metric) = registry::metric(kind, brick_id) {
        return metric.source.window(limits);
    }
    let prefix = format!("{}.additional.", registry::descriptor(kind).id);
    let source_id = brick_id.strip_prefix(&prefix)?;
    limits
        .additional_limits
        .iter()
        .find(|limit| limit.id == source_id)
        .map(|limit| &limit.window)
}

fn preview_brick(
    provider: ProviderId,
    brick_id: &str,
    ui: &UiState,
    limits: &RateLimits,
    palette: &Palette,
) -> AnyElement {
    let kind = provider.kind();
    if brick_id == history_brick_id(kind) {
        return preview_history(kind, limits, palette);
    }
    if brick_id == usage_brick_id(kind) {
        return preview_usage(limits, palette);
    }
    if brick_id == resets_brick_id(kind) {
        return preview_resets(limits, palette);
    }
    if brick_id == credits_brick_id(kind) {
        return preview_credits(kind, limits, palette);
    }
    if brick_id == spending_brick_id(kind) {
        return preview_spending(limits, palette);
    }
    if brick_id == keys_brick_id(kind) {
        return preview_opencode_keys(limits, palette);
    }

    let show_used = ui.settings.show_used_percentage;
    let window = brick_window(kind, limits, brick_id).filter(|w| !w.is_empty());
    let (used, remaining, live) = match window {
        Some(win) => (
            win.used_percent.unwrap_or(0),
            win.remaining_percent().unwrap_or(100),
            true,
        ),
        None => (36, 64, false),
    };
    let display_pct = if show_used { used } else { remaining };
    let suffix = crate::i18n::tr(if show_used {
        "quota-word-used"
    } else {
        "quota-word-left"
    });
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .flex_row()
                .items_baseline()
                .justify_between()
                .child(body_strong(
                    format!("{display_pct}% {suffix}"),
                    if live {
                        palette.text_primary
                    } else {
                        palette.text_secondary
                    },
                ))
                .when(!live, |el| {
                    el.child(caption(
                        crate::i18n::tr("home-widget-sample"),
                        palette.text_tertiary,
                    ))
                }),
        )
        .child(mini_progress_bar(palette, used, remaining))
        .into_any_element()
}

fn preview_history(kind: ProviderKind, limits: &RateLimits, palette: &Palette) -> AnyElement {
    let live_points = model::quota_history_series(kind, limits)
        .into_iter()
        .find_map(|series| {
            series.series.cycles.last().and_then(|cycle| {
                (!cycle.points.is_empty()).then(|| {
                    cycle
                        .points
                        .iter()
                        .map(|(_, pct)| f32::from(*pct))
                        .collect::<Vec<_>>()
                })
            })
        });
    let values =
        live_points.unwrap_or_else(|| vec![12.0, 24.0, 29.0, 44.0, 41.0, 58.0, 66.0, 72.0]);
    let accent = palette.accent;
    let grid = palette.chart_grid;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width).max(1.0);
            let h = f32::from(bounds.size.height).max(1.0);
            let pos = |tx: f32, val: f32| {
                point(
                    bounds.origin.x + px(tx * w),
                    bounds.origin.y + px(h - (val.clamp(0.0, 100.0) / 100.0) * h),
                )
            };
            let mut guide = PathBuilder::stroke(px(1.0));
            guide.move_to(pos(0.0, 50.0));
            guide.line_to(pos(1.0, 50.0));
            if let Ok(path) = guide.build() {
                window.paint_path(path, grid);
            }
            let count = values.len().max(2);
            let mut area = PathBuilder::fill();
            let mut line = PathBuilder::stroke(px(1.8));
            for (idx, val) in values.iter().enumerate() {
                let tx = if values.len() == 1 {
                    1.0
                } else {
                    idx as f32 / (count - 1) as f32
                };
                let pt = pos(tx, *val);
                if idx == 0 {
                    area.move_to(pos(0.0, 0.0));
                    area.line_to(pt);
                    line.move_to(pt);
                } else {
                    area.line_to(pt);
                    line.line_to(pt);
                }
            }
            area.line_to(pos(1.0, 0.0));
            area.close();
            if let Ok(path) = area.build() {
                window.paint_path(path, accent.opacity(0.2));
            }
            if let Ok(path) = line.build() {
                window.paint_path(path, accent);
            }
        },
    )
    .w_full()
    .h(px(38.0))
    .into_any_element()
}

fn compact_count(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1_000_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}K", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn preview_usage(limits: &RateLimits, palette: &Palette) -> AnyElement {
    let daily: Vec<f32> = limits
        .usage
        .daily
        .iter()
        .rev()
        .take(7)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|day| day.usage.total_tokens() as f32)
        .collect();
    let max_val = daily.iter().copied().fold(0.0_f32, f32::max);
    let heights = if !daily.is_empty() && max_val > 0.0 {
        daily.into_iter().map(|v| (v / max_val).max(0.12)).collect()
    } else {
        vec![0.32, 0.64, 0.48, 0.86, 0.54, 0.72, 0.92]
    };
    let summary = if limits.usage.has_data() {
        format!(
            "{} {}",
            compact_count(limits.usage.history.total_tokens()),
            crate::i18n::tr("tokens-339143")
        )
    } else {
        crate::i18n::tr("usage-stats-7b9e1a").into()
    };

    let bars = heights
        .into_iter()
        .map(|ratio| {
            div()
                .flex_1()
                .h(px(24.0 * ratio.clamp(0.15, 1.0)))
                .rounded(px(2.0))
                .bg(palette.accent.opacity(0.85))
                .into_any_element()
        })
        .collect::<Vec<_>>();

    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(caption(summary, palette.text_secondary))
        .child(
            div()
                .flex()
                .flex_row()
                .items_end()
                .gap(px(3.0))
                .h(px(26.0))
                .children(bars),
        )
        .into_any_element()
}

fn preview_resets(limits: &RateLimits, palette: &Palette) -> AnyElement {
    let count = limits.available_reset_count();
    let label = if count > 0 {
        format!("{count}")
    } else {
        "2".to_owned()
    };
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(icon("fluent-building-bank", 18.0, palette.accent_text))
        .child(body_strong(label, palette.text_primary))
        .into_any_element()
}

fn preview_credits(kind: ProviderKind, limits: &RateLimits, palette: &Palette) -> AnyElement {
    if let Some(credits) = limits.cloud_session_credits.as_ref() {
        let used = credits.used_percent();
        return div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(body_strong(
                format!("${:.2}", credits.remaining_dollars.max(0.0)),
                palette.accent_text,
            ))
            .child(mini_progress_bar(palette, used, 100 - used))
            .into_any_element();
    }
    let text = credits_display_value(kind, limits).unwrap_or_else(|| "$12.00".to_owned());
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(caption(
            crate::i18n::tr("available-balance"),
            palette.text_tertiary,
        ))
        .child(body_strong(text, palette.accent_text))
        .into_any_element()
}

fn preview_spending(limits: &RateLimits, palette: &Palette) -> AnyElement {
    let summary = limits.spending.as_ref().or_else(|| {
        limits
            .openrouter_accounts
            .first()
            .and_then(|acc| acc.api_keys.first())
            .map(|key| &key.spending)
    });
    let (label, used_pct) = match summary {
        Some(s) => {
            let pct = s
                .limit_microusd
                .filter(|limit| *limit > 0)
                .map(|limit| ((s.used_microusd as f64 / limit as f64) * 100.0).round() as u8)
                .unwrap_or(25);
            (
                crate::format::currency::format(s.used_microusd),
                pct.min(100),
            )
        }
        None => ("$4.20".to_owned(), 28),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(body_strong(label, palette.text_primary))
        .child(mini_progress_bar(palette, used_pct, 100 - used_pct))
        .into_any_element()
}

fn preview_opencode_keys(limits: &RateLimits, palette: &Palette) -> AnyElement {
    let mut rows = div().flex().flex_col().gap(px(4.0));
    if limits.opencode_go_keys.is_empty() {
        for sample in [28_u8, 62] {
            rows = rows.child(mini_progress_bar(palette, sample, 100 - sample));
        }
        return rows.into_any_element();
    }
    for key in limits.opencode_go_keys.iter().take(2) {
        let used = key.rolling.used_percent.unwrap_or(0);
        let name = key
            .local_name
            .as_deref()
            .or(key.masked_key.as_deref())
            .unwrap_or(&key.id);
        rows = rows.child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(nowrap(caption(name.to_owned(), palette.text_tertiary)))
                .child(mini_progress_bar(palette, used, 100 - used)),
        );
    }
    rows.into_any_element()
}

trait DivExt: Sized {
    fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }
}

impl<T: Sized> DivExt for T {}

#[cfg(test)]
mod tests {
    use super::{GALLERY_MAX_SIZE, GALLERY_WIDTH, shelf_scroll_state};

    #[test]
    fn narrowing_the_gallery_reveals_arrows_without_a_previous_scroll_offset() {
        let (fits, _, _) = shelf_scroll_state(3, GALLERY_MAX_SIZE.0, 0.0);
        assert!(!fits);
        let (scrollable, can_left, can_right) = shelf_scroll_state(3, GALLERY_WIDTH, 0.0);
        assert!(scrollable);
        assert!(!can_left);
        assert!(can_right);
        let (_, _, at_end) = shelf_scroll_state(3, GALLERY_WIDTH, -10_000.0);
        assert!(!at_end);
    }
}
