use crate::clipboard::{read_text_from_clipboard, write_text_to_clipboard};
use crate::expander::expand_template;
use crate::hook::{set_engine_enabled, sync_snippets};
use crate::storage::{save_app_data, AppData, Snippet, CATEGORIES};
use crate::tray::{is_startup_enabled, set_startup_enabled};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1RadialGradientBrush,
    ID2D1SolidColorBrush, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_HIT_TEST_METRICS, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, VIRTUAL_KEY, VK_A, VK_BACK, VK_C, VK_CONTROL, VK_DELETE, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_S, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, SendMessageW, SetTimer, ShowWindow, UpdateLayeredWindow, HTCAPTION, SW_HIDE,
    ULW_ALPHA, WM_NCLBUTTONDOWN,
};

pub const CARET_TIMER_ID: usize = 10;
pub const TOAST_TIMER_ID: usize = 11;

const HEADER_H: f32 = 62.0;
const FOOTER_H: f32 = 44.0;
const SIDEBAR_W: f32 = 310.0;

const VAR_CHIPS: [(&str, &str); 6] = [
    ("{date}", "Tarih"),
    ("{time}", "Saat"),
    ("{datetime}", "Tarih+Saat"),
    ("{weekday}", "Gün"),
    ("{clip}", "Pano"),
    ("{cursor}", "İmleç"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FocusField {
    None,
    Search,
    Trigger,
    Content,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HitAction {
    DragTitleBar,
    MinimizeToTray,
    CloseToTray,
    ToggleGlobalEnabled,
    ToggleStartup,
    CycleGlassOpacity,
    FocusField(FocusField),
    FilterCategory(usize), // 0 = Tümü, 1..=4 = CATEGORIES[i-1]
    SelectSnippet(u64),
    AddNewSnippet,
    SetSnippetCategory(usize),
    InsertVar(usize),
    ToggleSnippetEnabled,
    CopyExpanded,
    SaveSnippet,
    DeleteSnippet,
}

#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn right(&self) -> f32 {
        self.x + self.w
    }
    fn bottom(&self) -> f32 {
        self.y + self.h
    }
    fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }
    fn to_d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
    fn to_rounded(&self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.to_d2d(),
            radiusX: r,
            radiusY: r,
        }
    }
}

struct HitZone {
    rect: RectF,
    action: HitAction,
}

struct TextInputState {
    text: String,
    caret: usize, // char index (0..=chars().count())
    select_all: bool,
}

impl TextInputState {
    fn new(initial: &str) -> Self {
        let len = initial.chars().count();
        Self {
            text: initial.to_string(),
            caret: len,
            select_all: false,
        }
    }

    fn set_text(&mut self, s: &str) {
        self.text = s.to_string();
        self.caret = self.text.chars().count();
        self.select_all = false;
    }

    fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(self.text.len())
    }

    fn insert_str(&mut self, s: &str) {
        if self.select_all {
            self.text.clear();
            self.caret = 0;
            self.select_all = false;
        }
        let bidx = self.byte_index(self.caret);
        self.text.insert_str(bidx, s);
        self.caret += s.chars().count();
    }

    fn backspace(&mut self) {
        if self.select_all {
            self.text.clear();
            self.caret = 0;
            self.select_all = false;
            return;
        }
        if self.caret > 0 {
            let end = self.byte_index(self.caret);
            let start = self.byte_index(self.caret - 1);
            self.text.replace_range(start..end, "");
            self.caret -= 1;
        }
    }

    fn delete_forward(&mut self) {
        if self.select_all {
            self.text.clear();
            self.caret = 0;
            self.select_all = false;
            return;
        }
        if self.caret < self.char_len() {
            let start = self.byte_index(self.caret);
            let end = self.byte_index(self.caret + 1);
            self.text.replace_range(start..end, "");
        }
    }

    fn move_left(&mut self) {
        self.select_all = false;
        if self.caret > 0 {
            self.caret -= 1;
        }
    }

    fn move_right(&mut self) {
        self.select_all = false;
        if self.caret < self.char_len() {
            self.caret += 1;
        }
    }

    fn move_home(&mut self) {
        self.select_all = false;
        self.caret = 0;
    }

    fn move_end(&mut self) {
        self.select_all = false;
        self.caret = self.char_len();
    }
}

pub struct GlassUi {
    hwnd: HWND,
    dwrite: IDWriteFactory,
    rt: ID2D1DCRenderTarget,
    mem_dc: HDC,
    dib_bm: HBITMAP,
    dib_w: i32,
    dib_h: i32,
    glass_level: u8, // 0 = Liquid Glass (default), 1 = Ultra Şeffaf, 2 = Buzlu Koyu

    fmt_title: IDWriteTextFormat,
    fmt_subtitle: IDWriteTextFormat,
    fmt_body: IDWriteTextFormat,
    fmt_body_bold: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    fmt_small_center: IDWriteTextFormat,
    fmt_mono: IDWriteTextFormat,
    fmt_mono_bold: IDWriteTextFormat,

    pub data: AppData,
    selected_id: Option<u64>,
    filter_cat: usize, // 0 = Tümü, 1..=4 = CATEGORIES[i-1]
    scroll_y: f32,
    max_scroll: f32,

    focus: FocusField,
    search: TextInputState,
    edit_trigger: TextInputState,
    edit_content: TextInputState,
    edit_category: String,
    edit_enabled: bool,
    dirty: bool,

    caret_visible: bool,
    mouse_x: f32,
    mouse_y: f32,
    startup_enabled: bool,
    toast: Option<String>,

    hit_zones: Vec<HitZone>,
    list_bounds: RectF,
    search_text_rect: RectF,
    trigger_text_rect: RectF,
    content_text_rect: RectF,
    dpi_scale: f32,
}

