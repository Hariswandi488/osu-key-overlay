// Config: dibaca dari config.toml, dengan nilai default kalau ada yang kosong.
// Dipisah jadi dua tahap: `Config` (apa adanya dari file) -> `Resolved` (sudah divalidasi,
// warna sudah jadi angka, nama tombol sudah jadi virtual-key code).

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

pub const DEFAULT_TOML: &str = r##"# Konfigurasi osu-key-overlay
# Simpan file ini dan overlay akan memuat ulang otomatis (kira-kira 1 detik).
# Yang butuh restart: obs_mode, key_size, key_gap, dan jumlah tombol.

[window]
# Posisi pojok kiri-atas overlay di layar (piksel).
x = 1350
y = 850

# Mode OBS: overlay jadi window biasa (muncul di taskbar dan di daftar Window Capture OBS),
# dengan background solid berwarna `obs_background` untuk di-chroma-key di OBS.
# Kalau false: overlay transparan, tersembunyi dari taskbar.
obs_mode = false
obs_background = "#00FF00"

[layout]
key_size = 70
key_gap = 15

# Daftar tombol. Tambah/kurangi blok [[keys]] sesuai kebutuhan (1 sampai 10 tombol).
# key   : huruf/angka (A-Z, 0-9), simbol ( . , / ; ' [ ] - = ` \ ),
#         atau nama: Space, Left, Up, Right, Down, Tab, Enter, F1-F12
# label : teks di tombol (kalau kosong, pakai nama tombol)
# color : warna #RRGGBB

[[keys]]
key = "Z"
color = "#FF69B4"

[[keys]]
key = "X"
color = "#64C8FF"

[[keys]]
key = "."
color = "#64C8FF"

[[keys]]
key = "/"
color = "#FF69B4"
"##;

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct WindowCfg {
    pub x: i32,
    pub y: i32,
    pub obs_mode: bool,
    pub obs_background: String,
}

