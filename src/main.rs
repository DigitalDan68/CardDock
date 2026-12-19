#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod backup;
mod device;

use backup::{DumpKind, Event, Receipt};
use device::Device;
use eframe::egui;
use std::{path::PathBuf, sync::{atomic::{AtomicBool, Ordering}, mpsc::{self, Receiver, Sender}, Arc}, time::Duration};

struct App {
    devices: Vec<Device>, selected: Option<usize>, destination: Option<PathBuf>,
    tx: Sender<Event>, rx: Receiver<Event>, cancel: Arc<AtomicBool>,
    busy: bool, formatting: bool, phase: String, done: u64, total: u64,
    receipt: Option<Receipt>, filesystem: String, confirm: bool, typed: String,
    kind: DumpKind, receipts: Vec<Receipt>,
    error: Option<String>, notice: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(12.0, 12.0);
        style.spacing.button_padding = egui::vec2(16.0, 10.0);
        cc.egui_ctx.set_style(style);
        let (tx, rx) = mpsc::channel();
        let mut app = Self { devices: vec![], selected: None, destination: None, tx, rx,
            cancel: Arc::new(AtomicBool::new(false)), busy: false, formatting: false,
            phase: String::new(), done:0, total:0, receipt:None, filesystem:"exFAT".into(),
            kind:DumpKind::Photos, receipts:vec![],
            confirm:false, typed:String::new(), error:None, notice:"Insert an SD card, then choose Refresh cards.".into() };
        app.refresh(); app
    }
    fn refresh(&mut self) {
        self.busy = true; self.phase = "Finding cards".into(); self.receipt = None;
        self.receipts.clear();
        self.error = None; self.selected = None; self.done = 0; self.total = 0;
        let tx = self.tx.clone();
        std::thread::spawn(move || { let _ = tx.send(Event::Devices(device::discover())); });
    }
    fn start_dump(&mut self) {
        let Some(device) = self.selected.and_then(|i| self.devices.get(i)).cloned() else { return; };
        let Some(destination) = self.destination.clone() else { return; };
        self.busy = true; self.formatting = false; self.error = None;
        self.phase = "Preparing dump".into(); self.done = 0; self.total = 0;
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone(); let tx = self.tx.clone();
        let kind = self.kind;
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| backup::dump(device, destination, kind, cancel, &tx))
                .unwrap_or_else(|_| Err("The copy worker stopped unexpectedly. The dump is unverified; keep the card.".into()));
            let _ = tx.send(Event::Dumped(result));
        });
    }
    fn start_format(&mut self) {
        if self.receipts.is_empty() { return; }
        let receipts = self.receipts.clone();
        self.confirm = false; self.busy = true; self.formatting = true; self.error = None;
        self.phase = "Preparing final verification".into(); self.done = 0; self.total = 0;
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone(); let tx = self.tx.clone(); let fs = self.filesystem.clone();
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(|| backup::format_verified(receipts, fs, cancel, &tx))
                .unwrap_or_else(|_| Err("The format worker stopped unexpectedly. Check the card and format-result.txt.".into()));
            let _ = tx.send(Event::Formatted(result));
        });
    }
    fn events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Devices(result) => {
                    self.busy = false;
                    match result {
                        Ok(devices) => {
                            self.devices = devices;
                            self.notice = if self.devices.is_empty() { "No eligible card found. Insert a card and refresh. See README for supported readers.".into() }
                                else { "Choose the card carefully. USB drives may also appear in this list.".into() };
                        }
                        Err(e) => { self.devices.clear(); self.error = Some(e); }
                    }
                }
                Event::Progress { phase, done, total } => { self.phase = phase; self.done = done; self.total = total; }
                Event::Dumped(result) => {
                    self.busy = false;
                    match result {
                        Ok(receipt) => {
                            self.notice = format!("Verified {} files. Backup: {}", receipt.files.len(), receipt.folder.display());
                            if receipt.source_folder.as_os_str().is_empty() { self.receipts.clear(); }
                            else { self.receipts.retain(|r| !r.source_folder.as_os_str().is_empty() && r.source_folder != receipt.source_folder); }
                            self.receipts.push(receipt.clone()); self.receipt = Some(receipt);
                        }
                        Err(e) => { self.error = Some(e); self.notice = "Dump did not finish. Keep the card; any partial dump is marked INCOMPLETE.txt.".into(); }
                    }
                }
                Event::Formatted(result) => {
                    self.busy = false; self.formatting = false;
                    match result {
                        Ok(()) => {
                            self.notice = "Format completed. Your verified dumps are saved. Refresh cards to use this card again.".into();
                            self.selected = None; self.devices.clear(); self.receipt = None; self.receipts.clear();
                        }
                        Err(e) => { self.error = Some(e); self.notice = "Format was blocked or failed. Your dumps remain saved. Read the error before retrying.".into(); }
                    }
                }
            }
        }
    }
}

