use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use std::{process::{Command, Output}, path::Path};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Device {
    pub letter: String,
    pub label: String,
    pub filesystem: String,
    pub size: u64,
    pub disk: u32,
    pub unique_id: String,
    pub serial: String,
    pub disk_size: u64,
    pub offset: u64,
    pub partition: u32,
    pub bus: String,
}

pub fn quote(value: &str) -> String { format!("'{}'", value.replace('\'', "''")) }

fn command(script: &str) -> Command {
    let script = format!("$ProgressPreference = 'SilentlyContinue'\n$ErrorActionPreference = 'Stop'\n[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)\ntry {{ & {{\n{script}\n}} }} catch {{ $message = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($_.Exception.Message)); [Console]::Out.WriteLine('CARDDOCK_ERROR:' + $message); exit 1 }}");
    let encoded: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-OutputFormat", "Text", "-EncodedCommand", &STANDARD.encode(encoded)]);
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}

fn run(script: &str) -> Result<Output, String> {
    if !cfg!(windows) { return Err("CardDock requires Windows 10 or 11.".into()); }
    let output = command(script).output().map_err(|e| format!("Cannot run Windows storage tools: {e}"))?;
    if !output.status.success() {
        // PowerShell 5.1 may serialize startup/progress errors as CLIXML even
        // with text output requested. Our explicit error channel avoids it.
        for line in String::from_utf8_lossy(&output.stdout).lines().rev() {
            if let Some(encoded) = line.strip_prefix("CARDDOCK_ERROR:") {
                if let Ok(bytes) = STANDARD.decode(encoded) {
                    return Err(String::from_utf8_lossy(&bytes).trim().to_string());
                }
            }
        }
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(output)
}

pub fn discover() -> Result<Vec<Device>, String> {
    let output = run(include_str!("discover.ps1"))?;
    serde_json::from_slice(&output.stdout).map_err(|e| format!("Cannot read storage inventory: {e}"))
}

pub fn check(expected: &Device) -> Result<(), String> {
    let current = discover()?;
    if current.iter().any(|d| d == expected) { Ok(()) }
    else { Err("The card identity or volume changed. Refresh and select the card again.".into()) }
}

pub fn root(device: &Device) -> std::path::PathBuf { format!("{}:\\", device.letter).into() }

pub fn validate_destination(device: &Device, path: &Path) -> Result<(), String> {
    let resolved = std::fs::canonicalize(path).map_err(|e| format!("Cannot access destination {}: {e}", path.display()))?;
    let script = format!("{}\nTest-CardDockDestination -Path {} -SourceDisk {}", include_str!("destination.ps1"), quote(&resolved.to_string_lossy()), device.disk);
    run(&script).map(|_| ())
}

pub fn format(device: &Device, filesystem: &str, log_path: &Path) -> Result<(), String> {
    if !["exFAT", "FAT32", "NTFS"].contains(&filesystem) { return Err("Unsupported filesystem".into()); }
    check(device)?;
    // Elevated processes may not see the user's mapped drives or SMB credentials.
    // Write the elevated result locally, then copy it using the normal user's session.
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos();
    let local_log = std::env::temp_dir().join(format!("CardDock-format-{}-{stamp}.txt", std::process::id()));
    std::fs::File::options().write(true).create_new(true).open(&local_log).map_err(|e| format!("Cannot create format result file: {e}"))?;
    // All interpolated strings are single-quoted PowerShell literals. No user input is executable code.
    let child = format!(r#"
$ErrorActionPreference = 'Stop'
try {{
  $d = Get-Disk -Number {disk} -ErrorAction Stop
  if ($d.IsBoot -or $d.IsSystem -or $d.IsOffline -or $d.IsReadOnly -or
      ([string]$d.BusType -notin @('USB','SD','MMC')) -or
      ([string]$d.UniqueId).Trim() -cne {uid} -or
      ([string]$d.SerialNumber).Trim() -cne {serial} -or
      [uint64]$d.Size -ne {size}) {{ throw 'Disk identity or eligibility changed; refusing to format.' }}
  $parts = @(Get-Partition -DiskNumber {disk} -ErrorAction Stop | Where-Object {{ $_.DriveLetter }})
  if ($parts.Count -ne 1) {{ throw 'Multiple mounted partitions; refusing to format.' }}
  $p = $parts[0]
  if ([string]$p.DriveLetter -cne {letter} -or $p.PartitionNumber -ne {partition} -or [uint64]$p.Offset -ne {offset}) {{ throw 'Partition changed; refusing to format.' }}
  $v = $p | Get-Volume -ErrorAction Stop
  if ([uint64]$v.Size -ne {volume_size} -or [string]$v.FileSystemLabel -cne {label} -or [string]$v.FileSystem -cne {old_fs}) {{ throw 'Volume changed; refusing to format.' }}
  Format-Volume -DriveLetter {letter} -FileSystem {fs} -NewFileSystemLabel 'SDCARD' -Force -Confirm:$false -ErrorAction Stop | Out-Null
  'Format completed.' | Set-Content -LiteralPath {log} -Encoding UTF8
  exit 0
}} catch {{
  $_.Exception.Message | Set-Content -LiteralPath {log} -Encoding UTF8
  exit 1
}}
"#, disk=device.disk, uid=quote(&device.unique_id), serial=quote(&device.serial), size=device.disk_size,
        letter=quote(&device.letter), partition=device.partition, offset=device.offset,
        volume_size=device.size, label=quote(&device.label), old_fs=quote(&device.filesystem),
        fs=quote(filesystem), log=quote(&local_log.to_string_lossy()));
    let encoded: Vec<u8> = child.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let parent = format!(r#"
$ErrorActionPreference = 'Stop'
try {{
 $p = Start-Process -FilePath "$PSHOME\powershell.exe" -Verb RunAs -WindowStyle Hidden -Wait -PassThru -ArgumentList @('-NoLogo','-NoProfile','-NonInteractive','-EncodedCommand','{}')
 if ($p.ExitCode -ne 0) {{ throw 'Formatting failed. See format-result.txt in the dump folder.' }}
}} catch {{ Write-Error $_; exit 1 }}
"#, STANDARD.encode(encoded));
    let result = run(&parent);
    let detail = std::fs::read_to_string(&local_log).unwrap_or_default();
    if !detail.trim().is_empty() { let _ = std::fs::write(log_path, &detail); }
    let _ = std::fs::remove_file(&local_log);
    result.map(|_| ()).map_err(|error| {
        let detail = detail.trim_start_matches('\u{feff}').trim();
        if detail.is_empty() { error } else { format!("{error}\n{detail}") }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quotes_are_data() { assert_eq!(quote("a'b;$(x)"), "'a''b;$(x)'"); }
    #[test]
    #[cfg(windows)]
    fn errors_are_plain_text() {
        let error = run("throw 'Readable test error'").unwrap_err();
        assert!(error.contains("Readable test error"));
        assert!(!error.contains("CLIXML") && !error.contains("<Objs"), "{error}");
    }
    #[test]
    #[cfg(windows)]
    fn destination_checks_local_and_network_paths() {
        let script = format!("{}\n{}", include_str!("destination.ps1"), include_str!("destination_tests.ps1"));
        run(&script).unwrap();
    }
}
