use crate::clipboard::{read_text_from_clipboard, write_text_to_clipboard};
use crate::expander::{expand_template, find_matching_snippet};
use crate::storage::Snippet;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, SendInput, ToUnicodeEx, INPUT, INPUT_0,
    INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_BACK,
    VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_LSHIFT,
    VK_LWIN, VK_MENU, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RSHIFT, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WH_KEYBOARD_LL, WM_APP,
    WM_KEYDOWN, WM_SYSKEYDOWN,
};

pub const WM_EXPANSION_FIRED: u32 = WM_APP + 301;
pub const WM_TOGGLE_WINDOW: u32 = WM_APP + 302;

static TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static ENGINE_ENABLED: AtomicBool = AtomicBool::new(true);
static EXPANDING: AtomicBool = AtomicBool::new(false);

struct HookShared {
    snippets: Vec<Snippet>,
    buffer: String,
}

static SHARED: OnceLock<Mutex<HookShared>> = OnceLock::new();

fn shared() -> &'static Mutex<HookShared> {
    SHARED.get_or_init(|| {
        Mutex::new(HookShared {
            snippets: Vec::new(),
            buffer: String::with_capacity(128),
        })
    })
}

pub fn sync_snippets(snippets: &[Snippet], enabled: bool) {
    ENGINE_ENABLED.store(enabled, Ordering::Relaxed);
    if let Ok(mut guard) = shared().lock() {
        guard.snippets = snippets.to_vec();
        guard.buffer.clear();
    }
}

pub fn set_engine_enabled(enabled: bool) {
    ENGINE_ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        clear_buffer();
    }
}

pub fn clear_buffer() {
    if let Ok(mut guard) = shared().lock() {
        guard.buffer.clear();
    }
}

pub struct KeyboardHook {
    hhook: HHOOK,
}

impl KeyboardHook {
    pub fn install(target_hwnd: HWND) -> Result<Self, String> {
        TARGET_HWND.store(target_hwnd.0 as isize, Ordering::SeqCst);
        unsafe {
            let hhook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ll_keyboard_proc), None, 0)
                .map_err(|e| format!("Klavye kancası kurulamadı: {e}"))?;
            Ok(Self { hhook })
        }
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        if !self.hhook.is_invalid() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.hhook);
            }
        }
    }
}

#[inline]
unsafe fn is_down(vk: VIRTUAL_KEY) -> bool {
    (GetAsyncKeyState(vk.0 as i32) as u16 & 0x8000) != 0
}

unsafe fn decode_typed_chars(vk: u32, scan: u32) -> Option<String> {
    let mut kbd_state = [0u8; 256];
    if is_down(VK_SHIFT) || is_down(VK_LSHIFT) || is_down(VK_RSHIFT) {
        kbd_state[VK_SHIFT.0 as usize] = 0x80;
    }
    if (GetKeyState(VK_CAPITAL.0 as i32) & 1) != 0 {
        kbd_state[VK_CAPITAL.0 as usize] = 0x01;
    }
    // Support AltGr (Ctrl + RightAlt) characters like @, €, {, }, [, ], \ on Turkish Q/F keyboards
    if is_down(VK_CONTROL) && is_down(VK_MENU) {
        kbd_state[VK_CONTROL.0 as usize] = 0x80;
        kbd_state[VK_MENU.0 as usize] = 0x80;
    }

    let fg = GetForegroundWindow();
    let tid = GetWindowThreadProcessId(fg, None);
    let hkl = GetKeyboardLayout(tid);

    let mut buf = [0u16; 8];
    // Flag 0x4 (Windows 10 1607+): do not modify active dead-key state
    let res = ToUnicodeEx(vk, scan, &kbd_state, &mut buf, 0x4, hkl);
    if res > 0 {
        let s = String::from_utf16_lossy(&buf[..res as usize]);
        if !s.is_empty() && !s.chars().any(|c| c.is_control()) {
            return Some(s);
        }
    }
    None
}

