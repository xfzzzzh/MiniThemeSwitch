use std::cell::Cell;
use std::fs;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DC_BRUSH, FillRect, GetStockObject, HDC, InvalidateRect, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME,
    RDW_INVALIDATE, RDW_UPDATENOW, RedrawWindow, SetBkColor, SetDCBrushColor, SetTextColor,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    ICC_DATE_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, SetWindowTheme,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBS_DROPDOWNLIST,
    DLGITEMTEMPLATE, DLGTEMPLATE, DS_CENTER, DS_MODALFRAME, DS_SETFONT, DialogBoxIndirectParamW,
    ES_AUTOHSCROLL, ES_READONLY, EnumChildWindows, GetClassNameW, GetClientRect, GetDlgItem,
    IDCANCEL, IDOK, MB_DEFBUTTON1, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MessageBoxW,
    PostMessageW, SW_SHOWNORMAL, SendMessageW, SetWindowTextW, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORBTN, WM_CTLCOLORDLG, WM_CTLCOLORLISTBOX, WM_CTLCOLORSTATIC, WM_ERASEBKGND,
    WM_INITDIALOG, WM_THEMECHANGED, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_POPUP,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use crate::logging;
use crate::settings::{Settings, config_path, folder_path};
use crate::util::wide;

const IDC_LIGHT_HOUR: i32 = 101;
const IDC_LIGHT_MINUTE: i32 = 102;
const IDC_DARK_HOUR: i32 = 103;
const IDC_DARK_MINUTE: i32 = 104;
const IDC_CFG_PATH: i32 = 201;
const IDC_LOG_PATH: i32 = 202;
const IDC_OPEN_FOLDER: i32 = 203;
const IDC_OPEN_LOG: i32 = 204;
const IDC_OPEN_REPO: i32 = 205;

const CLASS_BUTTON: u16 = 0x0080;
const CLASS_STATIC: u16 = 0x0082;
const CLASS_EDIT: u16 = 0x0081;

const DARK_BG: u32 = 0x00202020;
const DARK_TEXT: u32 = 0x00E6E6E6;
const WM_APP_UNCLOAK: u32 = WM_APP + 50;

thread_local! {
    static SETTINGS_DLG: Cell<usize> = const { Cell::new(0) };
    static APPLYING_DIALOG_THEME: Cell<bool> = const { Cell::new(false) };
}

enum DialogClass<'a> {
    Atom(u16),
    Text(&'a str),
}

struct DialogItem<'a> {
    style: u32,
    ex_style: u32,
    x: i16,
    y: i16,
    cx: i16,
    cy: i16,
    id: u16,
    class: DialogClass<'a>,
    text: &'a str,
}

fn append_struct<T>(buf: &mut Vec<u8>, value: &T) {
    let bytes = unsafe { slice::from_raw_parts(value as *const T as *const u8, size_of::<T>()) };
    buf.extend_from_slice(bytes);
}

fn append_u16(buf: &mut Vec<u8>, value: u16) {
    buf.extend_from_slice(&value.to_le_bytes());
}

fn append_wide(buf: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16() {
        append_u16(buf, unit);
    }
    append_u16(buf, 0);
}

/// Ensure the template starts at a DWORD-aligned address for the dialog manager.
#[repr(align(8))]
struct DialogTemplate(Vec<u8>);

impl DialogTemplate {
    fn as_ptr(&self) -> *const DLGTEMPLATE {
        self.0.as_ptr() as *const DLGTEMPLATE
    }
}

