param([string]$Pesan = '')
$ErrorActionPreference = 'Continue'
$root = $PSScriptRoot
Set-Location $root
$logDir = Join-Path $root 'build-logs'
New-Item -ItemType Directory -Path $logDir -Force | Out-Null
$log = Join-Path $logDir ('github-' + (Get-Date -Format 'yyyyMMdd-HHmmss') + '.txt')
$url = 'https://github.com/didirivay/didynamic.git'

function Tulis([string]$teks) {
    Write-Host $teks
    Add-Content -Path $log -Value $teks -Encoding UTF8
}

# Keluaran git lewat cmd supaya stderr ikut tercatat tanpa dianggap error oleh PowerShell 5.
function Jalankan([string]$perintah) {
    Tulis "> $perintah"
    cmd /c "$perintah 2>&1" | Where-Object { $_ -notmatch 'will be replaced by' } | ForEach-Object { Tulis "$_" }
    return
}

function Berhenti([string]$alasan) {
    Tulis "GAGAL: $alasan"
    exit 1
}

if (-not (Test-Path '.git')) {
    Jalankan 'git init -b main'
    if ($LASTEXITCODE -ne 0) { Berhenti 'git init' }
    Jalankan "git remote add origin $url"
    Jalankan 'git config core.longpaths true'
    Jalankan 'git fetch origin main'
    if ($LASTEXITCODE -ne 0) { Berhenti 'mengambil riwayat dari GitHub' }
    Jalankan 'git reset --soft origin/main'
}

if (-not (git config user.name)) { git config user.name 'Didi rivay' }
if (-not (git config user.email)) { git config user.email '51693941+didirivay@users.noreply.github.com' }

Tulis '=== Menyiapkan berkas ==='
Jalankan 'git add -A'
if ($LASTEXITCODE -ne 0) { Berhenti 'git add' }

# Pengaman terakhir: rahasia dan berkas di atas batas GitHub tidak boleh ikut.
$berkas = @(git -c core.quotepath=off diff --cached --name-only --diff-filter=ACMR)
Tulis "Berkas yang berubah: $($berkas.Count)"
$rahasia = @($berkas | Where-Object { $_ -match '\.(jks|keystore|p12|pfx)$|signing\.properties$|(^|/)\.env($|\.)|local\.properties$|sidecar-bridge\.json$|island-state\.json$' })
if ($rahasia.Count -gt 0) { Berhenti "berkas rahasia ikut terpilih: $($rahasia -join ', ')" }
$besar = @($berkas | Where-Object { (Test-Path -LiteralPath $_) -and (Get-Item -LiteralPath $_).Length -gt 95MB })
if ($besar.Count -gt 0) { Berhenti "berkas terlalu besar untuk GitHub: $($besar -join ', ')" }

if ($berkas.Count -gt 0 -or (git diff --cached --name-only)) {
    if (-not $Pesan -and (git rev-list --count HEAD) -eq '1') { $Pesan = 'Tambahkan Didynamic: pemutar Liquid Glass dan Dynamic Island' }
    if (-not $Pesan) { $Pesan = 'Perbarui Didynamic ' + (Get-Date -Format 'yyyy-MM-dd HH:mm') }
    Jalankan "git commit -q -m `"$Pesan`""
    if ($LASTEXITCODE -ne 0) { Berhenti 'git commit' }
}

Tulis '=== Mengirim ke GitHub ==='
Tulis 'Kalau jendela login GitHub muncul, silakan login di sana.'
Jalankan 'git push -u origin main'
if ($LASTEXITCODE -ne 0) { Berhenti 'git push' }
Jalankan 'git log --oneline -3'
Tulis 'GITHUB_SELESAI=True'
