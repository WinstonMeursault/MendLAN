$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$q = $env:MENDLAN_QUERY | ConvertFrom-Json
$from = [DateTimeOffset]::Parse($env:MENDLAN_FROM).UtcDateTime
$to = [DateTimeOffset]::Parse($env:MENDLAN_TO).UtcDateTime
$filter = @{LogName=$q.channel; StartTime=$from; EndTime=$to.AddTicks(-1)}
if ($q.source) { $filter.ProviderName = $q.source }
if ($q.id.Count) { $filter.Id = [int[]]$q.id }
$level = @{critical=1;error=2;warning=3;info=4}
if ($q.level -ne 'all') { $filter.Level = 1..($level[$q.level]) }
$issues = @()
$rows = @()
try {
    $events = @(Get-WinEvent -FilterHashtable $filter -MaxEvents 501)
    if ($events.Count -gt 500) { $issues += 'scan_limit' }
    $pos = 0
    $rows = @($events | ForEach-Object {
        $row = @{record=[string]$_.RecordId; time=$_.TimeCreated.ToUniversalTime().ToString('o'); source=$_.ProviderName; id=[int]$_.Id; level=[int]$_.Level}
        $pos++
        if ($q.messages -and $pos -gt (($q.page-1)*$q.limit) -and $pos -le [Math]::Min(500,($q.page*$q.limit))) {
            try {
                $text = [string]$_.Message
                $row.clipped = $text.Length -gt 680
                $length = [Math]::Min(680,$text.Length)
                if ($length -gt 0 -and [char]::IsHighSurrogate($text[$length-1])) { $length-- }
                $row.message = $text.Substring(0,$length)
            } catch { $issues += 'message_unavailable' }
        }
        $row
    })
} catch [UnauthorizedAccessException] { $issues += 'access_denied' }
catch {
    if ($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*') { throw }
}
@{rows=$rows;issues=$issues} | ConvertTo-Json -Depth 5 -Compress
