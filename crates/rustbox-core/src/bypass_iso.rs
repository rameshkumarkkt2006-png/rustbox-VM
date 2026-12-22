use std::fs;
use std::path::Path;

const SECTOR_SIZE: usize = 2048;

pub const AUTOUNATTEND_XML: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<unattend xmlns="urn:schemas-microsoft-com:unattend">
  <settings pass="windowsPE">
    <component name="Microsoft-Windows-Setup" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
      <RunSynchronous>
        <RunSynchronousCommand wcm:action="add"><Order>1</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassTPMCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>2</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassSecureBootCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>3</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassRAMCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>4</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassCPUCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>5</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassStorageCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
      </RunSynchronous>
    </component>
    <component name="Microsoft-Windows-Setup" processorArchitecture="arm64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
      <RunSynchronous>
        <RunSynchronousCommand wcm:action="add"><Order>1</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassTPMCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>2</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassSecureBootCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>3</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassRAMCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>4</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassCPUCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
        <RunSynchronousCommand wcm:action="add"><Order>5</Order><Path>reg add HKLM\SYSTEM\Setup\LabConfig /v BypassStorageCheck /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
      </RunSynchronous>
    </component>
  </settings>
  <settings pass="oobeSystem">
    <component name="Microsoft-Windows-Deployment" processorArchitecture="amd64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State">
      <Reseal><Mode>OOBE</Mode></Reseal>
      <RunSynchronous>
        <RunSynchronousCommand wcm:action="add"><Order>1</Order><Path>reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OOBE /v BypassNRO /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
      </RunSynchronous>
    </component>
    <component name="Microsoft-Windows-Deployment" processorArchitecture="arm64" publicKeyToken="31bf3856ad364e35" language="neutral" versionScope="nonSxS" xmlns:wcm="http://schemas.microsoft.com/WMIConfig/2002/State">
      <Reseal><Mode>OOBE</Mode></Reseal>
      <RunSynchronous>
        <RunSynchronousCommand wcm:action="add"><Order>1</Order><Path>reg add HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\OOBE /v BypassNRO /t REG_DWORD /d 1 /f</Path></RunSynchronousCommand>
      </RunSynchronous>
    </component>
  </settings>
</unattend>
"#;

pub const BYPASS_CMD: &str = "@echo off\r\n\
reg add HKLM\\SYSTEM\\Setup\\LabConfig /v BypassTPMCheck /t REG_DWORD /d 1 /f\r\n\
reg add HKLM\\SYSTEM\\Setup\\LabConfig /v BypassSecureBootCheck /t REG_DWORD /d 1 /f\r\n\
reg add HKLM\\SYSTEM\\Setup\\LabConfig /v BypassRAMCheck /t REG_DWORD /d 1 /f\r\n\
reg add HKLM\\SYSTEM\\Setup\\LabConfig /v BypassCPUCheck /t REG_DWORD /d 1 /f\r\n\
reg add HKLM\\SYSTEM\\Setup\\LabConfig /v BypassStorageCheck /t REG_DWORD /d 1 /f\r\n\
reg add HKLM\\SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\OOBE /v BypassNRO /t REG_DWORD /d 1 /f\r\n\
echo RustBox TPM/SecureBoot/RAM bypass applied!\r\n";

struct IsoEntry<'a> {
    iso_name: &'a str,
    data: &'a [u8],
}

/// Builds a valid ISO 9660 image in pure Rust containing Windows TPM/SecureBoot/RAM bypass files.
/// Windows Setup automatically scans attached CD/DVD volumes for `autounattend.xml`!
pub fn write_tpm_bypass_iso(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating bypass ISO dir: {e}"))?;
    }
    let files = [
        IsoEntry {
            iso_name: "AUTOUNATTEND.XML;1",
            data: AUTOUNATTEND_XML.as_bytes(),
        },
        IsoEntry {
            iso_name: "BYPASS.CMD;1",
            data: BYPASS_CMD.as_bytes(),
        },
    ];
    let bytes = build_iso9660("RUSTBOX_BYPASS", &files);
    fs::write(path, bytes).map_err(|e| format!("Failed writing bypass ISO: {e}"))
}

