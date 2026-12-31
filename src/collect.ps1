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
        Select-Object -First 513 @{n='name';e={$_.DeviceName}}, @{n='version';e={$_.DriverVersion}})
    if ($drivers.Count -gt 512) {
        $issues += 'drivers_limit'
        $drivers = $drivers[0..511]
    }
} catch { $issues += 'drivers_unavailable' }

function Read-Events($filter, $limit, $issue, [bool]$oldest = $false) {
    try {
        if ($filter -is [string]) {
            $batch = @(Get-WinEvent -LogName System -FilterXPath $filter -MaxEvents ($limit + 1))
        } else {
            $batch = @(Get-WinEvent -FilterHashtable $filter -MaxEvents ($limit + 1) -Oldest:$oldest)
        }
        if ($batch.Count -gt $limit) { $script:issues += $issue }
        $batch | Select-Object -First $limit
    } catch [UnauthorizedAccessException] { $script:issues += 'events_access_denied' }
    catch {
        if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') {
            if ($filter -is [string]) { $script:issues += 'restart_unavailable' }
            elseif ($issue -eq 'events_limit') { $script:issues += 'events_unavailable' }
            else { $script:issues += 'events_partial' }
        }
    }
}
$lo = $start.ToUniversalTime().ToString('o')
$hi = $end.ToUniversalTime().ToString('o')
$restart = "*[System[((Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or (Provider[@Name='EventLog'] and EventID=6008)) and TimeCreated[@SystemTime >= '$lo' and @SystemTime <= '$hi']]]"
$marker = Read-Events $restart 64 'restart_candidates_limit' | Select-Object -First 1
$rows = @(Read-Events @{LogName='System'; StartTime=$start; EndTime=$end; Level=1,2,3} 100 'events_limit')
if ($marker) {
    $before = $marker.TimeCreated.AddMinutes(-10)
    $after = $marker.TimeCreated.AddMinutes(10)
    if ($before -lt $start) { $before = $start }
    if ($after -gt $end) { $after = $end }
    $rows += $marker
    $rows += @(Read-Events @{LogName='System'; StartTime=$before; EndTime=$marker.TimeCreated} 50 'before_limit')
    $rows += @(Read-Events @{LogName='System'; StartTime=$marker.TimeCreated; EndTime=$after} 50 'after_limit' $true)
}
$events = @($rows | Sort-Object RecordId -Unique | ForEach-Object {
    $evt = $_
    try { $msg = [string]$evt.Message }
    catch { $msg = ''; if ($issues -notcontains 'message_unavailable') { $issues += 'message_unavailable' } }
    $len = [Math]::Min(1024,$msg.Length)
    if ($len -and [char]::IsHighSurrogate($msg[$len-1])) { $len-- }
    @{ time=$evt.TimeCreated.ToUniversalTime().ToString('o'); source=$evt.ProviderName
       id=$evt.Id; message=$msg.Substring(0,$len) }
})
@{ start=$start.ToUniversalTime().ToString('o'); end=$end.ToUniversalTime().ToString('o')
   system=$system; drivers=$drivers; events=$events; issues=$issues } | ConvertTo-Json -Depth 6 -Compress
