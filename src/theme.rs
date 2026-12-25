use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    RDW_ALLCHILDREN, RDW_FRAME, RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, HWND_BROADCAST, SendMessageTimeoutW, WM_SETTINGCHANGE,
    WM_THEMECHANGED,
};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE};

use crate::util::wide;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const SMTO_ABORTIFHUNG: u32 = 0x0002;

static TASKBAR_COUNT: AtomicUsize = AtomicUsize::new(0);

fn read_dword(name: &str) -> Option<u32> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(PERSONALIZE, KEY_QUERY_VALUE)
        .ok()?;
    key.get_value::<u32, _>(name).ok()
}

fn write_dword(name: &str, value: u32) -> Result<(), String> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(PERSONALIZE).map_err(|e| e.to_string())?;
    let _: () = key.set_value(name, &value).map_err(|e| e.to_string())?;
    Ok(())
}

/// `None` means the registry value could not be read.
pub fn read_current() -> Option<bool> {
    read_dword("AppsUseLightTheme").map(|v| v != 0)
}

pub fn apply(light: bool) -> bool {
    let value = if light { 1u32 } else { 0u32 };
    let result = (|| -> Result<(), String> {
        write_dword("AppsUseLightTheme", value)?;
        write_dword("SystemUsesLightTheme", value)?;
        Ok(())
    })();
    if let Err(err) = result {
        crate::logging::write(&format!("apply theme failed: {err}"));
        return false;
    }

    refresh();
    crate::darkmode::refresh_menu_themes();

    // Secondary taskbars sometimes lag behind the first broadcast.
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(700));
        refresh();
    });
    true
}

fn send_timeout(hwnd: HWND, msg: u32, lparam: isize, timeout: u32) {
    let mut result: usize = 0;
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            msg,
            0 as WPARAM,
            lparam as LPARAM,
            SMTO_ABORTIFHUNG,
            timeout,
            &mut result,
        );
    }
}

/// Broadcast a color-scheme change and poke the taskbar on every monitor.
pub fn refresh() {
    let immersive = wide("ImmersiveColorSet");
    send_timeout(
        HWND_BROADCAST,
        WM_SETTINGCHANGE,
        immersive.as_ptr() as isize,
        1000,
    );
    send_timeout(HWND_BROADCAST, WM_THEMECHANGED, 0, 1000);
    poke_taskbars();
}

fn poke_taskbars() {
    TASKBAR_COUNT.store(0, Ordering::Relaxed);
    unsafe {
        EnumWindows(Some(enum_taskbars), 0);
    }
    crate::logging::write(&format!(
        "poked {} taskbar window(s)",
        TASKBAR_COUNT.load(Ordering::Relaxed)
    ));
}

unsafe extern "system" fn enum_taskbars(hwnd: HWND, _lparam: LPARAM) -> i32 {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len > 0 {
        let name = String::from_utf16_lossy(&buf[..len as usize]);
        if name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd" {
            TASKBAR_COUNT.fetch_add(1, Ordering::Relaxed);
            let immersive = wide("ImmersiveColorSet");
            send_timeout(hwnd, WM_SETTINGCHANGE, immersive.as_ptr() as isize, 200);
            send_timeout(hwnd, WM_THEMECHANGED, 0, 200);
            unsafe {
                RedrawWindow(
                    hwnd,
                    ptr::null(),
                    ptr::null_mut(),
                    RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW | RDW_FRAME,
                );
            }
        }
    }
    1
}

/// Briefly flip transparency so DWM redraws every taskbar.
pub fn force_refresh() {
    let started = Instant::now();
    let original = read_dword("EnableTransparency").unwrap_or(1);
    let toggled = if original == 1 { 0 } else { 1 };
    if let Err(err) = write_dword("EnableTransparency", toggled) {
        crate::logging::write(&format!("force refresh step failed: {err}"));
    }
    poke_taskbars();
    thread::sleep(Duration::from_millis(120));
    if let Err(err) = write_dword("EnableTransparency", original) {
        crate::logging::write(&format!("force refresh restore failed: {err}"));
    }
    poke_taskbars();
    crate::logging::write(&format!(
        "force refresh performed in {} ms",
        started.elapsed().as_millis()
    ));
}
