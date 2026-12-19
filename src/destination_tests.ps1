# Mock storage and server resolution; these tests never inspect or change disks.
function Get-CimInstance { param($ClassName, $Filter, $ErrorAction)
    if ($Filter -eq "DeviceID='Z:'") { return [pscustomobject]@{ DriveType = 4; ProviderName = '\\nas\photos' } }
    return [pscustomobject]@{ DriveType = 3 }
}
function Get-Volume { param($FilePath, $ErrorAction)
    if ($FilePath -notlike 'C:\*') { throw 'Network paths must not use local volume lookup.' }
    return [pscustomobject]@{ Path = 'volume-with-no-matching-access-path' }
}
function Get-Partition { param($Volume, $ErrorAction)
    if (!$Volume) { throw 'The Volume association must be used.' }
    return [pscustomobject]@{ DiskNumber = 7 }
}
function Assert-Fails { param([scriptblock]$Action)
    $failed = $false
    try { & $Action } catch { $failed = $true }
    if (!$failed) { throw 'Expected rejection.' }
}
Assert-Fails { Assert-CardDockRemoteServer -Server 'localhost' }
Assert-Fails { Assert-CardDockRemoteServer -Server '127.0.0.1' }
# Replace server lookup for remote-share routing tests, avoiding network dependency.
$script:seenServer = ''
function Assert-CardDockRemoteServer { param($Server) $script:seenServer = $Server }
Test-CardDockDestination -Path '\\nas\photos\dump' -SourceDisk 1
if ($script:seenServer -ne 'nas') { throw 'UNC server was not validated.' }
$script:seenServer = ''
Test-CardDockDestination -Path '\\?\UNC\nas\photos\dump' -SourceDisk 1
if ($script:seenServer -ne 'nas') { throw 'Extended UNC server was not validated.' }
$script:seenServer = ''
Test-CardDockDestination -Path 'Z:\dump' -SourceDisk 1
if ($script:seenServer -ne 'nas') { throw 'Mapped drive server was not validated.' }
Test-CardDockDestination -Path 'C:\dump' -SourceDisk 1
Test-CardDockDestination -Path '\\?\C:\dump' -SourceDisk 1
Assert-Fails { Test-CardDockDestination -Path 'C:\dump' -SourceDisk 7 }
Assert-Fails { Test-CardDockDestination -Path '\\nas' -SourceDisk 1 }
