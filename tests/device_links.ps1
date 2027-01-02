# Synthetic CIM rows only. Deliberately reverse provider order.
$ErrorActionPreference = 'Stop'
$fixture = @{reads=0;swap=$false;duplicate=$false}
function Get-PhysicalDisk {
    [pscustomobject]@{SerialNumber='secretB';BusType='NVMe';HealthStatus='Warning';Size=200}
    [pscustomobject]@{SerialNumber='secretA';HealthStatus='Healthy';Size=100}
}
function Get-StorageReliabilityCounter($PhysicalDisk) {
    if ($PhysicalDisk.SerialNumber -eq 'secretB') {
        [pscustomobject]@{Wear=0;Temperature=37;PowerOnHours=456;ReadErrorsUncorrected=2;WriteErrorsUncorrected=0;DeviceId='hidden'}
    }
}
function Get-CimInstance($ClassName,$Namespace,$Filter,$OperationTimeoutSec) {
    switch ($ClassName) {
        Win32_ComputerSystem { [pscustomobject]@{TotalPhysicalMemory=16000000000} }
        Win32_BaseBoard { [pscustomobject]@{Product='Board'} }
        Win32_Processor { [pscustomobject]@{Name='Intel CPU';NumberOfCores=8;NumberOfLogicalProcessors=16} }
        Win32_PhysicalMemory { [pscustomobject]@{Capacity=16000000000;ConfiguredClockSpeed=5600;SMBIOSMemoryType=34;FormFactor=12;SerialNumber='secret'} }
        Win32_PhysicalMemoryArray { [pscustomobject]@{MemoryDevices=2;Use=3} }
        Win32_VideoController { [pscustomobject]@{Name='NVIDIA Graphics';DriverVersion='32.0.15.7000'} }
        Win32_DiskDrive {
            $fixture.reads++
            $key = if ($fixture.swap -and $fixture.reads -gt 1) { 'new' } else { 'secretA' }
            [pscustomobject]@{Index=0;SerialNumber=$key;PNPDeviceID='hiddenA';Size=100}
            [pscustomobject]@{Index=1;SerialNumber='secretB';PNPDeviceID='hiddenB';Size=200}
        }
        Win32_DiskPartition {
            [pscustomobject]@{DiskIndex=1;DeviceID='partB';Size=180}
            [pscustomobject]@{DiskIndex=0;DeviceID='partA';Size=80}
        }
        Win32_LogicalDisk { [pscustomobject]@{DeviceID='V:';Size=260;FreeSpace=50} }
        Win32_LogicalDiskToPartition {
            foreach ($key in 'partA','partB') {
                [pscustomobject]@{Antecedent=@{DeviceID=$key};Dependent=@{DeviceID='V:'}}
            }
        }
        MSStorageDriver_FailurePredictStatus { [pscustomobject]@{InstanceName='hiddenB_0';PredictFailure=$true} }
        Win32_Battery {
            [pscustomobject]@{EstimatedChargeRemaining=80;PNPDeviceID='hiddenA'}
            [pscustomobject]@{EstimatedChargeRemaining=90;PNPDeviceID='hiddenB'}
        }
        BatteryStatus {
            [pscustomobject]@{InstanceName='hiddenB_0';PowerOnline=$false;Voltage=11000;Discharging=$true;DischargeRate=14000}
            [pscustomobject]@{InstanceName='hiddenA_0';PowerOnline=$true;Charging=$true;ChargeRate=4294967295}
        }
        BatteryStaticData {
            [pscustomobject]@{InstanceName='hiddenB_0';DesignedCapacity=200}
            [pscustomobject]@{InstanceName='hiddenA_0';DesignedCapacity=100}
        }
        BatteryFullChargedCapacity {
            [pscustomobject]@{InstanceName='hiddenA_0';FullChargedCapacity=70}
            [pscustomobject]@{InstanceName='hiddenB_0';FullChargedCapacity=150}
        }
        BatteryCycleCount {
            [pscustomobject]@{InstanceName='hiddenB_0';CycleCount=21}
            if ($fixture.duplicate) { [pscustomobject]@{InstanceName='hiddenB_0';CycleCount=25} }
        }
        default { throw "unexpected class $ClassName" }
    }
}
function Snapshot($topic) {
    $env:MENDLAN_TOPIC=$topic
    $Error.Clear()
    $raw = & "$PSScriptRoot/../src/diagnostics/inspect.ps1"
    if ($Error.Count -and !$fixture.swap) { throw "$($Error[0].Exception.Message) $($Error[0].ScriptStackTrace)" }
    if ($raw -match 'hidden|secret|partA|partB|V:') { throw 'private key exposed' }
    $raw | ConvertFrom-Json
}
$d=Snapshot health
if (!$d.disks[0].nvme -or $d.disks[0].wear_percent -ne 0 -or $d.disks[0].power_on_hours -ne 456 -or $d.disks[0].temperature_c -ne 37 -or $d.disks[0].read_errors_uncorrected -ne 2) { throw 'reliability counters' }
if ($null -ne $d.disks[1].wear_percent -or $d.issues -notcontains 'reliability_partial') { throw 'missing counters' }
if (!$d.volumes) { throw ($d | ConvertTo-Json -Depth 5) }
if ($d.volumes[0].partition_ids.Count -ne 2 -or $d.partitions[0].disk_id -ne 2 -or $d.partitions[1].disk_id -ne 1) { throw 'spanned volume' }
if ($d.disks[0].disk_id -ne 2 -or !$d.physical_disks[1].smart_predict_failure -or $null -ne $d.physical_disks[0].smart_predict_failure) { throw 'health mapping' }
$fixture.reads=0
$fixture.swap=$true
$d=Snapshot health
if ($d.physical_disks -or $d.disks[0].disk_id -or $d.issues -notcontains 'disk_topology_changed') { throw "hot swap $($fixture.reads) $($d | ConvertTo-Json -Depth 5)" }
$fixture.swap=$false
$b=Snapshot battery
if ($b.batteries[0].full_mwh -ne 70 -or $b.batteries[0].design_mwh -ne 100 -or $null -ne $b.batteries[0].cycles -or $b.batteries[1].cycles -ne 21 -or $b.batteries[1].charge_percent -ne 90) { throw "multi battery $($b | ConvertTo-Json -Depth 5)" }
if ($b.batteries[1].battery_power_mw -ne -14000 -or $null -ne $b.batteries[0].battery_power_mw -or !$b.batteries[0].external_power) { throw 'battery power mapping' }
$fixture.duplicate=$true
$b=Snapshot battery
if ($null -ne $b.batteries[1].cycles -or $b.cycles.Count -ne 2 -or $b.issues -notcontains 'battery_links_partial') { throw 'ambiguous cycles' }

