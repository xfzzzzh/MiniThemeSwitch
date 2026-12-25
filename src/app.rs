use crate::autostart;
use crate::dialogs;
use crate::icons::TrayIcons;
use crate::logging;
use crate::settings::Settings;
use crate::theme;
use crate::util::{copy_wide, format_hhmm, wide};
use chrono::Local;
use std::cell::RefCell;
use std::mem::zeroed;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use windows_sys::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, SetLastError, WPARAM,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetForegroundWindow, GetMessageW, KillTimer, MF_CHECKED,
    MF_DISABLED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG, PBT_APMRESUMEAUTOMATIC,
    PBT_APMRESUMESUSPEND, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetForegroundWindow, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    TranslateMessage, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_NULL, WM_POWERBROADCAST,
    WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WTS_SESSION_UNLOCK,
};

const TRAY_ID: u32 = 1;
const WM_APP_TRAY_EVENT: u32 = WM_APP + 1;
const WM_APP_SHOW_EVENT: u32 = WM_APP + 33;
const WM_APP_TICK_EVENT: u32 = WM_APP + 34;

const TIMER_TICK: usize = 1;

const IDM_LIGHT: u32 = 1001;
const IDM_DARK: u32 = 1002;
const IDM_AUTO_SWITCH: u32 = 1003;
const IDM_SETTINGS: u32 = 1004;
const IDM_FIX: u32 = 1005;
const IDM_ABOUT: u32 = 1006;
const IDM_EXIT: u32 = 1007;
const IDM_AUTOSTART: u32 = 1008;

const SINGLE_INSTANCE_MUTEX: &str = r"Local\MiniThemeSwitch.SingleInstance";
const SHOW_EVENT: &str = r"Local\MiniThemeSwitch.Show";

static TASKBAR_CREATED_MESSAGE: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<Box<App>>> = const { RefCell::new(None) };
}

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> R {
    APP.with(|cell| {
        let mut guard = cell.borrow_mut();
        let app = guard
            .as_mut()
            .expect("MiniThemeSwitch app state is not installed");
        f(app)
    })
}

fn mode_name(current: Option<bool>) -> &'static str {
    match current {
        Some(true) => "浅色",
        Some(false) => "深色",
        None => "未知",
    }
}

struct App {
    hwnd: HWND,
    settings: Settings,
    icons: Option<TrayIcons>,
    tray_added: bool,
    last_tray_text: String,
    last_tray_light: bool,
    manual_active: bool,
    manual_light: bool,
    manual_until: chrono::NaiveDateTime,
    dialog_open: bool,
    exiting: bool,
}

impl App {
    fn new(hwnd: HWND, settings: Settings) -> Self {
        Self {
            hwnd,
            settings,
            icons: None,
            tray_added: false,
            last_tray_text: String::new(),
            last_tray_light: true,
            manual_active: false,
            manual_light: true,
            manual_until: Local::now().naive_local(),
            dialog_open: false,
            exiting: false,
        }
    }

    fn icon(&self, light: bool) -> windows_sys::Win32::UI::WindowsAndMessaging::HICON {
        match &self.icons {
            Some(icons) => {
                if light {
                    icons.sun
                } else {
                    icons.moon
                }
            }
            None => ptr::null_mut(),
        }
    }

    fn tooltip_text(&self) -> (String, bool) {
        let current = theme::read_current();
        let mode = mode_name(current);
        let mut text = if self.settings.paused {
            format!("MiniThemeSwitch - 自动切换已关闭（{mode}）")
        } else {
            format!(
                "MiniThemeSwitch - {} | 浅 {} / 深 {}",
                mode,
                format_hhmm(self.settings.light),
                format_hhmm(self.settings.dark)
            )
        };
        if text.chars().count() > 63 {
            text = text.chars().take(63).collect();
        }
        (text, current.unwrap_or(false))
    }