fn build_dialog(title: &str, width: i16, height: i16, items: &[DialogItem]) -> DialogTemplate {
    let style = WS_POPUP
        | WS_CAPTION
        | WS_SYSMENU
        | DS_MODALFRAME as u32
        | DS_CENTER as u32
        | DS_SETFONT as u32;
    let mut buf = Vec::with_capacity(2048);
    let header = DLGTEMPLATE {
        style,
        dwExtendedStyle: 0,
        cdit: items.len() as u16,
        x: 0,
        y: 0,
        cx: width,
        cy: height,
    };
    append_struct(&mut buf, &header);
    append_u16(&mut buf, 0); // no menu
    append_u16(&mut buf, 0); // default dialog class
    append_wide(&mut buf, title);
    append_u16(&mut buf, 9); // Segoe UI 9 pt (Windows standard UI font)
    append_wide(&mut buf, "Segoe UI");

    for item in items {
        while buf.len() % 4 != 0 {
            buf.push(0);
        }
        let template = DLGITEMTEMPLATE {
            style: item.style,
            dwExtendedStyle: item.ex_style,
            x: item.x,
            y: item.y,
            cx: item.cx,
            cy: item.cy,
            id: item.id,
        };
        append_struct(&mut buf, &template);
        match item.class {
            DialogClass::Atom(atom) => {
                append_u16(&mut buf, 0xFFFF);
                append_u16(&mut buf, atom);
            }
            DialogClass::Text(text) => append_wide(&mut buf, text),
        }
        append_wide(&mut buf, item.text);
        append_u16(&mut buf, 0); // no extra creation data
    }
    DialogTemplate(buf)
}

fn label(x: i16, y: i16, cx: i16, cy: i16, text: &str) -> DialogItem<'_> {
    DialogItem {
        style: WS_CHILD | WS_VISIBLE,
        ex_style: 0,
        x,
        y,
        cx,
        cy,
        id: 0xFFFF,
        class: DialogClass::Atom(CLASS_STATIC),
        text,
    }
}

fn button(x: i16, y: i16, cx: i16, cy: i16, id: i32, text: &str, default: bool) -> DialogItem<'_> {
    let button_style = if default {
        BS_DEFPUSHBUTTON as u32
    } else {
        BS_PUSHBUTTON as u32
    };
    DialogItem {
        style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | button_style,
        ex_style: 0,
        x,
        y,
        cx,
        cy,
        id: id as u16,
        class: DialogClass::Atom(CLASS_BUTTON),
        text,
    }
}

fn time_combo(x: i16, y: i16, id: i32) -> DialogItem<'static> {
    DialogItem {
        style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        ex_style: 0,
        x,
        y,
        cx: 30,
        cy: 80,
        id: id as u16,
        class: DialogClass::Text("ComboBox"),
        text: "",
    }
}

fn settings_template() -> DialogTemplate {
    let items = vec![
        label(10, 8, 86, 9, "浅色模式开始时间"),
        time_combo(102, 6, IDC_LIGHT_HOUR),
        label(132, 8, 4, 9, ":"),
        time_combo(136, 6, IDC_LIGHT_MINUTE),
        label(10, 21, 86, 9, "深色模式开始时间"),
        time_combo(102, 19, IDC_DARK_HOUR),
        label(132, 21, 4, 9, ":"),
        time_combo(136, 19, IDC_DARK_MINUTE),
        button(51, 35, 56, 12, IDOK, "保存并生效", true),
        button(113, 35, 35, 12, IDCANCEL, "取消", false),
    ];
    build_dialog("MiniThemeSwitch 设置", 180, 56, &items)
}

fn about_template() -> DialogTemplate {
    let items = vec![
        label(11, 5, 194, 12, "MiniThemeSwitch"),
        label(11, 19, 194, 9, concat!("版本 ", env!("CARGO_PKG_VERSION"))),
        label(
            11,
            30,
            272,
            9,
            "Windows 浅色/深色自动切换工具：常驻托盘，按两个时间点切换系统主题。",
        ),
        label(11, 42, 194, 9, "https://github.com/xfzzzzh/MiniThemeSwitch"),
        button(294, 40, 56, 12, IDC_OPEN_REPO, "打开仓库", false),
        label(11, 56, 45, 9, "配置文件"),
        DialogItem {
            style: WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | ES_READONLY as u32
                | ES_AUTOHSCROLL as u32,
            ex_style: WS_EX_CLIENTEDGE,
            x: 59,
            y: 54,
            cx: 230,
            cy: 11,
            id: IDC_CFG_PATH as u16,
            class: DialogClass::Atom(CLASS_EDIT),
            text: "",
        },
        button(294, 53, 56, 12, IDC_OPEN_FOLDER, "打开文件夹", false),
        label(11, 69, 45, 9, "日志文件"),
        DialogItem {
            style: WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | ES_READONLY as u32
                | ES_AUTOHSCROLL as u32,
            ex_style: WS_EX_CLIENTEDGE,
            x: 59,
            y: 67,
            cx: 230,
            cy: 11,
            id: IDC_LOG_PATH as u16,
            class: DialogClass::Atom(CLASS_EDIT),
            text: "",
        },
        button(294, 66, 56, 12, IDC_OPEN_LOG, "打开日志", false),
        label(
            11,
            81,
            272,
            9,
            "配置和日志都保存在 %APPDATA%\\MiniThemeSwitch 目录下。",
        ),
        button(297, 92, 53, 12, IDOK, "确定", true),
    ];
    build_dialog("关于 MiniThemeSwitch", 363, 109, &items)
}

