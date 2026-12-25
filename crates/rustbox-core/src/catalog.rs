use crate::vm::{Arch, DriverMode, GuestOs, TpmMode};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub arch: Arch,
    pub guest_os: GuestOs,
    pub filename: String,
    pub url: String,
    pub approx_size_mb: u32,
    pub recommended_ram_mb: u32,
    pub recommended_disk_gb: u32,
    pub driver_mode: DriverMode,
    pub tpm_mode: TpmMode,
    pub direct_download: bool,
    pub notes: String,
}

/// Curated OS & Driver ISO catalog.
/// Linux CLI & GUI Desktop ISOs use official direct CDN mirrors; Windows presets
/// include automatic TPM/SecureBoot/RAM bypass + driver-free hardware setup.
pub fn builtin_catalog() -> Vec<CatalogEntry> {
    vec![
        CatalogEntry {
            id: "ubuntu-24-desktop-arm64".into(),
            name: "Ubuntu 24.04 Desktop (ARM64 GUI)".into(),
            subtitle: "Full Ubuntu GNOME Desktop GUI for ARM64 (~3.8 GB ISO, 1-click download)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Linux,
            filename: "ubuntu-24.04.5-desktop-arm64.iso".into(),
            url: "https://cdimage.ubuntu.com/releases/24.04/release/ubuntu-24.04.5-desktop-arm64.iso".into(),
            approx_size_mb: 3800,
            recommended_ram_mb: 1536,
            recommended_disk_gb: 25,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Official Ubuntu 24.04 LTS ARM64 Desktop GUI with VirtIO GPU, mouse, and networking.".into(),
        },
        CatalogEntry {
            id: "debian-live-lxqt-x64".into(),
            name: "Debian 13 Live LXQt (x86_64 Fast GUI)".into(),
            subtitle: "Lightweight Linux GUI desktop (~2.8 GB ISO, boots straight into desktop)".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Linux,
            filename: "debian-live-13.8.0-amd64-lxqt.iso".into(),
            url: "https://cdimage.debian.org/debian-cd/current-live/amd64/iso-hybrid/debian-live-13.8.0-amd64-lxqt.iso".into(),
            approx_size_mb: 2800,
            recommended_ram_mb: 1024,
            recommended_disk_gb: 16,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Boots straight to a fast LXQt GUI desktop with low RAM usage (1 GB).".into(),
        },
        CatalogEntry {
            id: "ubuntu-24-desktop-x64".into(),
            name: "Ubuntu 24.04 Desktop (x86_64 GUI)".into(),
            subtitle: "Full Ubuntu GNOME Desktop GUI for x86_64 (~5.9 GB ISO)".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Linux,
            filename: "ubuntu-24.04.5.1-desktop-amd64.iso".into(),
            url: "https://releases.ubuntu.com/24.04/ubuntu-24.04.5.1-desktop-amd64.iso".into(),
            approx_size_mb: 5900,
            recommended_ram_mb: 1536,
            recommended_disk_gb: 25,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Official Ubuntu Desktop x86_64. For faster phone performance, prefer ARM64 Ubuntu or Debian LXQt.".into(),
        },
        CatalogEntry {
            id: "debian-live-gnome-x64".into(),
            name: "Debian 13 Live GNOME (x86_64 GUI)".into(),
            subtitle: "Official Debian GNOME Live Desktop (~3.4 GB ISO)".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Linux,
            filename: "debian-live-13.8.0-amd64-gnome.iso".into(),
            url: "https://cdimage.debian.org/debian-cd/current-live/amd64/iso-hybrid/debian-live-13.8.0-amd64-gnome.iso".into(),
            approx_size_mb: 3400,
            recommended_ram_mb: 1536,
            recommended_disk_gb: 20,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Live bootable Debian GNOME desktop with installer included.".into(),
        },
        CatalogEntry {
            id: "tinycore-x64".into(),
            name: "TinyCorePure64 (x86_64 Mini GUI)".into(),
            subtitle: "Instant graphical X11 Linux desktop in ~26 MB!".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Linux,
            filename: "TinyCorePure64-current.iso".into(),
            url: "http://tinycorelinux.net/15.x/x86_64/release/TinyCorePure64-current.iso".into(),
            approx_size_mb: 26,
            recommended_ram_mb: 256,
            recommended_disk_gb: 4,
            driver_mode: DriverMode::CompatNoDriver,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Smallest graphical Linux ISO with X11 desktop; boots in seconds.".into(),
        },
        CatalogEntry {
            id: "alpine-virt-arm64".into(),
            name: "Alpine Linux 3.25 Virt (ARM64)".into(),
            subtitle: "Ultra-lightweight ARM64 Linux (~62 MB ISO, runs in 128-256 MB RAM)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Linux,
            filename: "alpine-virt-3.25.0-aarch64.iso".into(),
            url: "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/aarch64/alpine-virt-3.25.0-aarch64.iso".into(),
            approx_size_mb: 62,
            recommended_ram_mb: 256,
            recommended_disk_gb: 8,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Fastest ARM64 Linux boot on phones. Zero extra drivers required.".into(),
        },
        CatalogEntry {
            id: "alpine-std-arm64".into(),
            name: "Alpine Linux 3.25 Standard (ARM64)".into(),
            subtitle: "Full offline-capable Alpine ARM64 installer (~210 MB)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Linux,
            filename: "alpine-standard-3.25.0-aarch64.iso".into(),
            url: "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/aarch64/alpine-standard-3.25.0-aarch64.iso".into(),
            approx_size_mb: 210,
            recommended_ram_mb: 512,
            recommended_disk_gb: 12,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Great for offline setup or adding XFCE/i3 desktop via setup-desktop.".into(),
        },
        CatalogEntry {
            id: "debian-13-arm64".into(),
            name: "Debian 13 Netinst (ARM64)".into(),
            subtitle: "Official Debian ARM64 installer with Desktop option (~650 MB)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Linux,
            filename: "debian-13.8.0-arm64-netinst.iso".into(),
            url: "https://cdimage.debian.org/debian-cd/current/arm64/iso-cd/debian-13.8.0-arm64-netinst.iso".into(),
            approx_size_mb: 650,
            recommended_ram_mb: 1024,
            recommended_disk_gb: 20,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Full Debian ARM64 installer; lets you choose XFCE/LXQt/GNOME during setup.".into(),
        },
        CatalogEntry {
            id: "ubuntu-24-server-arm64".into(),
            name: "Ubuntu 24.04.5 Server (ARM64)".into(),
            subtitle: "Ubuntu Noble LTS ARM64 live server (~2.6 GB)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Linux,
            filename: "ubuntu-24.04.5-live-server-arm64.iso".into(),
            url: "https://cdimage.ubuntu.com/releases/24.04/release/ubuntu-24.04.5-live-server-arm64.iso".into(),
            approx_size_mb: 2600,
            recommended_ram_mb: 1536,
            recommended_disk_gb: 25,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Official Ubuntu 24.04 LTS ARM64 server image.".into(),
        },
        CatalogEntry {
            id: "alpine-virt-x64".into(),
            name: "Alpine Linux 3.25 Virt (x86_64)".into(),
            subtitle: "Ultra-tiny x86_64 Linux (~62 MB ISO, runs in 128-256 MB RAM)".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Linux,
            filename: "alpine-virt-3.25.0-x86_64.iso".into(),
            url: "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/x86_64/alpine-virt-3.25.0-x86_64.iso".into(),
            approx_size_mb: 62,
            recommended_ram_mb: 256,
            recommended_disk_gb: 8,
            driver_mode: DriverMode::CompatNoDriver,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Verifies x86_64 emulation quickly on ARM phones.".into(),
        },
        CatalogEntry {
            id: "debian-13-amd64".into(),
            name: "Debian 13 Netinst (x86_64)".into(),
            subtitle: "Official Debian amd64 installer (~660 MB)".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Linux,
            filename: "debian-13.8.0-amd64-netinst.iso".into(),
            url: "https://cdimage.debian.org/debian-cd/current/amd64/iso-cd/debian-13.8.0-amd64-netinst.iso".into(),
            approx_size_mb: 660,
            recommended_ram_mb: 1024,
            recommended_disk_gb: 20,
            driver_mode: DriverMode::CompatNoDriver,
            tpm_mode: TpmMode::Disabled,
            direct_download: true,
            notes: "Standard PC x86_64 Debian installer.".into(),
        },
        CatalogEntry {
            id: "win11-arm64-preset".into(),
            name: "Windows 11 ARM64 (TPM + Driver Bypass)".into(),
            subtitle: "Fast TCG profile (pauth-impdef + writeback disk + TPM/RAM/NRO bypass)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Windows,
            filename: "Win11_ARM64.iso".into(),
            url: "https://www.microsoft.com/software-download/windows11arm64".into(),
            approx_size_mb: 5200,
            recommended_ram_mb: 2048,
            recommended_disk_gb: 40,
            driver_mode: DriverMode::CompatNoDriver,
            tpm_mode: TpmMode::BypassUnattendIso,
            direct_download: false,
            notes: "Microsoft issues session-bound download links. Tap 'Open Official Page' or paste a direct Windows 11 ARM64 ISO URL / pick local ISO; RustBox auto-injects TPM/RAM/NRO bypass and inbox AHCI/USB-net drivers.".into(),
        },
        CatalogEntry {
            id: "win11-x64-preset".into(),
            name: "Windows 11 / 10 x86_64 (TPM + Driver Bypass)".into(),
            subtitle: "Auto-configures x86_64 Windows with TPM/RAM/SecureBoot bypass + AHCI/e1000".into(),
            arch: Arch::X86_64,
            guest_os: GuestOs::Windows,
            filename: "Win11_x64.iso".into(),
            url: "https://www.microsoft.com/software-download/windows11".into(),
            approx_size_mb: 5500,
            recommended_ram_mb: 2048,
            recommended_disk_gb: 40,
            driver_mode: DriverMode::CompatNoDriver,
            tpm_mode: TpmMode::BypassUnattendIso,
            direct_download: false,
            notes: "Open Microsoft's official page to copy your download link (or pick an existing x64 ISO). RustBox auto-attaches autounattend TPM bypass and driver-free AHCI/e1000 hardware.".into(),
        },
        CatalogEntry {
            id: "virtio-win-drivers".into(),
            name: "VirtIO Windows Drivers ISO (Optional Boost)".into(),
            subtitle: "Official Fedora VirtIO signed drivers for Windows (~700 MB)".into(),
            arch: Arch::Aarch64,
            guest_os: GuestOs::Windows,
            filename: "virtio-win.iso".into(),
            url: "https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso".into(),
            approx_size_mb: 700,
            recommended_ram_mb: 2048,
            recommended_disk_gb: 40,
            driver_mode: DriverMode::VirtioAccelerated,
            tpm_mode: TpmMode::BypassUnattendIso,
            direct_download: true,
            notes: "Compat mode already needs zero drivers; download this if you switch to VirtIO Accelerated mode.".into(),
        },
    ]
}

