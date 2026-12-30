# SPDX-License-Identifier: GPL-3.0-or-later
# Starts Orrastra as a person would and looks at the screen: the window must open, show its drawing, follow a change
# of size, and close cleanly. Saves what it saw.
#     pwsh ci/see-window.ps1 orrastra.exe PICTURES
param([Parameter(Mandatory)] $Program, [Parameter(Mandatory)] $Pictures)
$ErrorActionPreference = "Stop"
New-Item -ItemType Directory -Force $Pictures | Out-Null
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type @"
using System; using System.Runtime.InteropServices;
public static class Win {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out Rect r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr w, ref Point p);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int cx, int cy, uint flags);
}
"@

function Test-Drawing($window, $name) {
    $inside = New-Object Win+Rect; $corner = New-Object Win+Point
    [Win]::GetClientRect($window, [ref]$inside) | Out-Null
    [Win]::ClientToScreen($window, [ref]$corner) | Out-Null
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $seen = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
    [System.Drawing.Graphics]::FromImage($seen).CopyFromScreen(0, 0, 0, 0, $seen.Size)
    $seen.Save("$(Resolve-Path $Pictures)\$name.png")
    $at = { param($x, $y) $c = $seen.GetPixel($corner.X + $x, $corner.Y + $y); "{0:x2}{1:x2}{2:x2}" -f $c.R, $c.G, $c.B }
    # the ground between the parts, the bar at the bottom, and words in the bar at the top
    $edge = & $at 2 2
    $bar = & $at ([int]($inside.Right / 2)) ($inside.Bottom - 12)
    $words = @(10..200 | Where-Object { (& $at $_ 27) -gt "c0c0c0" }).Count
    Write-Host "$name`: $($inside.Right) x $($inside.Bottom), edge $edge, bar $bar, $words bright places in the menus"
    $edge -eq "1c1c1c" -and $bar -eq "2e2e2e" -and $words -gt 5
}

function Wait-For($what, $seconds, [scriptblock] $test) {
    $until = (Get-Date).AddSeconds($seconds)
    while (-not (& $test)) {
        if ((Get-Date) -gt $until) { throw "after $seconds s: $what" }
        Start-Sleep -Milliseconds 500
    }
}

# Once as it is, and once losing its graphics card twice: the window has to go on and follow its size.
foreach ($lose in "", "5 1") {
    $name = if ($lose) { "-lost" } else { "" }
    $losses = @($lose -split " " | Where-Object { $_ }).Count
    $env:ORRASTRA_LOSE_CARD = $lose  # crates/app/src/lost.rs
    $said = Join-Path (Resolve-Path $Pictures) "said$name.txt"
    $app = Start-Process $Program -PassThru -RedirectStandardError $said
    $null = $app.Handle  # without this its exit code is lost
    try {
        # winit has a window of its own that nobody sees and that has no name; ours comes a little later
        Wait-For "no window" 60 {
            $app.Refresh()
            if ($app.HasExited) { throw "it stopped by itself, code $($app.ExitCode)" }
            $app.MainWindowTitle -like "*Orrastra*"
        }
        $window = $app.MainWindowHandle
        Write-Host "window: $($app.MainWindowTitle)"
        [Win]::SetWindowPos($window, [IntPtr](-1), 40, 40, 900, 600, 0) | Out-Null  # on top of everything
        Wait-For "the drawing is not on screen" 30 { Test-Drawing $window "window$name" }
        Wait-For "the card was not lost" 30 { @(Get-Content $said).Count -ge $losses }
        [Win]::SetWindowPos($window, [IntPtr](-1), 40, 40, 720, 640, 0) | Out-Null
        Wait-For "the drawing did not follow the window's size" 30 { Test-Drawing $window "window$name-resized" }
        $app.CloseMainWindow() | Out-Null
        if (-not $app.WaitForExit(15000)) { throw "it did not close" }
        if ($app.ExitCode -ne 0) { throw "it closed with code $($app.ExitCode)" }
        Write-Host "opened, drew, lost its card $losses times, followed its size and closed"
    } finally {
        if (-not $app.HasExited) { $app.Kill() }
    }
}