struct SettingsDlgState {
    light_hour: HWND,
    light_minute: HWND,
    dark_hour: HWND,
    dark_minute: HWND,
    original: Settings,
    result: Option<Settings>,
}

fn fill_time_combo(hwnd: HWND, count: u16, selected: u16) {
    for value in 0..count {
        let text = wide(&format!("{value:02}"));
        unsafe {
            SendMessageW(hwnd, CB_ADDSTRING, 0, text.as_ptr() as isize);
        }
    }
    unsafe {
        SendMessageW(hwnd, CB_SETCURSEL, selected as WPARAM, 0);
    }
}

fn combo_value(hwnd: HWND) -> Option<u16> {
    let index = unsafe { SendMessageW(hwnd, CB_GETCURSEL, 0, 0) };
    (index >= 0).then_some(index as u16)
}

fn read_time(hour: HWND, minute: HWND) -> Option<u16> {
    Some(combo_value(hour)? * 60 + combo_value(minute)?)
}

fn get_settings_state() -> *mut SettingsDlgState {
    SETTINGS_DLG.with(|c| c.get()) as *mut SettingsDlgState
}

fn is_dark_theme() -> bool {
    crate::theme::read_current() == Some(false)
}

unsafe extern "system" fn style_dialog_child(hwnd: HWND, lparam: LPARAM) -> i32 {
    let dark = lparam != 0;
    crate::darkmode::allow_window(hwnd, dark);
    let mut class = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) };
    if len > 0 {
        let name = String::from_utf16_lossy(&class[..len as usize]);
        let theme = match (name.as_str(), dark) {
            ("Button", true) => Some("DarkMode_Explorer"),
            ("Button", false) => Some("Explorer"),
            ("Edit" | "ComboBox", true) => Some("DarkMode_CFD"),
            ("Edit" | "ComboBox", false) => Some("CFD"),
            _ => None,
        };
        if let Some(theme) = theme {
            let theme = wide(theme);
            unsafe {
                SetWindowTheme(hwnd, theme.as_ptr(), ptr::null());
                SendMessageW(hwnd, WM_THEMECHANGED, 0, 0);
            }
        }
    }
    1
}

fn apply_dialog_theme(hwnd: HWND) {
    if APPLYING_DIALOG_THEME.with(|c| c.replace(true)) {
        return;
    }
    let dark = is_dark_theme();
    crate::darkmode::set_dark_titlebar(hwnd, dark);
    crate::darkmode::allow_window(hwnd, dark);
    let theme = wide("DarkMode_Explorer");
    let theme_light = wide("Explorer");
    unsafe {
        SetWindowTheme(
            hwnd,
            if dark {
                theme.as_ptr()
            } else {
                theme_light.as_ptr()
            },
            ptr::null(),
        );
        EnumChildWindows(hwnd, Some(style_dialog_child), if dark { 1 } else { 0 });
        InvalidateRect(hwnd, ptr::null(), 1);
    }
    APPLYING_DIALOG_THEME.with(|c| c.set(false));
}

fn dialog_control_color(msg: u32, wparam: WPARAM) -> LRESULT {
    if !is_dark_theme() {
        return 0;
    }
    let hdc = wparam as HDC;
    unsafe {
        SetBkColor(hdc, DARK_BG);
        SetDCBrushColor(hdc, DARK_BG);
        if msg != WM_CTLCOLORDLG {
            SetTextColor(hdc, DARK_TEXT);
        }
        GetStockObject(DC_BRUSH) as LRESULT
    }
}