/// Refreshes the latest Alpine ISO filename/URL dynamically from dl-cdn.alpinelinux.org.
pub fn fetch_latest_alpine_url(arch: Arch, flavor: &str) -> Result<(String, String), String> {
    let arch_str = match arch {
        Arch::Aarch64 => "aarch64",
        Arch::X86_64 => "x86_64",
    };
    let yaml_url = format!(
        "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/{arch_str}/latest-releases.yaml"
    );
    let body = ureq::get(&yaml_url)
        .call()
        .map_err(|e| format!("Failed fetching Alpine manifest: {e}"))?
        .into_string()
        .map_err(|e| format!("Invalid UTF-8 in Alpine manifest: {e}"))?;

    let prefix = format!("{flavor}-");
    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("file:") {
            let file = rest.trim().trim_matches('"');
            if file.starts_with(&prefix) && file.ends_with(".iso") {
                let url = format!(
                    "https://dl-cdn.alpinelinux.org/alpine/latest-stable/releases/{arch_str}/{file}"
                );
                return Ok((file.to_string(), url));
            }
        }
    }
    Err(format!("No {flavor} ISO found in Alpine latest-releases.yaml"))
}

/// Resolves the latest Ubuntu 24.04 Desktop/Server ISO from the official release index.
pub fn fetch_latest_ubuntu_url(arch: Arch, desktop: bool) -> Result<(String, String), String> {
    let (base, suffix) = match (arch, desktop) {
        (Arch::Aarch64, true) => (
            "https://cdimage.ubuntu.com/releases/24.04/release/",
            "-desktop-arm64.iso",
        ),
        (Arch::Aarch64, false) => (
            "https://cdimage.ubuntu.com/releases/24.04/release/",
            "-live-server-arm64.iso",
        ),
        (Arch::X86_64, true) => (
            "https://releases.ubuntu.com/24.04/",
            "-desktop-amd64.iso",
        ),
        (Arch::X86_64, false) => (
            "https://releases.ubuntu.com/24.04/",
            "-live-server-amd64.iso",
        ),
    };
    let html = ureq::get(base)
        .call()
        .map_err(|e| format!("Failed fetching Ubuntu index: {e}"))?
        .into_string()
        .map_err(|e| format!("Invalid UTF-8 in Ubuntu index: {e}"))?;

    let mut latest: Option<String> = None;
    for part in html.split("href=\"") {
        if let Some(file) = part.split('"').next() {
            if file.starts_with("ubuntu-") && file.ends_with(suffix) && !file.contains('/') {
                latest = Some(file.to_string());
            }
        }
    }
    if let Some(file) = latest {
        return Ok((file.clone(), format!("{base}{file}")));
    }
    Err("No matching Ubuntu 24.04 ISO found".into())
}

/// Resolves the latest Debian Live ISO from cdimage.debian.org.
pub fn fetch_latest_debian_live_url(flavor: &str) -> Result<(String, String), String> {
    let base = "https://cdimage.debian.org/debian-cd/current-live/amd64/iso-hybrid/";
    let html = ureq::get(base)
        .call()
        .map_err(|e| format!("Failed fetching Debian Live index: {e}"))?
        .into_string()
        .map_err(|e| format!("Invalid UTF-8 in Debian Live index: {e}"))?;

    let suffix = format!("-amd64-{flavor}.iso");
    for part in html.split("href=\"") {
        if let Some(file) = part.split('"').next() {
            if file.starts_with("debian-live-") && file.ends_with(&suffix) && !file.contains('/') {
                return Ok((file.to_string(), format!("{base}{file}")));
            }
        }
    }
    Err(format!("No Debian Live {flavor} ISO found"))
}
