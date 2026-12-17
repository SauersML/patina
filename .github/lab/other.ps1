# Does another user of this Windows get through the door? Asked as myself, and as a new ordinary user; and at a second
# door in a folder that is open to all, where the new user has to get in, or this shows nothing.
$ErrorActionPreference = 'Stop'
$public = 'C:\Users\Public\knock'
New-Item -ItemType Directory -Force $public | Out-Null
@'
param($door, $out)
$who = [Environment]::UserName
try {
  $s = [Net.Sockets.Socket]::new([Net.Sockets.AddressFamily]::Unix, [Net.Sockets.SocketType]::Stream, [Net.Sockets.ProtocolType]::Unspecified)
  $s.Connect([Net.Sockets.UnixDomainSocketEndPoint]::new($door))
  "$who in" | Set-Content $out
} catch { "$who out: $($_.Exception.InnerException.SocketErrorCode) $($_.Exception.Message)" | Set-Content $out }
'@ | Set-Content "$public\knock.ps1"
icacls $public /grant 'Users:(OI)(CI)M' | Out-Null
$door = (cygpath -w (Get-Content "$env:RUNNER_TEMP\door.txt"))
$open = (cygpath -w (Get-Content "$env:RUNNER_TEMP\open.txt"))
"doors: $door and $open"
icacls (Split-Path $door)
$password = 'Kn0ck-' + [guid]::NewGuid().ToString('N').Substring(0, 12)
net user knocker $password /add | Out-Null
$as = [pscredential]::new('knocker', (ConvertTo-SecureString $password -AsPlainText -Force))
$pwsh = (Get-Command pwsh).Source
function Knock($name, $at, $credential) {
  $more = if ($credential) { @{ Credential = $credential } } else { @{} }
  Start-Process $pwsh -ArgumentList '-NoProfile', '-File', "$public\knock.ps1", "`"$at`"", "$public\$name.txt" `
    -WorkingDirectory $public -Wait @more
  $said = Get-Content "$public\$name.txt"
  Write-Host "${name}: $said"
  $said
}
$me = Knock 'me' $door $null
$otherOpen = Knock 'other-at-the-open-door' $open $as
$other = Knock 'other' $door $as
if ($me -notlike '* in') { throw 'I should get in' }
if ($otherOpen -ne 'knocker in') { throw 'the control failed: this shows nothing' }
if ($other -notlike 'knocker out: AccessDenied*') { throw 'another user should be kept out' }
