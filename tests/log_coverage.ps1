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

# Probe one extra BugCheck without exposing the seventeenth event.
$env:MENDLAN_TOPIC = 'crash'
function Get-WinEvent($FilterHashtable, $MaxEvents) {
    if ($MaxEvents -ne 17) { throw 'Expected a lookahead event' }
    1..$total | ForEach-Object {
        [pscustomobject]@{TimeCreated=$stamp.AddMinutes(-$_);Properties=@([pscustomobject]@{Value='0x00000116'})}
    }
}
function Test-Path($LiteralPath,$PathType) { $false }
foreach ($total in 15,16,17) {
    $data = & "$PSScriptRoot/../src/diagnostics/inspect.ps1" | ConvertFrom-Json
    if ($data.bugchecks.Count -ne [Math]::Min($total,16)) { throw "Wrong BugCheck count at $total" }
    if ($data.bugchecks_truncated -ne ($total -gt 16)) { throw "Wrong BugCheck truncation at $total" }
    if (($data.issues -contains 'bugchecks_limit') -ne ($total -gt 16)) { throw "Wrong BugCheck issue at $total" }
}

# Retain only the newest 16 modification times plus MEMORY.DMP, even without WER.
function Get-WinEvent($FilterHashtable, $MaxEvents) { throw 'unavailable' }
function Test-Path($LiteralPath,$PathType) { $true }
function Get-ChildItem($LiteralPath,[switch]$File,$Filter) {
    17..1 | ForEach-Object {
        [pscustomobject]@{LastWriteTimeUtc=$stamp.ToUniversalTime().AddMinutes(-$_);Name='SECRET.dmp'}
    }
}
function Get-Item($LiteralPath) { [pscustomobject]@{LastWriteTimeUtc=$stamp.ToUniversalTime()} }
$raw = & "$PSScriptRoot/../src/diagnostics/inspect.ps1"
$data = $raw | ConvertFrom-Json
if ($raw -match 'SECRET' -or $data.minidump_count -ne 17 -or $data.crash_files.Count -ne 17) { throw 'Bad dump metadata' }
if ($data.issues -notcontains 'crash_files_limit' -or $data.issues -notcontains 'events_unavailable') { throw 'Missing limits' }
if ($data.crash_files[0].time_utc -ne $stamp.ToUniversalTime().AddMinutes(-1).ToString('o')) { throw 'Newest file lost' }
if ($data.crash_files[16].file_type -ne 'memory_dump') { throw 'Missing memory dump' }
