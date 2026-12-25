use std::ffi::c_void;
use std::mem::size_of;
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::util::wide;

type SetPreferredAppModeFn = unsafe extern "system" fn(i32) -> i32;
type AllowDarkModeForWindowFn = unsafe extern "system" fn(HWND, i32) -> i32;
type FlushMenuThemesFn = unsafe extern "system" fn();

#[derive(Default)]
struct Api {
    set_preferred_app_mode: Option<SetPreferredAppModeFn>,
    allow_dark_mode_for_window: Option<AllowDarkModeForWindowFn>,
    flush_menu_themes: Option<FlushMenuThemesFn>,
}

fn api() -> &'static Api {
    static API: OnceLock<Api> = OnceLock::new();
    API.get_or_init(|| unsafe {
        // uxtheme exposes these dark-mode helpers only by ordinal.
        let name = wide("uxtheme.dll");
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return Api::default();
        }
        let fetch = |ordinal: usize| GetProcAddress(module, ordinal as *const u8);
        Api {
            set_preferred_app_mode: fetch(135).map(|f| std::mem::transmute(f)),
            allow_dark_mode_for_window: fetch(133).map(|f| std::mem::transmute(f)),
            flush_menu_themes: fetch(136).map(|f| std::mem::transmute(f)),
        }
    })
}

/// Allow Windows to draw common controls and popup menus in its dark theme.
pub fn init() {
    if let Some(set_preferred) = api().set_preferred_app_mode {
        unsafe {
            set_preferred(1); // PreferredAppMode::AllowDark
        }
    }
    refresh_menu_themes();
}

pub fn allow_window(hwnd: HWND, allow: bool) {
    if let Some(allow_dark) = api().allow_dark_mode_for_window {
        unsafe {
            allow_dark(hwnd, i32::from(allow));
        }
    }
}

pub fn set_dark_titlebar(hwnd: HWND, dark: bool) {
    let value = i32::from(dark);
    for attribute in [DWMWA_USE_IMMERSIVE_DARK_MODE as u32, 19] {
        let result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const i32 as *const c_void,
                size_of::<i32>() as u32,
            )
        };
        if result >= 0 {
            break;
        }
    }
}

pub fn set_cloaked(hwnd: HWND, cloaked: bool) {
    let value = i32::from(cloaked);
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK as u32,
            &value as *const i32 as *const c_void,
            size_of::<i32>() as u32,
        );
    }
}

pub fn refresh_menu_themes() {
    if let Some(flush) = api().flush_menu_themes {
        unsafe {
            flush();
        }
    }
}
