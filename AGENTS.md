# Didynamic Project Workspace

- Canonical project directory for all **Didynamic** development, builds, and installers: `C:\Users\didi\Documents\didynamic` (`Documents/didynamic`).
- `rust-island/` — Native Rust Dynamic Island overlay (`metrolist-dynamic-island`), unified launcher/uninstaller (`Didynamic`), and self-extracting Win32 installer (`didynamic-installer`).
- `app/` — Bundled Metrolist Windows x64 runtime included inside Didynamic.
- `island-sync/` — Background lifecycle supervisor daemon (`metrolist-island-sync.exe`).
- `dist/` — Built single-file Windows x64 installers (`didynamic-installer-windows-x64-v*.exe`).
- Build & pack new installer releases via `.\build-installer.ps1`.
