param([string]$In)
Add-Type -AssemblyName System.Drawing
$b=[Drawing.Bitmap]::FromFile($In)
$minX=999999;$minY=999999;$maxX=-1;$maxY=-1;$n=0
for($y=0;$y -lt $b.Height;$y+=4){
  $row=$null
  for($x=0;$x -lt $b.Width;$x+=4){
    $p=$b.GetPixel($x,$y)
    if($p.G -gt 120 -and $p.B -gt 90 -and $p.R -lt 140 -and $p.G -gt ($p.R+40)){
      $n++; if($x -lt $minX){$minX=$x}; if($x -gt $maxX){$maxX=$x}; if($y -lt $minY){$minY=$y}; if($y -gt $maxY){$maxY=$y}
    }
  }
}
Write-Output ("$In tealish=$n box=[$minX,$minY -> $maxX,$maxY]")
$b.Dispose()
