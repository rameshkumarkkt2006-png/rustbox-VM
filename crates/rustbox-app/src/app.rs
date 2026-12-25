use crate::android_bridge;
use eframe::egui;
use rustbox_core::catalog::{
    builtin_catalog, fetch_latest_alpine_url, fetch_latest_debian_live_url,
    fetch_latest_ubuntu_url, CatalogEntry,
};
use rustbox_core::disk::create_virtual_disk;
use rustbox_core::downloader::{download_file_resumable, filename_from_url, DownloadProgress};
use rustbox_core::engine::{install_android_qemu_engine, launch_vm, EnginePaths, RunningVm};
use rustbox_core::iso_detect::detect_iso_metadata;
use rustbox_core::vm::{sanitize_id, Arch, DriverMode, GuestOs, TpmMode, VmConfig, VmStore};
use rustbox_core::vnc::{keysym, VncClient};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct GlobalVmRegistry {
    running: HashMap<String, RunningVm>,
    vm_logs: HashMap<String, Arc<Mutex<Vec<String>>>>,
    vnc_clients: HashMap<String, Arc<VncClient>>,
}

static GLOBAL_VMS: OnceLock<Mutex<GlobalVmRegistry>> = OnceLock::new();

fn global_vms() -> &'static Mutex<GlobalVmRegistry> {
    GLOBAL_VMS.get_or_init(|| Mutex::new(GlobalVmRegistry::default()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Summary,
    IsoStore,
    Display,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VKeyTab {
    Qwerty,
    Shortcuts,
}

#[derive(Clone)]
struct BackgroundJob {
    title: String,
    status: Arc<Mutex<String>>,
    progress: DownloadProgress,
    done_message: Arc<Mutex<Option<Result<CompletedJob, String>>>>,
}

#[derive(Clone)]
enum CompletedJob {
    EngineInstalled(EnginePaths),
    IsoReadyForVm {
        iso_path: PathBuf,
        name: String,
        arch: Arch,
        guest_os: GuestOs,
        ram_mb: u32,
        disk_gb: u32,
        driver_mode: DriverMode,
        tpm_mode: TpmMode,
        attach_to_selected_only: bool,
    },
}

pub struct RustBoxApp {
    data_dir: PathBuf,
    store_path: PathBuf,
    store: VmStore,
    engine: EnginePaths,
    catalog: Vec<CatalogEntry>,
    active_tab: Tab,

    running: HashMap<String, RunningVm>,
    vm_logs: HashMap<String, Arc<Mutex<Vec<String>>>>,
    vnc_clients: HashMap<String, Arc<VncClient>>,
    vnc_texture: Option<egui::TextureHandle>,
    last_fb_gen: u64,
    last_fb_dims: (usize, usize),
    vnc_mouse_buttons: u8,
    last_vnc_pos: (u16, u16),
    fullscreen_display: bool,
    fs_menu_open: bool,
    trackpad_mode: bool,
    trackpad_drag_hold: bool,
    touch_right_click: bool,
    show_touch_keys: bool,
    vkey_tab: VKeyTab,
    mod_ctrl: bool,
    mod_alt: bool,
    mod_shift: bool,
    mod_win: bool,
    phys_mods: egui::Modifiers,
    android_mods_mask: i32,
    pressed_key_syms: HashSet<u32>,
    last_two_finger_y: Option<f32>,
    type_buffer: String,

    job: Option<BackgroundJob>,
    toast: Option<String>,

    // New VM dialog state
    show_new_vm: bool,
    new_name: String,
    new_arch: Arch,
    new_os: GuestOs,
    new_ram_mb: u32,
    new_cpus: u8,
    new_disk_gb: u32,

    // External ISO / URL 1-click setup state
    external_url: String,
    external_local_path: String,
    local_isos: Vec<(PathBuf, u64)>,
    local_isos_scanned: bool,
    win_url_inputs: HashMap<String, String>,
    show_logs: bool,
}

impl RustBoxApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut style = (*cc.egui_ctx.style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.window_rounding = egui::Rounding::same(8.0);
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::proportional(15.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::proportional(15.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::proportional(19.0),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::monospace(13.5),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::proportional(13.0),
        );
        style.spacing.interact_size = egui::vec2(36.0, 38.0);
        style.spacing.button_padding = egui::vec2(10.0, 8.0);
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.scroll.bar_width = 14.0;
        style.spacing.slider_width = 160.0;
        cc.egui_ctx.set_style(style);

        let data_dir = android_bridge::get_app_data_dir();
        let mut init_toast = None;
        if let Err(e) = std::fs::create_dir_all(data_dir.join("isos")) {
            init_toast = Some(format!("Storage init warning (isos): {e}"));
        }
        if let Err(e) = std::fs::create_dir_all(data_dir.join("vms")) {
            init_toast = Some(format!("Storage init warning (vms): {e}"));
        }

        let store_path = data_dir.join("vms.json");
        let mut store = VmStore::load(&store_path);
        if store.selected_id.is_none() {
            store.selected_id = store.vms.first().map(|v| v.id.clone());
        }

        let engine = EnginePaths::detect(&data_dir);
        let (running, vm_logs, vnc_clients) = if let Ok(mut reg) = global_vms().lock() {
            (
                std::mem::take(&mut reg.running),
                std::mem::take(&mut reg.vm_logs),
                std::mem::take(&mut reg.vnc_clients),
            )
        } else {
            (HashMap::new(), HashMap::new(), HashMap::new())
        };

        Self {
            data_dir,
            store_path,
            store,
            engine,
            catalog: builtin_catalog(),
            active_tab: Tab::Summary,
            running,
            vm_logs,
            vnc_clients,
            vnc_texture: None,
            last_fb_gen: 0,
            last_fb_dims: (0, 0),
            vnc_mouse_buttons: 0,
            last_vnc_pos: (320, 240),
            fullscreen_display: false,
            fs_menu_open: false,
            trackpad_mode: false,
            trackpad_drag_hold: false,
            touch_right_click: false,
            show_touch_keys: false,
            vkey_tab: VKeyTab::Qwerty,
            mod_ctrl: false,
            mod_alt: false,
            mod_shift: false,
            mod_win: false,
            phys_mods: egui::Modifiers::NONE,
            android_mods_mask: 0,
            pressed_key_syms: HashSet::new(),
            last_two_finger_y: None,
            type_buffer: String::new(),
            job: None,
            toast: init_toast,
            show_new_vm: false,
            new_name: "Alpine ARM64".into(),
            new_arch: Arch::Aarch64,
            new_os: GuestOs::Linux,
            new_ram_mb: 512,
            new_cpus: 2,
            new_disk_gb: 16,
            external_url: String::new(),
            external_local_path: String::new(),
            local_isos: Vec::new(),
            local_isos_scanned: false,
            win_url_inputs: HashMap::new(),
            show_logs: true,
        }
    }

    fn save_store(&self) {
        let _ = self.store.save(&self.store_path);
    }

    fn selected_vm(&self) -> Option<&VmConfig> {
        let id = self.store.selected_id.as_deref()?;
        self.store.vms.iter().find(|v| v.id == id)
    }

    fn selected_vm_mut(&mut self) -> Option<&mut VmConfig> {
        let id = self.store.selected_id.clone()?;
        self.store.vms.iter_mut().find(|v| v.id == id)
    }

    fn is_vm_running(&mut self, id: &str) -> bool {
        if let Some(vm) = self.running.get_mut(id) {
            if vm.is_running() {
                return true;
            }
            let mut last_err = None;
            if let Ok(lines) = vm.logs.lock() {
                for line in lines.iter() {
                    log::error!("[VM:{id}] {line}");
                    if line.contains("[stderr]") || line.contains("[exit]") || line.contains("[err]") {
                        last_err = Some(line.clone());
                    }
                }
            }
            if let Some(err) = last_err {
                self.toast = Some(format!("VM stopped: {err}"));
            }
            self.running.remove(id);
            if let Some(c) = self.vnc_clients.remove(id) {
                c.disconnect();
            }
        }
        false
    }

    fn create_vm_entry(
        &mut self,
        name: String,
        arch: Arch,
        guest_os: GuestOs,
        ram_mb: u32,
        cpus: u8,
        disk_gb: u32,
        driver_mode: DriverMode,
        tpm_mode: TpmMode,
        iso_path: Option<PathBuf>,
    ) {
        let base_id = sanitize_id(&name);
        let mut id = base_id.clone();
        let mut n = 2;
        while self.store.vms.iter().any(|v| v.id == id) {
            id = format!("{base_id}-{n}");
            n += 1;
        }
        let mut cfg = VmConfig::new_default(id.clone(), name, arch, guest_os, &self.data_dir.join("vms"));
        cfg.ram_mb = ram_mb;
        cfg.cpus = cpus;
        cfg.disk_size_gb = disk_gb;
        cfg.driver_mode = driver_mode;
        cfg.tpm_mode = tpm_mode;
        cfg.iso_path = iso_path;
        cfg.vnc_port = self.store.next_vnc_port();

        if let Err(e) = create_virtual_disk(&cfg.disk_path, cfg.disk_size_gb, cfg.disk_format) {
            self.toast = Some(format!("Disk create error: {e}"));
            return;
        }
        self.store.vms.push(cfg);
        self.store.selected_id = Some(id);
        self.save_store();
        self.toast = Some("VM created & configured!".into());
    }

    fn start_selected_vm(&mut self) {
        let Some(cfg) = self.selected_vm().cloned() else {
            return;
        };
        if self.is_vm_running(&cfg.id) {
            self.active_tab = Tab::Display;
            return;
        }
        let logs = self
            .vm_logs
            .entry(cfg.id.clone())
            .or_insert_with(|| Arc::new(Mutex::new(Vec::new())))
            .clone();
        if let Ok(mut g) = logs.lock() {
            g.clear();
            g.push(format!("Starting VM '{}' ({})...", cfg.name, cfg.arch.label()));
        }
        self.engine = EnginePaths::detect(&self.data_dir);
        match launch_vm(&cfg, &self.data_dir, &self.engine, logs) {
            Ok(vm) => {
                let vnc = VncClient::connect(cfg.vnc_port);
                self.vnc_clients.insert(cfg.id.clone(), vnc);
                self.running.insert(cfg.id.clone(), vm);
                self.active_tab = Tab::Display;
                self.toast = Some(format!("Started '{}'", cfg.name));
            }
            Err(e) => {
                log::error!("launch_vm failed: {e}");
                self.active_tab = Tab::Display;
                self.toast = Some(e);
            }
        }
    }

    fn stop_selected_vm(&mut self) {
        let Some(id) = self.store.selected_id.clone() else {
            return;
        };
        if let Some(mut vm) = self.running.remove(&id) {
            vm.stop();
        }
        if let Some(vnc) = self.vnc_clients.remove(&id) {
            vnc.disconnect();
        }
        self.fullscreen_display = false;
        self.trackpad_drag_hold = false;
        self.vnc_mouse_buttons = 0;
        self.mod_ctrl = false;
        self.mod_alt = false;
        self.mod_shift = false;
        self.mod_win = false;
        self.phys_mods = egui::Modifiers::NONE;
        self.android_mods_mask = 0;
        self.pressed_key_syms.clear();
        self.last_two_finger_y = None;
        android_bridge::set_vm_key_capture_active(false);
        android_bridge::set_vm_canvas_bounds(None);
        self.toast = Some("VM powered off.".into());
    }

    fn start_engine_install(&mut self) {
        if self.job.is_some() {
            return;
        }
        let progress = DownloadProgress::default();
        let status = Arc::new(Mutex::new("Preparing engine installer...".to_string()));
        let done_message = Arc::new(Mutex::new(None));

        let data_dir = self.data_dir.clone();
        let prog_clone = progress.clone();
        let status_clone = status.clone();
        let done_clone = done_message.clone();

        std::thread::spawn(move || {
            let res = install_android_qemu_engine(&data_dir, &prog_clone, |msg| {
                if let Ok(mut guard) = status_clone.lock() {
                    *guard = msg;
                }
            })
            .map(CompletedJob::EngineInstalled);
            if let Ok(mut guard) = done_clone.lock() {
                *guard = Some(res);
            }
        });

        self.job = Some(BackgroundJob {
            title: "Installing QEMU + UEFI + swtpm Engine".into(),
            status,
            progress,
            done_message,
        });
    }

    fn start_catalog_download(&mut self, entry: CatalogEntry) {
        if self.job.is_some() {
            return;
        }
        let progress = DownloadProgress::default();
        let status = Arc::new(Mutex::new(format!("Connecting to download {}...", entry.filename)));
        let done_message = Arc::new(Mutex::new(None));

        let isos_dir = self.data_dir.join("isos");
        let prog_clone = progress.clone();
        let status_clone = status.clone();
        let done_clone = done_message.clone();

        let job_title = format!("1-Click Setup: {}", entry.name);
        let entry_name = entry.name.clone();
        std::thread::spawn(move || {
            let mut url = entry.url.clone();
            let mut filename = entry.filename.clone();

            // Refresh dynamic release URLs when applicable
            if entry.id.starts_with("alpine-virt-") {
                if let Ok((f, u)) = fetch_latest_alpine_url(entry.arch, "alpine-virt") {
                    filename = f;
                    url = u;
                }
            } else if entry.id.starts_with("alpine-std-") {
                if let Ok((f, u)) = fetch_latest_alpine_url(entry.arch, "alpine-standard") {
                    filename = f;
                    url = u;
                }
            } else if entry.id == "ubuntu-24-desktop-arm64" {
                if let Ok((f, u)) = fetch_latest_ubuntu_url(Arch::Aarch64, true) {
                    filename = f;
                    url = u;
                }
            } else if entry.id == "ubuntu-24-desktop-x64" {
                if let Ok((f, u)) = fetch_latest_ubuntu_url(Arch::X86_64, true) {
                    filename = f;
                    url = u;
                }
            } else if entry.id == "ubuntu-24-server-arm64" {
                if let Ok((f, u)) = fetch_latest_ubuntu_url(Arch::Aarch64, false) {
                    filename = f;
                    url = u;
                }
            } else if entry.id == "debian-live-lxqt-x64" {
                if let Ok((f, u)) = fetch_latest_debian_live_url("lxqt") {
                    filename = f;
                    url = u;
                }
            } else if entry.id == "debian-live-gnome-x64" {
                if let Ok((f, u)) = fetch_latest_debian_live_url("gnome") {
                    filename = f;
                    url = u;
                }
            }

            let dest = isos_dir.join(&filename);
            if !dest.exists() {
                if let Ok(mut guard) = status_clone.lock() {
                    *guard = format!("Downloading {filename}...");
                }
                if let Err(e) = download_file_resumable(&url, &dest, &prog_clone) {
                    if let Ok(mut guard) = done_clone.lock() {
                        *guard = Some(Err(e));
                    }
                    return;
                }
            }

            let attach_only = entry.id == "virtio-win-drivers";
            if let Ok(mut guard) = done_clone.lock() {
                *guard = Some(Ok(CompletedJob::IsoReadyForVm {
                    iso_path: dest,
                    name: entry_name,
                    arch: entry.arch,
                    guest_os: entry.guest_os,
                    ram_mb: entry.recommended_ram_mb,
                    disk_gb: entry.recommended_disk_gb,
                    driver_mode: entry.driver_mode,
                    tpm_mode: entry.tpm_mode,
                    attach_to_selected_only: attach_only,
                }));
            }
        });

        self.job = Some(BackgroundJob {
            title: job_title,
            status,
            progress,
            done_message,
        });
    }

    fn start_external_url_download(&mut self, url: String, forced_preset: Option<(Arch, GuestOs)>) {
        let trimmed = url.trim().to_string();
        if trimmed.is_empty() || self.job.is_some() {
            return;
        }
        let progress = DownloadProgress::default();
        let status = Arc::new(Mutex::new("Starting ISO download...".to_string()));
        let done_message = Arc::new(Mutex::new(None));
        let isos_dir = self.data_dir.join("isos");
        let prog_clone = progress.clone();
        let status_clone = status.clone();
        let done_clone = done_message.clone();

        std::thread::spawn(move || {
            let filename = filename_from_url(&trimmed);
            let dest = isos_dir.join(&filename);
            if !dest.exists() {
                if let Ok(mut guard) = status_clone.lock() {
                    *guard = format!("Downloading {filename}...");
                }
                if let Err(e) = download_file_resumable(&trimmed, &dest, &prog_clone) {
                    if let Ok(mut guard) = done_clone.lock() {
                        *guard = Some(Err(e));
                    }
                    return;
                }
            }
            if let Ok(mut guard) = status_clone.lock() {
                *guard = "Detecting ISO architecture & OS...".into();
            }
            let detected = detect_iso_metadata(&dest);
            let (arch, guest_os) = forced_preset.unwrap_or((detected.arch, detected.guest_os));
            let (ram_mb, disk_gb, driver_mode, tpm_mode) = match guest_os {
                GuestOs::Windows => (1536, 40, DriverMode::CompatNoDriver, TpmMode::BypassUnattendIso),
                GuestOs::Linux => (1536, 24, DriverMode::VirtioAccelerated, TpmMode::Disabled),
            };
            if let Ok(mut guard) = done_clone.lock() {
                *guard = Some(Ok(CompletedJob::IsoReadyForVm {
                    iso_path: dest,
                    name: detected.suggested_name,
                    arch,
                    guest_os,
                    ram_mb,
                    disk_gb,
                    driver_mode,
                    tpm_mode,
                    attach_to_selected_only: false,
                }));
            }
        });

        self.job = Some(BackgroundJob {
            title: "Downloading External ISO".into(),
            status,
            progress,
            done_message,
        });
    }

    fn setup_vm_from_local_iso(&mut self, path: &Path, forced_preset: Option<(Arch, GuestOs)>) {
        if !path.exists() {
            self.toast = Some(format!("ISO not found: {}", path.display()));
            return;
        }
        let detected = detect_iso_metadata(path);
        let (arch, guest_os) = forced_preset.unwrap_or((detected.arch, detected.guest_os));
        let (ram_mb, cpus, disk_gb, driver_mode, tpm_mode) = match guest_os {
            GuestOs::Windows => (1536, 2, 40, DriverMode::CompatNoDriver, TpmMode::BypassUnattendIso),
            GuestOs::Linux => (1536, 2, 24, DriverMode::VirtioAccelerated, TpmMode::Disabled),
        };
        self.create_vm_entry(
            detected.suggested_name,
            arch,
            guest_os,
            ram_mb,
            cpus,
            disk_gb,
            driver_mode,
            tpm_mode,
            Some(path.to_path_buf()),
        );
        self.active_tab = Tab::Summary;
    }

    fn scan_local_isos(&mut self) {
        self.local_isos_scanned = true;
        self.local_isos.clear();
        let mut dirs = vec![
            self.data_dir.join("isos"),
            PathBuf::from("/sdcard/Download"),
            PathBuf::from("/storage/emulated/0/Download"),
            PathBuf::from("/storage/emulated/0/Documents"),
        ];
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            dirs.push(PathBuf::from(home).join("Downloads"));
        }
        let mut seen = HashSet::new();
        for dir in dirs {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                let path = entry.path();
                if !path.is_file() {
                    continue;
                }
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "iso" | "img") {
                    continue;
                }
                let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if seen.insert(canon) {
                    let size_mb = entry.metadata().map(|m| m.len() / (1024 * 1024)).unwrap_or(0);
                    self.local_isos.push((path, size_mb));
                }
            }
        }
        self.local_isos.sort_by(|a, b| a.0.file_name().cmp(&b.0.file_name()));
    }

    fn poll_async_events(&mut self) {
        let (copied, total, copy_err) = android_bridge::get_iso_copy_status();
        if !copy_err.is_empty() {
            self.toast = Some(copy_err);
        } else if copied > 0 {
            if total > 0 {
                self.toast = Some(format!(
                    "Importing ISO: {} MB / {} MB...",
                    copied / (1024 * 1024),
                    total / (1024 * 1024)
                ));
            } else {
                self.toast = Some(format!("Importing ISO: {} MB...", copied / (1024 * 1024)));
            }
        }

        if let Some(picked) = android_bridge::poll_picked_iso() {
            self.external_local_path = picked.display().to_string();
            self.setup_vm_from_local_iso(&picked, None);
            self.scan_local_isos();
        }

        let taken = self
            .job
            .as_ref()
            .and_then(|job| job.done_message.lock().ok()?.take());
        if let Some(res) = taken {
            self.job = None;
            match res {
                Ok(CompletedJob::EngineInstalled(paths)) => {
                    self.engine = paths;
                    self.toast = Some("QEMU + UEFI + swtpm engine installed!".into());
                }
                Ok(CompletedJob::IsoReadyForVm {
                    iso_path,
                    name,
                    arch,
                    guest_os,
                    ram_mb,
                    disk_gb,
                    driver_mode,
                    tpm_mode,
                    attach_to_selected_only,
                }) => {
                    if attach_to_selected_only {
                        if let Some(vm) = self.selected_vm_mut() {
                            vm.driver_iso_path = Some(iso_path);
                            self.save_store();
                            self.toast = Some("Attached VirtIO drivers ISO to selected VM!".into());
                        } else {
                            self.toast = Some("Downloaded VirtIO drivers ISO.".into());
                        }
                    } else {
                        // 2 vCPUs stays on big cores on mobile big.LITTLE SoCs under TCG
                        let cpus = 2;
                        self.create_vm_entry(
                            name,
                            arch,
                            guest_os,
                            ram_mb,
                            cpus,
                            disk_gb,
                            driver_mode,
                            tpm_mode,
                            Some(iso_path),
                        );
                        self.active_tab = Tab::Summary;
                    }
                }
                Err(e) => {
                    self.toast = Some(format!("Error: {e}"));
                }
            }
        }
    }
}

