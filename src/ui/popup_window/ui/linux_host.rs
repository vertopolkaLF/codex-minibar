//! Linux popup host.
//!
//! Windows keeps one technical host window alive and clips it to the
//! capsule. GPUI cannot hide windows or make their transparent parts
//! click-through on Linux, so here each show opens a window exactly the size
//! of the capsule and each hide removes it. The [`PopupRoot`] entity outlives
//! those windows, so pages, measurements and cached snapshots survive a
//! close just like they do on Windows.
//!
//! On X11 the window opens at the configured position. Wayland clients cannot
//! position windows; the compositor places it. Floating panels stay open
//! on focus loss and use compositor-driven header dragging. Regular popups
//! close on focus loss unless pinned.

use std::sync::Arc;

use futures::StreamExt;
use gpui::{
    App, AppContext, AsyncApp, Bounds, Entity, WindowAppearance, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowHandle, WindowKind, WindowOptions, point, px, size,
};

use super::{Monitor, Placement, PopupRoot, Rect};
use crate::app::AppState;
use crate::settings::PopupPlacement;
use crate::ui::popup_window::PopupCommand;

/// Room left for top and bottom panels, which GPUI does not report.
const PANEL_RESERVE: i32 = 40;

struct Host {
    root: Entity<PopupRoot>,
    window: Option<WindowHandle<PopupRoot>>,
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    pending_trim: Option<gpui::Task<()>>,
}

pub(super) fn start(
    state: Arc<AppState>,
    default_font: gpui::SharedString,
    mut commands: futures::channel::mpsc::UnboundedReceiver<PopupCommand>,
    cx: &mut App,
) {
    let dark = matches!(
        cx.window_appearance(),
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    let settings_state = Arc::clone(&state);
    let root = cx.new(|cx| PopupRoot::detached(state, default_font, dark, cx));
    cx.spawn(async move |cx| {
        let mut host = Host {
            root,
            window: None,
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            pending_trim: None,
        };
        while let Some(command) = commands.next().await {
            if let PopupCommand::Settings(command) = command {
                crate::ui::settings_window::handle(command, &settings_state, cx).await;
                continue;
            }
            host.handle(command, cx).await;
            host.close_if_hidden(cx);
        }
    })
    .detach();
}

impl Host {
    async fn handle(&mut self, command: PopupCommand, cx: &mut AsyncApp) {
        match command {
            PopupCommand::Publish(ui) => match self.window {
                Some(window) => {
                    // GPUI cannot move an open window: open it again in the
                    // new spot. Only X11 honors the position at all.
                    let uses_x11 = cx.update(|cx| cx.compositor_name() == "X11");
                    let moved = uses_x11
                        && window
                            .update(cx, |root, _, _| {
                                root.ui.settings.popup_placement != ui.settings.popup_placement
                            })
                            .unwrap_or(false);
                    let _ =
                        window.update(cx, |root, window, cx| root.apply_ui(*ui, Some(window), cx));
                    if moved {
                        self.root.update(cx, |root, cx| root.begin_hide(cx));
                        crate::ui::popup::show(crate::ui::popup::Origin::Cursor);
                    }
                }
                None => {
                    self.root
                        .update(cx, |root, cx| root.apply_ui(*ui, None, cx));
                }
            },
            PopupCommand::Show { .. } => self.show(cx).await,
            PopupCommand::Hide => {
                self.root.update(cx, |root, cx| root.begin_hide(cx));
            }
            PopupCommand::SelectView(view) => {
                self.root.update(cx, |root, cx| root.select_view(view, cx));
            }
            PopupCommand::SelectNearest(provider) => {
                self.root.update(cx, |root, cx| {
                    if let Some(view) = root.nearest_view(provider, cx) {
                        root.select_view(view, cx);
                    }
                });
            }
            PopupCommand::StartHomeEditing => {
                self.root
                    .update(cx, |root, cx| root.set_home_editing(true, cx));
            }
            PopupCommand::StopHomeEditing => {
                self.root
                    .update(cx, |root, cx| root.set_home_editing(false, cx));
            }
            PopupCommand::AppearanceChanged => {
                // Portal refreshes finish off-thread. Repaint Settings and
                // onboarding too, so their next frame uses the new preference.
                cx.update(|cx| cx.refresh_windows());
                if let Some(window) = self.window {
                    let _ =
                        window.update(cx, |root, window, cx| root.appearance_changed(window, cx));
                }
            }
            // The window follows the capsule by itself.
            PopupCommand::Reposition | PopupCommand::Settings(_) => {}
        }
    }

    async fn show(&mut self, cx: &mut AsyncApp) {
        if self.window.is_some() {
            self.activate(cx);
            return;
        }
        // Dropping the task cancels the trim before we start allocating again.
        #[cfg(all(target_os = "linux", target_env = "gnu"))]
        {
            self.pending_trim = None;
        }
        let monitor = cx.update(primary_monitor);
        let (width, height, placement) = self.root.update(cx, |root, cx| {
            let (width, height) = root.prepare_linux_open(monitor, cx);
            (width, height, root.ui.settings.popup_placement)
        });
        let origin = window_origin(monitor, placement, (width, height));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(origin.0 as f32), px(origin.1 as f32)),
                size: size(px(width.round()), px(height.round())),
            })),
            titlebar: None,
            focus: true,
            show: true,
            // X11 never focuses PopUp (notification-type) windows, and
            // focus is how the popup learns about outside clicks.
            kind: WindowKind::Normal,
            is_movable: true,
            is_resizable: false,
            is_minimizable: false,
            display_id: None,
            window_background: WindowBackgroundAppearance::Transparent,
            app_id: Some(crate::platform::linux::identity::APP_ID.into()),
            window_min_size: None,
            // The capsule draws its own rounded frame.
            window_decorations: Some(WindowDecorations::Client),
            tabbing_identifier: None,
            inactive_frame_interval: None,
            ..Default::default()
        };
        let root = self.root.clone();
        let window = match cx
            .open_window(options, move |window, cx| {
                root.update(cx, |root, cx| root.attach_window(window, cx));
                root
            })
            .await
        {
            Ok(window) => window,
            Err(error) => {
                eprintln!("could not open the popup window: {error:#}");
                crate::ui::popup::set_lifecycle(false, false);
                return;
            }
        };
        self.window = Some(window);
        let placement = Placement {
            left: true,
            top: true,
            center: false,
        };
        let _ = window.update(cx, |root, window, cx| {
            root.begin_show(monitor, placement, window, cx);
            crate::platform::linux::window::set_always_on_top(
                window,
                root.ui.settings.popup_pinned,
            );
            activate_window(window);
        });
    }

    fn activate(&self, cx: &mut AsyncApp) {
        if let Some(window) = self.window {
            let _ = window.update(cx, |_, window, _| activate_window(window));
        }
    }

    /// Removes the window once the popup reached `Hidden`.
    fn close_if_hidden(&mut self, cx: &mut AsyncApp) {
        let Some(window) = self.window else {
            return;
        };
        let visible = self.root.read_with(cx, |root, _| root.host.visible());
        if !visible {
            self.window = None;
            let _ = window.update(cx, |_, window, _| window.remove_window());
            // glibc retains freed window allocations. Let quick reopens reuse
            // them and only return pages after the popup has stayed closed.
            #[cfg(all(target_os = "linux", target_env = "gnu"))]
            {
                let executor = cx.background_executor();
                let idle = executor.timer(std::time::Duration::from_secs(15));
                self.pending_trim = Some(executor.spawn(async move {
                    idle.await;
                    crate::platform::memory::release_unused_pages();
                }));
            }
        }
    }
}

