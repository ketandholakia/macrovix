#Requires -Version 7.5
# Launches the real production Studio executable, verifies window startup, captures a
# screenshot as evidence and closes the window cleanly. No CorelDRAW or bridge activation.
param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\macrovix-studio.exe'),
    # Deliberate evidence copies belong in docs/evidence (committed explicitly); the
    # default keeps run artifacts in a gitignored directory so verification never
    # creates unexpected untracked files inside tracked paths.
    [string]$EvidenceDirectory = (Join-Path $PSScriptRoot '..\smoke-artifacts')
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

if (-not (Test-Path $Executable)) { throw "Studio executable not found: $Executable" }
$item = Get-Item $Executable
"artifact=$($item.FullName) size=$($item.Length) modified=$($item.LastWriteTimeUtc.ToString('o'))"

if (-not (Test-Path $EvidenceDirectory)) { New-Item -ItemType Directory -Path $EvidenceDirectory | Out-Null }
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'

$process = Start-Process -FilePath $Executable -PassThru
try {
    $deadline = (Get-Date).AddSeconds(45)
    $title = $null
    while ((Get-Date) -lt $deadline) {
        $process.Refresh()
        if ($process.HasExited) { throw "Studio exited during startup with code $($process.ExitCode)." }
        if ($process.MainWindowTitle) { $title = $process.MainWindowTitle; break }
        Start-Sleep -Milliseconds 250
    }
    if (-not $title) { throw 'Studio window did not appear within 45 seconds.' }
    "window-title=$title pid=$($process.Id)"

    $process.Refresh()
    if ($process.MainWindowHandle -eq [IntPtr]::Zero) { throw 'No main window handle.' }
    Start-Sleep -Seconds 2 # let the WebView finish first paint before capture

    Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class WindowCapture {
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    public struct RECT { public int Left, Top, Right, Bottom; }
}
'@
    $rect = New-Object WindowCapture+RECT
    [WindowCapture]::GetWindowRect($process.MainWindowHandle, [ref]$rect) | Out-Null
    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    if ($width -le 0 -or $height -le 0) { throw 'Window rectangle is empty.' }
    "window-rect=${width}x${height} at $($rect.Left),$($rect.Top)"

    # PrintWindow targets the Studio window itself, so occluding windows from other
    # applications can never appear in the evidence image.
    $bitmap = New-Object System.Drawing.Bitmap($width, $height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()
    # PW_RENDERFULLCONTENT renders WebView2 composition output correctly.
    [WindowCapture]::PrintWindow($process.MainWindowHandle, $hdc, 2) | Out-Null
    $graphics.ReleaseHdc($hdc)
    $screenshot = Join-Path $EvidenceDirectory "desktop-smoke-$stamp.png"
    $bitmap.Save($screenshot, [System.Drawing.Imaging.ImageFormat]::Png)
    $graphics.Dispose(); $bitmap.Dispose()
    "screenshot=$screenshot"
} finally {
    if (-not $process.HasExited) {
        # Close like an operator would: WM_CLOSE to the main window, then confirm exit.
        $process.CloseMainWindow() | Out-Null
        if (-not $process.WaitForExit(10000)) { $process.Kill(); throw 'Studio ignored WM_CLOSE and was killed.' }
    }
    $process.Refresh()
    "exit-code=$($process.ExitCode) exited=$($process.HasExited)"
}
if ($process.ExitCode -ne 0) { throw "Studio exited with code $($process.ExitCode)." }
'PASS desktop smoke: window startup, evidence capture and clean shutdown.'
