param([string]$In)
Add-Type -AssemblyName System.Drawing
$b=[Drawing.Bitmap]::FromFile($In)
$cols=@{}
for($y=0;$y -lt $b.Height;$y+=7){ for($x=0;$x -lt $b.Width;$x+=7){ $p=$b.GetPixel($x,$y); $k="$($p.R),$($p.G),$($p.B)"; if($cols.ContainsKey($k)){$cols[$k]++}else{$cols[$k]=1} } }
Write-Output ("$In " + $b.Width + "x" + $b.Height)
$cols.GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 6 | ForEach-Object { Write-Output ("  rgb(" + $_.Key + ") x" + $_.Value) }
$b.Dispose()
