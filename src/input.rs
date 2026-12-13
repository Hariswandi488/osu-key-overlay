// M2 — Input lewat Raw Input, di thread sendiri.
//
// Kenapa Raw Input (bukan hook seperti library `keyboard` di Python)?
// - Pasif: cuma "mendengarkan", tidak berada di jalur input sistem,
//   jadi tidak bisa memperlambat atau menunda keyboard ke game.
// - RIDEV_INPUTSINK: tetap menerima tombol walau window ini tidak sedang fokus.
//
// Thread ini cuma meneruskan event ke window overlay lewat PostMessage (ringan).

use std::ffi::c_void;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RIDEV_INPUTSINK,
    RID_INPUT, RIM_TYPEKEYBOARD, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostMessageW,
    RegisterClassW, TranslateMessage, WM_APP, WM_INPUT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{Result, w};

/// Pesan kustom yang dikirim ke window overlay.
/// wparam = virtual-key code, lparam = 1 (ditekan) atau 0 (dilepas).
pub const WM_APP_KEY: u32 = WM_APP + 1;

/// Handle window overlay (disimpan sebagai angka supaya aman dipindah antar thread).
static TARGET: AtomicIsize = AtomicIsize::new(0);

const RI_KEY_BREAK_FLAG: u16 = 0x01;

pub fn start(target: HWND) {
    TARGET.store(target.0 as isize, Ordering::SeqCst);
    thread::spawn(|| {
        if let Err(e) = run() {
            eprintln!("[input] gagal: {e}");
        }
    });
}

fn run() -> Result<()> {
    unsafe {
        let hinstance = GetModuleHandleW(None)?;
        let class_name = w!("OsuKeyOverlayInput");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(input_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        // Window tersembunyi (tidak pernah di-show) khusus penerima WM_INPUT.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class_name,
            w!("KeyOverlayInput"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )?;

        let device = RAWINPUTDEVICE {
            usUsagePage: 0x01, // Generic Desktop
            usUsage: 0x06,     // Keyboard
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32)?;

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

unsafe extern "system" fn input_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_INPUT {
            handle_raw_input(lparam);
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

unsafe fn handle_raw_input(lparam: LPARAM) {
    unsafe {
        let mut raw: RAWINPUT = std::mem::zeroed();
        let mut size = size_of::<RAWINPUT>() as u32;

        let copied = GetRawInputData(
            HRAWINPUT(lparam.0 as *mut c_void),
            RID_INPUT,
            Some(&mut raw as *mut RAWINPUT as *mut c_void),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if copied == u32::MAX || raw.header.dwType != RIM_TYPEKEYBOARD.0 {
            return;
        }

        let kb = raw.data.keyboard;
        if kb.VKey == 0 || kb.VKey >= 0xFF {
            return; // event palsu/tidak relevan
        }
        let pressed = (kb.Flags & RI_KEY_BREAK_FLAG) == 0;

        let target = TARGET.load(Ordering::SeqCst);
        if target != 0 {
            let _ = PostMessageW(
                Some(HWND(target as *mut c_void)),
                WM_APP_KEY,
                WPARAM(kb.VKey as usize),
                LPARAM(pressed as isize),
            );
        }
    }
}