fn capacity(bytes: u64) -> String { format!("{:.1} GB", bytes as f64 / 1_000_000_000.0) }

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.events();
        if self.busy {
            ctx.request_repaint_after(Duration::from_millis(100));
            if ctx.input(|i| i.viewport().close_requested()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.notice = if self.formatting { "Wait for the format operation to finish before closing.".into() }
                    else { self.cancel.store(true, Ordering::Relaxed); "Cancelling. Wait for the current operation to stop before closing.".into() };
            }
        }
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(12.0);
            ui.heading(egui::RichText::new("CardDock").size(32.0));
            ui.label(egui::RichText::new("SD card dump & format").size(17.0).color(egui::Color32::LIGHT_BLUE));
            ui.separator();
            ui.add_enabled_ui(!self.busy && !self.confirm, |ui| {
                ui.horizontal(|ui| { ui.strong("1. Choose your card"); if ui.button("Refresh cards").clicked() { self.refresh(); } });
                let old = self.selected;
                let label = self.selected.and_then(|i| self.devices.get(i)).map(|d| format!("{}:  {}  ·  {}", d.letter, d.label, capacity(d.size))).unwrap_or_else(|| "Select a card…".into());
                egui::ComboBox::from_id_salt("card").width(560.0).selected_text(label).show_ui(ui, |ui| {
                    for (i, d) in self.devices.iter().enumerate() {
                        ui.selectable_value(&mut self.selected, Some(i), format!("{}:  {}  ·  {}  ·  {}  ·  Disk {} ({})", d.letter, d.label, capacity(d.size), d.filesystem, d.disk, d.bus));
                    }
                });
                if old != self.selected { self.receipt = None; self.receipts.clear(); self.error = None; }
                if let Some(d) = self.selected.and_then(|i| self.devices.get(i)) {
                    ui.small(format!("Disk {}  ·  Partition {}  ·  {}  ·  Serial: {}", d.disk, d.partition, d.bus, if d.serial.is_empty() { "unavailable" } else { &d.serial }));
                }
                ui.add_space(6.0);
                ui.strong("2. Choose what to dump");
                ui.horizontal(|ui| {
                    for kind in [DumpKind::Photos, DumpKind::Video, DumpKind::EntireCard] {
                        ui.selectable_value(&mut self.kind, kind, kind.label());
                    }
                });
                ui.label(match self.kind {
                    DumpKind::Photos => "Source: DCIM (including all subfolders)",
                    DumpKind::Video => "Source: PRIVATE\\M4ROOT\\CLIP (including all subfolders)",
                    DumpKind::EntireCard => "Source: all card files and folders, except Windows system folders",
                });
                ui.small("Folder-based selection keeps every file inside the chosen folder, including sidecar files.");
                ui.strong("3. Choose where to save the dump");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Browse folder…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().set_title("Save card dumps to this folder").pick_folder() { self.destination = Some(path); }
                    }
                    ui.label(self.destination.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "No folder selected".into()));
                });
                ui.small("Choose a folder on another local disk or a network share with enough free space.");
                let ready = self.selected.is_some() && self.destination.is_some();
                if ui.add_enabled(ready, egui::Button::new(format!("Dump & verify {}", self.kind.label())).fill(egui::Color32::from_rgb(30, 91, 128))).clicked() { self.start_dump(); }
            });
            ui.separator();
            if self.busy {
                ui.horizontal(|ui| { ui.spinner(); ui.label(&self.phase); });
                if self.total > 0 {
                    ui.add(egui::ProgressBar::new((self.done as f64 / self.total as f64).min(1.0) as f32).show_percentage());
                    ui.small(format!("{} / {}", capacity(self.done), capacity(self.total)));
                }
                if !self.formatting && ui.button("Cancel dump").clicked() { self.cancel.store(true, Ordering::Relaxed); }
            } else { ui.label(&self.notice); }
            if let Some(error) = &self.error {
                egui::ScrollArea::vertical().max_height(100.0).show(ui, |ui| { ui.colored_label(egui::Color32::LIGHT_RED, error); });
            }
            ui.add_space(8.0);
            ui.strong("4. Format after verified dumps");
            ui.small(format!("{} verified dump(s) tracked for this card in this session. Refreshing cards clears this list.", self.receipts.len()));
            ui.small("Formatting requires every card file and folder to be covered. Dump Photos and Video, or use Entire card if anything remains.");
            ui.add_enabled_ui(!self.busy && self.receipt.is_some() && !self.confirm, |ui| {
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("filesystem").selected_text(&self.filesystem).show_ui(ui, |ui| {
                        for fs in ["exFAT", "FAT32", "NTFS"] { ui.selectable_value(&mut self.filesystem, fs.into(), fs); }
                    });
                    if ui.button("Format card…").clicked() { self.typed.clear(); self.confirm = true; }
                });
            });
            ui.small("Quick format erases this volume's file index; it is not a secure wipe. Windows approval is required.");
            ui.small("exFAT suits large cards; check your camera's filesystem requirements. FAT32 is limited to 32 GB here.");
            });
        });
        if self.confirm {
            let info = self.receipt.as_ref().map(|r| (r.device.clone(), r.folder.clone()));
            if let Some((d, folder)) = info {
                egui::Window::new("Confirm card erasure").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.colored_label(egui::Color32::LIGHT_RED, "This permanently removes files from the selected volume.");
                    ui.label(format!("{}:  {}  ·  {}  ·  Disk {}", d.letter, d.label, capacity(d.size), d.disk));
                    ui.label(format!("Format as {}. New label: SDCARD", self.filesystem));
                    ui.label(format!("Verified dump: {}", folder.display()));
                    ui.label(format!("All {} session dump(s) will be rechecked. Formatting erases the whole volume, including both media folders.", self.receipts.len()));
                    ui.label("Close programs using the card. Do not change its contents or unplug it during this operation.");
                    let token = format!("ERASE {}:", d.letter);
                    ui.label(format!("Type {token} to confirm:"));
                    ui.text_edit_singleline(&mut self.typed);
                    let supported = self.filesystem != "FAT32" || d.size <= 32_000_000_000;
                    if !supported { ui.colored_label(egui::Color32::YELLOW, "Choose exFAT: Windows cannot format this volume as FAT32 here."); }
                    ui.horizontal(|ui| {
                        if ui.button("Keep card").clicked() { self.confirm = false; }
                        if ui.add_enabled(supported && self.typed == token, egui::Button::new("Verify again & erase").fill(egui::Color32::from_rgb(130, 35, 35))).clicked() { self.start_format(); }
                    });
                });
            } else { self.confirm = false; }
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([820.0, 850.0]).with_min_inner_size([680.0, 660.0]),
        ..Default::default()
    };
    eframe::run_native("CardDock — SD card dump & format", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
