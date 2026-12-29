//! Experimental startup only. GPUI owns its renderer; a weak UI-thread
//! handle lets the host change the parked renderer between frames without
//! sending a device-loss broadcast (which sleeps on the vsync thread).
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result};
use gpui::{DevicePixels, GpuSpecs, PlatformAtlas, Scene, Size, WindowBackgroundAppearance};

use crate::directx_devices::{DirectXDevices, MODE_CHANGE, software_rendering_requested};
use crate::directx_renderer::D3D11Renderer as Renderer;
pub use crate::directx_renderer::PreparedGpu;

// Session clones held by GPUI and the monitor must not pin the old WARP
// device. The monitor only tries this lock, and never holds it over recovery.
pub(crate) struct Session {
    pub(crate) active: parking_lot::Mutex<DirectXDevices>,
    pub(crate) temporary: bool,
    pub(crate) cancelled: AtomicBool,
    windows: Arc<OnceLock<fn()>>,
}

impl Session {
    pub(crate) fn new(devices: DirectXDevices, temporary: bool) -> Arc<Self> {
        Arc::new(Self {
            active: parking_lot::Mutex::new(devices),
            temporary,
            cancelled: AtomicBool::new(false),
            windows: Arc::default(),
        })
    }
}

pub(crate) fn initial_devices(disabled: bool) -> Result<Arc<Session>> {
    if !disabled && !software_rendering_requested() {
        match DirectXDevices::for_mode(true) {
            Ok(warp) => return Ok(Session::new(warp, true)),
            Err(error) => log::warn!("Temporary WARP unavailable: {error:#}"),
        }
    }
    Ok(Session::new(DirectXDevices::new()?, false))
}

thread_local! {
    static POPUP: RefCell<Option<GpuWarmup>> = const { RefCell::new(None) };
}

pub struct GpuWarmup {
    renderer: Weak<RefCell<Renderer>>,
    session: std::sync::Weak<Session>,
}

pub enum Handoff {
    Busy(Box<PreparedGpu>),
    Installed(RetiredWarp),
}

pub struct RetiredWarp(DirectXDevices);

impl RetiredWarp {
    /// No live renderer uses this context after the transfer. Release the
    /// remaining bound resources and WARP worker pool off the UI thread.
    pub fn release(self) {
        unsafe {
            self.0.device_context.ClearState();
            self.0.device_context.Flush();
        }
    }
}

impl GpuWarmup {
    pub fn take(on_renderer_drop: fn()) -> Option<Self> {
        let startup = POPUP.take()?;
        startup
            .session
            .upgrade()?
            .windows
            .set(on_renderer_drop)
            .ok()?;
        Some(startup)
    }

    pub fn cancelled(&self) -> bool {
        self.renderer.strong_count() == 0
            || self
                .session
                .upgrade()
                .is_none_or(|s| s.cancelled.load(Ordering::Acquire))
    }

    pub fn popup_only(&self) -> bool {
        // One reference in the session and one in the popup renderer.
        self.session
            .upgrade()
            .is_some_and(|s| Arc::strong_count(&s.windows) == 2)
    }

    pub fn parked(&self) -> bool {
        self.renderer
            .upgrade()
            .is_some_and(|renderer| renderer.try_borrow().is_ok_and(|r| r.parked()))
    }

    /// Call on the owning UI thread between frames, then refresh the window
    /// to discard GPUI's cached paint operations and repopulate its atlas.
    pub fn try_install(&self, gpu: Box<PreparedGpu>) -> Result<Handoff> {
        let renderer = self.renderer.upgrade().context("Popup closed")?;
        let session = self.session.upgrade().context("Session ended")?;
        let Ok(mut renderer) = renderer.try_borrow_mut() else {
            return Ok(Handoff::Busy(gpu));
        };
        let Some(mut active) = session.active.try_lock() else {
            return Ok(Handoff::Busy(gpu));
        };
        let Some(_guard) = MODE_CHANGE.try_lock() else {
            return Ok(Handoff::Busy(gpu));
        };
        anyhow::ensure!(
            !self.cancelled() && active.software,
            "Startup superseded by a renderer change"
        );
        // The monitor acknowledges a manual request by cancelling startup.
        // Allow it to observe the request before abandoning the prepared GPU.
        if !self.popup_only() || !renderer.parked() || software_rendering_requested() {
            return Ok(Handoff::Busy(gpu));
        }
        let devices = renderer.install_parked(*gpu)?;
        let old = std::mem::replace(&mut *active, devices);
        Ok(Handoff::Installed(RetiredWarp(old)))
    }
}

pub struct D3D11Renderer {
    inner: Rc<RefCell<Renderer>>,
    windows: Arc<OnceLock<fn()>>,
}

impl Drop for D3D11Renderer {
    fn drop(&mut self) {
        // GPUI can defer DestroyWindow past on_window_closed. Wake the
        // waiting UI task when the actual renderer is being released.
        if let Some(wake) = self.windows.get() {
            wake();
        }
    }
}

impl D3D11Renderer {
    pub(crate) fn wrap(renderer: Renderer, session: &Arc<Session>) -> Self {
        let inner = Rc::new(RefCell::new(renderer));
        if session.temporary
            && Arc::strong_count(&session.windows) == 1
            && session.active.lock().software
        {
            POPUP.set(Some(GpuWarmup {
                renderer: Rc::downgrade(&inner),
                session: Arc::downgrade(session),
            }));
        }
        Self {
            inner,
            windows: session.windows.clone(),
        }
    }

    pub(crate) fn handle_device_lost(&mut self, devices: &DirectXDevices) -> Result<()> {
        self.inner.borrow_mut().handle_device_lost(devices)
    }

    pub fn resize(&mut self, size: Size<DevicePixels>) {
        self.inner.borrow_mut().resize(size)
    }

    pub fn mark_drawable(&mut self) {
        self.inner.borrow_mut().mark_drawable()
    }

    pub fn draw(&mut self, scene: &Scene, appearance: WindowBackgroundAppearance) -> Result<()> {
        self.inner.borrow_mut().draw(scene, appearance)
    }

    #[cfg(feature = "test-support")]
    pub fn render_to_image(
        &mut self,
        scene: &Scene,
        appearance: WindowBackgroundAppearance,
    ) -> Result<image::RgbaImage> {
        self.inner.borrow_mut().render_to_image(scene, appearance)
    }

    pub fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.inner.borrow().sprite_atlas()
    }

    pub fn gpu_specs(&self) -> Result<GpuSpecs> {
        self.inner.borrow().gpu_specs()
    }
}