impl Drop for RustBoxApp {
    fn drop(&mut self) {
        if let Ok(mut reg) = global_vms().lock() {
            reg.running = std::mem::take(&mut self.running);
            reg.vm_logs = std::mem::take(&mut self.vm_logs);
            reg.vnc_clients = std::mem::take(&mut self.vnc_clients);
        }
    }
}

impl eframe::App for RustBoxApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_async_events();
        android_bridge::set_vm_canvas_bounds(None);

        let fg = android_bridge::is_app_in_foreground();
        for vnc in self.vnc_clients.values() {
            vnc.set_paused(!fg);
        }

        // Repaint smoothly while VM or download job is active
        let selected_running = self
            .store
            .selected_id
            .clone()
            .is_some_and(|id| self.is_vm_running(&id));
        if self.job.is_some() || selected_running {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        let vm_display_active = (self.fullscreen_display || self.active_tab == Tab::Display)
            && selected_running
            && !self.show_new_vm;
        android_bridge::set_vm_key_capture_active(vm_display_active && !ctx.wants_keyboard_input());

        let (top_inset, bottom_inset) = android_bridge::get_safe_insets_dp();

        // Dedicated Fullscreen VM Display Mode (touch, mouse & keyboard have 100% of the screen)
        if self.fullscreen_display {
            self.render_fullscreen_display(ctx, top_inset, bottom_inset);
            return;
        }

        // Top VirtualBox-style Toolbar (with safe-area padding below status bar & camera cutout)
        egui::TopBottomPanel::top("toolbar").show(ctx, |ui| {
            ui.add_space(top_inset + 4.0);
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.horizontal_wrapped(|ui| {
                ui.heading("RustBox VM");
                if ui
                    .add(egui::Button::new("+ New VM").min_size(egui::vec2(0.0, 38.0)))
                    .clicked()
                {
                    self.show_new_vm = true;
                }
                if ui
                    .add(egui::Button::new("1-Click ISO").min_size(egui::vec2(0.0, 38.0)))
                    .clicked()
                {
                    self.active_tab = Tab::IsoStore;
                }
                if selected_running {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Power Off").color(egui::Color32::LIGHT_RED),
                            )
                            .min_size(egui::vec2(0.0, 38.0)),
                        )
                        .clicked()
                    {
                        self.stop_selected_vm();
                    }
                    if ui
                        .add(egui::Button::new("Fullscreen").min_size(egui::vec2(0.0, 38.0)))
                        .clicked()
                    {
                        self.active_tab = Tab::Display;
                        self.fullscreen_display = true;
                    }
                } else if ui
                    .add_enabled(
                        self.selected_vm().is_some(),
                        egui::Button::new(
                            egui::RichText::new("Start VM").color(egui::Color32::LIGHT_GREEN),
                        )
                        .min_size(egui::vec2(0.0, 38.0)),
                    )
                    .clicked()
                {
                    self.start_selected_vm();
                }

                let engine_ok =
                    self.engine.has_arch(Arch::Aarch64) || self.engine.has_arch(Arch::X86_64);
                let engine_label = if engine_ok {
                    "Engine: Ready"
                } else {
                    "Setup Engine"
                };
                if ui
                    .add_enabled(
                        self.job.is_none(),
                        egui::Button::new(engine_label).min_size(egui::vec2(0.0, 38.0)),
                    )
                    .clicked()
                {
                    self.start_engine_install();
                }
            });

            if let Some(msg) = self.toast.clone() {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(egui::Color32::GOLD, &msg);
                    if ui.small_button("Dismiss").clicked() {
                        self.toast = None;
                    }
                });
            }

            if let Some(job) = &self.job {
                let done = job.progress.bytes_done.load(Ordering::Relaxed);
                let total = job.progress.bytes_total.load(Ordering::Relaxed);
                let speed = job.progress.speed_bps.load(Ordering::Relaxed);
                let frac = if total > 0 {
                    (done as f32 / total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.group(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(&job.title);
                        let status_text = job
                            .status
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_else(|_| "Working...".into());
                        ui.label(status_text);
                        if ui.button("Cancel").clicked() {
                            job.progress.cancel.store(true, Ordering::Relaxed);
                        }
                    });
                    let txt = format!(
                        "{:.1} MB / {:.1} MB ({:.1} MB/s)",
                        done as f64 / 1_048_576.0,
                        total as f64 / 1_048_576.0,
                        speed as f64 / 1_048_576.0
                    );
                    ui.add(egui::ProgressBar::new(frac).text(txt));
                });
            }
            ui.add_space(2.0);
        });

        if bottom_inset > 0.0 {
            egui::TopBottomPanel::bottom("nav_safe_area")
                .frame(egui::Frame::none())
                .show_separator_line(false)
                .show(ctx, |ui| {
                    ui.add_space(bottom_inset);
                });
        }

        let narrow = ctx.screen_rect().width() < 700.0;

        // Left VM List Sidebar (stacked above tabs on narrow portrait phones)
        if !narrow {
            egui::SidePanel::left("vm_sidebar")
                .default_width(225.0)
                .max_width(290.0)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        self.render_vm_list(ui);
                    });
                });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.active_tab == Tab::Display {
                if narrow {
                    egui::CollapsingHeader::new("Machines")
                        .default_open(false)
                        .show(ui, |ui| {
                            self.render_vm_list(ui);
                        });
                    ui.separator();
                }

                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.active_tab, Tab::Summary, "Summary");
                    ui.selectable_value(&mut self.active_tab, Tab::IsoStore, "1-Click ISO");
                    ui.selectable_value(&mut self.active_tab, Tab::Display, "Display");
                    ui.selectable_value(&mut self.active_tab, Tab::Settings, "Settings");
                });
                ui.separator();

                self.render_display_tab(ui);
            } else {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if narrow {
                            egui::CollapsingHeader::new("Machines")
                                .default_open(self.store.vms.is_empty())
                                .show(ui, |ui| {
                                    self.render_vm_list(ui);
                                });
                            ui.separator();
                        }

                        ui.horizontal_wrapped(|ui| {
                            ui.selectable_value(&mut self.active_tab, Tab::Summary, "Summary");
                            ui.selectable_value(&mut self.active_tab, Tab::IsoStore, "1-Click ISO");
                            ui.selectable_value(&mut self.active_tab, Tab::Display, "Display");
                            ui.selectable_value(&mut self.active_tab, Tab::Settings, "Settings");
                        });
                        ui.separator();

                        match self.active_tab {
                            Tab::Summary => self.render_summary_tab(ui),
                            Tab::IsoStore => self.render_iso_store_tab(ui),
                            Tab::Display => {}
                            Tab::Settings => self.render_settings_tab(ui),
                        }
                    });
            }
        });

        if self.show_new_vm {
            self.render_new_vm_window(ctx);
        }
    }
}

