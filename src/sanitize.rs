//! File-name sanitization so downloaded files can be created on FAT32 / NTFS / ext4
//! without clients hitting invalid-file-name errors.
//!
//! The rules applied here are the strictest common denominator of the three
//! file systems:
//!
//! * `<>:"/\|?*` and all control characters (0x00..0x1F) are forbidden on
//!   Windows (NTFS/FAT32); `/` and NUL are forbidden on ext4. All of them are
//!   replaced with `_`.
//! * Trailing dots and spaces are stripped: Windows removes them silently,
//!   which would make the local file name differ from what we wrote.
//! * Windows console device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`..`COM9`,
//!   `LPT1`..`LPT9`) are reserved even with an extension (`CON.jpg` is still
//!   reserved), so such names get a `_` prefix.
//! * The total name length is capped at 255 bytes (the limit on ext4, FAT32
//!   and NTFS), preserving the file extension when possible.
//!
//! Sanitization is deterministic: the same remote name always maps to the
//! same local name, which is what makes incremental re-syncs possible (the
//! local listing is compared against sanitized remote names).

/// Longest file name we produce, in bytes (ext4 / FAT32 / NTFS limit).
pub const MAX_FILE_NAME_BYTES: usize = 255;

/// Windows console device names, reserved regardless of extension.
const RESERVED_STEMS: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Returns `true` if `c` may not appear in a file name on any of the target
/// file systems.
fn is_forbidden(c: char) -> bool {
    matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 0x20
}

/// Strips trailing `.` and ` ` characters (in place).
fn trim_trailing(name: &mut String) {
    while name.ends_with('.') || name.ends_with(' ') {
        name.pop();
    }
}

/// `true` if the stem (portion before the first `.`) is a reserved Windows
/// device name.
fn is_reserved_stem(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("");
    RESERVED_STEMS.contains(&stem.to_ascii_uppercase().as_str())
}

/// Splits `name` into (stem, extension) where the extension includes the
/// leading dot. A leading dot does not start an extension (`.hidden` is a
/// stem), and neither does a dotless name.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        // A dot at index 0 is part of the stem (".hidden"); a dot beyond the
        // last character cannot exist after trimming.
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// Truncates `s` to at most `max` bytes, without splitting a UTF-8 sequence.
fn truncate_bytes(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    // Never leave a trailing dot/space behind after truncation.
    let mut out = s[..end].to_string();
    trim_trailing(&mut out);
    out
}

/// Truncates `name` to `max` bytes while keeping a short extension intact
/// (`photo.jpg` -> `pho…jpg` rather than `photo.j…`).
fn truncate_with_extension(name: &str, max: usize) -> String {
    let (stem, ext) = split_extension(name);
    // Only preserve the extension when it is a plausible one.
    let ext = if ext.len() < 32 { ext } else { "" };
    let stem_max = max.saturating_sub(ext.len());
    let mut new_stem = truncate_bytes(stem, stem_max);
    if new_stem.is_empty() {
        new_stem = "_".to_string();
    }
    format!("{new_stem}{ext}")
}

