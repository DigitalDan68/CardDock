use crate::device::{self, Device};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs::{self, File}, io::{Read, Write}, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering}, mpsc::Sender, Arc}, time::{Instant, SystemTime, UNIX_EPOCH}};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry { pub path: PathBuf, pub bytes: u64, pub sha256: String }
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub device: Device,
    pub folder: PathBuf,
    #[serde(default)]
    pub source_folder: PathBuf,
    pub files: Vec<Entry>,
    pub directories: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpKind { Photos, Video, EntireCard }
impl DumpKind {
    pub fn label(self) -> &'static str {
        match self { Self::Photos => "Photos", Self::Video => "Video", Self::EntireCard => "Entire card" }
    }
    pub fn folder(self) -> PathBuf {
        match self { Self::Photos => PathBuf::from("DCIM"), Self::Video => PathBuf::from("PRIVATE").join("M4ROOT").join("CLIP"), Self::EntireCard => PathBuf::new() }
    }
}
pub enum Event {
    Devices(Result<Vec<Device>, String>),
    Progress { phase: String, done: u64, total: u64 },
    Dumped(Result<Receipt, String>),
    Formatted(Result<(), String>),
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err("Cancelled. The partial dump was kept and cannot be used to approve formatting.".into()) } else { Ok(()) }
}
fn err(e: impl std::fmt::Display, path: &Path) -> String { format!("{}: {e}", path.display()) }
fn reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))] { meta.file_type().is_symlink() }
}

fn inventory(root: &Path, skip_system: bool, cancel: &AtomicBool) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        cancelled(cancel)?;
        let dir = root.join(&relative);
        for item in fs::read_dir(&dir).map_err(|e| err(e, &dir))? {
            cancelled(cancel)?;
            let item = item.map_err(|e| err(e, &dir))?;
            let name = item.file_name();
            if skip_system && relative.as_os_str().is_empty() && ["System Volume Information", "$RECYCLE.BIN"].iter().any(|s| name.to_string_lossy().eq_ignore_ascii_case(s)) { continue }
            let path = item.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| err(e, &path))?;
            if reparse(&meta) { return Err(format!("Links and junctions are not supported: {}", path.display())); }
            let rel = relative.join(name);
            if meta.is_dir() { dirs.push(rel.clone()); pending.push(rel); }
            else if meta.is_file() { files.push(rel); }
            else { return Err(format!("Unsupported file type: {}", path.display())); }
        }
    }
    files.sort(); dirs.sort();
    Ok((files, dirs))
}

fn scoped_inventory(root: &Path, scope: &Path, cancel: &AtomicBool) -> Result<(Vec<PathBuf>, Vec<PathBuf>), String> {
    if scope.as_os_str().is_empty() { return inventory(root, true, cancel); }
    let mut current = root.to_path_buf();
    for component in scope.components() {
        let std::path::Component::Normal(name) = component else { return Err("The source folder must be a relative folder inside the card.".into()); };
        current.push(name);
        let meta = fs::symlink_metadata(&current).map_err(|e| err(e, &current))?;
        if !meta.is_dir() || reparse(&meta) { return Err(format!("Source folder is not a normal directory: {}", current.display())); }
    }
    let (files, dirs) = inventory(&current, false, cancel)?;
    let files = files.into_iter().map(|p| scope.join(p)).collect();
    // Include ancestors so the dump preserves the original card folder structure.
    let mut directories: Vec<_> = scope.ancestors().filter(|p| !p.as_os_str().is_empty()).map(Path::to_path_buf).collect();
    directories.extend(dirs.into_iter().map(|p| scope.join(p)));
    directories.sort(); directories.dedup();
    Ok((files, directories))
}

