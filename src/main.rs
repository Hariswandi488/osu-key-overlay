// M3.1 — Overlay Direct2D: tombol beranimasi, hitungan tekan, KPS.
// Tombol: Z X . /     Keluar: Ctrl+Alt+Q (atau Ctrl+C di terminal).
//
// Opsi pengukuran:
//   --stats  cetak FPS dan rata-rata waktu render tiap detik
//   --soft   pakai renderer Direct2D software (bandingkan dengan default)

mod input;
mod render;
mod state;

use std::cell::{Cell, RefCell};
use std::time::Instant;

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
    LoadCursorW, MSG, PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SetTimer, ShowWindow,
    TranslateMessage, WM_DESTROY, WM_HOTKEY, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result, w};

use render::{Frame, KeyView, Renderer, WIN_H, WIN_W, WIN_X, WIN_Y};
use state::{AppState, KEY_COUNT};

const HOTKEY_ID: i32 = 1;
const TIMER_ID: usize = 1;
const STATS_TIMER_ID: usize = 2;
const FRAME_MS: u32 = 16; // ~60 FPS, hanya jalan saat ada animasi/KPS aktif

// Tombol yang dipantau (sementara hardcode; nanti dari config.toml di M4).
const KEY_VKS: [u32; KEY_COUNT] = [0x5A, 0x58, 0xBE, 0xBF]; // Z X . /
const KEY_LABELS: [&str; KEY_COUNT] = ["Z", "X", ".", "/"];
const KEY_COLORS: [(f32, f32, f32); KEY_COUNT] = [
    (1.00, 0.41, 0.71), // pink
    (0.39, 0.78, 1.00), // biru
    (0.39, 0.78, 1.00), // biru
    (1.00, 0.41, 0.71), // pink
];

thread_local! {
    static APP: RefCell<AppState> = RefCell::new(AppState::new());
    static RENDERER: RefCell<Option<Renderer>> = const { RefCell::new(None) };
    static STATS_ON: Cell<bool> = const { Cell::new(false) };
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
            input::WM_APP_KEY => {
                on_key(hwnd, wparam.0 as u32, lparam.0 != 0);
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == STATS_TIMER_ID {
                    print_stats();
                } else {
                    on_timer(hwnd);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Tombol ditekan/dilepas.
unsafe fn on_key(hwnd: HWND, vk: u32, pressed: bool) {
    let Some(i) = KEY_VKS.iter().position(|&k| k == vk) else {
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

    if start_timer {
        unsafe { SetTimer(Some(hwnd), TIMER_ID, FRAME_MS, None) };
    }
    redraw(hwnd);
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
    let frame = APP.with_borrow(|app| Frame {
        keys: std::array::from_fn(|i| KeyView {
            label: KEY_LABELS[i],
            color: KEY_COLORS[i],
            level: app.keys[i].level,
            count: app.keys[i].count,
        }),
        kps: app.kps(),
        max_kps: app.max_kps,
    });
    RENDERER.with_borrow(|r| {
        if let Some(r) = r
            && let Err(e) = unsafe { r.render(hwnd, &frame) }
        {
            eprintln!("[render] gagal: {e}");
        }
    });
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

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

        let ex_style =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let hwnd = CreateWindowExW(
            ex_style,
            class_name,
            w!("KeyOverlay"),
            WS_POPUP,
            WIN_X,
            WIN_Y,
            WIN_W,
            WIN_H,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;

        let args: Vec<String> = std::env::args().collect();
        let software = args.iter().any(|a| a == "--soft");
        let stats = args.iter().any(|a| a == "--stats");

        RENDERER.set(Some(Renderer::new(software)?));
        println!(
            "Renderer: {}",
            if software {
                "Direct2D software"
            } else {
                "Direct2D default"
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

        if stats {
            STATS_ON.set(true);
            SetTimer(Some(hwnd), STATS_TIMER_ID, 1000, None);
        }

        input::start(hwnd);
        println!("Overlay jalan. Tombol: Z X . /   Keluar: Ctrl+Alt+Q");

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        RENDERER.set(None); // lepas resource D2D/GDI sebelum keluar
    }
    Ok(())
}
