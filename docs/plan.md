# osu! Key Overlay — Rewrite Plan (Rust)

Versi ringan dari `osu_mania_overlay_byAI` (Python/PySide6). Target: jalan mulus di i3-6100 / 8GB / GTX 1050 / Windows 10 tanpa ganggu osu!.

## 1. Tujuan & target performa

| Hal | Versi Python | Target Rust |
|---|---|---|
| CPU saat idle / main | tinggi (render software, 144 FPS) | < 2% |
| RAM | ratusan MB | 15–40 MB |
| Input | hook `keyboard` via Python | Raw Input, thread sendiri |
| Render | QPainter (CPU), gambar ulang terus | Direct2D, gambar ulang hanya saat ada perubahan |
| OBS | overlay tidak terdeteksi | "Mode OBS" bawaan |

Target ini diukur di build `--release` (build debug jauh lebih lambat, jangan dipakai buat ngukur).

## 2. Batasan yang sudah diketahui

- **Exclusive fullscreen** tidak bisa ditimpa overlay apa pun. osu! harus di Borderless. Kalau ternyata borderless terasa lag, overlay dipakai lewat OBS (Mode OBS) saja.
- Inject ke dalam game **tidak** dipakai (dilarang osu!).
- Sandbox AI tidak bisa test di Windows: semua kode di-build dan dites langsung di PC lu, hasil/error dikirim balik.

## 3. Tech stack

- Bahasa: **Rust** (stable).
- Win32 API: crate `windows` (resmi dari Microsoft) — window, Raw Input, Direct2D.
- Config: `serde` + `toml`, file `config.toml`, hot-reload (cek waktu modifikasi file).
- Settings GUI (nanti): `egui`/`eframe`, **proses terpisah** dari overlay.
- Render awal: layered window + Direct2D ke bitmap memori + `UpdateLayeredWindow`. Overlay kecil, jadi ini sudah murah. Pindah ke DirectComposition hanya kalau hasil pengukuran masih berat.

## 4. Arsitektur

```
 [Thread input]  Raw Input (RIDEV_INPUTSINK) ──► channel ──┐
 [Thread tracker] baca judul window osu! (1x/detik) ─────► │
                                                           ▼
                                                   [Thread UI/render]
                                                   - state tombol, KPS, partikel
                                                   - gambar ulang HANYA saat ada perubahan
                                                   - window overlay (layered, topmost)
 config.toml ◄── hot-reload ──── (opsional) settings.exe terpisah
```

Prinsip: thread input tidak pernah ngerjain hal berat (cuma kirim event). Render tidak jalan kalau tidak ada yang berubah.

## 5. Struktur repo

```
osu-key-overlay/
├─ Cargo.toml
├─ plan.md
├─ config.toml          # config contoh
├─ .gitignore           # isi: /target
├─ languages/           # JSON bahasa lama bisa dipakai ulang (nanti)
└─ src/
   ├─ main.rs           # entry point
   ├─ window.rs         # window overlay (layered, topmost, click-through)
   ├─ input.rs          # Raw Input
   ├─ render.rs         # Direct2D
   ├─ state.rs          # state tombol, KPS, combo
   ├─ config.rs         # load/save TOML + hot-reload
   └─ tracker.rs        # osu! song tracker (milestone 5)
```

## 6. Milestone

Tiap milestone = satu commit/tag. Jangan lanjut sebelum yang sebelumnya lolos cek.

### M0 — Setup
Install Rust + build tools, `cargo new`, "Hello world" jalan, push ke repo.
**Lolos jika:** `cargo run` menampilkan teks di terminal.

### M1 — Window overlay kosong
Window transparan, topmost, click-through, tanpa border, tidak mencuri fokus. Tampilkan satu kotak berwarna.
**Lolos jika:** kotak tampil di atas osu! (borderless), klik tembus ke game, tidak ada ikon di taskbar.

### M2 — Input
Raw Input di thread sendiri, deteksi tekan/lepas untuk tombol yang diatur di config (default 4K: D F J K).
**Lolos jika:** tombol yang ditekan tercatat (log di terminal), tanpa mengganggu input ke game.

