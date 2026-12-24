use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use chrono::Local;

const MAX_LOG_BYTES: u64 = 200 * 1024;

pub fn log_path() -> PathBuf {
    crate::settings::folder_path().join("app.log")
}

/// Same rotation/format convention as the original C# implementation.
pub fn write(message: &str) {
    let folder = crate::settings::folder_path();
    let path = folder.join("app.log");
    let _ = fs::create_dir_all(&folder);

    if let Ok(meta) = fs::metadata(&path)
        && meta.len() > MAX_LOG_BYTES
    {
        let _ = fs::remove_file(&path);
    }

    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let stamp = Local::now().format("%Y-%m-%d %H:%M:%S");
        let _ = write!(file, "{}  {}\r\n", stamp, message);
    }
}