impl Default for WindowCfg {
    fn default() -> Self {
        Self {
            x: 1350,
            y: 850,
            obs_mode: false,
            obs_background: "#00FF00".into(),
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct LayoutCfg {
    pub key_size: u32,
    pub key_gap: u32,
}

impl Default for LayoutCfg {
    fn default() -> Self {
        Self {
            key_size: 70,
            key_gap: 15,
        }
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct KeyCfg {
    pub key: String,
    pub label: Option<String>,
    pub color: Option<String>,
}

#[derive(Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Config {
    pub window: WindowCfg,
    pub layout: LayoutCfg,
    pub keys: Vec<KeyCfg>,
}

/// Satu tombol yang sudah siap pakai.
#[derive(Clone, PartialEq, Debug)]
pub struct KeyRes {
    pub vk: u32,
    pub label: String,
    pub color: (f32, f32, f32),
}

/// Config yang sudah divalidasi.
#[derive(Clone, PartialEq, Debug)]
pub struct Resolved {
    pub x: i32,
    pub y: i32,
    pub obs_mode: bool,
    pub obs_bg: (f32, f32, f32),
    pub key_size: u32,
    pub key_gap: u32,
    pub keys: Vec<KeyRes>,
}

const FALLBACK_COLORS: [&str; 4] = ["#FF69B4", "#64C8FF", "#64C8FF", "#FF69B4"];

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let mut cfg: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        if cfg.keys.is_empty() {
            cfg.keys = default_keys();
        }
        Ok(cfg)
    }

    pub fn resolve(&self) -> Result<Resolved, String> {
        if !(1..=10).contains(&self.keys.len()) {
            return Err(format!(
                "jumlah tombol harus 1 sampai 10 (sekarang {})",
                self.keys.len()
            ));
        }
        if !(20..=200).contains(&self.layout.key_size) {
            return Err("key_size harus antara 20 dan 200".into());
        }
        if self.layout.key_gap > 100 {
            return Err("key_gap maksimal 100".into());
        }

        let mut keys = Vec::new();
        for (i, k) in self.keys.iter().enumerate() {
            let vk = key_to_vk(&k.key).ok_or_else(|| {
                format!(
                    "tombol \"{}\" tidak dikenal (blok [[keys]] ke-{})",
                    k.key,
                    i + 1
                )
            })?;
            let color_text = k
                .color
                .clone()
                .unwrap_or_else(|| FALLBACK_COLORS[i % 4].to_string());
            let color = parse_color(&color_text)
                .ok_or_else(|| format!("warna \"{color_text}\" salah, pakai format #RRGGBB"))?;
            keys.push(KeyRes {
                vk,
                label: k.label.clone().unwrap_or_else(|| k.key.to_uppercase()),
                color,
            });
        }

        let obs_bg = parse_color(&self.window.obs_background).ok_or_else(|| {
            format!(
                "obs_background \"{}\" salah, pakai format #RRGGBB",
                self.window.obs_background
            )
        })?;

        Ok(Resolved {
            x: self.window.x,
            y: self.window.y,
            obs_mode: self.window.obs_mode,
            obs_bg,
            key_size: self.layout.key_size,
            key_gap: self.layout.key_gap,
            keys,
        })
    }
}

fn default_keys() -> Vec<KeyCfg> {
    ["Z", "X", ".", "/"]
        .iter()
        .enumerate()
        .map(|(i, k)| KeyCfg {
            key: k.to_string(),
            label: None,
            color: Some(FALLBACK_COLORS[i].to_string()),
        })
        .collect()
}

pub fn parse_color(s: &str) -> Option<(f32, f32, f32)> {
    let s = s.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some((
        ((v >> 16) & 0xFF) as f32 / 255.0,
        ((v >> 8) & 0xFF) as f32 / 255.0,
        (v & 0xFF) as f32 / 255.0,
    ))
}

/// Nama tombol -> virtual-key code Windows.
pub fn key_to_vk(name: &str) -> Option<u32> {
    let n = name.trim();
    let mut chars = n.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return match c {
            'a'..='z' => Some(c.to_ascii_uppercase() as u32),
            'A'..='Z' | '0'..='9' => Some(c as u32),
            '.' => Some(0xBE),
            ',' => Some(0xBC),
            '/' => Some(0xBF),
            ';' => Some(0xBA),
            '\'' => Some(0xDE),
            '[' => Some(0xDB),
            ']' => Some(0xDD),
            '-' => Some(0xBD),
            '=' => Some(0xBB),
            '\\' => Some(0xDC),
            '`' => Some(0xC0),
            _ => None,
        };
    }
    let lower = n.to_ascii_lowercase();
    match lower.as_str() {
        "space" => Some(0x20),
        "left" => Some(0x25),
        "up" => Some(0x26),
        "right" => Some(0x27),
        "down" => Some(0x28),
        "tab" => Some(0x09),
        "enter" => Some(0x0D),
        "period" | "dot" => Some(0xBE),
        "comma" => Some(0xBC),
        "slash" => Some(0xBF),
        "semicolon" => Some(0xBA),
        _ => {
            let num = lower.strip_prefix('f')?.parse::<u32>().ok()?;
            (1..=12).contains(&num).then_some(0x70 + num - 1)
        }
    }
}

/// Cari config.toml: folder exe dulu, lalu folder kerja. Kalau tidak ada, buat yang default
/// di folder kerja.
pub fn locate() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let p = dir.join("config.toml");
        if p.exists() {
            return p;
        }
    }
    let p = PathBuf::from("config.toml");
    if !p.exists() {
        let _ = fs::write(&p, DEFAULT_TOML);
    }
    p
}

pub fn load(path: &Path) -> Result<Resolved, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("tidak bisa baca {}: {e}", path.display()))?;
    Config::parse(&text)?.resolve()
}

pub fn default_resolved() -> Resolved {
    Config::parse(DEFAULT_TOML)
        .and_then(|c| c.resolve())
        .expect("default config valid")
}
