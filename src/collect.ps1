$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$end = Get-Date
$start = $end.AddHours(-[int]$env:MENDLAN_HOURS)
$issues = @()
$system = $null
$drivers = @()
$events = @()
try {
    $os = Get-CimInstance Win32_OperatingSystem
    $pc = Get-CimInstance Win32_ComputerSystem
    $system = @{
        os = $os.Caption
        build = $os.BuildNumber
        model = $pc.Model
        memory_bytes = $pc.TotalPhysicalMemory
        cpu = @(Get-CimInstance Win32_Processor | ForEach-Object { $_.Name })
        gpu = @(Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name })
    }
} catch { $issues += 'system_unavailable' }
try {
    $drivers = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object DeviceName |
        Select-Object -First 512 @{n='name';e={$_.DeviceName}}, @{n='version';e={$_.DriverVersion}})
} catch { $issues += 'drivers_unavailable' }

function Read-Events($filter, $limit, [bool]$oldest = $false) {
    try { Get-WinEvent -FilterHashtable $filter -MaxEvents $limit -Oldest:$oldest }
    catch { if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw } }
}
try {
    $marker = Read-Events @{LogName='System'; StartTime=$start; EndTime=$end; Id=41,6008} 64 |
        Where-Object { ($_.Id -eq 41 -and $_.ProviderName -eq 'Microsoft-Windows-Kernel-Power') -or
                       ($_.Id -eq 6008 -and $_.ProviderName -eq 'EventLog') } |
        Select-Object -First 1
    $rows = @(Read-Events @{LogName='System'; StartTime=$start; EndTime=$end; Level=1,2,3} 100)
    if ($marker) {
        $before = $marker.TimeCreated.AddMinutes(-10)
        $after = $marker.TimeCreated.AddMinutes(10)
        if ($before -lt $start) { $before = $start }
        if ($after -gt $end) { $after = $end }
        $rows += $marker
        $rows += @(Read-Events @{LogName='System'; StartTime=$before; EndTime=$marker.TimeCreated} 50)
        $rows += @(Read-Events @{LogName='System'; StartTime=$marker.TimeCreated; EndTime=$after} 50 $true)
    }
    $events = @($rows | Sort-Object RecordId -Unique | ForEach-Object {
        $msg = [string]$_.Message
        @{ time=$_.TimeCreated.ToUniversalTime().ToString('o'); source=$_.ProviderName
           id=$_.Id; message=$msg.Substring(0,[Math]::Min(1024,$msg.Length)) }
    })
} catch [UnauthorizedAccessException] { $issues += 'events_access_denied' }
catch { $issues += 'events_unavailable' }
@{ start=$start.ToUniversalTime().ToString('o'); end=$end.ToUniversalTime().ToString('o')
   system=$system; drivers=$drivers; events=$events; issues=$issues } | ConvertTo-Json -Depth 6 -Compress