fn hash(path: &Path, cancel: &AtomicBool) -> Result<(u64, String), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| err(e, path))?;
    if reparse(&meta) || !meta.is_file() { return Err(format!("File changed or became a link: {}", path.display())); }
    let mut file = File::open(path).map_err(|e| err(e, path))?;
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    let mut bytes = 0;
    loop {
        cancelled(cancel)?;
        let n = file.read(&mut buffer).map_err(|e| err(e, path))?;
        if n == 0 { break; }
        digest.update(&buffer[..n]); bytes += n as u64;
    }
    Ok((bytes, format!("{:x}", digest.finalize())))
}

fn verify_tree(root: &Path, receipt: &Receipt, skip_system: bool, cancel: &AtomicBool, tx: &Sender<Event>, phase: &str) -> Result<(), String> {
    let (files, dirs) = if skip_system { scoped_inventory(root, &receipt.source_folder, cancel)? } else { inventory(root, false, cancel)? };
    if files != receipt.files.iter().map(|e| e.path.clone()).collect::<Vec<_>>() || dirs != receipt.directories {
        return Err(format!("Folder contents changed: {}", root.display()));
    }
    let total = receipt.files.iter().map(|e| e.bytes).sum();
    let mut done = 0;
    let mut last = Instant::now();
    let _ = tx.send(Event::Progress { phase: phase.into(), done, total });
    for entry in &receipt.files {
        let path = root.join(&entry.path);
        let (bytes, digest) = hash(&path, cancel)?;
        if bytes != entry.bytes || digest != entry.sha256 { return Err(format!("Verification failed: {}", path.display())); }
        done += bytes;
        if last.elapsed().as_millis() >= 100 || done == total {
            let _ = tx.send(Event::Progress { phase: phase.into(), done, total });
            last = Instant::now();
        }
    }
    let (final_files, final_dirs) = if skip_system { scoped_inventory(root, &receipt.source_folder, cancel)? } else { inventory(root, false, cancel)? };
    if files != final_files || dirs != final_dirs { return Err("Files changed during verification. Close applications using the card and retry.".into()); }
    Ok(())
}

pub fn dump(device: Device, destination: PathBuf, kind: DumpKind, cancel: Arc<AtomicBool>, tx: &Sender<Event>) -> Result<Receipt, String> {
    device::check(&device)?;
    device::validate_destination(&device, &destination)?;
    let source = device::root(&device);
    let _ = tx.send(Event::Progress { phase: "Scanning card".into(), done: 0, total: 0 });
    let source_folder = kind.folder();
    let (files, directories) = scoped_inventory(&source, &source_folder, &cancel)?;
    if kind != DumpKind::EntireCard && files.is_empty() {
        return Err(format!("No files found in {}. Check the card or choose Entire card.", source.join(&source_folder).display()));
    }
    let total = files.iter().try_fold(0u64, |acc, p| {
        let path = source.join(p);
        fs::metadata(&path).map(|m| acc.saturating_add(m.len())).map_err(|e| err(e, &path))
    })?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis();
    let folder = destination.join(format!("SD-{}-{}-{stamp}", device.letter, kind.label().replace(' ', "-")));
    fs::create_dir(&folder).map_err(|e| err(e, &folder))?;
    fs::write(folder.join("INCOMPLETE.txt"), "This dump is incomplete or unverified. Do not erase the card.\r\n").map_err(|e| e.to_string())?;
    let data = folder.join("data");
    fs::create_dir(&data).map_err(|e| err(e, &data))?;
    for dir in &directories { fs::create_dir_all(data.join(dir)).map_err(|e| err(e, dir))?; }
    let mut entries = Vec::new();
    let mut buffer = vec![0; 4 * 1024 * 1024];
    let mut done = 0;
    let mut last = Instant::now();
    for relative in files {
        cancelled(&cancel)?;
        let from = source.join(&relative);
        let to = data.join(&relative);
        if reparse(&fs::symlink_metadata(&from).map_err(|e| err(e, &from))?) { return Err("A source file became a link; dump stopped.".into()); }
        let mut input = File::open(&from).map_err(|e| err(e, &from))?;
        let mut output = File::options().write(true).create_new(true).open(&to).map_err(|e| err(e, &to))?;
        let mut digest = Sha256::new();
        let mut bytes = 0;
        loop {
            cancelled(&cancel)?;
            let n = input.read(&mut buffer).map_err(|e| err(e, &from))?;
            if n == 0 { break; }
            output.write_all(&buffer[..n]).map_err(|e| err(e, &to))?;
            digest.update(&buffer[..n]); bytes += n as u64; done += n as u64;
            if last.elapsed().as_millis() >= 100 {
                let _ = tx.send(Event::Progress { phase: format!("Copying {}", relative.display()), done, total });
                last = Instant::now();
            }
        }
        output.sync_all().map_err(|e| err(e, &to))?;
        entries.push(Entry { path: relative, bytes, sha256: format!("{:x}", digest.finalize()) });
    }
    let receipt = Receipt { device, folder, source_folder, files: entries, directories };
    verify_tree(&data, &receipt, false, &cancel, tx, "Verifying backup (SHA-256)")?;
    verify_tree(&source, &receipt, true, &cancel, tx, "Checking source (SHA-256)")?;
    device::check(&receipt.device)?;
    cancelled(&cancel)?;
    let manifest = serde_json::to_vec_pretty(&receipt).map_err(|e| e.to_string())?;
    let mut file = File::create(receipt.folder.join("manifest.json")).map_err(|e| e.to_string())?;
    file.write_all(&manifest).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
    fs::remove_file(receipt.folder.join("INCOMPLETE.txt")).map_err(|e| e.to_string())?;
    Ok(receipt)
}

