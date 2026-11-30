# Opens a PDF in rPDF, presses a round of Vim keys, and saves a picture of the
# window after each one, so the keys can be checked through the real window and
# not only in the unit tests. Look through the pictures afterwards: each is
# named after the keys just pressed, and the status line shows the page, zoom,
# turn and search.
#
# The keys are posted straight to rPDF's window, never to whichever window has
# the focus, so the run can go on while you work. The window does appear on
# screen while it runs. Run from Windows PowerShell (powershell.exe), which
# has System.Drawing for the pictures:
#
#   powershell -File tests\manual\keys.ps1 -Pdf 'C:\path\to\some.pdf'
#
# The PDF needs ten or more pages and the word given as -Word somewhere in it.
#Requires -PSEdition Desktop
param(
    [Parameter(Mandatory)] [string] $Pdf,
    [string] $Word = 'the',
    # The debug build when not given.
    [string] $Program,
    [string] $Pictures = (Join-Path $env:TEMP 'rpdf-keys')
)
$ErrorActionPreference = 'Stop'
# Windows PowerShell leaves $PSScriptRoot empty in parameter defaults.
if (-not $Program) { $Program = Join-Path $PSScriptRoot '..\..\..\..\target\debug\rPDF.exe' }

Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
public static class Window {
    [StructLayout(LayoutKind.Sequential)] struct RECT { public int Left, Top, Right, Bottom; }
    delegate bool EnumProc(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint process);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out RECT rect);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern uint MapVirtualKey(uint code, uint type);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();

    // The GL driver gives the process a tiny hidden window too; rPDF's own is
    // its largest visible one.
    public static IntPtr Of(int process) {
        IntPtr best = IntPtr.Zero; long bestArea = 0;
        EnumWindows((w, d) => {
            uint owner; RECT r;
            GetWindowThreadProcessId(w, out owner);
            if (owner == (uint)process && IsWindowVisible(w) && GetWindowRect(w, out r)) {
                long area = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
                if (area > bestArea) { bestArea = area; best = w; }
            }
            return true;
        }, IntPtr.Zero);
        return bestArea > 10000 ? best : IntPtr.Zero;
    }

    public static void Picture(IntPtr window, string path) {
        RECT r; GetWindowRect(window, out r);
        using (var bitmap = new Bitmap(r.Right - r.Left, r.Bottom - r.Top)) {
            using (var g = Graphics.FromImage(bitmap)) {
                IntPtr dc = g.GetHdc();
                PrintWindow(window, dc, 2); // PW_RENDERFULLCONTENT, for GPU-drawn windows
                g.ReleaseHdc(dc);
            }
            bitmap.Save(path, ImageFormat.Png);
        }
    }

    const uint KEYDOWN = 0x100, KEYUP = 0x101, CHAR = 0x102;
    // F24 types nothing itself, so the window's message loop adds no character
    // of its own to the one posted after it.
    const uint F24 = 0x87;

    static void Press(IntPtr window, uint vk, char text) {
        uint scan = MapVirtualKey(vk, 0);
        IntPtr down = (IntPtr)(1 | (scan << 16));
        IntPtr up = (IntPtr)(long)(1u | (scan << 16) | (1u << 30) | (1u << 31));
        PostMessage(window, KEYDOWN, (IntPtr)vk, down);
        // The window only reads a character that follows a key going down.
        if (text != '\0') PostMessage(window, CHAR, (IntPtr)text, down);
        PostMessage(window, KEYUP, (IntPtr)vk, up);
        // Enter and Escape make a character of their own once read; letting
        // each press be read before the next keeps that from joining the next key.
        System.Threading.Thread.Sleep(40);
    }

    // Each character as its own key press, Shift or not, whatever the real keyboard holds.
    public static void Type(IntPtr window, string text) {
        foreach (char c in text) Press(window, F24, c);
    }

    public static void Enter(IntPtr window) { Press(window, 0x0D, '\0'); }
    public static void Escape(IntPtr window) { Press(window, 0x1B, '\0'); }
}
"@

# Window sizes in true pixels, so the pictures are not cut off on a scaled screen.
[Window]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force -Path $Pictures | Out-Null
$rpdf = Start-Process -FilePath $Program -ArgumentList "`"$Pdf`"" -PassThru
try {
    $deadline = (Get-Date).AddSeconds(20)
    while (($window = [Window]::Of($rpdf.Id)) -eq [IntPtr]::Zero) {
        if ((Get-Date) -gt $deadline) { throw 'rPDF showed no window.' }
        Start-Sleep -Milliseconds 100
    }
    Start-Sleep -Milliseconds 1500

    function Step([string] $Name, [scriptblock] $Keys) {
        if ($rpdf.HasExited) { throw "rPDF closed before '$Name', with exit code $($rpdf.ExitCode)." }
        & $Keys
        Start-Sleep -Milliseconds 900
        [Window]::Picture($window, (Join-Path $Pictures "$Name.png"))
        "  $Name"
    }
    Step '01 opened' {}
    Step '02 3J, page 4' { [Window]::Type($window, '3J') }
    Step '03 5j, down a little' { [Window]::Type($window, '5j') }
    Step '04 search' { [Window]::Type($window, "/$Word"); [Window]::Enter($window) }
    Step '05 n, next match' { [Window]::Type($window, 'n') }
    Step '06 N, back again' { [Window]::Type($window, 'N') }
    Step '07 i, dark' { [Window]::Type($window, 'i') }
    Step '08 r, turned right' { [Window]::Type($window, 'r') }
    Step '09 Esc rrr i a, upright and whole page' { [Window]::Escape($window); [Window]::Type($window, 'rrria') }
    Step '10 ++, zoomed in' { [Window]::Type($window, '++') }
    Step '11 10gg, page 10' { [Window]::Type($window, '10gg') }
    Step '12 colon 2, page 2' { [Window]::Type($window, ':2'); [Window]::Enter($window) }
    Step '13 s, fit width' { [Window]::Type($window, 's') }
    Step '14 G, last page' { [Window]::Type($window, 'G') }
    [Window]::Type($window, 'q')
    if (-not $rpdf.WaitForExit(5000)) { throw 'q did not close rPDF.' }
    "q closed rPDF. Pictures are in $Pictures"
} finally {
    if (-not $rpdf.HasExited) { Stop-Process -Id $rpdf.Id -Force }
}