impl GlassUi {
    pub fn new(hwnd: HWND, data: AppData, dpi: u32) -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("Direct2D başlatılamadı: {e}"))?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DirectWrite başlatılamadı: {e}"))?;

            let fmt_title = make_format(&dwrite, "Segoe UI", 18.0, DWRITE_FONT_WEIGHT_BOLD, false, false)?;
            let fmt_subtitle = make_format(&dwrite, "Segoe UI", 11.5, DWRITE_FONT_WEIGHT_NORMAL, false, false)?;
            let fmt_body = make_format(&dwrite, "Segoe UI", 13.0, DWRITE_FONT_WEIGHT_NORMAL, false, true)?;
            let fmt_body_bold = make_format(&dwrite, "Segoe UI", 13.0, DWRITE_FONT_WEIGHT_SEMI_BOLD, false, false)?;
            let fmt_small = make_format(&dwrite, "Segoe UI", 11.5, DWRITE_FONT_WEIGHT_MEDIUM, false, false)?;
            let fmt_small_center = make_format(&dwrite, "Segoe UI", 11.5, DWRITE_FONT_WEIGHT_SEMI_BOLD, true, false)?;
            let fmt_mono = make_format(&dwrite, "Consolas", 13.0, DWRITE_FONT_WEIGHT_NORMAL, false, true)?;
            let fmt_mono_bold = make_format(&dwrite, "Consolas", 13.0, DWRITE_FONT_WEIGHT_BOLD, false, false)?;

            let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi as f32,
                dpiY: dpi as f32,
                usage: Default::default(),
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt: ID2D1DCRenderTarget = d2d_factory
                .CreateDCRenderTarget(&rt_props)
                .map_err(|e| format!("DCRenderTarget oluşturulamadı: {e}"))?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            let selected_id = data.snippets.first().map(|s| s.id);
            let mut ui = Self {
                hwnd,
                dwrite,
                rt,
                mem_dc: HDC::default(),
                dib_bm: HBITMAP::default(),
                dib_w: 0,
                dib_h: 0,
                glass_level: 0, // Default: Balanced Liquid Glass
                fmt_title,
                fmt_subtitle,
                fmt_body,
                fmt_body_bold,
                fmt_small,
                fmt_small_center,
                fmt_mono,
                fmt_mono_bold,
                data,
                selected_id,
                filter_cat: 0,
                scroll_y: 0.0,
                max_scroll: 0.0,
                focus: FocusField::None,
                search: TextInputState::new(""),
                edit_trigger: TextInputState::new(""),
                edit_content: TextInputState::new(""),
                edit_category: "Genel".to_string(),
                edit_enabled: true,
                dirty: false,
                caret_visible: true,
                mouse_x: -100.0,
                mouse_y: -100.0,
                startup_enabled: is_startup_enabled(),
                toast: None,
                hit_zones: Vec::new(),
                list_bounds: RectF::new(0.0, 0.0, 0.0, 0.0),
                search_text_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
                trigger_text_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
                content_text_rect: RectF::new(0.0, 0.0, 0.0, 0.0),
                dpi_scale: (dpi as f32 / 96.0).max(1.0),
            };

            ui.load_selected_into_editor();
            sync_snippets(&ui.data.snippets, ui.data.enabled);
            let _ = SetTimer(hwnd, CARET_TIMER_ID, 530, None);
            Ok(ui)
        }
    }

    pub fn set_dpi(&mut self, dpi: u32) {
        self.dpi_scale = (dpi as f32 / 96.0).max(1.0);
        unsafe {
            self.rt.SetDpi(dpi as f32, dpi as f32);
        }
        self.invalidate();
    }

    fn ensure_backbuffer(&mut self, w: i32, h: i32) -> bool {
        if w <= 0 || h <= 0 {
            return false;
        }
        if !self.mem_dc.is_invalid() && self.dib_w == w && self.dib_h == h {
            return true;
        }
        unsafe {
            if !self.dib_bm.is_invalid() {
                let _ = DeleteObject(self.dib_bm);
                self.dib_bm = HBITMAP::default();
            }
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
                self.mem_dc = HDC::default();
            }

            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(screen_dc);
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                bmiColors: [Default::default(); 1],
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let Ok(dib_bm) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(mem_dc);
                ReleaseDC(None, screen_dc);
                return false;
            };
            ReleaseDC(None, screen_dc);
            SelectObject(mem_dc, dib_bm);
            self.mem_dc = mem_dc;
            self.dib_bm = dib_bm;
            self.dib_w = w;
            self.dib_h = h;
            true
        }
    }

    pub fn resize(&mut self, _phys_w: u32, _phys_h: u32) {
        self.invalidate();
    }

    pub fn invalidate(&mut self) {
        self.render();
    }

    pub fn show_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some(msg.into());
        unsafe {
            let _ = SetTimer(self.hwnd, TOAST_TIMER_ID, 2200, None);
        }
        self.invalidate();
    }

    pub fn on_timer(&mut self, id: usize) {
        if id == CARET_TIMER_ID {
            if self.focus != FocusField::None {
                self.caret_visible = !self.caret_visible;
                self.invalidate();
            }
        } else if id == TOAST_TIMER_ID {
            self.toast = None;
            self.invalidate();
        }
    }

    pub fn on_expansion_fired(&mut self, snippet_id: u64, chars_saved: u64) {
        self.data.total_expansions += 1;
        self.data.chars_saved += chars_saved;
        if let Some(s) = self.data.snippets.iter_mut().find(|s| s.id == snippet_id) {
            s.uses += 1;
        }
        let _ = save_app_data(&self.data);
        self.invalidate();
    }

    pub fn toggle_global_enabled(&mut self) {
        self.data.enabled = !self.data.enabled;
        set_engine_enabled(self.data.enabled);
        let _ = save_app_data(&self.data);
        self.show_toast(if self.data.enabled {
            "GlassType aktif — kısayollar dinleniyor"
        } else {
            "GlassType duraklatıldı"
        });
    }

    pub fn toggle_startup(&mut self) {
        let next = !self.startup_enabled;
        match set_startup_enabled(next) {
            Ok(()) => {
                self.startup_enabled = next;
                self.show_toast(if next {
                    "Windows başlangıcına eklendi"
                } else {
                    "Windows başlangıcından kaldırıldı"
                });
            }
            Err(e) => self.show_toast(e),
        }
    }

    fn load_selected_into_editor(&mut self) {
        if let Some(id) = self.selected_id {
            if let Some(s) = self.data.snippets.iter().find(|s| s.id == id).cloned() {
                self.edit_trigger.set_text(&s.trigger);
                self.edit_content.set_text(&s.content);
                self.edit_category = s.category;
                self.edit_enabled = s.enabled;
                self.dirty = false;
                return;
            }
        }
        self.edit_trigger.set_text("");
        self.edit_content.set_text("");
        self.edit_category = "Genel".to_string();
        self.edit_enabled = true;
        self.dirty = false;
    }

    fn save_current_editor(&mut self) {
        let Some(id) = self.selected_id else {
            return;
        };
        let trig = self.edit_trigger.text.trim().to_string();
        if trig.is_empty() {
            self.show_toast("Tetikleyici boş olamaz (ör. ;mail)");
            return;
        }
        if let Some(s) = self.data.snippets.iter_mut().find(|s| s.id == id) {
            s.trigger = trig;
            s.content = self.edit_content.text.clone();
            s.category = self.edit_category.clone();
            s.enabled = self.edit_enabled;
        }
        self.dirty = false;
        sync_snippets(&self.data.snippets, self.data.enabled);
        match save_app_data(&self.data) {
            Ok(()) => self.show_toast("Kısayol kaydedildi ✓"),
            Err(e) => self.show_toast(e),
        }
    }

    fn add_new_snippet(&mut self) {
        if self.dirty {
            self.save_current_editor();
        }
        let cat = if self.filter_cat > 0 {
            CATEGORIES[self.filter_cat - 1]
        } else {
            "Genel"
        };
        let new_id = self.data.add_new(cat);
        self.selected_id = Some(new_id);
        self.scroll_y = 0.0;
        self.load_selected_into_editor();
        self.focus = FocusField::Trigger;
        self.edit_trigger.select_all = true;
        self.caret_visible = true;
        sync_snippets(&self.data.snippets, self.data.enabled);
        let _ = save_app_data(&self.data);
        self.invalidate();
    }

    fn delete_selected_snippet(&mut self) {
        let Some(id) = self.selected_id else {
            return;
        };
        self.data.snippets.retain(|s| s.id != id);
        self.selected_id = self.filtered_snippets().first().map(|s| s.id);
        self.load_selected_into_editor();
        sync_snippets(&self.data.snippets, self.data.enabled);
        let _ = save_app_data(&self.data);
        self.show_toast("Kısayol silindi");
    }

    fn filtered_snippets(&self) -> Vec<&Snippet> {
        let q = self.search.text.trim().to_lowercase();
        self.data
            .snippets
            .iter()
            .filter(|s| {
                if self.filter_cat > 0 && s.category != CATEGORIES[self.filter_cat - 1] {
                    return false;
                }
                if !q.is_empty() {
                    let in_t = s.trigger.to_lowercase().contains(&q);
                    let in_c = s.content.to_lowercase().contains(&q);
                    if !in_t && !in_c {
                        return false;
                    }
                }
                true
            })
            .collect()
    }

    fn active_input_mut(&mut self) -> Option<&mut TextInputState> {
        match self.focus {
            FocusField::Search => Some(&mut self.search),
            FocusField::Trigger => Some(&mut self.edit_trigger),
            FocusField::Content => Some(&mut self.edit_content),
            FocusField::None => None,
        }
    }

    pub fn on_mouse_move(&mut self, phys_x: i32, phys_y: i32) {
        self.mouse_x = phys_x as f32 / self.dpi_scale;
        self.mouse_y = phys_y as f32 / self.dpi_scale;
        self.invalidate();
    }

    pub fn on_mouse_wheel(&mut self, delta: i16) {
        if self.list_bounds.contains(self.mouse_x, self.mouse_y) {
            let step = if delta > 0 { -36.0 } else { 36.0 };
            self.scroll_y = (self.scroll_y + step).clamp(0.0, self.max_scroll);
            self.invalidate();
        }
    }

    pub fn on_lbutton_down(&mut self, phys_x: i32, phys_y: i32) {
        let x = phys_x as f32 / self.dpi_scale;
        let y = phys_y as f32 / self.dpi_scale;
        self.mouse_x = x;
        self.mouse_y = y;

        // Iterate in reverse so topmost painted controls win
        let action = self
            .hit_zones
            .iter()
            .rev()
            .find(|z| z.rect.contains(x, y))
            .map(|z| z.action);

        let Some(act) = action else {
            self.focus = FocusField::None;
            self.invalidate();
            return;
        };

        match act {
            HitAction::DragTitleBar => unsafe {
                let _ = ReleaseCapture();
                let _ = SendMessageW(self.hwnd, WM_NCLBUTTONDOWN, windows::Win32::Foundation::WPARAM(HTCAPTION as usize), windows::Win32::Foundation::LPARAM(0));
            },
            HitAction::MinimizeToTray | HitAction::CloseToTray => unsafe {
                if self.dirty {
                    self.save_current_editor();
                }
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            },
            HitAction::ToggleGlobalEnabled => self.toggle_global_enabled(),
            HitAction::ToggleStartup => self.toggle_startup(),
            HitAction::CycleGlassOpacity => {
                self.glass_level = (self.glass_level + 1) % 3;
                let msg = match self.glass_level {
                    0 => "Cam Modu: Liquid Glass",
                    1 => "Cam Modu: Ultra Şeffaf",
                    _ => "Cam Modu: Buzlu Koyu",
                };
                self.show_toast(msg);
            }
            HitAction::FocusField(field) => {
                self.focus = field;
                self.caret_visible = true;
                self.place_caret_by_click(field, x, y);
                self.invalidate();
            }
            HitAction::FilterCategory(idx) => {
                self.filter_cat = idx;
                self.scroll_y = 0.0;
                self.invalidate();
            }
            HitAction::SelectSnippet(id) => {
                if self.selected_id != Some(id) {
                    if self.dirty {
                        self.save_current_editor();
                    }
                    self.selected_id = Some(id);
                    self.load_selected_into_editor();
                }
                self.focus = FocusField::None;
                self.invalidate();
            }
            HitAction::AddNewSnippet => self.add_new_snippet(),
            HitAction::SetSnippetCategory(idx) => {
                if let Some(&cat) = CATEGORIES.get(idx) {
                    self.edit_category = cat.to_string();
                    self.dirty = true;
                    self.save_current_editor();
                }
            }
            HitAction::InsertVar(idx) => {
                if let Some(&(token, _)) = VAR_CHIPS.get(idx) {
                    self.focus = FocusField::Content;
                    self.edit_content.insert_str(token);
                    self.dirty = true;
                    self.caret_visible = true;
                    self.invalidate();
                }
            }
            HitAction::ToggleSnippetEnabled => {
                self.edit_enabled = !self.edit_enabled;
                self.dirty = true;
                self.save_current_editor();
            }
            HitAction::CopyExpanded => {
                let out = expand_template(&self.edit_content.text, None);
                match write_text_to_clipboard(&out.text) {
                    Ok(()) => self.show_toast("Genişletilmiş metin panoya kopyalandı"),
                    Err(e) => self.show_toast(e),
                }
            }
            HitAction::SaveSnippet => self.save_current_editor(),
            HitAction::DeleteSnippet => self.delete_selected_snippet(),
        }
    }

    fn place_caret_by_click(&mut self, field: FocusField, x: f32, y: f32) {
        let (rect, fmt, text) = match field {
            FocusField::Search => (self.search_text_rect, self.fmt_body.clone(), self.search.text.clone()),
            FocusField::Trigger => (self.trigger_text_rect, self.fmt_mono_bold.clone(), self.edit_trigger.text.clone()),
            FocusField::Content => (self.content_text_rect, self.fmt_mono.clone(), self.edit_content.text.clone()),
            FocusField::None => return,
        };
        unsafe {
            if let Ok(layout) = make_layout(&self.dwrite, &fmt, &text, rect.w.max(10.0), rect.h.max(16.0)) {
                let mut is_trailing = windows::Win32::Foundation::BOOL(0);
                let mut is_inside = windows::Win32::Foundation::BOOL(0);
                let mut metrics = DWRITE_HIT_TEST_METRICS::default();
                if layout
                    .HitTestPoint(x - rect.x, y - rect.y, &mut is_trailing, &mut is_inside, &mut metrics)
                    .is_ok()
                {
                    let utf16_pos = metrics.textPosition as usize + if is_trailing.as_bool() { 1 } else { 0 };
                    let char_idx = utf16_offset_to_char_idx(&text, utf16_pos);
                    if let Some(inp) = self.active_input_mut() {
                        inp.caret = char_idx.min(inp.char_len());
                        inp.select_all = false;
                    }
                }
            }
        }
    }

    pub fn on_key_down(&mut self, vk: VIRTUAL_KEY) {
        let ctrl = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };

        if vk == VK_ESCAPE {
            self.focus = FocusField::None;
            self.invalidate();
            return;
        }
        if ctrl && vk == VK_S {
            self.save_current_editor();
            return;
        }

        if self.focus == FocusField::None {
            return;
        }

        self.caret_visible = true;

        if ctrl {
            match vk {
                x if x == VK_A => {
                    if let Some(inp) = self.active_input_mut() {
                        inp.select_all = true;
                        inp.caret = inp.char_len();
                    }
                    self.invalidate();
                }
                x if x == VK_C => {
                    if let Some(inp) = self.active_input_mut() {
                        let txt = inp.text.clone();
                        let _ = write_text_to_clipboard(&txt);
                    }
                }
                x if x == VK_V => {
                    if let Some(clip) = read_text_from_clipboard() {
                        let cleaned = if self.focus == FocusField::Content {
                            clip.replace("\r\n", "\n")
                        } else {
                            clip.replace(['\r', '\n'], " ")
                        };
                        if let Some(inp) = self.active_input_mut() {
                            inp.insert_str(&cleaned);
                        }
                        if matches!(self.focus, FocusField::Trigger | FocusField::Content) {
                            self.dirty = true;
                        }
                        self.invalidate();
                    }
                }
                _ => {}
            }
            return;
        }

        match vk {
            x if x == VK_BACK => {
                if let Some(inp) = self.active_input_mut() {
                    inp.backspace();
                }
                if matches!(self.focus, FocusField::Trigger | FocusField::Content) {
                    self.dirty = true;
                }
                self.invalidate();
            }
            x if x == VK_DELETE => {
                if let Some(inp) = self.active_input_mut() {
                    inp.delete_forward();
                }
                if matches!(self.focus, FocusField::Trigger | FocusField::Content) {
                    self.dirty = true;
                }
                self.invalidate();
            }
            x if x == VK_LEFT => {
                if let Some(inp) = self.active_input_mut() {
                    inp.move_left();
                }
                self.invalidate();
            }
            x if x == VK_RIGHT => {
                if let Some(inp) = self.active_input_mut() {
                    inp.move_right();
                }
                self.invalidate();
            }
            x if x == VK_HOME => {
                if let Some(inp) = self.active_input_mut() {
                    inp.move_home();
                }
                self.invalidate();
            }
            x if x == VK_END => {
                if let Some(inp) = self.active_input_mut() {
                    inp.move_end();
                }
                self.invalidate();
            }
            x if x == VK_RETURN => {
                if self.focus == FocusField::Content {
                    self.edit_content.insert_str("\n");
                    self.dirty = true;
                    self.invalidate();
                } else if self.focus == FocusField::Trigger {
                    self.focus = FocusField::Content;
                    self.invalidate();
                }
            }
            _ => {}
        }
    }

    pub fn on_char(&mut self, code_unit: u16) {
        if self.focus == FocusField::None {
            return;
        }
        // Ignore control chars (Backspace=8, Enter=13, Ctrl+combos < 32)
        if code_unit < 32 {
            return;
        }
        let Some(ch) = char::from_u32(code_unit as u32) else {
            return;
        };
        let mut s = [0u8; 4];
        let str_ch = ch.encode_utf8(&mut s);

        if let Some(inp) = self.active_input_mut() {
            inp.insert_str(str_ch);
        }
        if matches!(self.focus, FocusField::Trigger | FocusField::Content) {
            self.dirty = true;
        }
        self.caret_visible = true;
        self.invalidate();
    }

    pub fn render(&mut self) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        let phys_w = (rc.right - rc.left).max(1);
        let phys_h = (rc.bottom - rc.top).max(1);
        if !self.ensure_backbuffer(phys_w, phys_h) {
            return;
        }

        self.hit_zones.clear();

        let rt = self.rt.clone();
        let w = phys_w as f32 / self.dpi_scale;
        let h = phys_h as f32 / self.dpi_scale;

        unsafe {
            let bind_rc = RECT {
                left: 0,
                top: 0,
                right: phys_w,
                bottom: phys_h,
            };
            if rt.BindDC(self.mem_dc, &bind_rc).is_err() {
                return;
            }
            rt.SetDpi(self.dpi_scale * 96.0, self.dpi_scale * 96.0);
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);

            rt.BeginDraw();

            // 1) Completely clear to alpha=0 so outer rounded corners are 100% invisible
            rt.Clear(Some(&color(0.0, 0.0, 0.0, 0.0)));

            // 2) Main Liquid Glass rounded window body — true per-pixel alpha!
            let (top_a, bot_a) = match self.glass_level {
                0 => (0.64, 0.72), // Default: Rich smoked Liquid Glass — super readable, apps behind gently visible
                1 => (0.48, 0.56), // Ultra Şeffaf
                _ => (0.80, 0.88), // Buzlu Koyu
            };
            let win_rect = RectF::new(0.5, 0.5, w - 1.0, h - 1.0);
            draw_glass_card(
                &rt,
                win_rect,
                18.0,
                color(0.04, 0.07, 0.14, top_a),
                color(0.02, 0.04, 0.09, bot_a),
                false,
            );

            // Ambient liquid glass refraction orbs kept cleanly inside the rounded frame
            let orb_scale = match self.glass_level {
                0 => 0.55,
                1 => 0.45,
                _ => 0.80,
            };
            draw_ambient_orb(&rt, w * 0.24, h * 0.28, 175.0, color(0.18, 0.72, 0.98, 0.14 * orb_scale));
            draw_ambient_orb(&rt, w * 0.76, h * 0.30, 185.0, color(0.45, 0.36, 0.96, 0.12 * orb_scale));
            draw_ambient_orb(&rt, w * 0.52, h * 0.72, 165.0, color(0.06, 0.78, 0.66, 0.10 * orb_scale));

            // 3) Header bar (draggable)
            self.draw_header(&rt, w);

            // 4) Left sidebar (search, category pills, glass snippet cards, + Yeni Kısayol)
            self.draw_sidebar(&rt, h);

            // 5) Right editor panel (trigger, category, content, variable chips, preview, buttons)
            self.draw_editor(&rt, w, h);

            // 6) Footer bar (Windows Startup toggle + Glass opacity pill + shortcut hint)
            self.draw_footer(&rt, w, h);

            // 7) Floating Liquid Glass Toast notification
            if let Some(ref msg) = self.toast.clone() {
                let tw = (msg.chars().count() as f32 * 7.6 + 38.0).clamp(180.0, 440.0);
                let th = 34.0;
                let tr = RectF::new(w - tw - 22.0, h - FOOTER_H - th - 12.0, tw, th);
                draw_glass_card(
                    &rt,
                    tr,
                    12.0,
                    color(0.06, 0.52, 0.42, 0.86),
                    color(0.04, 0.34, 0.30, 0.90),
                    true,
                );
                draw_text(&rt, &self.fmt_small_center, msg, tr, color(0.95, 1.0, 0.98, 1.0));
            }

            if rt.EndDraw(None, None).is_ok() {
                let pt_src = POINT { x: 0, y: 0 };
                let size = SIZE { cx: phys_w, cy: phys_h };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    None,
                    None,
                    Some(&size),
                    self.mem_dc,
                    Some(&pt_src),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
            }
        }
    }

    unsafe fn draw_header(&mut self, rt: &ID2D1DCRenderTarget, w: f32) {
        let hdr = RectF::new(0.0, 0.0, w, HEADER_H);
        self.hit_zones.push(HitZone {
            rect: hdr,
            action: HitAction::DragTitleBar,
        });

        // Subtle glass header separator
        if let Ok(sep) = solid(rt, color(1.0, 1.0, 1.0, 0.09)) {
            rt.DrawLine(
                D2D_POINT_2F { x: 16.0, y: HEADER_H },
                D2D_POINT_2F { x: w - 16.0, y: HEADER_H },
                &sep,
                1.0,
                None,
            );
        }

        // Liquid Glass Logo Gem
        let gem = RectF::new(18.0, 15.0, 32.0, 32.0);
        draw_glass_card(
            rt,
            gem,
            10.0,
            color(0.08, 0.68, 0.96, 0.88),
            color(0.46, 0.34, 0.94, 0.88),
            true,
        );
        draw_text(rt, &self.fmt_title, "T", RectF::new(28.0, 17.0, 20.0, 28.0), color(1.0, 1.0, 1.0, 1.0));

        // Title & subtitle
        draw_text(
            rt,
            &self.fmt_title,
            "GlassType",
            RectF::new(60.0, 11.0, 150.0, 24.0),
            color(0.97, 0.99, 1.0, 1.0),
        );
        draw_text(
            rt,
            &self.fmt_subtitle,
            "Liquid Glass Metin Genişletici",
            RectF::new(60.0, 34.0, 210.0, 18.0),
            color(0.68, 0.78, 0.92, 0.85),
        );

        // Stats pill
        let stats_text = format!(
            "{} genişletme  ·  {} karakter tasarruf",
            self.data.total_expansions, self.data.chars_saved
        );
        let stats_rect = RectF::new(w - 490.0, 17.0, 250.0, 28.0);
        draw_glass_card(
            rt,
            stats_rect,
            14.0,
            color(1.0, 1.0, 1.0, 0.08),
            color(1.0, 1.0, 1.0, 0.03),
            false,
        );
        draw_text(
            rt,
            &self.fmt_small_center,
            &stats_text,
            stats_rect,
            color(0.80, 0.89, 0.98, 0.92),
        );

        // Global Active / Paused toggle pill
        let pill = RectF::new(w - 228.0, 16.0, 132.0, 30.0);
        let pill_hover = pill.contains(self.mouse_x, self.mouse_y);
        let (c1, c2, dot_c, lbl) = if self.data.enabled {
            (
                color(0.06, 0.65, 0.50, if pill_hover { 0.42 } else { 0.30 }),
                color(0.04, 0.45, 0.38, 0.24),
                color(0.20, 0.95, 0.65, 1.0),
                "Aktif",
            )
        } else {
            (
                color(0.88, 0.32, 0.28, if pill_hover { 0.38 } else { 0.24 }),
                color(0.55, 0.16, 0.18, 0.22),
                color(0.98, 0.45, 0.45, 1.0),
                "Duraklatıldı",
            )
        };
        draw_glass_card(rt, pill, 15.0, c1, c2, self.data.enabled);
        if let Ok(dot_b) = solid(rt, dot_c) {
            rt.FillEllipse(
                &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                    point: D2D_POINT_2F { x: pill.x + 18.0, y: pill.y + 15.0 },
                    radiusX: 4.5,
                    radiusY: 4.5,
                },
                &dot_b,
            );
        }
        draw_text(
            rt,
            &self.fmt_small_center,
            lbl,
            RectF::new(pill.x + 18.0, pill.y, pill.w - 22.0, pill.h),
            color(0.96, 0.99, 1.0, 1.0),
        );
        self.hit_zones.push(HitZone {
            rect: pill,
            action: HitAction::ToggleGlobalEnabled,
        });

        // Minimize & Close-to-tray glass buttons
        let min_btn = RectF::new(w - 84.0, 17.0, 28.0, 28.0);
        let close_btn = RectF::new(w - 48.0, 17.0, 28.0, 28.0);
        draw_icon_button(rt, &self.fmt_small_center, min_btn, "—", min_btn.contains(self.mouse_x, self.mouse_y), false);
        draw_icon_button(rt, &self.fmt_small_center, close_btn, "✕", close_btn.contains(self.mouse_x, self.mouse_y), true);

        self.hit_zones.push(HitZone {
            rect: min_btn,
            action: HitAction::MinimizeToTray,
        });
        self.hit_zones.push(HitZone {
            rect: close_btn,
            action: HitAction::CloseToTray,
        });
    }

    unsafe fn draw_sidebar(&mut self, rt: &ID2D1DCRenderTarget, h: f32) {
        let pad = 16.0;
        let top = HEADER_H + 14.0;
        let sb_h = h - HEADER_H - FOOTER_H - 24.0;
        let sb_rect = RectF::new(pad, top, SIDEBAR_W - pad, sb_h);

        draw_glass_card(
            rt,
            sb_rect,
            16.0,
            color(1.0, 1.0, 1.0, 0.07),
            color(0.75, 0.85, 1.0, 0.02),
            false,
        );

        let inner_x = sb_rect.x + 12.0;
        let inner_w = sb_rect.w - 24.0;

        // Search input
        let search_box = RectF::new(inner_x, sb_rect.y + 12.0, inner_w, 34.0);
        let search_focused = self.focus == FocusField::Search;
        draw_glass_card(
            rt,
            search_box,
            11.0,
            color(0.04, 0.07, 0.13, 0.42),
            color(0.02, 0.04, 0.09, 0.48),
            search_focused,
        );
        self.search_text_rect = RectF::new(search_box.x + 12.0, search_box.y + 7.0, search_box.w - 24.0, 22.0);
        self.draw_input_contents(
            rt,
            FocusField::Search,
            &self.search,
            self.search_text_rect,
            &self.fmt_body,
            "Kısayol veya metin ara...",
        );
        self.hit_zones.push(HitZone {
            rect: search_box,
            action: HitAction::FocusField(FocusField::Search),
        });

        // Category pills row
        let cats = ["Tümü", "Genel", "İş", "Kod", "Tarih"];
        let pill_y = search_box.bottom() + 10.0;
        let mut px = inner_x;
        let pill_gap = 5.0;
        let pill_widths = [46.0, 50.0, 32.0, 40.0, 48.0];
        for (i, &label) in cats.iter().enumerate() {
            let pw = pill_widths[i];
            let pr = RectF::new(px, pill_y, pw, 24.0);
            let active = self.filter_cat == i;
            let hover = pr.contains(self.mouse_x, self.mouse_y);
            let (c1, c2) = if active {
                (color(0.14, 0.64, 0.96, 0.45), color(0.32, 0.42, 0.94, 0.35))
            } else if hover {
                (color(1.0, 1.0, 1.0, 0.16), color(1.0, 1.0, 1.0, 0.08))
            } else {
                (color(1.0, 1.0, 1.0, 0.07), color(1.0, 1.0, 1.0, 0.02))
            };
            draw_glass_card(rt, pr, 12.0, c1, c2, active);
            draw_text(
                rt,
                &self.fmt_small_center,
                label,
                pr,
                if active { color(1.0, 1.0, 1.0, 1.0) } else { color(0.78, 0.86, 0.96, 0.90) },
            );
            self.hit_zones.push(HitZone {
                rect: pr,
                action: HitAction::FilterCategory(i),
            });
            px += pw + pill_gap;
        }

        // Scrollable snippet card list
        let list_y = pill_y + 34.0;
        let add_btn_h = 36.0;
        let list_h = (sb_rect.bottom() - list_y - add_btn_h - 22.0).max(60.0);
        self.list_bounds = RectF::new(inner_x, list_y, inner_w, list_h);

        let filtered: Vec<Snippet> = self.filtered_snippets().into_iter().cloned().collect();
        let card_h = 58.0;
        let card_gap = 8.0;
        let total_h = (filtered.len() as f32) * (card_h + card_gap);
        self.max_scroll = (total_h - list_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll);

        rt.PushAxisAlignedClip(&self.list_bounds.to_d2d(), windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        for (i, snip) in filtered.iter().enumerate() {
            let cy = list_y + (i as f32) * (card_h + card_gap) - self.scroll_y;
            if cy + card_h < list_y || cy > list_y + list_h {
                continue;
            }
            let cr = RectF::new(inner_x, cy, inner_w, card_h);
            let selected = self.selected_id == Some(snip.id);
            let hover = cr.contains(self.mouse_x, self.mouse_y) && self.list_bounds.contains(self.mouse_x, self.mouse_y);

            let (c1, c2) = if selected {
                (color(0.14, 0.58, 0.96, 0.34), color(0.40, 0.32, 0.92, 0.24))
            } else if hover {
                (color(1.0, 1.0, 1.0, 0.14), color(1.0, 1.0, 1.0, 0.06))
            } else {
                (color(1.0, 1.0, 1.0, 0.065), color(1.0, 1.0, 1.0, 0.02))
            };
            draw_glass_card(rt, cr, 12.0, c1, c2, selected);

            // Trigger badge
            let badge_w = ((snip.trigger.chars().count() as f32) * 8.2 + 18.0).clamp(52.0, 145.0);
            let badge = RectF::new(cr.x + 10.0, cr.y + 8.0, badge_w, 22.0);
            draw_glass_card(
                rt,
                badge,
                7.0,
                color(0.06, 0.56, 0.88, 0.35),
                color(0.04, 0.38, 0.68, 0.28),
                false,
            );
            draw_text(
                rt,
                &self.fmt_mono_bold,
                &snip.trigger,
                RectF::new(badge.x + 8.0, badge.y + 2.0, badge.w - 12.0, 18.0),
                color(0.75, 0.95, 1.0, 1.0),
            );

            // Category + uses count
            let meta = if snip.uses > 0 {
                format!("{} · {}×", snip.category, snip.uses)
            } else {
                snip.category.clone()
            };
            draw_text(
                rt,
                &self.fmt_subtitle,
                &meta,
                RectF::new(badge.right() + 8.0, cr.y + 11.0, cr.right() - badge.right() - 28.0, 16.0),
                color(0.68, 0.78, 0.90, 0.82),
            );

            // Enabled status dot
            if let Ok(dot_b) = solid(
                rt,
                if snip.enabled {
                    color(0.20, 0.92, 0.64, 0.95)
                } else {
                    color(0.65, 0.70, 0.78, 0.45)
                },
            ) {
                rt.FillEllipse(
                    &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cr.right() - 14.0, y: cr.y + 19.0 },
                        radiusX: 3.5,
                        radiusY: 3.5,
                    },
                    &dot_b,
                );
            }

            // Single-line content preview
            let preview_line: String = snip
                .content
                .replace(['\r', '\n'], " ↵ ")
                .chars()
                .take(42)
                .collect();
            let preview_disp = if preview_line.is_empty() {
                "(boş metin)".to_string()
            } else {
                preview_line
            };
            draw_text(
                rt,
                &self.fmt_subtitle,
                &preview_disp,
                RectF::new(cr.x + 12.0, cr.y + 34.0, cr.w - 24.0, 18.0),
                color(0.84, 0.90, 0.98, 0.82),
            );

            // Clipped hit zone
            let vis_top = cr.y.max(list_y);
            let vis_bot = cr.bottom().min(list_y + list_h);
            if vis_bot > vis_top {
                self.hit_zones.push(HitZone {
                    rect: RectF::new(cr.x, vis_top, cr.w, vis_bot - vis_top),
                    action: HitAction::SelectSnippet(snip.id),
                });
            }
        }
        rt.PopAxisAlignedClip();

        // Bottom "+ Yeni Kısayol" glowing button
        let add_btn = RectF::new(inner_x, sb_rect.bottom() - add_btn_h - 10.0, inner_w, add_btn_h);
        let add_hover = add_btn.contains(self.mouse_x, self.mouse_y);
        draw_glass_card(
            rt,
            add_btn,
            12.0,
            color(0.08, 0.62, 0.96, if add_hover { 0.78 } else { 0.62 }),
            color(0.38, 0.36, 0.94, if add_hover { 0.78 } else { 0.62 }),
            true,
        );
        draw_text(
            rt,
            &self.fmt_small_center,
            "+  Yeni Kısayol Ekle",
            add_btn,
            color(1.0, 1.0, 1.0, 1.0),
        );
        self.hit_zones.push(HitZone {
            rect: add_btn,
            action: HitAction::AddNewSnippet,
        });
    }

    unsafe fn draw_editor(&mut self, rt: &ID2D1DCRenderTarget, w: f32, h: f32) {
        let pad = 16.0;
        let top = HEADER_H + 14.0;
        let ed_x = SIDEBAR_W + 14.0;
        let ed_w = (w - ed_x - pad).max(300.0);
        let ed_h = h - HEADER_H - FOOTER_H - 24.0;
        let ed_rect = RectF::new(ed_x, top, ed_w, ed_h);

        draw_glass_card(
            rt,
            ed_rect,
            16.0,
            color(1.0, 1.0, 1.0, 0.07),
            color(0.75, 0.85, 1.0, 0.02),
            false,
        );

        let ix = ed_rect.x + 18.0;
        let iw = ed_rect.w - 36.0;

        if self.selected_id.is_none() {
            draw_text(
                rt,
                &self.fmt_body_bold,
                "Soldan bir kısayol seçin veya '+ Yeni Kısayol Ekle'ye tıklayın.",
                RectF::new(ix, ed_rect.y + ed_h * 0.44, iw, 28.0),
                color(0.76, 0.86, 0.96, 0.85),
            );
            return;
        }

        // Row 1: Trigger label + Category label
        let y0 = ed_rect.y + 16.0;
        draw_text(rt, &self.fmt_small, "Tetikleyici (ör. ;mail, !adres)", RectF::new(ix, y0, 230.0, 18.0), color(0.74, 0.85, 0.98, 0.90));
        draw_text(rt, &self.fmt_small, "Kategori", RectF::new(ix + 250.0, y0, 140.0, 18.0), color(0.74, 0.85, 0.98, 0.90));

        // Trigger input box
        let trig_box = RectF::new(ix, y0 + 22.0, 234.0, 38.0);
        let trig_focused = self.focus == FocusField::Trigger;
        draw_glass_card(
            rt,
            trig_box,
            11.0,
            color(0.04, 0.07, 0.13, 0.42),
            color(0.02, 0.04, 0.09, 0.48),
            trig_focused,
        );
        self.trigger_text_rect = RectF::new(trig_box.x + 12.0, trig_box.y + 9.0, trig_box.w - 24.0, 22.0);
        self.draw_input_contents(
            rt,
            FocusField::Trigger,
            &self.edit_trigger,
            self.trigger_text_rect,
            &self.fmt_mono_bold,
            ";kisayol",
        );
        self.hit_zones.push(HitZone {
            rect: trig_box,
            action: HitAction::FocusField(FocusField::Trigger),
        });

        // Category pills
        let mut cx = ix + 250.0;
        let cy = y0 + 25.0;
        for (i, &cat) in CATEGORIES.iter().enumerate() {
            let cw = 64.0;
            let cr = RectF::new(cx, cy, cw, 32.0);
            let active = self.edit_category == cat;
            let hover = cr.contains(self.mouse_x, self.mouse_y);
            let (c1, c2) = if active {
                (color(0.14, 0.64, 0.96, 0.48), color(0.36, 0.38, 0.94, 0.38))
            } else if hover {
                (color(1.0, 1.0, 1.0, 0.16), color(1.0, 1.0, 1.0, 0.08))
            } else {
                (color(1.0, 1.0, 1.0, 0.07), color(1.0, 1.0, 1.0, 0.02))
            };
            draw_glass_card(rt, cr, 10.0, c1, c2, active);
            draw_text(
                rt,
                &self.fmt_small_center,
                cat,
                cr,
                if active { color(1.0, 1.0, 1.0, 1.0) } else { color(0.78, 0.86, 0.96, 0.9) },
            );
            self.hit_zones.push(HitZone {
                rect: cr,
                action: HitAction::SetSnippetCategory(i),
            });
            cx += cw + 8.0;
        }

        // Row 2: Expansion content multiline box
        let y1 = trig_box.bottom() + 16.0;
        draw_text(
            rt,
            &self.fmt_small,
            "Genişletilecek Metin (Enter ile yeni satır ekleyebilirsiniz)",
            RectF::new(ix, y1, iw, 18.0),
            color(0.74, 0.85, 0.98, 0.90),
        );

        let content_h = (ed_h - 300.0).clamp(110.0, 220.0);
        let content_box = RectF::new(ix, y1 + 22.0, iw, content_h);
        let content_focused = self.focus == FocusField::Content;
        draw_glass_card(
            rt,
            content_box,
            12.0,
            color(0.04, 0.07, 0.13, 0.42),
            color(0.02, 0.04, 0.09, 0.48),
            content_focused,
        );
        self.content_text_rect = RectF::new(
            content_box.x + 12.0,
            content_box.y + 10.0,
            content_box.w - 24.0,
            content_box.h - 20.0,
        );
        self.draw_input_contents(
            rt,
            FocusField::Content,
            &self.edit_content,
            self.content_text_rect,
            &self.fmt_mono,
            "Tetikleyiciyi yazdığınızda otomatik yazılacak metni girin...",
        );
        self.hit_zones.push(HitZone {
            rect: content_box,
            action: HitAction::FocusField(FocusField::Content),
        });

        // Row 3: Dynamic Variable insertion chips
        let y2 = content_box.bottom() + 12.0;
        draw_text(
            rt,
            &self.fmt_subtitle,
            "Dinamik değişken ekle:",
            RectF::new(ix, y2 + 4.0, 140.0, 18.0),
            color(0.68, 0.78, 0.92, 0.88),
        );
        let mut vx = ix + 138.0;
        for (i, &(tok, label)) in VAR_CHIPS.iter().enumerate() {
            let chip_txt = format!("+ {label}");
            let cw = ((chip_txt.chars().count() as f32) * 6.8 + 16.0).max(54.0);
            if vx + cw > ix + iw {
                break;
            }
            let vr = RectF::new(vx, y2, cw, 24.0);
            let hover = vr.contains(self.mouse_x, self.mouse_y);
            draw_glass_card(
                rt,
                vr,
                12.0,
                color(0.18, 0.72, 0.98, if hover { 0.36 } else { 0.18 }),
                color(0.36, 0.38, 0.94, if hover { 0.28 } else { 0.12 }),
                hover,
            );
            draw_text(rt, &self.fmt_small_center, &chip_txt, vr, color(0.84, 0.96, 1.0, 1.0));
            let _ = tok;
            self.hit_zones.push(HitZone {
                rect: vr,
                action: HitAction::InsertVar(i),
            });
            vx += cw + 6.0;
        }

        // Row 4: Live Preview Glass Card
        let y3 = y2 + 34.0;
        let preview_h = (ed_rect.bottom() - y3 - 64.0).clamp(58.0, 110.0);
        let prev_box = RectF::new(ix, y3, iw, preview_h);
        draw_glass_card(
            rt,
            prev_box,
            12.0,
            color(0.06, 0.22, 0.28, 0.20),
            color(0.04, 0.12, 0.20, 0.15),
            false,
        );
        draw_text(
            rt,
            &self.fmt_subtitle,
            "CANLI ÖNİZLEME",
            RectF::new(prev_box.x + 12.0, prev_box.y + 7.0, 140.0, 14.0),
            color(0.38, 0.88, 0.98, 0.92),
        );
        let expanded = expand_template(&self.edit_content.text, Some("https://ornek.com"));
        let prev_str = if expanded.text.is_empty() {
            "(Önizleme için yukarıya metin yazın)".to_string()
        } else {
            expanded.text
        };
        draw_text(
            rt,
            &self.fmt_body,
            &prev_str,
            RectF::new(prev_box.x + 12.0, prev_box.y + 24.0, prev_box.w - 24.0, prev_box.h - 30.0),
            color(0.90, 0.96, 1.0, 0.92),
        );

        // Row 5: Bottom action bar (Enabled toggle, Delete, Copy, Save)
        let ay = ed_rect.bottom() - 48.0;
        let sw_rect = RectF::new(ix, ay + 4.0, 126.0, 28.0);
        draw_glass_switch(rt, &self.fmt_small, sw_rect, self.edit_enabled, "Kısayol Aktif");
        self.hit_zones.push(HitZone {
            rect: sw_rect,
            action: HitAction::ToggleSnippetEnabled,
        });

        let save_r = RectF::new(ix + iw - 112.0, ay, 112.0, 34.0);
        let copy_r = RectF::new(save_r.x - 102.0, ay, 92.0, 34.0);
        let del_r = RectF::new(copy_r.x - 76.0, ay, 66.0, 34.0);

        let save_hover = save_r.contains(self.mouse_x, self.mouse_y);
        let save_lbl = if self.dirty { "Kaydet *" } else { "Kaydet" };
        draw_glass_card(
            rt,
            save_r,
            11.0,
            color(0.06, 0.66, 0.52, if save_hover { 0.84 } else { 0.68 }),
            color(0.04, 0.48, 0.42, 0.72),
            true,
        );
        draw_text(rt, &self.fmt_small_center, save_lbl, save_r, color(1.0, 1.0, 1.0, 1.0));
        self.hit_zones.push(HitZone {
            rect: save_r,
            action: HitAction::SaveSnippet,
        });

        let copy_hover = copy_r.contains(self.mouse_x, self.mouse_y);
        draw_glass_card(
            rt,
            copy_r,
            11.0,
            color(1.0, 1.0, 1.0, if copy_hover { 0.20 } else { 0.11 }),
            color(1.0, 1.0, 1.0, 0.04),
            false,
        );
        draw_text(rt, &self.fmt_small_center, "Kopyala", copy_r, color(0.92, 0.96, 1.0, 1.0));
        self.hit_zones.push(HitZone {
            rect: copy_r,
            action: HitAction::CopyExpanded,
        });

        let del_hover = del_r.contains(self.mouse_x, self.mouse_y);
        draw_glass_card(
            rt,
            del_r,
            11.0,
            color(0.86, 0.22, 0.26, if del_hover { 0.55 } else { 0.26 }),
            color(0.60, 0.12, 0.18, 0.24),
            false,
        );
        draw_text(rt, &self.fmt_small_center, "Sil", del_r, color(1.0, 0.85, 0.86, 1.0));
        self.hit_zones.push(HitZone {
            rect: del_r,
            action: HitAction::DeleteSnippet,
        });
    }

    unsafe fn draw_footer(&mut self, rt: &ID2D1DCRenderTarget, w: f32, h: f32) {
        let fy = h - FOOTER_H;
        if let Ok(sep) = solid(rt, color(1.0, 1.0, 1.0, 0.12)) {
            rt.DrawLine(
                D2D_POINT_2F { x: 16.0, y: fy },
                D2D_POINT_2F { x: w - 16.0, y: fy },
                &sep,
                1.0,
                None,
            );
        }

        let start_sw = RectF::new(18.0, fy + 9.0, 168.0, 26.0);
        draw_glass_switch(rt, &self.fmt_small, start_sw, self.startup_enabled, "Windows ile Başlat");
        self.hit_zones.push(HitZone {
            rect: start_sw,
            action: HitAction::ToggleStartup,
        });

        // One-click Glass Transparency level cycler pill
        let glass_lbl = match self.glass_level {
            0 => "Cam: Liquid Glass",
            1 => "Cam: Ultra Şeffaf",
            _ => "Cam: Buzlu Koyu",
        };
        let gp = RectF::new(196.0, fy + 9.0, 134.0, 26.0);
        let gp_hover = gp.contains(self.mouse_x, self.mouse_y);
        draw_glass_card(
            rt,
            gp,
            13.0,
            color(0.18, 0.72, 0.98, if gp_hover { 0.34 } else { 0.18 }),
            color(1.0, 1.0, 1.0, 0.06),
            gp_hover,
        );
        draw_text(rt, &self.fmt_small_center, glass_lbl, gp, color(0.88, 0.96, 1.0, 1.0));
        self.hit_zones.push(HitZone {
            rect: gp,
            action: HitAction::CycleGlassOpacity,
        });

        draw_text(
            rt,
            &self.fmt_subtitle,
            "Ctrl+Alt+Space: Göster/Gizle  ·  Ctrl+S: Kaydet  ·  Kapatınca sistem tepsisinde çalışır",
            RectF::new(w - 500.0, fy + 14.0, 482.0, 18.0),
            color(0.82, 0.90, 0.99, 0.88),
        );
    }

    unsafe fn draw_input_contents(
        &self,
        rt: &ID2D1DCRenderTarget,
        field: FocusField,
        inp: &TextInputState,
        rect: RectF,
        fmt: &IDWriteTextFormat,
        placeholder: &str,
    ) {
        let focused = self.focus == field;
        if inp.text.is_empty() && !focused {
            draw_text(rt, fmt, placeholder, rect, color(0.56, 0.66, 0.80, 0.62));
            return;
        }

        if inp.select_all && !inp.text.is_empty() {
            if let Ok(sel_b) = solid(rt, color(0.18, 0.64, 0.98, 0.36)) {
                rt.FillRoundedRectangle(&rect.to_rounded(5.0), &sel_b);
            }
        }

        if let Ok(layout) = make_layout(&self.dwrite, fmt, &inp.text, rect.w.max(10.0), rect.h.max(16.0)) {
            if let Ok(txt_b) = solid(rt, color(0.96, 0.98, 1.0, 1.0)) {
                rt.DrawTextLayout(
                    D2D_POINT_2F { x: rect.x, y: rect.y },
                    &layout,
                    &txt_b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }

            if focused && self.caret_visible {
                let utf16_pos = char_idx_to_utf16_offset(&inp.text, inp.caret) as u32;
                let mut cx = 0.0f32;
                let mut cy = 0.0f32;
                let mut metrics = DWRITE_HIT_TEST_METRICS::default();
                if layout
                    .HitTestTextPosition(utf16_pos, false, &mut cx, &mut cy, &mut metrics)
                    .is_ok()
                {
                    let ch_h = if metrics.height > 4.0 { metrics.height } else { 17.0 };
                    if let Ok(caret_b) = solid(rt, color(0.32, 0.88, 1.0, 1.0)) {
                        let px = (rect.x + cx).clamp(rect.x, rect.right() - 1.0);
                        let py = (rect.y + cy).clamp(rect.y, rect.bottom() - ch_h);
                        rt.DrawLine(
                            D2D_POINT_2F { x: px, y: py },
                            D2D_POINT_2F { x: px, y: py + ch_h },
                            &caret_b,
                            1.8,
                            None,
                        );
                    }
                }
            }
        }
    }
}

