//! Planning an incremental sync: compare the remote album listing with the
//! local folder and decide which files must be downloaded.
//!
//! A remote file is considered already synced when a local file exists whose
//! name equals the *sanitized* remote name and whose size equals the remote
//! size. Everything else is (re-)downloaded from byte 0.

use std::collections::HashMap;

use crate::memories::RemoteFile;
use crate::sanitize::{MAX_FILE_NAME_BYTES, sanitize_file_name};

/// A remote file together with the (unique, sanitized) name it will be
/// written as locally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedFile {
    pub remote: RemoteFile,
    pub local_name: String,
}

/// The result of comparing remote and local listings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncPlan {
    /// Files that must be downloaded, in a deterministic order.
    pub downloads: Vec<PlannedFile>,
    /// Total number of files in the album.
    pub total_files: usize,
    /// Total size of the album in bytes.
    pub total_bytes: u64,
    /// Files already present locally with a matching name + size.
    pub present_files: usize,
    /// Bytes of the album already present locally.
    pub present_bytes: u64,
}

/// Sanitized, collision-free local name for `remote`, given the names
/// already claimed by other remote files.
///
/// Two remote files can end up wanting the same local name: either the album
/// literally lists the same name twice (`A.mp4`, `A.mp4`), or sanitization
/// maps two different names onto one (`a<b>.jpg` and `a_b_.jpg` both become
/// `a_b_.jpg`). Per spec, repeats get a ` (N)` suffix before the extension:
/// the first file keeps `A.mp4`, the second becomes `A (1).mp4`, the third
/// `A (2).mp4`, and so on.
///
/// The assignment is deterministic: remote files are processed in
/// (name, fileid) order, so repeated runs produce the same mapping and
/// incremental syncs stay stable.
fn unique_local_name(remote: &RemoteFile, taken: &mut HashMap<String, u64>) -> String {
    let desired = sanitize_file_name(&remote.name);
    if !taken.contains_key(&desired) {
        taken.insert(desired.clone(), remote.fileid);
        return desired;
    }

    // Split into stem/extension to insert the suffix before the extension.
    let (stem, ext) = match desired.rfind('.') {
        Some(i) if i > 0 => (&desired[..i], &desired[i..]),
        _ => (desired.as_str(), ""),
    };

    let mut n: u64 = 1;
    loop {
        let suffix = format!(" ({n})");
        // Keep the candidate within the file name limit.
        let stem_budget = MAX_FILE_NAME_BYTES.saturating_sub(ext.len() + suffix.len());
        let stem_part = truncate_at_char_boundary(stem, stem_budget);
        let candidate = format!("{stem_part}{suffix}{ext}");
        if !taken.contains_key(&candidate) {
            taken.insert(candidate.clone(), remote.fileid);
            return candidate;
        }
        n += 1;
    }
}

