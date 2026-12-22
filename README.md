<div align="center">

<img src="logos/didynamic-logo-final.png" alt="Logo Didynamic" width="140">

# Didynamic

**Pemutar musik bergaya Liquid Glass untuk Windows dan Android, dengan Dynamic Island di layar desktop.**

[![Rilis](https://img.shields.io/github/v/release/didirivay/didynamic?style=for-the-badge&label=Rilis&color=8A223E&labelColor=3E485C)](https://github.com/didirivay/didynamic/releases/latest)
[![Lisensi](https://img.shields.io/badge/Lisensi-GPL--3.0-8A223E?style=for-the-badge&labelColor=3E485C)](LICENSE)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20Android-8A223E?style=for-the-badge&labelColor=3E485C)](#unduh)

[Unduh](#unduh) · [Fitur](#fitur) · [Tampilan](#tampilan) · [Build dari kode](#build-dari-kode) · [Lisensi](#lisensi-dan-asal-kode)

<img src="docs/images/island-pemutar.png" alt="Dynamic Island menampilkan lagu yang sedang diputar" width="660">

</div>

## Unduh

| Platform | Berkas | Kebutuhan |
|---|---|---|
| **Windows** | [didynamic-installer-windows-x64-v0.1.0.exe](https://github.com/didirivay/didynamic/releases/download/v0.1.0/didynamic-installer-windows-x64-v0.1.0.exe) (177 MB) | Windows 64-bit dengan WebView2 |
| **Android** | [didynamic-android-v0.1.0.apk](https://github.com/didirivay/didynamic/releases/download/v0.1.0/didynamic-android-v0.1.0.apk) (16 MB) | Android 7.0 atau lebih baru |

### Pasang di Windows

1. Unduh dan jalankan installer. Java sudah termasuk di dalamnya.
2. Installer belum memiliki sertifikat penerbit, jadi SmartScreen bisa menampilkan peringatan. Cocokkan dulu checksum-nya, lalu pilih **More info** dan **Run anyway**.
3. Buka **Didynamic** dari desktop. Dynamic Island muncul bersama pemutarnya.

Bawaannya terpasang di `%LOCALAPPDATA%\Programs\Didynamic` dan bisa dihapus lewat **Settings > Apps**.

### Pasang di Android

1. Unduh dan buka APK.
2. Izinkan pemasangan dari browser atau pengelola berkas saat Android memintanya.

<details>
<summary><b>Cek keaslian unduhan (SHA-256)</b></summary>

```text
d1cd3dd6d9bf1e30b9cc8827b92a23bb09575341cc815a6dc0f6395f51fc96ab  didynamic-installer-windows-x64-v0.1.0.exe
4e7d9b3f61f9a65d1485b7408cd8001879110af8b862deb8179b8162bedb8bec  didynamic-android-v0.1.0.apk
```

Di PowerShell:

```powershell
Get-FileHash .\didynamic-installer-windows-x64-v0.1.0.exe
```

</details>

## Fitur

**Dynamic Island (Windows)**

- **Kontrol musik:** putar, jeda, geser posisi, atur volume, dan lihat visualizer audio.
- **Khusus pemutar Didynamic:** video di browser atau aplikasi musik lain tidak mengambil alih island.
- **Lirik sinkron:** baris aktif mengikuti lagu. Klik satu baris untuk melompat ke sana.
- **Cari dan putar:** temukan lagu atau buka playlist tanpa pindah jendela.
- **Obrolan agen AI:** Antigravity, Claude, Codex, GPT, dan Hermes memakai API key milik Anda sendiri. Kunci dienkripsi secara lokal dengan Windows DPAPI.
- **Bisa diatur:** empat sisi layar, dua bentuk (Dynamic Notch dan Windows Island), dan lima pilihan cahaya tepi.

**Pemutar (Windows dan Android)**

- Tema Liquid Glass gelap dan terang.
- Musik dari YouTube Music, dengan atau tanpa login.
- Lirik, impor playlist, Listen Together, dan pengenalan lagu di Android, diwarisi dari Metrolist.

## Tampilan

| Lirik sinkron | Cari lagu |
|:---:|:---:|
| <img src="docs/images/island-lirik.png" alt="Lirik sinkron di Dynamic Island" width="420"> | <img src="docs/images/island-jelajah.png" alt="Pencarian lagu di Dynamic Island" width="420"> |
| **Agen AI** | **Pengaturan** |
| <img src="docs/images/island-agen.png" alt="Menghubungkan agen AI dengan API key" width="420"> | <img src="docs/images/island-pengaturan.png" alt="Pengaturan posisi, bentuk, dan cahaya tepi" width="420"> |

<sub>Gambar dirender dari UI Dynamic Island di repo ini, memakai lagu dan lirik contoh.</sub>

## Struktur proyek

| Folder | Isi | Teknologi |
|---|---|---|
| [`metrolist-kmp/`](metrolist-kmp) | Aplikasi pemutar | Kotlin, Compose Multiplatform |
| [`rust-island/`](rust-island) | Dynamic Island Windows, launcher, dan installer | Rust, WebView2 |
| [`macos-island/`](macos-island) | Dynamic Island macOS (eksperimental) | Swift, SwiftUI |
| [`island-sync/`](island-sync) | Pengawas proses latar belakang | C# |
| [`island-plugin/`](island-plugin) | Plugin Dynamic Island versi awal | JavaScript |

## Build dari kode

<details>
<summary><b>Windows dan Android</b></summary>

Siapkan folder `.toolchains/` di akar proyek (tidak ikut di Git):

- Temurin JDK 25 di `temurin-25/`
- Rust `x86_64-pc-windows-gnullvm` dan `llvm-mingw`, beserta `env.ps1` yang mengatur `PATH`

Ubah tiga jalur JDK di `metrolist-kmp/gradle.properties` agar menunjuk ke JDK 25 Anda, lalu jalankan:

```bat
BUILD-DIDYNAMIC.bat
```

Skrip ini membangun pemutar, Dynamic Island, installer, dan APK, lalu **memasang hasilnya di komputer Anda**. Hasilnya ada di `dist/` dan log di `build-logs/`.

APK rilis juga membutuhkan Android SDK dan kunci tanda tangan. Lihat [`keystore/README.md`](keystore/README.md).

</details>

<details>
<summary><b>macOS (eksperimental)</b></summary>

Belum ada rilis resmi untuk macOS. Untuk mencobanya, fork repo ini, buka tab **Actions**, pilih **Build Didynamic macOS DMG**, lalu **Run workflow**.

</details>

## Catatan

- Didynamic adalah klien tidak resmi dan tidak berafiliasi dengan YouTube atau Google. Memakainya untuk mengakses YouTube Music mungkin melanggar Ketentuan Layanan YouTube, dan risikonya ditanggung pengguna.
- Menemukan masalah? Buka [Issues](https://github.com/didirivay/didynamic/issues), lalu sertakan versi sistem operasi dan langkah untuk mengulanginya.

## Lisensi dan asal kode

Didynamic berlisensi **GPL-3.0**, lihat [`LICENSE`](LICENSE). Proyek ini adalah karya turunan yang sudah diubah dari:

- [Metrolist](https://github.com/MetrolistGroup/Metrolist) (GPL-3.0): aplikasi pemutar di `metrolist-kmp/`, berdasarkan commit `9a4b4f6`
- [windows-dynamic-island](https://github.com/heyyczer/windows-dynamic-island) (GPL-3.0-or-later): acuan desain Dynamic Island
- [Opus](https://opus-codec.org/) (BSD): di `metrolist-kmp/opusDecoder/`

Terima kasih kepada para pembuatnya. Didynamic tidak berafiliasi dengan proyek-proyek tersebut.
