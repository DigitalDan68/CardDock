$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
$items = @(foreach ($d in Get-Disk -ErrorAction Stop) {
    if ($d.IsBoot -or $d.IsSystem -or $d.IsOffline -or $d.IsReadOnly) { continue }
    if ([string]$d.BusType -notin @('USB','SD','MMC')) { continue }
    if ([string]::IsNullOrWhiteSpace([string]$d.UniqueId)) { continue }
    $parts = @(Get-Partition -DiskNumber $d.Number -ErrorAction Stop | Where-Object { $_.DriveLetter })
    if ($parts.Count -ne 1) { continue }
    $p = $parts[0]
    $v = $p | Get-Volume -ErrorAction Stop
    if (!$v -or $v.FileSystem -notin @('FAT','FAT32','exFAT','NTFS')) { continue }
    [pscustomobject]@{
        letter = [string]$p.DriveLetter
        label = [string]$v.FileSystemLabel
        filesystem = [string]$v.FileSystem
        size = [uint64]$v.Size
        disk = [uint32]$d.Number
        unique_id = ([string]$d.UniqueId).Trim()
        serial = ([string]$d.SerialNumber).Trim()
        disk_size = [uint64]$d.Size
        offset = [uint64]$p.Offset
        partition = [uint32]$p.PartitionNumber
        bus = [string]$d.BusType
    }
})
ConvertTo-Json -InputObject $items -Compress -Depth 4
