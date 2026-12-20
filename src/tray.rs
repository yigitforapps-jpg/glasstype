use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP,
};

pub const WM_TRAY_ICON: u32 = WM_APP + 200;

pub const CMD_SHOW_WINDOW: usize = 1001;
pub const CMD_TOGGLE_ENABLED: usize = 1002;
pub const CMD_TOGGLE_STARTUP: usize = 1003;
pub const CMD_EXIT: usize = 1099;

const RUN_KEY_PATH: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "GlassType";

pub struct TrayIcon {
    hwnd: HWND,
    hicon: HICON,
}

impl TrayIcon {
    pub fn create(hwnd: HWND) -> Result<Self, String> {
        let hicon = create_glass_orb_icon()?;
        let mut nid = make_nid(hwnd, hicon);
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        write_wide_buf(
            &mut nid.szTip,
            "GlassType — Liquid Glass Metin Genişletici (Ctrl+Alt+Space)",
        );

        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                let _ = DestroyIcon(hicon);
                return Err("Sistem tepsisi ikonu eklenemedi.".to_string());
            }
        }

        Ok(Self { hwnd, hicon })
    }

    pub fn show_balloon(&self, title: &str, message: &str) {
        let mut nid = make_nid(self.hwnd, self.hicon);
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = NIIF_INFO;
        write_wide_buf(&mut nid.szInfoTitle, title);
        write_wide_buf(&mut nid.szInfo, message);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(&self, engine_enabled: bool) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };

            let _ = append_item(menu, MF_STRING, CMD_SHOW_WINDOW, "GlassType Penceresini Aç  (Ctrl+Alt+Space)");
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let en_flag = if engine_enabled {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = append_item(menu, en_flag, CMD_TOGGLE_ENABLED, "Metin Genişletme Aktif");

            let st_flag = if is_startup_enabled() {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            };
            let _ = append_item(menu, st_flag, CMD_TOGGLE_STARTUP, "Windows ile Başlat");

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = append_item(menu, MF_STRING, CMD_EXIT, "Çıkış");

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        let nid = make_nid(self.hwnd, self.hicon);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            let _ = DestroyIcon(self.hicon);
        }
    }
}

fn make_nid(hwnd: HWND, hicon: HICON) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.hIcon = hicon;
    nid
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn write_wide_buf(dst: &mut [u16], text: &str) {
    dst.fill(0);
    for (i, ch) in text.encode_utf16().take(dst.len().saturating_sub(1)).enumerate() {
        dst[i] = ch;
    }
}

unsafe fn append_item(
    menu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &str,
) -> windows::core::Result<()> {
    let wide = to_wide(text);
    AppendMenuW(menu, flags, id, PCWSTR(wide.as_ptr()))
}

/// Generates a crisp 32x32 Liquid Glass cyan-violet icon with a glowing "T" glyph.
pub fn create_glass_orb_icon() -> Result<HICON, String> {
    const SIZE: i32 = 32;
    unsafe {
        let screen_dc = GetDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIZE,
                biHeight: -SIZE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            bmiColors: [Default::default(); 1],
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_color: HBITMAP =
            CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
                .map_err(|e| format!("İkon DIB hatası: {e}"))?;
        ReleaseDC(None, screen_dc);

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (SIZE * SIZE) as usize);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let idx = (y * SIZE + x) as usize;
                let rx = (x - 15).abs().max(0);
                let ry = (y - 15).abs().max(0);
                let cdx = (rx - 9).max(0) as f32;
                let cdy = (ry - 9).max(0) as f32;
                let cd = (cdx * cdx + cdy * cdy).sqrt();

                if cd > 6.2 {
                    pixels[idx] = 0x00000000;
                    continue;
                }

                // Liquid Glass gradient (#0EA5E9 -> #6366F1 -> #A855F7) + top specular shine
                let t = ((x + y) as f32 / 62.0).clamp(0.0, 1.0);
                let mut r = 14.0 + t * (168.0 - 14.0);
                let mut g = 165.0 + t * (85.0 - 165.0);
                let mut b = 233.0 + t * (247.0 - 233.0);

                // Top specular glass highlight
                if y < 12 {
                    let shine = ((12 - y) as f32 / 12.0) * 0.32;
                    r = r + (255.0 - r) * shine;
                    g = g + (255.0 - g) * shine;
                    b = b + (255.0 - b) * shine;
                }

                // Crisp rim
                let is_rim = cd > 5.0 || x == 1 || y == 1 || x == 30 || y == 30;
                if is_rim {
                    r = (r + 90.0).min(255.0);
                    g = (g + 90.0).min(255.0);
                    b = (b + 90.0).min(255.0);
                }

                // Clean geometric "T" + sparkle dot
                let in_t_bar = (9..=12).contains(&y) && (8..=23).contains(&x);
                let in_t_stem = (12..=24).contains(&y) && (14..=17).contains(&x);
                let in_dot = (21..=23).contains(&y) && (21..=23).contains(&x);
                if in_t_bar || in_t_stem || in_dot {
                    pixels[idx] = 0xFFFFFFFF;
                } else {
                    pixels[idx] = 0xFF000000
                        | ((r as u32) << 16)
                        | ((g as u32) << 8)
                        | (b as u32);
                }
            }
        }

        let mask_bytes = vec![0u8; (SIZE * SIZE / 8) as usize];
        let hbm_mask = CreateBitmap(SIZE, SIZE, 1, 1, Some(mask_bytes.as_ptr() as *const _));

        let ii = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii).map_err(|e| format!("CreateIconIndirect hatası: {e}"))?;
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        Ok(hicon)
    }
}

pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide(RUN_KEY_PATH);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let val_name = to_wide(RUN_VALUE_NAME);
        let exists =
            RegQueryValueExW(hkey, PCWSTR(val_name.as_ptr()), None, None, None, None).is_ok();
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_startup_enabled(enable: bool) -> Result<(), String> {
    unsafe {
        let mut hkey = HKEY::default();
        let subkey = to_wide(RUN_KEY_PATH);
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("Registry açılamadı: {e}"))?;

        let val_name = to_wide(RUN_VALUE_NAME);
        let res = if enable {
            let exe =
                std::env::current_exe().map_err(|e| format!("Exe yolu alınamadı: {e}"))?;
            let quoted = format!("\"{}\"", exe.display());
            let wide_val = to_wide(&quoted);
            let bytes = std::slice::from_raw_parts(
                wide_val.as_ptr() as *const u8,
                wide_val.len() * 2,
            );
            RegSetValueExW(hkey, PCWSTR(val_name.as_ptr()), 0, REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("Başlangıç anahtarı yazılamadı: {e}"))
        } else {
            let _ = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        res
    }
}