impl RustBoxApp {
    fn render_vm_list(&mut self, ui: &mut egui::Ui) {
        ui.heading("Machines");
        ui.separator();
        if self.store.vms.is_empty() {
            ui.label("No VMs yet.");
            ui.label("Open '1-Click ISO' to download Ubuntu Desktop, Alpine, Debian, or Windows.");
            return;
        }
        let ids_names: Vec<(String, String, Arch, GuestOs, u32)> = self
            .store
            .vms
            .iter()
            .map(|v| (v.id.clone(), v.name.clone(), v.arch, v.guest_os, v.ram_mb))
            .collect();

        for (id, name, arch, os, ram_mb) in ids_names {
            let is_sel = self.store.selected_id.as_deref() == Some(id.as_str());
            let is_run = self.is_vm_running(&id);
            let dot = if is_run { "[RUN]" } else { "[OFF]" };
            let arch_s = match arch {
                Arch::Aarch64 => "ARM64",
                Arch::X86_64 => "x64",
            };
            let label = format!("{dot} {name}\n  {} | {arch_s} | {ram_mb} MB", os.label());
            if ui.selectable_label(is_sel, label).clicked() {
                self.store.selected_id = Some(id);
                self.save_store();
            }
        }
    }

    fn render_summary_tab(&mut self, ui: &mut egui::Ui) {
        let Some(cfg) = self.selected_vm().cloned() else {
            ui.heading("Welcome to RustBox VM");
            ui.label("VirtualBox-style ARM64 & x86_64 hypervisor controller written in Rust.");
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Browse 1-Click ISO Store").clicked() {
                    self.active_tab = Tab::IsoStore;
                }
                if ui.button("Create Blank VM").clicked() {
                    self.show_new_vm = true;
                }
            });
            return;
        };

        let running = self.is_vm_running(&cfg.id);
        ui.horizontal_wrapped(|ui| {
            ui.heading(&cfg.name);
            ui.label(if running { "(Running)" } else { "(Powered Off)" });
        });
        ui.add_space(6.0);

        ui.group(|ui| {
            ui.strong("System & Compatibility");
            ui.label(format!("Guest OS: {}", cfg.guest_os.label()));
            ui.label(format!("Architecture: {}", cfg.arch.label()));
            ui.label(format!(
                "Memory (Low-RAM Mode): {} MB | vCPUs: {}",
                cfg.ram_mb, cfg.cpus
            ));
            ui.label(format!("TPM Mode: {}", cfg.tpm_mode.label()));
            ui.label(format!("Driver Profile: {}", cfg.driver_mode.label()));
            ui.label(format!(
                "Engine Binary: {}",
                if self.engine.has_arch(cfg.arch) {
                    "Installed"
                } else {
                    "Missing - tap 'Setup Engine' in top bar"
                }
            ));
        });

        ui.add_space(6.0);
        ui.group(|ui| {
            ui.strong("Storage & Media");
            ui.label(format!(
                "Virtual Disk ({} GB): {}",
                cfg.disk_size_gb,
                cfg.disk_path.display()
            ));
            ui.label(format!(
                "Boot ISO: {}",
                cfg.iso_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "None (Booting from virtual disk)".into())
            ));
            if let Some(drv) = &cfg.driver_iso_path {
                ui.label(format!("Driver ISO: {}", drv.display()));
            }
        });

        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if running {
                if ui.button("Open Display").clicked() {
                    self.active_tab = Tab::Display;
                }
                if ui.button("Fullscreen VM").clicked() {
                    self.active_tab = Tab::Display;
                    self.fullscreen_display = true;
                }
                if ui.button("Power Off").clicked() {
                    self.stop_selected_vm();
                }
            } else if ui.button("Start VM").clicked() {
                self.start_selected_vm();
            }

            if ui.button("Pick Local ISO").clicked() {
                android_bridge::request_pick_iso();
            }
            if cfg.iso_path.is_some() && ui.button("Eject ISO").clicked() {
                if let Some(vm) = self.selected_vm_mut() {
                    vm.iso_path = None;
                    self.save_store();
                }
            }
            if !running && ui.button("Delete VM").clicked() {
                let id = cfg.id.clone();
                let _ = std::fs::remove_dir_all(self.data_dir.join("vms").join(&id));
                self.store.vms.retain(|v| v.id != id);
                self.store.selected_id = self.store.vms.first().map(|v| v.id.clone());
                self.save_store();
            }
            if cfg!(target_os = "android") && ui.button("Allow Background Run").clicked() {
                android_bridge::request_battery_unrestricted();
            }
        });
    }

    fn render_iso_store_tab(&mut self, ui: &mut egui::Ui) {
        if !self.local_isos_scanned {
            self.scan_local_isos();
        }

        ui.heading("External ISO (x86 or ARM) — 1-Click Auto Setup");
        ui.group(|ui| {
            ui.label("Paste any direct .iso URL (x86_64 or ARM64, Windows or Linux) or pick a local .iso file:");
            ui.label("ISO URL:");
            ui.add(
                egui::TextEdit::singleline(&mut self.external_url)
                    .desired_width(f32::INFINITY)
                    .hint_text("https://.../image.iso"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.job.is_none() && !self.external_url.trim().is_empty(),
                        egui::Button::new("1-Click Download & Setup VM"),
                    )
                    .clicked()
                {
                    let u = self.external_url.clone();
                    self.start_external_url_download(u, None);
                }
                if ui.button("Pick .ISO from Phone Storage").clicked() {
                    android_bridge::request_pick_iso();
                }
                if ui.button("Refresh Downloads").clicked() {
                    self.scan_local_isos();
                }
                if !android_bridge::has_storage_permission()
                    && ui
                        .button(
                            egui::RichText::new("Grant Storage Access")
                                .color(egui::Color32::GOLD),
                        )
                        .clicked()
                {
                    android_bridge::request_storage_permission();
                }
            });

            if !self.local_isos.is_empty() {
                ui.separator();
                ui.strong(format!("Local Downloaded ISOs ({})", self.local_isos.len()));
                let found = self.local_isos.clone();
                for (path, size_mb) in found {
                    let fname = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("image.iso");
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("{fname} ({size_mb} MB)"));
                        if ui.button("Setup VM").clicked() {
                            self.setup_vm_from_local_iso(&path, None);
                        }
                    });
                }
            } else if !android_bridge::has_storage_permission() {
                ui.small("Tip: Tap 'Grant Storage Access' to auto-list ISOs in /sdcard/Download.");
            }

            ui.label("Or Local File Path:");
            ui.add(
                egui::TextEdit::singleline(&mut self.external_local_path)
                    .desired_width(f32::INFINITY)
                    .hint_text("/sdcard/Download/os.iso"),
            );
            ui.horizontal_wrapped(|ui| {
                if ui.button("Setup Local Path").clicked() {
                    let p = PathBuf::from(self.external_local_path.trim());
                    self.setup_vm_from_local_iso(&p, None);
                }
            });
        });

        ui.add_space(8.0);
        ui.heading("Built-in GUI Desktop, Linux & Windows Store");
        let catalog = self.catalog.clone();
        for entry in catalog {
            ui.group(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(&entry.name);
                    ui.label(format!(
                        "[{} | ~{} MB]",
                        entry.arch.label(),
                        entry.approx_size_mb
                    ));
                });
                ui.label(&entry.subtitle);
                ui.small(&entry.notes);

                if entry.direct_download {
                    let btn_text = if entry.id == "virtio-win-drivers" {
                        "Download & Attach VirtIO Drivers ISO"
                    } else {
                        "1-Click Download & Setup VM"
                    };
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(self.job.is_none(), egui::Button::new(btn_text))
                            .clicked()
                        {
                            self.start_catalog_download(entry);
                        }
                    });
                } else {
                    let url_buf = self.win_url_inputs.entry(entry.id.clone()).or_default();
                    ui.label("Direct Windows ISO URL:");
                    ui.add(
                        egui::TextEdit::singleline(url_buf)
                            .desired_width(f32::INFINITY)
                            .hint_text("Paste direct .iso link from Microsoft/UUP"),
                    );
                    let entered_url = url_buf.clone();
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Open Official Windows Page").clicked() {
                            android_bridge::open_url(&entry.url);
                        }
                        if ui
                            .add_enabled(
                                self.job.is_none() && !entered_url.trim().is_empty(),
                                egui::Button::new("Download & Auto-Bypass TPM"),
                            )
                            .clicked()
                        {
                            self.start_external_url_download(
                                entered_url,
                                Some((entry.arch, entry.guest_os)),
                            );
                        }
                        if ui.button("Pick Downloaded Windows .ISO").clicked() {
                            android_bridge::request_pick_iso();
                        }
                    });
                }
            });
            ui.add_space(4.0);
        }
    }

    fn render_fullscreen_display(
        &mut self,
        ctx: &egui::Context,
        top_inset: f32,
        bottom_inset: f32,
    ) {
        let Some(vm_id) = self.store.selected_id.clone() else {
            self.fullscreen_display = false;
            return;
        };

        // 100% Fullscreen VM Canvas (no docked panels squeezing the screen)
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(egui::Color32::BLACK))
            .show(ctx, |ui| {
                self.forward_keyboard_events(ctx, &vm_id);
                self.render_vnc_canvas(ui, &vm_id, true);
            });

        let screen = ctx.screen_rect();
        let pill_default_pos = egui::pos2(
            (screen.center().x - 165.0).max(8.0),
            (top_inset + 6.0).max(8.0),
        );

        // Draggable Floating Control Pill over the VM display
        let pill_resp = egui::Area::new(egui::Id::new("fs_floating_pill"))
            .order(egui::Order::Foreground)
            .movable(true)
            .default_pos(pill_default_pos)
            .constrain_to(screen)
            .show(ctx, |ui| {
                egui::Frame::none()
                    .fill(egui::Color32::from_rgba_unmultiplied(16, 18, 24, 215))
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgba_unmultiplied(90, 110, 140, 160),
                    ))
                    .rounding(egui::Rounding::same(18.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                        ui.spacing_mut().button_padding = egui::vec2(8.0, 5.0);
                        ui.spacing_mut().interact_size = egui::vec2(28.0, 30.0);
                        ui.horizontal(|ui| {
                            if ui
                                .selectable_label(self.fs_menu_open, "Menu")
                                .clicked()
                            {
                                self.fs_menu_open = !self.fs_menu_open;
                            }
                            if ui.button("Gboard").clicked() {
                                android_bridge::show_soft_keyboard();
                            }
                            if ui
                                .selectable_label(self.show_touch_keys, "V-Keys")
                                .clicked()
                            {
                                self.show_touch_keys = !self.show_touch_keys;
                            }
                            let mode_txt = if self.trackpad_mode { "Pad" } else { "Touch" };
                            if ui.button(mode_txt).clicked() {
                                self.trackpad_mode = !self.trackpad_mode;
                                self.trackpad_drag_hold = false;
                            }
                            if ui
                                .button(egui::RichText::new("Exit").color(egui::Color32::LIGHT_RED))
                                .clicked()
                            {
                                self.fullscreen_display = false;
                                self.fs_menu_open = false;
                                android_bridge::hide_soft_keyboard();
                            }
                        });
                    });
            })
            .response;

        if self.fs_menu_open {
            let menu_pos = egui::pos2(
                pill_resp.rect.min.x.clamp(8.0, (screen.max.x - 280.0).max(8.0)),
                (pill_resp.rect.max.y + 6.0).min((screen.max.y - bottom_inset - 120.0).max(40.0)),
            );
            egui::Area::new(egui::Id::new("fs_floating_menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(menu_pos)
                .constrain_to(screen)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgba_unmultiplied(20, 22, 30, 235))
                        .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(75, 90, 115)))
                        .rounding(egui::Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .show(ui, |ui| {
                            ui.set_max_width((screen.width() - 24.0).min(360.0));
                            self.render_display_controls(ui, &vm_id, true);
                        });
                });
        }

        if self.show_touch_keys {
            self.render_floating_virtual_keyboard(ctx, &vm_id, bottom_inset);
        }
    }

    fn render_display_controls(&mut self, ui: &mut egui::Ui, vm_id: &str, is_fullscreen: bool) {
        let is_running = self.running.contains_key(vm_id);
        ui.horizontal_wrapped(|ui| {
            if is_fullscreen {
                if ui.button("Exit Full").clicked() {
                    self.fullscreen_display = false;
                    self.fs_menu_open = false;
                    android_bridge::hide_soft_keyboard();
                }
            } else if ui.button("Fullscreen").clicked() {
                self.fullscreen_display = true;
            }

            let click_label = if self.touch_right_click {
                "Click: Right"
            } else {
                "Click: Left"
            };
            if ui.button(click_label).clicked() {
                self.touch_right_click = !self.touch_right_click;
            }

            let mode_label = if self.trackpad_mode {
                "Mouse: Trackpad"
            } else {
                "Mouse: Touch"
            };
            if ui.button(mode_label).clicked() {
                self.trackpad_mode = !self.trackpad_mode;
                self.trackpad_drag_hold = false;
            }

            if self.trackpad_mode {
                let drag_label = if self.trackpad_drag_hold {
                    "Drag: Hold"
                } else {
                    "Drag: Off"
                };
                if ui
                    .selectable_label(self.trackpad_drag_hold, drag_label)
                    .clicked()
                {
                    self.trackpad_drag_hold = !self.trackpad_drag_hold;
                    if let Some(vnc) = self.vnc_clients.get(vm_id) {
                        let mask = if self.trackpad_drag_hold { 1 } else { 0 };
                        vnc.send_pointer(self.last_vnc_pos.0, self.last_vnc_pos.1, mask);
                    }
                }
            }

            if ui.button("Gboard").clicked() {
                android_bridge::show_soft_keyboard();
            }

            let keys_label = if self.show_touch_keys {
                "Hide V-Keys"
            } else {
                "Virtual Keys"
            };
            if ui.button(keys_label).clicked() {
                self.show_touch_keys = !self.show_touch_keys;
            }

            if let Some(vnc) = self.vnc_clients.get(vm_id).cloned() {
                if ui.button("Paste").clicked() {
                    if let Some(clip) = android_bridge::get_clipboard_text() {
                        vnc.send_text(&clip);
                    } else {
                        vnc.send_combo(&[keysym::CONTROL_L], b'v' as u32);
                    }
                }
            }

            if !is_fullscreen {
                ui.checkbox(&mut self.show_logs, "Logs");
            } else if is_running
                && ui
                    .button(egui::RichText::new("Power Off").color(egui::Color32::LIGHT_RED))
                    .clicked()
            {
                self.stop_selected_vm();
            }
        });
    }

    fn release_sticky_modifiers(&mut self, vnc: &VncClient) {
        if self.mod_ctrl {
            self.mod_ctrl = false;
            if !self.phys_mods.ctrl && (self.android_mods_mask & 0x1000) == 0 {
                vnc.send_key(keysym::CONTROL_L, false);
            }
        }
        if self.mod_alt {
            self.mod_alt = false;
            if !self.phys_mods.alt && (self.android_mods_mask & 0x0002) == 0 {
                vnc.send_key(keysym::ALT_L, false);
            }
        }
        if self.mod_shift {
            self.mod_shift = false;
            if !self.phys_mods.shift && (self.android_mods_mask & 0x0001) == 0 {
                vnc.send_key(keysym::SHIFT_L, false);
            }
        }
        if self.mod_win {
            self.mod_win = false;
            if !self.phys_mods.mac_cmd && (self.android_mods_mask & 0x10000) == 0 {
                vnc.send_key(keysym::SUPER_L, false);
            }
        }
    }

    fn render_floating_virtual_keyboard(
        &mut self,
        ctx: &egui::Context,
        vm_id: &str,
        bottom_inset: f32,
    ) {
        let screen = ctx.screen_rect();
        let win_w = (screen.width() - 16.0).clamp(280.0, 560.0);
        let default_pos = egui::pos2(
            (screen.center().x - win_w * 0.5).max(8.0),
            (screen.max.y - bottom_inset - 255.0).max(48.0),
        );
        let mut open = self.show_touch_keys;
        egui::Window::new("Virtual Keyboard")
            .id(egui::Id::new("floating_vkey_window"))
            .open(&mut open)
            .collapsible(true)
            .resizable(false)
            .default_pos(default_pos)
            .default_width(win_w)
            .max_width(win_w)
            .frame(
                egui::Frame::window(&ctx.style())
                    .fill(egui::Color32::from_rgba_unmultiplied(18, 20, 28, 232))
                    .stroke(egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(75, 95, 130))),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                ui.spacing_mut().button_padding = egui::vec2(6.0, 5.0);
                ui.spacing_mut().interact_size = egui::vec2(26.0, 30.0);
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.vkey_tab, VKeyTab::Qwerty, "QWERTY");
                    ui.selectable_value(&mut self.vkey_tab, VKeyTab::Shortcuts, "Shortcuts & F-Keys");
                    if ui.button("Gboard").clicked() {
                        android_bridge::show_soft_keyboard();
                    }
                });
                ui.separator();
                self.render_touch_keyboard_bar(ui, vm_id);
            });
        if !open {
            self.show_touch_keys = false;
        }
    }

    fn render_touch_keyboard_bar(&mut self, ui: &mut egui::Ui, vm_id: &str) {
        let Some(vnc) = self.vnc_clients.get(vm_id).cloned() else {
            ui.label("Start the VM to use virtual keys.");
            return;
        };

        // Always keep Sticky Modifiers + Quick Arrows accessible at top
        ui.horizontal_wrapped(|ui| {
            let mut toggle_mod = |label: &str, active: &mut bool, sym: u32| {
                if ui.selectable_label(*active, label).clicked() {
                    *active = !*active;
                    vnc.send_key(sym, *active);
                }
            };
            toggle_mod("Ctrl", &mut self.mod_ctrl, keysym::CONTROL_L);
            toggle_mod("Alt", &mut self.mod_alt, keysym::ALT_L);
            toggle_mod("Shift", &mut self.mod_shift, keysym::SHIFT_L);
            toggle_mod("Win", &mut self.mod_win, keysym::SUPER_L);

            ui.separator();
            for (label, sym) in [
                ("Esc", keysym::ESCAPE),
                ("Tab", keysym::TAB),
                ("Del", keysym::DELETE),
                ("←", keysym::LEFT),
                ("↑", keysym::UP),
                ("↓", keysym::DOWN),
                ("→", keysym::RIGHT),
            ] {
                if ui.button(label).clicked() {
                    vnc.tap_key(sym);
                    self.release_sticky_modifiers(&vnc);
                }
            }
        });

        match self.vkey_tab {
            VKeyTab::Qwerty => {
                let shift_on = self.mod_shift || self.phys_mods.shift;
                let rows: &[&[(&str, &str, u32)]] = &[
                    &[
                        ("1", "!", b'1' as u32),
                        ("2", "@", b'2' as u32),
                        ("3", "#", b'3' as u32),
                        ("4", "$", b'4' as u32),
                        ("5", "%", b'5' as u32),
                        ("6", "^", b'6' as u32),
                        ("7", "&", b'7' as u32),
                        ("8", "*", b'8' as u32),
                        ("9", "(", b'9' as u32),
                        ("0", ")", b'0' as u32),
                        ("-", "_", b'-' as u32),
                        ("=", "+", b'=' as u32),
                    ],
                    &[
                        ("q", "Q", b'q' as u32),
                        ("w", "W", b'w' as u32),
                        ("e", "E", b'e' as u32),
                        ("r", "R", b'r' as u32),
                        ("t", "T", b't' as u32),
                        ("y", "Y", b'y' as u32),
                        ("u", "U", b'u' as u32),
                        ("i", "I", b'i' as u32),
                        ("o", "O", b'o' as u32),
                        ("p", "P", b'p' as u32),
                        ("[", "{", b'[' as u32),
                        ("]", "}", b']' as u32),
                    ],
                    &[
                        ("a", "A", b'a' as u32),
                        ("s", "S", b's' as u32),
                        ("d", "D", b'd' as u32),
                        ("f", "F", b'f' as u32),
                        ("g", "G", b'g' as u32),
                        ("h", "H", b'h' as u32),
                        ("j", "J", b'j' as u32),
                        ("k", "K", b'k' as u32),
                        ("l", "L", b'l' as u32),
                        (";", ":", b';' as u32),
                        ("'", "\"", b'\'' as u32),
                        ("\\", "|", b'\\' as u32),
                    ],
                    &[
                        ("z", "Z", b'z' as u32),
                        ("x", "X", b'x' as u32),
                        ("c", "C", b'c' as u32),
                        ("v", "V", b'v' as u32),
                        ("b", "B", b'b' as u32),
                        ("n", "N", b'n' as u32),
                        ("m", "M", b'm' as u32),
                        (",", "<", b',' as u32),
                        (".", ">", b'.' as u32),
                        ("/", "?", b'/' as u32),
                        ("`", "~", b'`' as u32),
                    ],
                ];
                for (row_idx, row) in rows.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        for &(lower, upper, base_sym) in *row {
                            let label = if shift_on { upper } else { lower };
                            let sym = if shift_on && !self.mod_ctrl && !self.mod_alt && !self.mod_win {
                                upper.chars().next().map(|c| c as u32).unwrap_or(base_sym)
                            } else {
                                base_sym
                            };
                            if ui.button(label).clicked() {
                                vnc.tap_key(sym);
                                self.release_sticky_modifiers(&vnc);
                            }
                        }
                        if row_idx == 0 && ui.button("Bksp").clicked() {
                            vnc.tap_key(keysym::BACKSPACE);
                            self.release_sticky_modifiers(&vnc);
                        }
                        if row_idx == 2 && ui.button("Enter").clicked() {
                            vnc.tap_key(keysym::RETURN);
                            self.release_sticky_modifiers(&vnc);
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(egui::Button::new("        Space        "))
                        .clicked()
                    {
                        vnc.tap_key(keysym::SPACE);
                        self.release_sticky_modifiers(&vnc);
                    }
                    if ui.button("Bksp").clicked() {
                        vnc.tap_key(keysym::BACKSPACE);
                        self.release_sticky_modifiers(&vnc);
                    }
                    if ui.button("Enter").clicked() {
                        vnc.tap_key(keysym::RETURN);
                        self.release_sticky_modifiers(&vnc);
                    }
                });
            }
            VKeyTab::Shortcuts => {
                egui::ScrollArea::vertical().max_height(190.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let (px, py) = self.last_vnc_pos;
                        if ui.button("2x Click").clicked() {
                            vnc.double_click_at(px, py, 1);
                        }
                        if ui.button("R-Click").clicked() {
                            vnc.click_at(px, py, 4);
                        }
                        if ui.button("M-Click").clicked() {
                            vnc.click_at(px, py, 2);
                        }
                        if ui.button("Wheel ↑").clicked() {
                            vnc.scroll_at(px, py, 8);
                        }
                        if ui.button("Wheel ↓").clicked() {
                            vnc.scroll_at(px, py, 16);
                        }
                        if ui.button("Paste Clip").clicked() {
                            if let Some(clip) = android_bridge::get_clipboard_text() {
                                vnc.send_text(&clip);
                            } else {
                                vnc.send_combo(&[keysym::CONTROL_L], b'v' as u32);
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        for (label, mods, key) in [
                            ("Ctrl+Alt+Del", &[keysym::CONTROL_L, keysym::ALT_L][..], keysym::DELETE),
                            ("Ctrl+Shift+Esc", &[keysym::CONTROL_L, keysym::SHIFT_L][..], keysym::ESCAPE),
                            ("Shift+F10", &[keysym::SHIFT_L][..], keysym::F10),
                            ("Alt+Tab", &[keysym::ALT_L][..], keysym::TAB),
                            ("Alt+F4", &[keysym::ALT_L][..], keysym::F4),
                            ("Ctrl+C", &[keysym::CONTROL_L][..], b'c' as u32),
                            ("Ctrl+V", &[keysym::CONTROL_L][..], b'v' as u32),
                            ("Ctrl+X", &[keysym::CONTROL_L][..], b'x' as u32),
                            ("Ctrl+A", &[keysym::CONTROL_L][..], b'a' as u32),
                            ("Ctrl+Z", &[keysym::CONTROL_L][..], b'z' as u32),
                            ("Ctrl+S", &[keysym::CONTROL_L][..], b's' as u32),
                            ("Ctrl+D", &[keysym::CONTROL_L][..], b'd' as u32),
                            ("Ctrl+L", &[keysym::CONTROL_L][..], b'l' as u32),
                            ("Win+R", &[keysym::SUPER_L][..], b'r' as u32),
                            ("Win+E", &[keysym::SUPER_L][..], b'e' as u32),
                            ("Win+D", &[keysym::SUPER_L][..], b'd' as u32),
                        ] {
                            if ui.button(label).clicked() {
                                vnc.send_combo(mods, key);
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        for (label, sym) in [
                            ("Ins", keysym::INSERT),
                            ("PrtSc", keysym::PRINT),
                            ("Menu", keysym::MENU),
                            ("Home", keysym::HOME),
                            ("End", keysym::END),
                            ("PgUp", keysym::PAGE_UP),
                            ("PgDn", keysym::PAGE_DOWN),
                            ("F1", keysym::F1),
                            ("F2", keysym::F2),
                            ("F3", keysym::F3),
                            ("F4", keysym::F4),
                            ("F5", keysym::F5),
                            ("F6", keysym::F6),
                            ("F7", keysym::F7),
                            ("F8", keysym::F8),
                            ("F9", keysym::F9),
                            ("F10", keysym::F10),
                            ("F11", keysym::F11),
                            ("F12", keysym::F12),
                        ] {
                            if ui.button(label).clicked() {
                                vnc.tap_key(sym);
                                self.release_sticky_modifiers(&vnc);
                            }
                        }
                    });

                    ui.horizontal_wrapped(|ui| {
                        let w = (ui.available_width() - 120.0).max(110.0);
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut self.type_buffer)
                                .desired_width(w)
                                .hint_text("Type text & tap Send"),
                        );
                        let enter_hit =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ui.button("Send Text").clicked() || enter_hit {
                            vnc.send_text(&self.type_buffer);
                            if enter_hit {
                                vnc.tap_key(keysym::RETURN);
                            }
                            self.type_buffer.clear();
                        }
                    });
                });
            }
        }
    }

    fn sync_egui_modifiers(&mut self, vnc: &VncClient, new_mods: egui::Modifiers) {
        if new_mods.ctrl != self.phys_mods.ctrl {
            if !self.mod_ctrl {
                vnc.send_key(keysym::CONTROL_L, new_mods.ctrl);
            }
            self.phys_mods.ctrl = new_mods.ctrl;
        }
        if new_mods.alt != self.phys_mods.alt {
            if !self.mod_alt {
                vnc.send_key(keysym::ALT_L, new_mods.alt);
            }
            self.phys_mods.alt = new_mods.alt;
        }
        if new_mods.shift != self.phys_mods.shift {
            if !self.mod_shift {
                vnc.send_key(keysym::SHIFT_L, new_mods.shift);
            }
            self.phys_mods.shift = new_mods.shift;
        }
        if new_mods.mac_cmd != self.phys_mods.mac_cmd {
            if !self.mod_win {
                vnc.send_key(keysym::SUPER_L, new_mods.mac_cmd);
            }
            self.phys_mods.mac_cmd = new_mods.mac_cmd;
        }
    }

    fn sync_android_meta(&mut self, vnc: &VncClient, meta_state: i32, key_code: i32) {
        // Skip syncing a modifier bit if this event itself IS that modifier key
        // (because that key's own down/up event sends the exact keysym).
        let is_ctrl_key = matches!(key_code, 113 | 114);
        let is_alt_key = matches!(key_code, 57 | 58);
        let is_shift_key = matches!(key_code, 59 | 60);
        let is_meta_key = matches!(key_code, 117 | 118);

        let checks = [
            (0x1000, is_ctrl_key, self.mod_ctrl, keysym::CONTROL_L),
            (0x0002, is_alt_key, self.mod_alt, keysym::ALT_L),
            (0x0001, is_shift_key, self.mod_shift, keysym::SHIFT_L),
            (0x10000, is_meta_key, self.mod_win, keysym::SUPER_L),
        ];
        for (bit, is_self_key, sticky, sym) in checks {
            let was = (self.android_mods_mask & bit) != 0;
            let now = (meta_state & bit) != 0;
            if was != now {
                if !is_self_key && !sticky {
                    vnc.send_key(sym, now);
                }
                if now {
                    self.android_mods_mask |= bit;
                } else {
                    self.android_mods_mask &= !bit;
                }
            }
        }
    }

    fn forward_keyboard_events(&mut self, ctx: &egui::Context, vm_id: &str) {
        let Some(vnc) = self.vnc_clients.get(vm_id).cloned() else {
            return;
        };

        // 1. Drain native Android IME / KeyEvent / Mouse events from MainActivity bridge
        let android_events = android_bridge::drain_android_inputs();
        for ev in android_events {
            match ev {
                android_bridge::AndroidInputEvent::Mouse {
                    x,
                    y,
                    button_mask,
                    vscroll,
                    hscroll,
                } => {
                    self.last_vnc_pos = (x, y);
                    self.vnc_mouse_buttons = button_mask;
                    vnc.send_pointer(x, y, button_mask);
                    if vscroll > 0.0 {
                        vnc.scroll_at(x, y, 8);
                    } else if vscroll < 0.0 {
                        vnc.scroll_at(x, y, 16);
                    }
                    if hscroll < 0.0 {
                        vnc.scroll_at(x, y, 32);
                    } else if hscroll > 0.0 {
                        vnc.scroll_at(x, y, 64);
                    }
                }
                android_bridge::AndroidInputEvent::Text(text) => {
                    if !ctx.wants_keyboard_input() {
                        if self.mod_ctrl || self.mod_alt || self.mod_win {
                            for ch in text.chars() {
                                let mapped = if !self.mod_shift && ch.is_ascii_uppercase() {
                                    ch.to_ascii_lowercase()
                                } else {
                                    ch
                                };
                                if let Some(sym) = rustbox_core::vnc::char_to_keysym(mapped) {
                                    vnc.tap_key(sym);
                                }
                            }
                            self.release_sticky_modifiers(&vnc);
                        } else {
                            let shift_held =
                                self.mod_shift || self.phys_mods.shift || (self.android_mods_mask & 1) != 0;
                            vnc.send_text_with_shift(&text, shift_held);
                            if self.mod_shift {
                                self.release_sticky_modifiers(&vnc);
                            }
                        }
                    }
                }
                android_bridge::AndroidInputEvent::Key {
                    key_code,
                    action,
                    meta_state,
                    unicode_char,
                } => {
                    if !ctx.wants_keyboard_input() && (action == 0 || action == 1) {
                        let down = action == 0;
                        self.sync_android_meta(&vnc, meta_state, key_code);
                        if let Some(sym) = android_bridge::android_keycode_to_keysym(
                            key_code,
                            meta_state,
                            unicode_char,
                        ) {
                            let is_mod = is_modifier_keysym(sym);
                            let needs_shift_wrap = down
                                && !is_mod
                                && (meta_state & 0x0001) == 0
                                && !self.mod_shift
                                && unicode_char >= 0x20
                                && char::from_u32(unicode_char as u32)
                                    .is_some_and(rustbox_core::vnc::char_requires_shift);
                            if needs_shift_wrap {
                                vnc.send_key(keysym::SHIFT_L, true);
                            }
                            vnc.send_key(sym, down);
                            if needs_shift_wrap {
                                vnc.send_key(keysym::SHIFT_L, false);
                            }
                            if !down && !is_mod {
                                self.release_sticky_modifiers(&vnc);
                            }
                        }
                    }
                }
            }
        }

        if ctx.wants_keyboard_input() {
            return;
        }

        // 2. Forward egui / winit keyboard & shortcut events (Desktop + Bluetooth/USB OTG)
        let (new_mods, events) = ctx.input(|i| (i.modifiers, i.events.clone()));
        self.sync_egui_modifiers(&vnc, new_mods);

        let has_key_pressed = |target: egui::Key| -> bool {
            events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key,
                        pressed: true,
                        ..
                    } if *key == target
                )
            })
        };
        let key_c_pressed = has_key_pressed(egui::Key::C);
        let key_x_pressed = has_key_pressed(egui::Key::X);
        let key_v_pressed = has_key_pressed(egui::Key::V);

        for ev in events {
            match ev {
                egui::Event::Copy => {
                    if !key_c_pressed {
                        vnc.send_combo(&[keysym::CONTROL_L], b'c' as u32);
                    }
                }
                egui::Event::Cut => {
                    if !key_x_pressed {
                        vnc.send_combo(&[keysym::CONTROL_L], b'x' as u32);
                    }
                }
                egui::Event::Paste(text) => {
                    if !key_v_pressed {
                        if !text.is_empty() {
                            let shift_held = self.phys_mods.shift || self.mod_shift;
                            vnc.send_text_with_shift(&text, shift_held);
                        } else {
                            vnc.send_combo(&[keysym::CONTROL_L], b'v' as u32);
                        }
                    }
                }
                egui::Event::Text(text) => {
                    if self.mod_ctrl || self.mod_alt || self.mod_win {
                        for ch in text.chars() {
                            let mapped = if !self.mod_shift && ch.is_ascii_uppercase() {
                                ch.to_ascii_lowercase()
                            } else {
                                ch
                            };
                            if let Some(sym) = rustbox_core::vnc::char_to_keysym(mapped) {
                                vnc.tap_key(sym);
                            }
                        }
                        self.release_sticky_modifiers(&vnc);
                    } else if !self.phys_mods.ctrl
                        && !self.phys_mods.alt
                        && !self.phys_mods.mac_cmd
                        && !new_mods.command
                    {
                        let shift_held = self.phys_mods.shift || self.mod_shift;
                        vnc.send_text_with_shift(&text, shift_held);
                        if self.mod_shift {
                            self.release_sticky_modifiers(&vnc);
                        }
                    }
                }
                egui::Event::Key {
                    key,
                    pressed,
                    modifiers,
                    ..
                } => {
                    if let Some(sym) = egui_non_printable_key_to_keysym(key) {
                        if pressed {
                            self.pressed_key_syms.insert(sym);
                        } else {
                            self.pressed_key_syms.remove(&sym);
                        }
                        vnc.send_key(sym, pressed);
                        if !pressed {
                            self.release_sticky_modifiers(&vnc);
                        }
                    } else if let Some(sym) =
                        egui_printable_key_to_keysym(key, modifiers.shift || self.mod_shift)
                    {
                        let has_shortcut_mod = modifiers.ctrl
                            || modifiers.alt
                            || modifiers.mac_cmd
                            || modifiers.command
                            || self.mod_ctrl
                            || self.mod_alt
                            || self.mod_win;
                        if pressed {
                            if has_shortcut_mod {
                                self.pressed_key_syms.insert(sym);
                                vnc.send_key(sym, true);
                            }
                        } else if self.pressed_key_syms.remove(&sym) || has_shortcut_mod {
                            vnc.send_key(sym, false);
                            self.release_sticky_modifiers(&vnc);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn render_vnc_canvas(&mut self, ui: &mut egui::Ui, vm_id: &str, fullscreen: bool) {
        let Some(vnc) = self.vnc_clients.get(vm_id).cloned() else {
            ui.label("VM is powered off. Tap 'Start VM' in the top bar.");
            return;
        };

        let fb_snapshot = vnc.fb.lock().ok().and_then(|fb| {
            if fb.width > 0 && fb.height > 0 && fb.generation != self.last_fb_gen {
                Some((fb.width, fb.height, fb.rgba.clone(), fb.generation))
            } else {
                None
            }
        });
        if let Some((w, h, rgba, generation)) = fb_snapshot {
            let img = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            self.vnc_texture = Some(ui.ctx().load_texture(
                "vnc_fb",
                img,
                egui::TextureOptions::LINEAR,
            ));
            self.last_fb_gen = generation;
            if self.last_fb_dims != (w, h) {
                self.last_fb_dims = (w, h);
                self.last_vnc_pos = ((w / 2) as u16, (h / 2) as u16);
            }
        }

        let Some(tex) = &self.vnc_texture else {
            ui.centered_and_justified(|ui| {
                ui.label("Waiting for VM display output (VNC)... Booting UEFI firmware...");
            });
            return;
        };

        let tex_size = tex.size_vec2();
        let avail = ui.available_size();
        let max_h = if fullscreen {
            avail.y.max(200.0)
        } else {
            let reserve = if self.show_logs { 190.0 } else { 16.0 };
            (avail.y - reserve).max(200.0)
        };
        let scale = (avail.x / tex_size.x).min(max_h / tex_size.y).max(0.1);
        let draw_size = tex_size * scale;

        let default_button_mask: u8 = if self.touch_right_click { 4 } else { 1 };
        let resp = ui
            .centered_and_justified(|ui| {
                ui.add(egui::Image::new((tex.id(), draw_size)).sense(egui::Sense::click_and_drag()))
            })
            .inner;

        // Keep keyboard focus on the VM canvas (prevent Tab/Space/Enter/Arrows from clicking toolbar buttons)
        if resp.clicked()
            || resp.drag_started()
            || resp.secondary_clicked()
            || resp.middle_clicked()
        {
            resp.request_focus();
        }
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }

        let fw = tex_size.x.max(1.0);
        let fh = tex_size.y.max(1.0);

        let ppp = ui.ctx().pixels_per_point();
        android_bridge::set_vm_canvas_bounds(Some(android_bridge::CanvasBounds {
            left_px: resp.rect.min.x * ppp,
            top_px: resp.rect.min.y * ppp,
            right_px: resp.rect.max.x * ppp,
            bottom_px: resp.rect.max.y * ppp,
            fb_width: fw as u16,
            fb_height: fh as u16,
        }));

        let map_pos = |pos: egui::Pos2| -> (u16, u16) {
            let rel_x = ((pos.x - resp.rect.min.x) / resp.rect.width().max(1.0)).clamp(0.0, 1.0);
            let rel_y = ((pos.y - resp.rect.min.y) / resp.rect.height().max(1.0)).clamp(0.0, 1.0);
            let gx = (rel_x * (fw - 1.0)).round() as u16;
            let gy = (rel_y * (fh - 1.0)).round() as u16;
            (gx, gy)
        };

        // Two-finger vertical scroll gesture on touchscreen
        let multi_touch = ui.input(|i| i.multi_touch());
        let two_finger_scrolling = if let Some(mt) = multi_touch {
            if mt.num_touches >= 2 && resp.hovered() {
                if let Some(prev_y) = self.last_two_finger_y {
                    let dy = mt.translation_delta.y;
                    let acc = prev_y + dy;
                    if acc >= 18.0 {
                        vnc.scroll_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 8);
                        self.last_two_finger_y = Some(acc - 18.0);
                    } else if acc <= -18.0 {
                        vnc.scroll_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 16);
                        self.last_two_finger_y = Some(acc + 18.0);
                    } else {
                        self.last_two_finger_y = Some(acc);
                    }
                } else {
                    self.last_two_finger_y = Some(0.0);
                }
                true
            } else {
                self.last_two_finger_y = None;
                false
            }
        } else {
            self.last_two_finger_y = None;
            false
        };

        // Mouse wheel scroll (desktop or pointer scroll)
        if resp.hovered() {
            let scroll = ui.input(|i| i.raw_scroll_delta);
            if scroll.y > 0.0 {
                vnc.scroll_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 8);
            } else if scroll.y < 0.0 {
                vnc.scroll_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 16);
            }
            if scroll.x > 0.0 {
                vnc.scroll_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 32);
            } else if scroll.x < 0.0 {
                vnc.scroll_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 64);
            }
        }

        if self.trackpad_mode {
            let hold_mask = if self.trackpad_drag_hold { 1 } else { 0 };
            if !two_finger_scrolling && resp.dragged() {
                let delta = resp.drag_delta() / scale.max(0.25);
                let nx = (self.last_vnc_pos.0 as f32 + delta.x).clamp(0.0, fw - 1.0) as u16;
                let ny = (self.last_vnc_pos.1 as f32 + delta.y).clamp(0.0, fh - 1.0) as u16;
                self.last_vnc_pos = (nx, ny);
                vnc.send_pointer(nx, ny, hold_mask);
            }
            if resp.double_clicked() {
                self.trackpad_drag_hold = false;
                vnc.double_click_at(
                    self.last_vnc_pos.0,
                    self.last_vnc_pos.1,
                    default_button_mask,
                );
            } else if resp.secondary_clicked() {
                vnc.click_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 4);
            } else if resp.middle_clicked() {
                vnc.click_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 2);
            } else if resp.clicked() {
                self.trackpad_drag_hold = false;
                vnc.click_at(
                    self.last_vnc_pos.0,
                    self.last_vnc_pos.1,
                    default_button_mask,
                );
            }

            // Draw subtle trackpad cursor crosshair overlay so pointer position is always visible
            let cx = resp.rect.min.x + (self.last_vnc_pos.0 as f32 / fw) * resp.rect.width();
            let cy = resp.rect.min.y + (self.last_vnc_pos.1 as f32 / fh) * resp.rect.height();
            let center = egui::pos2(cx, cy);
            let painter = ui.painter_at(resp.rect);
            let color = if self.trackpad_drag_hold {
                egui::Color32::from_rgb(255, 190, 60)
            } else {
                egui::Color32::from_rgba_unmultiplied(120, 230, 255, 220)
            };
            painter.circle_stroke(center, 6.0, egui::Stroke::new(1.5_f32, color));
            painter.circle_filled(center, 2.0, color);
        } else if !two_finger_scrolling {
            let phys_mask = ui.input(|i| {
                let mut m = 0u8;
                if i.pointer.button_down(egui::PointerButton::Primary) {
                    m |= default_button_mask;
                }
                if i.pointer.button_down(egui::PointerButton::Middle) {
                    m |= 2;
                }
                if i.pointer.button_down(egui::PointerButton::Secondary) {
                    m |= 4;
                }
                m
            });

            if resp.double_clicked() {
                if let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) {
                    self.last_vnc_pos = map_pos(pos);
                }
                vnc.double_click_at(
                    self.last_vnc_pos.0,
                    self.last_vnc_pos.1,
                    default_button_mask,
                );
                self.vnc_mouse_buttons = 0;
            } else if resp.secondary_clicked() {
                if let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) {
                    self.last_vnc_pos = map_pos(pos);
                }
                vnc.click_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 4);
                self.vnc_mouse_buttons = 0;
            } else if resp.middle_clicked() {
                if let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) {
                    self.last_vnc_pos = map_pos(pos);
                }
                vnc.click_at(self.last_vnc_pos.0, self.last_vnc_pos.1, 2);
                self.vnc_mouse_buttons = 0;
            } else if resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos().or_else(|| resp.hover_pos()) {
                    self.last_vnc_pos = map_pos(pos);
                }
                vnc.click_at(
                    self.last_vnc_pos.0,
                    self.last_vnc_pos.1,
                    default_button_mask,
                );
                self.vnc_mouse_buttons = 0;
            } else if let Some(pos) = resp.interact_pointer_pos() {
                let (gx, gy) = map_pos(pos);
                self.last_vnc_pos = (gx, gy);
                let mask = if resp.is_pointer_button_down_on() {
                    if phys_mask != 0 {
                        phys_mask
                    } else {
                        default_button_mask
                    }
                } else {
                    0
                };
                self.vnc_mouse_buttons = mask;
                vnc.send_pointer(gx, gy, mask);
            } else if let Some(pos) = resp.hover_pos() {
                let (gx, gy) = map_pos(pos);
                self.last_vnc_pos = (gx, gy);
                self.vnc_mouse_buttons = 0;
                vnc.send_pointer(gx, gy, 0);
            } else if self.vnc_mouse_buttons != 0 {
                self.vnc_mouse_buttons = 0;
                vnc.send_pointer(self.last_vnc_pos.0, self.last_vnc_pos.1, 0);
            }
        }
    }

    fn render_display_tab(&mut self, ui: &mut egui::Ui) {
        let Some(vm_id) = self.store.selected_id.clone() else {
            ui.label("Select a VM first.");
            return;
        };

        self.render_display_controls(ui, &vm_id, false);
        ui.separator();

        self.forward_keyboard_events(ui.ctx(), &vm_id);
        self.render_vnc_canvas(ui, &vm_id, false);

        if self.show_touch_keys {
            let (_, bottom_inset) = android_bridge::get_safe_insets_dp();
            self.render_floating_virtual_keyboard(ui.ctx(), &vm_id, bottom_inset);
        }

        if self.show_logs {
            ui.separator();
            ui.strong("QEMU / Serial Console Output");
            if let Some(log_arc) = self.vm_logs.get(&vm_id) {
                let lines = log_arc
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                egui::ScrollArea::vertical()
                    .id_salt("qemu_logs_scroll")
                    .stick_to_bottom(true)
                    .max_height(200.0)
                    .show(ui, |ui| {
                        for line in lines {
                            ui.monospace(line);
                        }
                    });
            }
        }
    }

    fn render_settings_tab(&mut self, ui: &mut egui::Ui) {
        let Some(mut cfg) = self.selected_vm().cloned() else {
            ui.label("Select a VM to configure settings.");
            return;
        };

        let mut changed = false;
        ui.label("VM Name:");
        changed |= ui
            .add(egui::TextEdit::singleline(&mut cfg.name).desired_width(f32::INFINITY))
            .changed();

        ui.horizontal_wrapped(|ui| {
            ui.label("Architecture:");
            changed |= ui
                .selectable_value(&mut cfg.arch, Arch::Aarch64, "ARM64 (aarch64)")
                .changed();
            changed |= ui
                .selectable_value(&mut cfg.arch, Arch::X86_64, "x86_64 (amd64)")
                .changed();
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Guest OS:");
            changed |= ui
                .selectable_value(&mut cfg.guest_os, GuestOs::Linux, "Linux")
                .changed();
            changed |= ui
                .selectable_value(&mut cfg.guest_os, GuestOs::Windows, "Windows")
                .changed();
        });

        ui.separator();
        ui.strong("Low-RAM Allocation");
        changed |= ui
            .add(egui::Slider::new(&mut cfg.ram_mb, 128..=6144).text("RAM (MB)"))
            .changed();
        ui.horizontal_wrapped(|ui| {
            for mb in [128u32, 256, 512, 1024, 1536, 2048, 4096] {
                if ui.button(format!("{mb} MB")).clicked() {
                    cfg.ram_mb = mb;
                    changed = true;
                }
            }
        });
        changed |= ui
            .add(egui::Slider::new(&mut cfg.cpus, 1..=8).text("vCPUs"))
            .changed();

        ui.separator();
        ui.strong("TPM Bypass & Driver Compatibility");
        ui.horizontal_wrapped(|ui| {
            changed |= ui
                .selectable_value(
                    &mut cfg.tpm_mode,
                    TpmMode::BypassUnattendIso,
                    "Auto TPM/RAM/SecureBoot Bypass",
                )
                .changed();
            changed |= ui
                .selectable_value(&mut cfg.tpm_mode, TpmMode::Swtpm2, "Virtual TPM 2.0 (swtpm)")
                .changed();
            changed |= ui
                .selectable_value(&mut cfg.tpm_mode, TpmMode::Disabled, "Disabled")
                .changed();
        });
        ui.horizontal_wrapped(|ui| {
            changed |= ui
                .selectable_value(
                    &mut cfg.driver_mode,
                    DriverMode::CompatNoDriver,
                    "Compat (Zero Driver Issues)",
                )
                .changed();
            changed |= ui
                .selectable_value(
                    &mut cfg.driver_mode,
                    DriverMode::VirtioAccelerated,
                    "VirtIO / NVMe (Fast)",
                )
                .changed();
        });
        changed |= ui.checkbox(&mut cfg.use_uefi, "Enable UEFI Firmware").changed();

        ui.label("Extra QEMU Args:");
        changed |= ui
            .add(egui::TextEdit::singleline(&mut cfg.extra_args).desired_width(f32::INFINITY))
            .changed();

        if changed {
            if let Some(slot) = self.selected_vm_mut() {
                *slot = cfg;
            }
            self.save_store();
        }
    }

    fn render_new_vm_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_new_vm;
        let max_w = (ctx.screen_rect().width() - 24.0).max(260.0);
        let max_h = (ctx.screen_rect().height() - 90.0).max(240.0);
        egui::Window::new("Create New Virtual Machine")
            .open(&mut open)
            .resizable(false)
            .max_width(max_w)
            .max_height(max_h)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.label("Name:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_name)
                            .desired_width(f32::INFINITY),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Arch:");
                        ui.selectable_value(&mut self.new_arch, Arch::Aarch64, "ARM64");
                        ui.selectable_value(&mut self.new_arch, Arch::X86_64, "x86_64");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("OS:");
                        ui.selectable_value(&mut self.new_os, GuestOs::Linux, "Linux");
                        ui.selectable_value(&mut self.new_os, GuestOs::Windows, "Windows");
                    });
                    ui.add(egui::Slider::new(&mut self.new_ram_mb, 128..=4096).text("RAM (MB)"));
                    ui.add(egui::Slider::new(&mut self.new_cpus, 1..=8).text("vCPUs"));
                    ui.add(egui::Slider::new(&mut self.new_disk_gb, 4..=128).text("Disk (GB)"));

                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Create VM").clicked() {
                            let name = self.new_name.clone();
                            let arch = self.new_arch;
                            let os = self.new_os;
                            let ram = self.new_ram_mb;
                            let cpus = self.new_cpus;
                            let disk = self.new_disk_gb;
                            let tpm = if os == GuestOs::Windows {
                                TpmMode::BypassUnattendIso
                            } else {
                                TpmMode::Disabled
                            };
                            self.create_vm_entry(
                                name,
                                arch,
                                os,
                                ram,
                                cpus,
                                disk,
                                DriverMode::CompatNoDriver,
                                tpm,
                                None,
                            );
                            self.show_new_vm = false;
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_new_vm = false;
                        }
                    });
                });
            });
        if !open {
            self.show_new_vm = false;
        }
    }
}

