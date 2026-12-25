#![windows_subsystem = "windows"]

mod app;
mod autostart;
mod darkmode;
mod dialogs;
mod icons;
mod logging;
mod settings;
mod theme;
mod util;

use std::env;
use std::thread;
use std::time::Duration;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::UI::WindowsAndMessaging::SetProcessDPIAware;

fn main() {
    unsafe {
        SetProcessDPIAware();
    }

    let args: Vec<String> = env::args().skip(1).collect();
    if let Some(mode) = args.first() {
        match mode.trim().to_ascii_lowercase().as_str() {
            "--light" => {
                theme::apply(true);
                thread::sleep(Duration::from_millis(900));
                return;
            }
            "--dark" => {
                theme::apply(false);
                thread::sleep(Duration::from_millis(900));
                return;
            }
            "--fix" => {
                theme::force_refresh();
                thread::sleep(Duration::from_millis(300));
                return;
            }
            "--auto" => {
                let auto_settings = settings::load();
                let now = settings::Settings::now();
                if let Some(want) = auto_settings.desired(now) {
                    theme::apply(want);
                    thread::sleep(Duration::from_millis(900));
                }
                return;
            }
            _ => {}
        }
    }

    let exe_path = env::current_exe().unwrap_or_default();
    logging::write(&format!(
        "start exe={} args={}",
        exe_path.display(),
        args.join(" ")
    ));

    // Keep this handle for the lifetime of the process (released on exit).
    let Some(_mutex) = app::acquire_single_instance() else {
        return;
    };

    let show_event = app::create_show_event().unwrap_or(std::ptr::null_mut());
    let first_run = !settings::config_path().exists();
    let settings = settings::load();
    if first_run {
        settings.save();
    }

    dialogs::init_common_controls();
    darkmode::init();

    let ok = app::run(settings, first_run, show_event);
    unsafe {
        if !show_event.is_null() {
            CloseHandle(show_event);
        }
        CloseHandle(_mutex);
    }
    if !ok {
        std::process::exit(1);
    }
}
