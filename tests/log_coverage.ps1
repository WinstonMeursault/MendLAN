# Deterministic fixtures. No native device or event queries.
$ErrorActionPreference = 'Stop'
$env:MENDLAN_HOURS = '24'
function Get-CimInstance($ClassName) {
    if ($ClassName -eq 'Win32_PnPSignedDriver') {
        1..(512 + $extra) | ForEach-Object { [pscustomobject]@{DeviceName="Driver $_";DriverVersion='1.0'} }
    } else { [pscustomobject]@{Caption='Windows';BuildNumber='1';Name='CPU'} }
}
function Get-WinEvent($FilterHashtable, $MaxEvents, $LogName, $FilterXPath, [switch]$Oldest) {
    if ($denied) { throw [UnauthorizedAccessException]::new() }
    if ($FilterXPath) {
        if ($FilterXPath -notmatch 'Kernel-Power' -or $FilterXPath -notmatch 'EventLog') { throw 'Missing source filters' }
        $base = 0
    } elseif ($FilterHashtable.Level) { $base = 1000 }
    elseif ($Oldest) { $base = 2000 }
    else { $base = 3000 }
    1..($MaxEvents - 1 + $extra) | ForEach-Object {
        [pscustomobject]@{TimeCreated=$stamp; RecordId=($base+$_);ProviderName='EventLog';Id=6008;Message='test'}
    }
}
$stamp = (Get-Date).AddHours(-1)
$denied = $false
foreach ($extra in 0,1) {
    $data = & "$PSScriptRoot/../src/collect.ps1" | ConvertFrom-Json
    if ($data.drivers.Count -ne 512 -or $data.events.Count -ne 201) { throw 'Unexpected row count' }
    foreach ($key in 'events_limit','drivers_limit','restart_candidates_limit','before_limit','after_limit') {
        if (($data.issues -contains $key) -ne [bool]$extra) { throw "Bad flag $key" }
    }
}
$denied = $true
$data = & "$PSScriptRoot/../src/collect.ps1" | ConvertFrom-Json
if ($data.issues -notcontains 'events_access_denied' -or $data.events.Count) { throw 'Missing denial' }
# One error must survive 501 newer warnings. Filter the stream before limiting it.
function Get-WinEvent($FilterHashtable, $MaxEvents) {
    1..502 | ForEach-Object {
        [pscustomobject]@{TimeCreated=$stamp;ProviderName='Display';Id=4101;Level=$(if ($_ -eq 502) {2} else {3})}
    } | Where-Object { $FilterHashtable.Level -contains $_.Level } | Select-Object -First $MaxEvents
}
$env:MENDLAN_FROM = $stamp.AddMinutes(-5).ToUniversalTime().ToString('o')
$env:MENDLAN_TO = $stamp.AddMinutes(5).ToUniversalTime().ToString('o')
$env:MENDLAN_QUERY = '{"channel":"system","level":"error","id":[],"messages":false}'
$data = & "$PSScriptRoot/../src/diagnostics/logs/windows.ps1" | ConvertFrom-Json
if ($data.rows.Count -ne 1 -or $data.rows[0].level -ne 2) { throw 'Lost error' }
