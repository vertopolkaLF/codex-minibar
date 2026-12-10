//! Linux-specific window operations that GPUI does not expose directly:
//! EWMH always-on-top on X11 and `xdg-activation-v1` token activation on Wayland.

use std::ffi::c_void;
use std::ptr::NonNull;

use anyhow::{Context, Result};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::sys::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt as _, EventMask};

/// Requests or removes `_NET_WM_STATE_ABOVE` on X11. No-op on Wayland or when
/// the window handle is unavailable.
pub fn set_always_on_top(window: &gpui::Window, enabled: bool) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Xcb(xcb) = handle.as_raw() else {
        return;
    };
    if let Err(error) = send_net_wm_state_above(xcb.window.get(), enabled) {
        crate::platform::logger::info(format!("X11 always-on-top update failed: {error:#}"));
    }
}

fn send_net_wm_state_above(window_id: u32, enabled: bool) -> Result<()> {
    let (conn, screen_num) = x11rb::connect(None).context("connect to X11 display")?;
    let root = conn
        .setup()
        .roots
        .get(screen_num)
        .context("missing X11 screen")?
        .root;
    let net_wm_state = conn
        .intern_atom(false, b"_NET_WM_STATE")?
        .reply()
        .context("intern _NET_WM_STATE")?
        .atom;
    let above = conn
        .intern_atom(false, b"_NET_WM_STATE_ABOVE")?
        .reply()
        .context("intern _NET_WM_STATE_ABOVE")?
        .atom;
    let message = ClientMessageEvent::new(
        32,
        window_id,
        net_wm_state,
        [u32::from(enabled), above, 0, 1, 0],
    );
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        message,
    )?
    .check()
    .context("send _NET_WM_STATE_ABOVE client message")?;
    conn.flush().context("flush X11 connection")?;
    Ok(())
}

/// Activates `window` with an `xdg-activation-v1` token on Wayland, falling
/// back to GPUI's ordinary activation on other backends or if the protocol fails.
pub fn activate_window_with_token(window: &gpui::Window, token: String) {
    let Ok(display) = HasDisplayHandle::display_handle(window) else {
        window.activate_window();
        return;
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        window.activate_window();
        return;
    };
    if let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
        (display.as_raw(), handle.as_raw())
        && activate_wayland_with_token(display.display, surface.surface, token).is_ok()
    {
        return;
    }
    window.activate_window();
}

struct ActivationState;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ActivationState {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(ActivationState: ignore XdgActivationV1);

fn activate_wayland_with_token(
    display: NonNull<c_void>,
    surface: NonNull<c_void>,
    token: String,
) -> Result<()> {
    // SAFETY: `display` and `surface` belong to GPUI's live Wayland window on
    // the UI thread. `Backend::from_foreign_display` uses guest mode so it does
    // not close the display when dropped.
    let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
    let conn = Connection::from_backend(backend);
    // SAFETY: `surface` is a valid `wl_surface` proxy pointer for `display`.
    let surface_id =
        unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.as_ptr().cast()) }?;
    let wl_surface = WlSurface::from_id(&conn, surface_id)?;
    let (globals, queue) = registry_queue_init::<ActivationState>(&conn)?;
    let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ())?;
    activation.activate(token, &wl_surface);
    activation.destroy();
    conn.flush()?;
    Ok(())
}