fn write_both_u16(buf: &mut [u8], val: u16) {
    buf[0..2].copy_from_slice(&val.to_le_bytes());
    buf[2..4].copy_from_slice(&val.to_be_bytes());
}

fn write_both_u32(buf: &mut [u8], val: u32) {
    buf[0..4].copy_from_slice(&val.to_le_bytes());
    buf[4..8].copy_from_slice(&val.to_be_bytes());
}

fn write_str_padded(buf: &mut [u8], s: &str) {
    buf.fill(b' ');
    let bytes = s.as_bytes();
    let n = bytes.len().min(buf.len());
    buf[..n].copy_from_slice(&bytes[..n]);
}

fn build_dir_record(name: &[u8], extent_lba: u32, size: u32, is_dir: bool) -> Vec<u8> {
    let name_len = name.len();
    let mut len = 33 + name_len;
    if len % 2 != 0 {
        len += 1;
    }
    let mut rec = vec![0u8; len];
    rec[0] = len as u8;
    rec[1] = 0; // extended attribute length
    write_both_u32(&mut rec[2..10], extent_lba);
    write_both_u32(&mut rec[10..18], size);
    // Recording date/time (year since 1900 = 126 -> 2026)
    rec[18] = 126;
    rec[19] = 12;
    rec[20] = 4;
    rec[21] = 12;
    rec[22] = 0;
    rec[23] = 0;
    rec[24] = 0;
    rec[25] = if is_dir { 0x02 } else { 0x00 };
    rec[26] = 0;
    rec[27] = 0;
    write_both_u16(&mut rec[28..32], 1); // volume sequence number
    rec[32] = name_len as u8;
    rec[33..33 + name_len].copy_from_slice(name);
    rec
}

