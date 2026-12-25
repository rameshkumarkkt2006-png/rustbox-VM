use crate::bypass_iso::write_tpm_bypass_iso;
use crate::downloader::{download_file_resumable, DownloadProgress};
use crate::vm::{Arch, DiskFormat, DriverMode, GuestOs, TpmMode, VmConfig};
use flate2::read::GzDecoder;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

const TERMUX_REPO_BASE: &str = "https://packages.termux.dev/apt/termux-main";
const TERMUX_PACKAGES_GZ: &str =
    "https://packages.termux.dev/apt/termux-main/dists/stable/main/binary-aarch64/Packages.gz";

#[derive(Debug, Clone)]
pub struct EnginePaths {
    pub root_dir: PathBuf,
    pub qemu_aarch64: Option<PathBuf>,
    pub qemu_x86_64: Option<PathBuf>,
    pub swtpm: Option<PathBuf>,
    pub share_qemu_dir: Option<PathBuf>,
    pub lib_dir: Option<PathBuf>,
}

impl EnginePaths {
    pub fn detect(app_data_dir: &Path) -> Self {
        let engine_usr = app_data_dir.join("engine/usr");
        let search_bins = [
            engine_usr.join("bin"),
            PathBuf::from("/data/data/com.termux/files/usr/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::from("/usr/local/bin"),
        ];

        let find_bin = |name: &str| -> Option<PathBuf> {
            for dir in &search_bins {
                let p = dir.join(name);
                if p.exists() {
                    return Some(p);
                }
            }
            None
        };

        let search_shares = [
            engine_usr.join("share/qemu"),
            PathBuf::from("/data/data/com.termux/files/usr/share/qemu"),
            PathBuf::from("/usr/share/qemu"),
            PathBuf::from("/usr/share/AAVMF"),
            PathBuf::from("/usr/share/OVMF"),
        ];
        let share_qemu_dir = search_shares.into_iter().find(|p| p.exists());

        let search_libs = [
            engine_usr.join("lib"),
            PathBuf::from("/data/data/com.termux/files/usr/lib"),
        ];
        let lib_dir = search_libs.into_iter().find(|p| p.exists());

        Self {
            root_dir: engine_usr,
            qemu_aarch64: find_bin("qemu-system-aarch64"),
            qemu_x86_64: find_bin("qemu-system-x86_64"),
            swtpm: find_bin("swtpm"),
            share_qemu_dir,
            lib_dir,
        }
    }

    pub fn has_arch(&self, arch: Arch) -> bool {
        match arch {
            Arch::Aarch64 => self.qemu_aarch64.is_some(),
            Arch::X86_64 => self.qemu_x86_64.is_some(),
        }
    }

    pub fn uefi_code_path(&self, arch: Arch) -> Option<PathBuf> {
        let candidates: &[&str] = match arch {
            Arch::Aarch64 => &[
                "edk2-aarch64-code.fd",
                "QEMU_EFI.fd",
                "AAVMF_CODE.fd",
            ],
            Arch::X86_64 => &[
                "edk2-x86_64-code.fd",
                "OVMF_CODE.fd",
                "OVMF.fd",
            ],
        };
        let mut dirs = Vec::new();
        if let Some(d) = &self.share_qemu_dir {
            dirs.push(d.clone());
        }
        dirs.push(PathBuf::from("/usr/share/AAVMF"));
        dirs.push(PathBuf::from("/usr/share/OVMF"));
        dirs.push(PathBuf::from("/usr/share/qemu-efi-aarch64"));
        dirs.push(PathBuf::from("/usr/share/ovmf"));

        for dir in dirs {
            for name in candidates {
                let p = dir.join(name);
                if p.exists() {
                    return Some(p);
                }
            }
        }
        None
    }
}

#[derive(Debug, Clone)]
struct DebPkgInfo {
    filename: String,
    depends: Vec<String>,
}

/// Downloads and installs QEMU (aarch64 + x86_64), EDK2 UEFI firmware, and swtpm
/// into `<app_data_dir>/engine` using Termux's official aarch64 repository.
/// Runs cleanly in pure Rust without requiring root or pre-installed Termux.
pub fn install_android_qemu_engine<F>(
    app_data_dir: &Path,
    progress: &DownloadProgress,
    mut status_cb: F,
) -> Result<EnginePaths, String>
where
    F: FnMut(String),
{
    let engine_root = app_data_dir.join("engine");
    let cache_dir = engine_root.join("deb_cache");
    fs::create_dir_all(&cache_dir).map_err(|e| format!("Failed creating cache dir: {e}"))?;

    status_cb("Fetching Termux package index...".into());
    let resp = ureq::get(TERMUX_PACKAGES_GZ)
        .set("User-Agent", "RustBox-VM/0.1")
        .call()
        .map_err(|e| format!("Failed fetching package index: {e}"))?;
    let mut gz = GzDecoder::new(resp.into_reader());
    let mut index_text = String::new();
    gz.read_to_string(&mut index_text)
        .map_err(|e| format!("Failed decompressing package index: {e}"))?;

    let pkgs = parse_packages_index(&index_text);
    let roots = [
        "qemu-system-aarch64-headless",
        "qemu-system-x86-64-headless",
        "qemu-common",
        "swtpm",
    ];
    let install_order = resolve_dependencies(&pkgs, &roots);
    status_cb(format!("Resolved {} engine packages", install_order.len()));

    let total_pkgs = install_order.len();
    for (idx, pkg_name) in install_order.iter().enumerate() {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("Engine setup cancelled".into());
        }
        let Some(info) = pkgs.get(pkg_name) else {
            continue;
        };
        let deb_name = info
            .filename
            .rsplit('/')
            .next()
            .unwrap_or("pkg.deb");
        let deb_path = cache_dir.join(deb_name);
        if !deb_path.exists() {
            status_cb(format!(
                "Downloading [{}/{}] {}...",
                idx + 1,
                total_pkgs,
                pkg_name
            ));
            let url = format!("{TERMUX_REPO_BASE}/{}", info.filename);
            download_file_resumable(&url, &deb_path, progress)?;
        }
        status_cb(format!(
            "Extracting [{}/{}] {}...",
            idx + 1,
            total_pkgs,
            pkg_name
        ));
        extract_termux_deb(&deb_path, &engine_root)?;
    }