$h=Snapshot hardware
if ($h.physical_cores -ne 8 -or $h.logical_processors -ne 16 -or $h.memory_slots -ne 2 -or $h.memory_modules_installed -ne 1) { throw 'cpu and memory inventory' }
if ($h.memory_modules[0].speed -ne 5600 -or $h.memory_modules[0].smbios_type -ne 34 -or $h.memory_modules[0].form_factor -ne 12) { throw 'module fields' }

# DesignCapacity may exist only on Win32_Battery. Never attach it without a unique match.
$fixture.match = $true
function Get-CimInstance($ClassName,$Namespace) {
    switch ($ClassName) {
        Win32_Battery {
            $pnp = if ($fixture.match) { 'hiddenA' } else { 'hiddenB' }
            [pscustomobject]@{EstimatedChargeRemaining=80;PNPDeviceID=$pnp;DesignCapacity=60000}
        }
        BatteryStaticData { [pscustomobject]@{InstanceName='hiddenA_0';DesignedCapacity=0} }
        BatteryFullChargedCapacity { [pscustomobject]@{InstanceName='hiddenA_0';FullChargedCapacity=48000} }
        BatteryCycleCount { [pscustomobject]@{InstanceName='hiddenA_0';CycleCount=42} }
        BatteryStatus { [pscustomobject]@{InstanceName='hiddenA_0';PowerOnline=$true;Voltage=11200} }
    }
}
$b=Snapshot battery
if ($b.batteries[0].design_mwh -ne 60000 -or $b.batteries[0].full_mwh -ne 48000) { throw 'single pack fallback missing' }
$fixture.match=$false
$b=Snapshot battery
if ($b.batteries[0].design_mwh -gt 0) { throw 'ambiguous fallback attached' }

function Get-CimInstance($ClassName,$Filter) {
    if ($ClassName -ne 'Win32_NetworkAdapterConfiguration' -or $Filter -ne 'IPEnabled=True') { throw 'unexpected network query' }
    [pscustomobject]@{DefaultIPGateway=@('fe80::1','0.0.0.0');DNSServerSearchOrder=@('192.0.2.53','invalid');Description='hidden'}
}
$n=Snapshot network
if (!$n.gateway_configured -or !$n.ipv6_gateway_configured -or $n.ipv4_gateway_configured) { throw 'IPv6-only gateway' }
if (!$n.dns_configured -or !$n.ipv4_dns_configured -or $n.ipv6_dns_configured) { throw 'IPv4-only resolver' }
if (($n | ConvertTo-Json) -match 'fe80|192\.0\.2') { throw 'address disclosed' }
