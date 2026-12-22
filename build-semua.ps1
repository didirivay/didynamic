$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$logDir = Join-Path $root 'build-logs'
New-Item -ItemType Directory -Path $logDir -Force | Out-Null
$log = Join-Path $logDir ('build-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.txt')
Start-Transcript -Path $log -Force | Out-Null
try {
    $env:JAVA_HOME = Join-Path $root '.toolchains\temurin-25\jdk-25.0.5.1+2'
    Set-Location (Join-Path $root 'metrolist-kmp')

    Write-Host '=== 1/5 Aplikasi pemutar Windows ==='
    # cmd menggabungkan stderr; PowerShell 5 menganggap peringatan Gradle sebagai error fatal.
    cmd /c 'gradlew.bat :shared:desktopTest --tests com.metrolist.shared.ui.theme.LiquidGlass* :desktopApp:createDistributable --console=plain 2>&1' | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Build aplikasi pemutar gagal: $LASTEXITCODE" }

    Write-Host '=== 2/5 Menutup Didynamic yang sedang berjalan ==='
    foreach ($n in @('Didynamic', 'Metrolist', 'metrolist-dynamic-island', 'metrolist-island-sync', 'metrolist-island-sidecar')) {
        Get-Process -Name $n -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    }
    Start-Sleep -Seconds 1
    $built = Join-Path $root 'metrolist-kmp\desktopApp\build\compose\binaries\main\app\Metrolist'
    robocopy $built (Join-Path $root 'app') /MIR /A-:R /NFL /NDL /NJH /NP | Out-Host
    if ($LASTEXITCODE -ge 8) { throw "Menyalin aplikasi gagal: $LASTEXITCODE" }

    Write-Host '=== 3/5 Dynamic Island dan installer ==='
    Set-Location $root
    cmd /c 'powershell -NoProfile -ExecutionPolicy Bypass -File build-installer.ps1 -Version 0.1.0 2>&1' | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Build installer gagal: $LASTEXITCODE" }

    Write-Host '=== 4/5 Memasang versi baru ==='
    # Start-Process -Wait juga menunggu Didynamic yang dibuka installer, jadi pakai WaitForExit.
    $p = [System.Diagnostics.Process]::Start((Join-Path $root 'didynamic-installer-windows-x64-v0.1.0.exe'), '--silent')
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) { throw "Pemasangan gagal: $($p.ExitCode)" }
    Write-Host 'WINDOWS_SELESAI=True'

    Write-Host '=== 5/5 APK Android (paling lama, Didynamic sudah bisa dipakai) ==='
    Set-Location (Join-Path $root 'metrolist-kmp')
    cmd /c 'gradlew.bat :androidApp:assembleStandardRelease --console=plain 2>&1' | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Build Android gagal: $LASTEXITCODE" }
    $apk = Get-ChildItem 'androidApp\build\outputs\apk\standard\release\*.apk' | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    Copy-Item $apk.FullName (Join-Path $root 'dist\didynamic-android-v0.1.0.apk') -Force
    Copy-Item $apk.FullName (Join-Path $root 'didynamic-android-v0.1.0.apk') -Force
    Write-Host 'SEMUA_SELESAI=True'
} catch {
    Write-Host "GAGAL: $_"
} finally {
    Stop-Transcript | Out-Null
}
