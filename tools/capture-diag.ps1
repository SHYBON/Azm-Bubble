param([Parameter(Mandatory = $true)][string]$Exe,[Parameter(Mandatory = $true)][string]$OutDir)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;

public static class AzmCap {
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    delegate bool EnumProc(IntPtr h, IntPtr lp);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] static extern int GetClientRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern IntPtr GetDC(IntPtr h);
    [DllImport("user32.dll")] static extern int ReleaseDC(IntPtr h, IntPtr dc);

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public KEYBDINPUT ki; public long pad; }
    public class Win { public long Hwnd; public int Left, Top, Width, Height; public bool Visible; }

    public static void Aware() { SetProcessDPIAware(); }
    public static POINT Cursor() { POINT p; GetCursorPos(out p); return p; }

    public static List<Win> Windows(uint target) {
        var list = new List<Win>();
        EnumWindows((h, lp) => {
            uint pid; GetWindowThreadProcessId(h, out pid);
            if (pid != target) return true;
            RECT r; if (!GetWindowRect(h, out r)) return true;
            list.Add(new Win { Hwnd = h.ToInt64(), Left = r.Left, Top = r.Top,
                Width = r.Right - r.Left, Height = r.Bottom - r.Top, Visible = IsWindowVisible(h) });
            return true;
        }, IntPtr.Zero);
        return list;
    }

    static INPUT Key(ushort vk, ushort scan, uint flags) {
        return new INPUT { type = 1, ki = new KEYBDINPUT { wVk = vk, wScan = scan, dwFlags = flags } };
    }
    public static void Hotkey(ushort vk, params ushort[] mods) {
        var seq = new List<INPUT>();
        foreach (var m in mods) seq.Add(Key(m, 0, 0));
        seq.Add(Key(vk, 0, 0)); seq.Add(Key(vk, 0, 2));
        for (int i = mods.Length - 1; i >= 0; i--) seq.Add(Key(mods[i], 0, 2));
        SendInput((uint)seq.Count, seq.ToArray(), Marshal.SizeOf(typeof(INPUT)));
    }

    public static void Screen(string path) {
        Rectangle b = System.Windows.Forms.SystemInformation.VirtualScreen;
        using (var bmp = new Bitmap(b.Width, b.Height, PixelFormat.Format32bppArgb))
        using (var g = Graphics.FromImage(bmp)) {
            g.CopyFromScreen(b.Left, b.Top, 0, 0, b.Size);
            bmp.Save(path, ImageFormat.Png);
        }
    }

    // PW_RENDERFULLCONTENT = 2: the documented way to get DirectComposition / WebView2 pixels.
    public static bool WindowBitmap(long hwnd, string path) {
        IntPtr h = new IntPtr(hwnd);
        RECT r; if (!GetWindowRect(h, out r)) return false;
        int w = r.Right - r.Left, hh = r.Bottom - r.Top;
        if (w < 2 || hh < 2) return false;
        using (var bmp = new Bitmap(w, hh, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(bmp)) {
                IntPtr dc = g.GetHdc();
                bool ok = PrintWindow(h, dc, 2);
                g.ReleaseHdc(dc);
                if (!ok) return false;
                bmp.Save(path, ImageFormat.Png);
            }
        }
        return true;
    }

    public static string Stats(string path, int x, int y, int w, int hh) {
        using (var b = new Bitmap(path)) {
            long sum = 0, distinct = 0; var seen = new HashSet<int>();
            int x0 = Math.Max(0, x), y0 = Math.Max(0, y);
            int x1 = Math.Min(b.Width, x0 + w), y1 = Math.Min(b.Height, y0 + hh);
            for (int yy = y0; yy < y1; yy += 2) for (int xx = x0; xx < x1; xx += 2) {
                Color c = b.GetPixel(xx, yy);
                int key = (c.R << 16) | (c.G << 8) | c.B;
                sum += (c.R + c.G + c.B) / 3;
                if (seen.Add(key)) distinct++;
            }
            int n = Math.Max(1, ((y1 - y0) / 2) * ((x1 - x0) / 2));
            return "avg=" + (sum / n) + " colors=" + distinct;
        }
    }
}
"@ -ReferencedAssemblies System.Drawing,System.Windows.Forms

$OutDir = [IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
[AzmCap]::Aware()
if (@(Get-Process -Name "azm-bubble" -ErrorAction SilentlyContinue).Count -gt 0) { throw "instance already running" }

$before = Join-Path $OutDir "control-before.png"
[AzmCap]::Screen($before)

$p = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Seconds 5
$live = Join-Path $OutDir "with-orb.png"
[AzmCap]::Screen($live)
[AzmCap]::Hotkey(0x20, 0x11, 0x12)
Start-Sleep -Seconds 2
$open = Join-Path $OutDir "with-panel.png"
[AzmCap]::Screen($open)

$wins = @([AzmCap]::Windows([uint32]$p.Id) | Where-Object { $_.Visible -and $_.Width -gt 30 })
foreach ($w in $wins) {
    $tag = "hwnd-$($w.Hwnd)"
    $ok = [AzmCap]::WindowBitmap($w.Hwnd, (Join-Path $OutDir "print-$tag.png"))
    Write-Output ("hwnd={0} rect=({1},{2}) {3}x{4} printWindow={5}" -f $w.Hwnd, $w.Left, $w.Top, $w.Width, $w.Height, $ok)
    Write-Output ("   screen-copy   " + [AzmCap]::Stats($open, $w.Left, $w.Top, $w.Width, $w.Height))
    Write-Output ("   control-before " + [AzmCap]::Stats($before, $w.Left, $w.Top, $w.Width, $w.Height))
    if ($ok) { Write-Output ("   print-window   " + [AzmCap]::Stats((Join-Path $OutDir "print-$tag.png"), 0, 0, $w.Width, $w.Height)) }
}

Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 500
Write-Output ("cursor=" + [AzmCap]::Cursor().X + "," + [AzmCap]::Cursor().Y + " remaining=" + @(Get-Process -Name "azm-bubble" -ErrorAction SilentlyContinue).Count)
