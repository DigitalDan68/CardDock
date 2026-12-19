function Assert-CardDockRemoteServer {
    param([string]$Server)
    if ($Server -in @('.', 'localhost', [Environment]::MachineName)) {
        throw 'Shares hosted on this computer are not supported. Choose another computer or a local folder on a different disk.'
    }
    try {
        $remoteAddresses = @([Net.Dns]::GetHostAddresses($Server))
        $localAddresses = @([Net.NetworkInformation.NetworkInterface]::GetAllNetworkInterfaces() |
            ForEach-Object { $_.GetIPProperties().UnicastAddresses } |
            ForEach-Object { $_.Address })
    } catch {
        throw "Cannot verify network server '$Server'. Check its name and network connection."
    }
    if ($remoteAddresses.Count -eq 0) { throw 'Cannot resolve the network server.' }
    foreach ($address in $remoteAddresses) {
        if ([Net.IPAddress]::IsLoopback($address)) { throw 'A network backup must be hosted on another computer.' }
        foreach ($localAddress in $localAddresses) {
            if ($address.Equals($localAddress) -or $address.MapToIPv6().Equals($localAddress.MapToIPv6())) {
                throw 'This network share points to this computer. Choose another computer or a local folder on a different disk.'
            }
        }
    }
}

function Test-CardDockDestination {
    param([string]$Path, [uint32]$SourceDisk)
    # canonicalize() in Rust resolves local junctions and symbolic links first.
    if ($Path.StartsWith('\\?\UNC\', [StringComparison]::OrdinalIgnoreCase)) {
        $Path = '\\' + $Path.Substring(8)
    } elseif ($Path.StartsWith('\\?\')) {
        $Path = $Path.Substring(4)
    }
    $networkPath = $null
    if ($Path.StartsWith('\\')) {
        $networkPath = $Path
    } elseif ($Path -match '^[A-Za-z]:\\') {
        $letter = $Path.Substring(0, 2)
        $logical = Get-CimInstance -ClassName Win32_LogicalDisk -Filter "DeviceID='$letter'" -ErrorAction Stop
        if ($logical.DriveType -eq 4) {
            if (!$logical.ProviderName) { throw 'The mapped network drive is disconnected. Reconnect it or select its UNC path.' }
            $networkPath = $logical.ProviderName
        }
    } else {
        throw 'Choose an absolute local folder or a network share folder.'
    }
    if ($networkPath) {
        if ($networkPath -notmatch '^\\\\([^\\]+)\\([^\\]+)') { throw 'Choose a folder inside a network share, such as \\server\share\folder.' }
        Assert-CardDockRemoteServer -Server $Matches[1]
        # Remote storage has no local Windows partition object. The actual copy,
        # flush, and read-back verification establish access and byte integrity.
        return
    }
    $volumes = @(Get-Volume -FilePath ($Path.TrimEnd('\') + '\') -ErrorAction Stop)
    if ($volumes.Count -ne 1) { throw 'Cannot determine destination volume.' }
    $partitions = @(Get-Partition -Volume $volumes[0] -ErrorAction Stop)
    if ($partitions.Count -ne 1) { throw 'Cannot determine destination physical disk.' }
    if ($partitions[0].DiskNumber -eq $SourceDisk) { throw 'The backup destination must be on a different physical disk.' }
}
