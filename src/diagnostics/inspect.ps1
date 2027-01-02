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
            try {
                $bios = Get-CimInstance Win32_BIOS | Select-Object -First 1
                $r.firmware = $bios.SMBIOSBIOSVersion
                if ($bios.ReleaseDate -is [DateTime]) { $r.firmware_date = $bios.ReleaseDate.ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture) }
            }
            catch { $issues += 'firmware_unavailable' }
        }
        'hardware' {
            $r.memory_bytes = (Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory
            try { $r.baseboard = (Get-CimInstance Win32_BaseBoard | Select-Object -First 1).Product }
            catch { $issues += 'baseboard_unavailable' }
            $processors = @(Get-CimInstance Win32_Processor)
            $r.cpu = @($processors | Select-Object -First 4 -ExpandProperty Name)
            foreach ($field in 'NumberOfCores','NumberOfLogicalProcessors') {
                if ($processors.Count -and !@($processors | Where-Object { $_.$field -le 0 }).Count) {
                    $name = if ($field -eq 'NumberOfCores') { 'physical_cores' } else { 'logical_processors' }
                    $r[$name] = [int]($processors | Measure-Object $field -Sum).Sum
                }
            }
            try {
                $r.gpu = @(Get-CimInstance Win32_VideoController | Select-Object -First 8 @{n='model';e={$_.Name}}, @{n='version';e={$_.DriverVersion}})
            } catch { $issues += 'gpu_unavailable' }
            try {
                $modules = @(Get-CimInstance Win32_PhysicalMemory)
                $r.memory_modules = @($modules | Select-Object -First 16 @{n='bytes';e={$_.Capacity}}, @{n='speed';e={if ($_.ConfiguredClockSpeed -gt 0) { $_.ConfiguredClockSpeed }}}, @{n='smbios_type';e={if ($_.SMBIOSMemoryType -gt 2) { $_.SMBIOSMemoryType }}}, @{n='form_factor';e={if ($_.FormFactor -gt 0) { $_.FormFactor }}})
                if ($modules.Count) { $r.memory_modules_installed = $modules.Count } else { $issues += 'modules_unavailable' }
                if ($modules.Count -gt 16) { $issues += 'modules_limit' }
            } catch { $issues += 'modules_unavailable' }
            try {
                $slots = (Get-CimInstance Win32_PhysicalMemoryArray | Where-Object { $_.Use -eq 3 } | Measure-Object MemoryDevices -Sum).Sum
                if ($slots -gt 0 -and $slots -ge $modules.Count) { $r.memory_slots = [int]$slots }
                else { $issues += 'slots_unavailable' }
            } catch { $issues += 'slots_unavailable' }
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
            function Identity($rows) {
                ConvertTo-Json -InputObject @($rows | Select-Object Index,PNPDeviceID,SerialNumber,Size) -Compress
            }
            $before = @()
            $health = @()
            $smart = @()
            try { $before = @(Get-CimInstance Win32_DiskDrive | Sort-Object Index) } catch {}
            try {
                $health = @(Get-PhysicalDisk)
                $r.disks = @($health | Select-Object -First 16 @{n='model';e={$_.Model}}, @{n='bytes';e={$_.Size}}, @{n='health';e={
                    if ([string]$_.HealthStatus -in 'Healthy','Warning','Unhealthy') { [string]$_.HealthStatus } else { 'Unknown' }
                }})
                if (!$r.disks.Count) { $issues += 'health_unavailable' }
            } catch { $issues += 'health_unavailable' }
            # Query each provider object directly, never join counters by list position or model.
            $fields = @{wear_percent='Wear';temperature_c='Temperature';power_on_hours='PowerOnHours';read_errors_uncorrected='ReadErrorsUncorrected';write_errors_uncorrected='WriteErrorsUncorrected'}
            $partialCounters = $false
            for ($i=0; $i -lt $r.disks.Count; $i++) {
                $disk = $health[$i]
                if ([string]$disk.BusType -eq 'NVMe') { $r.disks[$i] | Add-Member -NotePropertyName nvme -NotePropertyValue $true }
                if ($i -ge 4) { $partialCounters = $true; continue }
                try {
                    $stats = @(Get-StorageReliabilityCounter -PhysicalDisk $disk -ErrorAction Stop)
                    if ($stats.Count -ne 1) { $partialCounters = $true; continue }
                    foreach ($field in $fields.Keys) {
                        $key = $fields[$field]
                        $value = $stats[0].$key
                        if ($null -eq $value -or $value -lt 0 -or ($field -eq 'temperature_c' -and ($value -eq 0 -or $value -gt 150))) {
                            $partialCounters = $true
                            continue
                        }
                        $r.disks[$i] | Add-Member -NotePropertyName $field -NotePropertyValue ([uint64]$value)
                    }
                } catch { $partialCounters = $true }
            }
            if ($partialCounters) { $issues += 'reliability_partial' }
            try {
                $smart = @(Get-CimInstance -Namespace root/wmi -ClassName MSStorageDriver_FailurePredictStatus -OperationTimeoutSec 4)
                $r.smart_predict_failure = @($smart | Select-Object -First 16 -ExpandProperty PredictFailure)
                if (!$r.smart_predict_failure.Count) { $issues += 'smart_unavailable' }
            } catch { $issues += 'smart_unavailable' }
            try {
                if (!$before.Count -or $before.Count -gt 16) { throw 'disk count' }
                $parts = @(Get-CimInstance Win32_DiskPartition)
                $edges = @(Get-CimInstance Win32_LogicalDiskToPartition)
                $vols = @(Get-CimInstance Win32_LogicalDisk -Filter 'DriveType=3')
                if (!$vols.Count -or $vols.Count -gt 16 -or $parts.Count -gt 64 -or $edges.Count -gt 128) { throw 'volume count' }
                $after = @(Get-CimInstance Win32_DiskDrive | Sort-Object Index)
                if ((Identity $before) -ne (Identity $after)) { $issues += 'disk_topology_changed'; throw 'changed' }
                $physical = @()
                $byIndex = @{}
                $partial = $false
                $healthIds = @{}
                foreach ($drive in $before) {
                    $id = $physical.Count + 1
                    if ($null -eq $drive.Index -or $byIndex.ContainsKey([string]$drive.Index)) { throw 'ambiguous index' }
                    $byIndex[[string]$drive.Index] = $id
                    $item = @{disk_id=$id;bytes=$drive.Size}
                    $serial = ([string]$drive.SerialNumber).Trim()
                    $match = @($health | Where-Object { ([string]$_.SerialNumber).Trim() -eq $serial })
                    if ($serial -and $match.Count -eq 1 -and @($before | Where-Object { ([string]$_.SerialNumber).Trim() -eq $serial }).Count -eq 1) {
                        $healthIds[$serial] = $id
                    } else { $partial = $true }
                    $key = $drive.PNPDeviceID
                    $prediction = @($smart | Where-Object { $_.InstanceName -eq ($key + '_0') })
                    if ($key -and $prediction.Count -eq 1 -and @($before | Where-Object PNPDeviceID -eq $key).Count -eq 1) {
                        $item.smart_predict_failure = $prediction[0].PredictFailure
                    } else { $partial = $true }
                    $physical += $item
                }
                $partitions = @()
                $byPart = @{}
                foreach ($part in $parts) {
                    $disk = $byIndex[[string]$part.DiskIndex]
                    if (!$disk -or !$part.DeviceID -or $byPart.ContainsKey($part.DeviceID)) { throw 'ambiguous partition' }
                    $id = $partitions.Count + 1
                    $byPart[$part.DeviceID] = $id
                    $partitions += @{partition_id=$id;disk_id=$disk;bytes=$part.Size}
                }
                $volumes = @()
                foreach ($vol in $vols) {
                    $ids = @($edges | Where-Object { $_.Dependent.DeviceID -eq $vol.DeviceID } |
                        ForEach-Object { $byPart[$_.Antecedent.DeviceID] } | Sort-Object -Unique)
                    if (!$ids.Count -or $ids -contains $null) { $partial = $true; $ids = @() }
                    $volumes += @{volume_id=($volumes.Count+1);partition_ids=$ids;bytes=$vol.Size;free_bytes=$vol.FreeSpace;system=($vol.DeviceID -eq $env:SystemDrive)}
                }
                for ($i=0; $i -lt $r.disks.Count; $i++) {
                    $id = $healthIds[([string]$health[$i].SerialNumber).Trim()]
                    if ($id) { $r.disks[$i] | Add-Member -NotePropertyName disk_id -NotePropertyValue $id } else { $partial = $true }
                }
                $r.physical_disks = $physical
                $r.partitions = $partitions
                $r.volumes = $volumes
                if ($partial) { $issues += 'disk_links_partial' }
            } catch { $issues += 'disk_links_unavailable' }
        }
        'battery' {
            $b = @(Get-CimInstance Win32_Battery)
            if (!$b.Count) { $r.issue = 'no_data'; break }
            $r.charge_percent = @($b | Select-Object -ExpandProperty EstimatedChargeRemaining)
            $sources = @{}
            $fields = @{design_mwh='DesignedCapacity';full_mwh='FullChargedCapacity';cycles='CycleCount'}
            foreach ($x in @('BatteryStaticData','BatteryFullChargedCapacity','BatteryCycleCount')) {
                try {
                    $values = @(Get-CimInstance -Namespace root/wmi -ClassName $x | Sort-Object InstanceName)
                    if (!$values.Count) { $issues += ($x + '_unavailable'); continue }
                    if ($x -eq 'BatteryStaticData') { $sources.design_mwh = $values; $r.design_mwh = @($values.DesignedCapacity) }
                    if ($x -eq 'BatteryFullChargedCapacity') { $sources.full_mwh = $values; $r.full_mwh = @($values.FullChargedCapacity) }
                    if ($x -eq 'BatteryCycleCount') { $sources.cycles = $values; $r.cycles = @($values.CycleCount) }
                } catch { $issues += ($x + '_unavailable') }
            }
            $fallbackDesign = $null
            if ($b.Count -eq 1 -and (!$r.design_mwh -or !($r.design_mwh[0] -gt 0))) {
                $design = $b[0].DesignCapacity
                if (!$design) {
                    try {
                        $aggregate = [Windows.Devices.Power.Battery,Windows.Devices.Power,ContentType=WindowsRuntime]::AggregateBattery
                        $design = $aggregate.GetReport().DesignCapacityInMilliwattHours
                    } catch { $design = $null }
                }
                if ($design -gt 0 -and $design -lt 4294967295) {
                    $fallbackDesign = $design
                    $r.design_mwh = @($design)
                    $issues = @($issues | Where-Object { $_ -ne 'BatteryStaticData_unavailable' })
                }
            }
            $status = @()
            try { $status = @(Get-CimInstance -Namespace root/wmi -ClassName BatteryStatus) }
            catch { $issues += 'battery_status_unavailable' }
            $keys = @($sources.Values | ForEach-Object { foreach ($entry in $_) { $entry.InstanceName } } | Where-Object { $_ } | Sort-Object -Unique)
            $r.batteries = @()
            $partial = $keys.Count -ne $b.Count
            foreach ($key in ($keys | Select-Object -First 8)) {
                $item = @{battery_id=($r.batteries.Count+1)}
                foreach ($field in $fields.Keys) {
                    $rows = @($sources[$field] | Where-Object { $_.InstanceName -eq $key })
                    $property = $fields[$field]
                    if ($rows.Count -eq 1 -and $null -ne $rows[0].$property) {
                        $item[$field] = $rows[0].$property
                    } else { $partial = $true }
                }
                $charges = @($b | Where-Object { $_.PNPDeviceID -and ($_.PNPDeviceID + '_0') -eq $key })
                if ($charges.Count -eq 1) {
                    $item.charge_percent = $charges[0].EstimatedChargeRemaining
                    if ($fallbackDesign -and $keys.Count -eq 1 -and @($sources.design_mwh).Count -le 1 -and !($item.design_mwh -gt 0)) {
                        $item.design_mwh = $fallbackDesign
                    }
                }
                else { $partial = $true }
                $matched = @($status | Where-Object { $_.InstanceName -eq $key })
                if ($matched.Count -eq 1) {
                    $state = $matched[0]
                    if ($null -ne $state.PowerOnline) { $item.external_power = [bool]$state.PowerOnline }
                    if ($state.Voltage -gt 0 -and $state.Voltage -le 100000) { $item.voltage_mv = $state.Voltage }
                    if ($state.Charging -and !$state.Discharging -and $null -ne $state.ChargeRate -and $state.ChargeRate -ge 0 -and $state.ChargeRate -le 1000000) {
                        $item.battery_power_mw = [int]$state.ChargeRate
                    } elseif ($state.Discharging -and !$state.Charging -and $null -ne $state.DischargeRate -and $state.DischargeRate -ge 0 -and $state.DischargeRate -le 1000000) {
                        $item.battery_power_mw = -([int]$state.DischargeRate)
                    }
                }
                $r.batteries += $item
            }
            if ($partial -or $keys.Count -gt 8) { $issues += 'battery_links_partial' }
        }
        'network' {
            $configs = @(Get-CimInstance Win32_NetworkAdapterConfiguration -Filter 'IPEnabled=True')
            foreach ($kind in 'gateway','dns') {
                $property = if ($kind -eq 'gateway') { 'DefaultIPGateway' } else { 'DNSServerSearchOrder' }
                $v4 = $false
                $v6 = $false
                foreach ($config in $configs) {
                    foreach ($value in $config.$property) {
                        $ip = $null
                        if (![ipaddress]::TryParse($value, [ref]$ip)) { continue }
                        if ($ip.Equals([ipaddress]::Any) -or $ip.Equals([ipaddress]::IPv6Any)) { continue }
                        if ($ip.AddressFamily -eq 'InterNetwork') { $v4 = $true }
                        elseif (!$ip.IsIPv6Multicast) { $v6 = $true }
                    }
                }
                $r["ipv4_${kind}_configured"] = $v4
                $r["ipv6_${kind}_configured"] = $v6
                $r["${kind}_configured"] = $v4 -or $v6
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
            if ($env:MENDLAN_MONITOR -eq '1') { break }
            try {
                $mhz = (Get-CimInstance Win32_PerfFormattedData_Counters_ProcessorInformation -Filter "Name='_Total'" -OperationTimeoutSec 2).ProcessorFrequency
                if ($mhz -gt 0 -and $mhz -le 20000) { $r.cpu_frequency_mhz = $mhz }
            } catch { $issues += 'frequency_unavailable' }
        }
        'crash' {
            $end = Get-Date
            $r.hours = 720
            try {
                $events = @(Get-WinEvent -FilterHashtable @{LogName='System';ProviderName='Microsoft-Windows-WER-SystemErrorReporting';Id=1001;StartTime=$end.AddHours(-720);EndTime=$end} -MaxEvents 17)
                $r.bugchecks_truncated = $events.Count -gt 16
                if ($r.bugchecks_truncated) { $issues += 'bugchecks_limit' }
                $r.bugchecks = @($events | Select-Object -First 16 | ForEach-Object {
                    $code = $null
                    if ($_.Properties.Count -and [string]$_.Properties[0].Value -match '^0x([a-fA-F0-9]{1,8})\b') { $code = [Convert]::ToUInt32($Matches[1],16) }
                    @{time_utc=$_.TimeCreated.ToUniversalTime().ToString('o');code=$code}
                })
            } catch {
                if ($_.FullyQualifiedErrorId -like 'NoMatchingEventsFound*') { $r.bugchecks = @(); $r.bugchecks_truncated = $false }
                else { $issues += 'events_unavailable' }
            }
            $r.crash_files = @()
            try {
                $dir = Join-Path $env:SystemRoot 'Minidump'
                $count = 0
                $times = @()
                if (Test-Path -LiteralPath $dir) {
                    Get-ChildItem -LiteralPath $dir -File -Filter '*.dmp' | ForEach-Object {
                        $count++
                        $times += $_.LastWriteTimeUtc
                        if ($times.Count -gt 16) { $times = @($times | Sort-Object -Descending | Select-Object -First 16) }
                    }
                }
                $r.minidump_count = $count
                if ($count -gt 16) { $issues += 'crash_files_limit' }
                $r.crash_files = @($times | Sort-Object -Descending | ForEach-Object {
                    @{time_utc=$_.ToString('o');file_type='minidump'}
                })
            } catch { $issues += 'dump_metadata_unavailable' }
            try {
                $dump = Join-Path $env:SystemRoot 'MEMORY.DMP'
                $r.memory_dump_present = Test-Path -LiteralPath $dump -PathType Leaf
                if ($r.memory_dump_present) {
                    $r.crash_files += @{time_utc=(Get-Item -LiteralPath $dump).LastWriteTimeUtc.ToString('o');file_type='memory_dump'}
                }
            } catch { $issues += 'dump_metadata_unavailable' }
        }
    }
} catch [UnauthorizedAccessException] { $r = @{issue='access_denied'} }
catch { $r = @{issue='collection_failed'} }
$r.issues = $issues
$r | ConvertTo-Json -Depth 5 -Compress
