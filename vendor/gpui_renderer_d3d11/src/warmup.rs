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

#[derive(Default)]
pub(crate) struct Startup {
    pub(crate) installed: OnceLock<DirectXDevices>,
    pub(crate) cancelled: AtomicBool,
    windows: Arc<()>,
}

pub(crate) fn initial_devices(disabled: bool) -> Result<(DirectXDevices, Option<Arc<Startup>>)> {
    if !disabled && !software_rendering_requested() {
        match DirectXDevices::for_mode(true) {
            Ok(warp) => return Ok((warp, Some(Arc::default()))),
            Err(error) => log::warn!("Temporary WARP unavailable: {error:#}"),
        }
    }
    Ok((DirectXDevices::new()?, None))
}

thread_local! {
    static POPUP: RefCell<Option<GpuWarmup>> = const { RefCell::new(None) };
}

pub struct GpuWarmup {
    renderer: Weak<RefCell<Renderer>>,
    startup: Arc<Startup>,
}

impl GpuWarmup {
    pub fn take() -> Option<Self> {
        POPUP.take()
    }

    pub fn cancelled(&self) -> bool {
        self.startup.cancelled.load(Ordering::Acquire) || self.renderer.strong_count() == 0
    }

    pub fn popup_only(&self) -> bool {
        // One reference in the session and one in the popup renderer.
        Arc::strong_count(&self.startup.windows) == 2
    }

    pub fn parked(&self) -> bool {
        self.renderer
            .upgrade()
            .is_some_and(|renderer| renderer.try_borrow().is_ok_and(|r| r.parked()))
    }

    /// Call on the owning UI thread between frames, then refresh the window
    /// to discard GPUI's cached paint operations and repopulate its atlas.
    pub fn install(self, gpu: PreparedGpu) -> Result<()> {
        let renderer = self.renderer.upgrade().context("Popup closed")?;
        let mut renderer = renderer.try_borrow_mut()?;
        let _guard = MODE_CHANGE.try_lock().context("Renderer mode changing")?;
        anyhow::ensure!(
            !self.cancelled()
                && self.popup_only()
                && !software_rendering_requested()
                && self.startup.installed.get().is_none(),
            "Startup superseded by a renderer change"
        );
        let devices = renderer.install_parked(gpu)?;
        let _ = self.startup.installed.set(devices);
        Ok(())
    }
}

pub struct D3D11Renderer {
    inner: Rc<RefCell<Renderer>>,
    _window: Option<Arc<()>>,
}

impl D3D11Renderer {
    pub(crate) fn wrap(renderer: Renderer, startup: Option<&Arc<Startup>>) -> Self {
        let inner = Rc::new(RefCell::new(renderer));
        let window = startup.map(|startup| {
            if Arc::strong_count(&startup.windows) == 1 && startup.installed.get().is_none() {
                POPUP.set(Some(GpuWarmup {
                    renderer: Rc::downgrade(&inner),
                    startup: startup.clone(),
                }));
            }
            startup.windows.clone()
        });
        Self {
            inner,
            _window: window,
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
