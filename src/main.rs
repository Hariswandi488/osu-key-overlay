// M4.1 — Config (config.toml), posisi custom, hot-reload, Mode OBS, menu system tray.
// Keluar: Ctrl+Alt+Q (atau Ctrl+C di terminal).
//
// Opsi pengukuran:
//   --stats  cetak FPS dan rata-rata waktu render tiap detik
//   --soft   pakai renderer Direct2D software (bandingkan dengan default)

mod config;
mod input;
mod render;
mod state;
mod tray;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, IDC_ARROW, KillTimer,
    LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOWNOACTIVATE, SetTimer,
    ShowWindow, TranslateMessage, WM_DESTROY, WM_HOTKEY, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result, w};

use config::Resolved;
use render::{Frame, KeyView, Layout, Renderer};
use state::AppState;

const HOTKEY_ID: i32 = 1;
const TIMER_ID: usize = 1;
const STATS_TIMER_ID: usize = 2;
const CONFIG_TIMER_ID: usize = 3;
const FRAME_MS: u32 = 16; // ~60 FPS, hanya jalan saat ada animasi/KPS aktif
const CONFIG_CHECK_MS: u32 = 1000;

thread_local! {
    static APP: RefCell<AppState> = RefCell::new(AppState::new(0));
    static CFG: RefCell<Resolved> = RefCell::new(config::default_resolved());
    static CFG_PATH: RefCell<PathBuf> = const { RefCell::new(PathBuf::new()) };
    static CFG_MTIME: Cell<Option<SystemTime>> = const { Cell::new(None) };
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    // Frame terakhir yang sudah digambar: kalau frame baru identik, tidak perlu gambar ulang.
    static VISIBLE: Cell<bool> = const { Cell::new(true) };
    static LAST_FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) };
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_HOTKEY | WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            tray::WM_TRAY => {
                if matches!(lparam.0, tray::WM_LBUTTONUP | tray::WM_RBUTTONUP) {
                    on_tray_menu(hwnd);
                }
                LRESULT(0)
            }
            input::WM_APP_KEY => {
                on_key(hwnd, wparam.0 as u32, lparam.0 != 0);
                LRESULT(0)
            }
            WM_TIMER => {
                match wparam.0 {
                    STATS_TIMER_ID => print_stats(),
                    CONFIG_TIMER_ID => check_config(hwnd),
                    _ => on_timer(hwnd),
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Menu klik di ikon tray.
fn on_tray_menu(hwnd: HWND) {
    let Some(cmd) = tray::show_menu(hwnd, VISIBLE.get()) else {
        return;
    };
    let path = CFG_PATH.with_borrow(|p| p.clone());
    match cmd {
        tray::CMD_OPEN_CONFIG => tray::open_config(&path),
        tray::CMD_OPEN_FOLDER => tray::open_folder(&path),
        tray::CMD_TOGGLE => {
            let show = !VISIBLE.get();
            VISIBLE.set(show);
            unsafe {
                let _ = ShowWindow(hwnd, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
        tray::CMD_QUIT => unsafe { PostQuitMessage(0) },
        _ => {}
    }
}

/// Tombol ditekan/dilepas.
unsafe fn on_key(hwnd: HWND, vk: u32, pressed: bool) {
    let Some(i) = CFG.with_borrow(|c| c.keys.iter().position(|k| k.vk == vk)) else {
        return; // bukan tombol yang dipantau
    };
    let now = Instant::now();

    let (changed, start_timer) = APP.with_borrow_mut(|app| {
        let changed = app.key_event(i, pressed, now);
        let start = changed && !app.timer_on;
        if start {
            app.reset_clock(now);
            app.timer_on = true;
        }
        (changed, start)
    });
    if !changed {
        return; // auto-repeat saat tombol ditahan
    }

    // Kalau timer sudah jalan, frame berikutnya (<=16 ms lagi) otomatis memuat perubahan ini.
    // Gambar langsung hanya saat timer baru dinyalakan, supaya respons pertama tetap instan.
    if start_timer {
        unsafe { SetTimer(Some(hwnd), TIMER_ID, FRAME_MS, None) };
        redraw(hwnd);
    }
}

/// Satu frame animasi. Timer dimatikan sendiri kalau semuanya sudah diam (CPU ~0%).
unsafe fn on_timer(hwnd: HWND) {
    let still_active = APP.with_borrow_mut(|app| app.tick(Instant::now()));
    redraw(hwnd);
    if !still_active {
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_ID);
        }
        APP.with_borrow_mut(|app| app.timer_on = false);
    }
}

/// Cek config.toml tiap detik (murni baca waktu modifikasi file, hampir gratis).
fn check_config(hwnd: HWND) {
    let path = CFG_PATH.with_borrow(|p| p.clone());
    let Ok(mtime) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
        return;
    };
    if CFG_MTIME.get() == Some(mtime) {
        return;
    }
    CFG_MTIME.set(Some(mtime));

    let mut new = match config::load(&path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[config] ada kesalahan: {e}\n         (pengaturan lama tetap dipakai)");
            return;
        }
    };

    let mut need_restart: Vec<&str> = Vec::new();
    let changed = CFG.with_borrow_mut(|cur| {
        if new.key_size != cur.key_size || new.key_gap != cur.key_gap {
            need_restart.push("key_size/key_gap");
            new.key_size = cur.key_size;
            new.key_gap = cur.key_gap;
        }
        if new.obs_mode != cur.obs_mode {
            need_restart.push("obs_mode");
            new.obs_mode = cur.obs_mode;
        }
        if new.keys.len() != cur.keys.len() {
            need_restart.push("jumlah tombol");
            new.keys = cur.keys.clone();
        }
        let changed = *cur != new;
        if changed {
            *cur = new;
        }
        changed
    });

    if !need_restart.is_empty() {
        println!(
            "[config] perubahan ini butuh restart: {}",
            need_restart.join(", ")
        );
    }
    if changed {
        println!("[config] dimuat ulang");
        redraw(hwnd);
    }
}

fn print_stats() {
    RENDERER.with_borrow(|r| {
        if let Some(r) = r {
            let (frames, avg_ms) = r.take_stats();
            if frames > 0 {
                println!("[stats] {frames} frame/detik, rata-rata render {avg_ms:.2} ms");
            }
        }
    });
}

fn redraw(hwnd: HWND) {
    let frame = CFG.with_borrow(|cfg| {
        APP.with_borrow(|app| Frame {
            pos: (cfg.x, cfg.y),
            bg: cfg.obs_mode.then_some(cfg.obs_bg),
            keys: cfg
                .keys
                .iter()
                .zip(&app.keys)
                .map(|(k, s)| KeyView {
                    label: k.label.clone(),
                    color: k.color,
                    level: s.level,
                    count: s.count,
                })
                .collect(),
            kps: app.kps(),
            max_kps: app.max_kps,
        })
    });

    let unchanged = LAST_FRAME.with_borrow(|last| last.as_ref() == Some(&frame));
    if unchanged {
        return; // tidak ada yang berubah secara visual
    }
    RENDERER.with_borrow(|r| {
        if let Some(r) = r {
            match unsafe { r.render(hwnd, &frame) } {
                Ok(()) => LAST_FRAME.set(Some(frame)),
                Err(e) => {
                    eprintln!("[render] gagal: {e}");
                    LAST_FRAME.set(None);
                }
            }
        }
    });
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let args: Vec<String> = std::env::args().collect();
        let software = args.iter().any(|a| a == "--soft");
        let stats = args.iter().any(|a| a == "--stats");

        // --- Config ---
        let cfg_path = config::locate();
        let resolved = match config::load(&cfg_path) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[config] {e}\n         Memakai pengaturan default.");
                config::default_resolved()
            }
        };
        println!("Config: {}", cfg_path.display());
        CFG_MTIME.set(std::fs::metadata(&cfg_path).and_then(|m| m.modified()).ok());
        CFG_PATH.set(cfg_path);
        CFG.set(resolved.clone());
        APP.set(AppState::new(resolved.keys.len()));

        let layout = Layout::new(resolved.key_size, resolved.key_gap, resolved.keys.len());

        // --- Window ---
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("OsuKeyOverlayWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&wc);

        // Mode normal: window "tool" (tidak muncul di taskbar).
        // Mode OBS: window biasa, supaya muncul di taskbar dan di daftar Window Capture OBS.
        let mut ex_style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
        if !resolved.obs_mode {
            ex_style |= WS_EX_TOOLWINDOW;
        }
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("KeyOverlay"),
            WS_POPUP,
            resolved.x,
            resolved.y,
            layout.win_w,
            layout.win_h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;

        RENDERER.set(Some(Renderer::new(software, layout, resolved.keys.len())?));
        println!(
            "Renderer: {}   Mode: {}",
            if software {
                "Direct2D software"
            } else {
                "Direct2D default"
            },
            if resolved.obs_mode {
                "OBS (window 'KeyOverlay', background solid)"
            } else {
                "transparan"
            }
        );
        redraw(hwnd); // gambar pertama
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // Tombol keluar: Ctrl+Alt+Q
        RegisterHotKey(
            Some(hwnd),
            HOTKEY_ID,
            MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
            'Q' as u32,
        )?;

        SetTimer(Some(hwnd), CONFIG_TIMER_ID, CONFIG_CHECK_MS, None);
        if stats {
            SetTimer(Some(hwnd), STATS_TIMER_ID, 1000, None);
        }

        tray::add(hwnd);
        input::start(hwnd);
        println!("Overlay jalan. Keluar: Ctrl+Alt+Q. Edit config.toml untuk mengubah pengaturan.");

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        tray::remove(hwnd);
        RENDERER.set(None); // lepas resource D2D/GDI sebelum keluar
    }
    Ok(())
}
