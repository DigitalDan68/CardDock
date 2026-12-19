[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$')]
    [string]$Version,
    [string]$ExecutablePath = 'target/x86_64-pc-windows-msvc/release/carddock.exe',
    [string]$OutputDirectory = 'dist'
)

$ErrorActionPreference = 'Stop'
$executable = (Resolve-Path -LiteralPath $ExecutablePath -ErrorAction Stop).Path

# Inspect the actual binary; do not silently ship a dynamically linked CRT.
$dumpbinCommand = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
if ($dumpbinCommand) {
    $dumpbinPath = $dumpbinCommand.Source
} else {
    $vswherePath = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (!(Test-Path -LiteralPath $vswherePath)) { throw 'Visual Studio vswhere.exe is required to inspect release dependencies.' }
    $dumpbinCandidates = @(& $vswherePath -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\**\bin\Hostx64\x64\dumpbin.exe')
    if ($LASTEXITCODE -ne 0 -or !$dumpbinCandidates.Count) { throw 'Cannot find the MSVC dumpbin tool.' }
    $dumpbinPath = $dumpbinCandidates[0]
}
$dependencies = & $dumpbinPath /dependents $executable
if ($LASTEXITCODE -ne 0) { throw 'Executable dependency inspection failed.' }
if ($dependencies -match '(?i)VCRUNTIME\d+\.dll|MSVCP\d+\.dll|api-ms-win-crt-') {
    throw 'The executable still needs an external C runtime. Build with the checked-in .cargo/config.toml settings.'
}

$output = (New-Item -ItemType Directory -Path $OutputDirectory -Force).FullName
$base = "CardDock-v$Version-windows-x64"
$bundle = (New-Item -ItemType Directory -Path (Join-Path $output $base) -Force).FullName
$exeName = "$base.exe"
$zipName = "$base.zip"
Copy-Item -LiteralPath $executable -Destination (Join-Path $output $exeName) -Force
Copy-Item -LiteralPath $executable -Destination (Join-Path $bundle $exeName) -Force
$instructions = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'RUN-ME.template.txt') -Raw
$instructions.Replace('{{VERSION}}', $Version) | Set-Content -LiteralPath (Join-Path $bundle 'RUN-ME.txt') -Encoding utf8
Compress-Archive -LiteralPath $bundle -DestinationPath (Join-Path $output $zipName) -Force
$checksums = foreach ($asset in @($exeName, $zipName)) {
    $digest = (Get-FileHash -LiteralPath (Join-Path $output $asset) -Algorithm SHA256).Hash.ToLowerInvariant()
    "$digest  $asset"
}
$checksums | Set-Content -LiteralPath (Join-Path $output 'SHA256SUMS.txt') -Encoding ascii
Write-Output "Packaged $exeName, $zipName, and SHA256SUMS.txt"
