param(
    [string]$Version = "0.1.0"
)
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
. (Join-Path $root ".toolchains\env.ps1")

cargo test --lib --manifest-path (Join-Path $root "rust-island\Cargo.toml")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo build --release --manifest-path (Join-Path $root "rust-island\Cargo.toml")
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$pePatcherCode = @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;

public static class DidynamicPeIconEmbedder {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern IntPtr BeginUpdateResourceW(string pFileName, bool bDeleteExistingResources);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    static extern bool UpdateResourceW(IntPtr hUpdate, IntPtr lpType, IntPtr lpName, ushort wLanguage, byte[] lpData, uint cb);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool EndUpdateResourceW(IntPtr hUpdate, bool fDiscard);

    public static void EmbedIcoFile(string exePath, string icoPath) {
        byte[] ico = File.ReadAllBytes(icoPath);
        int count = BitConverter.ToUInt16(ico, 4);
        IntPtr hUpd = BeginUpdateResourceW(exePath, false);
        if (hUpd == IntPtr.Zero) throw new Exception("BeginUpdateResourceW failed: " + Marshal.GetLastWin32Error());

        using (var grpMs = new MemoryStream())
        using (var grpBw = new BinaryWriter(grpMs)) {
            grpBw.Write((ushort)0);
            grpBw.Write((ushort)1);
            grpBw.Write((ushort)count);
            for (int i = 0; i < count; i++) {
                int off = 6 + i * 16;
                uint cb = BitConverter.ToUInt32(ico, off + 8);
                uint imgOff = BitConverter.ToUInt32(ico, off + 12);
                byte[] frame = new byte[cb];
                Buffer.BlockCopy(ico, (int)imgOff, frame, 0, (int)cb);
                ushort id = (ushort)(i + 1);
                if (!UpdateResourceW(hUpd, (IntPtr)3, (IntPtr)id, 1033, frame, cb))
                    throw new Exception("UpdateResourceW RT_ICON failed: " + Marshal.GetLastWin32Error());
                grpBw.Write(ico, off, 12);
                grpBw.Write(id);
            }
            byte[] grp = grpMs.ToArray();
            if (!UpdateResourceW(hUpd, (IntPtr)14, (IntPtr)1, 1033, grp, (uint)grp.Length))
                throw new Exception("UpdateResourceW RT_GROUP_ICON failed: " + Marshal.GetLastWin32Error());
        }
        if (!EndUpdateResourceW(hUpd, false))
            throw new Exception("EndUpdateResourceW failed: " + Marshal.GetLastWin32Error());
    }

    public static void PatchCompact6PngIcons(string exePath, string masterPngPath) {
        int[] sizes = new int[] { 16, 24, 32, 48, 64, 128 };
        var frames = new List<byte[]>();
        using (Bitmap master = new Bitmap(masterPngPath)) {
            foreach (int sz in sizes) {
                using (Bitmap b = new Bitmap(sz, sz, PixelFormat.Format32bppArgb)) {
                    using (Graphics g = Graphics.FromImage(b)) {
                        g.Clear(Color.Transparent);
                        g.CompositingQuality = CompositingQuality.HighQuality;
                        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
                        g.SmoothingMode = SmoothingMode.HighQuality;
                        g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                        g.DrawImage(master, new Rectangle(0, 0, sz, sz));
                    }
                    BitmapData bd = b.LockBits(new Rectangle(0, 0, sz, sz), ImageLockMode.ReadWrite, PixelFormat.Format32bppArgb);
                    byte[] px = new byte[Math.Abs(bd.Stride) * sz];
                    Marshal.Copy(bd.Scan0, px, 0, px.Length);
                    for (int i = 0; i < px.Length; i += 4) {
                        if (px[i+3] == 0) { px[i] = 0; px[i+1] = 0; px[i+2] = 0; }
                        else { px[i] &= 0xF8; px[i+1] &= 0xF8; px[i+2] &= 0xF8; }
                    }
                    Marshal.Copy(px, 0, bd.Scan0, px.Length);
                    b.UnlockBits(bd);
                    using (var ms = new MemoryStream()) {
                        b.Save(ms, ImageFormat.Png);
                        frames.Add(ms.ToArray());
                    }
                }
            }
        }
        IntPtr hUpd = BeginUpdateResourceW(exePath, false);
        if (hUpd == IntPtr.Zero) throw new Exception("BeginUpdateResourceW Metrolist failed: " + Marshal.GetLastWin32Error());
        using (var grpMs = new MemoryStream())
        using (var grpBw = new BinaryWriter(grpMs)) {
            grpBw.Write((ushort)0);
            grpBw.Write((ushort)1);
            grpBw.Write((ushort)sizes.Length);
            for (int i = 0; i < sizes.Length; i++) {
                ushort id = (ushort)(i + 1);
                byte[] fr = frames[i];
                if (!UpdateResourceW(hUpd, (IntPtr)3, (IntPtr)id, 1033, fr, (uint)fr.Length))
                    throw new Exception("UpdateResourceW Metrolist RT_ICON failed");
                byte dim = (byte)sizes[i];
                grpBw.Write(dim); grpBw.Write(dim); grpBw.Write((byte)0); grpBw.Write((byte)0);
                grpBw.Write((ushort)1); grpBw.Write((ushort)32);
                grpBw.Write((uint)fr.Length); grpBw.Write(id);
            }
            byte[] grp = grpMs.ToArray();
            if (!UpdateResourceW(hUpd, (IntPtr)14, (IntPtr)1, 1033, grp, (uint)grp.Length))
                throw new Exception("UpdateResourceW Metrolist RT_GROUP_ICON failed");
        }
        if (!EndUpdateResourceW(hUpd, false))
            throw new Exception("EndUpdateResourceW Metrolist failed");
    }
}
"@
if (-not ("DidynamicPeIconEmbedder" -as [type])) {
    Add-Type -TypeDefinition $pePatcherCode -ReferencedAssemblies System.Drawing
}