impl Drop for GlassUi {
    fn drop(&mut self) {
        unsafe {
            if !self.dib_bm.is_invalid() {
                let _ = DeleteObject(self.dib_bm);
            }
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}

// --- Direct2D Liquid Glass drawing helpers ---

fn color(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

unsafe fn solid(rt: &ID2D1DCRenderTarget, c: D2D1_COLOR_F) -> windows::core::Result<ID2D1SolidColorBrush> {
    rt.CreateSolidColorBrush(&c, None)
}

unsafe fn draw_ambient_orb(
    rt: &ID2D1DCRenderTarget,
    cx: f32,
    cy: f32,
    radius: f32,
    peak: D2D1_COLOR_F,
) {
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: peak },
        D2D1_GRADIENT_STOP {
            position: 0.55,
            color: color(peak.r, peak.g, peak.b, peak.a * 0.35),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: color(peak.r, peak.g, peak.b, 0.0),
        },
    ];
    let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else {
        return;
    };
    let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
        center: D2D_POINT_2F { x: cx, y: cy },
        gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
        radiusX: radius,
        radiusY: radius,
    };
    let Ok(brush): windows::core::Result<ID2D1RadialGradientBrush> =
        rt.CreateRadialGradientBrush(&props, None, &col)
    else {
        return;
    };
    rt.FillEllipse(
        &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
            point: D2D_POINT_2F { x: cx, y: cy },
            radiusX: radius,
            radiusY: radius,
        },
        &brush,
    );
}

