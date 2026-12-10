//! Mica backdrop and size cap for the Settings and onboarding windows.
//!
//! GPUI 0.3.0 requests `DWMSBT_MAINWINDOW` and clears the DirectComposition
//! swap chain to transparent when `WindowBackgroundAppearance::MicaBackdrop` is
//! used. [`Backdrop::install`] also extends the frame into the client area,
//! hides the accent-colored window border on Windows 11, removes
//! `WS_MAXIMIZEBOX`, caps `ptMaxTrackSize` in `WM_GETMINMAXINFO`, and keeps
//! the 1–2px non-client top strip on Windows 11 so DWM does not draw native
//! caption buttons underneath ours. [`sync`] re-applies the app's resolved
//! Light/Dark theme whenever the app theme or system appearance changes, so a
//! forced theme tints Mica from the first frame.
//!
//! [`sync`]: Backdrop::sync

use gpui::{Window, WindowAppearance};

#[derive(Default)]
pub(crate) struct Backdrop {
    #[cfg(windows)]
    hwnd: Option<windows_sys::Win32::Foundation::HWND>,
    mica: bool,
    applied: Option<(bool, WindowAppearance)>,
}

impl Backdrop {
    /// Ask DWM for Mica and install the native size-cap / frame subclass.
    /// Falls back to the opaque palette where the system backdrop is
    /// unavailable (before Windows 11 22H2).
    pub(crate) fn install(window: &Window, max: (f32, f32)) -> Self {
        #[cfg(windows)]
        {
            use windows_sys::Win32::Graphics::Dwm::{
                DWMSBT_MAINWINDOW, DWMWA_SYSTEMBACKDROP_TYPE, DwmExtendFrameIntoClientArea,
                DwmSetWindowAttribute,
            };
            use windows_sys::Win32::UI::Controls::MARGINS;

            let Some(hwnd) = crate::ui::gui::hwnd_from_window(window) else {
                return Self::default();
            };
            let backdrop = DWMSBT_MAINWINDOW;
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            hide_border(hwnd);
            // SAFETY: `hwnd` is this window's live handle; both calls only
            // read the pointed-to values for the duration of the call.
            let mica = unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE as u32,
                    (&raw const backdrop).cast(),
                    size_of_val(&backdrop) as u32,
                ) >= 0
                    && DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0
            };
            install_frame_subclass(hwnd, max, mica);
            Self {
                hwnd: Some(hwnd),
                mica,
                applied: None,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (window, max);
            Self::default()
        }
    }

    pub(crate) fn mica(&self) -> bool {
        self.mica
    }

    /// Tint the backdrop, frame and caption strip for the resolved theme.
    /// Cheap to call every frame: DWM is only touched when the theme or the
    /// system appearance (which GPUI mirrors into the frame) changes.
    pub(crate) fn sync(&mut self, dark: bool, appearance: WindowAppearance) {
        if self.applied == Some((dark, appearance)) {
            return;
        }
        self.applied = Some((dark, appearance));
        #[cfg(windows)]
        if let Some(hwnd) = self.hwnd {
            use windows_sys::Win32::Graphics::Dwm::{
                DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
            };
            let value: i32 = dark.into();
            // Mica's base tone, as a COLORREF (0x00BBGGRR): keeps the caption
            // strip neutral instead of the system accent.
            let caption: u32 = if dark { 0x0020_2020 } else { 0x00F3_F3F3 };
            // SAFETY: as above; the values are read during each call only.
            unsafe {
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    (&raw const value).cast(),
                    size_of_val(&value) as u32,
                );
                DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_CAPTION_COLOR as u32,
                    (&raw const caption).cast(),
                    size_of_val(&caption) as u32,
                );
            }
        }
    }
}

/// Turn off the accent-tinted 1px window border (Windows 11 only; a no-op
/// where DWM has no border control).
#[cfg(windows)]
fn hide_border(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute,
    };
    let none = DWMWA_COLOR_NONE;
    // SAFETY: live handle; the value is read during the call only.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            (&raw const none).cast(),
            size_of_val(&none) as u32,
        );
    }
}

