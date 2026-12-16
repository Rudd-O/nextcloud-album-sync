//! Client for the Nextcloud Memories public album-share API.
//!
//! A Memories album that is shared via a public link has the form
//! `https://<server>/apps/memories/a/<token>` (Nextcloud installs in a
//! sub-directory use `https://<server>/index.php/apps/memories/a/<token>`).
//!
//! The app talks to three unauthenticated endpoints of the Memories app:
//!
//! * `GET /apps/memories/api/days?nopreload=1&token=<t>&albums=<t>`
//!   -> `[{ "dayid": <int>, "count": <int> }, ...]`
//! * `GET /apps/memories/api/days/<id1,id2,...>?token=<t>&albums=<t>`
//!   -> `[{ "fileid": <int>, "basename": "<name>", "size": <bytes>, ... }, ...]`
//! * `GET /apps/memories/api/stream/<fileid>?token=<t>&albums=<t>`
//!   -> the original file bytes
//!
//! The `albums` parameter must be present (it selects the album backend and
//! authorizes access); `token` carries the share token used to resolve the
//! file. Both are required for every request.

pub mod client;
pub mod link;

pub use client::{MemoriesClient, MemoriesError};
pub use link::{ShareLink, parse_share_link};

/// A single file inside the shared album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteFile {
    /// Nextcloud file ID (used for the download URL).
    pub fileid: u64,
    /// File name on the server (`basename` from the Memories API).
    pub name: String,
    /// Size in bytes (`0` when the server did not report a size).
    pub size: u64,
}