/// Renders a frosted Liquid Glass panel with vertical translucency, top specular shine, and refractive rim.
unsafe fn draw_glass_card(
    rt: &ID2D1DCRenderTarget,
    rect: RectF,
    radius: f32,
    top_col: D2D1_COLOR_F,
    bot_col: D2D1_COLOR_F,
    accent_rim: bool,
) {
    let stops = [
        D2D1_GRADIENT_STOP { position: 0.0, color: top_col },
        D2D1_GRADIENT_STOP { position: 1.0, color: bot_col },
    ];
    if let Ok(col) = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: rect.x, y: rect.y },
            endPoint: D2D_POINT_2F { x: rect.x, y: rect.bottom() },
        };
        if let Ok(fill) = rt.CreateLinearGradientBrush(&props, None, &col) {
            rt.FillRoundedRectangle(&rect.to_rounded(radius), &fill);
        }
    }

    // Subtle top specular glass gleam (Liquid Glass refraction signature)
    if rect.h >= 24.0 {
        let shine_h = (rect.h * 0.36).min(18.0);
        let shine_stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: color(1.0, 1.0, 1.0, 0.16) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color(1.0, 1.0, 1.0, 0.0) },
        ];
        if let Ok(scol) = rt.CreateGradientStopCollection(&shine_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
            let sprops = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: rect.x, y: rect.y + 1.0 },
                endPoint: D2D_POINT_2F { x: rect.x, y: rect.y + shine_h },
            };
            if let Ok(sbrush) = rt.CreateLinearGradientBrush(&sprops, None, &scol) {
                let srect = RectF::new(rect.x + 1.5, rect.y + 1.0, rect.w - 3.0, shine_h);
                rt.FillRoundedRectangle(&srect.to_rounded((radius - 1.0).max(2.0)), &sbrush);
            }
        }
    }

    draw_glass_rim(rt, rect, radius, accent_rim);
}

