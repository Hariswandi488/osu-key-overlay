// Renderer Direct2D + DirectWrite untuk window layered (per-pixel alpha).
//
// Cara kerja: Direct2D menggambar ke bitmap (DIB) milik sebuah memory DC lewat
// "DC render target", lalu hasilnya didorong ke layar dengan UpdateLayeredWindow.
// DIB dan semua resource dibuat SEKALI di new(), bukan tiap frame.

use std::cell::{Cell, RefCell};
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
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
    IDWriteTextLayout,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, HGDIOBJ, ReleaseDC, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow};
use windows::core::{Result, w};
use windows_numerics::Vector2;

/// Ukuran window dan posisi elemen, dihitung dari config.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub win_w: i32,
    pub win_h: i32,
    pub key_size: f32,
    pub key_gap: f32,
}

const MARGIN: f32 = 15.0;
const KEY_TOP: f32 = 40.0;

impl Layout {
    pub fn new(key_size: u32, key_gap: u32, key_count: usize) -> Self {
        let (size, gap, n) = (key_size as f32, key_gap as f32, key_count as f32);
        Self {
            win_w: (MARGIN * 2.0 + n * size + (n - 1.0) * gap).ceil() as i32,
            win_h: (KEY_TOP + size + 40.0).ceil() as i32,
            key_size: size,
            key_gap: gap,
        }
    }
}

/// Data satu tombol untuk digambar.
#[derive(Clone, PartialEq)]
pub struct KeyView {
    pub label: String,
    pub color: (f32, f32, f32),
    pub level: f32,
    pub count: u32,
}

/// Semua yang dibutuhkan untuk menggambar satu frame.
#[derive(Clone, PartialEq)]
pub struct Frame {
    /// Posisi window di layar.
    pub pos: (i32, i32),
    /// Kalau Some: isi background solid (Mode OBS), kalau None: transparan.
    pub bg: Option<(f32, f32, f32)>,
    pub keys: Vec<KeyView>,
    pub kps: u32,
    pub max_kps: u32,
}

pub struct Renderer {
    rt: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    fmt_label: IDWriteTextFormat,
    fmt_small: IDWriteTextFormat,
    dwrite: IDWriteFactory,
    layout: Layout,
    // Cache layout teks: membuat layout itu mahal, jadi cuma dibuat ulang kalau teksnya berubah.
    layout_labels: RefCell<Vec<Option<(String, IDWriteTextLayout)>>>,
    layout_counts: RefCell<Vec<Option<(u32, IDWriteTextLayout)>>>,
    layout_kps: RefCell<Option<((u32, u32), IDWriteTextLayout)>>,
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
    pub unsafe fn new(software: bool, layout: Layout, key_count: usize) -> Result<Self> {
        unsafe {
            // 1) Memory DC + DIB 32-bit (tempat Direct2D menggambar)
            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            ReleaseDC(None, screen_dc);

            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: layout.win_w,
                    biHeight: -layout.win_h,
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
                    right: layout.win_w,
                    bottom: layout.win_h,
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
                dwrite,
                layout,
                layout_labels: RefCell::new((0..key_count).map(|_| None).collect()),
                layout_counts: RefCell::new((0..key_count).map(|_| None).collect()),
                layout_kps: RefCell::new(None),
                mem_dc,
                bmp,
                old,
                frames: Cell::new(0),
                spent: Cell::new(Duration::ZERO),
            })
        }
    }

    unsafe fn make_layout(
        &self,
        s: &str,
        fmt: &IDWriteTextFormat,
        w: f32,
        h: f32,
    ) -> Result<IDWriteTextLayout> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        unsafe { self.dwrite.CreateTextLayout(&wide, fmt, w, h) }
    }

    /// Siapkan (buat ulang hanya kalau berubah) semua layout teks SEBELUM mulai menggambar.
    unsafe fn prepare_layouts(&self, frame: &Frame) -> Result<()> {
        unsafe {
            let key = (frame.kps, frame.max_kps);
            let mut kps = self.layout_kps.borrow_mut();
            if kps.as_ref().map(|(k, _)| *k) != Some(key) {
                let line = format!("KPS {}    MAX {}", frame.kps, frame.max_kps);
                *kps = Some((
                    key,
                    self.make_layout(&line, &self.fmt_small, self.layout.win_w as f32, 28.0)?,
                ));
            }

            let mut labels = self.layout_labels.borrow_mut();
            let mut counts = self.layout_counts.borrow_mut();
            for (i, k) in frame.keys.iter().enumerate() {
                if labels[i].as_ref().map(|(t, _)| t.as_str()) != Some(k.label.as_str()) {
                    let ks = self.layout.key_size;
                    labels[i] = Some((
                        k.label.clone(),
                        self.make_layout(&k.label, &self.fmt_label, ks, ks)?,
                    ));
                }
                if counts[i].as_ref().map(|(c, _)| *c) != Some(k.count) {
                    counts[i] = Some((
                        k.count,
                        self.make_layout(
                            &k.count.to_string(),
                            &self.fmt_small,
                            self.layout.key_size,
                            24.0,
                        )?,
                    ));
                }
            }
            Ok(())
        }
    }

    unsafe fn draw_layout(&self, x: f32, y: f32, layout: &IDWriteTextLayout) {
        unsafe {
            self.rt.DrawTextLayout(
                Vector2 { X: x, Y: y },
                layout,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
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
            self.prepare_layouts(frame)?;
            let labels = self.layout_labels.borrow();
            let counts = self.layout_counts.borrow();
            let kps = self.layout_kps.borrow();

            let rt = &self.rt;
            let key_size = self.layout.key_size;
            rt.BeginDraw();
            match frame.bg {
                Some((r, g, b)) => rt.Clear(Some(&rgba(r, g, b, 1.0))), // Mode OBS: solid
                None => rt.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0))),      // transparan penuh
            }

            // Baris KPS di atas
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.9));
            if let Some((_, l)) = kps.as_ref() {
                self.draw_layout(0.0, 6.0, l);
            }

            // Tombol
            for (i, k) in frame.keys.iter().enumerate() {
                let x = MARGIN + i as f32 * (key_size + self.layout.key_gap);
                let cx = x + key_size / 2.0;
                let cy = KEY_TOP + key_size / 2.0;
                let lv = k.level;

                // Glow di belakang tombol, membesar dan menguat saat ditekan
                if lv > 0.01 {
                    let half = key_size / 2.0 + 6.0 * lv;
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
                let half = key_size / 2.0 * (1.0 - 0.08 * lv);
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
                if let Some((_, l)) = labels[i].as_ref() {
                    self.draw_layout(x, KEY_TOP, l);
                }

                // Hitungan tekan di bawah tombol
                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.8));
                if let Some((_, l)) = counts[i].as_ref() {
                    self.draw_layout(x, KEY_TOP + key_size + 4.0, l);
                }
            }

            rt.EndDraw(None, None)?;

            // Dorong hasilnya ke window layered
            let screen_dc = GetDC(None);
            let dst = POINT {
                x: frame.pos.0,
                y: frame.pos.1,
            };
            let src = POINT { x: 0, y: 0 };
            let size = SIZE {
                cx: self.layout.win_w,
                cy: self.layout.win_h,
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
