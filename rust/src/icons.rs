use std::mem::{size_of, zeroed};
use std::ptr;

use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DeleteObject, GetDC,
    HFONT, HGDIOBJ, ReleaseDC,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICONINFO,
};

const SIZE: i32 = 16;

fn point_segment_distance(px: f32, py: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - x1) * dx + (py - y1) * dy) / len2).clamp(0.0, 1.0)
    };
    let cx = x1 + t * dx;
    let cy = y1 + t * dy;
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

fn sun_coverage(x: f32, y: f32) -> f32 {
    let dx = x - 8.0;
    let dy = y - 8.0;
    let mut covered = if dx * dx + dy * dy <= 3.5 * 3.5 {
        1.0
    } else {
        0.0
    };
    for i in 0..8 {
        let angle = i as f32 * std::f32::consts::FRAC_PI_4;
        let x1 = 8.0 + angle.cos() * 6.1;
        let y1 = 8.0 + angle.sin() * 6.1;
        let x2 = 8.0 + angle.cos() * 7.5;
        let y2 = 8.0 + angle.sin() * 7.5;
        if point_segment_distance(x, y, x1, y1, x2, y2) <= 0.75 {
            covered = 1.0;
        }
    }
    covered
}

fn moon_coverage(x: f32, y: f32) -> f32 {
    let dx = x - 8.0;
    let dy = y - 8.0;
    if dx * dx + dy * dy > 6.0 * 6.0 {
        return 0.0;
    }
    let cx = x - 12.0;
    let cy = y - 6.5;
    if cx * cx + cy * cy <= 5.5 * 5.5 {
        0.0
    } else {
        1.0
    }
}

fn render(
    sample: fn(f32, f32) -> f32,
    r: u8,
    g: u8,
    b: u8,
) -> [u8; SIZE as usize * SIZE as usize * 4] {
    const SS: usize = 4;
    let mut pixels = [0u8; SIZE as usize * SIZE as usize * 4];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut sum = 0.0f32;
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    sum += sample(px, py);
                }
            }
            let alpha = (sum / (SS * SS) as f32 * 255.0).round() as u8;
            let i = (y as usize * SIZE as usize + x as usize) * 4;
            // 32-bit icons use premultiplied alpha.
            pixels[i] = (b as u16 * alpha as u16 / 255) as u8;
            pixels[i + 1] = (g as u16 * alpha as u16 / 255) as u8;
            pixels[i + 2] = (r as u16 * alpha as u16 / 255) as u8;
            pixels[i + 3] = alpha;
        }
    }
    pixels
}

unsafe fn hicon_from_pixels(pixels: &[u8]) -> Option<HICON> {
    unsafe {
        let hdc = GetDC(ptr::null_mut());
        if hdc.is_null() {
            return None;
        }

        let mut bmi: BITMAPINFO = zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..zeroed()
        };

        let mut bits: *mut core::ffi::c_void = ptr::null_mut();
        let color = CreateDIBSection(
            hdc,
            &bmi,
            0, // DIB_RGB_COLORS
            &mut bits,
            ptr::null_mut(),
            0,
        );
        if color.is_null() || bits.is_null() {
            ReleaseDC(ptr::null_mut(), hdc);
            return None;
        }
        ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());

        let mask_bits = [0u8; 32];
        let mask = CreateBitmap(SIZE, SIZE, 1, 1, mask_bits.as_ptr() as *const _);
        if mask.is_null() {
            DeleteObject(color as HGDIOBJ);
            ReleaseDC(ptr::null_mut(), hdc);
            return None;
        }

        let info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let icon = CreateIconIndirect(&info);
        DeleteObject(mask as HGDIOBJ);
        DeleteObject(color as HGDIOBJ);
        ReleaseDC(ptr::null_mut(), hdc);
        if icon.is_null() { None } else { Some(icon) }
    }
}

pub struct TrayIcons {
    pub sun: HICON,
    pub moon: HICON,
}

impl TrayIcons {
    pub fn create() -> Option<Self> {
        let sun_pixels = render(sun_coverage, 255, 190, 40);
        let moon_pixels = render(moon_coverage, 70, 130, 220);
        unsafe {
            let sun = hicon_from_pixels(&sun_pixels)?;
            let moon = hicon_from_pixels(&moon_pixels)?;
            Some(Self { sun, moon })
        }
    }
}

impl Drop for TrayIcons {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.sun);
            DestroyIcon(self.moon);
        }
    }
}

#[allow(dead_code)]
fn _type_anchor(_: HFONT) {}
