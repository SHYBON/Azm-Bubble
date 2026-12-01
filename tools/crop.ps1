param([string]$In,[string]$Out,[int]$X,[int]$Y,[int]$W,[int]$H)
Add-Type -AssemblyName System.Drawing
$b=[Drawing.Bitmap]::FromFile($In)
$r=New-Object Drawing.Rectangle ([Math]::Max(0,$X),[Math]::Max(0,$Y),[Math]::Min($W,$b.Width-[Math]::Max(0,$X)),[Math]::Min($H,$b.Height-[Math]::Max(0,$Y)))
$c=New-Object Drawing.Bitmap ($r.Width,$r.Height)
$g=[Drawing.Graphics]::FromImage($c); $g.DrawImage($b,(New-Object Drawing.Point(0,0)),$r,[Drawing.GraphicsUnit]::Pixel); $g.Dispose()
$c.Save($Out,[Drawing.Imaging.ImageFormat]::Png); $c.Dispose(); $b.Dispose()
Write-Output "crop $r -> $Out"