fn dialog_erase_background(hwnd: HWND, wparam: WPARAM) -> LRESULT {
    if !is_dark_theme() {
        return 0;
    }
    let hdc = wparam as HDC;
    unsafe {
        let mut rect: windows_sys::Win32::Foundation::RECT = zeroed();
        GetClientRect(hwnd, &mut rect);
        SetDCBrushColor(hdc, DARK_BG);
        FillRect(hdc, &rect, GetStockObject(DC_BRUSH));
    }
    1
}

fn cloak_until_painted(hwnd: HWND) {
    if is_dark_theme() {
        crate::darkmode::set_cloaked(hwnd, true);
        unsafe {
            PostMessageW(hwnd, WM_APP_UNCLOAK, 0, 0);
        }
    }
}

fn uncloak_dialog(hwnd: HWND) {
    unsafe {
        RedrawWindow(
            hwnd,
            ptr::null(),
            ptr::null_mut(),
            RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_FRAME | RDW_UPDATENOW | RDW_ERASE,
        );
    }
    crate::darkmode::set_cloaked(hwnd, false);
}

unsafe extern "system" fn settings_dlg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                SETTINGS_DLG.with(|c| c.set(lparam as usize));
                let state = &mut *get_settings_state();
                let original = state.original;
                state.light_hour = GetDlgItem(hwnd, IDC_LIGHT_HOUR);
                state.light_minute = GetDlgItem(hwnd, IDC_LIGHT_MINUTE);
                state.dark_hour = GetDlgItem(hwnd, IDC_DARK_HOUR);
                state.dark_minute = GetDlgItem(hwnd, IDC_DARK_MINUTE);
                fill_time_combo(state.light_hour, 24, original.light / 60);
                fill_time_combo(state.light_minute, 60, original.light % 60);
                fill_time_combo(state.dark_hour, 24, original.dark / 60);
                fill_time_combo(state.dark_minute, 60, original.dark % 60);
                apply_dialog_theme(hwnd);
                cloak_until_painted(hwnd);
                1
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as i32;
                if id == IDOK {
                    let state = &mut *get_settings_state();
                    if let (Some(light), Some(dark)) = (
                        read_time(state.light_hour, state.light_minute),
                        read_time(state.dark_hour, state.dark_minute),
                    ) {
                        state.result = Some(Settings {
                            light,
                            dark,
                            autostart: state.original.autostart,
                            paused: state.original.paused,
                        });
                        windows_sys::Win32::UI::WindowsAndMessaging::EndDialog(hwnd, 1);
                    }
                    1
                } else if id == IDCANCEL {
                    windows_sys::Win32::UI::WindowsAndMessaging::EndDialog(hwnd, 0);
                    1
                } else {
                    0
                }
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
                dialog_control_color(msg, wparam)
            }
            WM_THEMECHANGED => {
                apply_dialog_theme(hwnd);
                0
            }
            WM_ERASEBKGND => dialog_erase_background(hwnd, wparam),
            WM_APP_UNCLOAK => {
                uncloak_dialog(hwnd);
                0
            }
            WM_CLOSE => {
                windows_sys::Win32::UI::WindowsAndMessaging::EndDialog(hwnd, 0);
                1
            }
            _ => 0,
        }
    }
}

pub fn init_common_controls() {
    let icc = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_DATE_CLASSES,
    };
    unsafe {
        InitCommonControlsEx(&icc);
    }
}

pub fn show_settings(parent: HWND, current: Settings) -> Option<Settings> {
    let template = settings_template();
    let mut state = Box::new(SettingsDlgState {
        light_hour: ptr::null_mut(),
        light_minute: ptr::null_mut(),
        dark_hour: ptr::null_mut(),
        dark_minute: ptr::null_mut(),
        original: current,
        result: None,
    });
    let state_ptr = &mut *state as *mut SettingsDlgState as isize;
    SETTINGS_DLG.with(|c| c.set(state_ptr as usize));

    let result = unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(ptr::null()),
            template.as_ptr(),
            parent,
            Some(settings_dlg_proc),
            state_ptr,
        )
    };
    SETTINGS_DLG.with(|c| c.set(0));

    if result != 0 { state.result } else { None }
}

