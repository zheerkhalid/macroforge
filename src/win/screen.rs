//! Reading the screen: one pixel, or all monitors as a picture.

use crate::backend::{Bitmap, Rect};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN};

pub fn virtual_screen() -> Rect {
    // SAFETY: plain queries.
    unsafe {
        Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

/// The colour at a screen point as 0xRRGGBB.
pub fn pixel(x: i32, y: i32) -> Option<u32> {
    // SAFETY: the screen DC is released before returning.
    unsafe {
        let dc = GetDC(HWND::default());
        if dc.is_invalid() {
            return None;
        }
        let c = GetPixel(dc, x, y);
        ReleaseDC(HWND::default(), dc);
        if c.0 == CLR_INVALID {
            return None;
        }
        let v = c.0;
        Some((v & 0xFF) << 16 | (v & 0xFF00) | (v >> 16) & 0xFF)
    }
}

/// A picture of a screen area.
pub fn capture(area: Rect) -> Option<Bitmap> {
    if area.w <= 0 || area.h <= 0 {
        return None;
    }
    // SAFETY: GDI objects created here are selected out and deleted before
    // returning; the pixel buffer is sized for the requested format.
    unsafe {
        let screen = GetDC(HWND::default());
        if screen.is_invalid() {
            return None;
        }
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, area.w, area.h);
        let old = SelectObject(mem, bmp);
        let ok = BitBlt(mem, 0, 0, area.w, area.h, screen, area.x, area.y, SRCCOPY | CAPTUREBLT).is_ok();
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: area.w,
                biHeight: -area.h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut raw = vec![0u32; (area.w * area.h) as usize];
        let lines = if ok {
            GetDIBits(mem, bmp, 0, area.h as u32, Some(raw.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS)
        } else {
            0
        };
        SelectObject(mem, old);
        let _ = DeleteObject(bmp);
        let _ = DeleteDC(mem);
        ReleaseDC(HWND::default(), screen);
        if lines == 0 {
            return None;
        }
        for p in raw.iter_mut() {
            *p &= 0xFF_FFFF;
        }
        Some(Bitmap {
            w: area.w as usize,
            h: area.h as usize,
            px: raw,
        })
    }
}
