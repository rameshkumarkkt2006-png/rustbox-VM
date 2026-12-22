use crate::vm::{Arch, GuestOs};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct DetectedIso {
    pub suggested_name: String,
    pub arch: Arch,
    pub guest_os: GuestOs,
    pub volume_label: String,
}

/// Inspects an external ISO file (filename + ISO9660 PVD header + early directory markers)
/// in minimal memory (< 512 KiB) to auto-detect ARM64 vs x86_64 and Windows vs Linux.
pub fn detect_iso_metadata(path: &Path) -> DetectedIso {
    let file_stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Custom-VM")
        .to_string();
    let lower_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut volume_label = String::new();
    let mut header_blob = String::new();

    if let Ok(mut f) = File::open(path) {
        // Read ISO9660 Primary Volume Descriptor at offset 32768 (sector 16)
        if f.seek(SeekFrom::Start(32768)).is_ok() {
            let mut pvd = [0u8; 2048];
            if f.read_exact(&mut pvd).is_ok() && &pvd[1..6] == b"CD001" {
                volume_label = String::from_utf8_lossy(&pvd[40..72]).trim().to_string();
                header_blob.push_str(&String::from_utf8_lossy(&pvd[8..574]).to_ascii_lowercase());
            }
        }
        // Scan first 512 KiB for boot markers (BOOTAA64.EFI, BOOTX64.EFI, SOURCES, etc.)
        if f.seek(SeekFrom::Start(0)).is_ok() {
            let mut buf = vec![0u8; 512 * 1024];
            if let Ok(n) = f.read(&mut buf) {
                header_blob.push(' ');
                header_blob.push_str(&String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase());
            }
        }
    }

    let combined = format!("{lower_name} {volume_label} {header_blob}").to_ascii_lowercase();

    let guest_os = if combined.contains("win11")
        || combined.contains("win10")
        || combined.contains("windows")
        || combined.contains("cccoma")
        || combined.contains("ir5_")
        || combined.contains("bootmgr")
        || combined.contains("install.wim")
        || combined.contains("install.esd")
    {
        GuestOs::Windows
    } else {
        GuestOs::Linux
    };

    let arch = if combined.contains("aarch64")
        || combined.contains("arm64")
        || combined.contains("bootaa64")
        || combined.contains("_arm")
    {
        Arch::Aarch64
    } else if combined.contains("x86_64")
        || combined.contains("amd64")
        || combined.contains("x64")
        || combined.contains("bootx64")
        || combined.contains("i386")
        || combined.contains("i686")
    {
        Arch::X86_64
    } else {
        // Default on mobile ARM host to Aarch64 for Linux, or X86_64 if generic PC Windows ISO
        match guest_os {
            GuestOs::Linux => Arch::Aarch64,
            GuestOs::Windows => Arch::X86_64,
        }
    };

    let suggested_name = if !volume_label.is_empty() && volume_label.len() >= 3 {
        volume_label.clone()
    } else {
        file_stem
    };

    DetectedIso {
        suggested_name,
        arch,
        guest_os,
        volume_label,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_arm64_linux_and_x64_windows_from_names() {
        let d1 = detect_iso_metadata(Path::new("/sdcard/Download/alpine-virt-3.25.0-aarch64.iso"));
        assert_eq!(d1.arch, Arch::Aarch64);
        assert_eq!(d1.guest_os, GuestOs::Linux);

        let d2 = detect_iso_metadata(Path::new("/sdcard/Download/Win11_24H2_English_x64.iso"));
        assert_eq!(d2.arch, Arch::X86_64);
        assert_eq!(d2.guest_os, GuestOs::Windows);

        let d3 = detect_iso_metadata(Path::new("/sdcard/Download/Win11_ARM64.iso"));
        assert_eq!(d3.arch, Arch::Aarch64);
        assert_eq!(d3.guest_os, GuestOs::Windows);
    }
}
