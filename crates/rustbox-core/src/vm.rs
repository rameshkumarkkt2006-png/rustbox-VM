use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Arch {
    Aarch64,
    X86_64,
}

impl Arch {
    pub fn label(self) -> &'static str {
        match self {
            Arch::Aarch64 => "ARM64 (aarch64)",
            Arch::X86_64 => "x86_64 (amd64)",
        }
    }

    pub fn qemu_binary(self) -> &'static str {
        match self {
            Arch::Aarch64 => "qemu-system-aarch64",
            Arch::X86_64 => "qemu-system-x86_64",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GuestOs {
    Linux,
    Windows,
}

impl GuestOs {
    pub fn label(self) -> &'static str {
        match self {
            GuestOs::Linux => "Linux",
            GuestOs::Windows => "Windows",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriverMode {
    /// Uses inbox AHCI/SATA + e1000/USB-net + VGA/ramfb + USB-HID so OS installers never ask for drivers.
    CompatNoDriver,
    /// Uses VirtIO storage/network/display for faster I/O once VirtIO drivers are installed.
    VirtioAccelerated,
}

impl DriverMode {
    pub fn label(self) -> &'static str {
        match self {
            DriverMode::CompatNoDriver => "Compat (Zero Driver Issues)",
            DriverMode::VirtioAccelerated => "VirtIO (High Speed)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TpmMode {
    /// Auto-attaches a pure-Rust generated ISO containing autounattend.xml & LabConfig registry bypass.
    BypassUnattendIso,
    /// Uses software TPM 2.0 emulator (swtpm) if installed, plus bypass ISO as fallback.
    Swtpm2,
    Disabled,
}

impl TpmMode {
    pub fn label(self) -> &'static str {
        match self {
            TpmMode::BypassUnattendIso => "Auto TPM/RAM/SecureBoot Bypass",
            TpmMode::Swtpm2 => "Virtual TPM 2.0 (swtpm) + Bypass",
            TpmMode::Disabled => "Disabled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiskFormat {
    Qcow2,
    Raw,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmConfig {
    pub id: String,
    pub name: String,
    pub arch: Arch,
    pub guest_os: GuestOs,
    pub ram_mb: u32,
    pub cpus: u8,
    pub disk_path: PathBuf,
    pub disk_size_gb: u32,
    pub disk_format: DiskFormat,
    pub iso_path: Option<PathBuf>,
    pub driver_iso_path: Option<PathBuf>,
    pub driver_mode: DriverMode,
    pub tpm_mode: TpmMode,
    pub use_uefi: bool,
    pub vnc_port: u16,
    pub extra_args: String,
}

impl VmConfig {
    pub fn new_default(id: String, name: String, arch: Arch, guest_os: GuestOs, vms_dir: &Path) -> Self {
        let vm_dir = vms_dir.join(&id);
        let (ram_mb, cpus, disk_size_gb, driver_mode, tpm_mode) = match (arch, guest_os) {
            (Arch::Aarch64, GuestOs::Linux) => (512, 2, 16, DriverMode::VirtioAccelerated, TpmMode::Disabled),
            (Arch::X86_64, GuestOs::Linux) => (512, 2, 16, DriverMode::CompatNoDriver, TpmMode::Disabled),
            (Arch::Aarch64, GuestOs::Windows) => (1536, 2, 40, DriverMode::CompatNoDriver, TpmMode::BypassUnattendIso),
            (Arch::X86_64, GuestOs::Windows) => (1536, 2, 40, DriverMode::CompatNoDriver, TpmMode::BypassUnattendIso),
        };
        Self {
            id,
            name,
            arch,
            guest_os,
            ram_mb,
            cpus,
            disk_path: vm_dir.join("disk.qcow2"),
            disk_size_gb,
            disk_format: DiskFormat::Qcow2,
            iso_path: None,
            driver_iso_path: None,
            driver_mode,
            tpm_mode,
            use_uefi: true,
            vnc_port: 5900,
            extra_args: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VmStore {
    pub vms: Vec<VmConfig>,
    pub selected_id: Option<String>,
}

impl VmStore {
    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(data) => serde_json::from_str(&data).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all failed: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| format!("serialize failed: {e}"))?;
        fs::write(path, json).map_err(|e| format!("write failed: {e}"))
    }

    pub fn next_vnc_port(&self) -> u16 {
        let mut port = 5901u16;
        while self.vms.iter().any(|v| v.vnc_port == port) {
            port = port.saturating_add(1);
        }
        port
    }
}

pub fn sanitize_id(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if (ch == ' ' || ch == '-' || ch == '_') && !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "vm".to_string()
    } else {
        trimmed
    }
}
