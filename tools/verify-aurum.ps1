# One command that says whether the ui-rebuild branch is sound, without a window on the screen
# in use and without MetaTrader 5:
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools/verify-aurum.ps1
#
# Steps: doctor, release build, Rust tests, bridge tests (fake MetaTrader5 module), the
# compile-fail probe (tests/compile_fail), eleven demo screenshots on a hidden desktop
# (tools/hidden-shot.ps1), and a check that each screenshot is whole and not blank, converted to
# PNG. Prints a PASS/FAIL table and exits 0 only when every step passed.
#
# Safety: Aurum.exe is started only through hidden-shot.ps1 and only with --demo (this script
# refuses any shot without it); nothing else is started, stopped or touched. Output and logs go to
# target/verify/<yyyyMMdd-HHmmss>/. Design: docs/ui-rebuild/checks-before-phase-5.md (task 6).

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$out = Join-Path $root "target\verify\$stamp"
New-Item -ItemType Directory -Force -Path $out | Out-Null
$results = New-Object System.Collections.ArrayList

# Runs one step: $body returns $true (pass) or a reason string (fail); its console output goes to
# <out>\<name>.log.
function Step([string]$name, [scriptblock]$body) {
    $log = Join-Path $out "$name.log"
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $verdict = try { & $body $log } catch { "error: $($_.Exception.Message)" }
    $watch.Stop()
    $pass = $verdict -eq $true
    $note = if ($pass) { '' } else { [string]$verdict }
    [void]$results.Add([pscustomobject]@{ Step = $name; Result = $(if ($pass) { 'PASS' } else { 'FAIL' }); Seconds = [math]::Round($watch.Elapsed.TotalSeconds, 1); Note = $note })
    Write-Host ("{0,-14} {1}  {2}" -f $name, $(if ($pass) { 'PASS' } else { 'FAIL' }), $note)
}

# Runs a native command with its output (both streams) in $log; returns the exit code.
function Run([string]$log, [string]$exe, [string[]]$arguments) {
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try { & $exe @arguments *>&1 | Out-File -FilePath $log -Encoding utf8 -Append } finally { $ErrorActionPreference = $prev }
    return $LASTEXITCODE
}

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;

public static class AurumFrame {
    // Reads a binary PPM (P6, maxval 255): returns width, height and the number of distinct
    // colours, and writes it as PNG to pngPath. Throws on a malformed or truncated file.
    public static int[] Check(string ppmPath, string pngPath) {
        byte[] data = File.ReadAllBytes(ppmPath);
        int pos = 0;
        string[] head = new string[4];
        for (int k = 0; k < 4; k++) {
            while (pos < data.Length && (char.IsWhiteSpace((char)data[pos]) || data[pos] == '#')) {
                if (data[pos] == '#') { while (pos < data.Length && data[pos] != '\n') pos++; } else pos++;
            }
            int start = pos;
            while (pos < data.Length && !char.IsWhiteSpace((char)data[pos])) pos++;
            head[k] = System.Text.Encoding.ASCII.GetString(data, start, pos - start);
        }
        pos++;
        if (head[0] != "P6") throw new Exception("not a P6 PPM: " + head[0]);
        int w = int.Parse(head[1]), h = int.Parse(head[2]);
        if (head[3] != "255") throw new Exception("maxval " + head[3]);
        if (data.Length - pos < w * h * 3) throw new Exception("truncated: " + (data.Length - pos) + " of " + (w * h * 3) + " bytes");
        HashSet<int> colours = new HashSet<int>();
        using (Bitmap bmp = new Bitmap(w, h, PixelFormat.Format24bppRgb)) {
            BitmapData bd = bmp.LockBits(new Rectangle(0, 0, w, h), ImageLockMode.WriteOnly, PixelFormat.Format24bppRgb);
            byte[] row = new byte[bd.Stride];
            for (int y = 0; y < h; y++) {
                for (int x = 0; x < w; x++) {
                    int i = pos + (y * w + x) * 3;
                    byte r = data[i], g = data[i + 1], b = data[i + 2];
                    row[x * 3] = b; row[x * 3 + 1] = g; row[x * 3 + 2] = r;
                    colours.Add((r << 16) | (g << 8) | b);
                }
                Marshal.Copy(row, 0, IntPtr.Add(bd.Scan0, y * bd.Stride), bd.Stride);
            }
            bmp.UnlockBits(bd);
            bmp.Save(pngPath, ImageFormat.Png);
        }
        return new int[] { w, h, colours.Count };
    }
}
"@

Write-Host "verify-aurum: output in $out"

Step 'doctor' {
    param($log)
    foreach ($tool in 'cargo', 'python', 'git') {
        if (-not (Get-Command $tool -ErrorAction SilentlyContinue)) { return "$tool not found" }
    }
    $branch = (git rev-parse --abbrev-ref HEAD).Trim()
    $head = (git rev-parse --short HEAD).Trim()
    $dirty = @(git status --porcelain)
    "branch $branch at $head; $($dirty.Count) uncommitted" | Out-File $log -Encoding utf8
    $dirty | Out-File $log -Encoding utf8 -Append
    Write-Host "  branch $branch at $head, $($dirty.Count) uncommitted file(s)"
    $true
}

