foreach ($hive in 'HKLM:\SOFTWARE\Microsoft\Speech\Voices\Tokens', 'HKLM:\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens') {
  Write-Output "=== $hive ==="
  if (Test-Path $hive) {
    foreach ($k in Get-ChildItem $hive) {
      $p = Get-ItemProperty $k.PSPath
      Write-Output ($k.PSChildName + '  ->  ' + $p.'(default)')
    }
  }
}
