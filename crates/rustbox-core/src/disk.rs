use crate::vm::DiskFormat;
use std::fs::{self, OpenOptions};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

const QCOW2_MAGIC: u32 = 0x5146_49fb; // "QFI\xfb"
const QCOW2_VERSION: u32 = 3;
const CLUSTER_BITS: u32 = 16; // 64 KiB clusters
const CLUSTER_SIZE: u64 = 1 << CLUSTER_BITS;

/// Creates a sparse virtual disk (QCOW2 v3 or raw sparse) in pure Rust without qemu-img.
/// Consumes only a few kilobytes of host storage until the guest writes data.
pub fn create_virtual_disk(path: &Path, size_gb: u32, format: DiskFormat) -> Result<(), String> {
    if size_gb == 0 {
        return Err("Disk size must be at least 1 GB".to_string());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating disk directory: {e}"))?;
    }
    let virtual_size = (size_gb as u64) * 1024 * 1024 * 1024;
    match format {
        DiskFormat::Raw => create_sparse_raw(path, virtual_size),
        DiskFormat::Qcow2 => create_qcow2_v3(path, virtual_size),
    }
}

fn create_sparse_raw(path: &Path, virtual_size: u64) -> Result<(), String> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("Failed creating raw disk: {e}"))?;
    file.set_len(virtual_size)
        .map_err(|e| format!("Failed sizing raw disk: {e}"))?;
    Ok(())
}

fn create_qcow2_v3(path: &Path, virtual_size: u64) -> Result<(), String> {
    // Cluster 0: QCOW2 header (104 bytes) padded to 64 KiB
    // Cluster 1: Refcount table (1 cluster)
    // Cluster 2: Refcount block (covers clusters 0..3)
    // Cluster 3..: L1 table (1 entry per 512 MiB of virtual disk)
    let l2_entries_per_cluster = CLUSTER_SIZE / 8; // 8192
    let bytes_per_l2 = l2_entries_per_cluster * CLUSTER_SIZE; // 512 MiB
    let l1_entries = virtual_size.div_ceil(bytes_per_l2);
    let l1_bytes = l1_entries * 8;
    let l1_clusters = l1_bytes.div_ceil(CLUSTER_SIZE).max(1);

    let refcount_table_offset = CLUSTER_SIZE; // cluster 1
    let refcount_block_offset = CLUSTER_SIZE * 2; // cluster 2
    let l1_table_offset = CLUSTER_SIZE * 3; // cluster 3
    let total_metadata_clusters = 3 + l1_clusters;

    let mut header = [0u8; 104];
    header[0..4].copy_from_slice(&QCOW2_MAGIC.to_be_bytes());
    header[4..8].copy_from_slice(&QCOW2_VERSION.to_be_bytes());
    // backing_file_offset = 0, backing_file_size = 0
    header[20..24].copy_from_slice(&CLUSTER_BITS.to_be_bytes());
    header[24..32].copy_from_slice(&virtual_size.to_be_bytes());
    // crypt_method = 0
    header[36..40].copy_from_slice(&(l1_entries as u32).to_be_bytes());
    header[40..48].copy_from_slice(&l1_table_offset.to_be_bytes());
    header[48..56].copy_from_slice(&refcount_table_offset.to_be_bytes());
    header[56..60].copy_from_slice(&1u32.to_be_bytes()); // refcount_table_clusters = 1
    // nb_snapshots = 0, snapshots_offset = 0
    // v3 fields:
    // incompatible_features = 0, compatible_features = 0, autoclear_features = 0
    header[96..100].copy_from_slice(&4u32.to_be_bytes()); // refcount_order = 4 (16-bit refcounts)
    header[100..104].copy_from_slice(&104u32.to_be_bytes()); // header_length = 104

    let mut file = OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("Failed creating QCOW2 disk: {e}"))?;

    file.write_all(&header)
        .map_err(|e| format!("Failed writing QCOW2 header: {e}"))?;

    // Write refcount table entry 0 -> cluster 2
    file.seek(SeekFrom::Start(refcount_table_offset))
        .map_err(|e| format!("Seek failed: {e}"))?;
    file.write_all(&refcount_block_offset.to_be_bytes())
        .map_err(|e| format!("Write refcount table failed: {e}"))?;

    // Mark all metadata clusters (0..total_metadata_clusters) with refcount = 1
    file.seek(SeekFrom::Start(refcount_block_offset))
        .map_err(|e| format!("Seek refcount block failed: {e}"))?;
    let max_entries = (CLUSTER_SIZE / 2).min(total_metadata_clusters);
    let mut rc_buf = Vec::with_capacity((max_entries * 2) as usize);
    for _ in 0..max_entries {
        rc_buf.extend_from_slice(&1u16.to_be_bytes());
    }
    file.write_all(&rc_buf)
        .map_err(|e| format!("Write refcount block failed: {e}"))?;

    // Set final file length to end of L1 table clusters
    file.set_len(total_metadata_clusters * CLUSTER_SIZE)
        .map_err(|e| format!("Failed sizing QCOW2 metadata: {e}"))?;
    file.flush()
        .map_err(|e| format!("Failed flushing QCOW2 file: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn creates_valid_qcow2_v3_header() {
        let tmp = std::env::temp_dir().join("rustbox_test_disk.qcow2");
        let _ = fs::remove_file(&tmp);
        create_virtual_disk(&tmp, 32, DiskFormat::Qcow2).expect("create qcow2");

        let mut f = fs::File::open(&tmp).unwrap();
        let mut hdr = [0u8; 104];
        f.read_exact(&mut hdr).unwrap();
        assert_eq!(&hdr[0..4], &QCOW2_MAGIC.to_be_bytes());
        assert_eq!(u32::from_be_bytes(hdr[4..8].try_into().unwrap()), 3);
        assert_eq!(u32::from_be_bytes(hdr[20..24].try_into().unwrap()), 16);
        assert_eq!(
            u64::from_be_bytes(hdr[24..32].try_into().unwrap()),
            32u64 * 1024 * 1024 * 1024
        );
        let meta_size = fs::metadata(&tmp).unwrap().len();
        assert!(meta_size <= 512 * 1024, "QCOW2 initial size should be tiny, got {meta_size}");
        let _ = fs::remove_file(&tmp);
    }
}
