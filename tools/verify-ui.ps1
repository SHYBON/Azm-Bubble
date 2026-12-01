param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$OutDir,
    [string]$Question = "hello"
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;

public static class AzmProbe {
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc cb, IntPtr lp);
    delegate bool EnumProc(IntPtr h, IntPtr lp);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] static extern int GetWindowTextLength(IntPtr h);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int max);
    [DllImport("user32.dll")] static extern uint SendInput(uint n, INPUT[] inputs, int size);
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();

    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct KEYBDINPUT { public ushort wVk, wScan; public uint dwFlags, time; public IntPtr extra; }
    [StructLayout(LayoutKind.Sequential)] struct INPUT { public uint type; public KEYBDINPUT ki; public long pad; }

    public class Win { public long Hwnd; public int Left, Top, Width, Height; public bool Visible; public string Title; }

    public static void Aware() { SetProcessDPIAware(); }

    public static List<Win> Windows(uint target) {
        var list = new List<Win>();
        EnumWindows((h, lp) => {
            uint pid; GetWindowThreadProcessId(h, out pid);
            if (pid != target) return true;
            RECT r; if (!GetWindowRect(h, out r)) return true;
            int len = GetWindowTextLength(h);
            var sb = new StringBuilder(len + 2);
            if (len > 0) GetWindowText(h, sb, sb.Capacity);
            list.Add(new Win {
                Hwnd = h.ToInt64(), Left = r.Left, Top = r.Top,
                Width = r.Right - r.Left, Height = r.Bottom - r.Top,
                Visible = IsWindowVisible(h), Title = sb.ToString()
            });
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
        seq.Add(Key(vk, 0, 0));
        seq.Add(Key(vk, 0, 2));
        for (int i = mods.Length - 1; i >= 0; i--) seq.Add(Key(mods[i], 0, 2));
        SendInput((uint)seq.Count, seq.ToArray(), Marshal.SizeOf(typeof(INPUT)));
    }

    public static void Type(string text) {
        var seq = new List<INPUT>();
        foreach (char c in text) {
            seq.Add(Key(0, (ushort)c, 4));
            seq.Add(Key(0, (ushort)c, 6));
        }
        seq.Add(Key(0x0D, 0, 0));
        seq.Add(Key(0x0D, 0, 2));
        SendInput((uint)seq.Count, seq.ToArray(), Marshal.SizeOf(typeof(INPUT)));
    }

    public static long Foreground() { return GetForegroundWindow().ToInt64(); }

    public static void Shot(string path) {
        Rectangle b = System.Windows.Forms.SystemInformation.VirtualScreen;
        using (var bmp = new Bitmap(b.Width, b.Height, PixelFormat.Format32bppArgb))
        using (var g = Graphics.FromImage(bmp)) {
            g.CopyFromScreen(b.Left, b.Top, 0, 0, b.Size);
            bmp.Save(path, ImageFormat.Png);
        }
    }
}
"@ -ReferencedAssemblies System.Drawing,System.Windows.Forms

$OutDir = [IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
[AzmProbe]::Aware()

$running = @(Get-Process -Name "azm-bubble" -ErrorAction SilentlyContinue)
if ($running.Count -gt 0) { throw "azm-bubble already running (pid $($running[0].Id)) - refusing to stack instances" }

$report = [ordered]@{ steps = @() }
$p = Start-Process -FilePath $Exe -PassThru
Start-Sleep -Seconds 5

function Take([string]$name, [string]$note) {
    $file = Join-Path $OutDir "$name.png"
    [AzmProbe]::Shot($file)
    $wins = @([AzmProbe]::Windows([uint32]$p.Id) | Where-Object { $_.Width -gt 1 }) |
        ForEach-Object { @{ hwnd = $_.Hwnd; visible = $_.Visible; w = $_.Width; h = $_.Height; x = $_.Left; y = $_.Top } }
    $script:report.steps += @{ note = $note; shot = $file; windows = $wins; foreground = [AzmProbe]::Foreground() }
    return $wins
}

$orb = Take "01-orb" "after launch"
[Console]::Out.WriteLine("orb pass: visible=" + (@($orb | Where-Object { $_.visible }).Count))

# Ctrl = 0x11, Alt = 0x12, Space = 0x20
[AzmProbe]::Hotkey(0x20, 0x11, 0x12)
Start-Sleep -Milliseconds 1200
$opened = Take "02-panel" "after global shortcut"
$panel = @($opened | Where-Object { $_.visible -and $_.w -gt 300 })
[Console]::Out.WriteLine("panel pass: " + $panel.Count + " large visible window(s)")

if ($panel.Count -gt 0) {
    [AzmProbe]::Type($Question)
    Start-Sleep -Seconds 4
    Take "03-ask" "after typing a question" | Out-Null
    [AzmProbe]::Hotkey(0x20, 0x11, 0x12)
    Start-Sleep -Milliseconds 900
    Take "04-closed" "after second shortcut press" | Out-Null
}

$report.pid = $p.Id
$report | ConvertTo-Json -Depth 8 | Set-Content -Path (Join-Path $OutDir "report.json") -Encoding UTF8

Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 600
[Console]::Out.WriteLine("stopped pid " + $p.Id + " remaining=" + (@(Get-Process -Name "azm-bubble" -ErrorAction SilentlyContinue).Count))
