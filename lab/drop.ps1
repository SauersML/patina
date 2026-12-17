# drop.ps1 OUT APP SONG_A SONG_B: lab only, on GitHub's Windows. Songs are dragged from an Explorer window into Patina's with a real pointer:
# into one without a song, and then a second one onto the first. Which song stands there is told by its picture: each is opened once by its
# name first, as a model. What the screen shows is in OUT\*.png, what was said in OUT\said.txt, with RESULT in front of what counts.
param([string]$Out, [string]$App, [string]$SongA, [string]$SongB)
New-Item -ItemType Directory -Force $Out | Out-Null
Start-Transcript "$Out\said.txt" | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing, UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class Hand {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
  [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr w, IntPtr after, int x, int y, int wide, int high, uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
}
"@
[Hand]::SetProcessDPIAware() | Out-Null
$none = [UIntPtr]::Zero
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
# (side by side: Explorer on the left, Patina from here on, its right end off the screen, so that neither covers the other)
$left = 450; $high = $screen.Height - 60
"the screen is $($screen.Width) by $($screen.Height); $([Environment]::OSVersion.VersionString)"

# A picture of the screen, kept as NAME, and what is Patina's in it as 60 by 36 numbers
function Shot($name) {
  $picture = New-Object System.Drawing.Bitmap $screen.Width, $screen.Height
  $pen = [System.Drawing.Graphics]::FromImage($picture)
  $small = New-Object System.Drawing.Bitmap 60, 36
  try {
    $pen.CopyFromScreen(0, 0, 0, 0, $picture.Size); $picture.Save("$Out\$name.png")
    $part = New-Object System.Drawing.Rectangle ($left + 10), 40, ($screen.Width - $left - 10), ($high - 50)
    $patina = $picture.Clone($part, $picture.PixelFormat)
    $small = New-Object System.Drawing.Bitmap $patina, 60, 36; $patina.Dispose()
  } catch { Write-Host "no picture ${name}: $_" }
  $numbers = foreach ($y in 0..35) { foreach ($x in 0..59) { $p = $small.GetPixel($x, $y); [int]$p.R; [int]$p.G; [int]$p.B } }
  $pen.Dispose(); $picture.Dispose(); $small.Dispose()
  return , $numbers
}
function Far($a, $b) { $sum = 0; for ($i = 0; $i -lt $a.Count; $i++) { $sum += [Math]::Abs($a[$i] - $b[$i]) }; [Math]::Round($sum / $a.Count, 1) }
function Glide($x, $y, $toX, $toY) {
  foreach ($i in 1..20) {
    [Hand]::SetCursorPos([int]($x + ($toX - $x) * $i / 20), [int]($y + ($toY - $y) * $i / 20)) | Out-Null
    # (a pointer that is only set somewhere may tell nobody that it moved)
    [Hand]::mouse_event(1, 1, 0, 0, $none); [Hand]::mouse_event(1, -1, 0, 0, $none)
    Start-Sleep -Milliseconds 40
  }
}
# Does the pointer's place belong to this file, and to nothing that lies over it?
function On($song, $x, $y) {
  $e = [System.Windows.Automation.AutomationElement]::FromPoint((New-Object System.Windows.Point $x, $y))
  foreach ($i in 1..4) {
    if (-not $e) { break }
    if ($e.Current.Name -like "$song*") { return $true }
    $e = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($e)
  }
  return $false
}
# Takes a song in the Explorer window, carries it over to the window on the right and lets go. Says why if it couldn't
function Carry($song, $name) {
  $item = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, $items) | Where-Object { $_.Current.Name -like "$song*" } | Select-Object -First 1
  if (-not $item) { Shot "$name-no-file" | Out-Null; return "$song isn't in the Explorer window" }
  $at = $item.Current.BoundingRectangle
  $x = [int]($at.X + [Math]::Min($at.Width / 2, 60)); $y = [int]($at.Y + $at.Height / 2)
  [Hand]::SetCursorPos($x, $y) | Out-Null; Start-Sleep 1
  if (-not (On $song $x $y)) { Shot "$name-covered" | Out-Null; return "at $x $y there is something else than $song" }
  [Hand]::mouse_event(2, 0, 0, 0, $none); Start-Sleep -Milliseconds 400
  Glide $x $y ($left + 270) 320; Start-Sleep 1
  Shot "$name-over-the-window" | Out-Null
  [Hand]::mouse_event(4, 0, 0, 0, $none); Start-Sleep 5
}
# Patina, with these words
function Begin($words) {
  $more = if ($words) { @{ ArgumentList = $words } } else { @{} }
  $p = Start-Process $App -PassThru -RedirectStandardOutput "$Out\app-out.txt" -RedirectStandardError "$Out\app-err.txt" @more
  foreach ($i in 1..40) { Start-Sleep 1; $p.Refresh(); if ($p.HasExited -or $p.MainWindowHandle -ne 0) { break } }
  Write-Host "  a window after $i s: $($p.MainWindowHandle); it runs: $(-not $p.HasExited)"
  [Hand]::SetWindowPos($p.MainWindowHandle, [IntPtr]::Zero, $left, 0, 1000, $high, 0) | Out-Null
  Start-Sleep 4
  return $p
}
function Finish($p) {
  $p.Refresh(); Write-Host "  it runs still: $(-not $p.HasExited)"
  if (-not $p.HasExited) { $p.Kill(); Start-Sleep 1 }
  Get-Content "$Out\app-out.txt", "$Out\app-err.txt" | Select-Object -Last 12 | ForEach-Object { Write-Host "    | $_" }
}

