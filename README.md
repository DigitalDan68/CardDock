# CardDock

A native Rust GUI for Windows 10/11 to copy an SD card to a chosen folder, verify it, and optionally quick-format the card. Copy and SHA-256 verification run on a background thread so the GUI stays responsive. No Python or .NET runtime is needed.

## Download for Windows

Open the **[latest Windows release](https://github.com/DigitalDan68/CardDock/releases/latest)**, download the `CardDock-v<version>-windows-x64.exe` asset, and double-click it. No Rust installation or Visual Studio build tools are required to run this download. It is a portable app for **64-bit Windows 10/11**, with the C runtime linked into the executable. Only formatting asks for administrator approval.

Each release also includes a ZIP with the app and instructions, plus SHA-256 checksums. The executable is unsigned, so Windows may display a publisher or reputation warning.

## How it works

![CardDock workflow: choose a card and content, dump to a local disk or network share, verify hashes, then optionally format.](docs/images/workflow.svg)

### 1. Choose a card and dump photos

Click **Refresh cards**, then select your card by its drive letter and capacity. Choose **Photos** to copy `DCIM`, including its subfolders and sidecar files. Click **Browse folder…** to select another local disk or a network destination, then click **Dump & verify Photos**.

![CardDock in Photos mode, showing the card selector, DCIM source, destination browser, dump button, and separate format controls.](docs/images/photos.jpg)

### 2. Switch to video when needed

Choose **Video** to copy `PRIVATE\M4ROOT\CLIP`. You can choose a different destination for video. Each dump creates a separate folder; the original card structure is preserved inside its `data` folder.

![CardDock in Video mode with PRIVATE\M4ROOT\CLIP as the source and the Dump and verify Video button.](docs/images/video.jpg)

### 3. Back up everything before formatting

Choose **Entire card** if you want all supported card content in one dump. After copying, CardDock flushes the output files and compares SHA-256 hashes of the source and backup. Successful photo and video dumps are tracked together for the same card during the current session.

**Format card…** is a separate action that erases the whole volume. Before requesting Windows approval, CardDock checks that every current card file and directory is covered by verified dumps, rechecks the copies, and requires the displayed `ERASE X:` phrase. If other content remains, it blocks formatting and names an unbacked path.

![CardDock in Entire card mode, with separate formatting controls and the requirement to back up all content before erasing.](docs/images/entire-card.jpg)

These are screenshots of the running app before a card or destination has been selected. The dump button is disabled until both are chosen; formatting is disabled until at least one verified dump exists. No copy or format operation was performed to capture these images.

## Build and run

Install Rust's stable MSVC toolchain from https://rustup.rs/ and Visual Studio's **Desktop development with C++** workload (including the x64/x86 MSVC tools and Windows SDK). Open a new terminal in this folder:

```powershell
cargo test
cargo build --release
.\target\release\carddock.exe
```

Alternatively double-click `build.cmd`, then run `target\release\carddock.exe`. Cargo downloads the GUI and other dependencies on the first build. The resulting executable can be moved elsewhere on your Windows computer; it includes the storage scripts. Use the normal Windows PowerShell 5.1 and Storage module supplied with Windows.

## Use

1. Insert your card and click **Refresh cards**. Select the correct drive by letter, label, capacity, and disk number. USB hard drives can also appear; Windows cannot reliably distinguish every card reader from another USB storage device.
2. Select **Photos** to dump `DCIM`, **Video** to dump `PRIVATE\M4ROOT\CLIP`, or **Entire card** to copy everything except the excluded Windows system folders. Selection is by folder, not extension: every file and subfolder inside the selected source is included, preserving sidecar files. Missing or empty media folders report an error instead of claiming a successful dump.
3. Click **Browse folder…** and choose an existing folder on another local physical disk or a network share. Both UNC paths (such as `\\nas\photos`) and mapped network drives are supported. Connect to the share in File Explorer first using your normal Windows account. Shares hosted on this same computer are refused to avoid backing up onto the card through a share. Make sure the destination has sufficient free space.
4. Click **Dump & verify Photos**, **Dump & verify Video**, or **Dump & verify Entire card**. CardDock creates `SD-<letter>-<media-type>-<timestamp>/data/`, copies the files, flushes each output file, and reads back both source and destination to compare SHA-256 hashes. Original card paths are preserved: a photo stays under `data\DCIM\...`, and a video stays under `data\PRIVATE\M4ROOT\CLIP\...`. Do not edit or use the card while this runs. It saves `manifest.json` containing the selected source folder, hashes, and device details after successful verification. Each dump gets a new folder; existing dumps are not overwritten.
5. You can dump Photos and Video separately, even to different destination folders. Successful dumps for the same card are tracked in this session. A new successful dump replaces the tracked dump for the same media type; an Entire card dump replaces the whole tracked set. Changing cards, refreshing cards, or closing the app clears the tracked set; the files on disk remain saved. Existing manifests are not imported on restart.
6. Optionally choose **exFAT**, **FAT32**, or **NTFS**, click **Format card…**, and type the displayed `ERASE X:` phrase. Formatting erases the whole selected volume, including both media folders. The app requires every current card file and directory to be covered by the session's verified dumps, then rechecks all those backups and source folders before requesting Windows administrator approval for `Format-Volume`. A photo-only dump cannot authorize erasing unbacked video. If coverage is incomplete, the error names an unbacked path: dump the other media type, or choose Entire card if other folders remain. Formatting is never automatic. If you dismiss approval or any check fails, the app reports failure and retains the dumps.

Keep applications using the card closed until completion. If you change or remove a card, refresh and select it again. The format action uses disk unique ID, serial when available, size, partition number, offset, drive letter, filesystem, and label to check the target again in the elevated process. It excludes Windows boot/system disks and read-only/offline disks. Physical device identity provided by a reader can be weak or reused; always inspect the selected device yourself.

## Scope and limits

- This is a **file dump**, not a sector image. It does not preserve partition tables, deleted files, boot sectors, file timestamps, permissions, alternate data streams, or every filesystem metadata attribute.
- The root Windows folders `System Volume Information` and `$RECYCLE.BIN` are excluded. Other unreadable files fail the dump; links and junctions are refused. Empty directories are copied.
- Supports mounted FAT/FAT32/exFAT/NTFS volumes on USB, SD, or MMC disks with one drive-letter partition. Unformatted cards, multiple mounted partitions, locked encrypted volumes, and readers reported as internal SATA/NVMe storage are not supported. Other unmounted partitions are left alone. This app formats the selected volume; it does not repartition the disk.
- Quick format is not secure erasure. FAT32 is offered only for volumes up to 32 decimal GB because of Windows formatting limits. Camera compatibility varies; use the filesystem your camera requires, or format in-camera after copying.
- Cancellation leaves a partial dump marked `INCOMPLETE.txt`; keep the original card. Cancel can take time during a blocked filesystem or device operation. Closing the app during a job is blocked until the operation stops. Formatting cannot be cancelled from the app once requested.
- Verification adds reads: the initial dump reads the card twice and backup once, and formatting rechecks both. The safety checks intentionally cost time. A failing card, disconnect, write error, changed file, or insufficient space aborts the operation. Verification is a sequence of reads, not an atomic filesystem snapshot; keep both locations idle throughout. A hash match verifies the bytes read; it is not a guarantee against hardware failure or later changes.
- Dump and format errors are shown in the GUI. Elevated format results are also written to `format-result.txt` in the dump folder when the elevated process reaches that stage.
- Network destinations use your existing Windows connection and credentials. Copying, flushing, and verification run as your normal user; only formatting is elevated. If a share disconnects or rejects a write/read, the dump fails and cannot count toward formatting approval. A NAS controls its own caching and storage durability, so a successful flush and read-back cannot guarantee persistence through a server power failure. Make sure the remote share is backed by storage independent of the SD card; the app can reject local-host shares but cannot inspect a remote server's physical disks.

## Validation status

The test suite checks photo/video folder selection, missing and unsafe source paths, scoped verification, partial-dump format rejection, combined photo/video coverage, newly added unbacked files, content corruption, unexpected files, cancellation, PowerShell argument quoting, readable errors, UNC and mapped-drive routing, same-disk rejection, and loopback-share rejection. Storage commands are mocked in destination routing tests; these tests do not erase disks or require a network server. Live copying to your particular NAS and formatting require a trial with a disposable card and files whose backup you can inspect independently.

## Development and automatic releases

Use the **dev** branch for ongoing development. Pushing to `dev` or `main` does not publish or build a release. The [Windows release workflow](.github/workflows/windows-release.yml) runs automatically only when a GitHub release is **published**; publishing a pre-release also triggers it. Saving a draft or pushing a tag alone does not trigger it.

To publish a new version:

1. Finish and test changes on `dev`, then merge them into `main`.
2. Update the package version in `Cargo.toml`, run Cargo to update `Cargo.lock`, and commit both files before making the release.
3. On GitHub, open **Releases → Draft a new release**. Create a tag such as `v0.3.0` from the intended `main` commit. The tag must equal `v` plus the Cargo package version. Make sure that commit includes the workflow and packaging scripts.
4. Click **Publish release**. GitHub Actions tests and builds the exact tagged source on Windows, checks that the executable does not require the external C runtime, and attaches the EXE, ZIP with instructions, and `SHA256SUMS.txt` after success. Downloads appear when the job finishes, not immediately when the release is published.

For a build-only check, open **Actions → Windows release → Run workflow** and choose a branch. This manual run tests and packages that branch and saves an Actions artifact for 14 days; it does not upload to or change any GitHub release. Failed jobs never reach the release upload step. Re-running a successful release job replaces its three assets with the rebuilt versions. The workflow uses GitHub's built-in token, so no personal access token or extra repository secret is required.