fn activate_window(window: &gpui::Window) {
    if let Some(token) = crate::platform::linux::instance::take_activation_token() {
        crate::platform::linux::window::activate_window_with_token(window, token);
    } else {
        window.activate_window();
    }
}

/// The primary display in GPUI's logical pixels, minus panel room.
fn primary_monitor(cx: &mut App) -> Monitor {
    let bounds = cx
        .primary_display()
        .map(|display| display.bounds())
        .unwrap_or_else(|| Bounds {
            origin: point(px(0.0), px(0.0)),
            size: size(px(1920.0), px(1080.0)),
        });
    let left = f32::from(bounds.origin.x).round() as i32;
    let top = f32::from(bounds.origin.y).round() as i32;
    let right = left + f32::from(bounds.size.width).round() as i32;
    let bottom = top + f32::from(bounds.size.height).round() as i32;
    Monitor {
        bounds: Rect {
            left,
            top,
            right,
            bottom,
        },
        work: Rect {
            left,
            top: top + PANEL_RESERVE,
            right,
            bottom: bottom - PANEL_RESERVE,
        },
        // Display bounds are already logical pixels.
        dpi: 96,
    }
}

/// Where the window opens on X11; Wayland compositors ignore it.
fn window_origin(monitor: Monitor, placement: PopupPlacement, size: (f32, f32)) -> (i32, i32) {
    let work = monitor.work;
    placement.resolved().origin(
        (work.left, work.top, work.right, work.bottom),
        crate::ui::popup::EDGE_MARGIN_PX,
        (size.0.round() as i32, size.1.round() as i32),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_at_the_configured_spot_and_auto_is_top_right() {
        let monitor = Monitor {
            bounds: Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            work: Rect {
                left: 0,
                top: 40,
                right: 1920,
                bottom: 1040,
            },
            dpi: 96,
        };
        let size = (380.0, 600.0);
        assert_eq!(
            window_origin(monitor, PopupPlacement::Auto, size),
            (1520, 60)
        );
        assert_eq!(
            window_origin(monitor, PopupPlacement::TopLeft, size),
            (20, 60)
        );
        assert_eq!(
            window_origin(monitor, PopupPlacement::BottomCenter, size),
            (770, 420)
        );
    }
}