Step 'build' {
    param($log)
    $code = Run $log 'cargo' @('build', '--release')
    $warnings = @(Select-String -Path $log -Pattern '^warning: ' | Where-Object { $_.Line -notmatch 'generated \d+ warning' }).Count
    Write-Host "  $warnings warning(s)"
    if ($code -ne 0) { return "cargo build --release exited $code" }
    $true
}

Step 'rust-tests' {
    param($log)
    $code = Run $log 'cargo' @('test')
    $summary = (Select-String -Path $log -Pattern '^test result:' | ForEach-Object { $_.Line }) -join '; '
    Write-Host "  $summary"
    if ($code -ne 0) { return "cargo test exited $code" }
    $true
}

Step 'bridge-tests' {
    param($log)
    $code = Run $log 'python' @('-I', '-m', 'unittest', 'discover', '-s', 'tests')
    if ($code -ne 0) { return "python unittest exited $code" }
    $true
}

Step 'compile-proof' {
    param($log)
    $probe = @('check', '--offline', '--manifest-path', 'tests/compile_fail/Cargo.toml', '--target-dir', 'target/compile-fail')
    $code = Run $log 'cargo' $probe
    if ($code -ne 0) { return "the right types do not compile (exit $code)" }
    foreach ($case in @(@('bad', 'E0308'), @('bad-add', 'E0369'))) {
        $caseLog = Join-Path $out "compile-proof-$($case[0]).log"
        $code = Run $caseLog 'cargo' ($probe + @('--features', $case[0]))
        if ($code -eq 0) { return "the '$($case[0])' mistake compiled" }
        if (-not (Select-String -Path $caseLog -Pattern "error\[$($case[1])\]" -Quiet)) { return "the '$($case[0])' mistake failed without $($case[1])" }
    }
    $true
}

$shots = [ordered]@{
    'trade'  = @('--demo', '--tab', 'trade')
    'ticket' = @('--demo', '--tab', 'trade', '--demo-open', 'ticket')
    'locked' = @('--demo', '--demo-state', 'locked', '--tab', 'trade')
    'desk'   = @('--demo', '--demo-open', 'desk')
    'history' = @('--demo', '--tab', 'history')
    'market'  = @('--demo', '--tab', 'market')
    'news'    = @('--demo', '--tab', 'news')
    'allnews' = @('--demo', '--demo-open', 'all-news')
    'guard'   = @('--demo', '--demo-state', 'cooldown', '--tab', 'guard')
    'settings' = @('--demo', '--tab', 'settings')
    'closing' = @('--demo', '--demo-open', 'closing-live')
}

Step 'screenshots' {
    param($log)
    $exe = Join-Path $root 'target\release\Aurum.exe'
    if (-not (Test-Path $exe)) { return 'no release build' }
    foreach ($name in $shots.Keys) {
        $shotArgs = $shots[$name]
        if ($shotArgs -notcontains '--demo') { return "refused: shot '$name' has no --demo" }
        $ppm = Join-Path $out "$name.ppm"
        $code = Run $log 'powershell' (@('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $root 'tools\hidden-shot.ps1'), $exe) + $shotArgs + @('--dump-frame', $ppm))
        if ($code -eq 124) { return "shot '$name' timed out" }
        if ($code -ne 0) { return "shot '$name' exited $code" }
        if (-not (Test-Path $ppm)) { return "shot '$name' wrote no frame" }
    }
    $true
}

Step 'frames' {
    param($log)
    $sizes = @{}
    foreach ($name in $shots.Keys) {
        $ppm = Join-Path $out "$name.ppm"
        if (-not (Test-Path $ppm)) { return "no frame for '$name'" }
        $r = [AurumFrame]::Check($ppm, (Join-Path $out "$name.png"))
        "$name $($r[0])x$($r[1]) $($r[2]) colours" | Out-File $log -Encoding utf8 -Append
        if ($r[0] -lt 1100 -or $r[1] -lt 680) { return "'$name' is $($r[0])x$($r[1]), smaller than the app's minimum window" }
        if ($r[2] -lt 50) { return "'$name' looks blank ($($r[2]) colours)" }
        $sizes["$($r[0])x$($r[1])"] = $true
    }
    if ($sizes.Count -ne 1) { return "frames differ in size: $($sizes.Keys -join ', ')" }
    Write-Host "  $($shots.Count) frames, $($sizes.Keys), PNGs in $out"
    $true
}

Write-Host ''
$results | Format-Table -AutoSize | Out-String | Write-Host
$failed = @($results | Where-Object { $_.Result -ne 'PASS' })
if ($failed.Count -eq 0) {
    Write-Host 'PASS'
    exit 0
}
Write-Host "FAIL ($($failed.Count) step(s))"
exit 1