fn open_target(op: &str, target: &str) -> bool {
    let op_w = wide(op);
    let target_w = wide(target);
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            op_w.as_ptr(),
            target_w.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    (result as isize) > 32
}

fn show_warning(parent: HWND, text: &str) {
    let text_w = wide(text);
    let caption_w = wide("MiniThemeSwitch");
    unsafe {
        MessageBoxW(
            parent,
            text_w.as_ptr(),
            caption_w.as_ptr(),
            MB_OK | MB_ICONWARNING | MB_DEFBUTTON1,
        );
    }
}

fn show_info(parent: HWND, text: &str) {
    let text_w = wide(text);
    let caption_w = wide("MiniThemeSwitch");
    unsafe {
        MessageBoxW(
            parent,
            text_w.as_ptr(),
            caption_w.as_ptr(),
            MB_OK | MB_ICONINFORMATION | MB_DEFBUTTON1,
        );
    }
}

fn open_config_folder(parent: HWND) {
    let folder = folder_path();
    let _ = fs::create_dir_all(&folder);
    if !open_target("open", &folder.to_string_lossy()) {
        show_warning(parent, &format!("打开配置目录失败：\n{}", folder.display()));
        logging::write(&format!("open folder failed: {}", folder.display()));
    }
}

fn open_log(parent: HWND) {
    let path = logging::log_path();
    if !path.exists() {
        show_info(
            parent,
            &format!(
                "日志文件还没有生成：\n{}\n\n程序运行一次后会自动创建。",
                path.display()
            ),
        );
        return;
    }
    if !open_target("open", &path.to_string_lossy()) {
        show_warning(parent, &format!("打开日志文件失败：\n{}", path.display()));
        logging::write(&format!("open log failed: {}", path.display()));
    }
}

fn open_repo(parent: HWND) {
    if !open_target("open", "https://github.com/xfzzzzh/MiniThemeSwitch") {
        show_warning(
            parent,
            "打开仓库地址失败：\nhttps://github.com/xfzzzzh/MiniThemeSwitch",
        );
        logging::write("open url failed: https://github.com/xfzzzzh/MiniThemeSwitch");
    }
}

fn set_dialog_text(hwnd: HWND, id: i32, text: &str) {
    let w = wide(text);
    unsafe {
        SetWindowTextW(GetDlgItem(hwnd, id), w.as_ptr());
    }
}

unsafe extern "system" fn about_dlg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    _lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                let cfg = config_path();
                let log = logging::log_path();
                set_dialog_text(hwnd, IDC_CFG_PATH, &cfg.to_string_lossy());
                set_dialog_text(hwnd, IDC_LOG_PATH, &log.to_string_lossy());
                apply_dialog_theme(hwnd);
                cloak_until_painted(hwnd);
                1
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as i32;
                match id {
                    IDOK | IDCANCEL => {
                        windows_sys::Win32::UI::WindowsAndMessaging::EndDialog(hwnd, 1);
                        1
                    }
                    IDC_OPEN_FOLDER => {
                        open_config_folder(hwnd);
                        1
                    }
                    IDC_OPEN_LOG => {
                        open_log(hwnd);
                        1
                    }
                    IDC_OPEN_REPO => {
                        open_repo(hwnd);
                        1
                    }
                    _ => 0,
                }
            }
            WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX => {
                dialog_control_color(msg, wparam)
            }
            WM_THEMECHANGED => {
                apply_dialog_theme(hwnd);
                0
            }
            WM_ERASEBKGND => dialog_erase_background(hwnd, wparam),
            WM_APP_UNCLOAK => {
                uncloak_dialog(hwnd);
                0
            }
            WM_CLOSE => {
                windows_sys::Win32::UI::WindowsAndMessaging::EndDialog(hwnd, 1);
                1
            }
            _ => 0,
        }
    }
}

pub fn show_about(parent: HWND) {
    let template = about_template();
    unsafe {
        DialogBoxIndirectParamW(
            GetModuleHandleW(ptr::null()),
            template.as_ptr(),
            parent,
            Some(about_dlg_proc),
            0,
        );
    }
}