    let _ = fs::remove_dir_all(&cache_dir);
    status_cb("Engine installed and ready!".into());
    Ok(EnginePaths::detect(app_data_dir))
}

fn parse_packages_index(text: &str) -> HashMap<String, DebPkgInfo> {
    let mut map = HashMap::new();
    for stanza in text.split("\n\n") {
        let mut pkg = None;
        let mut filename = None;
        let mut depends = Vec::new();
        for line in stanza.lines() {
            if let Some(v) = line.strip_prefix("Package: ") {
                pkg = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("Filename: ") {
                filename = Some(v.trim().to_string());
            } else if let Some(v) = line.strip_prefix("Depends: ") {
                for dep in v.split(',') {
                    let alt = dep.split('|').next().unwrap_or("").trim();
                    let name = alt.split_whitespace().next().unwrap_or("").trim();
                    if !name.is_empty() {
                        depends.push(name.to_string());
                    }
                }
            }
        }
        if let (Some(p), Some(f)) = (pkg, filename) {
            map.insert(
                p,
                DebPkgInfo {
                    filename: f,
                    depends,
                },
            );
        }
    }
    map
}

fn resolve_dependencies(pkgs: &HashMap<String, DebPkgInfo>, roots: &[&str]) -> Vec<String> {
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut order = Vec::new();

    for &r in roots {
        if pkgs.contains_key(r) && visited.insert(r.to_string()) {
            queue.push_back(r.to_string());
        }
    }
    while let Some(cur) = queue.pop_front() {
        if let Some(info) = pkgs.get(&cur) {
            for dep in &info.depends {
                if pkgs.contains_key(dep) && visited.insert(dep.clone()) {
                    queue.push_back(dep.clone());
                }
            }
        }
        order.push(cur);
    }
    order
}

fn extract_termux_deb(deb_path: &Path, engine_root: &Path) -> Result<(), String> {
    let file = File::open(deb_path).map_err(|e| format!("Open deb failed: {e}"))?;
    let mut archive = ar::Archive::new(file);

    while let Some(entry_res) = archive.next_entry() {
        let entry = entry_res.map_err(|e| format!("Invalid ar entry: {e}"))?;
        let name = String::from_utf8_lossy(entry.header().identifier()).to_string();
        if !name.starts_with("data.tar") {
            continue;
        }
        let reader = BufReader::new(entry);
        if name.ends_with(".xz") {
            let mut decompressed = Vec::new();
            let mut r = reader;
            lzma_rs::xz_decompress(&mut r, &mut decompressed)
                .map_err(|e| format!("XZ decompress failed for {name}: {e}"))?;
            unpack_termux_tar(&decompressed[..], engine_root)?;
        } else if name.ends_with(".zst") {
            let dec = ruzstd::StreamingDecoder::new(reader)
                .map_err(|e| format!("Zstd init failed: {e}"))?;
            unpack_termux_tar(dec, engine_root)?;
        } else if name.ends_with(".gz") {
            let dec = GzDecoder::new(reader);
            unpack_termux_tar(dec, engine_root)?;
        } else if name == "data.tar" {
            unpack_termux_tar(reader, engine_root)?;
        }
    }
    Ok(())
}

fn unpack_termux_tar<R: Read>(reader: R, engine_root: &Path) -> Result<(), String> {
    let mut tar = tar::Archive::new(reader);
    let prefix = "data/data/com.termux/files/usr/";

    for item in tar.entries().map_err(|e| format!("Tar read failed: {e}"))? {
        let mut entry = item.map_err(|e| format!("Tar entry failed: {e}"))?;
        let rel_path = entry
            .path()
            .map_err(|e| format!("Tar path failed: {e}"))?
            .to_string_lossy()
            .trim_start_matches("./")
            .to_string();

        let Some(sub) = rel_path.strip_prefix(prefix) else {
            continue;
        };
        // Skip docs/man/include to keep storage ultra small
        if sub.starts_with("share/doc/")
            || sub.starts_with("share/man/")
            || sub.starts_with("include/")
            || sub.starts_with("share/locale/")
        {
            continue;
        }

        let out_path = engine_root.join("usr").join(sub);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| format!("mkdir failed: {e}"))?;
        } else if entry_type.is_hard_link() {
            if let Some(parent) = out_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(Some(target)) = entry.link_name() {
                let t_str = target.to_string_lossy();
                let t_trim = t_str.trim_start_matches("./");
                if let Some(sub_t) = t_trim.strip_prefix(prefix) {
                    let src_path = engine_root.join("usr").join(sub_t);
                    let _ = fs::remove_file(&out_path);
                    if fs::hard_link(&src_path, &out_path).is_err() {
                        let _ = fs::copy(&src_path, &out_path);
                    }
                    #[cfg(unix)]
                    if sub.starts_with("bin/") || sub.starts_with("libexec/") || sub.contains(".so") {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755));
                    }
                }
            }
        } else if entry_type.is_symlink() {
            if let Some(parent) = out_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Ok(Some(target)) = entry.link_name() {
                let _ = fs::remove_file(&out_path);
                #[cfg(unix)]
                {
                    let target_str = target.to_string_lossy();
                    let fixed_target = if let Some(s) = target_str.strip_prefix("/data/data/com.termux/files/usr/") {
                        engine_root.join("usr").join(s)
                    } else {
                        target.into_owned()
                    };
                    let _ = std::os::unix::fs::symlink(fixed_target, &out_path);
                }
            }
        } else if entry_type.is_file() {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
            }
            let _ = fs::remove_file(&out_path);
            entry
                .unpack(&out_path)
                .map_err(|e| format!("Unpack {} failed: {e}", out_path.display()))?;
            #[cfg(unix)]
            if sub.starts_with("bin/") || sub.starts_with("libexec/") || sub.contains(".so") {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

pub struct RunningVm {
    pub qemu: Child,
    pub swtpm: Option<Child>,
    pub logs: Arc<Mutex<Vec<String>>>,
    pub vnc_port: u16,
    pub exited_status: Option<String>,
}

impl RunningVm {
    pub fn stop(&mut self) {
        let _ = self.qemu.kill();
        if let Ok(st) = self.qemu.wait() {
            self.exited_status = Some(format!("{st}"));
            if let Ok(mut guard) = self.logs.lock() {
                guard.push(format!("[exit] QEMU stopped: {st}"));
            }
        }
        if let Some(tpm) = &mut self.swtpm {
            let _ = tpm.kill();
            let _ = tpm.wait();
        }
    }

    pub fn is_running(&mut self) -> bool {
        match self.qemu.try_wait() {
            Ok(None) => true,
            Ok(Some(st)) => {
                if self.exited_status.is_none() {
                    self.exited_status = Some(format!("{st}"));
                    if let Ok(mut guard) = self.logs.lock() {
                        guard.push(format!("[exit] QEMU exited with status: {st}"));
                    }
                }
                false
            }
            Err(e) => {
                if self.exited_status.is_none() {
                    self.exited_status = Some(format!("wait error: {e}"));
                    if let Ok(mut guard) = self.logs.lock() {
                        guard.push(format!("[exit] wait error: {e}"));
                    }
                }
                false
            }
        }
    }
}

pub fn build_qemu_command_args(
    cfg: &VmConfig,
    engine: &EnginePaths,
    bypass_iso_path: Option<&Path>,
    swtpm_socket: Option<&Path>,
) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(share) = &engine.share_qemu_dir {
        args.push("-L".into());
        args.push(share.display().to_string());
    }

    let has_kvm = std::path::Path::new("/dev/kvm").exists()
        && std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/kvm")
            .is_ok();

    // Machine & CPU configuration
    match cfg.arch {
        Arch::Aarch64 => {
            args.extend(["-machine".into(), "virt,gic-version=max".into()]);
            if has_kvm {
                args.extend(["-cpu".into(), "host".into()]);
            } else if cfg.guest_os == GuestOs::Linux {
                // Cortex-A72 (ARMv8.0) avoids slow software PAuth/SVE/SME/MTE emulation in TCG
                args.extend(["-cpu".into(), "cortex-a72".into()]);
            } else {
                // Windows ARM64 keeps max features with PAuth & SVE disabled
                args.extend(["-cpu".into(), "max,pauth=off,sve=off".into()]);
            }
        }
        Arch::X86_64 => {
            args.extend(["-machine".into(), "q35".into()]);
            if has_kvm {
                args.extend(["-cpu".into(), "host".into()]);
            } else {
                // x86-64-v2 + AES (SSE4.2, POPCNT, CX16, LAHF) without slow software AVX/AVX-512 emulation
                args.extend(["-cpu".into(), "Westmere".into()]);
            }
        }
    }

    if has_kvm {
        args.extend(["-accel".into(), "kvm".into()]);
    } else {
        let tb_mb = recommended_tcg_tb_size_mb(cfg.ram_mb);
        args.extend(["-accel".into(), format!("tcg,thread=multi,tb-size={tb_mb}")]);
    }
    args.extend(["-smp".into(), cfg.cpus.max(1).to_string()]);
    args.extend(["-m".into(), format!("{}M", cfg.ram_mb.max(128))]);
    if cfg.arch == Arch::X86_64 {
        args.extend(["-boot".into(), "menu=off".into()]);
    }
    if cfg.guest_os == GuestOs::Windows {
        args.extend(["-rtc".into(), "base=localtime".into()]);
    }

    // UEFI Firmware
    if cfg.use_uefi {
        if let Some(uefi) = engine.uefi_code_path(cfg.arch) {
            args.extend([
                "-drive".into(),
                format!("if=pflash,format=raw,readonly=on,file={}", uefi.display()),
            ]);
        }
    }

    // Display + Input (VNC + USB tablet so cursor aligns 1:1 on touchscreens)
    let vnc_display = cfg.vnc_port.saturating_sub(5900);
    args.extend(["-vnc".into(), format!("127.0.0.1:{vnc_display}")]);
    args.extend(["-device".into(), "qemu-xhci,id=xhci".into()]);
    args.extend(["-device".into(), "usb-kbd,bus=xhci.0".into()]);
    args.extend(["-device".into(), "usb-tablet,bus=xhci.0".into()]);

    match (cfg.arch, cfg.driver_mode, cfg.guest_os) {
        (Arch::Aarch64, DriverMode::VirtioAccelerated, GuestOs::Linux) => {
            args.extend(["-device".into(), "virtio-gpu-pci".into()]);
        }
        (Arch::Aarch64, _, _) => {
            args.extend(["-device".into(), "ramfb".into()]);
        }
        (Arch::X86_64, DriverMode::CompatNoDriver, _) => {
            args.extend(["-vga".into(), "std".into()]);
        }
        (Arch::X86_64, DriverMode::VirtioAccelerated, _) => {
            args.extend(["-device".into(), "virtio-vga".into()]);
        }
    }

    // Storage (Compat mode uses AHCI/SATA so Windows/Linux setup ALWAYS sees disk without drivers;
    // cache=unsafe + aio=threads eliminates blocking fsync stalls on mobile UFS/eMMC flash during installs)
    let fmt = match cfg.disk_format {
        DiskFormat::Qcow2 => "qcow2",
        DiskFormat::Raw => "raw",
    };
    let use_iothread = matches!(cfg.driver_mode, DriverMode::VirtioAccelerated);
    if use_iothread {
        args.extend(["-object".into(), "iothread,id=io0".into()]);
    }

    match cfg.driver_mode {
        DriverMode::CompatNoDriver => {
            args.extend(["-device".into(), "ich9-ahci,id=ahci".into()]);
            args.extend([
                "-drive".into(),
                format!(
                    "id=disk0,if=none,format={fmt},cache=unsafe,aio=threads,file={}",
                    cfg.disk_path.display()
                ),
            ]);
            args.extend(["-device".into(), "ide-hd,drive=disk0,bus=ahci.0".into()]);
        }
        DriverMode::VirtioAccelerated => {
            args.extend([
                "-drive".into(),
                format!(
                    "id=disk0,if=none,format={fmt},cache=unsafe,aio=threads,file={}",
                    cfg.disk_path.display()
                ),
            ]);
            if matches!(cfg.guest_os, GuestOs::Windows) {
                args.extend(["-device".into(), "nvme,serial=rustbox0,drive=disk0".into()]);
            } else {
                args.extend(["-device".into(), "virtio-blk-pci,drive=disk0,iothread=io0".into()]);
            }
        }
    }

    // Primary OS Installer ISO
    if let Some(iso) = &cfg.iso_path {
        if iso.exists() {
            match cfg.driver_mode {
                DriverMode::CompatNoDriver => {
                    args.extend([
                        "-drive".into(),
                        format!(
                            "id=cd0,if=none,media=cdrom,readonly=on,cache=unsafe,aio=threads,file={}",
                            iso.display()
                        ),
                    ]);
                    args.extend(["-device".into(), "ide-cd,drive=cd0,bus=ahci.1,bootindex=1".into()]);
                }
                DriverMode::VirtioAccelerated => {
                    args.extend([
                        "-drive".into(),
                        format!(
                            "id=cd0,if=none,media=cdrom,readonly=on,cache=unsafe,aio=threads,file={}",
                            iso.display()
                        ),
                    ]);
                    args.extend(["-device".into(), "virtio-scsi-pci,id=scsi0,iothread=io0".into()]);
                    if matches!(cfg.guest_os, GuestOs::Windows) {
                        args.extend(["-device".into(), "usb-storage,drive=cd0,bootindex=1".into()]);
                    } else {
                        args.extend(["-device".into(), "scsi-cd,drive=cd0,bootindex=1".into()]);
                    }
                }
            }
        }
    }

    // Secondary CD: Pure-Rust TPM/SecureBoot/RAM/NRO bypass ISO for Windows
    if let Some(bypass) = bypass_iso_path {
        if bypass.exists() {
            args.extend([
                "-drive".into(),
                format!("id=cd_bypass,if=none,media=cdrom,readonly=on,file={}", bypass.display()),
            ]);
            args.extend(["-device".into(), "usb-storage,drive=cd_bypass,removable=on".into()]);
        }
    }

    // Optional VirtIO Driver ISO
    if let Some(drv_iso) = &cfg.driver_iso_path {
        if drv_iso.exists() {
            args.extend([
                "-drive".into(),
                format!("id=cd_drv,if=none,media=cdrom,readonly=on,file={}", drv_iso.display()),
            ]);
            if matches!(cfg.driver_mode, DriverMode::CompatNoDriver) {
                args.extend(["-device".into(), "ide-cd,drive=cd_drv,bus=ahci.3".into()]);
            } else {
                args.extend(["-device".into(), "scsi-cd,drive=cd_drv".into()]);
            }
        }
    }

    // Network (Compat mode uses e1000e/e1000 which Windows & Linux support natively)
    args.extend(["-netdev".into(), "user,id=net0".into()]);
    let nic = match cfg.driver_mode {
        DriverMode::CompatNoDriver => match cfg.arch {
            Arch::Aarch64 => "e1000e",
            Arch::X86_64 => "e1000",
        },
        DriverMode::VirtioAccelerated => "virtio-net-pci",
    };
    args.extend(["-device".into(), format!("{nic},netdev=net0")]);
    if cfg.guest_os == GuestOs::Linux {
        // Fast hardware RNG entropy source prevents systemd/apt/crypto boot stalls under TCG
        args.extend(["-device".into(), "virtio-rng-pci".into()]);
    }

    // Optional virtual TPM 2.0 via swtpm
    if let Some(sock) = swtpm_socket {
        args.extend([
            "-chardev".into(),
            format!("socket,id=chrtpm,path={}", sock.display()),
        ]);
        args.extend(["-tpmdev".into(), "emulator,id=tpm0,chardev=chrtpm".into()]);
        let tpm_dev = match cfg.arch {
            Arch::Aarch64 => "tpm-tis-device",
            Arch::X86_64 => "tpm-crb",
        };
        args.extend(["-device".into(), format!("{tpm_dev},tpmdev=tpm0")]);
    }

    args.extend(["-serial".into(), "stdio".into()]);

    for tok in cfg.extra_args.split_whitespace() {
        args.push(tok.to_string());
    }
    args
}

