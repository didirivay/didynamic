# Didynamic

Pemutar musik desktop dan Android bertema Liquid Glass, lengkap dengan Dynamic Island hitam di layar.

## Isi proyek

| Folder | Isi |
|---|---|
| `metrolist-kmp/` | Aplikasi pemutar (Kotlin Multiplatform): Windows, macOS, Android |
| `rust-island/` | Dynamic Island Windows, launcher, dan installer (Rust) |
| `macos-island/` | Dynamic Island macOS (SwiftUI) |
| `island-sync/` | Pengawas proses latar belakang |
| `island-plugin/` | Plugin Dynamic Island versi awal |

## Build di Windows

Jalankan `BUILD-DIDYNAMIC.bat`. Skrip ini membangun aplikasi pemutar, Dynamic Island, installer, lalu APK Android, dan **memasang hasilnya di laptop**. Log ada di `build-logs/`.

Yang dibutuhkan di folder `.toolchains/` (tidak ikut di Git):

- Temurin JDK 25 di `temurin-25/`
- Rust `x86_64-pc-windows-gnullvm` dan `llvm-mingw`, beserta `env.ps1` yang mengatur `PATH`

APK rilis juga membutuhkan Android SDK dan kunci tanda tangan, lihat `keystore/README.md`.

## Build macOS

Buka tab **Actions** di GitHub, pilih **Build Didynamic macOS DMG**, lalu **Run workflow**.

## Lisensi dan asal kode

Didynamic berlisensi **GPL-3.0**, lihat `LICENSE`. Proyek ini adalah karya turunan yang sudah diubah dari:

- [Metrolist](https://github.com/MetrolistGroup/Metrolist) (GPL-3.0): aplikasi pemutar di `metrolist-kmp/`, berdasarkan commit `9a4b4f6`
- [windows-dynamic-island](https://github.com/heyyczer/windows-dynamic-island) (GPL-3.0-or-later): acuan desain Dynamic Island
- [Opus](https://opus-codec.org/) (BSD): di `metrolist-kmp/opusDecoder/`

Didynamic tidak berafiliasi dengan proyek-proyek tersebut.