/// Drop `WS_MAXIMIZEBOX`, cap `ptMaxTrackSize` in `WM_GETMINMAXINFO`, and
/// keep the 1–2px Win11 top non-client strip when Mica extends the frame.
#[cfg(windows)]
fn install_frame_subclass(hwnd: windows_sys::Win32::Foundation::HWND, max: (f32, f32), mica: bool) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SWP_NOZORDER, SetWindowLongW, SetWindowPos, WS_MAXIMIZEBOX,
    };

    // SAFETY: `hwnd` belongs to the window being constructed on the UI thread.
    unsafe {
        let max_w = max.0.round().clamp(1.0, 32_767.0) as usize;
        let max_h = max.1.round().clamp(1.0, 32_767.0) as usize;
        let packed = (usize::from(mica) << 31) | (max_w << 16) | max_h;
        SetWindowSubclass(hwnd, Some(frame_subclass), FRAME_SUBCLASS_ID, packed);

        let style = GetWindowLongW(hwnd, GWL_STYLE);
        let without_max = style & !(WS_MAXIMIZEBOX as i32);
        if without_max != style {
            SetWindowLongW(hwnd, GWL_STYLE, without_max);
        }
        // Always trigger `WM_NCCALCSIZE` after installing the subclass so the
        // non-client strip takes effect before the first frame.
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(windows)]
const FRAME_SUBCLASS_ID: usize = 0x4D42_4D58;

#[cfg(windows)]
unsafe extern "system" fn frame_subclass(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    subclass_id: usize,
    ref_data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClientRect, GetWindowRect, IsIconic, IsZoomed, MINMAXINFO, NCCALCSIZE_PARAMS,
        WM_GETMINMAXINFO, WM_NCCALCSIZE, WM_NCDESTROY,
    };

    if msg == WM_NCDESTROY {
        // SAFETY: removing our own subclass during window teardown.
        unsafe {
            RemoveWindowSubclass(hwnd, Some(frame_subclass), subclass_id);
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
    }

    // Let GPUI's window procedure run first.
    // SAFETY: forwarding the message on the window's UI thread.
    let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
    if msg == WM_NCCALCSIZE && wparam != 0 && lparam != 0 && (ref_data & (1 << 31)) != 0 {
        // GPUI 0.3.0 gives the full top edge to the client area. With
        // `DwmExtendFrameIntoClientArea(-1)` on Windows 11, that causes DWM to
        // paint native caption buttons underneath ours. Keeping a 1–2px top
        // strip (painted neutral via `DWMWA_CAPTION_COLOR`) prevents it.
        // SAFETY: `hwnd` is live and `lparam` points to `NCCALCSIZE_PARAMS`.
        unsafe {
            if IsZoomed(hwnd) == 0 {
                let dpi = GetDpiForWindow(hwnd);
                let top_inset = if dpi > 0 {
                    (dpi as f32 / 96.0).round() as i32
                } else {
                    1
                };
                let params = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                params.rgrc[0].top += top_inset;
            }
        }
        return result;
    }
    if msg == WM_GETMINMAXINFO && lparam != 0 {
        let max_w = ((ref_data >> 16) & 0x7FFF) as f32;
        let max_h = (ref_data & 0x7FFF) as f32;
        // SAFETY: `hwnd` is live and `lparam` points to Windows' `MINMAXINFO`.
        unsafe {
            let dpi = GetDpiForWindow(hwnd);
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let (width_offset, height_offset) = if IsIconic(hwnd) == 0 {
                let mut window_rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let mut client_rect = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                if GetWindowRect(hwnd, &mut window_rect) != 0
                    && GetClientRect(hwnd, &mut client_rect) != 0
                    && client_rect.right > client_rect.left
                    && client_rect.bottom > client_rect.top
                {
                    (
                        (window_rect.right - window_rect.left)
                            - (client_rect.right - client_rect.left),
                        (window_rect.bottom - window_rect.top)
                            - (client_rect.bottom - client_rect.top),
                    )
                } else {
                    (0, 0)
                }
            } else {
                (0, 0)
            };
            let minmax = &mut *(lparam as *mut MINMAXINFO);
            minmax.ptMaxTrackSize.x = (max_w * scale) as i32 + width_offset;
            minmax.ptMaxTrackSize.y = (max_h * scale) as i32 + height_offset;
        }
        return 0;
    }
    result
}
