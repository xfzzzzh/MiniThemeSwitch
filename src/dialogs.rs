use std::cell::Cell;
use std::fs;
use std::mem::{size_of, zeroed};
use std::ptr;
use std::slice;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    DTM_GETSYSTEMTIME, DTM_SETFORMATW, DTM_SETSYSTEMTIME, DTN_DATETIMECHANGE, DTS_TIMEFORMAT,
    DTS_UPDOWN, ICC_DATE_CLASSES, INITCOMMONCONTROLSEX, InitCommonControlsEx, NMHDR,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, DLGITEMTEMPLATE, DLGTEMPLATE, DS_CENTER, DS_MODALFRAME,
    DS_SETFONT, DialogBoxIndirectParamW, ES_AUTOHSCROLL, ES_READONLY, GetDlgItem, IDCANCEL, IDOK,
    MB_DEFBUTTON1, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MessageBoxW, SW_SHOWNORMAL,
    SendMessageW, SetWindowTextW, WM_CLOSE, WM_COMMAND, WM_INITDIALOG, WM_NOTIFY, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

use crate::logging;
use crate::settings::{Settings, config_path, folder_path};
use crate::util::wide;

const IDC_LIGHT_PICKER: i32 = 101;
const IDC_DARK_PICKER: i32 = 102;
const IDC_NEXT_SWITCH: i32 = 104;
const IDC_CFG_PATH: i32 = 201;
const IDC_LOG_PATH: i32 = 202;
const IDC_OPEN_FOLDER: i32 = 203;
const IDC_OPEN_LOG: i32 = 204;
const IDC_OPEN_REPO: i32 = 205;

const CLASS_BUTTON: u16 = 0x0080;
const CLASS_STATIC: u16 = 0x0082;
const CLASS_EDIT: u16 = 0x0081;