unsafe fn draw_glass_rim(
    rt: &ID2D1DCRenderTarget,
    rect: RectF,
    radius: f32,
    accent: bool,
) {
    let rim_stops = if accent {
        [
            D2D1_GRADIENT_STOP { position: 0.0, color: color(0.45, 0.90, 1.0, 0.85) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color(0.55, 0.50, 1.0, 0.45) },
        ]
    } else {
        [
            D2D1_GRADIENT_STOP { position: 0.0, color: color(1.0, 1.0, 1.0, 0.34) },
            D2D1_GRADIENT_STOP { position: 1.0, color: color(0.75, 0.85, 1.0, 0.11) },
        ]
    };
    if let Ok(col) = rt.CreateGradientStopCollection(&rim_stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) {
        let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: rect.x, y: rect.y },
            endPoint: D2D_POINT_2F { x: rect.right(), y: rect.bottom() },
        };
        if let Ok(rim) = rt.CreateLinearGradientBrush(&props, None, &col) {
            rt.DrawRoundedRectangle(&rect.to_rounded(radius), &rim, if accent { 1.35 } else { 1.0 }, None);
        }
    }
}

unsafe fn draw_icon_button(
    rt: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    glyph: &str,
    hovered: bool,
    danger: bool,
) {
    let (c1, c2) = if hovered && danger {
        (color(0.90, 0.24, 0.28, 0.72), color(0.70, 0.14, 0.20, 0.65))
    } else if hovered {
        (color(1.0, 1.0, 1.0, 0.22), color(1.0, 1.0, 1.0, 0.10))
    } else {
        (color(1.0, 1.0, 1.0, 0.09), color(1.0, 1.0, 1.0, 0.03))
    };
    draw_glass_card(rt, rect, 9.0, c1, c2, false);
    draw_text(rt, fmt, glyph, rect, color(0.95, 0.98, 1.0, 1.0));
}

