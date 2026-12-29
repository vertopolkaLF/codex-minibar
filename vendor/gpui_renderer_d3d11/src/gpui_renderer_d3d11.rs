#![cfg(target_os = "windows")]

mod directx_atlas;
mod directx_devices;
mod directx_renderer;
#[cfg(feature = "warp-start")]
mod warmup;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use anyhow::{Context, Result};
use windows::Win32::Foundation::HWND;

pub use directx_devices::set_software_rendering;
use directx_devices::{DirectXDevices, try_to_recover_from_device_lost};
#[cfg(not(feature = "warp-start"))]
pub use directx_renderer::D3D11Renderer;
#[cfg(feature = "warp-start")]
pub use warmup::{D3D11Renderer, GpuWarmup, PreparedGpu};

/// Text rendering preferences used by the D3D11 glyph shaders.
#[derive(Clone, Copy)]
pub struct FontRenderingParams {
    pub gamma_ratios: [f32; 4],
    pub grayscale_enhanced_contrast: f32,
    pub subpixel_enhanced_contrast: f32,
    pub is_bgr: bool,
}

/// Shared D3D11 devices for windows in one graphics session.
#[derive(Clone)]
pub struct D3D11Session {
    devices: DirectXDevices,
    #[cfg(feature = "warp-start")]
    startup: Option<Arc<warmup::Startup>>,
    disable_direct_composition: bool,
    invalidate_devices: Arc<AtomicBool>,
}

impl D3D11Session {
    /// Creates the device set shared by the windows of a platform instance.
    pub fn new(disable_direct_composition: bool) -> Result<Self> {
        #[cfg(feature = "warp-start")]
        let (devices, startup) = warmup::initial_devices(disable_direct_composition)?;
        #[cfg(not(feature = "warp-start"))]
        let devices = DirectXDevices::new().context("Creating DirectX devices")?;
        Ok(Self {
            devices,
            #[cfg(feature = "warp-start")]
            startup,
            disable_direct_composition,
            invalidate_devices: Arc::new(AtomicBool::new(false)),
        })
    }

    fn current_devices(&self) -> &DirectXDevices {
        #[cfg(feature = "warp-start")]
        if let Some(devices) = self.startup.as_ref().and_then(|s| s.installed.get()) {
            return devices;
        }
        &self.devices
    }

    /// Whether windows need a DirectComposition presentation target.
    pub fn uses_direct_composition(&self) -> bool {
        !self.disable_direct_composition
    }

    /// Creates the renderer for a window with the platform's font preferences.
    pub fn create_renderer(
        &self,
        hwnd: HWND,
        font_params: FontRenderingParams,
    ) -> Result<D3D11Renderer> {
        let renderer = directx_renderer::D3D11Renderer::new(
            hwnd,
            self.current_devices(),
            self.disable_direct_composition,
            font_params,
            self.invalidate_devices.clone(),
        )
        .context("Creating DirectX renderer")?;
        #[cfg(feature = "warp-start")]
        let renderer = D3D11Renderer::wrap(renderer, self.startup.as_ref());
        Ok(renderer)
    }

    /// Rebuilds one window's resources using the recovered session's devices.
    pub fn recover_renderer(&self, renderer: &mut D3D11Renderer) -> Result<()> {
        renderer.handle_device_lost(self.current_devices())
    }

    /// True for snapshots of the same session, including after device replacement.
    pub fn same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.invalidate_devices, &other.invalidate_devices)
    }

    /// Returns a check for the frame thread. On device loss the callback receives
    /// the replacement session snapshot to install before drawing again.
    pub fn device_monitor(
        &self,
        on_recovered: impl Fn(&D3D11Session) + Send + 'static,
    ) -> impl FnMut() -> Result<()> + Send + 'static {
        let mut graphics = self.clone();
        let mut software_rendering = graphics.devices.software;
        #[cfg(feature = "warp-start")]
        if graphics.startup.is_some() {
            // Temporary WARP is not a request to change the user's GPU preference.
            software_rendering = false;
        }
        move || {
            #[cfg(feature = "warp-start")]
            let Some(guard) = directx_devices::MODE_CHANGE.try_lock() else {
                return Ok(());
            };
            let device_lost = unsafe { graphics.current_devices().device.GetDeviceRemovedReason() };
            if let Err(error) = &device_lost {
                log::error!("DirectX device lost detected: {error:?}");
            }
            let invalidated = graphics.invalidate_devices.swap(false, Ordering::Acquire);
            // codex-minibar patch: a software rendering switch rebuilds
            // the devices like a device loss, without the settle delay.
            // Each request is attempted once, so a failing switch keeps
            // the current devices instead of retrying every frame.
            let requested = directx_devices::software_rendering_requested();
            let switch = requested != software_rendering;
            software_rendering = requested;
            let lost = device_lost.is_err() || invalidated;
            if !lost && !switch {
                return Ok(());
            }
            #[cfg(feature = "warp-start")]
            {
                if let Some(startup) = &graphics.startup {
                    startup.cancelled.store(true, Ordering::Release);
                    if !lost && graphics.current_devices().software == requested {
                        return Ok(());
                    }
                }
                drop(guard);
            }

            // Recreating the device too soon after loss can leave windows blank.
            if lost {
                std::thread::sleep(Duration::from_millis(350));
            }
            let recovered = try_to_recover_from_device_lost(|| {
                DirectXDevices::new()
                    .context("Failed to recreate new DirectX devices after device lost")
            });
            match recovered {
                Ok(devices) => {
                    #[cfg(feature = "warp-start")]
                    {
                        if !lost
                            && devices.software != directx_devices::software_rendering_requested()
                        {
                            return Ok(());
                        }
                        graphics.startup = None;
                    }
                    graphics.devices = devices;
                    log::info!("DirectX devices successfully recreated.");
                    on_recovered(&graphics);
                    Ok(())
                }
                Err(error) if switch && !lost => {
                    log::error!("Failed to switch DirectX software rendering mode: {error:#}");
                    Ok(())
                }
                Err(error) => Err(error),
            }
        }
    }
}