fn require_complete_coverage(root: &Path, receipts: &[Receipt], cancel: &AtomicBool) -> Result<(), String> {
    let (files, directories) = inventory(root, true, cancel)?;
    let backed_files: std::collections::BTreeSet<_> = receipts.iter().flat_map(|r| r.files.iter().map(|f| f.path.clone())).collect();
    let backed_directories: std::collections::BTreeSet<_> = receipts.iter().flat_map(|r| r.directories.iter().cloned()).collect();
    if let Some(path) = files.iter().find(|p| !backed_files.contains(*p)).or_else(|| directories.iter().find(|p| !backed_directories.contains(*p))) {
        return Err(format!("Formatting blocked: {} has not been backed up in this session. Dump the other media type, or choose Entire card, before formatting.", path.display()));
    }
    Ok(())
}

pub fn format_verified(receipts: Vec<Receipt>, filesystem: String, cancel: Arc<AtomicBool>, tx: &Sender<Event>) -> Result<(), String> {
    let receipt = receipts.last().ok_or("No verified dumps are available.")?;
    if receipts.iter().any(|r| r.device != receipt.device) { return Err("The verified dumps belong to different cards.".into()); }
    device::check(&receipt.device)?;
    let source = device::root(&receipt.device);
    require_complete_coverage(&source, &receipts, &cancel)?;
    for dump in &receipts {
        device::validate_destination(&dump.device, dump.folder.parent().ok_or("Invalid backup location")?)?;
        verify_tree(&dump.folder.join("data"), dump, false, &cancel, tx, "Rechecking backup before erase")?;
        verify_tree(&source, dump, true, &cancel, tx, "Rechecking card before erase")?;
    }
    require_complete_coverage(&source, &receipts, &cancel)?;
    cancelled(&cancel)?;
    let _ = tx.send(Event::Progress { phase: "Approve Windows administrator prompt to format. Do not remove the card.".into(), done: 0, total: 0 });
    device::format(&receipt.device, &filesystem, &receipt.folder.join("format-result.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!("carddock-test-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&p).unwrap(); p
    }
    fn device() -> Device {
        Device { letter:"Z".into(), label:"TEST".into(), filesystem:"exFAT".into(), size:0, disk:99, unique_id:"test".into(), serial:"test".into(), disk_size:0, offset:0, partition:1, bus:"USB".into() }
    }
    #[test]
    fn detects_same_length_corruption_and_added_files() {
        let dir = temp(); fs::write(dir.join("photo"), b"abc").unwrap();
        let cancel = AtomicBool::new(false);
        let (_, sha256) = hash(&dir.join("photo"), &cancel).unwrap();
        let receipt = Receipt { device: device(), folder:dir.clone(), source_folder:PathBuf::new(), files:vec![Entry { path:"photo".into(), bytes:3, sha256 }], directories:vec![] };
        let (tx, _rx) = std::sync::mpsc::channel();
        assert!(verify_tree(&dir, &receipt, false, &cancel, &tx, "test").is_ok());
        fs::write(dir.join("photo"), b"abd").unwrap();
        assert!(verify_tree(&dir, &receipt, false, &cancel, &tx, "test").is_err());
        fs::write(dir.join("photo"), b"abc").unwrap(); fs::write(dir.join("new"), b"x").unwrap();
        assert!(verify_tree(&dir, &receipt, false, &cancel, &tx, "test").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn cancellation_stops_inventory() {
        let dir = temp();
        assert!(inventory(&dir, true, &AtomicBool::new(true)).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
    fn sample_card() -> PathBuf {
        let root = temp();
        fs::create_dir_all(root.join("DCIM").join("100CAM")).unwrap();
        fs::create_dir_all(root.join(DumpKind::Video.folder())).unwrap();
        fs::write(root.join("DCIM").join("100CAM").join("photo.jpg"), b"photo").unwrap();
        fs::write(root.join(DumpKind::Video.folder()).join("video.mp4"), b"video").unwrap();
        root
    }
    fn scoped_receipt(root: &Path, kind: DumpKind) -> Receipt {
        let cancel = AtomicBool::new(false);
        let (files, directories) = scoped_inventory(root, &kind.folder(), &cancel).unwrap();
        let files = files.into_iter().map(|path| { let (bytes, sha256) = hash(&root.join(&path), &cancel).unwrap(); Entry { path, bytes, sha256 } }).collect();
        Receipt { device:device(), folder:root.to_path_buf(), source_folder:kind.folder(), files, directories }
    }
    #[test]
    fn media_selection_keeps_only_requested_tree() {
        let root = sample_card();
        let photo = scoped_receipt(&root, DumpKind::Photos);
        let video = scoped_receipt(&root, DumpKind::Video);
        assert_eq!(photo.files.len(), 1);
        assert!(photo.files[0].path.starts_with("DCIM"));
        assert_eq!(video.files.len(), 1);
        assert!(video.files[0].path.starts_with(DumpKind::Video.folder()));
        let (tx, _rx) = std::sync::mpsc::channel();
        assert!(verify_tree(&root, &photo, true, &AtomicBool::new(false), &tx, "photos").is_ok());
        assert!(scoped_inventory(&root, Path::new("../outside"), &AtomicBool::new(false)).is_err());
        assert!(scoped_inventory(&root, Path::new("MISSING"), &AtomicBool::new(false)).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn partial_dump_cannot_enable_erasure_and_combined_dumps_cover_card() {
        let root = sample_card();
        let cancel = AtomicBool::new(false);
        let photo = scoped_receipt(&root, DumpKind::Photos);
        let video = scoped_receipt(&root, DumpKind::Video);
        assert!(require_complete_coverage(&root, &[photo.clone()], &cancel).is_err());
        assert!(require_complete_coverage(&root, &[video.clone()], &cancel).is_err());
        let combined = vec![photo, video];
        assert!(require_complete_coverage(&root, &combined, &cancel).is_ok());
        fs::write(root.join("new-file.txt"), b"new").unwrap();
        assert!(require_complete_coverage(&root, &combined, &cancel).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
