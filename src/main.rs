#![windows_subsystem = "windows"]

mod clipboard;
mod expander;
mod hook;
mod storage;
mod tray;
mod ui;

use crate::hook::{KeyboardHook, WM_EXPANSION_FIRED, WM_TOGGLE_WINDOW};
use crate::storage::load_app_data;
use crate::tray::{
    create_glass_orb_icon, TrayIcon, CMD_EXIT, CMD_SHOW_WINDOW, CMD_TOGGLE_ENABLED,
    CMD_TOGGLE_STARTUP, WM_TRAY_ICON,
};
use crate::ui::GlassUi;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    GetLastError, ERROR_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    GetSystemMetrics, GetWindowLongPtrW, IsWindowVisible, LoadCursorW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW, ShowWindow,
    TranslateMessage, GWLP_USERDATA, IDC_ARROW, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW,
    WM_CHAR, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONUP,
    WM_SIZE, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_POPUP, WS_VISIBLE,
};

const WINDOW_CLASS: &str = "GlassTypeLiquidWindow";
const WINDOW_TITLE: &str = "GlassType";
const MUTEX_NAME: &str = "Local\\GlassTypeSingleInstanceMutex";

struct AppState {
    ui: GlassUi,
    tray: TrayIcon,
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();

        // Single-instance guard: if already running, reveal the existing GlassType window!
        let mutex_name = to_wide(MUTEX_NAME);
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let cls = to_wide(WINDOW_CLASS);
            if let Ok(existing) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
                let _ = SendMessageW(existing, WM_TOGGLE_WINDOW, WPARAM(1), LPARAM(0));
            }
            if com_ok {
                CoUninitialize();
            }
            return;
        }

        let Ok(hmod) = GetModuleHandleW(None) else {
            return;
        };
        let hinst: HINSTANCE = hmod.into();
        let class_name = to_wide(WINDOW_CLASS);
        let title_name = to_wide(WINDOW_TITLE);

        let wc = WNDCLASSW {
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinst,
            hIcon: create_glass_orb_icon().unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);
        let win_w = 960;
        let win_h = 640;
        let pos_x = ((screen_w - win_w) / 2).max(20);
        let pos_y = ((screen_h - win_h) / 2).max(20);

        let Ok(hwnd) = CreateWindowExW(
            WS_EX_LAYERED,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title_name.as_ptr()),
            WS_POPUP | WS_VISIBLE,
            pos_x,
            pos_y,
            win_w,
            win_h,
            None,
            None,
            hinst,
            None,
        ) else {
            return;
        };

        let dpi = GetDpiForWindow(hwnd).max(96);
        let data = load_app_data();
        let Ok(ui) = GlassUi::new(hwnd, data, dpi) else {
            let _ = DestroyWindow(hwnd);
            return;
        };

        let Ok(tray) = TrayIcon::create(hwnd) else {
            let _ = DestroyWindow(hwnd);
            return;
        };
        tray.show_balloon(
            "GlassType Hazır",
            "Kısayollar aktif! Herhangi bir uygulamada ;tarih, ;mail veya kendi kısayollarınızı yazın.\nCtrl+Alt+Space: Pencereyi Göster/Gizle",
        );

        let _hook = match KeyboardHook::install(hwnd) {
            Ok(h) => h,
            Err(_) => {
                let _ = DestroyWindow(hwnd);
                return;
            }
        };

        let mut app = Box::new(AppState { ui, tray });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *app as *mut AppState) as isize);

        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        app.ui.invalidate();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if com_ok {
            CoUninitialize();
        }
    }
}

unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = &mut *ptr;

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            app.ui.render();
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            app.ui.resize(w, h);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xFFFF) as u32;
            app.ui.set_dpi(new_dpi);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            app.ui.on_mouse_move(x, y);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            app.ui.on_lbutton_down(x, y);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
            app.ui.on_mouse_wheel(delta);
            LRESULT(0)
        }
        WM_KEYDOWN => {
            app.ui.on_key_down(VIRTUAL_KEY(wparam.0 as u16));
            LRESULT(0)
        }
        WM_CHAR => {
            app.ui.on_char(wparam.0 as u16);
            LRESULT(0)
        }
        WM_TIMER => {
            app.ui.on_timer(wparam.0);
            LRESULT(0)
        }
        WM_EXPANSION_FIRED => {
            app.ui.on_expansion_fired(wparam.0 as u64, lparam.0.max(0) as u64);
            LRESULT(0)
        }
        WM_TOGGLE_WINDOW => {
            let force_show = wparam.0 == 1;
            if force_show || !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                app.ui.invalidate();
            } else {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            LRESULT(0)
        }
        WM_TRAY_ICON => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP {
                app.tray.show_context_menu(app.ui.data.enabled);
            } else if event == WM_LBUTTONDBLCLK {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = SetForegroundWindow(hwnd);
                app.ui.invalidate();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            match cmd {
                CMD_SHOW_WINDOW => {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = SetForegroundWindow(hwnd);
                    app.ui.invalidate();
                }
                CMD_TOGGLE_ENABLED => app.ui.toggle_global_enabled(),
                CMD_TOGGLE_STARTUP => app.ui.toggle_startup(),
                CMD_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