thread_local! {
    static SETTINGS_DLG: Cell<usize> = const { Cell::new(0) };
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
    append_u16(&mut buf, 7); // Segoe UI 7 pt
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

fn settings_template() -> DialogTemplate {
    let items = vec![
        label(13, 10, 110, 12, "浅色模式开始时间"),
        DialogItem {
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | DTS_UPDOWN | DTS_TIMEFORMAT,
            ex_style: 0,
            x: 131,
            y: 8,
            cx: 51,
            cy: 16,
            id: IDC_LIGHT_PICKER as u16,
            class: DialogClass::Text("SysDateTimePick32"),
            text: "",
        },
        label(13, 27, 110, 12, "深色模式开始时间"),
        DialogItem {
            style: WS_CHILD | WS_VISIBLE | WS_TABSTOP | DTS_UPDOWN | DTS_TIMEFORMAT,
            ex_style: 0,
            x: 131,
            y: 24,
            cx: 51,
            cy: 16,
            id: IDC_DARK_PICKER as u16,
            class: DialogClass::Text("SysDateTimePick32"),
            text: "",
        },
        DialogItem {
            style: WS_CHILD | WS_VISIBLE,
            ex_style: 0,
            x: 13,
            y: 41,
            cx: 185,
            cy: 10,
            id: IDC_NEXT_SWITCH as u16,
            class: DialogClass::Atom(CLASS_STATIC),
            text: "",
        },
        button(66, 58, 72, 16, IDOK, "保存并生效", true),
        button(145, 58, 45, 16, IDCANCEL, "取消", false),
    ];
    build_dialog("MiniThemeSwitch 设置", 205, 84, &items)
}

fn about_template() -> DialogTemplate {
    let items = vec![
        label(14, 6, 250, 16, "MiniThemeSwitch"),
        label(14, 24, 250, 12, concat!("版本 ", env!("CARGO_PKG_VERSION"))),
        label(
            14,
            39,
            350,
            12,
            "Windows 浅色/深色自动切换工具：常驻托盘，按两个时间点切换系统主题。",
        ),
        label(
            14,
            54,
            250,
            12,
            "https://github.com/xfzzzzh/MiniThemeSwitch",
        ),
        button(292, 52, 72, 16, IDC_OPEN_REPO, "打开仓库", false),
        label(14, 72, 58, 12, "配置文件"),
        DialogItem {
            style: WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | ES_READONLY as u32
                | ES_AUTOHSCROLL as u32,
            ex_style: WS_EX_CLIENTEDGE,
            x: 76,
            y: 69,
            cx: 210,
            cy: 14,
            id: IDC_CFG_PATH as u16,
            class: DialogClass::Atom(CLASS_EDIT),
            text: "",
        },
        button(292, 68, 72, 16, IDC_OPEN_FOLDER, "打开文件夹", false),
        label(14, 89, 58, 12, "日志文件"),
        DialogItem {
            style: WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WS_BORDER
                | ES_READONLY as u32
                | ES_AUTOHSCROLL as u32,
            ex_style: WS_EX_CLIENTEDGE,
            x: 76,
            y: 86,
            cx: 210,
            cy: 14,
            id: IDC_LOG_PATH as u16,
            class: DialogClass::Atom(CLASS_EDIT),
            text: "",
        },
        button(292, 85, 72, 16, IDC_OPEN_LOG, "打开日志", false),
        label(
            14,
            104,
            350,
            12,
            "配置和日志都保存在 %APPDATA%\\MiniThemeSwitch 目录下。",
        ),
        button(296, 118, 68, 16, IDOK, "确定", true),
    ];
    build_dialog("关于 MiniThemeSwitch", 380, 140, &items)
}

struct SettingsDlgState {
    light: HWND,
    dark: HWND,
    preview: HWND,
    original: Settings,
    result: Option<Settings>,
}

fn set_picker_time(hwnd: HWND, minutes: u16) {
    let format = wide("HH:mm");
    unsafe {
        SendMessageW(hwnd, DTM_SETFORMATW, 0, format.as_ptr() as isize);
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = zeroed();
        st.wYear = 2000;
        st.wMonth = 1;
        st.wDay = 1;
        st.wHour = minutes / 60;
        st.wMinute = minutes % 60;
        SendMessageW(hwnd, DTM_SETSYSTEMTIME, 0, &st as *const _ as isize);
    }
}

fn picker_minutes(hwnd: HWND) -> Option<u16> {
    let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { zeroed() };
    let result = unsafe { SendMessageW(hwnd, DTM_GETSYSTEMTIME, 0, &mut st as *mut _ as isize) };
    if result == 0 {
        Some(st.wHour * 60 + st.wMinute)
    } else {
        None
    }
}

fn get_settings_state() -> *mut SettingsDlgState {
    SETTINGS_DLG.with(|c| c.get()) as *mut SettingsDlgState
}

fn update_next_switch_preview(state: &SettingsDlgState) {
    let mut preview = state.original;
    preview.light = picker_minutes(state.light).unwrap_or(state.original.light);
    preview.dark = picker_minutes(state.dark).unwrap_or(state.original.dark);
    let text = preview.next_switch_text(Settings::now());
    let text_w = wide(&text);
    unsafe {
        SetWindowTextW(state.preview, text_w.as_ptr());
    }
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
                state.light = GetDlgItem(hwnd, IDC_LIGHT_PICKER);
                state.dark = GetDlgItem(hwnd, IDC_DARK_PICKER);
                state.preview = GetDlgItem(hwnd, IDC_NEXT_SWITCH);
                set_picker_time(state.light, state.original.light);
                set_picker_time(state.dark, state.original.dark);
                update_next_switch_preview(state);
                1
            }
            WM_COMMAND => {
                let id = (wparam & 0xFFFF) as i32;
                if id == IDOK {
                    let state = &mut *get_settings_state();
                    if let (Some(light), Some(dark)) =
                        (picker_minutes(state.light), picker_minutes(state.dark))
                    {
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
            WM_NOTIFY => {
                let header = lparam as *const NMHDR;
                if !header.is_null() && (*header).code == DTN_DATETIMECHANGE {
                    update_next_switch_preview(&*get_settings_state());
                }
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
        light: ptr::null_mut(),
        dark: ptr::null_mut(),
        preview: ptr::null_mut(),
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