unsafe extern "system" fn ll_keyboard_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && (wparam.0 as u32 == WM_KEYDOWN || wparam.0 as u32 == WM_SYSKEYDOWN) {
        let kb = &*(lparam.0 as *const KBDLLHOOKSTRUCT);

        // Ignore our own injected keys
        if (kb.flags.0 & LLKHF_INJECTED.0) != 0 || EXPANDING.load(Ordering::Relaxed) {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        let vk = VIRTUAL_KEY(kb.vkCode as u16);
        let ctrl = is_down(VK_CONTROL);
        let alt = is_down(VK_MENU);
        let win = is_down(VK_LWIN) || is_down(VK_RWIN);

        // Global shortcut: Ctrl + Alt + Space toggles GlassType window
        if vk == VK_SPACE && ctrl && alt && !win {
            let raw = TARGET_HWND.load(Ordering::SeqCst);
            if raw != 0 {
                let _ = PostMessageW(
                    HWND(raw as *mut _),
                    WM_TOGGLE_WINDOW,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
            return LRESULT(1);
        }

        if !ENGINE_ENABLED.load(Ordering::Relaxed) {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        // Do not auto-expand while user is editing snippets inside GlassType's own window!
        let own_hwnd = TARGET_HWND.load(Ordering::SeqCst);
        let fg = GetForegroundWindow();
        if own_hwnd != 0 && fg.0 as isize == own_hwnd {
            clear_buffer();
            return CallNextHookEx(None, code, wparam, lparam);
        }

        // Reset rolling buffer on navigation or shortcut combos (except AltGr = Ctrl+Alt)
        let is_altgr = ctrl && alt;
        if win || (ctrl && !alt) || (alt && !ctrl) {
            clear_buffer();
            return CallNextHookEx(None, code, wparam, lparam);
        }

        if matches!(
            vk,
            VK_RETURN
                | VK_TAB
                | VK_ESCAPE
                | VK_LEFT
                | VK_RIGHT
                | VK_UP
                | VK_DOWN
                | VK_HOME
                | VK_END
                | VK_PRIOR
                | VK_NEXT
                | VK_DELETE
        ) {
            clear_buffer();
            return CallNextHookEx(None, code, wparam, lparam);
        }

        if vk == VK_BACK {
            if let Ok(mut guard) = shared().lock() {
                guard.buffer.pop();
            }
            return CallNextHookEx(None, code, wparam, lparam);
        }

        // Skip pure modifier keys
        if is_modifier_vk(vk) {
            return CallNextHookEx(None, code, wparam, lparam);
        }

        // Decode actual character using foreground app's Turkish/English keyboard layout
        let _ = is_altgr;
        if let Some(typed) = decode_typed_chars(kb.vkCode, kb.scanCode) {
            let matched: Option<(u64, usize, String)> = {
                if let Ok(mut guard) = shared().lock() {
                    guard.buffer.push_str(&typed);
                    // Keep last 64 chars
                    while guard.buffer.chars().count() > 64 {
                        if let Some((idx, _)) = guard.buffer.char_indices().nth(1) {
                            guard.buffer.drain(..idx);
                        } else {
                            break;
                        }
                    }

                    if let Some(snip) = find_matching_snippet(&guard.buffer, &guard.snippets) {
                        let id = snip.id;
                        let trigger_len = snip.trigger.chars().count();
                        let template = snip.content.clone();
                        guard.buffer.clear();
                        Some((id, trigger_len, template))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };

            if let Some((snippet_id, trigger_len, template)) = matched {
                // Swallow the final trigger keystroke so we only erase (trigger_len - 1) chars!
                let backspaces = trigger_len.saturating_sub(1);
                let target_raw = TARGET_HWND.load(Ordering::SeqCst);
                EXPANDING.store(true, Ordering::SeqCst);

                std::thread::spawn(move || {
                    let expanded = expand_template(&template, None);
                    let inserted_chars = expanded.text.chars().count();
                    inject_expansion(backspaces, &expanded.text, expanded.cursor_left_steps);
                    EXPANDING.store(false, Ordering::SeqCst);

                    if target_raw != 0 {
                        let saved = inserted_chars.saturating_sub(trigger_len);
                        unsafe {
                            let _ = PostMessageW(
                                HWND(target_raw as *mut _),
                                WM_EXPANSION_FIRED,
                                WPARAM(snippet_id as usize),
                                LPARAM(saved as isize),
                            );
                        }
                    }
                });

                return LRESULT(1);
            }
        }
    }

    CallNextHookEx(None, code, wparam, lparam)
}

fn is_modifier_vk(vk: VIRTUAL_KEY) -> bool {
    matches!(
        vk.0,
        0x10 | 0x11 | 0x12 | 0xA0..=0xA5 | 0x5B | 0x5C | 0x14 | 0x90 | 0x91
    )
}

fn make_vk_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if key_up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn make_unicode_input(code_unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: code_unit,
                dwFlags: if key_up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Erases `backspaces` characters, injects `text`, and moves caret left by `cursor_left_steps`.
fn inject_expansion(backspaces: usize, text: &str, cursor_left_steps: usize) {
    // Tiny pause so the target app finishes processing the key state cleanly
    std::thread::sleep(std::time::Duration::from_millis(12));

    unsafe {
        // 1) Erase previously typed trigger characters
        if backspaces > 0 {
            let mut bs_inputs = Vec::with_capacity(backspaces * 2);
            for _ in 0..backspaces {
                bs_inputs.push(make_vk_input(VK_BACK, false));
                bs_inputs.push(make_vk_input(VK_BACK, true));
            }
            let _ = SendInput(&bs_inputs, std::mem::size_of::<INPUT>() as i32);
        }

        // 2) Inject text:
        //    - Single-line & short text -> direct KEYEVENTF_UNICODE (never touches clipboard!)
        //    - Multiline or long text   -> clipboard swap + Ctrl+V + restore original clipboard
        let has_newline = text.contains('\n') || text.contains('\r');
        let char_count = text.chars().count();

        if !has_newline && char_count <= 80 {
            let mut inputs = Vec::with_capacity(text.len() * 2);
            for unit in text.encode_utf16() {
                inputs.push(make_unicode_input(unit, false));
                inputs.push(make_unicode_input(unit, true));
            }
            if !inputs.is_empty() {
                let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
            }
        } else {
            let saved_clip = read_text_from_clipboard();
            let normalized = text.replace("\r\n", "\n").replace('\n', "\r\n");
            if write_text_to_clipboard(&normalized).is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(15));
                let paste = [
                    make_vk_input(VK_CONTROL, false),
                    make_vk_input(VK_V, false),
                    make_vk_input(VK_V, true),
                    make_vk_input(VK_CONTROL, true),
                ];
                let _ = SendInput(&paste, std::mem::size_of::<INPUT>() as i32);

                // Wait for target app to read clipboard, then restore previous clipboard text
                if let Some(prev) = saved_clip {
                    std::thread::sleep(std::time::Duration::from_millis(110));
                    let _ = write_text_to_clipboard(&prev);
                }
            }
        }

        // 3) Move cursor back if `{cursor}` marker was present
        if cursor_left_steps > 0 {
            std::thread::sleep(std::time::Duration::from_millis(15));
            let mut lefts = Vec::with_capacity(cursor_left_steps * 2);
            for _ in 0..cursor_left_steps {
                lefts.push(make_vk_input(VK_LEFT, false));
                lefts.push(make_vk_input(VK_LEFT, true));
            }
            let _ = SendInput(&lefts, std::mem::size_of::<INPUT>() as i32);
        }
    }
}