$rel = Join-Path $root "rust-island\target\release"
$masterIco = Join-Path $root "didynamic.ico"
$masterPng = @(
    (Join-Path $root "logos\didynamic-logo-final.png"),
    (Join-Path $root "app\app\resources\windows\logo.png"),
    (Join-Path $root "app\resources\windows\logo.png")
) | Where-Object { Test-Path $_ } | Select-Object -First 1

if (Test-Path $masterIco) {
    foreach ($binName in @("Didynamic.exe", "metrolist-dynamic-island.exe", "didynamic-installer.exe")) {
        [DidynamicPeIconEmbedder]::EmbedIcoFile((Join-Path $rel $binName), $masterIco)
    }
}
if ($masterPng -and (Test-Path $masterPng)) {
    $metrolistExePath = Join-Path $root "app\Metrolist.exe"
    if (Test-Path $metrolistExePath) {
        Set-ItemProperty -Path $metrolistExePath -Name IsReadOnly -Value $false -ErrorAction SilentlyContinue
        [DidynamicPeIconEmbedder]::PatchCompact6PngIcons($metrolistExePath, $masterPng)
    }
}

Copy-Item (Join-Path $rel "Didynamic.exe") (Join-Path $root "Didynamic.exe") -Force
Copy-Item (Join-Path $rel "metrolist-dynamic-island.exe") (Join-Path $root "island\metrolist-dynamic-island.exe") -Force

$stage = Join-Path $env:TEMP ("didynamic_stage_" + $PID)
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage, (Join-Path $stage "app"), (Join-Path $stage "island"), (Join-Path $stage "island-sync") -Force | Out-Null

Copy-Item (Join-Path $rel "Didynamic.exe") (Join-Path $stage "Didynamic.exe") -Force
Copy-Item (Join-Path $rel "Didynamic.exe") (Join-Path $stage "Uninstall-Didynamic.exe") -Force
if (Test-Path $masterIco) {
    Copy-Item $masterIco (Join-Path $stage "didynamic.ico") -Force
}
Copy-Item (Join-Path $root "app\*") (Join-Path $stage "app") -Recurse -Force
Copy-Item (Join-Path $rel "metrolist-dynamic-island.exe") (Join-Path $stage "island\metrolist-dynamic-island.exe") -Force
Copy-Item (Join-Path $root "island\WebView2Loader.dll") (Join-Path $stage "island\WebView2Loader.dll") -Force
Copy-Item (Join-Path $root "island-sync\metrolist-island-sync.exe") (Join-Path $stage "island-sync\metrolist-island-sync.exe") -Force

$distDir = Join-Path $root "dist"
New-Item -ItemType Directory -Path $distDir -Force | Out-Null
$outExe = Join-Path $distDir "didynamic-installer-windows-x64-v$Version.exe"
$rootInstallerExe = Join-Path $root "didynamic-installer-windows-x64-v$Version.exe"

$p = Start-Process -FilePath (Join-Path $rel "didynamic-installer.exe") -ArgumentList @("--pack", $stage, $outExe) -PassThru -Wait
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
if ($p.ExitCode -ne 0) { throw "Packing installer failed with exit code $($p.ExitCode)" }

$vp = Start-Process -FilePath $outExe -ArgumentList "--verify" -PassThru -Wait
if ($vp.ExitCode -ne 0) { throw "Installer SHA-256 verification failed" }

Copy-Item $outExe $rootInstallerExe -Force
Write-Host "Built and verified: $outExe and $rootInstallerExe"