    fn notify_data(&self, text: &str, light: bool) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = TRAY_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_APP_TRAY_EVENT;
        data.hIcon = self.icon(light);
        copy_wide(&mut data.szTip, text);
        data
    }

    fn add_tray(&mut self) -> bool {
        let data = self.notify_data("MiniThemeSwitch", true);
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
        self.tray_added = ok;
        if !ok {
            logging::write("tray: add failed");
        }
        ok
    }

    fn modify_tray(&mut self, text: &str, light: bool) -> bool {
        let data = self.notify_data(text, light);
        let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) != 0 };
        if !ok {
            // Explorer may have restarted; adding again recovers the icon.
            let readded = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
            self.tray_added = readded;
            if readded {
                logging::write("tray: restored after update failure");
            } else {
                logging::write("tray: update failed");
            }
            return readded;
        }
        true
    }

    fn refresh_tray(&mut self) {
        let (text, light) = self.tooltip_text();
        if text == self.last_tray_text && light == self.last_tray_light {
            return;
        }
        self.last_tray_text = text.clone();
        self.last_tray_light = light;
        self.modify_tray(&text, light);
    }

    fn state_text(&self) -> String {
        let current = theme::read_current();
        let mut text = format!("当前：{}", mode_name(current));
        if !self.settings.paused
            && self.manual_active
            && Local::now().naive_local() < self.manual_until
        {
            text.push_str("（手动切换，到点恢复自动）");
        }
        text
    }

    fn add_menu_item(&self, menu: *mut core::ffi::c_void, flags: u32, id: u32, text: &str) {
        let text_w = wide(text);
        unsafe {
            AppendMenuW(menu, flags, id as usize, text_w.as_ptr());
        }
    }

    fn build_menu(&self) -> *mut core::ffi::c_void {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return menu;
        }

        let summary = self.settings.summary();
        let state = self.state_text();
        let next_switch = self.settings.next_switch_text(Local::now().naive_local());
        self.add_menu_item(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, &summary);
        self.add_menu_item(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, &state);
        self.add_menu_item(menu, MF_STRING | MF_GRAYED | MF_DISABLED, 0, &next_switch);
        unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
        self.add_menu_item(menu, MF_STRING, IDM_LIGHT, "立即切换为浅色");
        self.add_menu_item(menu, MF_STRING, IDM_DARK, "立即切换为深色");
        unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
        let auto_switch_flags = if self.settings.paused {
            MF_STRING
        } else {
            MF_STRING | MF_CHECKED
        };
        let autostart_flags = if self.settings.autostart {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        self.add_menu_item(menu, auto_switch_flags, IDM_AUTO_SWITCH, "开启自动切换");
        self.add_menu_item(menu, autostart_flags, IDM_AUTOSTART, "开机自动启动");
        unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
        self.add_menu_item(menu, MF_STRING, IDM_SETTINGS, "设置时间...");
        self.add_menu_item(menu, MF_STRING, IDM_FIX, "强制刷新");
        unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null()) };
        self.add_menu_item(menu, MF_STRING, IDM_ABOUT, "关于...");
        self.add_menu_item(menu, MF_STRING, IDM_EXIT, "退出");
        menu
    }

    fn tick(&mut self) {
        let now = Local::now().naive_local();
        let want = if self.settings.paused {
            None
        } else if self.manual_active && now < self.manual_until {
            Some(self.manual_light)
        } else {
            self.manual_active = false;
            self.settings.desired(now)
        };

        if let Some(want) = want {
            match theme::read_current() {
                Some(current) if current == want => {}
                _ => {
                    theme::apply(want);
                }
            }
        }
        self.refresh_tray();
        self.schedule_next();
    }

    fn schedule_next(&self) {
        let now = Local::now().naive_local();
        let next = self.settings.next_boundary(now);
        let ms = next
            .signed_duration_since(now)
            .num_milliseconds()
            .clamp(15_000, 3_600_000);
        unsafe {
            SetTimer(self.hwnd, TIMER_TICK, ms as u32, None);
        }
    }

    fn switch_manual(&mut self, light: bool) {
        if theme::apply(light) {
            let now = Local::now().naive_local();
            self.manual_active = true;
            self.manual_light = light;
            self.manual_until = self.settings.next_boundary(now);
        }
        self.refresh_tray();
    }

    fn toggle_auto_switch(&mut self) {
        self.settings.paused = !self.settings.paused;
        self.settings.save();
        self.tick();
    }

    fn toggle_autostart(&mut self) {
        self.settings.autostart = !self.settings.autostart;
        autostart::sync(self.settings.autostart);
        self.settings.save();
    }

    fn start(&mut self, first_run: bool) {
        logging::write("tray: creating icons");
        self.icons = TrayIcons::create();
        if self.icons.is_none() {
            logging::write("tray: icon creation failed");
        }
        logging::write("tray: notify icon visible");
        self.add_tray();
        autostart::sync(self.settings.autostart);
        logging::write(&format!(
            "tray: ready, config={} firstRun={}",
            crate::settings::config_path().display(),
            if first_run { "True" } else { "False" }
        ));
        self.tick();
    }

    fn cleanup(&mut self) {
        unsafe {
            KillTimer(self.hwnd, TIMER_TICK);
            if self.tray_added {
                let mut data: NOTIFYICONDATAW = zeroed();
                data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                data.hWnd = self.hwnd;
                data.uID = TRAY_ID;
                Shell_NotifyIconW(NIM_DELETE, &data);
                self.tray_added = false;
            }
        }
    }
}

