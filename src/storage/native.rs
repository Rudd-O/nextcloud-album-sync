//! Native file-system target (desktop): a folder on the local file system,
//! accessed through `std::fs` / `tokio::fs` exactly as before the SAF port.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use super::{CreateFuture, FileSystem, TargetWriter};

/// A target folder accessed through the native file system.
#[derive(Debug)]
pub struct NativeFs {
    root: PathBuf,
}

impl NativeFs {
    /// Builds a target for `root`, which must be an existing directory.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, String> {
        let root = root.as_ref().to_path_buf();
        if !root.is_dir() {
            return Err(format!("not a directory: {}", root.display()));
        }
        Ok(Self { root })
    }

    fn join(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl FileSystem for NativeFs {
    fn describe(&self) -> String {
        self.root.display().to_string()
    }

    fn validate(&self) -> Result<(), String> {
        if self.root.is_dir() {
            Ok(())
        } else {
            Err(format!("folder does not exist: {}", self.root.display()))
        }
    }

    fn list_files(&self) -> Result<HashMap<String, u64>, String> {
        let entries =
            std::fs::read_dir(&self.root).map_err(|e| format!("{}: {e}", self.root.display()))?;

        let mut files = HashMap::new();
        for entry in entries {
            let entry = entry.map_err(|e| format!("cannot read {}: {e}", self.root.display()))?;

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

    fn create<'a>(&'a self, name: &'a str) -> CreateFuture<'a> {
        let path = self.join(name);
        Box::pin(async move {
            tokio::fs::File::create(&path)
                .await
                .map(|f| Box::new(f) as TargetWriter)
                .map_err(|e| format!("cannot create {}: {e}", path.display()))
        })
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), String> {
        std::fs::rename(self.join(from), self.join(to))
            .map_err(|e| format!("cannot rename to {to}: {e}"))
    }

    fn remove(&self, name: &str) -> Result<(), String> {
        match std::fs::remove_file(self.join(name)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("cannot remove {name}: {e}")),
        }
    }
}