fn is_modifier_keysym(sym: u32) -> bool {
    matches!(
        sym,
        keysym::SHIFT_L
            | keysym::SHIFT_R
            | keysym::CONTROL_L
            | keysym::CONTROL_R
            | keysym::ALT_L
            | keysym::ALT_R
            | keysym::SUPER_L
            | keysym::SUPER_R
    )
}

fn egui_non_printable_key_to_keysym(key: egui::Key) -> Option<u32> {
    use egui::Key;
    match key {
        Key::Enter => Some(keysym::RETURN),
        Key::Tab => Some(keysym::TAB),
        Key::Backspace => Some(keysym::BACKSPACE),
        Key::Escape => Some(keysym::ESCAPE),
        Key::Delete => Some(keysym::DELETE),
        Key::Insert => Some(keysym::INSERT),
        Key::Home => Some(keysym::HOME),
        Key::End => Some(keysym::END),
        Key::PageUp => Some(keysym::PAGE_UP),
        Key::PageDown => Some(keysym::PAGE_DOWN),
        Key::ArrowLeft => Some(keysym::LEFT),
        Key::ArrowUp => Some(keysym::UP),
        Key::ArrowRight => Some(keysym::RIGHT),
        Key::ArrowDown => Some(keysym::DOWN),
        Key::F1 => Some(keysym::F1),
        Key::F2 => Some(keysym::F2),
        Key::F3 => Some(keysym::F3),
        Key::F4 => Some(keysym::F4),
        Key::F5 => Some(keysym::F5),
        Key::F6 => Some(keysym::F6),
        Key::F7 => Some(keysym::F7),
        Key::F8 => Some(keysym::F8),
        Key::F9 => Some(keysym::F9),
        Key::F10 => Some(keysym::F10),
        Key::F11 => Some(keysym::F11),
        Key::F12 => Some(keysym::F12),
        Key::F13 => Some(0xffca),
        Key::F14 => Some(0xffcb),
        Key::F15 => Some(0xffcc),
        Key::F16 => Some(0xffcd),
        Key::F17 => Some(0xffce),
        Key::F18 => Some(0xffcf),
        Key::F19 => Some(0xffd0),
        Key::F20 => Some(0xffd1),
        _ => None,
    }
}

