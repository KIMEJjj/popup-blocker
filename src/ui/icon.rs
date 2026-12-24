use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, CreateFontIndirectW, DeleteObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DIB_RGB_COLORS, FF_DONTCARE, FW_NORMAL, HBITMAP, HFONT, LOGFONTW,
    OUT_DEFAULT_PRECIS,
};
use windows_sys::Win32::UI::HiDpi::{GetSystemMetricsForDpi, SystemParametersInfoForDpi};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO, NONCLIENTMETRICSW, SM_CXICON, SM_CXSMICON,
    SPI_GETNONCLIENTMETRICS,
};

use crate::win32::scale_for_dpi;

/// RAII wrapper for GDI `HBITMAP` (ensures immediate `DeleteObject` after `CreateIconIndirect`).
pub struct OwnedBitmap(pub HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
            self.0 = null_mut();
        }
    }
}

/// RAII wrapper for Win32 `HICON` (`DestroyIcon` on drop).
pub struct OwnedIcon(pub HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DestroyIcon(self.0);
            }
            self.0 = null_mut();
        }
    }
}

/// RAII wrapper for GDI `HFONT` (`DeleteObject` on drop).
pub struct OwnedFont(pub HFONT);

impl Drop for OwnedFont {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
            self.0 = null_mut();
        }
    }
}

/// Creates a high-visibility 32bpp premultiplied-BGRA shield icon in memory (zero `.ico` dependency).
pub fn create_shield_icon(size: i32) -> Option<OwnedIcon> {
    let size = size.clamp(16, 128);
    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut bits: *mut c_void = null_mut();
        let hbm_color_raw =
            CreateDIBSection(null_mut(), &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if hbm_color_raw.is_null() || bits.is_null() {
            return None;
        }
        let hbm_color = OwnedBitmap(hbm_color_raw);

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        render_shield_pixels(pixels, size);

        let hbm_mask_raw = CreateBitmap(size, size, 1, 1, null());
        if hbm_mask_raw.is_null() {
            return None;
        }
        let hbm_mask = OwnedBitmap(hbm_mask_raw);

        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask.0,
            hbmColor: hbm_color.0,
        };
        let icon = CreateIconIndirect(&info);
        // `hbm_color` and `hbm_mask` are copied internally by `CreateIconIndirect`
        // and automatically freed right here when their `OwnedBitmap` guards drop.
        if icon.is_null() {
            None
        } else {
            Some(OwnedIcon(icon))
        }
    }
}

pub fn create_small_and_large_icons(dpi: u32) -> (Option<OwnedIcon>, Option<OwnedIcon>) {
    let small_size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16);
    let large_size = unsafe { GetSystemMetricsForDpi(SM_CXICON, dpi) }.max(32);
    (create_shield_icon(small_size), create_shield_icon(large_size))
}

fn render_shield_pixels(pixels: &mut [u32], size: i32) {
    let fsize = size as f32;
    let cx = (fsize - 1.0) * 0.5;
    let cy = (fsize - 1.0) * 0.5;
    let radius = fsize * 0.45;
    let border = (fsize * 0.10).max(1.5);

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();

            // Deep blue circle badge with bright white "block" slash (no-popup symbol)
            let pixel = if dist <= radius {
                let inner_r = radius - border;
                let on_ring = dist >= inner_r;
                // Diagonal slash across the inner circle
                let diag_dist = (dx - dy).abs() * std::f32::consts::FRAC_1_SQRT_2;
                let on_slash = dist < inner_r && diag_dist <= (border * 0.65);

                if on_ring || on_slash {
                    // Crisp white (BGRA premultiplied)
                    0xFFFF_FFFFu32
                } else {
                    // Vibrant cobalt blue (#1E64DC -> BGRA: B=DC, G=64, R=1E, A=FF)
                    0xFF1E_64DCu32
                }
            } else {
                0x0000_0000u32
            };

            pixels[(y * size + x) as usize] = pixel;
        }
    }
}

/// Creates a crisp Korean-capable UI font scaled to `dpi` using Windows' message font
/// (`SPI_GETNONCLIENTMETRICS`), falling back to `Malgun Gothic`.
pub fn create_ui_font(dpi: u32) -> OwnedFont {
    unsafe {
        let mut ncm: NONCLIENTMETRICSW = std::mem::zeroed();
        ncm.cbSize = size_of::<NONCLIENTMETRICSW>() as u32;
        if SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS,
            ncm.cbSize,
            &mut ncm as *mut _ as *mut c_void,
            0,
            dpi,
        ) != 0
        {
            let hfont = CreateFontIndirectW(&ncm.lfMessageFont);
            if !hfont.is_null() {
                return OwnedFont(hfont);
            }
        }

        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfHeight = -scale_for_dpi(13, dpi);
        lf.lfWeight = FW_NORMAL as i32;
        lf.lfCharSet = DEFAULT_CHARSET;
        lf.lfOutPrecision = OUT_DEFAULT_PRECIS;
        lf.lfClipPrecision = CLIP_DEFAULT_PRECIS;
        lf.lfQuality = CLEARTYPE_QUALITY;
        lf.lfPitchAndFamily = DEFAULT_PITCH | FF_DONTCARE;
        let face = "Malgun Gothic";
        for (i, ch) in face.encode_utf16().take(31).enumerate() {
            lf.lfFaceName[i] = ch;
        }
        OwnedFont(CreateFontIndirectW(&lf))
    }
}
