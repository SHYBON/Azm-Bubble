param(
    [Parameter(Mandatory = $true)][string]$Path,
    [int]$X = 0, [int]$Y = 0, [int]$W = -1, [int]$H = -1
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;

public static class AzmHue {
    public static string Scan(string path, int x, int y, int w, int h) {
        using (Bitmap full = new Bitmap(path)) {
            if (w < 0) w = full.Width;
            if (h < 0) h = full.Height;
            x = Math.Max(0, Math.Min(x, full.Width - 1));
            y = Math.Max(0, Math.Min(y, full.Height - 1));
            w = Math.Min(w, full.Width - x);
            h = Math.Min(h, full.Height - y);
            Rectangle rect = new Rectangle(x, y, w, h);
            BitmapData data = full.LockBits(rect, ImageLockMode.ReadOnly, PixelFormat.Format32bppArgb);
            int stride = data.Stride / 4;
            int[] buf = new int[stride * data.Height];
            Marshal.Copy(data.Scan0, buf, 0, buf.Length);
            full.UnlockBits(data);
            long cyan = 0, green = 0;
            int cx0 = int.MaxValue, cy0 = int.MaxValue, cx1 = -1, cy1 = -1;
            int gx0 = int.MaxValue, gy0 = int.MaxValue, gx1 = -1, gy1 = -1;
            for (int row = 0; row < h; row++) {
                for (int col = 0; col < w; col++) {
                    int px = buf[row * stride + col];
                    int b = px & 0xFF;
                    int g = (px >> 8) & 0xFF;
                    int r = (px >> 16) & 0xFF;
                    if (g > 140 && b > 170 && (g - r) > 60 && (b - r) > 60) {
                        cyan++;
                        if (col < cx0) cx0 = col;
                        if (row < cy0) cy0 = row;
                        if (col > cx1) cx1 = col;
                        if (row > cy1) cy1 = row;
                        continue;
                    }
                    if (g > 120 && (g - b) > 40 && (g - r) > 30) {
                        green++;
                        if (col < gx0) gx0 = col;
                        if (row < gy0) gy0 = row;
                        if (col > gx1) gx1 = col;
                        if (row > gy1) gy1 = row;
                    }
                }
            }
            System.Text.StringBuilder sb = new System.Text.StringBuilder();
            sb.Append("region " + x + "," + y + " " + w + "x" + h + "  image " + full.Width + "x" + full.Height + "\n");
            sb.Append("cyan pixels  : " + cyan);
            if (cyan > 0) sb.Append("   box x " + (x + cx0) + "-" + (x + cx1) + " y " + (y + cy0) + "-" + (y + cy1));
            sb.Append("\ngreen pixels : " + green);
            if (green > 0) sb.Append("   box x " + (x + gx0) + "-" + (x + gx1) + " y " + (y + gy0) + "-" + (y + gy1));
            return sb.ToString();
        }
    }
}
"@ -ReferencedAssemblies System.Drawing,System.Windows.Forms

[AzmHue]::Scan($Path, $X, $Y, $W, $H)
