$rows = @()
foreach ($hive in 'HKLM:\SOFTWARE\Microsoft\Speech\Voices\Tokens', 'HKLM:\SOFTWARE\Microsoft\Speech_OneCore\Voices\Tokens') {
  if (Test-Path $hive) {
    foreach ($k in Get-ChildItem $hive) {
      $p = Get-ItemProperty $k.PSPath
      $name = $p.'(default)'
      $lang = ''
      $attr = $p.Attributes
      if ($attr -match 'Language=([0-9A-Fa-f]+)') { $lang = $Matches[1] }
      $rows += [pscustomobject]@{ Hive = ($hive -split '\\')[-2]; Name = $name; LangHex = $lang }
    }
  }
}
$rows | Format-Table -AutoSize | Out-String -Width 220
Write-Output "=== registered TTS (WinRT / OneCore extra) ==="
Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Speech\Holographic' -ErrorAction SilentlyContinue | ForEach-Object { $_.PSChildName }