New-Item -ItemType Directory -Force "C:\two-songs" | Out-Null
Copy-Item $SongA "C:\two-songs\first.song"; Copy-Item $SongB "C:\two-songs\second.song"
"== the models"
$models = @{}
foreach ($m in @(@("panel", $null), @("first", "C:\two-songs\first.song"), @("second", "C:\two-songs\second.song"))) {
  $p = Begin $m[1]; $models[$m[0]] = Shot "model-$($m[0])"; Finish $p
}
"  how far apart: panel-first $(Far $models.panel $models.first), panel-second $(Far $models.panel $models.second), first-second $(Far $models.first $models.second)"

Start-Process explorer.exe "C:\two-songs"; Start-Sleep 8
$folder = (New-Object -ComObject Shell.Application).Windows() | Where-Object { $_.LocationURL -like "*two-songs*" } | Select-Object -First 1
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$folder.HWND)
$items = New-Object System.Windows.Automation.PropertyCondition(
  [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
[Hand]::SetWindowPos([IntPtr]$folder.HWND, [IntPtr]::Zero, 0, 0, $left, $high, 0) | Out-Null
Start-Sleep 2; Shot "the-folder" | Out-Null
"== the control: a window that surely takes files"
$list = "$Out\control.txt"
$takes = Start-Process powershell -PassThru -ArgumentList "-NoProfile -STA -ExecutionPolicy Bypass -File `"$PSScriptRoot\takes.ps1`" `"$list`" $left $high"
Start-Sleep 8
$wrong = Carry "first" "control"
$took = if (Test-Path $list) { (Get-Content $list) -join ", " } else { "nothing" }
"RESULT the control: $(if ($wrong) { "NOT TRIED: $wrong" } else { "it got $took" })"
if (-not $takes.HasExited) { $takes.Kill(); Start-Sleep 1 }
$good = @{ first = 0; second = 0 }; $tried = @{ first = 0; second = 0 }
foreach ($round in 1..3) {
  "== round $round"
  $p = Begin $null; $firstStands = $false
  foreach ($song in "first", "second") {
    if ($song -eq "second" -and -not $firstStands) { "  NOT TRIED: the first song doesn't stand there"; continue }
    $wrong = Carry $song "$round-$song"
    if ($wrong) { "  NOT TRIED: $wrong"; continue }
    [Hand]::SetCursorPos(200, $screen.Height - 100) | Out-Null; Start-Sleep 1
    $now = Shot "$round-$song-dropped"
    $far = @{}; foreach ($m in $models.Keys) { $far[$m] = Far $now $models[$m] }
    $rest = ($far.Keys | Where-Object { $_ -ne $song } | ForEach-Object { $far[$_] } | Measure-Object -Minimum).Minimum
    $stands = $far[$song] -lt 0.5 * $rest
    if ($song -eq "first") { $firstStands = $stands }
    $tried[$song]++; if ($stands) { $good[$song]++ }
    "  ${song}: stands there: $stands; how far from panel $($far.panel), first $($far.first), second $($far.second)"
  }
  if ($round -eq 1) {
    [Hand]::SetForegroundWindow($p.MainWindowHandle) | Out-Null; Start-Sleep 1
    [Hand]::keybd_event(0x20, 0x39, 0, $none); Start-Sleep -Milliseconds 60; [Hand]::keybd_event(0x20, 0x39, 2, $none)
    Start-Sleep 3; Shot "1-space" | Out-Null
  }
  Finish $p
}
$folder.Quit()
"RESULT a drop on the window without a song: $($good.first) of $($tried.first), of 3 planned"
"RESULT a drop on the window with another song: $($good.second) of $($tried.second), of 3 planned"
Stop-Transcript | Out-Null
