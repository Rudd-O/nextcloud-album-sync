//! Scanning of the sync target for the incremental comparison.

use std::collections::HashMap;

use crate::storage::FileSystem;

/// Lists the files (name -> size in bytes) directly inside the target.
///
/// Delegates to the [`FileSystem`] implementation — a native folder
/// (desktop) or a SAF tree (Android); both skip sub-directories and the
/// `.<name>.<fileid>.part` temp files of previous aborted runs. A target
/// that cannot be read is an error (fatal for the sync).
pub fn scan_local(fs: &dyn FileSystem) -> Result<HashMap<String, u64>, String> {
    fs.list_files()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::NativeFs;
    use std::path::Path;
    use std::sync::Arc;

    fn test_fs(dir: &Path) -> Arc<dyn FileSystem> {
        Arc::new(NativeFs::new(dir).unwrap())
    }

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

        let listing = scan_local(&*test_fs(&dir)).unwrap();
        assert_eq!(listing.get("a.jpg"), Some(&5));
        assert_eq!(listing.get("b.mp4"), Some(&3));
        assert_eq!(listing.get("sub"), None, "directories are skipped");
        assert_eq!(
            listing.get(".x.jpg.42.part"),
            None,
            "temp files are skipped"
        );
        assert_eq!(listing.len(), 2);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_dir_is_an_error() {
        // NativeFs refuses to be built on a missing folder…
        let err = NativeFs::new(Path::new("/nonexistent-dir-ncas")).unwrap_err();
        assert!(err.contains("nonexistent-dir-ncas"));
        // …and a folder deleted after selection fails the scan.
        let dir = std::env::temp_dir().join(format!("ncas-local-gone-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let fs = test_fs(&dir);
        std::fs::remove_dir(&dir).unwrap();
        let err = scan_local(&*fs).unwrap_err();
        assert!(err.contains("ncas-local-gone"));
    }
}