unsafe fn draw_glass_switch(
    rt: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    rect: RectF,
    on: bool,
    label: &str,
) {
    let track = RectF::new(rect.x, rect.y + (rect.h - 20.0) * 0.5, 36.0, 20.0);
    let (c1, c2) = if on {
        (color(0.10, 0.72, 0.96, 0.85), color(0.26, 0.52, 0.96, 0.80))
    } else {
        (color(1.0, 1.0, 1.0, 0.14), color(1.0, 1.0, 1.0, 0.07))
    };
    draw_glass_card(rt, track, 10.0, c1, c2, on);

    let knob_x = if on { track.right() - 10.0 } else { track.x + 10.0 };
    if let Ok(kb) = solid(rt, color(1.0, 1.0, 1.0, 0.96)) {
        rt.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE {
                point: D2D_POINT_2F { x: knob_x, y: track.y + 10.0 },
                radiusX: 7.0,
                radiusY: 7.0,
            },
            &kb,
        );
    }

    draw_text(
        rt,
        fmt,
        label,
        RectF::new(track.right() + 9.0, rect.y + 4.0, rect.w - 46.0, rect.h - 4.0),
        color(0.86, 0.92, 0.99, 0.94),
    );
}

unsafe fn draw_text(
    rt: &ID2D1DCRenderTarget,
    fmt: &IDWriteTextFormat,
    text: &str,
    rect: RectF,
    c: D2D1_COLOR_F,
) {
    let wide: Vec<u16> = text.encode_utf16().collect();
    if let Ok(brush) = solid(rt, c) {
        rt.DrawText(
            &wide,
            fmt,
            &rect.to_d2d(),
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
}

unsafe fn make_format(
    dwrite: &IDWriteFactory,
    family: &str,
    size: f32,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    centered: bool,
    wrap: bool,
) -> Result<IDWriteTextFormat, String> {
    let fam_w = to_wide(family);
    let loc_w = to_wide("tr-TR");
    let fmt = dwrite
        .CreateTextFormat(
            PCWSTR(fam_w.as_ptr()),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            PCWSTR(loc_w.as_ptr()),
        )
        .map_err(|e| format!("Font oluşturulamadı: {e}"))?;

    let _ = fmt.SetTextAlignment(if centered {
        DWRITE_TEXT_ALIGNMENT_CENTER
    } else {
        DWRITE_TEXT_ALIGNMENT_LEADING
    });
    let _ = fmt.SetParagraphAlignment(if centered {
        DWRITE_PARAGRAPH_ALIGNMENT_CENTER
    } else {
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR
    });
    let _ = fmt.SetWordWrapping(if wrap {
        DWRITE_WORD_WRAPPING_WRAP
    } else {
        DWRITE_WORD_WRAPPING_NO_WRAP
    });
    Ok(fmt)
}

unsafe fn make_layout(
    dwrite: &IDWriteFactory,
    fmt: &IDWriteTextFormat,
    text: &str,
    max_w: f32,
    max_h: f32,
) -> windows::core::Result<IDWriteTextLayout> {
    let wide: Vec<u16> = text.encode_utf16().collect();
    dwrite.CreateTextLayout(&wide, fmt, max_w, max_h)
}

fn char_idx_to_utf16_offset(s: &str, char_idx: usize) -> usize {
    s.chars().take(char_idx).map(|c| c.len_utf16()).sum()
}

fn utf16_offset_to_char_idx(s: &str, utf16_pos: usize) -> usize {
    let mut u16_acc = 0usize;
    let mut chars = 0usize;
    for ch in s.chars() {
        let len = ch.len_utf16();
        if u16_acc + len > utf16_pos {
            break;
        }
        u16_acc += len;
        chars += 1;
    }
    chars
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}