fn build_iso9660(volume_id: &str, entries: &[IsoEntry<'_>]) -> Vec<u8> {
    // Sector layout:
    // 0..15: System area (zeros)
    // 16: Primary Volume Descriptor
    // 17: Volume Descriptor Set Terminator
    // 18: L-Path Table
    // 19: M-Path Table
    // 20: Root Directory (1 sector)
    // 21..: File data extents
    let root_dir_lba = 20u32;
    let mut next_lba = 21u32;

    let mut file_lbas = Vec::with_capacity(entries.len());
    for entry in entries {
        file_lbas.push(next_lba);
        let sectors = (entry.data.len().max(1)).div_ceil(SECTOR_SIZE) as u32;
        next_lba += sectors;
    }
    let total_sectors = next_lba;

    let mut root_dir = Vec::new();
    root_dir.extend_from_slice(&build_dir_record(&[0x00], root_dir_lba, SECTOR_SIZE as u32, true));
    root_dir.extend_from_slice(&build_dir_record(&[0x01], root_dir_lba, SECTOR_SIZE as u32, true));
    for (entry, &lba) in entries.iter().zip(file_lbas.iter()) {
        root_dir.extend_from_slice(&build_dir_record(
            entry.iso_name.as_bytes(),
            lba,
            entry.data.len() as u32,
            false,
        ));
    }
    assert!(root_dir.len() <= SECTOR_SIZE);

    let mut image = vec![0u8; total_sectors as usize * SECTOR_SIZE];

    // Sector 16: Primary Volume Descriptor
    let pvd = &mut image[16 * SECTOR_SIZE..17 * SECTOR_SIZE];
    pvd[0] = 1; // Primary Volume Descriptor
    pvd[1..6].copy_from_slice(b"CD001");
    pvd[6] = 1; // version
    write_str_padded(&mut pvd[8..40], "RUSTBOX");
    write_str_padded(&mut pvd[40..72], volume_id);
    write_both_u32(&mut pvd[80..88], total_sectors);
    write_both_u16(&mut pvd[120..124], 1); // volume set size
    write_both_u16(&mut pvd[124..128], 1); // volume sequence number
    write_both_u16(&mut pvd[128..132], SECTOR_SIZE as u16);
    write_both_u32(&mut pvd[132..140], 10); // path table size
    pvd[140..144].copy_from_slice(&18u32.to_le_bytes()); // L-path table LBA
    pvd[148..152].copy_from_slice(&19u32.to_be_bytes()); // M-path table LBA
    let root_entry_for_pvd = build_dir_record(&[0x00], root_dir_lba, SECTOR_SIZE as u32, true);
    pvd[156..156 + root_entry_for_pvd.len()].copy_from_slice(&root_entry_for_pvd);
    write_str_padded(&mut pvd[190..318], "RUSTBOX_VM");
    write_str_padded(&mut pvd[318..446], "RUSTBOX");
    write_str_padded(&mut pvd[446..574], "RUSTBOX TPM BYPASS");
    pvd[881] = 1; // file structure version

    // Sector 17: Volume Descriptor Set Terminator
    let vdst = &mut image[17 * SECTOR_SIZE..18 * SECTOR_SIZE];
    vdst[0] = 255;
    vdst[1..6].copy_from_slice(b"CD001");
    vdst[6] = 1;

    // Sector 18: L-Path Table (root entry)
    let lpt = &mut image[18 * SECTOR_SIZE..19 * SECTOR_SIZE];
    lpt[0] = 1;
    lpt[1] = 0;
    lpt[2..6].copy_from_slice(&root_dir_lba.to_le_bytes());
    lpt[6..8].copy_from_slice(&1u16.to_le_bytes());
    lpt[8] = 0;
    lpt[9] = 0;

    // Sector 19: M-Path Table (root entry)
    let mpt = &mut image[19 * SECTOR_SIZE..20 * SECTOR_SIZE];
    mpt[0] = 1;
    mpt[1] = 0;
    mpt[2..6].copy_from_slice(&root_dir_lba.to_be_bytes());
    mpt[6..8].copy_from_slice(&1u16.to_be_bytes());
    mpt[8] = 0;
    mpt[9] = 0;

    // Sector 20: Root Directory
    image[20 * SECTOR_SIZE..20 * SECTOR_SIZE + root_dir.len()].copy_from_slice(&root_dir);

    // Sectors 21..: File payloads
    for (entry, &lba) in entries.iter().zip(file_lbas.iter()) {
        let start = lba as usize * SECTOR_SIZE;
        image[start..start + entry.data.len()].copy_from_slice(entry.data);
    }

    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_iso9660_with_autounattend() {
        let tmp = std::env::temp_dir().join("rustbox_test_bypass.iso");
        let _ = fs::remove_file(&tmp);
        write_tpm_bypass_iso(&tmp).expect("write iso");

        let bytes = fs::read(&tmp).unwrap();
        assert_eq!(&bytes[16 * SECTOR_SIZE + 1..16 * SECTOR_SIZE + 6], b"CD001");
        assert_eq!(&bytes[17 * SECTOR_SIZE..17 * SECTOR_SIZE + 6], b"\xffCD001");
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("AUTOUNATTEND.XML;1"));
        assert!(text.contains("BypassTPMCheck"));
        assert!(text.contains("BypassSecureBootCheck"));
        assert!(text.contains("BypassNRO"));
        let _ = fs::remove_file(&tmp);
    }
}


