//! Cross-window hit-testing and drag state between the popup and gallery windows.

use std::cell::Cell;

#[cfg(not(windows))]
use gpui::Bounds;
use gpui::{Pixels, Point, Window};
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

thread_local! {
    #[cfg(windows)]
    static POPUP_FRAME: Cell<Option<(HWND, f32)>> = const { Cell::new(None) };
    #[cfg(windows)]
    static GALLERY_FRAME: Cell<Option<HWND>> = const { Cell::new(None) };
    #[cfg(not(windows))]
    static POPUP_FRAME: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    #[cfg(not(windows))]
    static GALLERY_FRAME: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };

    static OVER_POPUP: Cell<bool> = const { Cell::new(false) };
    static OVER_GALLERY: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn register_popup_frame(window: &Window) {
    #[cfg(windows)]
    if let Some(hwnd) = crate::ui::gui::hwnd_from_window(window) {
        POPUP_FRAME.with(|slot| slot.set(Some((hwnd, window.scale_factor()))));
    }
    #[cfg(not(windows))]
    {
        POPUP_FRAME.with(|slot| slot.set(Some(window.window_bounds().get_bounds())));
    }
}

pub(crate) fn register_gallery_frame(window: &Window) {
    #[cfg(windows)]
    if let Some(hwnd) = crate::ui::gui::hwnd_from_window(window) {
        GALLERY_FRAME.with(|slot| slot.set(Some(hwnd)));
    }
    #[cfg(not(windows))]
    {
        GALLERY_FRAME.with(|slot| slot.set(Some(window.window_bounds().get_bounds())));
    }
}

pub(crate) fn clear_gallery() {
    GALLERY_FRAME.with(|slot| slot.set(None));
}

#[cfg(windows)]
pub(crate) fn gallery_hwnd() -> Option<HWND> {
    GALLERY_FRAME.with(|slot| slot.get())
}

#[cfg(not(windows))]
pub(crate) fn popup_bounds() -> Option<Bounds<Pixels>> {
    POPUP_FRAME.with(|slot| slot.get())
}

/// Whether live pointer-tracking drag works across separate windows.
pub(crate) fn supports_cross_window_drag(cx: &gpui::App) -> bool {
    #[cfg(windows)]
    {
        let _ = cx;
        true
    }
    #[cfg(not(windows))]
    {
        cx.compositor_name() == "X11"
    }
}

/// If the pointer is over the popup capsule, returns its coordinates local to
/// the popup window in logical DIPs.
pub(crate) fn hit_test_popup(
    source_window: &Window,
    source_local: Point<Pixels>,
) -> Option<Point<Pixels>> {
    #[cfg(windows)]
    {
        let _ = (source_window, source_local);
        let (popup_hwnd, scale) = POPUP_FRAME.with(|slot| slot.get())?;
        let surface = crate::ui::popup::surface_rect();
        if surface.right <= surface.left || surface.bottom <= surface.top {
            return None;
        }
        let (cx, cy) = super::win32::cursor_screen_pos();
        if !surface.contains(cx, cy) {
            return None;
        }
        let hit = super::win32::window_at_point(cx, cy);
        if hit != popup_hwnd && !hit.is_null() {
            return None;
        }
        let host = super::win32::window_rect(popup_hwnd);
        Some(gpui::point(
            gpui::px((cx - host.left) as f32 / scale),
            gpui::px((cy - host.top) as f32 / scale),
        ))
    }
    #[cfg(not(windows))]
    {
        let bounds = POPUP_FRAME.with(|slot| slot.get())?;
        let global = source_window.window_bounds().get_bounds().origin + source_local;
        bounds.contains(&global).then_some(global - bounds.origin)
    }
}

/// Whether the pointer currently lies over the Home widget gallery window.
pub(crate) fn hit_test_gallery(source_window: &Window, source_local: Point<Pixels>) -> bool {
    #[cfg(windows)]
    {
        let _ = (source_window, source_local);
        let Some(gallery_hwnd) = GALLERY_FRAME.with(|slot| slot.get()) else {
            return false;
        };
        let (cx, cy) = super::win32::cursor_screen_pos();
        let rect = super::win32::window_rect(gallery_hwnd);
        if cx < rect.left || cx >= rect.right || cy < rect.top || cy >= rect.bottom {
            return false;
        }
        let hit = super::win32::window_at_point(cx, cy);
        hit == gallery_hwnd || hit.is_null()
    }
    #[cfg(not(windows))]
    {
        let Some(bounds) = GALLERY_FRAME.with(|slot| slot.get()) else {
            return false;
        };
        let global = source_window.window_bounds().get_bounds().origin + source_local;
        bounds.contains(&global)
    }
}

pub(crate) fn set_over_popup(over: bool) {
    OVER_POPUP.with(|slot| slot.set(over));
}

pub(crate) fn is_over_popup() -> bool {
    OVER_POPUP.with(|slot| slot.get())
}

pub(crate) fn set_over_gallery(over: bool) {
    OVER_GALLERY.with(|slot| slot.set(over));
}

pub(crate) fn is_over_gallery() -> bool {
    OVER_GALLERY.with(|slot| slot.get())
}

pub(crate) fn reset_hover() {
    set_over_popup(false);
    set_over_gallery(false);
}