fn show_settings_dialog(hwnd: HWND) {
    let current = with_app(|app| {
        if app.dialog_open || app.exiting {
            None
        } else {
            app.dialog_open = true;
            Some(app.settings)
        }
    });
    let Some(current) = current else {
        return;
    };

    let result = dialogs::show_settings(hwnd, current);
    let accepted = result.is_some();
    with_app(|app| {
        app.dialog_open = false;
        if let Some(new_settings) = result {
            app.settings.light = new_settings.light;
            app.settings.dark = new_settings.dark;
            app.settings.autostart = new_settings.autostart;
            app.manual_active = false;
            app.settings.save();
        }
    });

    if accepted {
        let autostart_enabled = with_app(|app| app.settings.autostart);
        autostart::sync(autostart_enabled);
        with_app(|app| app.tick());
    }
}

fn show_about_dialog(hwnd: HWND) {
    let allowed = with_app(|app| {
        if app.dialog_open || app.exiting {
            false
        } else {
            app.dialog_open = true;
            true
        }
    });
    if !allowed {
        return;
    }
    dialogs::show_about(hwnd);
    with_app(|app| app.dialog_open = false);
}

fn exit_app(hwnd: HWND) {
    logging::write("exit requested from tray menu");
    with_app(|app| {
        app.exiting = true;
        app.cleanup();
    });
    unsafe {
        let _ = WTSUnRegisterSessionNotification(hwnd);
        DestroyWindow(hwnd);
    }
}

fn handle_menu_command(hwnd: HWND, id: u32) {
    match id {
        IDM_LIGHT => with_app(|app| app.switch_manual(true)),
        IDM_DARK => with_app(|app| app.switch_manual(false)),
        IDM_AUTO_SWITCH => with_app(|app| app.toggle_auto_switch()),
        IDM_AUTOSTART => with_app(|app| app.toggle_autostart()),
        IDM_SETTINGS => show_settings_dialog(hwnd),
        IDM_FIX => {
            thread::spawn(theme::force_refresh);
        }
        IDM_ABOUT => show_about_dialog(hwnd),
        IDM_EXIT => exit_app(hwnd),
        _ => {}
    }
}

