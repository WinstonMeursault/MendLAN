$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$r = @{}
$issues = @()
try {
    switch ($env:MENDLAN_TOPIC) {
        'system' {
            $os = Get-CimInstance Win32_OperatingSystem
            $r.version = $os.Version
            $r.build = $os.BuildNumber
            $r.boot_utc = $os.LastBootUpTime.ToUniversalTime().ToString('o')
            try { $r.firmware = (Get-CimInstance Win32_BIOS).SMBIOSBIOSVersion }
            catch { $issues += 'firmware_unavailable' }
        }
        'hardware' {
            $r.memory_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
            try { $r.baseboard = (Get-CimInstance Win32_BaseBoard | Select-Object -First 1).Product }
            catch { $issues += 'baseboard_unavailable' }
            $r.cpu = @(Get-CimInstance Win32_Processor | Select-Object -First 4 -ExpandProperty Name)
            try {
                $r.gpu = @(Get-CimInstance Win32_VideoController | Select-Object -First 8 @{n='model';e={$_.Name}}, @{n='version';e={$_.DriverVersion}})
            } catch { $issues += 'gpu_unavailable' }
            try {
                $r.memory_modules = @(Get-CimInstance Win32_PhysicalMemory | Select-Object -First 16 @{n='bytes';e={$_.Capacity}}, @{n='speed';e={$_.ConfiguredClockSpeed}})
            } catch { $issues += 'modules_unavailable' }
        }
        'drivers' {
            $classes = 'DISPLAY','NET','MEDIA','HDC','SCSIADAPTER','DISKDRIVE','BLUETOOTH','USB'
            function ClassName($c) { if ($classes -contains $c) { $c.ToUpperInvariant() } else { 'OTHER' } }
            $devices = @(Get-CimInstance Win32_PnPEntity -Filter 'ConfigManagerErrorCode <> 0' |
                Where-Object { $_.Present -ne $false })
            $r.problem_count = $devices.Count
            $r.problems = @($devices | Select-Object -First 24 @{n='class';e={ClassName $_.PNPClass}}, @{n='code';e={$_.ConfigManagerErrorCode}})
            try {
                $drivers = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object { $classes -contains $_.DeviceClass } |
                    Sort-Object @{Expression={$_.DeviceClass -ne 'DISPLAY'}}, DeviceClass)
                $r.matched_count = $drivers.Count
                $r.drivers = @($drivers | Select-Object -First 48 @{n='class';e={ClassName $_.DeviceClass}}, @{n='model';e={$_.DeviceName}}, @{n='version';e={$_.DriverVersion}})
            } catch { $issues += 'drivers_unavailable' }
        }
        'disk' {
            $r.volumes = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3' |
                Select-Object -First 16 @{n='system';e={$_.DeviceID -eq $env:SystemDrive}}, @{n='bytes';e={$_.Size}}, @{n='free_bytes';e={$_.FreeSpace}})
        }
        'health' {
            try {
                $r.disks = @(Get-PhysicalDisk | Select-Object -First 16 @{n='model';e={$_.Model}}, @{n='bytes';e={$_.Size}}, @{n='health';e={
                    if ([string]$_.HealthStatus -in 'Healthy','Warning','Unhealthy') { [string]$_.HealthStatus } else { 'Unknown' }
                }})
                if (!$r.disks.Count) { $issues += 'health_unavailable' }
            } catch { $issues += 'health_unavailable' }
            try {
                $r.smart_predict_failure = @(Get-CimInstance -Namespace root/wmi -ClassName MSStorageDriver_FailurePredictStatus -OperationTimeoutSec 4 | Select-Object -First 16 -ExpandProperty PredictFailure)
                if (!$r.smart_predict_failure.Count) { $issues += 'smart_unavailable' }
            } catch { $issues += 'smart_unavailable' }
        }
        'battery' {
            $b = @(Get-CimInstance Win32_Battery)
            if (!$b.Count) { $r.issue = 'no_data'; break }
            $r.charge_percent = @($b | Select-Object -ExpandProperty EstimatedChargeRemaining)
            foreach ($x in @('BatteryStaticData','BatteryFullChargedCapacity','BatteryCycleCount')) {
                try {
                    $values = @(Get-CimInstance -Namespace root/wmi -ClassName $x | Sort-Object InstanceName)
                    if (!$values.Count) { $issues += ($x + '_unavailable'); continue }
                    if ($x -eq 'BatteryStaticData') { $r.design_mwh = @($values.DesignedCapacity) }
                    if ($x -eq 'BatteryFullChargedCapacity') { $r.full_mwh = @($values.FullChargedCapacity) }
                    if ($x -eq 'BatteryCycleCount') { $r.cycles = @($values.CycleCount) }
                } catch { $issues += ($x + '_unavailable') }
            }
            if ($b.Count -eq 1 -and (!$r.design_mwh -or !($r.design_mwh[0] -gt 0))) {
                $design = $b[0].DesignCapacity
                if (!$design) {
                    try {
                        $aggregate = [Windows.Devices.Power.Battery,Windows.Devices.Power,ContentType=WindowsRuntime]::AggregateBattery
                        $design = $aggregate.GetReport().DesignCapacityInMilliwattHours
                    } catch { $design = $null }
                }
                if ($design -gt 0) {
                    $r.design_mwh = @($design)
                    $issues = @($issues | Where-Object { $_ -ne 'BatteryStaticData_unavailable' })
                }
            }
        }
        'performance' {
            $os = Get-CimInstance Win32_OperatingSystem
            $r.available_memory_bytes = [uint64]$os.FreePhysicalMemory * 1024
            $r.total_memory_bytes = [uint64]$os.TotalVisibleMemorySize * 1024
            try {
                $r.cpu_percent = (Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor -Filter "Name='_Total'").PercentProcessorTime
                $r.disk_bytes_per_second = (Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk -Filter "Name='_Total'").DiskBytesPersec
            } catch { $issues += 'counters_unavailable' }
        }
        'crash' {
            $end = Get-Date
            $r.hours = 720
            try {
                $r.bugchecks = @(Get-WinEvent -FilterHashtable @{LogName='System';ProviderName='Microsoft-Windows-WER-SystemErrorReporting';Id=1001;StartTime=$end.AddHours(-720);EndTime=$end} -MaxEvents 16 | ForEach-Object {
                    $code = $null
                    if ($_.Properties.Count -and [string]$_.Properties[0].Value -match '^0x([a-fA-F0-9]{1,8})\b') { $code = [Convert]::ToUInt32($Matches[1],16) }
                    @{time_utc=$_.TimeCreated.ToUniversalTime().ToString('o');code=$code}
                })
            } catch {
                if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') { $r.bugchecks = @() }
                else { $issues += 'events_unavailable' }
            }
            try {
                $dir = Join-Path $env:SystemRoot 'Minidump'
                $r.minidump_count = 0
                if (Test-Path -LiteralPath $dir) { $r.minidump_count = (Get-ChildItem -LiteralPath $dir -File -Filter '*.dmp' | Measure-Object).Count }
                $r.memory_dump_present = Test-Path -LiteralPath (Join-Path $env:SystemRoot 'MEMORY.DMP') -PathType Leaf
            } catch { $issues += 'dump_metadata_unavailable' }
        }
    }
} catch [UnauthorizedAccessException] { $r = @{issue='access_denied'} }
catch { $r = @{issue='collection_failed'} }
$r.issues = $issues
$r | ConvertTo-Json -Depth 5 -Compress
