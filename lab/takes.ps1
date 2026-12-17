# takes.ps1 LIST LEFT HIGH: lab only. An ordinary window that takes files, as the control for drop.ps1. What is dropped on it is in LIST.
param([string]$List, [int]$Left, [int]$High)
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$form = New-Object System.Windows.Forms.Form
$form.Text = "takes files"; $form.AllowDrop = $true; $form.StartPosition = "Manual"
$form.Location = New-Object System.Drawing.Point $Left, 0
$form.Size = New-Object System.Drawing.Size 560, $High
$form.Add_DragEnter({ $_.Effect = [System.Windows.Forms.DragDropEffects]::Copy })
$form.Add_DragDrop({ $_.Data.GetData([System.Windows.Forms.DataFormats]::FileDrop) | Out-File $List })
[System.Windows.Forms.Application]::Run($form)
