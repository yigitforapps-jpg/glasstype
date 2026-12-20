<div align="center">

# ✨ GlassType

**Ultra-fast ~368 KB pure Rust Windows Text Expander with a Direct2D Liquid Glass UI.**

<p>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Language-Rust-orange?style=for-the-badge&logo=rust&logoColor=white" alt="Rust" /></a>
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D6?style=for-the-badge&logo=windows&logoColor=white" alt="Windows" />
  <a href="https://github.com/yigitforapps-jpg/glasstype/releases"><img src="https://img.shields.io/badge/Portable%20EXE-~368%20KB-10B981?style=for-the-badge" alt="Size" /></a>
  <a href="https://github.com/yigitforapps-jpg/glasstype/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/yigitforapps-jpg/glasstype/ci.yml?style=for-the-badge&label=CI" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=for-the-badge" alt="MIT License" /></a>
  <a href="https://buymeacoffee.com/yegwt"><img src="https://img.shields.io/badge/Buy%20Me%20a%20Coffee-yegwt-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black" alt="Buy Me a Coffee" /></a>
</p>

*No Electron · No WebView · No external runtime · Single portable `.exe` · Works in every Windows app*

</div>

---

## ✨ Why GlassType?

Stop typing the same emails, IBANs, dates, signatures, addresses, and code snippets over and over. **GlassType** sits silently in your Windows system tray, listens with near-zero overhead via Win32 `WH_KEYBOARD_LL`, and expands short triggers like `;mail`, `;tarih`, `;iban`, or `;link` instantly inside **any application** (Chrome, Discord, WhatsApp, VS Code, Word, Notepad, terminals).

- ⚡ **~368 KB Single Binary:** Written in 100% pure Rust using only the official Microsoft `windows` crate — zero bloat, tiny RAM footprint.
- 🧊 **True Per-Pixel Liquid Glass UI:** Built with Direct2D + DirectWrite + `WS_EX_LAYERED` per-pixel alpha compositing so windows behind GlassType remain visible through the smoked glass — even if Windows Transparency Effects are turned off. Includes a 1-click glass mode switcher (**Liquid Glass / Ultra Transparent / Frosted Dark**).
- 🌍 **Full Unicode & Multi-Layout Support:** Uses `ToUnicodeEx` with the active foreground thread's keyboard layout (`Turkish Q/F`, `English US`, `AltGr`, emojis, accented characters).

---

## 🚀 Features

### 1. Instant System-Wide Text Expansion
- Type a short trigger anywhere and GlassType erases the trigger and injects your expanded text automatically.
- Automatically pauses self-expansion while you are editing triggers inside the GlassType window.
- **Smart Dual-Path Injection:**
  - **Short single-line snippets (≤80 chars):** Injected directly via `KEYEVENTF_UNICODE` without ever touching your clipboard.
  - **Long or multi-line snippets:** Swaps into the clipboard, fires `Ctrl+V` instantaneously, and restores your previous clipboard text automatically.

### 2. Dynamic Template Variables
Click any variable chip in the editor or type it directly into your snippet:

| Variable | Output Example | Description |
| :--- | :--- | :--- |
| `{date}` | `20.12.2026` | Current local date (`DD.MM.YYYY`) |
| `{iso}` | `2026-12-20` | ISO-8601 date (`YYYY-MM-DD`) |
| `{time}` | `03:15` | Current local time (`HH:MM`) |
| `{datetime}` | `20.12.2026 03:15` | Local date and time combined |
| `{weekday}` | `Pazar` | Current day of the week |
| `{clip}` | `https://...` | Inserts your current clipboard text |
| `{cursor}` | *(caret placed here)* | Moves the text cursor back to this exact spot after expansion |

### 3. Live Preview, Search, Categories & Telemetry
- Filter snippets instantly by search query or category (`All`, `General`, `Work`, `Code`, `Date`).
- See live variable evaluation in the **Live Preview** glass card while editing.
- Tracks total expansions and total characters saved automatically.

