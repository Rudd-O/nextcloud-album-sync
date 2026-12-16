//! Scanning of the local target folder for the incremental comparison.

use std::collections::HashMap;
use std::path::Path;

/// Lists the files (name -> size in bytes) directly inside `dir`.
///
/// * Sub-directories are ignored (the album is a flat list of files).
/// * Hidden temp files created by previous aborted sync runs
///   (`.<name>.<fileid>.part`) are skipped.
/// * A directory that cannot be read is an error (fatal for the sync).
pub fn scan_local(dir: &Path) -> Result<HashMap<String, u64>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            return Err(format!("{}: {e}", dir.display()));
        }
    };

    let mut files = HashMap::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => return Err(format!("cannot read {}: {e}", dir.display())),
        };

        let name = entry.file_name().to_string_lossy().into_owned();

        // Skip our own partial-download temp files.
        if name.starts_with('.') && name.ends_with(".part") {
            continue;
        }

        // Follow symlinks: only regular files count.
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(_) => continue, // unreadable entry: ignore it
        };
        if !meta.is_file() {
            continue;
        }

        files.insert(name, meta.len());
    }

    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_files_with_sizes() {
        let dir = std::env::temp_dir().join(format!("ncas-local-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();

        std::fs::write(dir.join("a.jpg"), b"12345").unwrap();
        std::fs::write(dir.join("b.mp4"), b"123").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/c.jpg"), b"ignore-me").unwrap();
        std::fs::write(dir.join(".x.jpg.42.part"), b"partial").unwrap();

        let listing = scan_local(&dir).unwrap();
        assert_eq!(listing.get("a.jpg"), Some(&5));
        assert_eq!(listing.get("b.mp4"), Some(&3));
        assert_eq!(listing.get("sub"), None, "directories are skipped");
        assert_eq!(listing.get(".x.jpg.42.part"), None, "temp files are skipped");
        assert_eq!(listing.len(), 2);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_dir_is_an_error() {
        let err = scan_local(Path::new("/nonexistent-dir-ncas")).unwrap_err();
        assert!(err.contains("nonexistent-dir-ncas"));
    }
}
