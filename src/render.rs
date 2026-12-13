// Renderer Direct2D + DirectWrite untuk window layered (per-pixel alpha).
//
// Cara kerja: Direct2D menggambar ke bitmap (DIB) milik sebuah memory DC lewat
// "DC render target", lalu hasilnya didorong ke layar dengan UpdateLayeredWindow.
// DIB dan semua resource dibuat SEKALI di new(), bukan tiap frame.

use std::cell::Cell;
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory,
    ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory,
    IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Result, w};

use crate::state::KEY_COUNT;

// Ukuran & posisi window (nanti dari config).
pub const WIN_X: i32 = 1350;
pub const WIN_Y: i32 = 875;
pub const WIN_W: i32 = 360;
pub const WIN_H: i32 = 150;

const KEY_SIZE: f32 = 70.0;
const KEY_GAP: f32 = 15.0;
const KEY_LEFT: f32 = 15.0;
const KEY_TOP: f32 = 40.0;

/// Data satu tombol untuk digambar.
pub struct KeyView {
    pub label: &'static str,
    pub color: (f32, f32, f32),
    pub level: f32,
    pub count: u32,
}

/// Semua yang dibutuhkan untuk menggambar satu frame.
pub struct Frame {
    pub keys: [KeyView; KEY_COUNT],
    pub kps: u32,
    pub max_kps: u32,
}

pub struct Renderer {
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    fmt_label: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    mem_dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    // statistik untuk --stats
    frames: Cell<u32>,
    spent: Cell<Duration>,
}

fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn rect(l: f32, t: f32, r: f32, b: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: l,
        top: t,
        right: r,
        bottom: b,
    }
}

impl Renderer {
    pub unsafe fn new(software: bool) -> Result<Self> {
        unsafe {
            // 1) Memory DC + DIB 32-bit (tempat Direct2D menggambar)
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            ReleaseDC(None, screen_dc);

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: WIN_W,
                    biHeight: -WIN_H,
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

            // 2) Direct2D render target yang menempel ke memory DC tadi
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: if software {
                    D2D1_RENDER_TARGET_TYPE_SOFTWARE
                } else {
                    D2D1_RENDER_TARGET_TYPE_DEFAULT
                },
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0, // 1 satuan = 1 piksel
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let rt = factory.CreateDCRenderTarget(&props)?;
            rt.BindDC(
                mem_dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: WIN_W,
                    bottom: WIN_H,
                },
            )?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&rgba(1.0, 1.0, 1.0, 1.0), None)?;

            // 3) Font (DirectWrite)
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let fmt_label = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                28.0,
                w!("en-us"),
            )?;
            let fmt_small = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                15.0,
                w!("en-us"),
            )?;
            for fmt in [&fmt_label, &fmt_small] {
                fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            }

            Ok(Self {
                rt,
                brush,
                fmt_label,
                fmt_small,
                mem_dc,
                bmp,
                old,
                frames: Cell::new(0),
                spent: Cell::new(Duration::ZERO),
            })
        }
    }

    unsafe fn text(&self, s: &str, fmt: &IDWriteTextFormat, area: D2D_RECT_F) {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            self.rt.DrawText(
                &wide,
                fmt,
                &area,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }

    /// Ambil dan reset statistik: (jumlah frame, rata-rata ms per frame).
    pub fn take_stats(&self) -> (u32, f32) {
        let n = self.frames.replace(0);
        let total = self.spent.replace(Duration::ZERO);
        let avg = if n > 0 {
            total.as_secs_f32() * 1000.0 / n as f32
        } else {
            0.0
        };
        (n, avg)
    }

    pub unsafe fn render(&self, hwnd: HWND, frame: &Frame) -> Result<()> {
        let t0 = Instant::now();
        let result = unsafe { self.render_inner(hwnd, frame) };
        self.frames.set(self.frames.get() + 1);
        self.spent.set(self.spent.get() + t0.elapsed());
        result
    }

    unsafe fn render_inner(&self, hwnd: HWND, frame: &Frame) -> Result<()> {
        unsafe {
            let rt = &self.rt;
            rt.BeginDraw();
            rt.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0))); // transparan penuh

            // Baris KPS di atas
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.9));
            let line = format!("KPS {}    MAX {}", frame.kps, frame.max_kps);
            self.text(&line, &self.fmt_small, rect(0.0, 6.0, WIN_W as f32, 34.0));

            // Tombol
            for (i, k) in frame.keys.iter().enumerate() {
                let x = KEY_LEFT + i as f32 * (KEY_SIZE + KEY_GAP);
                let cx = x + KEY_SIZE / 2.0;
                let cy = KEY_TOP + KEY_SIZE / 2.0;
                let lv = k.level;

                // Glow di belakang tombol, membesar dan menguat saat ditekan
                if lv > 0.01 {
                    let half = KEY_SIZE / 2.0 + 6.0 * lv;
                    self.brush
                        .SetColor(&rgba(k.color.0, k.color.1, k.color.2, 0.30 * lv));
                    rt.FillRoundedRectangle(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(cx - half, cy - half, cx + half, cy + half),
                            radiusX: 16.0,
                            radiusY: 16.0,
                        },
                        &self.brush,
                    );
                }

                // Badan tombol: mengecil sedikit, makin solid dan terang saat ditekan
                let half = KEY_SIZE / 2.0 * (1.0 - 0.08 * lv);
                let mix = 0.25 * lv; // campur ke putih
                self.brush.SetColor(&rgba(
                    k.color.0 + (1.0 - k.color.0) * mix,
                    k.color.1 + (1.0 - k.color.1) * mix,
                    k.color.2 + (1.0 - k.color.2) * mix,
                    0.45 + 0.55 * lv,
                ));
                rt.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(cx - half, cy - half, cx + half, cy + half),
                        radiusX: 12.0,
                        radiusY: 12.0,
                    },
                    &self.brush,
                );

                // Label tombol
                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.95));
                self.text(
                    k.label,
                    &self.fmt_label,
                    rect(
                        cx - KEY_SIZE / 2.0,
                        cy - KEY_SIZE / 2.0,
                        cx + KEY_SIZE / 2.0,
                        cy + KEY_SIZE / 2.0,
                    ),
                );

                // Hitungan tekan di bawah tombol
                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.8));
                self.text(
                    &k.count.to_string(),
                    &self.fmt_small,
                    rect(
                        x,
                        KEY_TOP + KEY_SIZE + 4.0,
                        x + KEY_SIZE,
                        KEY_TOP + KEY_SIZE + 28.0,
                    ),
                );
            }

            rt.EndDraw(None, None)?;

            // Dorong hasilnya ke window layered
            let screen_dc = GetDC(None);
            let dst = POINT { x: WIN_X, y: WIN_Y };
            let src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: WIN_W,
                cy: WIN_H,
            };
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
                Some(self.mem_dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            ReleaseDC(None, screen_dc);
            result
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old);
            let _ = DeleteObject(self.bmp.into());
            let _ = DeleteDC(self.mem_dc);
        }
    }
}