### 4. Tray-First Workflow & Auto-Start
- Closing the window minimizes it cleanly to the system tray while expansion stays active.
- Press **`Ctrl + Alt + Space`** from anywhere to summon or hide the GlassType window.
- One-click **Start with Windows** (`HKCU\...\Run`) toggle in both the UI footer and tray menu.

---

## ⌨️ Default Starter Snippets

On first launch, GlassType creates 10 ready-to-use snippets in `%APPDATA%\GlassType\snippets.json`:

| Trigger | Expansion | Category |
| :--- | :--- | :--- |
| `;tarih` | `{date}` | Tarih |
| `;saat` | `{time}` | Tarih |
| `;simdi` | `{datetime}` | Tarih |
| `;gun` | `{weekday}, {date}` | Tarih |
| `;mail` | `ad.soyad@ornek.com` | İş |
| `;iban` | `TR00 0000 0000 0000 0000 0000 00` | İş |
| `;imza` | Multi-line email signature + `{date}` | İş |
| `;link` | `[{cursor}]({clip})` | Kod |
| `;todo` | `// TODO ({iso}): {cursor}` | Kod |
| `;shrug` | `¯\_(ツ)_/¯` | Genel |

---

## 📦 Installation & Usage

### Pre-Built Portable Binary (Recommended)
1. Download `glasstype.exe` from the [Releases](https://github.com/yigitforapps-jpg/glasstype/releases) page.
2. Run `glasstype.exe` — no installer required.
3. Open Notepad, Discord, or your browser and type `;tarih` or `;shrug` to see it expand immediately!

### Build From Source
Requirements: **Windows 10/11** and **Rust** (`rustup` / `cargo`).

```powershell
git clone https://github.com/yigitforapps-jpg/glasstype.git
cd glasstype
cargo test
cargo build --release
```

The standalone portable binary is built at `target\release\glasstype.exe`.

---

## 🏗️ Architecture

```mermaid
flowchart LR
    Hook["hook.rs\nWH_KEYBOARD_LL + ToUnicodeEx"] -->|Match Trigger| Exp["expander.rs\nDynamic Variables & Cursor"]
    Exp -->|Unicode / Clipboard Swap| Send["SendInput\nTarget App"]
    Hook -->|WM_EXPANSION_FIRED| Main["main.rs\nSingle-Instance Loop"]
    Tray["tray.rs\nTray Menu & Startup"] --> Main
    Main --> UI["ui.rs\nDirect2D + DirectWrite\nLayered Liquid Glass"]
    UI <--> Store["storage.rs\nZero-Dep JSON Persistence"]
```

| Module | Responsibility |
| :--- | :--- |
| `src/main.rs` | Per-Monitor V2 DPI setup, single-instance guard, Win32 event loop |
| `src/hook.rs` | Global `WH_KEYBOARD_LL` hook, keyboard-layout decoding, `SendInput` & smart clipboard injection |
| `src/expander.rs` | Dynamic placeholder evaluation (`{date}`, `{time}`, `{clip}`, `{cursor}`) and longest-match trigger lookup |
| `src/ui.rs` | Hardware-composited `WS_EX_LAYERED` + Direct2D/DirectWrite Liquid Glass interface |
| `src/storage.rs` | Zero-dependency full-Unicode JSON serializer/parser (`%APPDATA%\GlassType\snippets.json`) |
| `src/clipboard.rs` | UTF-16 `CF_UNICODETEXT` clipboard reader and writer with retry guard |
| `src/tray.rs` | Programmatically generated ARGB tray icon, context menu, and Windows startup registry helper |

---

## ☕ Support

If GlassType saves you time and keystrokes every day, consider supporting further Windows utility development:

<a href="https://buymeacoffee.com/yegwt">
  <img src="https://img.shields.io/badge/Buy%20Me%20a%20Coffee-Support%20yegwt-FFDD00?style=for-the-badge&logo=buy-me-a-coffee&logoColor=black" alt="Buy Me a Coffee" />
</a>

---

## 📄 License

Licensed under the [MIT License](LICENSE).
