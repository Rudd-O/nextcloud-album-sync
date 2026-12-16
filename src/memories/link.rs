//! Parsing of Nextcloud Memories album share links.
//!
//! Supported input (the link a server shows under "Copy public link"):
//!
//! * `https://cloud.example.com/apps/memories/a/<token>`
//! * `https://cloud.example.com/index.php/apps/memories/a/<token>`
//! * `http://192.168.1.20:8080/apps/memories/a/<token>`
//!
//! The parser extracts everything needed to build API requests: the base URL
//! of the Memories app (including any sub-directory / `index.php` prefix) and
//! the share token.

use std::fmt;

/// A parsed Memories album share link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareLink {
    /// Base URL of the Memories app, e.g. `https://cloud.example.com/apps/memories`
    /// or `https://cloud.example.com/index.php/apps/memories`.
    pub base_url: String,
    /// The album share token (the part after `/a/`).
    pub token: String,
}

/// Why a pasted link could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    Empty,
    NotUrl(String),
    NotHttp(String),
    NotAnAlbumShare(String),
    FilesShareInstead,
    MissingToken,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Empty => write!(f, "Please paste the Nextcloud share link."),
            LinkError::NotUrl(s) => write!(f, "'{s}' is not a valid URL."),
            LinkError::NotHttp(s) => {
                write!(f, "'{s}' does not look like a Nextcloud link (http/https expected).")
            }
            LinkError::NotAnAlbumShare(s) => write!(
                f,
                "'{s}' is not a Memories album share link \
                 (expected .../apps/memories/a/<token>)."
            ),
            LinkError::FilesShareInstead => write!(
                f,
                "That looks like a Files public link share (/s/<token>). \
                 Only Memories album share links (.../apps/memories/a/<token>) are supported."
            ),
            LinkError::MissingToken => {
                write!(f, "The share link is missing its album token (.../apps/memories/a/<token>).")
            }
        }
    }
}

impl std::error::Error for LinkError {}

const MARKER: &str = "/apps/memories/a/";

/// Parses a user-pasted Memories album share link.
pub fn parse_share_link(input: &str) -> Result<ShareLink, LinkError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(LinkError::Empty);
    }

    // Be forgiving about a missing scheme when the rest looks like a URL.
    let with_scheme = if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };

    let url = url::Url::parse(&with_scheme).map_err(|_| LinkError::NotUrl(trimmed.to_string()))?;

    if !matches!(url.scheme(), "http" | "https") {
        return Err(LinkError::NotHttp(trimmed.to_string()));
    }

    let path = url.path();

    // Locate the album-share marker; use the last occurrence so that servers
    // mounted under odd prefixes still work.
    let Some(idx) = path.rfind(MARKER) else {
        // Distinguish the common "wrong kind of link" case to help the user.
        if path.contains("/s/") {
            return Err(LinkError::FilesShareInstead);
        }
        return Err(LinkError::NotAnAlbumShare(trimmed.to_string()));
    };

    let token = &path[idx + MARKER.len()..];
    // Strip anything after the token (trailing slash, extra path, ...).
    let token = token.split(['/', '?', '#']).next().unwrap_or("");
    if token.is_empty() {
        return Err(LinkError::MissingToken);
    }

    // Base URL: origin (scheme://host[:port], default ports omitted) + the
    // install prefix in front of the marker (e.g. `/index.php` for
    // sub-directory installs).
    let prefix = &path[..idx];
    let origin = url.origin().ascii_serialization();
    let mut base_url = origin;
    if !prefix.is_empty() {
        base_url.push_str(prefix);
    }
    base_url.push_str("/apps/memories");

    Ok(ShareLink {
        base_url,
        token: token.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_link() {
        let l = parse_share_link("https://cloud.example.com/apps/memories/a/AbCdEf123").unwrap();
        assert_eq!(l.base_url, "https://cloud.example.com/apps/memories");
        assert_eq!(l.token, "AbCdEf123");
    }

    #[test]
    fn subdirectory_install_with_index_php() {
        let l =
            parse_share_link("https://cloud.example.com/nextcloud/index.php/apps/memories/a/Tok9")
                .unwrap();
        assert_eq!(l.base_url, "https://cloud.example.com/nextcloud/index.php/apps/memories");
        assert_eq!(l.token, "Tok9");
    }

    #[test]
    fn port_and_trailing_slash() {
        let l = parse_share_link("http://192.168.1.20:8080/apps/memories/a/xyz/").unwrap();
        assert_eq!(l.base_url, "http://192.168.1.20:8080/apps/memories");
        assert_eq!(l.token, "xyz");
    }

    #[test]
    fn query_string_after_token_is_ignored() {
        let l = parse_share_link("https://host.tld/apps/memories/a/tok123?foo=bar").unwrap();
        assert_eq!(l.token, "tok123");
    }

    #[test]
    fn whitespace_trimmed() {
        let l = parse_share_link("  https://host.tld/apps/memories/a/tok  ").unwrap();
        assert_eq!(l.token, "tok");
    }

    #[test]
    fn missing_scheme_gets_https() {
        let l = parse_share_link("cloud.example.com/apps/memories/a/tok").unwrap();
        assert_eq!(l.base_url, "https://cloud.example.com/apps/memories");
        assert_eq!(l.token, "tok");
    }

    #[test]
    fn empty_input() {
        assert_eq!(parse_share_link("   "), Err(LinkError::Empty));
    }

    #[test]
    fn not_a_memories_link() {
        assert!(matches!(
            parse_share_link("https://example.com/some/page"),
            Err(LinkError::NotAnAlbumShare(_))
        ));
    }

    #[test]
    fn files_public_link_rejected_with_hint() {
        assert!(matches!(
            parse_share_link("https://example.com/s/AbCdEf123"),
            Err(LinkError::FilesShareInstead)
        ));
    }

    #[test]
    fn missing_token() {
        assert!(matches!(
            parse_share_link("https://example.com/apps/memories/a/"),
            Err(LinkError::MissingToken)
        ));
        assert!(matches!(
            parse_share_link("https://example.com/apps/memories/a"),
            Err(LinkError::NotAnAlbumShare(_))
        ));
    }

    #[test]
    fn non_http_scheme_rejected() {
        assert!(matches!(
            parse_share_link("ftp://example.com/apps/memories/a/tok"),
            Err(LinkError::NotHttp(_))
        ));
    }
}
