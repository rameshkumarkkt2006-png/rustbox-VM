use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct DownloadProgress {
    pub bytes_done: Arc<AtomicU64>,
    pub bytes_total: Arc<AtomicU64>,
    pub speed_bps: Arc<AtomicU64>,
    pub cancel: Arc<AtomicBool>,
}

impl Default for DownloadProgress {
    fn default() -> Self {
        Self {
            bytes_done: Arc::new(AtomicU64::new(0)),
            bytes_total: Arc::new(AtomicU64::new(0)),
            speed_bps: Arc::new(AtomicU64::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Streams an HTTP/HTTPS file to disk using a 64 KiB buffer (< 1 MB RAM) with HTTP Range resume.
pub fn download_file_resumable(
    url: &str,
    dest_path: &Path,
    progress: &DownloadProgress,
) -> Result<(), String> {
    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed creating directory: {e}"))?;
    }

    let part_path = dest_path.with_extension(format!(
        "{}.part",
        dest_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
    ));

    let existing_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);

    let mut req = ureq::get(url).set("User-Agent", "RustBox-VM/0.1");
    if existing_len > 0 {
        req = req.set("Range", &format!("bytes={existing_len}-"));
    }

    let resp = req.call().map_err(|e| format!("HTTP request failed: {e}"))?;
    let status = resp.status();

    let (mut file, mut downloaded) = if status == 206 && existing_len > 0 {
        let total = resp
            .header("Content-Range")
            .and_then(|h| h.rsplit('/').next())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(existing_len);
        progress.bytes_total.store(total, Ordering::Relaxed);
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part_path)
            .map_err(|e| format!("Open partial file failed: {e}"))?;
        (f, existing_len)
    } else {
        let total = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        progress.bytes_total.store(total, Ordering::Relaxed);
        let f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&part_path)
            .map_err(|e| format!("Create file failed: {e}"))?;
        (f, 0u64)
    };

    progress.bytes_done.store(downloaded, Ordering::Relaxed);

    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut last_tick = Instant::now();
    let mut bytes_since_tick = 0u64;

    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err("Download cancelled".to_string());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download read error: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Disk write error: {e}"))?;
        downloaded += n as u64;
        bytes_since_tick += n as u64;
        progress.bytes_done.store(downloaded, Ordering::Relaxed);

        let elapsed = last_tick.elapsed().as_secs_f64();
        if elapsed >= 0.4 {
            progress
                .speed_bps
                .store((bytes_since_tick as f64 / elapsed) as u64, Ordering::Relaxed);
            bytes_since_tick = 0;
            last_tick = Instant::now();
        }
    }

    file.flush().map_err(|e| format!("Flush failed: {e}"))?;
    drop(file);
    fs::rename(&part_path, dest_path).map_err(|e| format!("Rename failed: {e}"))?;
    Ok(())
}

/// Derives a safe filename from an arbitrary external URL.
pub fn filename_from_url(url: &str) -> String {
    let clean = url.split('?').next().unwrap_or(url);
    let last = clean.rsplit('/').next().unwrap_or("downloaded.iso");
    if last.is_empty() || !last.contains('.') {
        "external-image.iso".to_string()
    } else {
        last.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    }
}