fn egui_printable_key_to_keysym(key: egui::Key, shift: bool) -> Option<u32> {
    use egui::Key;
    let ch = match key {
        Key::Space => ' ',
        Key::A => if shift { 'A' } else { 'a' },
        Key::B => if shift { 'B' } else { 'b' },
        Key::C => if shift { 'C' } else { 'c' },
        Key::D => if shift { 'D' } else { 'd' },
        Key::E => if shift { 'E' } else { 'e' },
        Key::F => if shift { 'F' } else { 'f' },
        Key::G => if shift { 'G' } else { 'g' },
        Key::H => if shift { 'H' } else { 'h' },
        Key::I => if shift { 'I' } else { 'i' },
        Key::J => if shift { 'J' } else { 'j' },
        Key::K => if shift { 'K' } else { 'k' },
        Key::L => if shift { 'L' } else { 'l' },
        Key::M => if shift { 'M' } else { 'm' },
        Key::N => if shift { 'N' } else { 'n' },
        Key::O => if shift { 'O' } else { 'o' },
        Key::P => if shift { 'P' } else { 'p' },
        Key::Q => if shift { 'Q' } else { 'q' },
        Key::R => if shift { 'R' } else { 'r' },
        Key::S => if shift { 'S' } else { 's' },
        Key::T => if shift { 'T' } else { 't' },
        Key::U => if shift { 'U' } else { 'u' },
        Key::V => if shift { 'V' } else { 'v' },
        Key::W => if shift { 'W' } else { 'w' },
        Key::X => if shift { 'X' } else { 'x' },
        Key::Y => if shift { 'Y' } else { 'y' },
        Key::Z => if shift { 'Z' } else { 'z' },
        Key::Num0 => '0',
        Key::Num1 => '1',
        Key::Num2 => '2',
        Key::Num3 => '3',
        Key::Num4 => '4',
        Key::Num5 => '5',
        Key::Num6 => '6',
        Key::Num7 => '7',
        Key::Num8 => '8',
        Key::Num9 => '9',
        Key::Minus => '-',
        Key::Plus => '+',
        Key::Equals => '=',
        Key::OpenBracket => '[',
        Key::CloseBracket => ']',
        Key::Backslash => '\\',
        Key::Semicolon => ';',
        Key::Colon => ':',
        Key::Quote => '\'',
        Key::Comma => ',',
        Key::Period => '.',
        Key::Slash => '/',
        Key::Pipe => '|',
        Key::Questionmark => '?',
        Key::Backtick => '`',
        _ => return None,
    };
    Some(ch as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_egui_shortcut_and_navigation_keys_to_keysyms() {
        assert_eq!(egui_non_printable_key_to_keysym(egui::Key::Tab), Some(keysym::TAB));
        assert_eq!(egui_non_printable_key_to_keysym(egui::Key::Escape), Some(keysym::ESCAPE));
        assert_eq!(egui_non_printable_key_to_keysym(egui::Key::F12), Some(keysym::F12));
        assert_eq!(egui_printable_key_to_keysym(egui::Key::C, false), Some(b'c' as u32));
        assert_eq!(egui_printable_key_to_keysym(egui::Key::C, true), Some(b'C' as u32));
        assert_eq!(egui_printable_key_to_keysym(egui::Key::Space, false), Some(keysym::SPACE));
    }
}