### M3 — Tombol + KPS
Gambar N tombol, animasi tekan (scale + warna), hitungan tekan per tombol, KPS dan Max KPS. Render hanya saat ada perubahan/animasi aktif.
**Lolos jika:** CPU < 2% saat main, tampilan responsif.

### M4 — Mode OBS + Config
- Window biasa dengan judul tetap (mis. `KeyOverlay`), tanpa flag tool window.
- Opsi background hijau solid untuk chroma key.
- `config.toml` lengkap (tombol, warna, ukuran, posisi) + hot-reload.

**Lolos jika:** OBS Window Capture mendeteksi window dan chroma key membersihkan background.

### M5 — Efek visual
Glow, trail/note visualizer, partikel (array datar, bukan objek per partikel), rainbow. Cache semua gambar/brush, tidak dibuat ulang tiap frame.

### M6 — osu! tracker
Baca judul window osu! (artist, judul, difficulty), tampilkan di overlay.

### M7 — Settings GUI
`egui`, proses terpisah, menulis ke `config.toml`. Drag posisi tombol, import/export, bahasa.

Fitur yang jarang dipakai (hexagon, elastic/wave, partikel gambar) dikerjain terakhir atau dibuang.

## 7. Cara kerja bareng AI

1. AI tulis kode untuk **satu milestone** (atau sub-langkahnya).
2. Lu salin ke repo, `cargo run`.
3. Kalau error: kirim **seluruh output terminal** (jangan dipotong).
4. Kalau jalan: cek kriteria "Lolos jika", lalu commit.

---

# Panduan Rust untuk pemula

## Install (sekali saja)

1. **Visual Studio Build Tools**: download dari situs Microsoft, pilih workload **"Desktop development with C++"** (beberapa GB).
2. **Rust**: download `rustup-init.exe` dari rustup.rs, jalankan, pilih default.
3. Tutup dan buka lagi terminal, lalu cek:
   ```
   rustc --version
   cargo --version
   ```
4. Editor: **VS Code** + ekstensi **rust-analyzer** (autocomplete + error langsung kelihatan).

## Perintah yang dipakai sehari-hari (`cargo`)

| Perintah | Fungsi |
|---|---|
| `cargo new nama` | bikin project baru |
| `cargo check` | cek error saja, **cepat** — sering-sering pakai ini |
| `cargo run` | build + jalankan (mode debug, lambat) |
| `cargo run --release` | build + jalankan versi cepat — **pakai ini buat tes performa** |
| `cargo build --release` | hasil: `target\release\<nama>.exe` |
| `cargo fmt` | rapikan kode |
| `cargo clippy` | saran perbaikan kode |

Build pertama lama (download dan compile dependency). Berikutnya jauh lebih cepat.

## Membaca error Rust

Compiler Rust cerewet tapi pesannya biasanya jelas: ada nomor baris, penjelasan, dan sering ada saran perbaikan. Jangan panik lihat error panjang. Baca baris paling atas (`error[E....]`) dulu, atau kirim semuanya ke AI.

## Git (version control)

```
git init
echo /target > .gitignore
git add .
git commit -m "M0: setup"
git remote add origin <url-repo-lu>
git push -u origin main
```

Aturan main: **satu milestone selesai = satu commit**. Kalau ada yang rusak, kembali ke commit sebelumnya.

## Konsep Rust yang bakal sering ketemu (secukupnya)

- `let` = variabel, `let mut` = variabel yang bisa diubah.
- `Option<T>` = mungkin ada, mungkin tidak. `Result<T, E>` = sukses atau error.
- `&` = meminjam (baca saja), `&mut` = meminjam untuk diubah.
- `unsafe` = wajib dipakai untuk memanggil API Windows. Itu normal di proyek ini, bukan tanda ada yang salah.

Tidak perlu hafal semuanya sekarang. Sambil jalan juga ketemu sendiri.