/// Converts a remote file name into a name that is safe to create on
/// FAT32 / NTFS / ext4 hosts.
///
/// The result is never empty, never longer than [`MAX_FILE_NAME_BYTES`]
/// bytes, and does not end with a dot or space.
pub fn sanitize_file_name(raw: &str) -> String {
    // 1. Replace forbidden characters. Path separators are replaced (not
    //    treated as directory structure): a remote basename must never create
    //    — or escape from — directories locally, and replacing keeps as much
    //    of the original name as possible.
    let mut name: String = raw
        .chars()
        .map(|c| if is_forbidden(c) { '_' } else { c })
        .collect();

    // 2. No trailing dots/spaces (Windows would strip them anyway).
    trim_trailing(&mut name);

    // 3. Enforce the 255-byte limit, keeping the extension when possible.
    if name.len() > MAX_FILE_NAME_BYTES {
        name = truncate_with_extension(&name, MAX_FILE_NAME_BYTES);
        trim_trailing(&mut name);
    }

    if name.is_empty() {
        name = "_".to_string();
    }

    // 4. Reserved device names get a `_` prefix (CON, NUL, COM1, ...).
    if is_reserved_stem(&name) {
        let mut prefixed = format!("_{name}");
        if prefixed.len() > MAX_FILE_NAME_BYTES {
            prefixed = truncate_with_extension(&prefixed, MAX_FILE_NAME_BYTES);
            trim_trailing(&mut prefixed);
        }
        name = prefixed;
    }

    debug_assert!(!name.is_empty() && name.len() <= MAX_FILE_NAME_BYTES);
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_name_unchanged() {
        assert_eq!(sanitize_file_name("IMG_1234.JPG"), "IMG_1234.JPG");
        assert_eq!(sanitize_file_name("holiday photo.jpg"), "holiday photo.jpg");
    }

    #[test]
    fn windows_forbidden_chars_replaced() {
        assert_eq!(sanitize_file_name(r#"a<b>c:d"e/f\g|h?i*j.jpg"#), "a_b_c_d_e_f_g_h_i_j.jpg");
    }

    #[test]
    fn control_characters_replaced() {
        assert_eq!(sanitize_file_name("be\x00\x1Ffore.jpg"), "be__fore.jpg");
        assert_eq!(sanitize_file_name("tab\there.jpg"), "tab_here.jpg");
    }

    #[test]
    fn path_separators_are_replaced() {
        // Never treated as directory structure — and never escapes the folder.
        assert_eq!(sanitize_file_name("../../etc/passwd"), ".._.._etc_passwd");
        assert_eq!(sanitize_file_name("a\\b\\c.jpg"), "a_b_c.jpg");
    }

    #[test]
    fn trailing_dots_and_spaces_stripped() {
        assert_eq!(sanitize_file_name("photo. "), "photo");
        assert_eq!(sanitize_file_name("photo.."), "photo");
        assert_eq!(sanitize_file_name("photo. . "), "photo");
    }

    #[test]
    fn empty_names_fallback() {
        assert_eq!(sanitize_file_name(""), "_");
        assert_eq!(sanitize_file_name("..."), "_");
        assert_eq!(sanitize_file_name("   "), "_");
        assert_eq!(sanitize_file_name("/"), "_");
    }

    #[test]
    fn reserved_names_prefixed() {
        assert_eq!(sanitize_file_name("CON"), "_CON");
        assert_eq!(sanitize_file_name("con.jpg"), "_con.jpg");
        assert_eq!(sanitize_file_name("NUL.txt"), "_NUL.txt");
        assert_eq!(sanitize_file_name("com1.mp4"), "_com1.mp4");
        assert_eq!(sanitize_file_name("lpt9.log"), "_lpt9.log");
        // Not reserved: only the exact stem counts.
        assert_eq!(sanitize_file_name("CONSOLE.jpg"), "CONSOLE.jpg");
        assert_eq!(sanitize_file_name("myCON.jpg"), "myCON.jpg");
        // A leading dot hides the stem, so it is not reserved.
        assert_eq!(sanitize_file_name(".hidden"), ".hidden");
    }

    #[test]
    fn long_names_truncated_to_255_bytes_keeping_extension() {
        let stem = "a".repeat(300);
        let out = sanitize_file_name(&format!("{stem}.jpg"));
        assert_eq!(out.len(), MAX_FILE_NAME_BYTES);
        assert!(out.ends_with(".jpg"));
        assert!(out.starts_with("aaa"));
    }

    #[test]
    fn long_extension_only_name_truncated() {
        let out = sanitize_file_name(&format!(".{}", "x".repeat(300)));
        assert!(out.len() <= MAX_FILE_NAME_BYTES);
        assert!(!out.is_empty());
    }

    #[test]
    fn truncation_does_not_split_utf8() {
        // 100 emoji = 400 bytes; name must stay valid UTF-8 and <= 255 bytes.
        let out = sanitize_file_name(&"📷".repeat(100));
        assert!(out.len() <= MAX_FILE_NAME_BYTES);
        assert!(out.is_char_boundary(out.len()));
    }

    #[test]
    fn truncation_does_not_leave_trailing_dot() {
        let out = sanitize_file_name(&format!("{}.{}", "a".repeat(300), "jpg"));
        assert!(!out.ends_with('.') && !out.ends_with(' '));
    }

    #[test]
    fn unicode_names_preserved() {
        assert_eq!(sanitize_file_name(" vacation🏖️.JPG"), " vacation🏖️.JPG");
        assert_eq!(sanitize_file_name("Фотка.png"), "Фотка.png");
    }

    #[test]
    fn sanitize_is_idempotent() {
        for raw in [
            "a<b>.jpg",
            "CON.jpg",
            &"x".repeat(300),
            "photo. ",
            "📷.jpg",
        ] {
            let once = sanitize_file_name(raw);
            let twice = sanitize_file_name(&once);
            assert_eq!(once, twice, "not idempotent for {raw:?}");
        }
    }
}
