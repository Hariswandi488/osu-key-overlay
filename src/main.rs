// M2 — Overlay + input Raw Input (D F J K).
// Keluar: tekan Ctrl+Alt+Q (atau Ctrl+C di terminal).

mod input;

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    ReleaseDC, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, IDC_ARROW, LoadCursorW, MSG,
    PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage,
    ULW_ALPHA, UpdateLayeredWindow, WM_DESTROY, WM_HOTKEY, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result, w};

const WIN_X: i32 = 100;
const WIN_Y: i32 = 100;
const WIN_W: i32 = 360;
const WIN_H: i32 = 120;
const HOTKEY_ID: i32 = 1;

// Tombol yang dipantau (sementara hardcode; nanti dari config.toml di M4).
const KEY_COUNT: usize = 4;
const KEY_VKS: [u32; KEY_COUNT] = [0x44, 0x46, 0x4A, 0x4B]; // D F J K
const KEY_NAMES: [&str; KEY_COUNT] = ["D", "F", "J", "K"];

thread_local! {
    static PRESSED: Cell<[bool; KEY_COUNT]> = const { Cell::new([false; KEY_COUNT]) };
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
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
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Dipanggil tiap ada tombol ditekan/dilepas. Gambar ulang HANYA kalau status berubah.
unsafe fn on_key(hwnd: HWND, vk: u32, pressed: bool) {
    let Some(i) = KEY_VKS.iter().position(|&k| k == vk) else {
        return; // bukan tombol yang dipantau
    };
    let mut state = PRESSED.get();
    if state[i] == pressed {
        return; // auto-repeat saat tombol ditahan: abaikan
    }
    state[i] = pressed;
    PRESSED.set(state);

    println!("{} {}", KEY_NAMES[i], if pressed { "DOWN" } else { "UP" });
    unsafe {
        let _ = present(hwnd, &state);
    }
}

/// Tulis satu piksel BGRA dengan alpha "premultiplied" (wajib untuk UpdateLayeredWindow).
fn premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let af = a as u32;
    let pr = (r as u32 * af) / 255;
    let pg = (g as u32 * af) / 255;
    let pb = (b as u32 * af) / 255;
    (af << 24) | (pr << 16) | (pg << 8) | pb
}

/// Apakah titik (px, py) ada di dalam kotak bersudut membulat?
fn in_rounded_rect(px: i32, py: i32, x: i32, y: i32, w: i32, h: i32, r: i32) -> bool {
    if px < x || py < y || px >= x + w || py >= y + h {
        return false;
    }
    let cx = if px < x + r { x + r } else if px >= x + w - r { x + w - r - 1 } else { px };
    let cy = if py < y + r { y + r } else if py >= y + h - r { y + h - r - 1 } else { py };
    let (dx, dy) = (px - cx, py - cy);
    dx * dx + dy * dy <= r * r
}

fn paint(pixels: &mut [u32], pressed: &[bool; KEY_COUNT]) {
    pixels.fill(0); // transparan penuh

    // 4 "tombol" contoh (D F J K) hanya untuk membuktikan transparansi bekerja
    let colors: [(u8, u8, u8); 4] = [(255, 105, 180), (100, 200, 255), (100, 200, 255), (255, 105, 180)];
    let (size, gap, left, top) = (70, 15, 15, 25);
    for (i, (r, g, b)) in colors.iter().enumerate() {
        let x = left + i as i32 * (size + gap);
        // Ditekan = lebih terang dan solid; dilepas = redup/transparan.
        let px = if pressed[i] {
            premul(r.saturating_add(60), g.saturating_add(60), b.saturating_add(60), 255)
        } else {
            premul(*r, *g, *b, 120)
        };
        for yy in top..top + size {
            for xx in x..x + size {
                if in_rounded_rect(xx, yy, x, top, size, size, 12) {
                    pixels[(yy * WIN_W + xx) as usize] = px;
                }
            }
        }
    }
}

unsafe fn present(hwnd: HWND, pressed: &[bool; KEY_COUNT]) -> Result<()> {
    unsafe {
        let screen_dc = GetDC(None);
        let mem_dc = CreateCompatibleDC(Some(screen_dc));

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: WIN_W,
                biHeight: -WIN_H, // negatif = baris pertama di atas
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = null_mut();
        let bmp = CreateDIBSection(Some(mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let old = SelectObject(mem_dc, bmp.into());

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (WIN_W * WIN_H) as usize);
        paint(pixels, pressed);

        let dst = POINT { x: WIN_X, y: WIN_Y };
        let src = POINT { x: 0, y: 0 };
        let size = SIZE { cx: WIN_W, cy: WIN_H };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let result = UpdateLayeredWindow(
            hwnd,
            Some(screen_dc),
            Some(&dst),
            Some(&size),
            Some(mem_dc),
            Some(&src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );

        SelectObject(mem_dc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem_dc);
        ReleaseDC(None, screen_dc);
        result
    }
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

        let ex_style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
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

        present(hwnd, &[false; KEY_COUNT])?;
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // Tombol keluar: Ctrl+Alt+Q
        RegisterHotKey(Some(hwnd), HOTKEY_ID, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, 'Q' as u32)?;

        input::start(hwnd);

        println!("Overlay jalan. Tekan D F J K untuk tes. Ctrl+Alt+Q untuk keluar.");

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
