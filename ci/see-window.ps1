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

    // A pen that is not there: POINTER_TYPE_INFO, with a POINTER_PEN_INFO in it.
    [StructLayout(LayoutKind.Sequential, Size = 152)] struct Pen {
        public uint Type, Gap;
        public uint Kind, Id, Frame, Flags; public IntPtr Device, Window;
        public Point At, Fine, Raw, RawFine;
        public uint Time, History; public int Data; public uint Keys; public ulong Clock; public int Change, Gap2;
        public uint PenFlags, Mask, Pressure, Turn; public int TiltX, TiltY;
    }
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr CreateSyntheticPointerDevice(uint kind, uint most, uint feedback);
    [DllImport("user32.dll", SetLastError = true)] static extern bool InjectSyntheticPointerInput(IntPtr device, ref Pen pen, uint many);
    static IntPtr pen;
    public static void Tap(int x, int y) {
        if (pen == IntPtr.Zero) pen = CreateSyntheticPointerDevice(3, 1, 1);
        foreach (uint flags in new uint[] { 0x20002, 0x10006, 0x40002 }) { // it comes near, touches, leaves
            var p = new Pen { Type = 3, Kind = 3, Flags = flags, Mask = 1, Pressure = flags == 0x10006 ? 512u : 0u };
            p.At = new Point { X = x, Y = y };
            if (!InjectSyntheticPointerInput(pen, ref p, 1)) throw new System.ComponentModel.Win32Exception();
            System.Threading.Thread.Sleep(100);
        }
    }
}
"@

# A pen taps on the menu File, and it has to open: Windows has to make the mouse of it that our window knows.
function Test-Pen($window) {
    $corner = New-Object Win+Point
    [Win]::ClientToScreen($window, [ref]$corner) | Out-Null
    $list = {
        $seen = New-Object System.Drawing.Bitmap 160, 200
        $at = New-Object System.Drawing.Point ($corner.X + 20), ($corner.Y + 55)
        [System.Drawing.Graphics]::FromImage($seen).CopyFromScreen($at, [System.Drawing.Point]::Empty, $seen.Size)
        $seen
    }
    $before = & $list
    $changed = {
        $after = & $list
        $new = 0
        foreach ($x in 0..15) { foreach ($y in 0..19) {
            if ($before.GetPixel($x * 10, $y * 10) -ne $after.GetPixel($x * 10, $y * 10)) { $new++ }
        } }
        if ($new -gt 100) { $after.Save("$(Resolve-Path $Pictures)\pen.png") }
        Write-Host "pen: $new of 320 places changed"
        $new
    }
    [Win]::Tap($corner.X + 33, $corner.Y + 27)
    Wait-For "a tap of the pen on File did not open it" 30 { (& $changed) -gt 100 }
    # left open it would lie over the bar at the bottom that is looked at next
    [Win]::Tap($corner.X + 33, $corner.Y + 27)
    Wait-For "a second tap of the pen on File did not close it" 30 { (& $changed) -lt 100 }
}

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
        if (-not $lose) { Test-Pen $window }
        Wait-For "the card was not lost" 30 { @(Get-Content $said).Count -ge $losses }
        [Win]::SetWindowPos($window, [IntPtr](-1), 40, 40, 720, 640, 0) | Out-Null
        Wait-For "the drawing did not follow the window's size" 30 { Test-Drawing $window "window$name-resized" }
        $app.CloseMainWindow() | Out-Null
        # as in see-window.sh: the software driver makes the engine's programs while it draws
        if (-not $app.WaitForExit(60000)) { throw "it did not close" }
        if ($app.ExitCode -ne 0) { throw "it closed with code $($app.ExitCode)" }
        Write-Host "opened, drew, lost its card $losses times, followed its size and closed"
    } finally {
        if (-not $app.HasExited) { $app.Kill() }
    }
}