fn show_tray_menu(hwnd: HWND) {
    let menu = with_app(|app| app.build_menu());
    if menu.is_null() {
        return;
    }

    let mut pt: POINT = unsafe { zeroed() };
    let previous_foreground = unsafe { GetForegroundWindow() };
    unsafe {
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
    }
    let command = unsafe {
        TrackPopupMenuEx(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            hwnd,
            ptr::null(),
        )
    };
    unsafe {
        DestroyMenu(menu);
        // This is the classic workaround so the next click dismisses the menu.
        PostMessageW(hwnd, WM_NULL, 0, 0);
        // SetForegroundWindow above is needed for correct menu dismissal;
        // put focus back where it was so the hidden window is not left active.
        if !previous_foreground.is_null() && previous_foreground != hwnd {
            SetForegroundWindow(previous_foreground);
        }
    }
    if command > 0 {
        handle_menu_command(hwnd, command as u32);
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == TASKBAR_CREATED_MESSAGE.load(Ordering::Relaxed) && msg != 0 {
        with_app(|app| {
            app.tray_added = false;
            app.last_tray_text.clear();
            app.add_tray();
            app.refresh_tray();
        });
        return 0;
    }

    match msg {
        WM_APP_TRAY_EVENT => {
            let event = (lparam & 0xFFFF) as u32;
            if event == windows_sys::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP
                || event == windows_sys::Win32::UI::WindowsAndMessaging::WM_CONTEXTMENU
            {
                show_tray_menu(hwnd);
            } else if event == windows_sys::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK {
                show_settings_dialog(hwnd);
            }
            0
        }
        WM_APP_SHOW_EVENT => {
            show_settings_dialog(hwnd);
            0
        }
        WM_APP_TICK_EVENT => {
            with_app(|app| app.tick());
            0
        }
        WM_TIMER if wparam == TIMER_TICK => {
            with_app(|app| app.tick());
            0
        }
        WM_POWERBROADCAST => {
            if wparam as u32 == PBT_APMRESUMEAUTOMATIC || wparam as u32 == PBT_APMRESUMESUSPEND {
                with_app(|app| app.tick());
            }
            1
        }
        WM_WTSSESSION_CHANGE => {
            if wparam as u32 == WTS_SESSION_UNLOCK {
                with_app(|app| app.tick());
            }
            0
        }
        WM_COMMAND => {
            // TPM_RETURNCMD delivers menu commands directly to show_tray_menu,
            // but also accepting WM_COMMAND makes the menu accessible to
            // automation and is the conventional Win32 command path.
            let id = (wparam & 0xFFFF) as u32;
            if id != 0 {
                handle_menu_command(hwnd, id);
            }
            0
        }
        WM_CLOSE => 0,
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Acquire the same named mutex the C# version uses. Returns None when another
/// instance already owns it (after signalling that instance to show settings).
pub fn acquire_single_instance() -> Option<HANDLE> {
    let name = wide(SINGLE_INSTANCE_MUTEX);
    unsafe {
        SetLastError(0);
        let mutex = CreateMutexW(ptr::null(), 1, name.as_ptr());
        if mutex.is_null() {
            logging::write(&format!("create mutex failed: {}", GetLastError()));
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let event_name = wide(SHOW_EVENT);
            let event = OpenEventW(
                windows_sys::Win32::System::Threading::EVENT_MODIFY_STATE,
                0,
                event_name.as_ptr(),
            );
            if !event.is_null() {
                SetEvent(event);
                windows_sys::Win32::Foundation::CloseHandle(event);
            }
            windows_sys::Win32::Foundation::CloseHandle(mutex);
            return None;
        }
        Some(mutex)
    }
}

pub fn create_show_event() -> Option<HANDLE> {
    let name = wide(SHOW_EVENT);
    let event = unsafe { CreateEventW(ptr::null(), 0, 0, name.as_ptr()) };
    if event.is_null() { None } else { Some(event) }
}

/// Runs the tray application until the message loop exits.
pub fn run(settings: Settings, first_run: bool, show_event: HANDLE) -> bool {
    let hinstance = unsafe { GetModuleHandleW(ptr::null()) };
    let class_name = wide("MiniThemeSwitchRustTrayWindow");
    let title = wide("MiniThemeSwitch");

    let mut wc: WNDCLASSEXW = unsafe { zeroed() };
    wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(wnd_proc);
    wc.hInstance = hinstance;
    wc.lpszClassName = class_name.as_ptr();
    let atom = unsafe { RegisterClassExW(&wc) };
    if atom == 0 {
        logging::write("register window class failed");
        return false;
    }

    let hwnd = unsafe {
        CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            ptr::null(),
        )
    };
    if hwnd.is_null() {
        logging::write("create hidden window failed");
        return false;
    }

    let taskbar_msg = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
    TASKBAR_CREATED_MESSAGE.store(taskbar_msg, Ordering::Relaxed);

    APP.with(|cell| {
        *cell.borrow_mut() = Some(Box::new(App::new(hwnd, settings)));
    });

    unsafe {
        WTSRegisterSessionNotification(hwnd, 0);
    }

    let hwnd_usize = hwnd as usize;
    let event_usize = show_event as usize;
    thread::spawn(move || unsafe {
        loop {
            if WaitForSingleObject(event_usize as HANDLE, INFINITE) != 0 {
                break;
            }
            PostMessageW(hwnd_usize as HWND, WM_APP_SHOW_EVENT, 0, 0);
        }
    });

    with_app(|app| app.start(first_run));
    if first_run {
        unsafe {
            PostMessageW(hwnd, WM_APP_SHOW_EVENT, 0, 0);
        }
    }

    loop {
        let mut msg: MSG = unsafe { zeroed() };
        let result = unsafe { GetMessageW(&mut msg, ptr::null_mut(), 0, 0) };
        if result == 0 || result == -1 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    with_app(|app| app.cleanup());
    logging::write("message loop ended");
    APP.with(|cell| {
        let _ = cell.borrow_mut().take();
    });
    true
}