/// Truncates to at most `max` bytes without splitting a UTF-8 sequence.
fn truncate_at_char_boundary(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// Compares the remote album with the local folder and produces a download
/// plan.
pub fn plan_sync(remote: &[RemoteFile], local: &HashMap<String, u64>) -> SyncPlan {
    // Deterministic order: by remote name, then file ID.
    let mut ordered: Vec<&RemoteFile> = remote.iter().collect();
    ordered.sort_by(|a, b| (&a.name, a.fileid).cmp(&(&b.name, b.fileid)));

    let mut taken: HashMap<String, u64> = HashMap::new();
    let mut downloads = Vec::new();
    let mut present_files = 0usize;
    let mut present_bytes = 0u64;
    let mut total_bytes = 0u64;

    for file in ordered {
        total_bytes = total_bytes.saturating_add(file.size);
        let local_name = unique_local_name(file, &mut taken);

        match local.get(&local_name) {
            // Name + size match: already synced, nothing to do.
            Some(size) if *size == file.size => {
                present_files += 1;
                present_bytes = present_bytes.saturating_add(file.size);
            }
            // Missing locally, or size mismatch (changed/corrupted): download.
            _ => downloads.push(PlannedFile {
                remote: file.clone(),
                local_name,
            }),
        }
    }

    SyncPlan {
        downloads,
        total_files: remote.len(),
        total_bytes,
        present_files,
        present_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rf(fileid: u64, name: &str, size: u64) -> RemoteFile {
        RemoteFile {
            fileid,
            name: name.to_string(),
            size,
        }
    }

    fn local(entries: &[(&str, u64)]) -> HashMap<String, u64> {
        entries
            .iter()
            .map(|(n, s)| (n.to_string(), *s))
            .collect()
    }

    #[test]
    fn matching_files_are_skipped() {
        let remote = vec![rf(1, "a.jpg", 10), rf(2, "b.jpg", 20)];
        let plan = plan_sync(&remote, &local(&[("a.jpg", 10), ("b.jpg", 20)]));
        assert!(plan.downloads.is_empty());
        assert_eq!(plan.present_files, 2);
        assert_eq!(plan.present_bytes, 30);
        assert_eq!(plan.total_files, 2);
        assert_eq!(plan.total_bytes, 30);
    }

    #[test]
    fn size_mismatch_is_downloaded() {
        let remote = vec![rf(1, "a.jpg", 10), rf(2, "b.jpg", 20)];
        let plan = plan_sync(&remote, &local(&[("a.jpg", 999), ("b.jpg", 20)]));
        assert_eq!(plan.downloads.len(), 1);
        assert_eq!(plan.downloads[0].remote.fileid, 1);
        assert_eq!(plan.present_files, 1);
    }

    #[test]
    fn missing_local_file_is_downloaded() {
        let remote = vec![rf(1, "a.jpg", 10)];
        let plan = plan_sync(&remote, &local(&[]));
        assert_eq!(plan.downloads.len(), 1);
        assert_eq!(plan.downloads[0].local_name, "a.jpg");
    }

    #[test]
    fn invalid_names_are_sanitized() {
        // '<', '>', ':' and '?' each become '_'.
        let remote = vec![rf(1, "we<ird>:name?.jpg", 10)];
        let plan = plan_sync(&remote, &local(&[]));
        assert_eq!(plan.downloads[0].local_name, "we_ird__name_.jpg");
    }

    #[test]
    fn sanitized_name_matches_existing_local_file() {
        // The local file was written by a previous run under the sanitized
        // name; the plan must recognize it as present.
        let remote = vec![rf(1, "we<ird>.jpg", 10)];
        let plan = plan_sync(&remote, &local(&[("we_ird_.jpg", 10)]));
        assert!(plan.downloads.is_empty());
        assert_eq!(plan.present_files, 1);
    }

    #[test]
    fn repeated_server_names_get_parenthesized_suffixes() {
        // The exact example from docs/SPEC.md: an album listing two `A.mp4`.
        let remote = vec![rf(1, "A.mp4", 10), rf(2, "A.mp4", 20), rf(3, "A.mp4", 30)];
        let plan = plan_sync(&remote, &local(&[]));
        let names: Vec<&str> = plan
            .downloads
            .iter()
            .map(|p| p.local_name.as_str())
            .collect();
        assert_eq!(names, vec!["A.mp4", "A (1).mp4", "A (2).mp4"]);
    }

    #[test]
    fn suffix_skips_names_taken_by_other_files() {
        // The repeat of "A.mp4" would want "A (1).mp4", but that name is
        // already the sanitized name of another remote file → "A (2).mp4".
        let remote = vec![
            rf(1, "A.mp4", 1),
            rf(2, "A (1).mp4", 2),
            rf(3, "A.mp4", 3),
        ];
        let plan = plan_sync(&remote, &local(&[]));
        let names: Vec<&str> = plan
            .downloads
            .iter()
            .map(|p| p.local_name.as_str())
            .collect();
        // Sorted by (name, fileid): "A (1).mp4" (id 2) < "A.mp4" (ids 1, 3)
        // because ' ' (0x20) < '.' (0x2E)... wait: compare "A (1).mp4" vs
        // "A.mp4": position 1 is ' ' (0x20) vs '.' (0x2E) → "A (1).mp4"
        // sorts first.
        assert_eq!(names, vec!["A (1).mp4", "A.mp4", "A (2).mp4"]);
    }

    #[test]
    fn name_collisions_get_suffixes() {
        // "a<b>.jpg" and "a_b_.jpg" both sanitize to "a_b_.jpg".
        let remote = vec![
            rf(1, "a<b>.jpg", 10),
            rf(2, "a_b_.jpg", 20),
            rf(3, "a<b>.jpg", 30),
        ];
        let plan = plan_sync(&remote, &local(&[]));
        let names: Vec<&str> = plan
            .downloads
            .iter()
            .map(|p| p.local_name.as_str())
            .collect();
        // Deterministic order by (name, fileid): fileid 1 and 3 ("a<b>.jpg")
        // come before fileid 2 ("a_b_.jpg") because '<' (0x3C) < '_' (0x5F).
        // The first keeps "a_b_.jpg", the repeats get "a_b_ (1).jpg" and
        // "a_b_ (2).jpg".
        assert_eq!(
            names,
            vec!["a_b_.jpg", "a_b_ (1).jpg", "a_b_ (2).jpg"]
        );
        let ids: Vec<u64> = plan.downloads.iter().map(|d| d.remote.fileid).collect();
        assert_eq!(ids, vec![1, 3, 2]);
        assert_eq!(plan.total_files, 3);
        assert_eq!(plan.total_bytes, 60);
    }

    #[test]
    fn collision_suffix_skips_taken_names() {
        // The duplicate of "a.jpg" would want "a (1).jpg"; the third remote
        // file's own sanitized name is "a_1.jpg", which stays untouched.
        let remote = vec![rf(1, "a.jpg", 1), rf(2, "a.jpg", 2), rf(3, "a_1.jpg", 3)];
        let plan = plan_sync(&remote, &local(&[]));
        let names: Vec<&str> = plan
            .downloads
            .iter()
            .map(|p| p.local_name.as_str())
            .collect();
        assert_eq!(names, vec!["a.jpg", "a (1).jpg", "a_1.jpg"]);
    }

    #[test]
    fn empty_album() {
        let plan = plan_sync(&[], &local(&[("x.jpg", 1)]));
        assert_eq!(plan.total_files, 0);
        assert_eq!(plan.total_bytes, 0);
        assert!(plan.downloads.is_empty());
    }

    #[test]
    fn plan_is_deterministic() {
        let remote = vec![rf(2, "z.jpg", 1), rf(1, "a.jpg", 2), rf(3, "m.jpg", 3)];
        let p1 = plan_sync(&remote, &local(&[]));
        let p2 = plan_sync(&remote, &local(&[]));
        assert_eq!(p1, p2);
        let ids: Vec<u64> = p1.downloads.iter().map(|d| d.remote.fileid).collect();
        assert_eq!(ids, vec![1, 3, 2]); // sorted by name
    }
}
