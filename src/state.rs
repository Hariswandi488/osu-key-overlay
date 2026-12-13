// State aplikasi: status tombol, animasi, hitungan tekan, KPS.
// Tidak ada kode Windows di sini, jadi gampang dites dan dibaca.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const KEY_COUNT: usize = 4;

#[derive(Clone, Copy, Default)]
pub struct KeyState {
    pub pressed: bool,
    /// 0.0 = lepas penuh, 1.0 = tekan penuh. Dihaluskan supaya animasinya mulus.
    pub level: f32,
    pub count: u32,
}

pub struct AppState {
    pub keys: [KeyState; KEY_COUNT],
    pub max_kps: u32,
    pub timer_on: bool,
    presses: VecDeque<Instant>,
    last_tick: Instant,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            keys: [KeyState::default(); KEY_COUNT],
            max_kps: 0,
            timer_on: false,
            presses: VecDeque::new(),
            last_tick: Instant::now(),
        }
    }

    /// Jumlah tekan dalam 1 detik terakhir.
    pub fn kps(&self) -> u32 {
        self.presses.len() as u32
    }

    /// Catat tombol ditekan/dilepas. Return true kalau status benar-benar berubah
    /// (auto-repeat saat tombol ditahan diabaikan).
    pub fn key_event(&mut self, idx: usize, pressed: bool, now: Instant) -> bool {
        let key = &mut self.keys[idx];
        if key.pressed == pressed {
            return false;
        }
        key.pressed = pressed;
        if pressed {
            key.count += 1;
            self.presses.push_back(now);
            self.max_kps = self.max_kps.max(self.kps());
        }
        true
    }

    /// Dipanggil sebelum timer animasi dinyalakan, supaya dt pertama tidak besar.
    pub fn reset_clock(&mut self, now: Instant) {
        self.last_tick = now;
    }

    /// Maju satu frame animasi. Return true kalau masih ada yang bergerak.
    pub fn tick(&mut self, now: Instant) -> bool {
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.1);
        self.last_tick = now;

        for key in &mut self.keys {
            let target = if key.pressed { 1.0 } else { 0.0 };
            let rate = if key.pressed { 30.0 } else { 12.0 }; // naik cepat, turun lebih santai
            key.level += (target - key.level) * (1.0 - (-rate * dt).exp());
            if (key.level - target).abs() < 0.004 {
                key.level = target;
            }
        }

        while let Some(&t) = self.presses.front() {
            if now.duration_since(t) > Duration::from_secs(1) {
                self.presses.pop_front();
            } else {
                break;
            }
        }

        !self.is_idle()
    }

    /// Idle = semua animasi sudah diam dan tidak ada tekan yang masih dihitung KPS.
    pub fn is_idle(&self) -> bool {
        self.presses.is_empty()
            && self
                .keys
                .iter()
                .all(|k| k.level == if k.pressed { 1.0 } else { 0.0 })
    }
}
