# icon.ps1 FOLDER OUT: what Explorer shows for the programs in a folder: small in its lists, and large.
$folder, $out = (Resolve-Path $args[0]).Path, (Resolve-Path $args[1]).Path
Add-Type -AssemblyName System.Drawing
foreach ($exe in Get-ChildItem "$folder/*.exe") {
  $icon = [System.Drawing.Icon]::ExtractAssociatedIcon($exe.FullName)
  "$($exe.Name): $($exe.Length) bytes, the shell's icon $($icon.Width) x $($icon.Height)"
  $icon.ToBitmap().Save("$out/explorer-$($exe.BaseName).png")
}
Start-Process explorer.exe "`"$folder`""
Start-Sleep 6
$shell = New-Object -ComObject Shell.Application
$view = @($shell.Windows() | Where-Object { $_.Document -and $_.Document.Folder.Self.Path -eq $folder })[0]
if (-not $view) { "NO RESULT: Explorer's window was not found"; exit 1 }
# (4: details, 1: icons)
foreach ($look in @("details", 4, 16), @("medium", 1, 48), @("large", 1, 96), @("largest", 1, 256)) {
  $view.Document.CurrentViewMode = $look[1]
  if ($look[1] -eq 1) { $view.Document.IconSize = $look[2] }
  Start-Sleep 3
  "$($look[0]): view $($view.Document.CurrentViewMode), icons of $($view.Document.IconSize)"
  python -c "from PIL import ImageGrab; ImageGrab.grab().save(r'$out/explorer-$($args[2])-$($look[0]).png')"
}
$view.Quit()
