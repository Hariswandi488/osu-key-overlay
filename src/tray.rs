// Ikon system tray + menu klik. Ringan: cuma API shell bawaan Windows.

use std::path::Path;

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetCursorPos, IDI_APPLICATION, LoadIconW,
    MF_SEPARATOR, MF_STRING, PostMessageW, SW_SHOWNORMAL, SetForegroundWindow, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, WM_APP, WM_NULL,
};
use windows::core::{HSTRING, PCWSTR, w};

/// Pesan dari ikon tray ke window overlay (lparam = pesan mouse).
pub const WM_TRAY: u32 = WM_APP + 2;
pub const WM_LBUTTONUP: isize = 0x0202;
pub const WM_RBUTTONUP: isize = 0x0205;

pub const CMD_OPEN_CONFIG: u32 = 1001;
pub const CMD_OPEN_FOLDER: u32 = 1002;
pub const CMD_TOGGLE: u32 = 1003;
pub const CMD_QUIT: u32 = 1004;

const ICON_ID: u32 = 1;

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        ..Default::default()
    };
    for (dst, src) in nid.szTip.iter_mut().zip("osu key overlay".encode_utf16()) {
        *dst = src;
    }
    nid
}

pub fn add(hwnd: HWND) {
    unsafe {
        let mut nid = icon_data(hwnd);
        if let Ok(icon) = LoadIconW(None, IDI_APPLICATION) {
            nid.hIcon = icon;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn remove(hwnd: HWND) {
    unsafe {
        let nid = icon_data(hwnd);
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

/// Tampilkan menu di posisi kursor. Return id perintah yang dipilih (None kalau batal).
pub fn show_menu(hwnd: HWND, overlay_visible: bool) -> Option<u32> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPEN_CONFIG as usize,
            w!("Buka config.toml (Notepad)"),
        );
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            CMD_OPEN_FOLDER as usize,
            w!("Buka folder config"),
        );
        let toggle = if overlay_visible {
            w!("Sembunyikan overlay")
        } else {
            w!("Tampilkan overlay")
        };
        let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE as usize, toggle);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT as usize, w!("Keluar"));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Wajib supaya menu tertutup sendiri saat klik di luar menu.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, Default::default(), Default::default());
        let _ = DestroyMenu(menu);

        (cmd.0 > 0).then_some(cmd.0 as u32)
    }
}

fn absolute(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// Buka config.toml di Notepad (ringan, tidak perlu VS Code).
pub fn open_config(path: &Path) {
    let arg = HSTRING::from(format!("\"{}\"", absolute(path)));
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("notepad.exe"),
            &arg,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Buka folder config di Explorer, file-nya langsung terpilih.
pub fn open_folder(path: &Path) {
    let arg = HSTRING::from(format!("/select,\"{}\"", absolute(path)));
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            &arg,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