fn host_mem_available_mb() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemAvailable:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb / 1024);
        }
    }
    None
}

fn recommended_tcg_tb_size_mb(guest_ram_mb: u32) -> u32 {
    // Keep JIT code cache sized so Android doesn't spill QEMU into zRAM swap
    if let Some(avail) = host_mem_available_mb() {
        if avail < (guest_ram_mb as u64) + 768 {
            return 128;
        }
    }
    if guest_ram_mb >= 2048 {
        256
    } else {
        128
    }
}

pub fn launch_vm(
    cfg: &VmConfig,
    app_data_dir: &Path,
    engine: &EnginePaths,
    logs: Arc<Mutex<Vec<String>>>,
) -> Result<RunningVm, String> {
    let push_log = |msg: String| {
        if let Ok(mut g) = logs.lock() {
            if g.len() > 400 {
                g.drain(0..100);
            }
            g.push(msg);
        }
    };

    let qemu_bin = match cfg.arch {
        Arch::Aarch64 => engine.qemu_aarch64.as_ref(),
        Arch::X86_64 => engine.qemu_x86_64.as_ref(),
    }
    .ok_or_else(|| {
        let m = format!(
            "{} is not installed yet. Tap 'Setup Engine' in the top bar.",
            cfg.arch.qemu_binary()
        );
        push_log(format!("[err] {m}"));
        m
    })?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(qemu_bin, fs::Permissions::from_mode(0o755));
        if let Some(sw) = &engine.swtpm {
            let _ = fs::set_permissions(sw, fs::Permissions::from_mode(0o755));
        }
    }

    if !cfg.disk_path.exists() {
        if let Err(e) = crate::disk::create_virtual_disk(&cfg.disk_path, cfg.disk_size_gb, cfg.disk_format) {
            push_log(format!("[err] {e}"));
            return Err(e);
        }
    }

    let vm_dir = cfg.disk_path.parent().unwrap_or(app_data_dir);

    // Always generate bypass ISO when Windows + Bypass enabled
    let bypass_iso_path = if cfg.guest_os == GuestOs::Windows
        && matches!(cfg.tpm_mode, TpmMode::BypassUnattendIso | TpmMode::Swtpm2)
    {
        let p = vm_dir.join("rustbox-tpm-bypass.iso");
        if let Err(e) = write_tpm_bypass_iso(&p) {
            push_log(format!("[err] {e}"));
            return Err(e);
        }
        Some(p)
    } else {
        None
    };

    // Start swtpm if requested and binary exists
    let mut swtpm_child = None;
    let swtpm_socket = if cfg.tpm_mode == TpmMode::Swtpm2 {
        if let Some(swtpm_bin) = &engine.swtpm {
            let tpm_state = vm_dir.join("tpm_state");
            let _ = fs::create_dir_all(&tpm_state);
            let sock = vm_dir.join("swtpm.sock");
            let _ = fs::remove_file(&sock);

            let mut cmd = Command::new(swtpm_bin);
            cmd.args(["socket", "--tpm2", "--tpmstate"])
                .arg(format!("dir={}", tpm_state.display()))
                .args(["--ctrl"])
                .arg(format!("type=unixio,path={}", sock.display()))
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            if let Some(lib) = &engine.lib_dir {
                cmd.env("LD_LIBRARY_PATH", lib);
            }
            if let Ok(child) = cmd.spawn() {
                swtpm_child = Some(child);
                std::thread::sleep(std::time::Duration::from_millis(150));
                Some(sock)
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let mut args = build_qemu_command_args(
        cfg,
        engine,
        bypass_iso_path.as_deref(),
        swtpm_socket.as_deref(),
    );

    let bin_dir = engine.root_dir.join("bin");
    let lib_dir = engine
        .lib_dir
        .clone()
        .unwrap_or_else(|| engine.root_dir.join("lib"));
    let new_path = match std::env::var("PATH") {
        Ok(p) if !p.is_empty() => format!("{}:{p}", bin_dir.display()),
        _ => format!("{}:/system/bin:/system/xbin", bin_dir.display()),
    };

    push_log(format!("[env] LD_LIBRARY_PATH={}", lib_dir.display()));
    push_log(format!("[env] PATH={new_path}"));
    push_log(format!("$ {} {}", qemu_bin.display(), args.join(" ")));

    let qmp_sock = vm_dir.join("qmp.sock");
    let _ = fs::remove_file(&qmp_sock);
    args.extend(["-qmp".into(), format!("unix:{},server,nowait", qmp_sock.display())]);
    let final_args = args.clone();

    let mut cmd = Command::new(qemu_bin);
    cmd.args(&final_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    cmd.env("LD_LIBRARY_PATH", &lib_dir);
    cmd.env("PATH", &new_path);
    cmd.env("QEMU_AUDIO_DRV", "none");
    cmd.env("HOME", app_data_dir);
    cmd.env("TMPDIR", app_data_dir);

    let qmp_sock_bg = qmp_sock.clone();
    let is_windows = matches!(cfg.guest_os, GuestOs::Windows);
    std::thread::spawn(move || {
        #[cfg(unix)]
        {
            use std::io::{Read, Write};
            use std::os::unix::net::UnixStream;
            use std::time::Duration;
            for _ in 0..40 {
                if qmp_sock_bg.exists() {
                    if let Ok(mut stream) = UnixStream::connect(&qmp_sock_bg) {
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                        let mut buf = [0u8; 512];
                        let _ = stream.read(&mut buf);
                        let _ = stream.write_all(br#"{"execute":"qmp_capabilities"}"#);
                        let _ = stream.flush();
                        std::thread::sleep(Duration::from_millis(100));
                        let _ = stream.read(&mut buf);
                        let loops = if is_windows { 40 } else { 8 };
                        for _ in 0..loops {
                            let _ = stream.write_all(br#"{"execute":"send-key","arguments":{"keys":[{"type":"qcode","data":"spc"}]}}"#);
                            let _ = stream.flush();
                            std::thread::sleep(Duration::from_millis(450));
                        }
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    });

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let m = format!("Failed spawning {}: {e}", qemu_bin.display());
            push_log(format!("[spawn-err] {m}"));
            return Err(m);
        }
    };

    if let Some(stdout) = child.stdout.take() {
        spawn_log_reader(stdout, logs.clone(), "");
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_log_reader(stderr, logs.clone(), "[stderr] ");
    }

    // Brief startup check so immediate QEMU CLI/library/firmware failures surface immediately
    std::thread::sleep(std::time::Duration::from_millis(200));
    match child.try_wait() {
        Ok(Some(status)) => {
            if let Some(mut tpm) = swtpm_child.take() {
                let _ = tpm.kill();
                let _ = tpm.wait();
            }
            let detail = logs
                .lock()
                .ok()
                .and_then(|g| {
                    g.iter()
                        .rev()
                        .find(|l| l.contains("[stderr]") || l.contains("error") || l.contains("Error"))
                        .cloned()
                })
                .unwrap_or_else(|| format!("exit status {status}"));
            let msg = format!("QEMU failed to start ({status}): {detail}");
            push_log(format!("[err] {msg}"));
            return Err(msg);
        }
        Ok(None) => {}
        Err(e) => {
            push_log(format!("[warn] try_wait failed: {e}"));
        }
    }

    Ok(RunningVm {
        qemu: child,
        swtpm: swtpm_child,
        logs,
        vnc_port: cfg.vnc_port,
        exited_status: None,
    })
}

fn spawn_log_reader<R: Read + Send + 'static>(
    reader: R,
    logs: Arc<Mutex<Vec<String>>>,
    prefix: &'static str,
) {
    use std::io::BufRead;
    std::thread::spawn(move || {
        let buf = BufReader::new(reader);
        for line in buf.lines().map_while(Result::ok) {
            if let Ok(mut guard) = logs.lock() {
                if guard.len() > 400 {
                    guard.drain(0..100);
                }
                guard.push(format!("{prefix}{line}"));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_termux_dependencies_without_cycles() {
        let idx = "\
Package: qemu-system-aarch64-headless
Filename: pool/main/q/qemu-aarch64.deb
Depends: glib, qemu-common

Package: qemu-common
Filename: pool/main/q/qemu-common.deb
Depends: glib, zlib

Package: glib
Filename: pool/main/g/glib.deb
Depends: zlib

Package: zlib
Filename: pool/main/z/zlib.deb
";
        let pkgs = parse_packages_index(idx);
        let order = resolve_dependencies(&pkgs, &["qemu-system-aarch64-headless"]);
        assert_eq!(order.len(), 4);
        assert!(order.contains(&"qemu-common".to_string()));
        assert!(order.contains(&"zlib".to_string()));
    }

    #[test]
    fn builds_compat_windows_arm64_command_with_bypass_iso() {
        let tmp = std::env::temp_dir();
        let bypass = tmp.join("rustbox_unit_bypass.iso");
        write_tpm_bypass_iso(&bypass).unwrap();

        let cfg = VmConfig::new_default(
            "win11-arm".into(),
            "Win11 ARM64".into(),
            Arch::Aarch64,
            GuestOs::Windows,
            &tmp,
        );
        let engine = EnginePaths {
            root_dir: tmp.clone(),
            qemu_aarch64: Some(PathBuf::from("/usr/bin/qemu-system-aarch64")),
            qemu_x86_64: None,
            swtpm: None,
            share_qemu_dir: None,
            lib_dir: None,
        };
        let args = build_qemu_command_args(&cfg, &engine, Some(&bypass), None);
        let joined = args.join(" ");
        assert!(joined.contains("ich9-ahci"));
        assert!(joined.contains("e1000e"));
        assert!(joined.contains("ramfb"));
        assert!(joined.contains("rustbox_unit_bypass.iso"));
        let _ = fs::remove_file(&bypass);
    }

    #[test]
    fn builds_fast_tcg_linux_x64_command() {
        let tmp = std::env::temp_dir();
        let mut cfg = VmConfig::new_default(
            "zorin-x64".into(),
            "Zorin OS".into(),
            Arch::X86_64,
            GuestOs::Linux,
            &tmp,
        );
        cfg.ram_mb = 2048;
        cfg.driver_mode = DriverMode::VirtioAccelerated;
        let engine = EnginePaths {
            root_dir: tmp.clone(),
            qemu_aarch64: None,
            qemu_x86_64: Some(PathBuf::from("/usr/bin/qemu-system-x86_64")),
            swtpm: None,
            share_qemu_dir: None,
            lib_dir: None,
        };
        let args = build_qemu_command_args(&cfg, &engine, None, None);
        let joined = args.join(" ");
        assert!(joined.contains("cache=unsafe"));
        assert!(joined.contains("virtio-rng-pci"));
        assert!(joined.contains("virtio-blk-pci"));
        assert!(joined.contains("iothread=io0"));
        assert!(joined.contains("-boot menu=off"));
    }
}