pub fn write_bypass_usb_img(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("mkdir failed: {e}"))?;
    }
    // 1.44 MB standard FAT12 image (2880 sectors * 512 bytes) - universally read by Windows Setup as USB/Floppy
    const SECT: usize = 512;
    const TOTAL_SECTS: usize = 2880;
    let mut img = vec![0u8; TOTAL_SECTS * SECT];

    // Boot sector (BPB)
    img[0] = 0xEB; img[1] = 0x3C; img[2] = 0x90;
    img[3..11].copy_from_slice(b"MSDOS5.0");
    img[11..13].copy_from_slice(&(SECT as u16).to_le_bytes()); // bytes per sector
    img[13] = 1; // sectors per cluster
    img[14..16].copy_from_slice(&1u16.to_le_bytes()); // reserved sectors
    img[16] = 2; // number of FATs
    img[17..19].copy_from_slice(&224u16.to_le_bytes()); // root dir entries
    img[19..21].copy_from_slice(&(TOTAL_SECTS as u16).to_le_bytes()); // total sectors
    img[21] = 0xF0; // media descriptor
    img[22..24].copy_from_slice(&9u16.to_le_bytes()); // sectors per FAT
    img[24..26].copy_from_slice(&18u16.to_le_bytes()); // sectors per track
    img[26..28].copy_from_slice(&2u16.to_le_bytes()); // heads
    img[38] = 0x29; // extended boot signature
    img[43..54].copy_from_slice(b"WINBYPASS  ");
    img[54..62].copy_from_slice(b"FAT12   ");
    img[510] = 0x55; img[511] = 0xAA;

    let xml = AUTOUNATTEND_XML.as_bytes();
    let clusters_needed = (xml.len() + SECT - 1) / SECT;

    // Populate FAT1 & FAT2 (starts at sector 1 and sector 10)
    for fat_idx in 0..2 {
        let fat_off = (1 + fat_idx * 9) * SECT;
        img[fat_off] = 0xF0;
        img[fat_off + 1] = 0xFF;
        img[fat_off + 2] = 0xFF;
        for c in 0..clusters_needed {
            let cur = (c + 2) as u16;
            let val: u16 = if c + 1 == clusters_needed { 0xFFF } else { cur + 1 };
            let byte_idx = fat_off + (cur as usize * 3) / 2;
            if cur % 2 == 0 {
                img[byte_idx] = (val & 0xFF) as u8;
                img[byte_idx + 1] = (img[byte_idx + 1] & 0xF0) | ((val >> 8) as u8 & 0x0F);
            } else {
                img[byte_idx] = (img[byte_idx] & 0x0F) | (((val & 0x0F) as u8) << 4);
                img[byte_idx + 1] = ((val >> 4) & 0xFF) as u8;
            }
        }
    }

    // Root directory starts at sector 19 (1 + 9 + 9), 14 sectors long
    let root_off = 19 * SECT;
    // Volume label entry
    img[root_off..root_off + 11].copy_from_slice(b"WINBYPASS  ");
    img[root_off + 11] = 0x08;

    // File entry: AUTOUN~1.XML (8.3) + VFAT Long File Name entry for "autounattend.xml"
    // LFN entry 2 (chars 13..16: "xml ")
    let lfn2 = root_off + 32;
    img[lfn2] = 0x42;
    let part2: [u16; 13] = [b'x' as u16, b'm' as u16, b'l' as u16, 0x0000, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF, 0xFFFF];
    img[lfn2 + 11] = 0x0F;
    let sfn_name = b"AUTOUN~1XML";
    let mut cksum: u8 = 0;
    for &b in sfn_name { cksum = cksum.rotate_right(1).wrapping_add(b); }
    img[lfn2 + 13] = cksum;
    for (i, ch) in part2.iter().enumerate() {
        let off = match i { 0..=4 => lfn2 + 1 + i * 2, 5..=10 => lfn2 + 14 + (i - 5) * 2, _ => lfn2 + 28 + (i - 11) * 2 };
        img[off..off + 2].copy_from_slice(&ch.to_le_bytes());
    }

    // LFN entry 1 (chars 0..13: "autounattend.")
    let lfn1 = root_off + 64;
    img[lfn1] = 0x01;
    let part1: [u16; 13] = [b'a' as u16, b'u' as u16, b't' as u16, b'o' as u16, b'u' as u16, b'n' as u16, b'a' as u16, b't' as u16, b't' as u16, b'e' as u16, b'n' as u16, b'd' as u16, b'.' as u16];
    img[lfn1 + 11] = 0x0F;
    img[lfn1 + 13] = cksum;
    for (i, ch) in part1.iter().enumerate() {
        let off = match i { 0..=4 => lfn1 + 1 + i * 2, 5..=10 => lfn1 + 14 + (i - 5) * 2, _ => lfn1 + 28 + (i - 11) * 2 };
        img[off..off + 2].copy_from_slice(&ch.to_le_bytes());
    }

    // SFN entry
    let sfn = root_off + 96;
    img[sfn..sfn + 11].copy_from_slice(sfn_name);
    img[sfn + 11] = 0x20;
    img[sfn + 26..sfn + 28].copy_from_slice(&2u16.to_le_bytes()); // starting cluster = 2
    img[sfn + 28..sfn + 32].copy_from_slice(&(xml.len() as u32).to_le_bytes());

    // Data area starts at sector 33 (19 + 14)
    let data_off = 33 * SECT;
    img[data_off..data_off + xml.len()].copy_from_slice(xml);

    fs::write(path, img).map_err(|e| format!("write bypass usb img failed: {e}"))
}
